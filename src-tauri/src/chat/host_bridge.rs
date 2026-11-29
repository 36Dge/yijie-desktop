mod market;
mod skill_market;
pub(super) mod models;
use super::artifact::{
    ArtifactCommit, ArtifactKind, ArtifactManifest, DownloadedArtifact, DownloadedResource,
    MAX_ARTIFACT_BYTES, MAX_IMAGE_BYTES,
};
use super::attachment::validate_image_content;
use super::database::HostTurnInputBlock;
use super::feat137::{
    decode_approval_decision_response_v6, decode_pending_approval_snapshot_v6,
    ApprovalDecisionResult, HostPendingApprovalSnapshot, SOURCE_SCHEMA_VERSION,
};
use super::host_domain::{
    parse_cleanup_reason, parse_cleanup_surface, parse_host_error_code, protocol_error,
    HostApprovalDecision, HostBridgeError, HostBridgeErrorKind, HostCleanupOutcome,
    HostCleanupSurfaces, HostErrorCode, HostEvent, HostEventCursor, HostSession,
    HostSessionFailure, HostSessionState, HostStreamEvent, SseDecoder,
};
use super::sidecar::HostConnection;
use base64::Engine;
use reqwest::header::{
    HeaderMap, HeaderValue, ACCEPT_RANGES, AUTHORIZATION, CACHE_CONTROL, CONTENT_DISPOSITION,
    CONTENT_LENGTH, CONTENT_TYPE, ETAG,
};
use reqwest::{Client, Method, Response, StatusCode, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fmt::{Debug, Formatter};
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;
use zeroize::Zeroizing;

const MAX_JSON_BYTES: usize = 1024 * 1024;
const MAX_TURN_V2_JSON_BYTES: usize = 16 * 1024 * 1024;
const MAX_TURN_V2_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;
const MAX_TURN_V2_FILE_CONTEXT_BYTES: usize = 256 * 1024;
const MAX_ERROR_MESSAGE_BYTES: usize = 8 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
// The Host emits healthy SSE heartbeats every 15 seconds. FEAT-134 v4 waits for two
// complete heartbeat windows before treating an otherwise silent stream as recoverable.
#[cfg(any(not(test), target_os = "macos"))]
const LIVE_EVENT_STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(not(test))]
const EVENT_STREAM_IDLE_TIMEOUT: Duration = LIVE_EVENT_STREAM_IDLE_TIMEOUT;
#[cfg(test)]
const EVENT_STREAM_IDLE_TIMEOUT: Duration = Duration::from_millis(100);

#[derive(Clone, Default, Serialize)]
pub struct HostTrace {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Uuid>,
}

impl Debug for HostTrace {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HostTrace")
            .field("trace_id_present", &self.trace_id.is_some())
            .field("request_id_present", &self.request_id.is_some())
            .field("tenant_id_present", &self.tenant_id.is_some())
            .field("user_id_present", &self.user_id.is_some())
            .finish()
    }
}

#[derive(Clone)]
pub struct HostBridge {
    market_control: Option<super::connectors::control::MarketControl>,
    model_profile: Option<String>,
    schedule_admission: Option<super::schedules::dispatch::Admission>,
    draft_admission: Option<super::schedules::draft_admission::Admission>,
    delivery_admission: Option<super::delivery::Admission>,
    lifecycle: super::lifecycle::Lifecycle,
    origin: Url,
    token_path: PathBuf,
    expected_nonce: String,
    client: Client,
}

impl Debug for HostBridge {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HostBridge")
            .field("origin", &self.origin)
            .field("token_path", &"[OWNER_ONLY_TOKEN_PATH]")
            .field("expected_nonce", &"[INSTANCE_NONCE]")
            .finish()
    }
}

pub struct HostEventStream {
    response: Response,
    decoder: SseDecoder,
    idle_timeout: Option<Duration>,
    finished: bool,
}

impl Debug for HostEventStream {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HostEventStream")
            .field("idle_recovery_enabled", &self.idle_timeout.is_some())
            .field("finished", &self.finished)
            .finish()
    }
}

impl HostEventStream {
    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn use_live_idle_timeout(&mut self) {
        // Cross-process acceptance uses the real Host and its heartbeat interval.
        self.idle_timeout = self.idle_timeout.map(|_| LIVE_EVENT_STREAM_IDLE_TIMEOUT);
    }

    pub async fn next_event(&mut self) -> Result<Option<HostEvent>, HostBridgeError> {
        match self.next_stream_event().await? {
            Some(HostStreamEvent::Native(_)) => Err(protocol_error()),
            Some(HostStreamEvent::Ordinary(event)) => Ok(Some(event)),
            Some(HostStreamEvent::Artifact(_)) => Err(protocol_error()),
            None => Ok(None),
        }
    }

    pub async fn next_stream_event(&mut self) -> Result<Option<HostStreamEvent>, HostBridgeError> {
        if let Some(event) = self.decoder.next() {
            return Ok(Some(event));
        }
        if self.finished {
            return Ok(None);
        }
        loop {
            let chunk = if let Some(idle_timeout) = self.idle_timeout {
                tokio::time::timeout(idle_timeout, self.response.chunk())
                    .await
                    .map_err(|_| transport_error())?
                    .map_err(|_| transport_error())?
            } else {
                self.response.chunk().await.map_err(|_| transport_error())?
            };
            match chunk {
                Some(chunk) => {
                    self.decoder.push(&chunk)?;
                    if let Some(event) = self.decoder.next() {
                        return Ok(Some(event));
                    }
                }
                None => {
                    self.decoder.finish()?;
                    self.finished = true;
                    return Ok(None);
                }
            }
        }
    }
}

#[derive(Serialize)]
struct StartSessionRequest<'a> {
    #[serde(flatten)]
    trace: &'a HostTrace,
    cwd: &'a str,
}

#[derive(Serialize)]
struct TraceRequest<'a> {
    #[serde(flatten)]
    trace: &'a HostTrace,
}

#[derive(Serialize)]
struct StartTurnRequest<'a> {
    #[serde(flatten)]
    trace: &'a HostTrace,
    input: &'a str,
}

#[derive(Serialize)]
struct StartTurnV2Request<'a> {
    operation_id: Uuid,
    #[serde(flatten)]
    trace: &'a HostTrace,
    content_blocks: &'a [HostTurnInputBlock],
}

#[derive(Serialize)]
struct CleanupRequest<'a> {
    operation_id: Uuid,
    #[serde(flatten)]
    trace: &'a HostTrace,
}

#[derive(Serialize)]
struct ArtifactAcknowledgementRequest<'a> {
    ack_id: Uuid,
    size_bytes: usize,
    sha256: &'a str,
    local_committed_at: &'a str,
}

#[derive(Serialize)]
struct ApprovalDecisionRequest {
    schema_version: u8,
    decision_id: Uuid,
    expected_stream_id: Uuid,
    expected_revision: u8,
    decision: &'static str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArtifactAcknowledgementResponse {
    artifact_id: Uuid,
    ack_id: Uuid,
    status: String,
    cleanup_status: String,
    acknowledged_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactAcknowledgement {
    pub artifact_id: Uuid,
    pub ack_id: Uuid,
    pub acknowledged_at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadyResponse {
    status: String,
    runtime_state: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionEnvelope {
    session: WireSession,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireSession {
    task_id: String,
    agent_session_id: String,
    codex_thread_id: String,
    active_turn_id: String,
    state: String,
    cwd: String,
    model: String,
    model_provider: String,
    failure_code: String,
    created_at: String,
    updated_at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartTurnResponse {
    turn_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ErrorEnvelope {
    error: WireError,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireError {
    code: String,
    message: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostManagedSkill {
    pub id: String,
    pub runtime_name: String,
    pub version: String,
    pub catalog_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_blocked_reason: Option<String>,
    pub maintenance_status: String,
    pub capability_readiness: String,
    pub installation_status: String,
    pub enabled: bool,
    pub runtime_visible: bool,
    pub failure_code: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostSkillSnapshot {
    pub catalog_revision: String,
    pub scanned_at: String,
    pub skills: Vec<HostManagedSkill>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillListResponse {
    schema_version: u8,
    catalog_revision: String,
    scanned_at: String,
    skills: Vec<HostManagedSkill>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillScanResponse {
    operation_id: String,
    outcome: String,
    catalog_revision: String,
    scanned_at: String,
    skills: Vec<HostManagedSkill>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillMutationResponse {
    operation_id: String,
    outcome: String,
    skill: HostManagedSkill,
}

#[derive(Serialize)]
struct SkillScanRequest<'a> {
    operation_id: Uuid,
    reason: &'a str,
}

#[derive(Serialize)]
struct SkillInstallRequest<'a> {
    operation_id: Uuid,
    expected_version: &'a str,
    expected_archive_sha256: &'a str,
    catalog_revision: &'a str,
}

#[derive(Serialize)]
struct SkillEnabledRequest {
    operation_id: Uuid,
    enabled: bool,
}

#[derive(Serialize)]
struct SkillUninstallRequest {
    operation_id: Uuid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CleanupCompleteResponse {
    operation_id: String,
    outcome: String,
    surfaces: WireCleanupSurfaces,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CleanupIncompleteResponse {
    operation_id: String,
    outcome: String,
    surfaces: WireCleanupSurfaces,
    error: CleanupIncompleteError,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireCleanupSurfaces {
    runtime_thread_tree: String,
    host_mapping: String,
    host_replay: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CleanupIncompleteError {
    code: String,
    reason_code: String,
    message: String,
}

struct HostToken(Zeroizing<String>);

impl HostToken {
    fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl Debug for HostToken {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("HostToken([REDACTED])")
    }
}

impl HostBridge {
    pub async fn read_native_thread_status(
        &self,
        session_id: Uuid,
    ) -> Result<super::native_conversation_generated::NativeThreadStatusSnapshot, HostBridgeError>
    {
        require_non_nil(session_id)?;
        let response = self
            .authorized_request(
                Method::GET,
                &format!("/v2/agent-sessions/{session_id}/native-thread-status"),
            )
            .await?
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| transport_error())?;
        if response.status() != StatusCode::OK {
            return Err(parse_rejection(response).await);
        }
        validate_no_store(response.headers())?;
        let bytes = read_limited(response, 2048).await?;
        let value: super::native_conversation_generated::NativeThreadStatusSnapshot =
            serde_json::from_slice(&bytes).map_err(|_| protocol_error())?;
        if value.schema_version != 2 || value.source != "runtime_read" {
            return Err(protocol_error());
        }
        Ok(value)
    }

    pub async fn read_native_thread(
        &self,
        session_id: Uuid,
    ) -> Result<super::native_conversation_generated::NativeThreadSnapshot, HostBridgeError> {
        require_non_nil(session_id)?;
        let response = self
            .authorized_request(
                Method::GET,
                &format!("/v6/agent-sessions/{session_id}/native-thread"),
            )
            .await?
            .header("X-Yijie-Search-Receipt", "2")
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| transport_error())?;
        if response.status() != StatusCode::OK {
            return Err(parse_rejection(response).await);
        }
        validate_no_store(response.headers())?;
        let bytes = read_limited(response, 8 * 1024 * 1024).await?;
        let value: super::native_conversation_generated::NativeThreadSnapshot =
            serde_json::from_slice(&bytes).map_err(|_| protocol_error())?;
        if value.schema_version != 6 || value.source != "runtime_read" {
            return Err(protocol_error());
        }
        Ok(value)
    }
    pub(super) async fn read_credits(
        &self,
        target: Option<(Uuid, Uuid)>,
    ) -> Result<super::credits_generated::CreditView, HostBridgeError> {
        let path = target.map_or_else(
            || "/v1/credits/account".to_owned(),
            |(thread, turn)| format!("/v1/credits/threads/{thread}/turns/{turn}"),
        );
        let response = self
            .authorized_request(Method::GET, &path)
            .await?
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .map_err(|_| transport_error())?;
        if response.status() != StatusCode::OK {
            return Err(parse_rejection(response).await);
        }
        validate_no_store(response.headers())?;
        let value: super::credits_generated::CreditView =
            serde_json::from_slice(&read_limited(response, 4096).await?)
                .map_err(|_| protocol_error())?;
        if value.revision < 1
            || value.points_hundredths.is_some_and(|v| v < 0)
            || (value.state == super::credits_generated::CreditState::Settled)
                != value.points_hundredths.is_some()
        {
            return Err(protocol_error());
        }
        Ok(value)
    }

    pub(crate) async fn read_native_turn_timing(
        &self,
        session: Uuid,
        turn: Uuid,
    ) -> Result<super::schedules::timing_generated::NativeTurnTiming, HostBridgeError> {
        require_non_nil(session)?;
        require_non_nil(turn)?;
        let response = self
            .authorized_request(
                Method::GET,
                &format!("/v1/agent-sessions/{session}/turns/{turn}/timing"),
            )
            .await?
            .timeout(Duration::from_secs(3))
            .send()
            .await
            .map_err(|_| transport_error())?;
        if response.status() != StatusCode::OK {
            return Err(parse_rejection(response).await);
        }
        validate_no_store(response.headers())?;
        let bytes = read_limited(response, 8 * 1024).await?;
        let value: super::schedules::timing_generated::NativeTurnTiming =
            serde_json::from_slice(&bytes).map_err(|_| protocol_error())?;
        if value.agent_session_id != session.to_string() || value.turn_id != turn.to_string() {
            return Err(protocol_error());
        }
        Ok(value)
    }
    pub async fn open_native_event_stream(
        &self,
        session_id: Uuid,
        cursor: Option<HostEventCursor>,
    ) -> Result<HostEventStream, HostBridgeError> {
        self.open_event_stream(session_id, cursor, 13).await
    }
    pub(super) fn from_connection(connection: HostConnection) -> Result<Self, HostBridgeError> {
        if connection.port == 0
            || !connection.token_path.is_absolute()
            || parse_required_uuid(&connection.instance_nonce).is_err()
        {
            return Err(configuration_error());
        }
        let origin = Url::parse(&format!("http://127.0.0.1:{}/", connection.port))
            .map_err(|_| configuration_error())?;
        if origin.scheme() != "http"
            || origin.host_str() != Some("127.0.0.1")
            || origin.port() != Some(connection.port)
            || origin.username() != ""
            || origin.password().is_some()
        {
            return Err(configuration_error());
        }
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .tcp_nodelay(true)
            .build()
            .map_err(|_| configuration_error())?;
        Ok(Self {
            market_control: None,
            model_profile: None,
            schedule_admission: None,
            draft_admission: None,
            delivery_admission: None,
            lifecycle: super::lifecycle::Lifecycle::default(),
            origin,
            token_path: connection.token_path,
            expected_nonce: connection.instance_nonce,
            client,
        })
    }

    pub(crate) fn with_market_control(
        mut self,
        control: Option<super::connectors::control::MarketControl>,
    ) -> Self {
        self.market_control = control;
        self
    }

    pub(crate) fn market_control(&self) -> Option<super::connectors::control::MarketControl> {
        self.market_control
            .clone()
            .filter(|control| control.is_open())
    }

    pub(crate) fn with_lifecycle(mut self, lifecycle: super::lifecycle::Lifecycle) -> Self {
        self.lifecycle = lifecycle;
        self
    }

    pub(crate) fn with_delivery_admission(&self, admission: super::delivery::Admission) -> Self {
        let mut bridge = self.clone();
        bridge.delivery_admission = Some(admission);
        bridge
    }
    pub(crate) fn with_schedule_admission(
        &self,
        admission: super::schedules::dispatch::Admission,
    ) -> Self {
        let mut bridge = self.clone();
        bridge.schedule_admission = Some(admission);
        bridge
    }
    pub(crate) fn with_draft_admission(
        &self,
        admission: super::schedules::draft_admission::Admission,
    ) -> Self {
        let mut bridge = self.clone();
        bridge.schedule_admission = None;
        bridge.draft_admission = Some(admission);
        bridge
    }
    pub(crate) fn scheduled_permission_mode(&self) -> Option<super::runtime_permissions::PermissionMode> {
        self.schedule_admission.as_ref().map(|a| a.context.permission_mode)
    }
    pub(crate) fn is_schedule_admitted(&self) -> bool {
        self.schedule_admission.is_some()
    }

    pub(crate) fn instance_nonce(&self) -> &str {
        &self.expected_nonce
    }

    pub async fn start_session(
        &self,
        task_id: Uuid,
        cwd: &Path,
        trace: &HostTrace,
    ) -> Result<HostSession, HostBridgeError> {
        require_non_nil(task_id)?;
        validate_trace(trace)?;
        if !cwd.is_absolute() {
            return Err(configuration_error());
        }
        let cwd = cwd.to_str().ok_or_else(configuration_error)?;
        if cwd.is_empty() || cwd.contains('\0') {
            return Err(configuration_error());
        }
        let response = self
            .send_json(
                Method::POST,
                &format!("/v1/tasks/{task_id}/agent-sessions"),
                &StartSessionRequest { trace, cwd },
            )
            .await?;
        parse_session_response_for_model(
            response,
            StatusCode::CREATED,
            self.model_profile.as_deref(),
        )
        .await
    }

    pub async fn resume_session(
        &self,
        session_id: Uuid,
        trace: &HostTrace,
    ) -> Result<HostSession, HostBridgeError> {
        require_non_nil(session_id)?;
        validate_trace(trace)?;
        let response = self
            .send_json(
                Method::POST,
                &format!("/v1/agent-sessions/{session_id}/resume"),
                &TraceRequest { trace },
            )
            .await?;
        parse_session_response_for_model(response, StatusCode::OK, self.model_profile.as_deref())
            .await
    }

    pub async fn get_session(&self, session_id: Uuid) -> Result<HostSession, HostBridgeError> {
        require_non_nil(session_id)?;
        let response = self
            .authorized_request(Method::GET, &format!("/v1/agent-sessions/{session_id}"))
            .await?
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| transport_error())?;
        parse_session_response_for_model(response, StatusCode::OK, self.model_profile.as_deref())
            .await
    }

    pub async fn start_turn(
        &self,
        session_id: Uuid,
        input: &str,
        trace: &HostTrace,
    ) -> Result<Uuid, HostBridgeError> {
        require_non_nil(session_id)?;
        validate_trace(trace)?;
        if input.trim().is_empty() || input.len() > MAX_JSON_BYTES || input.contains('\0') {
            return Err(protocol_error());
        }
        let response = self
            .send_json(
                Method::POST,
                &format!("/v1/agent-sessions/{session_id}/turns"),
                &StartTurnRequest { trace, input },
            )
            .await?;
        let response = expect_json_status(response, StatusCode::ACCEPTED).await?;
        let wire: StartTurnResponse =
            serde_json::from_slice(&response).map_err(|_| protocol_error())?;
        parse_required_uuid(&wire.turn_id)
    }

    pub async fn start_turn_v2(
        &self,
        session_id: Uuid,
        operation_id: Uuid,
        content_blocks: &[HostTurnInputBlock],
        trace: &HostTrace,
    ) -> Result<Uuid, HostBridgeError> {
        require_non_nil(session_id)?;
        require_non_nil(operation_id)?;
        validate_trace(trace)?;
        validate_turn_v2_blocks(content_blocks)?;
        let response = self
            .send_json_with_limit(
                Method::POST,
                &format!("/v2/agent-sessions/{session_id}/turns"),
                &StartTurnV2Request {
                    operation_id,
                    trace,
                    content_blocks,
                },
                MAX_TURN_V2_JSON_BYTES,
            )
            .await?;
        if response.status() != StatusCode::ACCEPTED {
            return Err(parse_rejection(response).await);
        }
        let response = read_json_body(response)
            .await
            .map_err(|_| accepted_response_invalid())?;
        let wire: StartTurnResponse =
            serde_json::from_slice(&response).map_err(|_| accepted_response_invalid())?;
        parse_required_uuid(&wire.turn_id).map_err(|_| accepted_response_invalid())
    }

    pub async fn start_permission_turn(
        &self,
        session_id: Uuid,
        operation_id: Uuid,
        content_blocks: &[HostTurnInputBlock],
        trace: &HostTrace,
        mode: super::runtime_permissions::PermissionMode,
    ) -> Result<Uuid, HostBridgeError> {
        require_non_nil(session_id)?;
        require_non_nil(operation_id)?;
        validate_trace(trace)?;
        validate_turn_v2_blocks(content_blocks)?;
        let turn = StartTurnV2Request {
            operation_id,
            trace,
            content_blocks,
        };
        let response = self
            .send_json_with_limit(
                Method::POST,
                &format!("/v1/agent-sessions/{session_id}/permission-turns"),
                &serde_json::json!({"permission_mode": mode, "turn": turn}),
                MAX_TURN_V2_JSON_BYTES,
            )
            .await?;
        if response.status() != StatusCode::ACCEPTED {
            return Err(parse_rejection(response).await);
        }
        let bytes = read_json_body(response)
            .await
            .map_err(|_| accepted_response_invalid())?;
        let wire: StartTurnResponse =
            serde_json::from_slice(&bytes).map_err(|_| accepted_response_invalid())?;
        parse_required_uuid(&wire.turn_id).map_err(|_| accepted_response_invalid())
    }

    pub async fn prepare_mcp_permission_scope(
        &self,
        mode: super::runtime_permissions::PermissionMode,
    ) -> Result<super::native_conversation_generated::McpPermissionScopeResult, HostBridgeError>
    {
        let response = self
            .send_json(
                Method::POST,
                "/v2/runtime-mcp/permission-scope",
                &serde_json::json!({"mode":mode}),
            )
            .await?;
        if response.status() != StatusCode::OK {
            return Err(parse_rejection(response).await);
        }
        let bytes = read_json_body(response).await?;
        let result: super::native_conversation_generated::McpPermissionScopeResult =
            serde_json::from_slice(&bytes).map_err(|_| protocol_error())?;
        if mode != super::runtime_permissions::PermissionMode::Ask && result.active {
            return Err(protocol_error());
        }
        Ok(result)
    }

    pub async fn runtime_approvals(
        &self,
        session_id: Uuid,
    ) -> Result<super::runtime_permissions::RuntimeApprovalSnapshot, HostBridgeError> {
        self.runtime_approval_snapshot(session_id, false).await
    }

    pub async fn runtime_approval_snapshot(
        &self,
        session_id: Uuid,
        include_choices: bool,
    ) -> Result<super::runtime_permissions::RuntimeApprovalSnapshot, HostBridgeError> {
        require_non_nil(session_id)?;
        let versions: &[u8] = if include_choices { &[4, 3, 2] } else { &[2] };
        for &version in versions {
            let mut request = self
                .authorized_request(
                    Method::GET,
                    &format!("/v{version}/agent-sessions/{session_id}/runtime-approvals"),
                )
                .await?;
            if version == 4 {
                request = request.query(&[("includePresentation", "true")]);
            }
            let response = request
                .timeout(REQUEST_TIMEOUT)
                .send()
                .await
                .map_err(|_| transport_error())?;
            if version > 2 && response.status() == StatusCode::NOT_FOUND {
                continue; // Older Host: read its original snapshot, without a broader choice.
            }
            if response.status() != StatusCode::OK {
                return Err(parse_rejection(response).await);
            }
            let bytes = read_json_body(response).await?;
            let snapshot: super::runtime_permissions::RuntimeApprovalSnapshot =
                serde_json::from_slice(&bytes).map_err(|_| protocol_error())?;
            if snapshot.command_prefixes.is_some() != (version >= 3) || snapshot.native_choices.is_some() != (version == 4) {
                return Err(protocol_error());
            }
            snapshot.validate().map_err(|_| protocol_error())?;
            return Ok(snapshot);
        }
        Err(protocol_error())
    }

    pub async fn decide_runtime_approval(
        &self,
        session_id: Uuid,
        approval_id: Uuid,
        decision: &str,
    ) -> Result<super::runtime_permissions::RuntimeApproval, HostBridgeError> {
        require_non_nil(session_id)?;
        require_non_nil(approval_id)?;
        let version = match decision {
            "approve_once" | "reject" | "cancel" => 2,
            "approve_similar" => 3,
            option if super::runtime_permissions::native_choice_handle(option) => 4,
            _ => return Err(protocol_error()),
        };
        let response = self
            .send_json(
                Method::POST,
                &format!("/v{version}/agent-sessions/{session_id}/runtime-approvals/{approval_id}"),
                &serde_json::json!({"decision":decision}),
            )
            .await?;
        if response.status() != StatusCode::OK {
            return Err(parse_rejection(response).await);
        }
        let bytes = read_json_body(response).await?;
        let value: super::runtime_permissions::RuntimeApproval =
            serde_json::from_slice(&bytes).map_err(|_| protocol_error())?;
        super::runtime_permissions::RuntimeApprovalSnapshot {
            requests: vec![value.clone()],
            ..Default::default()
        }
        .validate()
        .map_err(|_| protocol_error())?;
        if value.id != approval_id
            || (decision == "approve_similar"
                && (value.kind != "command" || value.status != "approved"))
        {
            return Err(protocol_error());
        }
        Ok(value)
    }

    pub async fn interrupt_turn(
        &self,
        session_id: Uuid,
        turn_id: Uuid,
        trace: &HostTrace,
    ) -> Result<(), HostBridgeError> {
        require_non_nil(session_id)?;
        require_non_nil(turn_id)?;
        validate_trace(trace)?;
        let response = self
            .send_json(
                Method::POST,
                &format!("/v1/agent-sessions/{session_id}/turns/{turn_id}/interrupt"),
                &TraceRequest { trace },
            )
            .await?;
        if response.status() != StatusCode::NO_CONTENT {
            return Err(parse_rejection(response).await);
        }
        validate_no_store(response.headers())?;
        let body = read_limited(response, 1).await?;
        if !body.is_empty() {
            return Err(protocol_error());
        }
        Ok(())
    }

    pub async fn cleanup_session(
        &self,
        session_id: Uuid,
        operation_id: Uuid,
        trace: &HostTrace,
    ) -> Result<HostCleanupOutcome, HostBridgeError> {
        require_non_nil(session_id)?;
        require_non_nil(operation_id)?;
        validate_trace(trace)?;
        let response = self
            .send_json(
                Method::POST,
                &format!("/v2/agent-sessions/{session_id}/cleanup-operations"),
                &CleanupRequest {
                    operation_id,
                    trace,
                },
            )
            .await?;
        match response.status() {
            StatusCode::OK => {
                let body = read_json_body(response).await?;
                let wire: CleanupCompleteResponse =
                    serde_json::from_slice(&body).map_err(|_| protocol_error())?;
                let response_operation = parse_required_uuid(&wire.operation_id)?;
                if response_operation != operation_id
                    || wire.outcome != "complete"
                    || parse_cleanup_surface(&wire.surfaces.runtime_thread_tree)?
                        != super::host_domain::HostCleanupSurfaceStatus::Complete
                    || parse_cleanup_surface(&wire.surfaces.host_mapping)?
                        != super::host_domain::HostCleanupSurfaceStatus::Complete
                    || parse_cleanup_surface(&wire.surfaces.host_replay)?
                        != super::host_domain::HostCleanupSurfaceStatus::Complete
                {
                    return Err(protocol_error());
                }
                Ok(HostCleanupOutcome::Complete { operation_id })
            }
            StatusCode::CONFLICT => {
                let body = read_json_body(response).await?;
                if let Ok(wire) = serde_json::from_slice::<CleanupIncompleteResponse>(&body) {
                    let response_operation = parse_required_uuid(&wire.operation_id)?;
                    validate_error_message(&wire.error.message)?;
                    if response_operation != operation_id
                        || wire.outcome != "incomplete"
                        || wire.error.code != "cleanup_incomplete"
                    {
                        return Err(protocol_error());
                    }
                    return Ok(HostCleanupOutcome::Incomplete {
                        operation_id,
                        surfaces: HostCleanupSurfaces {
                            runtime_thread_tree: parse_cleanup_surface(
                                &wire.surfaces.runtime_thread_tree,
                            )?,
                            host_mapping: parse_cleanup_surface(&wire.surfaces.host_mapping)?,
                            host_replay: parse_cleanup_surface(&wire.surfaces.host_replay)?,
                        },
                        reason: parse_cleanup_reason(&wire.error.reason_code)?,
                    });
                }
                Err(parse_rejection_body(StatusCode::CONFLICT, &body))
            }
            _ => Err(parse_rejection(response).await),
        }
    }

    async fn open_event_stream(
        &self,
        session_id: Uuid,
        cursor: Option<HostEventCursor>,
        schema_version: u8,
    ) -> Result<HostEventStream, HostBridgeError> {
        require_non_nil(session_id)?;
        if !matches!(schema_version, 2..=13) {
            return Err(protocol_error());
        }
        let path = format!("/v{schema_version}/agent-sessions/{session_id}/events");
        let path = if schema_version == 13 {
            path
        } else {
            format!("{path}?event_schema_version={schema_version}")
        };
        let mut request = self.authorized_request(Method::GET, &path).await?;
        if schema_version == 13 {
            request = request.header("X-Yijie-Search-Receipt", "2")
                .header("X-Yijie-Web-Source-Titles", "1");
        }
        if let Some(cursor) = cursor {
            let value = HeaderValue::from_str(&format!("{}:{}", cursor.stream_id, cursor.sequence))
                .map_err(|_| protocol_error())?;
            request = request.header("Last-Event-ID", value);
        }
        let response = request.send().await.map_err(|_| transport_error())?;
        if response.status() != StatusCode::OK {
            return Err(parse_rejection(response).await);
        }
        validate_no_store(response.headers())?;
        if header_text(response.headers(), CONTENT_TYPE)? != "text/event-stream"
            || header_text_name(response.headers(), "X-Accel-Buffering")? != "no"
            || header_text_name(response.headers(), "X-Yijie-Event-Schema-Version")?
                != schema_version.to_string()
        {
            return Err(protocol_error());
        }
        let stream_id = parse_required_uuid(header_text_name(
            response.headers(),
            "X-Yijie-Event-Stream-ID",
        )?)?;
        let last_sequence = match cursor {
            Some(cursor) if cursor.stream_id == stream_id => cursor.sequence,
            Some(_) => return Err(protocol_error()),
            None => 0,
        };
        Ok(HostEventStream {
            response,
            decoder: SseDecoder::new(stream_id, last_sequence, schema_version),
            idle_timeout: (schema_version >= 4).then_some(EVENT_STREAM_IDLE_TIMEOUT),
            finished: false,
        })
    }

    pub async fn open_event_stream_v2(
        &self,
        session_id: Uuid,
        cursor: Option<HostEventCursor>,
    ) -> Result<HostEventStream, HostBridgeError> {
        self.open_event_stream(session_id, cursor, 2).await
    }

    pub async fn open_event_stream_v3(
        &self,
        session_id: Uuid,
        cursor: Option<HostEventCursor>,
    ) -> Result<HostEventStream, HostBridgeError> {
        self.open_event_stream(
            session_id,
            cursor,
            if super::artifact_media::extended_file_outputs_enabled()
                || super::document_runtime::enabled()
            {
                12
            } else if super::artifact_media::enabled() {
                9
            } else {
                3
            },
        )
        .await
    }

    pub async fn open_event_stream_v4(
        &self,
        session_id: Uuid,
        cursor: Option<HostEventCursor>,
    ) -> Result<HostEventStream, HostBridgeError> {
        self.open_event_stream(session_id, cursor, 4).await
    }

    pub async fn open_event_stream_v5(
        &self,
        session_id: Uuid,
        cursor: Option<HostEventCursor>,
    ) -> Result<HostEventStream, HostBridgeError> {
        self.open_event_stream(session_id, cursor, 5).await
    }

    pub async fn open_event_stream_v6(
        &self,
        session_id: Uuid,
        cursor: Option<HostEventCursor>,
    ) -> Result<HostEventStream, HostBridgeError> {
        self.open_event_stream(session_id, cursor, 6).await
    }

    pub async fn pending_approvals_v6(
        &self,
        session_id: Uuid,
    ) -> Result<HostPendingApprovalSnapshot, HostBridgeError> {
        require_non_nil(session_id)?;
        let response = self
            .authorized_request(
                Method::GET,
                &format!("/v6/agent-sessions/{session_id}/approvals/pending"),
            )
            .await?
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| transport_error())?;
        let body = expect_json_status(response, StatusCode::OK).await?;
        decode_pending_approval_snapshot_v6(&body, session_id)
    }

    pub async fn decide_approval_v6(
        &self,
        session_id: Uuid,
        approval_request_id: Uuid,
        decision_id: Uuid,
        expected_stream_id: Uuid,
        decision: HostApprovalDecision,
    ) -> Result<ApprovalDecisionResult, HostBridgeError> {
        require_non_nil(session_id)?;
        require_non_nil(approval_request_id)?;
        require_non_nil(decision_id)?;
        require_non_nil(expected_stream_id)?;
        let response = self
            .send_json(
                Method::POST,
                &format!(
                    "/v6/agent-sessions/{session_id}/approvals/{approval_request_id}/decision"
                ),
                &ApprovalDecisionRequest {
                    schema_version: SOURCE_SCHEMA_VERSION,
                    decision_id,
                    expected_stream_id,
                    expected_revision: 1,
                    decision: decision.as_str(),
                },
            )
            .await?;
        if response.status() != StatusCode::OK {
            return Err(parse_approval_rejection_v6(response).await);
        }
        let body = read_json_body(response).await?;
        decode_approval_decision_response_v6(
            &body,
            approval_request_id,
            decision_id,
            expected_stream_id,
            decision,
        )
    }

    pub(crate) async fn list_managed_skills(&self) -> Result<HostSkillSnapshot, HostBridgeError> {
        let response = self
            .authorized_request(Method::GET, "/v1/skills")
            .await?
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| transport_error())?;
        if response.status() != StatusCode::OK {
            return Err(parse_skill_rejection(response).await);
        }
        let body = read_json_body(response).await?;
        let wire: SkillListResponse =
            serde_json::from_slice(&body).map_err(|_| protocol_error())?;
        if wire.schema_version != 1 {
            return Err(protocol_error());
        }
        validate_skill_snapshot(&wire.catalog_revision, &wire.scanned_at, &wire.skills)?;
        Ok(HostSkillSnapshot {
            catalog_revision: wire.catalog_revision,
            scanned_at: wire.scanned_at,
            skills: wire.skills,
        })
    }

    pub(crate) async fn scan_managed_skills(
        &self,
        operation_id: Uuid,
        reason: &str,
    ) -> Result<HostSkillSnapshot, HostBridgeError> {
        require_non_nil(operation_id)?;
        if !matches!(
            reason,
            "startup"
                | "page_open"
                | "app_upgrade"
                | "window_resume"
                | "directory_changed"
                | "user_retry"
        ) {
            return Err(protocol_error());
        }
        let response = self
            .send_json(
                Method::POST,
                "/v1/skills/scan-operations",
                &SkillScanRequest {
                    operation_id,
                    reason,
                },
            )
            .await?;
        if response.status() != StatusCode::OK {
            return Err(parse_skill_rejection(response).await);
        }
        let body = read_json_body(response).await?;
        let wire: SkillScanResponse =
            serde_json::from_slice(&body).map_err(|_| protocol_error())?;
        if parse_required_uuid(&wire.operation_id)? != operation_id || wire.outcome != "complete" {
            return Err(protocol_error());
        }
        validate_skill_snapshot(&wire.catalog_revision, &wire.scanned_at, &wire.skills)?;
        Ok(HostSkillSnapshot {
            catalog_revision: wire.catalog_revision,
            scanned_at: wire.scanned_at,
            skills: wire.skills,
        })
    }

    pub(crate) async fn install_managed_skill(
        &self,
        skill_id: &str,
        operation_id: Uuid,
        expected_version: &str,
        expected_archive_sha256: &str,
        catalog_revision: &str,
    ) -> Result<HostManagedSkill, HostBridgeError> {
        validate_skill_request_identity(skill_id, operation_id)?;
        if !valid_semantic_version(expected_version)
            || !valid_sha256(expected_archive_sha256)
            || !valid_sha256(catalog_revision)
        {
            return Err(protocol_error());
        }
        let response = self
            .send_json(
                Method::POST,
                &format!("/v1/skills/{skill_id}/install-operations"),
                &SkillInstallRequest {
                    operation_id,
                    expected_version,
                    expected_archive_sha256,
                    catalog_revision,
                },
            )
            .await?;
        parse_skill_mutation_response(response, operation_id, skill_id).await
    }

    pub(crate) async fn set_managed_skill_enabled(
        &self,
        skill_id: &str,
        operation_id: Uuid,
        enabled: bool,
    ) -> Result<HostManagedSkill, HostBridgeError> {
        validate_skill_request_identity(skill_id, operation_id)?;
        let response = self
            .send_json(
                Method::PUT,
                &format!("/v1/skills/{skill_id}/enabled"),
                &SkillEnabledRequest {
                    operation_id,
                    enabled,
                },
            )
            .await?;
        parse_skill_mutation_response(response, operation_id, skill_id).await
    }

    pub(crate) async fn uninstall_managed_skill(
        &self,
        skill_id: &str,
        operation_id: Uuid,
    ) -> Result<HostManagedSkill, HostBridgeError> {
        validate_skill_request_identity(skill_id, operation_id)?;
        let response = self
            .send_json(
                Method::POST,
                &format!("/v1/skills/{skill_id}/uninstall-operations"),
                &SkillUninstallRequest { operation_id },
            )
            .await?;
        parse_skill_mutation_response(response, operation_id, skill_id).await
    }

    pub async fn download_artifact(
        &self,
        manifest: &ArtifactManifest,
    ) -> Result<DownloadedArtifact, HostBridgeError> {
        manifest.validate().map_err(|_| protocol_error())?;
        let content = self
            .download_artifact_resource(
                &manifest.content_href,
                Some((&manifest.media_type, manifest.size_bytes, &manifest.sha256)),
                MAX_ARTIFACT_BYTES.min(match manifest.kind {
                    ArtifactKind::Image => MAX_IMAGE_BYTES,
                    ArtifactKind::Video | ArtifactKind::File | ArtifactKind::Report => {
                        MAX_ARTIFACT_BYTES
                    }
                }),
            )
            .await?;
        let poster = match manifest.poster_href.as_deref() {
            Some(href) => Some(
                self.download_artifact_resource(href, None, MAX_IMAGE_BYTES)
                    .await?,
            ),
            None => None,
        };
        Ok(DownloadedArtifact { content, poster })
    }

    pub async fn acknowledge_artifact(
        &self,
        manifest: &ArtifactManifest,
        commit: &ArtifactCommit,
        local_committed_at: &str,
    ) -> Result<ArtifactAcknowledgement, HostBridgeError> {
        manifest.validate().map_err(|_| protocol_error())?;
        if commit.artifact_id != manifest.artifact_id
            || commit.ack_id.is_nil()
            || !valid_rfc3339_utc(local_committed_at)
        {
            return Err(protocol_error());
        }
        let response = self
            .send_json(
                Method::POST,
                &format!(
                    "/v3/agent-sessions/{}/artifacts/{}/ack",
                    manifest.agent_session_id, manifest.artifact_id
                ),
                &ArtifactAcknowledgementRequest {
                    ack_id: commit.ack_id,
                    size_bytes: manifest.size_bytes,
                    sha256: &manifest.sha256,
                    local_committed_at,
                },
            )
            .await?;
        let body = expect_json_status(response, StatusCode::OK).await?;
        let wire: ArtifactAcknowledgementResponse =
            serde_json::from_slice(&body).map_err(|_| protocol_error())?;
        if wire.artifact_id != manifest.artifact_id
            || wire.ack_id != commit.ack_id
            || wire.status != "acknowledged"
            || !matches!(wire.cleanup_status.as_str(), "pending" | "completed")
            || !valid_rfc3339_utc(&wire.acknowledged_at)
        {
            return Err(protocol_error());
        }
        Ok(ArtifactAcknowledgement {
            artifact_id: wire.artifact_id,
            ack_id: wire.ack_id,
            acknowledged_at: wire.acknowledged_at,
        })
    }

    async fn download_artifact_resource(
        &self,
        href: &str,
        expected: Option<(&str, usize, &str)>,
        maximum: usize,
    ) -> Result<DownloadedResource, HostBridgeError> {
        if !href.starts_with("/v3/agent-sessions/") || href.contains('?') {
            return Err(protocol_error());
        }
        let response = self
            .authorized_request(Method::GET, href)
            .await?
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| transport_error())?;
        if response.status() != StatusCode::OK {
            return Err(parse_rejection(response).await);
        }
        validate_no_store(response.headers())?;
        let media_type = header_text(response.headers(), CONTENT_TYPE)?.to_owned();
        let size_bytes = header_text(response.headers(), CONTENT_LENGTH)?
            .parse::<usize>()
            .ok()
            .filter(|value| (1..=maximum).contains(value))
            .ok_or_else(protocol_error)?;
        let etag = header_text(response.headers(), ETAG)?;
        let sha256 = etag
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .filter(|value| valid_sha256(value))
            .ok_or_else(protocol_error)?
            .to_owned();
        let disposition = header_text(response.headers(), CONTENT_DISPOSITION)?;
        if disposition.is_empty()
            || disposition.len() > 512
            || disposition.contains('/')
            || disposition.contains('\\')
            || header_text(response.headers(), ACCEPT_RANGES)? != "bytes"
            || header_text_name(response.headers(), "X-Content-Type-Options")? != "nosniff"
        {
            return Err(protocol_error());
        }
        if let Some((expected_media_type, expected_size, expected_sha256)) = expected {
            if media_type != expected_media_type
                || size_bytes != expected_size
                || sha256 != expected_sha256
            {
                return Err(protocol_error());
            }
        } else if !matches!(
            media_type.as_str(),
            "image/png" | "image/jpeg" | "image/webp"
        ) {
            return Err(protocol_error());
        }
        let bytes = read_limited(response, maximum).await?;
        if bytes.len() != size_bytes || format!("{:x}", Sha256::digest(&bytes)) != sha256 {
            return Err(protocol_error());
        }
        if expected.is_none() && validate_image_content(&media_type, &bytes).is_err() {
            return Err(protocol_error());
        }
        Ok(DownloadedResource {
            media_type,
            size_bytes,
            sha256,
            bytes,
        })
    }

    async fn send_json<T: Serialize + ?Sized>(
        &self,
        method: Method,
        path_and_query: &str,
        payload: &T,
    ) -> Result<Response, HostBridgeError> {
        self.send_json_with_limit(method, path_and_query, payload, MAX_JSON_BYTES)
            .await
    }

    async fn send_json_with_limit<T: Serialize + ?Sized>(
        &self,
        method: Method,
        path_and_query: &str,
        payload: &T,
        limit: usize,
    ) -> Result<Response, HostBridgeError> {
        let body = serde_json::to_vec(payload).map_err(|_| protocol_error())?;
        if body.len() > limit {
            return Err(protocol_error());
        }
        let request = self.authorized_request(method, path_and_query).await?;
        if let Some(admission) = &self.schedule_admission {
            admission
                .begin(self, path_and_query, &body)
                .await
                .map_err(|_| HostBridgeError::new(HostBridgeErrorKind::NotReady))?;
        }
        if path_and_query.starts_with("/v1/scheduled-plan-draft-sessions") {
            self.draft_admission
                .as_ref()
                .ok_or_else(|| HostBridgeError::new(HostBridgeErrorKind::NotReady))?
                .begin(self, path_and_query, &body)
                .await
                .map_err(|_| HostBridgeError::new(HostBridgeErrorKind::NotReady))?;
        }
        if let Some(admission) = &self.delivery_admission {
            admission
                .begin(path_and_query, self.model_profile.as_deref(), &body)
                .await
                .map_err(|_| HostBridgeError::new(HostBridgeErrorKind::NotReady))?;
        }
        request
            .header(CONTENT_TYPE, "application/json")
            .timeout(REQUEST_TIMEOUT)
            .body(body)
            .send()
            .await
            .map_err(|_| transport_error())
    }

    async fn authorized_request(
        &self,
        method: Method,
        path_and_query: &str,
    ) -> Result<reqwest::RequestBuilder, HostBridgeError> {
        let execution = method != Method::GET
            && (path_and_query.ends_with("/turns")
                || path_and_query.ends_with("/permission-turns")
                || path_and_query.ends_with("/agent-sessions")
                || path_and_query.ends_with("/interrupt")
                || path_and_query.ends_with("/model")
                || (path_and_query.starts_with("/v2/model-chat/agent-sessions/")
                    && path_and_query.contains("/model-operations/")
                    && path_and_query.ends_with("/recover"))
                || path_and_query.starts_with("/v1/scheduled-plan-draft-sessions")
                || path_and_query == "/v1/market-chat/submissions");
        let permit = if execution {
            Some(
                self.lifecycle
                    .permit()
                    .map_err(|_| HostBridgeError::new(HostBridgeErrorKind::NotReady))?,
            )
        } else {
            None
        };
        self.ensure_ready().await?;
        let mapped = self
            .model_profile
            .as_ref()
            .and_then(|_| models::route(path_and_query));
        let mut request = self
            .bearer_request(method, mapped.as_deref().unwrap_or(path_and_query))
            .await?;
        request = request
            .header("X-Yijie-Publication", "2")
            .header("X-Yijie-Publication-Preview", "1");
        if let Some(profile) = &self.model_profile {
            request = request.header("X-Yijie-Model-Profile", profile);
        }
        if let Some(epoch) = permit {
            self.lifecycle
                .validate(epoch)
                .map_err(|_| HostBridgeError::new(HostBridgeErrorKind::NotReady))?;
        }
        Ok(request)
    }

    async fn bearer_request(
        &self,
        method: Method,
        path_and_query: &str,
    ) -> Result<reqwest::RequestBuilder, HostBridgeError> {
        let token_path = self.token_path.clone();
        let token = tokio::task::spawn_blocking(move || load_owner_token(&token_path))
            .await
            .map_err(|_| token_error())??;
        let mut authorization = Zeroizing::new(String::with_capacity(7 + token.expose().len()));
        authorization.push_str("Bearer ");
        authorization.push_str(token.expose());
        let authorization =
            HeaderValue::from_str(authorization.as_str()).map_err(|_| token_error())?;
        Ok(self
            .client
            .request(method, self.exact_url(path_and_query)?)
            .header(AUTHORIZATION, authorization))
    }

    // Exact recovery GETs are storage-only and must work while Runtime is unavailable.
    async fn recovery_get<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<Option<T>, HostBridgeError> {
        let response = self
            .client
            .get(self.exact_url("/healthz")?)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| transport_error())?;
        if header_text_name(response.headers(), "X-Yijie-Host-Instance-Nonce")?
            != self.expected_nonce
        {
            return Err(instance_error());
        }
        let body = expect_json_status(response, StatusCode::OK).await?;
        let health: serde_json::Value =
            serde_json::from_slice(&body).map_err(|_| protocol_error())?;
        if health.as_object().is_none_or(|v| v.len() != 2)
            || health["service"] != "yijie-agent-host"
            || health["status"] != "ok"
        {
            return Err(protocol_error());
        }
        let response = self
            .bearer_request(Method::GET, path)
            .await?
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| transport_error())?;
        validate_no_store(response.headers())?;
        if header_text(response.headers(), CONTENT_TYPE)? != "application/json" {
            return Err(protocol_error());
        }
        let status = response.status();
        let body = read_limited(response, 4096).await?;
        if status == StatusCode::NOT_FOUND {
            #[cfg(feature = "kimi-k31-pro-candidate")]
            if path.starts_with("/v2/model-chat/agent-sessions/")
                && path.contains("/model-operations/")
            {
                let error: super::models_generated::Error =
                    serde_json::from_slice(&body).map_err(|_| protocol_error())?;
                if error.schema_version != 2
                    || error.code != super::models_generated::ErrorCode::NotFound
                {
                    return Err(protocol_error());
                }
                return Ok(None);
            }
            if path.starts_with("/v1/scheduled-plan-draft-session-mappings/") {
                let value: serde_json::Value =
                    serde_json::from_slice(&body).map_err(|_| protocol_error())?;
                if !super::schedules::drafts::valid_wire("Error", &value)
                    || value["code"] != "not_found"
                {
                    return Err(protocol_error());
                }
                return Ok(None);
            }
            let error: super::schedules::recovery_generated::RecoveryError =
                serde_json::from_slice(&body).map_err(|_| protocol_error())?;
            if error.error.code!=super::schedules::recovery_generated::RecoveryErrorErrorCode::RecoveryRecordNotFound{return Err(protocol_error())}
            return Ok(None);
        }
        if status != StatusCode::OK {
            return Err(HostBridgeError::new(HostBridgeErrorKind::NotReady));
        }
        serde_json::from_slice(&body)
            .map(Some)
            .map_err(|_| protocol_error())
    }
    pub(crate) async fn schedule_session_mapping(
        &self,
        task: Uuid,
    ) -> Result<Option<super::schedules::recovery_generated::SessionMapping>, HostBridgeError> {
        require_non_nil(task)?;
        let value: Option<super::schedules::recovery_generated::SessionMapping> = self
            .recovery_get(&format!("/v1/tasks/{task}/agent-session-mapping"))
            .await?;
        if let Some(v) = &value {
            if v.task_id != task.to_string()
                || v.responding_host_instance_id
                    .as_deref()
                    .is_some_and(|n| n != self.expected_nonce)
            {
                return Err(instance_error());
            }
        }
        Ok(value)
    }
    pub(crate) async fn schedule_turn_operation(
        &self,
        session: Uuid,
        operation: Uuid,
    ) -> Result<Option<super::schedules::recovery_generated::TurnOperationResult>, HostBridgeError>
    {
        require_non_nil(session)?;
        require_non_nil(operation)?;
        let value: Option<super::schedules::recovery_generated::TurnOperationResult> = self
            .recovery_get(&format!(
                "/v1/agent-sessions/{session}/turn-operations/{operation}"
            ))
            .await?;
        if let Some(v) = &value {
            if v.agent_session_id != session.to_string()
                || v.operation_id != operation.to_string()
                || v.responding_host_instance_id
                    .as_deref()
                    .is_some_and(|n| n != self.expected_nonce)
            {
                return Err(instance_error());
            }
        }
        Ok(value)
    }

    pub(crate) async fn ensure_ready(&self) -> Result<(), HostBridgeError> {
        let response = self
            .client
            .get(self.exact_url("/readyz")?)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| transport_error())?;
        let nonce = header_text_name(response.headers(), "X-Yijie-Host-Instance-Nonce")
            .map_err(|_| instance_error())?;
        if nonce != self.expected_nonce {
            return Err(instance_error());
        }
        validate_no_store(response.headers())?;
        if header_text(response.headers(), CONTENT_TYPE)? != "application/json" {
            return Err(protocol_error());
        }
        if response.status() != StatusCode::OK {
            let _ = read_limited(response, MAX_JSON_BYTES).await?;
            return Err(HostBridgeError::new(HostBridgeErrorKind::NotReady));
        }
        let body = read_limited(response, 1024).await?;
        let ready: ReadyResponse = serde_json::from_slice(&body).map_err(|_| protocol_error())?;
        if ready.status != "ready" || ready.runtime_state != "ready" {
            return Err(HostBridgeError::new(HostBridgeErrorKind::NotReady));
        }
        Ok(())
    }

    fn exact_url(&self, path_and_query: &str) -> Result<Url, HostBridgeError> {
        if !path_and_query.starts_with('/')
            || path_and_query.starts_with("//")
            || path_and_query.contains('#')
            || path_and_query.contains('\r')
            || path_and_query.contains('\n')
        {
            return Err(configuration_error());
        }
        let mut url = self.origin.clone();
        let (path, query) = match path_and_query.split_once('?') {
            Some((path, query)) if !query.is_empty() && !query.contains('?') => (path, Some(query)),
            Some(_) => return Err(configuration_error()),
            None => (path_and_query, None),
        };
        url.set_path(path);
        url.set_query(query);
        if url.scheme() != "http" || url.host_str() != Some("127.0.0.1") {
            return Err(configuration_error());
        }
        Ok(url)
    }
}

async fn parse_session_response(
    response: Response,
    expected_status: StatusCode,
) -> Result<HostSession, HostBridgeError> {
    let body = expect_json_status(response, expected_status).await?;
    let wire: SessionEnvelope = serde_json::from_slice(&body).map_err(|_| protocol_error())?;
    wire.session.try_into()
}

async fn parse_session_response_for_model(
    response: Response,
    expected_status: StatusCode,
    profile: Option<&str>,
) -> Result<HostSession, HostBridgeError> {
    if profile.is_none() {
        return parse_session_response(response, expected_status).await;
    }
    let body = expect_json_status(response, expected_status).await?;
    let wire: SessionEnvelope = serde_json::from_slice(&body).map_err(|_| protocol_error())?;
    let expected = match profile {
        Some("kimi-k3-max-v1") => ("kimi-k3", "kimi"),
        #[cfg(feature = "kimi-k31-pro-candidate")]
        Some(profile) if super::models::kimi_k31_profile(profile) => ("kimi-k3.1-pro", "kimi"),
        Some("minimax-m3-high-v1") => ("MiniMax-M3", "minimax"),
        _ => return Err(protocol_error()),
    };
    if (
        wire.session.model.as_str(),
        wire.session.model_provider.as_str(),
    ) != expected
    {
        return Err(accepted_response_invalid());
    }
    wire.session.try_into()
}

impl TryFrom<WireSession> for HostSession {
    type Error = HostBridgeError;

    fn try_from(wire: WireSession) -> Result<Self, Self::Error> {
        if wire.cwd.is_empty()
            || !Path::new(&wire.cwd).is_absolute()
            || wire.cwd.contains('\0')
            || wire.created_at.is_empty()
            || wire.created_at.len() > 64
            || wire.updated_at.is_empty()
            || wire.updated_at.len() > 64
        {
            return Err(protocol_error());
        }
        let model_ready = match (wire.model.as_str(), wire.model_provider.as_str()) {
            ("", "") => false,
            ("MiniMax-M3", "minimax") | ("kimi-k3", "kimi") => true,
            #[cfg(feature = "kimi-k31-pro-candidate")]
            ("kimi-k3.1-pro", "kimi") => true,
            _ => return Err(protocol_error()),
        };
        let failure_code = match wire.failure_code.as_str() {
            "" => None,
            "thread_start_failed" => Some(HostSessionFailure::ThreadStartFailed),
            "thread_start_response_invalid" => Some(HostSessionFailure::ThreadStartResponseInvalid),
            "provider_identity_mismatch" => Some(HostSessionFailure::ProviderIdentityMismatch),
            "thread_resume_failed" => Some(HostSessionFailure::ThreadResumeFailed),
            "thread_resume_response_invalid" => {
                Some(HostSessionFailure::ThreadResumeResponseInvalid)
            }
            "turn_start_failed" => Some(HostSessionFailure::TurnStartFailed),
            "turn_start_response_invalid" => Some(HostSessionFailure::TurnStartResponseInvalid),
            _ => return Err(protocol_error()),
        };
        let state = match wire.state.as_str() {
            "starting" => HostSessionState::Starting,
            "idle" => HostSessionState::Idle,
            "active" => HostSessionState::Active,
            "failed" => HostSessionState::Failed,
            _ => return Err(protocol_error()),
        };
        Ok(HostSession {
            task_id: parse_required_uuid(&wire.task_id)?,
            agent_session_id: parse_required_uuid(&wire.agent_session_id)?,
            codex_thread_id: parse_optional_uuid(&wire.codex_thread_id)?,
            active_turn_id: parse_optional_uuid(&wire.active_turn_id)?,
            state,
            cwd: PathBuf::from(wire.cwd),
            model_ready,
            failure_code,
            created_at: wire.created_at,
            updated_at: wire.updated_at,
        })
    }
}

async fn parse_skill_mutation_response(
    response: Response,
    expected_operation_id: Uuid,
    expected_skill_id: &str,
) -> Result<HostManagedSkill, HostBridgeError> {
    if response.status() != StatusCode::OK {
        return Err(parse_skill_rejection(response).await);
    }
    let body = read_json_body(response).await?;
    let wire: SkillMutationResponse =
        serde_json::from_slice(&body).map_err(|_| protocol_error())?;
    if parse_required_uuid(&wire.operation_id)? != expected_operation_id
        || wire.outcome != "complete"
        || wire.skill.id != expected_skill_id
    {
        return Err(protocol_error());
    }
    validate_managed_skill(&wire.skill)?;
    Ok(wire.skill)
}

fn validate_skill_request_identity(
    skill_id: &str,
    operation_id: Uuid,
) -> Result<(), HostBridgeError> {
    require_non_nil(operation_id)?;
    if !valid_skill_id(skill_id) {
        return Err(protocol_error());
    }
    Ok(())
}

fn validate_skill_snapshot(
    catalog_revision: &str,
    scanned_at: &str,
    skills: &[HostManagedSkill],
) -> Result<(), HostBridgeError> {
    if !valid_sha256(catalog_revision) || !valid_rfc3339_utc(scanned_at) || skills.len() > 256 {
        return Err(protocol_error());
    }
    let mut ids = HashSet::with_capacity(skills.len());
    for skill in skills {
        validate_managed_skill(skill)?;
        if !ids.insert(skill.id.as_str()) {
            return Err(protocol_error());
        }
    }
    Ok(())
}

fn validate_managed_skill(skill: &HostManagedSkill) -> Result<(), HostBridgeError> {
    if !valid_skill_id(&skill.id)
        || !valid_runtime_name(&skill.runtime_name)
        || !valid_semantic_version(&skill.version)
        || !matches!(skill.catalog_status.as_str(), "installable" | "blocked")
        || match skill.catalog_status.as_str() {
            "installable" => skill.catalog_blocked_reason.is_some(),
            "blocked" => !skill
                .catalog_blocked_reason
                .as_deref()
                .is_some_and(valid_catalog_blocked_reason),
            _ => true,
        }
        || !matches!(
            skill.maintenance_status.as_str(),
            "maintained" | "unmaintained"
        )
        || !matches!(
            skill.capability_readiness.as_str(),
            "ready" | "degraded" | "blocked"
        )
        || !matches!(
            skill.installation_status.as_str(),
            "not_installed" | "installing" | "installed" | "uninstalling" | "error"
        )
        || !matches!(
            skill.failure_code.as_str(),
            "" | "bundle_missing"
                | "bundle_manifest_invalid"
                | "archive_checksum_mismatch"
                | "archive_unsafe"
                | "archive_too_large"
                | "install_receipt_invalid"
                | "installed_files_missing"
                | "installed_files_corrupt"
                | "capability_unavailable"
                | "runtime_unavailable"
                | "runtime_sync_failed"
                | "install_failed"
                | "uninstall_failed"
                | "scan_failed"
        )
        || (skill.installation_status == "not_installed"
            && (skill.enabled || skill.runtime_visible))
        || (skill.runtime_visible && (!skill.enabled || skill.installation_status != "installed"))
    {
        return Err(protocol_error());
    }
    Ok(())
}

fn valid_catalog_blocked_reason(value: &str) -> bool {
    matches!(
        value,
        "source_unverified"
            | "license_unverified"
            | "distribution_not_authorized"
            | "security_review_pending"
            | "capability_unavailable"
            | "maintenance_ended"
    )
}

fn valid_skill_id(value: &str) -> bool {
    if !(3..=128).contains(&value.len()) || !value.is_ascii() {
        return false;
    }
    let mut previous_separator = true;
    for (index, byte) in value.bytes().enumerate() {
        let separator = matches!(byte, b'.' | b'-');
        let valid = byte.is_ascii_lowercase() || byte.is_ascii_digit() || separator;
        if !valid || (index == 0 && !byte.is_ascii_lowercase()) || (separator && previous_separator)
        {
            return false;
        }
        previous_separator = separator;
    }
    !previous_separator
}

fn valid_runtime_name(value: &str) -> bool {
    if value.is_empty() || value.len() > 64 || !value.is_ascii() {
        return false;
    }
    let mut previous_dash = true;
    for byte in value.bytes() {
        let dash = byte == b'-';
        if !(byte.is_ascii_lowercase() || byte.is_ascii_digit() || dash) || (dash && previous_dash)
        {
            return false;
        }
        previous_dash = dash;
    }
    !previous_dash
}

fn valid_semantic_version(value: &str) -> bool {
    if value.is_empty() || value.len() > 128 || !value.is_ascii() {
        return false;
    }
    let (without_build, build) = match value.split_once('+') {
        Some((head, tail)) if !tail.is_empty() && !tail.contains('+') => (head, Some(tail)),
        Some(_) => return false,
        None => (value, None),
    };
    let (core, prerelease) = match without_build.split_once('-') {
        Some((head, tail)) if !tail.is_empty() => (head, Some(tail)),
        Some(_) => return false,
        None => (without_build, None),
    };
    let core_parts = core.split('.').collect::<Vec<_>>();
    if core_parts.len() != 3 || !core_parts.into_iter().all(valid_semver_number) {
        return false;
    }
    if let Some(value) = prerelease {
        if !valid_semver_identifiers(value, true) {
            return false;
        }
    }
    build.is_none_or(|value| valid_semver_identifiers(value, false))
}

fn valid_semver_number(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && (value == "0" || !value.starts_with('0'))
}

fn valid_semver_identifiers(value: &str, reject_numeric_leading_zero: bool) -> bool {
    value.split('.').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            && (!reject_numeric_leading_zero
                || !part.bytes().all(|byte| byte.is_ascii_digit())
                || part == "0"
                || !part.starts_with('0'))
    })
}

async fn expect_json_status(
    response: Response,
    expected_status: StatusCode,
) -> Result<Vec<u8>, HostBridgeError> {
    if response.status() != expected_status {
        return Err(parse_rejection(response).await);
    }
    read_json_body(response).await
}

async fn read_json_body(response: Response) -> Result<Vec<u8>, HostBridgeError> {
    read_json_body_with_limit(response, MAX_JSON_BYTES).await
}

async fn read_json_body_with_limit(
    response: Response,
    limit: usize,
) -> Result<Vec<u8>, HostBridgeError> {
    validate_no_store(response.headers())?;
    if header_text(response.headers(), CONTENT_TYPE)? != "application/json" {
        return Err(protocol_error());
    }
    let body = read_limited(response, limit).await?;
    if body.is_empty() {
        return Err(protocol_error());
    }
    Ok(body)
}

async fn parse_rejection(response: Response) -> HostBridgeError {
    let status = response.status();
    let body = match read_json_body(response).await {
        Ok(body) => body,
        Err(error) => return error,
    };
    parse_rejection_body(status, &body)
}

async fn parse_skill_rejection(response: Response) -> HostBridgeError {
    let status = response.status();
    let body = match read_json_body(response).await {
        Ok(body) => body,
        Err(error) => return error,
    };
    let Ok(wire) = serde_json::from_slice::<ErrorEnvelope>(&body) else {
        return protocol_error();
    };
    if validate_error_message(&wire.error.message).is_err() {
        return protocol_error();
    }
    let code = parse_host_error_code(&wire.error.code);
    let status_matches = match status {
        StatusCode::BAD_REQUEST => code == HostErrorCode::InvalidRequest,
        StatusCode::UNAUTHORIZED => code == HostErrorCode::Unauthorized,
        StatusCode::FORBIDDEN => code == HostErrorCode::CapabilityDenied,
        StatusCode::NOT_FOUND => code == HostErrorCode::SkillNotFound,
        StatusCode::CONFLICT => matches!(
            code,
            HostErrorCode::SkillOperationConflict | HostErrorCode::SkillBusy
        ),
        StatusCode::UNPROCESSABLE_ENTITY => matches!(
            code,
            HostErrorCode::SkillNotInstallable
                | HostErrorCode::BundleMissing
                | HostErrorCode::BundleManifestInvalid
                | HostErrorCode::ArchiveChecksumMismatch
                | HostErrorCode::ArchiveUnsafe
                | HostErrorCode::ArchiveTooLarge
        ),
        StatusCode::INTERNAL_SERVER_ERROR => matches!(
            code,
            HostErrorCode::InstallFailed
                | HostErrorCode::UninstallFailed
                | HostErrorCode::ScanFailed
                | HostErrorCode::InternalError
        ),
        StatusCode::SERVICE_UNAVAILABLE => matches!(
            code,
            HostErrorCode::RuntimeUnavailable | HostErrorCode::RuntimeSyncFailed
        ),
        _ => false,
    };
    if status_matches {
        HostBridgeError::rejected(code)
    } else {
        protocol_error()
    }
}

async fn parse_approval_rejection_v6(response: Response) -> HostBridgeError {
    let status = response.status();
    let body = match read_json_body(response).await {
        Ok(body) => body,
        Err(error) => return error,
    };
    let Ok(wire) = serde_json::from_slice::<ErrorEnvelope>(&body) else {
        return protocol_error();
    };
    let code = parse_host_error_code(&wire.error.code);
    let expected_message = match code {
        HostErrorCode::Unauthorized => "valid Agent Host bearer token required",
        HostErrorCode::InvalidApprovalRequest => "approval request is invalid",
        HostErrorCode::ApprovalVersionMismatch => "approval schema version does not match",
        HostErrorCode::SessionNotFound => "agent session was not found",
        HostErrorCode::ApprovalNotFound => "approval request was not found",
        HostErrorCode::ApprovalStale => "approval request is stale",
        HostErrorCode::ApprovalExpired => "approval request expired",
        HostErrorCode::ApprovalAlreadyResolved => "approval request was already resolved",
        HostErrorCode::ApprovalDecisionConflict => {
            "approval decision conflicts with the existing decision"
        }
        HostErrorCode::ApprovalUnavailable => "approval authority is unavailable",
        HostErrorCode::InternalError => "approval processing failed",
        _ => return protocol_error(),
    };
    let status_matches = match status {
        StatusCode::BAD_REQUEST => matches!(
            code,
            HostErrorCode::InvalidApprovalRequest | HostErrorCode::ApprovalVersionMismatch
        ),
        StatusCode::UNAUTHORIZED => code == HostErrorCode::Unauthorized,
        StatusCode::NOT_FOUND => matches!(
            code,
            HostErrorCode::SessionNotFound | HostErrorCode::ApprovalNotFound
        ),
        StatusCode::CONFLICT => matches!(
            code,
            HostErrorCode::ApprovalStale
                | HostErrorCode::ApprovalExpired
                | HostErrorCode::ApprovalAlreadyResolved
                | HostErrorCode::ApprovalDecisionConflict
        ),
        StatusCode::INTERNAL_SERVER_ERROR => code == HostErrorCode::InternalError,
        StatusCode::SERVICE_UNAVAILABLE => code == HostErrorCode::ApprovalUnavailable,
        _ => false,
    };
    if status_matches && wire.error.message == expected_message {
        HostBridgeError::rejected(code)
    } else {
        protocol_error()
    }
}

fn parse_rejection_body(status: StatusCode, body: &[u8]) -> HostBridgeError {
    let Ok(wire) = serde_json::from_slice::<ErrorEnvelope>(body) else {
        return protocol_error();
    };
    if validate_error_message(&wire.error.message).is_err() {
        return protocol_error();
    }
    let code = parse_host_error_code(&wire.error.code);
    let status_matches = match status {
        StatusCode::BAD_REQUEST => {
            matches!(
                code,
                HostErrorCode::InvalidRequest | HostErrorCode::InvalidEventCursor
            )
        }
        StatusCode::UNAUTHORIZED => code == HostErrorCode::Unauthorized,
        StatusCode::NOT_FOUND => code == HostErrorCode::SessionNotFound,
        StatusCode::CONFLICT => matches!(
            code,
            HostErrorCode::TaskSessionExists
                | HostErrorCode::TurnActive
                | HostErrorCode::TurnOperationConflict
                | HostErrorCode::TurnNotActive
                | HostErrorCode::SessionNotUsable
                | HostErrorCode::EventStreamChanged
                | HostErrorCode::EventReplayUnavailable
                | HostErrorCode::CleanupOperationConflict
        ),
        StatusCode::INTERNAL_SERVER_ERROR => {
            matches!(
                code,
                HostErrorCode::InternalError | HostErrorCode::StreamingUnsupported
            )
        }
        StatusCode::BAD_GATEWAY => code == HostErrorCode::RuntimeRequestFailed,
        _ => false,
    };
    if status_matches {
        HostBridgeError::rejected(code)
    } else {
        protocol_error()
    }
}

async fn read_limited(mut response: Response, limit: usize) -> Result<Vec<u8>, HostBridgeError> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(protocol_error());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| transport_error())? {
        if body.len().saturating_add(chunk.len()) > limit {
            return Err(protocol_error());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn validate_no_store(headers: &HeaderMap) -> Result<(), HostBridgeError> {
    if header_text(headers, CACHE_CONTROL)? != "no-store" {
        return Err(protocol_error());
    }
    Ok(())
}

fn header_text(
    headers: &HeaderMap,
    name: reqwest::header::HeaderName,
) -> Result<&str, HostBridgeError> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(protocol_error)
}

fn header_text_name<'a>(headers: &'a HeaderMap, name: &str) -> Result<&'a str, HostBridgeError> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(protocol_error)
}

fn validate_trace(trace: &HostTrace) -> Result<(), HostBridgeError> {
    for value in [
        trace.trace_id,
        trace.request_id,
        trace.tenant_id,
        trace.user_id,
    ]
    .into_iter()
    .flatten()
    {
        require_non_nil(value)?;
    }
    Ok(())
}

fn validate_turn_v2_blocks(blocks: &[HostTurnInputBlock]) -> Result<(), HostBridgeError> {
    if blocks.is_empty() || blocks.len() > 16 {
        return Err(protocol_error());
    }
    let mut attachment_count = 0_usize;
    let mut image_bytes = 0_usize;
    let mut file_context_bytes = 0_usize;
    for block in blocks {
        match block {
            HostTurnInputBlock::Text { text, skills } => {
                if text.trim().is_empty() || text.len() > MAX_JSON_BYTES || text.contains('\0') {
                    return Err(protocol_error());
                }
                if skills.len() > 256 {
                    return Err(protocol_error());
                }
                for skill in skills {
                    skill.validate().map_err(|_| protocol_error())?;
                }
            }
            HostTurnInputBlock::File {
                attachment_id,
                safe_name,
                media_type,
                size_bytes,
                sha256,
                context_chunks,
            } => {
                attachment_count += 1;
                require_non_nil(*attachment_id)?;
                if !valid_safe_attachment_name(safe_name)
                    || !matches!(
                        media_type.as_str(),
                        "application/pdf"
                            | "text/plain"
                            | "text/markdown"
                            | "image/svg+xml"
                            | "video/mp4"
                            | "text/csv"
                            | "application/json"
                            | "application/yaml"
                            | "application/xml"
                            | "text/html"
                            | "application/rtf"
                            | "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                            | "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                            | "application/vnd.openxmlformats-officedocument.presentationml.presentation"
                    )
                    || !(1..=MAX_TURN_V2_ATTACHMENT_BYTES).contains(size_bytes)
                    || !valid_sha256(sha256)
                    || context_chunks.is_empty()
                    || context_chunks.len() > 32
                {
                    return Err(protocol_error());
                }
                for chunk in context_chunks {
                    if chunk.trim().is_empty() || chunk.len() > 16 * 1024 || chunk.contains('\0') {
                        return Err(protocol_error());
                    }
                    file_context_bytes = file_context_bytes
                        .checked_add(chunk.len())
                        .ok_or_else(protocol_error)?;
                }
            }
            HostTurnInputBlock::Image {
                attachment_id,
                media_type,
                size_bytes,
                sha256,
                data_url,
            } => {
                attachment_count += 1;
                require_non_nil(*attachment_id)?;
                if !matches!(
                    media_type.as_str(),
                    "image/jpeg" | "image/png" | "image/webp" | "image/gif"
                ) || !(1..=MAX_TURN_V2_ATTACHMENT_BYTES).contains(size_bytes)
                    || !valid_sha256(sha256)
                {
                    return Err(protocol_error());
                }
                let prefix = format!("data:{media_type};base64,");
                let encoded = data_url.strip_prefix(&prefix).ok_or_else(protocol_error)?;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .map_err(|_| protocol_error())?;
                if bytes.len() != *size_bytes
                    || base64::engine::general_purpose::STANDARD.encode(&bytes) != encoded
                    || format!("{:x}", Sha256::digest(&bytes)) != *sha256
                    || validate_image_content(media_type, &bytes).is_err()
                {
                    return Err(protocol_error());
                }
                image_bytes = image_bytes
                    .checked_add(bytes.len())
                    .ok_or_else(protocol_error)?;
            }
        }
    }
    if attachment_count > 10
        || image_bytes > MAX_TURN_V2_ATTACHMENT_BYTES
        || file_context_bytes > MAX_TURN_V2_FILE_CONTEXT_BYTES
    {
        return Err(protocol_error());
    }
    Ok(())
}

fn valid_safe_attachment_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && value.trim() == value
        && value != "."
        && value != ".."
        && !value
            .chars()
            .any(|character| character.is_control() || matches!(character, '/' | '\\'))
        && value.nfc().collect::<String>() == value
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn valid_rfc3339_utc(value: &str) -> bool {
    value.len() >= 20
        && value.len() <= 35
        && value.ends_with('Z')
        && value.as_bytes().get(4) == Some(&b'-')
        && value.as_bytes().get(7) == Some(&b'-')
        && value.as_bytes().get(10) == Some(&b'T')
        && value.as_bytes().get(13) == Some(&b':')
        && value.as_bytes().get(16) == Some(&b':')
}

fn validate_error_message(value: &str) -> Result<(), HostBridgeError> {
    if value.is_empty()
        || value.len() > MAX_ERROR_MESSAGE_BYTES
        || value.contains('\r')
        || value.contains('\0')
    {
        return Err(protocol_error());
    }
    Ok(())
}

fn parse_optional_uuid(value: &str) -> Result<Option<Uuid>, HostBridgeError> {
    if value.is_empty() {
        return Ok(None);
    }
    parse_required_uuid(value).map(Some)
}

fn parse_required_uuid(value: &str) -> Result<Uuid, HostBridgeError> {
    let value = Uuid::parse_str(value).map_err(|_| protocol_error())?;
    require_non_nil(value)?;
    Ok(value)
}

fn require_non_nil(value: Uuid) -> Result<(), HostBridgeError> {
    if value.is_nil() {
        return Err(protocol_error());
    }
    Ok(())
}

fn load_owner_token(path: &Path) -> Result<HostToken, HostBridgeError> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| token_error())?;
    let metadata = file.metadata().map_err(|_| token_error())?;
    let expected_owner = unsafe { libc::geteuid() };
    if !metadata.file_type().is_file()
        || metadata.uid() != expected_owner
        || metadata.nlink() != 1
        || metadata.mode() & 0o077 != 0
        || metadata.len() > 1024
    {
        return Err(token_error());
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(metadata.len() as usize));
    file.by_ref()
        .take(1025)
        .read_to_end(&mut bytes)
        .map_err(|_| token_error())?;
    if bytes.len() > 1024 {
        return Err(token_error());
    }
    let token_bytes = match bytes.as_slice() {
        value if value.len() == 43 => value,
        value if value.len() == 44 && value.last() == Some(&b'\n') => &value[..43],
        _ => return Err(token_error()),
    };
    if !token_bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-' || *byte == b'_')
    {
        return Err(token_error());
    }
    let token = std::str::from_utf8(token_bytes).map_err(|_| token_error())?;
    Ok(HostToken(Zeroizing::new(token.to_owned())))
}

const fn configuration_error() -> HostBridgeError {
    HostBridgeError::new(HostBridgeErrorKind::InvalidConfiguration)
}

const fn token_error() -> HostBridgeError {
    HostBridgeError::new(HostBridgeErrorKind::TokenUnavailable)
}

const fn instance_error() -> HostBridgeError {
    HostBridgeError::new(HostBridgeErrorKind::InstanceMismatch)
}

const fn transport_error() -> HostBridgeError {
    HostBridgeError::new(HostBridgeErrorKind::Transport)
}

const fn accepted_response_invalid() -> HostBridgeError {
    HostBridgeError::new(HostBridgeErrorKind::AcceptedResponseInvalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693f80";
    const TOKEN: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    struct TestToken {
        directory: PathBuf,
        path: PathBuf,
    }

    impl TestToken {
        fn new(mode: u32) -> Self {
            let directory =
                std::env::temp_dir().join(format!("yijie-host-bridge-test-{}", Uuid::now_v7()));
            fs::create_dir(&directory).unwrap();
            fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
            let path = directory.join("api-token");
            fs::write(&path, format!("{TOKEN}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            Self { directory, path }
        }
    }

    impl Drop for TestToken {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }

    fn response(status: &str, headers: &[(&str, &str)], body: &str) -> String {
        let mut response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        for (name, value) in headers {
            response.push_str(name);
            response.push_str(": ");
            response.push_str(value);
            response.push_str("\r\n");
        }
        response.push_str("\r\n");
        response.push_str(body);
        response
    }

    fn ready_response(nonce: &str) -> String {
        response(
            "200 OK",
            &[
                ("Content-Type", "application/json"),
                ("Cache-Control", "no-store"),
                ("X-Yijie-Host-Instance-Nonce", nonce),
            ],
            r#"{"status":"ready","runtime_state":"ready"}"#,
        )
    }

    fn json_response(status: &str, body: &str) -> String {
        response(
            status,
            &[
                ("Content-Type", "application/json"),
                ("Cache-Control", "no-store"),
            ],
            body,
        )
    }

    async fn read_request(stream: &mut tokio::net::TcpStream) -> String {
        let mut bytes = Vec::new();
        let mut buffer = [0_u8; 2048];
        loop {
            let count = stream.read(&mut buffer).await.unwrap();
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..count]);
            let Some(headers_end) = bytes.windows(4).position(|value| value == b"\r\n\r\n") else {
                continue;
            };
            let header_text = std::str::from_utf8(&bytes[..headers_end]).unwrap();
            let content_length = header_text
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length: ")
                        .and_then(|value| value.parse::<usize>().ok())
                })
                .unwrap_or(0);
            if bytes.len() >= headers_end + 4 + content_length {
                break;
            }
        }
        String::from_utf8(bytes).unwrap()
    }

    async fn serve(responses: Vec<String>) -> (u16, tokio::task::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let mut requests = Vec::with_capacity(responses.len());
            for response in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                requests.push(read_request(&mut stream).await);
                stream.write_all(response.as_bytes()).await.unwrap();
                stream.shutdown().await.unwrap();
            }
            requests
        });
        (port, task)
    }

    async fn serve_idle_event_stream(
        stream_id: Uuid,
        schema_version: u8,
    ) -> (u16, tokio::task::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let mut requests = Vec::with_capacity(2);
            let (mut ready, _) = listener.accept().await.unwrap();
            requests.push(read_request(&mut ready).await);
            ready
                .write_all(ready_response(NONCE).as_bytes())
                .await
                .unwrap();
            ready.shutdown().await.unwrap();

            let (mut stream, _) = listener.accept().await.unwrap();
            requests.push(read_request(&mut stream).await);
            let headers = format!(
                "HTTP/1.1 200 OK\r\n\
                 Content-Type: text/event-stream\r\n\
                 Cache-Control: no-store\r\n\
                 X-Accel-Buffering: no\r\n\
                 X-Yijie-Event-Schema-Version: {schema_version}\r\n\
                 X-Yijie-Event-Stream-ID: {stream_id}\r\n\
                 Connection: close\r\n\r\n"
            );
            stream.write_all(headers.as_bytes()).await.unwrap();
            tokio::time::sleep(EVENT_STREAM_IDLE_TIMEOUT * 3).await;
            stream.shutdown().await.unwrap();
            requests
        });
        (port, task)
    }

    fn bridge(port: u16, token_path: PathBuf, nonce: &str) -> HostBridge {
        HostBridge::from_connection(HostConnection {
            port,
            token_path,
            instance_nonce: nonce.to_owned(),
        })
        .unwrap()
    }

    #[tokio::test]
    async fn feat174_catalog_transport_exceeds_chat_envelope_without_dropping_rows() {
        let token = TestToken::new(0o600);
        let rows: Vec<_> = (0..1024).map(|i| serde_json::json!({"id":format!("ordinary-{i}"),"version":"1.0.0","runtime_name":"ordinary", "display_name":"Ordinary notes", "description":"Normal local description. ".repeat(70),"category":"personal", "order":0,"icon_key":"skill", "origin":"user","installation_state":"installed", "enabled":true,"runtime_visible":true,"retired":false,"dependency_state":"unknown","required_tools":[],"epoch":1,"failure_code":""})).collect();
        let body = serde_json::json!({"schema_version":2,"revision":"a".repeat(64),"skills":rows,"operations":[]}).to_string();
        assert!(body.len() > MAX_JSON_BYTES);
        assert!(body.len() < crate::skills::market_v2_generated::MAX_CATALOG_RESPONSE_BYTES);
        let (port,server) = serve(vec![ready_response(NONCE),json_response("200 OK",&body)]).await;
        let client = bridge(port, token.path.clone(), NONCE);
        let catalog = client.skill_market_catalog().await.unwrap();
        assert_eq!(catalog.skills.len(),1024);
        let requests = server.await.unwrap();
        assert_eq!(requests.len(),2);
        assert!(requests[1].starts_with("GET /v2/skills "));
    }

    #[tokio::test]
    async fn user_input_bridge_preserves_valid_closed_errors() {
        let token = TestToken::new(0o600);
        for (status, code, expected) in [
            (
                "404 Not Found",
                "not_found",
                HostErrorCode::UserInputNotFound,
            ),
            ("409 Conflict", "conflict", HostErrorCode::UserInputConflict),
            (
                "503 Service Unavailable",
                "unavailable",
                HostErrorCode::UserInputUnavailable,
            ),
        ] {
            let (port, server) = serve(vec![
                ready_response(NONCE),
                json_response(status, &serde_json::json!({"error":{"code":code,"message":"User input request unavailable"}}).to_string()),
            ]).await;
            let client = bridge(port, token.path.clone(), NONCE);
            let error = client
                .user_input_request(Uuid::now_v7(), Uuid::now_v7(), "read", None)
                .await
                .unwrap_err();
            assert_eq!(error.code(), Some(expected));
            assert_eq!(server.await.unwrap().len(), 2);
        }
    }

    #[test]
    fn user_input_bridge_does_not_infer_absence_from_ambiguous_errors() {
        for (status, body) in [
            (StatusCode::NOT_FOUND, "ordinary route missing"),
            (
                StatusCode::NOT_FOUND,
                r#"{"error":{"code":"future_code","message":"ordinary failure"}}"#,
            ),
            (
                StatusCode::SERVICE_UNAVAILABLE,
                r#"{"error":{"code":"not_found","message":"ordinary failure"}}"#,
            ),
            (StatusCode::NOT_FOUND, r#"{"error":{}}"#),
        ] {
            assert_eq!(
                parse_user_input_rejection_body(status, body.as_bytes()).kind(),
                HostBridgeErrorKind::Protocol
            );
        }
    }

    #[tokio::test]
    async fn user_input_bridge_uses_original_binding_and_redacted_generated_answer() {
        let session = Uuid::now_v7();
        let id = Uuid::now_v7();
        let operation = Uuid::now_v7();
        let row = serde_json::json!({"request_id":id,"turn_id":"ordinary-turn","item_id":"ordinary-item","state":"pending","timeout_paused":false,"questions":[{"id":"colour","header":"颜色","question":"普通选择","isOther":true,"isSecret":true}]});
        let mut paused = row.clone();
        paused["timeout_paused"] = true.into();
        let mut receipt = row.clone();
        receipt["state"] = "answered".into();
        receipt["questions"] = serde_json::json!([]);
        receipt["operation_id"] = operation.to_string().into();
        let (port, server) = serve(vec![
            ready_response(NONCE),
            json_response(
                "200 OK",
                &serde_json::json!({"enabled":true,"requests":[row]}).to_string(),
            ),
            ready_response(NONCE),
            json_response("200 OK", &paused.to_string()),
            ready_response(NONCE),
            json_response("200 OK", &receipt.to_string()),
        ])
        .await;
        let token = TestToken::new(0o600);
        let client = bridge(port, token.path.clone(), NONCE);
        let snapshot = client.user_input_snapshot(session).await.unwrap();
        assert_eq!(snapshot.requests[0].request_id, id.to_string());
        assert!(
            client
                .user_input_request(session, id, "touch", None)
                .await
                .unwrap()
                .timeout_paused
        );
        let answer:super::super::user_input_generated::UserInputAnswerRequest=serde_json::from_value(serde_json::json!({"operation_id":operation,"answers":{"colour":{"answers":["ordinary-sensitive-blue"]}}})).unwrap();
        assert!(!format!("{answer:?}").contains("ordinary-sensitive-blue"));
        assert_eq!(
            client
                .user_input_request(session, id, "answer", Some(&answer))
                .await
                .unwrap()
                .state,
            "answered"
        );
        let requests = server.await.unwrap();
        assert!(requests[1].starts_with(&format!("GET /v1/agent-sessions/{session}/user-input ")));
        assert!(requests[3].starts_with(&format!(
            "POST /v1/agent-sessions/{session}/user-input/{id}/touch "
        )));
        assert!(requests[5].starts_with(&format!(
            "POST /v1/agent-sessions/{session}/user-input/{id}/answer "
        )));
        assert!(requests[5].contains("ordinary-sensitive-blue"));
        assert!(requests[5]
            .to_ascii_lowercase()
            .contains("authorization: bearer "));
    }

    #[tokio::test]
    async fn context_window_bridge_reads_without_model_or_mutation_requests() {
        let session = Uuid::now_v7();
        let row = serde_json::json!({
            "schema_version": 1, "thread_id": "native-thread", "model_profile": "ordinary",
            "model_revision": 1, "sample": null,
            "compactions": [{"item_id": "native-item", "turn_id": "native-turn", "state": "in_progress"}]
        });
        let mut switched = row.clone();
        switched["last_observation"] = serde_json::json!({
            "model":"MiniMax-M3", "sample":{"used_tokens":19638, "capacity_tokens":950000, "turn_id":"measured-turn",
            "window_id":"10000000-0000-4000-8000-000000000001", "observed_at":"2026-11-08T08:54:33Z"}
        });
        let (port, server) = serve(vec![ready_response(NONCE), json_response("200 OK", &row.to_string()),
            ready_response(NONCE), json_response("200 OK", &switched.to_string())]).await;
        let token = TestToken::new(0o600);
        let client = bridge(port, token.path.clone(), NONCE);
        let value = client.context_window(session, true, false).await.unwrap();
        assert!(value.sample.is_none());
        assert_eq!(value.compactions[0].state, "in_progress");
        let value = client.context_window(session, false, true).await.unwrap();
        assert!(value.sample.is_none());
        let measured = value.last_observation.unwrap();
        assert_eq!(measured.model, "MiniMax-M3");
        assert_eq!(measured.sample.used_tokens, 19638);
        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 4);
        assert!(requests[1].starts_with(&format!("GET /v1/agent-sessions/{session}/context-window?include_history=true ")));
        assert!(requests[3].starts_with(&format!("GET /v1/agent-sessions/{session}/context-window?include_history=false&include_last_observation=true ")));
    }

    #[tokio::test]
    async fn command_approval_choices_read_legacy_without_downgrading_decisions() {
        let session = Uuid::now_v7();
        let id = Uuid::now_v7();
        let row = serde_json::json!({"id":id,"kind":"command","status":"pending","summary":"git status","reason":"","scope":"/workspace"});
        let prefix = serde_json::json!({"id":"native_1","label":"允许并保存命令前缀","kind":"command_prefix","detail":"[\"git\",\"status\"]"});
        let v3 = serde_json::json!({"requests":[row],"commandPrefixes":{id.to_string():["git","status"]}});
        let mut v4 = v3.clone();
        v4["nativeChoices"] = serde_json::json!({id.to_string():[{"id":"native_0","label":"允许一次","kind":"allow_once"},prefix]});
        let v2 = serde_json::json!({"requests":[row]});
        let mut receipt = row;
        receipt["status"] = "approved".into();
        let ok = |body: &serde_json::Value| json_response("200 OK", &body.to_string());
        let missing = || json_response("404 Not Found", "{}");
        let (port, server) = serve(vec![
            ready_response(NONCE),
            ok(&v4),
            ready_response(NONCE),
            missing(),
            ready_response(NONCE),
            ok(&v3),
            ready_response(NONCE),
            missing(),
            ready_response(NONCE),
            missing(),
            ready_response(NONCE),
            ok(&v2),
            ready_response(NONCE),
            ok(&receipt),
            ready_response(NONCE),
            ok(&receipt),
        ])
        .await;
        let token = TestToken::new(0o600);
        let client = bridge(port, token.path.clone(), NONCE);
        let current = client
            .runtime_approval_snapshot(session, true)
            .await
            .unwrap();
        let choices = current.native_choices.unwrap();
        assert_eq!(choices[&id][1].kind.as_deref(), Some("command_prefix"));
        assert_eq!(
            choices[&id][1].detail.as_deref(),
            Some(r#"["git","status"]"#)
        );
        let older = client
            .runtime_approval_snapshot(session, true)
            .await
            .unwrap();
        assert_eq!(older.command_prefixes.unwrap()[&id], ["git", "status"]);
        assert!(older.native_choices.is_none());
        assert!(
            client
                .runtime_approval_snapshot(session, true)
                .await
                .unwrap()
                .command_prefixes
                .is_none()
        );
        for decision in ["approve_similar", "native_1"] {
            assert_eq!(
                client
                    .decide_runtime_approval(session, id, decision)
                    .await
                    .unwrap()
                    .id,
                id
            );
        }
        let calls = server.await.unwrap();
        let path = format!("agent-sessions/{session}/runtime-approvals");
        assert!(calls[1].starts_with(&format!("GET /v4/{path}?includePresentation=true ")));
        assert!(calls[5].starts_with(&format!("GET /v3/{path} ")));
        assert!(calls[11].starts_with(&format!("GET /v2/{path} ")));
        assert!(calls[13].starts_with(&format!("POST /v3/{path}/{id} ")));
        assert!(calls[13].ends_with(r#"{"decision":"approve_similar"}"#));
        assert!(calls[15].starts_with(&format!("POST /v4/{path}/{id} ")));
        assert!(calls[15].ends_with(r#"{"decision":"native_1"}"#));
    }

    #[cfg(feature = "kimi-k31-pro-candidate")]
    #[tokio::test]
    async fn feat164_model_recovery_wire_reads_original_then_current_and_guards_writes() {
        use crate::chat::models_generated as wire;
        let token = TestToken::new(0o600);
        let session = Uuid::now_v7();
        let op = Uuid::now_v7();
        let request = wire::SelectRequest {
            schema_version: 2,
            operation_id: op.to_string(),
            expected_revision: 7,
            profile_id: wire::ActiveProfileId::KimiK31ProMaxV1,
        };
        let committed = serde_json::json!({"schema_version":2,"agent_session_id":session,"operation_id":op,"state":"committed","request":{"schema_version":2,"operation_id":op,"expected_revision":7,"profile_id":"kimi-k3-1-pro-max-v1"},"result":{"schema_version":2,"agent_session_id":session,"operation_id":op,"state":"ready","revision":8,"profile_id":"kimi-k3-1-pro-max-v1","availability":"ready"}});
        let current = serde_json::json!({"schema_version":2,"agent_session_id":session,"operation_id":Uuid::now_v7(),"state":"ready","revision":9,"profile_id":"minimax-m3-high-v1","availability":"ready"});
        let health = || {
            response(
                "200 OK",
                &[
                    ("Content-Type", "application/json"),
                    ("Cache-Control", "no-store"),
                    ("X-Yijie-Host-Instance-Nonce", NONCE),
                ],
                r#"{"service":"yijie-agent-host","status":"ok"}"#,
            )
        };
        let (port, server) = serve(vec![
            health(),
            json_response(
                "404 Not Found",
                r#"{"schema_version":2,"code":"not_found"}"#,
            ),
            ready_response(NONCE),
            json_response("200 OK", &committed.to_string()),
            health(),
            json_response("200 OK", &current.to_string()),
        ])
        .await;
        let client = bridge(port, token.path.clone(), NONCE);
        assert!(client
            .model_operation(session, &request)
            .await
            .unwrap()
            .is_none());
        let receipt = client
            .recover_model_operation(session, &request)
            .await
            .unwrap();
        assert_eq!(receipt.result.unwrap().revision, 8);
        assert_eq!(client.model_selection(session).await.unwrap().revision, 9);
        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 6);
        assert!(requests[0].starts_with("GET /healthz "));
        assert!(requests[1].starts_with(&format!(
            "GET /v2/model-chat/agent-sessions/{session}/model-operations/{op} "
        )));
        assert!(requests[3].starts_with(&format!(
            "POST /v2/model-chat/agent-sessions/{session}/model-operations/{op}/recover "
        )));
        assert_eq!(
            requests.iter().filter(|r| r.starts_with("POST ")).count(),
            1
        );
        assert_eq!(
            serde_json::from_str::<wire::RecoverRequest>(
                requests[3].split("\r\n\r\n").nth(1).unwrap()
            )
            .unwrap()
            .operation_id,
            op.to_string()
        );
        client
            .lifecycle
            .transition(crate::chat::lifecycle::Phase::Stopping);
        let rejected = client
            .recover_model_operation(session, &request)
            .await
            .unwrap_err();
        assert!(matches!(rejected.kind(), HostBridgeErrorKind::NotReady));
    }

    #[cfg(feature = "kimi-k31-pro-candidate")]
    #[tokio::test]
    async fn feat164_delivery_http_admission_blocks_cancelled_and_sends_live_once() {
        if crate::chat::model_test_support::run_in_current_model_environment("chat::host_bridge::tests::feat164_delivery_http_admission_blocks_cancelled_and_sends_live_once") { return; }
        use crate::chat::{
            database::{ChatScope, DraftContentBlock},
            delivery::Admission,
            error::ChatError,
            keychain::{DatabaseKey, DatabaseKeyStore, ReceiptKey, ReceiptKeyStore},
            models::ModelIntent,
            models_generated::ProfileId,
            worker::DatabaseWorker,
        };
        struct Keys;
        impl DatabaseKeyStore for Keys {
            fn load_or_create(&self, _: bool) -> Result<DatabaseKey, ChatError> {
                Ok(DatabaseKey::from_bytes([164; 32]))
            }
        }
        impl ReceiptKeyStore for Keys {
            fn load_or_create(&self, _: bool) -> Result<ReceiptKey, ChatError> {
                Ok(ReceiptKey::from_bytes([165; 32]))
            }
        }
        for cancel in [true, false] {
            let token = TestToken::new(0o600);
            let workspace = token.directory.join("workspace");
            fs::create_dir(&workspace).unwrap();
            let worker = DatabaseWorker::start(
                token.directory.join("chat"),
                ChatScope::new(Uuid::now_v7().to_string(), Uuid::now_v7().to_string()).unwrap(),
                Box::new(Keys),
                Box::new(Keys),
            )
            .unwrap();
            let cwd = workspace.clone();
            let task = Uuid::now_v7();
            let pending = worker
                .call(move |r| {
                    crate::chat::migrations::migrate_to_target(&mut r.connection, 40)?;
                    let project =
                        Uuid::parse_str(&r.register_project(&cwd, b"ordinary-bookmark")?.id)
                            .unwrap();
                    let pending = r.create_model_session(
                        Some(project),
                        vec![DraftContentBlock::Text("Synthetic HTTP proof".into())],
                        Uuid::now_v7(),
                        1,
                        ModelIntent {
                            profile_id: ProfileId::MinimaxM3HighV1,
                            expected_revision: 0,
                        },
                    )?;
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_secs() as i64;
                    r.claim_next_conversation_outbox(now, 30)?.unwrap();
                    if cancel {
                        r.cancel_unsent_delivery(
                            pending.session_id,
                            pending.turn_operation_id,
                            now,
                        )?;
                    } else {
                        r.begin_delivery_send(pending.create_operation_id, "public")?;
                        r.bind_public_task(pending.create_operation_id, task, now)?;
                    }
                    Ok(pending)
                })
                .await
                .unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let (stop, mut shutdown) = tokio::sync::oneshot::channel();
            let server = tokio::spawn(async move {
                let mut requests = Vec::new();
                loop {
                    tokio::select! {
                        _=&mut shutdown=>break,
                        accepted=listener.accept()=>{let(mut stream,_)=accepted.unwrap();let request=read_request(&mut stream).await;let out=if request.starts_with("GET /readyz "){ready_response(NONCE)}else{json_response("201 Created",&session_body())};requests.push(request);stream.write_all(out.as_bytes()).await.unwrap();stream.shutdown().await.unwrap();}
                    }
                }
                requests
            });
            let lifecycle = crate::chat::lifecycle::Lifecycle::default();
            let client = bridge(port, token.path.clone(), NONCE)
                .with_model_profile(Some("minimax-m3-high-v1".into()))
                .unwrap()
                .with_delivery_admission(Admission {
                    database: worker.clone(),
                    epoch: lifecycle.epoch(),
                    lifecycle,
                    operation: pending.create_operation_id,
                });
            let result = client
                .start_session(task, &workspace, &HostTrace::default())
                .await;
            assert_eq!(result.is_ok(), !cancel);
            stop.send(()).unwrap();
            let requests = server.await.unwrap();
            assert_eq!(
                requests.iter().filter(|r| r.starts_with("POST ")).count(),
                usize::from(!cancel)
            );
            if !cancel {
                assert!(requests[1].contains("x-yijie-model-profile: minimax-m3-high-v1"));
            }
            drop(client);
            drop(worker);
        }
    }

    #[tokio::test]
    async fn feat137_decision_uses_one_closed_post_and_correlates_response() {
        for (decision, outcome) in [
            (HostApprovalDecision::AcceptOnce, "accepted_once"),
            (
                HostApprovalDecision::CancelCurrentTurn,
                "cancelled_current_turn",
            ),
        ] {
            let token = TestToken::new(0o600);
            let session_id = Uuid::now_v7();
            let approval_request_id = Uuid::now_v7();
            let decision_id = Uuid::now_v7();
            let stream_id = Uuid::now_v7();
            let body = serde_json::json!({
                "schema_version": 6,
                "approval_request_id": approval_request_id,
                "decision_id": decision_id,
                "stream_id": stream_id,
                "revision": 2,
                "decision": decision.as_str(),
                "outcome": outcome,
                "resolved_at": "2026-08-30T12:00:30Z",
            })
            .to_string();
            let (port, server) =
                serve(vec![ready_response(NONCE), json_response("200 OK", &body)]).await;
            let result = bridge(port, token.path.clone(), NONCE)
                .decide_approval_v6(
                    session_id,
                    approval_request_id,
                    decision_id,
                    stream_id,
                    decision,
                )
                .await
                .unwrap();
            assert_eq!(result.approval_request_id, approval_request_id);
            assert_eq!(result.decision_id, decision_id);
            assert_eq!(result.stream_id, stream_id);
            assert_eq!(result.decision, decision);

            let requests = server.await.unwrap();
            assert_eq!(requests.len(), 2);
            let decision_posts = requests
                .iter()
                .filter(|request| request.starts_with("POST "))
                .collect::<Vec<_>>();
            assert_eq!(decision_posts.len(), 1);
            assert!(decision_posts[0].starts_with(&format!(
                "POST /v6/agent-sessions/{session_id}/approvals/{approval_request_id}/decision HTTP/1.1"
            )));
            let encoded = decision_posts[0]
                .split_once("\r\n\r\n")
                .map(|(_, body)| body)
                .unwrap();
            let request: serde_json::Value = serde_json::from_str(encoded).unwrap();
            assert_eq!(
                request,
                serde_json::json!({
                    "schema_version": 6,
                    "decision_id": decision_id,
                    "expected_stream_id": stream_id,
                    "expected_revision": 1,
                    "decision": decision.as_str(),
                })
            );
        }
    }

    #[tokio::test]
    async fn feat137_ambiguous_response_is_protocol_failure_without_post_retry() {
        let token = TestToken::new(0o600);
        let session_id = Uuid::now_v7();
        let approval_request_id = Uuid::now_v7();
        let decision_id = Uuid::now_v7();
        let stream_id = Uuid::now_v7();
        let mismatched = serde_json::json!({
            "schema_version": 6,
            "approval_request_id": approval_request_id,
            "decision_id": Uuid::now_v7(),
            "stream_id": stream_id,
            "revision": 2,
            "decision": "accept_once",
            "outcome": "accepted_once",
            "resolved_at": "2026-08-30T12:00:30Z",
        })
        .to_string();
        let (port, server) = serve(vec![
            ready_response(NONCE),
            json_response("200 OK", &mismatched),
        ])
        .await;
        let error = bridge(port, token.path.clone(), NONCE)
            .decide_approval_v6(
                session_id,
                approval_request_id,
                decision_id,
                stream_id,
                HostApprovalDecision::AcceptOnce,
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind(), HostBridgeErrorKind::Protocol);
        let requests = server.await.unwrap();
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.starts_with("POST "))
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn feat137_rejection_requires_exact_closed_code_status_and_message() {
        for (status, body, expected_kind, expected_code) in [
            (
                "409 Conflict",
                r#"{"error":{"code":"approval_stale","message":"approval request is stale"}}"#,
                HostBridgeErrorKind::Rejected,
                Some(HostErrorCode::ApprovalStale),
            ),
            (
                "409 Conflict",
                r#"{"error":{"code":"approval_stale","message":"RAW_ERROR_CANARY"}}"#,
                HostBridgeErrorKind::Protocol,
                None,
            ),
        ] {
            let token = TestToken::new(0o600);
            let (port, server) =
                serve(vec![ready_response(NONCE), json_response(status, body)]).await;
            let error = bridge(port, token.path.clone(), NONCE)
                .decide_approval_v6(
                    Uuid::now_v7(),
                    Uuid::now_v7(),
                    Uuid::now_v7(),
                    Uuid::now_v7(),
                    HostApprovalDecision::AcceptOnce,
                )
                .await
                .unwrap_err();
            assert_eq!(error.kind(), expected_kind);
            assert_eq!(error.code(), expected_code);
            assert!(!format!("{error:?}").contains("RAW_ERROR_CANARY"));
            assert_eq!(
                server
                    .await
                    .unwrap()
                    .iter()
                    .filter(|request| request.starts_with("POST "))
                    .count(),
                1
            );
        }
    }

    #[tokio::test]
    async fn artifact_download_and_post_commit_ack_use_exact_owner_only_v3_resources() {
        let token = TestToken::new(0o600);
        let agent_session_id = Uuid::now_v7();
        let artifact_id = Uuid::now_v7();
        let content = "name,value\nalpha,1\n";
        let digest = format!("{:x}", Sha256::digest(content.as_bytes()));
        let manifest = ArtifactManifest {
            artifact_id,
            agent_session_id,
            local_session_id: Uuid::now_v7(),
            local_turn_id: Uuid::now_v7(),
            kind: ArtifactKind::File,
            provenance: super::super::artifact::ArtifactProvenance::Synthetic,
            ordinal: 0,
            display_name: Some("synthetic.csv".to_owned()),
            media_type: "text/csv".to_owned(),
            size_bytes: content.len(),
            sha256: digest.clone(),
            content_href: format!(
                "/v3/agent-sessions/{agent_session_id}/artifacts/{artifact_id}/content"
            ),
            poster_href: None,
        };
        let commit = ArtifactCommit {
            artifact_id,
            ack_id: Uuid::now_v7(),
            local_committed_at: 1_785_000_004,
            expires_at: 1_785_604_804,
        };
        let ack_body = serde_json::json!({
            "artifact_id": artifact_id,
            "ack_id": commit.ack_id,
            "status": "acknowledged",
            "cleanup_status": "completed",
            "acknowledged_at": "2026-08-20T04:00:05Z"
        })
        .to_string();
        let artifact_response = response(
            "200 OK",
            &[
                ("Content-Type", "text/csv"),
                ("Cache-Control", "no-store"),
                ("ETag", &format!("\"{digest}\"")),
                ("Accept-Ranges", "bytes"),
                ("Content-Disposition", "attachment; filename=synthetic.csv"),
                ("X-Content-Type-Options", "nosniff"),
            ],
            content,
        );
        let (port, server) = serve(vec![
            ready_response(NONCE),
            artifact_response,
            ready_response(NONCE),
            json_response("200 OK", &ack_body),
        ])
        .await;
        let bridge = bridge(port, token.path.clone(), NONCE);
        let downloaded = bridge.download_artifact(&manifest).await.unwrap();
        assert_eq!(downloaded.content.bytes, content.as_bytes());
        assert!(downloaded.poster.is_none());
        let acknowledgement = bridge
            .acknowledge_artifact(&manifest, &commit, "2026-07-25T00:00:04Z")
            .await
            .unwrap();
        assert_eq!(acknowledgement.ack_id, commit.ack_id);

        let requests = server.await.unwrap();
        assert!(requests[1].starts_with(&format!(
            "GET /v3/agent-sessions/{agent_session_id}/artifacts/{artifact_id}/content HTTP/1.1"
        )));
        assert!(requests[3].starts_with(&format!(
            "POST /v3/agent-sessions/{agent_session_id}/artifacts/{artifact_id}/ack HTTP/1.1"
        )));
        let ack_request: serde_json::Value =
            serde_json::from_str(requests[3].split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(ack_request["ack_id"], commit.ack_id.to_string());
        assert_eq!(ack_request["size_bytes"], content.len());
        assert_eq!(ack_request["sha256"], digest);
        assert_eq!(ack_request["local_committed_at"], "2026-07-25T00:00:04Z");
        assert!(!requests[3].contains("content_href"));
        assert!(!requests[3].contains("path"));
    }

    fn session_body() -> String {
        serde_json::json!({
            "session": {
                "task_id": "019fbd88-cbc3-7bf1-934d-7b05cd693f21",
                "agent_session_id": "019fbd88-cbc3-7bf1-934d-7b05cd693f22",
                "codex_thread_id": "019fbd88-cbc3-7bf1-934d-7b05cd693f23",
                "active_turn_id": "",
                "state": "idle",
                "cwd": "/private/tmp/project-secret",
                "model": "MiniMax-M3",
                "model_provider": "minimax",
                "failure_code": "",
                "created_at": "2026-08-02T10:00:00Z",
                "updated_at": "2026-08-02T10:00:01Z"
            }
        })
        .to_string()
    }

    #[tokio::test]
    async fn exact_loopback_preflight_and_owner_token_guard_session_calls() {
        let token = TestToken::new(0o600);
        let (port, server) = serve(vec![
            ready_response(NONCE),
            json_response("200 OK", &session_body()),
        ])
        .await;
        let bridge = bridge(port, token.path.clone(), NONCE);
        let session_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f22").unwrap();
        let session = bridge.get_session(session_id).await.unwrap();
        assert_eq!(session.agent_session_id, session_id);
        assert!(session.model_ready);
        let debug = format!("{session:?}");
        assert!(!debug.contains("project-secret"));

        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].starts_with("GET /readyz HTTP/1.1"));
        assert!(!requests[0].contains("Authorization:"));
        assert!(requests[1].starts_with(&format!("GET /v1/agent-sessions/{session_id} HTTP/1.1")));
        assert!(requests[1].to_ascii_lowercase().contains(&format!(
            "authorization: bearer {}",
            TOKEN.to_ascii_lowercase()
        )));
        assert!(!format!("{bridge:?}").contains(TOKEN));
    }

    #[tokio::test]
    async fn skill_lifecycle_consumes_exact_v1_paths_and_pathless_bodies() {
        let token = TestToken::new(0o600);
        let skill_id = "yijie.content-marketing.copywriting";
        let catalog_revision = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let archive_sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let scan_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f70").unwrap();
        let install_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f71").unwrap();
        let enabled_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f72").unwrap();
        let uninstall_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f73").unwrap();
        let skill = serde_json::json!({
            "id": skill_id,
            "runtime_name": "copywriting",
            "version": "0.1.0",
            "catalog_status": "installable",
            "maintenance_status": "maintained",
            "capability_readiness": "degraded",
            "installation_status": "installed",
            "enabled": true,
            "runtime_visible": true,
            "failure_code": ""
        });
        let list = serde_json::json!({
            "schema_version": 1,
            "catalog_revision": catalog_revision,
            "scanned_at": "2026-08-25T00:00:00Z",
            "skills": [{
                "id": skill_id,
                "runtime_name": "copywriting",
                "version": "0.1.0",
                "catalog_status": "installable",
                "maintenance_status": "maintained",
                "capability_readiness": "degraded",
                "installation_status": "not_installed",
                "enabled": false,
                "runtime_visible": false,
                "failure_code": ""
            }]
        });
        let scan = serde_json::json!({
            "operation_id": scan_id,
            "outcome": "complete",
            "catalog_revision": catalog_revision,
            "scanned_at": "2026-08-25T00:00:01Z",
            "skills": list["skills"].clone()
        });
        let mutation = |operation_id: Uuid, skill: serde_json::Value| {
            serde_json::json!({
                "operation_id": operation_id,
                "outcome": "complete",
                "skill": skill
            })
        };
        let mut removed = skill.clone();
        removed["installation_status"] = serde_json::json!("not_installed");
        removed["enabled"] = serde_json::json!(false);
        removed["runtime_visible"] = serde_json::json!(false);
        let (port, server) = serve(vec![
            ready_response(NONCE),
            json_response("200 OK", &list.to_string()),
            ready_response(NONCE),
            json_response("200 OK", &scan.to_string()),
            ready_response(NONCE),
            json_response("200 OK", &mutation(install_id, skill.clone()).to_string()),
            ready_response(NONCE),
            json_response("200 OK", &mutation(enabled_id, skill).to_string()),
            ready_response(NONCE),
            json_response("200 OK", &mutation(uninstall_id, removed).to_string()),
        ])
        .await;
        let bridge = bridge(port, token.path.clone(), NONCE);

        assert_eq!(
            bridge.list_managed_skills().await.unwrap().catalog_revision,
            catalog_revision
        );
        bridge
            .scan_managed_skills(scan_id, "page_open")
            .await
            .unwrap();
        bridge
            .install_managed_skill(
                skill_id,
                install_id,
                "0.1.0",
                archive_sha256,
                catalog_revision,
            )
            .await
            .unwrap();
        bridge
            .set_managed_skill_enabled(skill_id, enabled_id, true)
            .await
            .unwrap();
        bridge
            .uninstall_managed_skill(skill_id, uninstall_id)
            .await
            .unwrap();

        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 10);
        for preflight in requests.iter().step_by(2) {
            assert!(preflight.starts_with("GET /readyz HTTP/1.1"));
            assert!(!preflight.to_ascii_lowercase().contains("authorization:"));
        }
        for authorized in requests.iter().skip(1).step_by(2) {
            assert!(authorized.to_ascii_lowercase().contains(&format!(
                "authorization: bearer {}",
                TOKEN.to_ascii_lowercase()
            )));
            assert!(!authorized.contains("/Users/"));
            assert!(!authorized.contains("SKILL.md"));
        }
        assert!(requests[1].starts_with("GET /v1/skills HTTP/1.1"));
        assert!(requests[3].starts_with("POST /v1/skills/scan-operations HTTP/1.1"));
        assert!(requests[5].starts_with(&format!(
            "POST /v1/skills/{skill_id}/install-operations HTTP/1.1"
        )));
        assert!(requests[7].starts_with(&format!("PUT /v1/skills/{skill_id}/enabled HTTP/1.1")));
        assert!(requests[9].starts_with(&format!(
            "POST /v1/skills/{skill_id}/uninstall-operations HTTP/1.1"
        )));
        let install_body: serde_json::Value =
            serde_json::from_str(requests[5].split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(install_body["operation_id"], install_id.to_string());
        assert_eq!(install_body["expected_version"], "0.1.0");
        assert_eq!(install_body["expected_archive_sha256"], archive_sha256);
        assert_eq!(install_body["catalog_revision"], catalog_revision);
        assert_eq!(install_body.as_object().unwrap().len(), 4);
    }

    #[test]
    fn managed_skill_accepts_closed_blocked_reason_and_degraded_runtime_visibility() {
        let blocked: HostManagedSkill = serde_json::from_value(serde_json::json!({
            "id": "yijie.content-marketing.blocked-fixture",
            "runtime_name": "blocked-fixture",
            "version": "0.1.0",
            "catalog_status": "blocked",
            "catalog_blocked_reason": "license_unverified",
            "maintenance_status": "maintained",
            "capability_readiness": "blocked",
            "installation_status": "not_installed",
            "enabled": false,
            "runtime_visible": false,
            "failure_code": ""
        }))
        .unwrap();
        assert!(validate_managed_skill(&blocked).is_ok());

        let degraded: HostManagedSkill = serde_json::from_value(serde_json::json!({
            "id": "yijie.content-marketing.copywriting",
            "runtime_name": "copywriting",
            "version": "0.1.0",
            "catalog_status": "installable",
            "maintenance_status": "maintained",
            "capability_readiness": "degraded",
            "installation_status": "installed",
            "enabled": true,
            "runtime_visible": true,
            "failure_code": ""
        }))
        .unwrap();
        assert!(validate_managed_skill(&degraded).is_ok());

        let mut invalid_installable = degraded;
        invalid_installable.catalog_blocked_reason = Some("license_unverified".to_owned());
        assert!(validate_managed_skill(&invalid_installable).is_err());

        let mut invalid = blocked;
        invalid.catalog_blocked_reason = None;
        assert!(validate_managed_skill(&invalid).is_err());
    }

    #[tokio::test]
    async fn skill_401_and_403_remain_distinct_content_free_rejections() {
        for (status, code, expected) in [
            (
                "401 Unauthorized",
                "unauthorized",
                HostErrorCode::Unauthorized,
            ),
            (
                "403 Forbidden",
                "capability_denied",
                HostErrorCode::CapabilityDenied,
            ),
        ] {
            let token = TestToken::new(0o600);
            let body = serde_json::json!({
                "error": { "code": code, "message": "Skill operation failed" }
            });
            let (port, server) = serve(vec![
                ready_response(NONCE),
                json_response(status, &body.to_string()),
            ])
            .await;
            let error = bridge(port, token.path.clone(), NONCE)
                .list_managed_skills()
                .await
                .unwrap_err();
            assert_eq!(error.kind(), HostBridgeErrorKind::Rejected);
            assert_eq!(error.code(), Some(expected));
            let requests = server.await.unwrap();
            assert_eq!(requests.len(), 2);
        }
    }

    #[tokio::test]
    async fn lifecycle_requests_are_text_only_and_offer_no_model_or_effort_selector() {
        let token = TestToken::new(0o600);
        let turn_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f24").unwrap();
        let (port, server) = serve(vec![
            ready_response(NONCE),
            json_response("201 Created", &session_body()),
            ready_response(NONCE),
            json_response(
                "202 Accepted",
                &serde_json::json!({"turn_id": turn_id}).to_string(),
            ),
            ready_response(NONCE),
            response("204 No Content", &[("Cache-Control", "no-store")], ""),
        ])
        .await;
        let bridge = bridge(port, token.path.clone(), NONCE);
        let task_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f21").unwrap();
        let session_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f22").unwrap();
        bridge
            .start_session(
                task_id,
                Path::new("/private/tmp/project-secret"),
                &HostTrace::default(),
            )
            .await
            .unwrap();
        assert_eq!(
            bridge
                .start_turn(session_id, "PROMPT_CANARY_126", &HostTrace::default())
                .await
                .unwrap(),
            turn_id
        );
        bridge
            .interrupt_turn(session_id, turn_id, &HostTrace::default())
            .await
            .unwrap();

        let requests = server.await.unwrap();
        assert!(
            requests[1].starts_with(&format!("POST /v1/tasks/{task_id}/agent-sessions HTTP/1.1"))
        );
        assert!(requests[1].contains(r#"{"cwd":"/private/tmp/project-secret"}"#));
        assert!(requests[3].contains(r#"{"input":"PROMPT_CANARY_126"}"#));
        assert!(!requests[3].contains("reasoning_effort"));
        assert!(!requests[3].contains("model"));
        assert!(requests[5].ends_with("\r\n\r\n{}"));
    }

    #[tokio::test]
    async fn multimodal_turn_uses_exact_v2_wire_shape_and_revalidates_image_integrity() {
        let token = TestToken::new(0o600);
        let turn_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f24").unwrap();
        let session_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f22").unwrap();
        let operation_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f60").unwrap();
        let file_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f61").unwrap();
        let image_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f62").unwrap();
        let image = crate::chat::attachment::test_image_bytes("png");
        let encoded = base64::engine::general_purpose::STANDARD.encode(&image);
        let blocks = vec![
            HostTurnInputBlock::Text {
                text: "Compare the attachment".to_owned(),
                skills: Vec::new(),
            },
            HostTurnInputBlock::File {
                attachment_id: file_id,
                safe_name: "quarterly-total.csv".to_owned(),
                media_type: "text/csv".to_owned(),
                size_bytes: 19,
                sha256: format!("{:x}", Sha256::digest(b"quarter,total\nQ1,42")),
                context_chunks: vec!["quarter,total Q1,42".to_owned()],
            },
            HostTurnInputBlock::Image {
                attachment_id: image_id,
                media_type: "image/png".to_owned(),
                size_bytes: image.len(),
                sha256: format!("{:x}", Sha256::digest(&image)),
                data_url: format!("data:image/png;base64,{encoded}"),
            },
        ];
        let (port, server) = serve(vec![
            ready_response(NONCE),
            json_response(
                "202 Accepted",
                &serde_json::json!({"turn_id": turn_id}).to_string(),
            ),
        ])
        .await;
        let bridge = bridge(port, token.path.clone(), NONCE);
        assert!(bridge
            .start_turn_v2(session_id, Uuid::nil(), &blocks, &HostTrace::default())
            .await
            .is_err());
        assert_eq!(
            bridge
                .start_turn_v2(session_id, operation_id, &blocks, &HostTrace::default(),)
                .await
                .unwrap(),
            turn_id
        );
        let requests = server.await.unwrap();
        assert!(requests[1].starts_with(&format!(
            "POST /v2/agent-sessions/{session_id}/turns HTTP/1.1"
        )));
        let body = requests[1].split("\r\n\r\n").nth(1).unwrap();
        let value: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(value["operation_id"], operation_id.to_string());
        assert_eq!(
            value["content_blocks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|block| block["type"].as_str().unwrap())
                .collect::<Vec<_>>(),
            vec!["text", "file", "image"]
        );
        assert_eq!(value["content_blocks"][1]["name"], "quarterly-total.csv");
        assert_eq!(value["content_blocks"][2]["size_bytes"], image.len());
        assert!(value.get("reasoning_effort").is_none());

        let mut invalid = blocks;
        if let HostTurnInputBlock::Image { sha256, .. } = &mut invalid[2] {
            *sha256 = "0".repeat(64);
        }
        assert!(validate_turn_v2_blocks(&invalid).is_err());
    }

    #[test]
    fn start_turn_v2_adapter_serializes_canonical_contract_projection() {
        let mut expected: serde_json::Value = serde_json::from_str(include_str!(
            "../../fixtures/agent-host-v2/turn-request.json"
        ))
        .unwrap();
        let expected_object = expected.as_object_mut().unwrap();
        for optional_field in [
            "trace_id",
            "request_id",
            "tenant_id",
            "user_id",
            "reasoning_effort",
        ] {
            expected_object.remove(optional_field);
        }

        let blocks = vec![
            HostTurnInputBlock::Text {
                text: "Compare the attached quarterly total with the image.".to_owned(),
                skills: Vec::new(),
            },
            HostTurnInputBlock::File {
                attachment_id: Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f61")
                    .unwrap(),
                safe_name: "quarterly-total.csv".to_owned(),
                media_type: "text/csv".to_owned(),
                size_bytes: 20,
                sha256: "7c7c58d54de2f1f1e5d95d22656ef4ce9cd239f7d7aa7bf62194d1d999a571fd"
                    .to_owned(),
                context_chunks: vec!["quarter,total\nQ1,42".to_owned()],
            },
            HostTurnInputBlock::Image {
                attachment_id: Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f62")
                    .unwrap(),
                media_type: "image/png".to_owned(),
                size_bytes: 68,
                sha256: "431ced6916a2a21a156e38701afe55bbd7f88969fbbfc56d7fe099d47f265460"
                    .to_owned(),
                data_url: "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
                    .to_owned(),
            },
        ];
        validate_turn_v2_blocks(&blocks).unwrap();
        let trace = HostTrace::default();
        let request = StartTurnV2Request {
            operation_id: Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f60").unwrap(),
            trace: &trace,
            content_blocks: &blocks,
        };

        assert_eq!(serde_json::to_value(request).unwrap(), expected);
    }

    #[tokio::test]
    async fn accepted_v2_turn_with_invalid_response_is_retryable_but_conflict_stays_typed() {
        let token = TestToken::new(0o600);
        let session_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f22").unwrap();
        let operation_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f60").unwrap();
        let blocks = vec![HostTurnInputBlock::Text {
            text: "retry the identical canonical input".to_owned(),
            skills: Vec::new(),
        }];
        let invalid_responses = [
            response(
                "202 Accepted",
                &[("Content-Type", "application/json")],
                r#"{"turn_id":"019fbd88-cbc3-7bf1-934d-7b05cd693f24"}"#,
            ),
            response(
                "202 Accepted",
                &[("Cache-Control", "no-store")],
                r#"{"turn_id":"019fbd88-cbc3-7bf1-934d-7b05cd693f24"}"#,
            ),
            json_response("202 Accepted", r#"{"turn_id":"#),
            json_response("202 Accepted", r#"{}"#),
            json_response(
                "202 Accepted",
                r#"{"turn_id":"00000000-0000-0000-0000-000000000000"}"#,
            ),
        ];
        let mut responses = Vec::new();
        for invalid in invalid_responses {
            responses.push(ready_response(NONCE));
            responses.push(invalid);
        }
        responses.push(ready_response(NONCE));
        responses.push(json_response(
            "409 Conflict",
            r#"{"error":{"code":"turn_operation_conflict","message":"canonical input changed"}}"#,
        ));
        let (port, server) = serve(responses).await;
        let bridge = bridge(port, token.path.clone(), NONCE);

        for _ in 0..5 {
            let error = bridge
                .start_turn_v2(session_id, operation_id, &blocks, &HostTrace::default())
                .await
                .unwrap_err();
            assert_eq!(error.kind(), HostBridgeErrorKind::AcceptedResponseInvalid);
            assert_eq!(error.code(), None);
        }
        let conflict = bridge
            .start_turn_v2(session_id, operation_id, &blocks, &HostTrace::default())
            .await
            .unwrap_err();
        assert_eq!(conflict.kind(), HostBridgeErrorKind::Rejected);
        assert_eq!(conflict.code(), Some(HostErrorCode::TurnOperationConflict));

        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 12);
    }

    #[tokio::test]
    async fn resume_posts_exact_session_identity_and_requires_idle_model_ready_projection() {
        let token = TestToken::new(0o600);
        let (port, server) = serve(vec![
            ready_response(NONCE),
            json_response("200 OK", &session_body()),
        ])
        .await;
        let bridge = bridge(port, token.path.clone(), NONCE);
        let session_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f22").unwrap();
        let resumed = bridge
            .resume_session(session_id, &HostTrace::default())
            .await
            .unwrap();
        assert_eq!(resumed.agent_session_id, session_id);
        assert_eq!(resumed.state, HostSessionState::Idle);
        assert!(resumed.model_ready);
        assert!(resumed.active_turn_id.is_none());
        assert!(resumed.failure_code.is_none());

        let requests = server.await.unwrap();
        assert!(requests[1].starts_with(&format!(
            "POST /v1/agent-sessions/{session_id}/resume HTTP/1.1"
        )));
        assert!(requests[1].ends_with("\r\n\r\n{}"));
    }

    #[tokio::test]
    async fn nonce_mismatch_fails_before_token_read_or_protected_request() {
        let token = TestToken::new(0o644);
        let (port, server) =
            serve(vec![ready_response("019fbd88-cbc3-7bf1-934d-7b05cd693f81")]).await;
        let bridge = bridge(port, token.path.clone(), NONCE);
        let session_id = Uuid::now_v7();
        let error = bridge.get_session(session_id).await.unwrap_err();
        assert_eq!(error.kind(), HostBridgeErrorKind::InstanceMismatch);
        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 1);
        assert!(!requests[0].contains("Authorization:"));
    }

    #[test]
    fn token_reader_rejects_open_permissions_and_symlinks() {
        let open_token = TestToken::new(0o644);
        assert_eq!(
            load_owner_token(&open_token.path).unwrap_err().kind(),
            HostBridgeErrorKind::TokenUnavailable
        );

        let protected = TestToken::new(0o600);
        let link = protected.directory.join("api-token-link");
        symlink(&protected.path, &link).unwrap();
        assert_eq!(
            load_owner_token(&link).unwrap_err().kind(),
            HostBridgeErrorKind::TokenUnavailable
        );
    }

    #[tokio::test]
    async fn v2_stream_requires_schema_headers_cursor_and_redacts_reasoning() {
        let token = TestToken::new(0o600);
        let stream_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f41").unwrap();
        let data = serde_json::json!({
            "schema_version": 2,
            "event_id": "019fbd88-cbc3-7bf1-934d-7b05cd693f42",
            "stream_id": stream_id,
            "sequence": 5,
            "occurred_at": "2026-08-02T10:00:04Z",
            "task_id": "019fbd88-cbc3-7bf1-934d-7b05cd693f21",
            "agent_session_id": "019fbd88-cbc3-7bf1-934d-7b05cd693f22",
            "codex_thread_id": "019fbd88-cbc3-7bf1-934d-7b05cd693f23",
            "turn_id": "019fbd88-cbc3-7bf1-934d-7b05cd693f24",
            "item_id": "reasoning-item",
            "event_type": "item.reasoning_text.delta",
            "terminal": false,
            "payload": {"content_index": 0, "delta": "RAW_REASONING_CANARY_126"}
        });
        let sse_body =
            format!("id: {stream_id}:5\nevent: item.reasoning_text.delta\ndata: {data}\n\n");
        let stream_response = response(
            "200 OK",
            &[
                ("Content-Type", "text/event-stream"),
                ("Cache-Control", "no-store"),
                ("X-Accel-Buffering", "no"),
                ("X-Yijie-Event-Schema-Version", "2"),
                ("X-Yijie-Event-Stream-ID", stream_id.to_string().as_str()),
            ],
            &sse_body,
        );
        let (port, server) = serve(vec![ready_response(NONCE), stream_response]).await;
        let bridge = bridge(port, token.path.clone(), NONCE);
        let session_id = Uuid::parse_str("019fbd88-cbc3-7bf1-934d-7b05cd693f22").unwrap();
        let cursor = HostEventCursor::new(stream_id, 4).unwrap();
        let mut stream = bridge
            .open_event_stream_v2(session_id, Some(cursor))
            .await
            .unwrap();
        let event = stream.next_event().await.unwrap().unwrap();
        assert_eq!(event.cursor.sequence, 5);
        assert!(!format!("{event:?}").contains("RAW_REASONING_CANARY_126"));
        assert!(stream.next_event().await.unwrap().is_none());

        let requests = server.await.unwrap();
        assert!(requests[1].starts_with(&format!(
            "GET /v2/agent-sessions/{session_id}/events?event_schema_version=2 HTTP/1.1"
        )));
        assert!(requests[1].contains(&format!("last-event-id: {stream_id}:4")));
    }

    #[tokio::test]
    async fn v4_idle_stream_returns_transport_error_without_advancing_durable_cursor() {
        let token = TestToken::new(0o600);
        let stream_id = Uuid::now_v7();
        let agent_session_id = Uuid::now_v7();
        let cursor = HostEventCursor::new(stream_id, 10).unwrap();
        let (port, server) = serve_idle_event_stream(stream_id, 4).await;
        let bridge = bridge(port, token.path.clone(), NONCE);
        let mut stream = bridge
            .open_event_stream_v4(agent_session_id, Some(cursor))
            .await
            .unwrap();

        let error = stream.next_stream_event().await.unwrap_err();
        assert_eq!(error.kind(), HostBridgeErrorKind::Transport);

        let requests = server.await.unwrap();
        assert!(requests[1].starts_with(&format!(
            "GET /v4/agent-sessions/{agent_session_id}/events?event_schema_version=4 HTTP/1.1"
        )));
        assert!(requests[1].contains(&format!("last-event-id: {stream_id}:10")));
    }

    #[tokio::test]
    async fn v2_idle_stream_does_not_inherit_feat134_recovery_timeout() {
        let token = TestToken::new(0o600);
        let stream_id = Uuid::now_v7();
        let agent_session_id = Uuid::now_v7();
        let (port, server) = serve_idle_event_stream(stream_id, 2).await;
        let bridge = bridge(port, token.path.clone(), NONCE);
        let mut stream = bridge
            .open_event_stream_v2(agent_session_id, None)
            .await
            .unwrap();

        let outcome =
            tokio::time::timeout(EVENT_STREAM_IDLE_TIMEOUT * 2, stream.next_stream_event()).await;
        assert!(outcome.is_err());

        let requests = server.await.unwrap();
        assert!(requests[1].starts_with(&format!(
            "GET /v2/agent-sessions/{agent_session_id}/events?event_schema_version=2 HTTP/1.1"
        )));
    }

    #[tokio::test]
    async fn v3_stream_uses_only_exact_negotiated_route_and_returns_common_artifact_envelope() {
        let token = TestToken::new(0o600);
        let stream_id = Uuid::now_v7();
        let agent_session_id = Uuid::now_v7();
        let event_id = Uuid::now_v7();
        let data = serde_json::json!({
            "schema_version": 3,
            "event_id": event_id,
            "stream_id": stream_id,
            "sequence": 1,
            "occurred_at": "2026-08-20T00:00:00Z",
            "task_id": Uuid::now_v7(),
            "agent_session_id": agent_session_id,
            "codex_thread_id": Uuid::now_v7(),
            "turn_id": Uuid::now_v7(),
            "event_type": "item.artifact.started",
            "terminal": false,
            "payload": {
                "artifact_id": Uuid::now_v7(),
                "kind": "image",
                "provenance": "synthetic",
                "status": "in_progress",
                "ordinal": 0
            }
        });
        let body = format!("id: {stream_id}:1\nevent: item.artifact.started\ndata: {data}\n\n");
        let stream_response = response(
            "200 OK",
            &[
                ("Content-Type", "text/event-stream"),
                ("Cache-Control", "no-store"),
                ("X-Accel-Buffering", "no"),
                ("X-Yijie-Event-Schema-Version", "3"),
                ("X-Yijie-Event-Stream-ID", stream_id.to_string().as_str()),
            ],
            &body,
        );
        let (port, server) = serve(vec![ready_response(NONCE), stream_response]).await;
        let bridge = bridge(port, token.path.clone(), NONCE);
        let mut stream = bridge
            .open_event_stream_v3(agent_session_id, None)
            .await
            .unwrap();
        let Some(HostStreamEvent::Artifact(event)) = stream.next_stream_event().await.unwrap()
        else {
            panic!("Artifact envelope expected");
        };
        assert_eq!(event.event_id, event_id);
        assert_eq!(event.cursor.sequence, 1);
        let requests = server.await.unwrap();
        assert!(requests[1].starts_with(&format!(
            "GET /v3/agent-sessions/{agent_session_id}/events?event_schema_version=3 HTTP/1.1"
        )));
        assert!(!requests[1].contains("/v2/"));
    }

    #[tokio::test]
    async fn host_error_messages_are_discarded_from_the_domain_error() {
        let token = TestToken::new(0o600);
        let body = r#"{"error":{"code":"session_not_found","message":"RAW_ERROR_CANARY_126"}}"#;
        let (port, server) = serve(vec![
            ready_response(NONCE),
            json_response("404 Not Found", body),
        ])
        .await;
        let bridge = bridge(port, token.path.clone(), NONCE);
        let error = bridge.get_session(Uuid::now_v7()).await.unwrap_err();
        assert_eq!(error.kind(), HostBridgeErrorKind::Rejected);
        assert_eq!(error.code(), Some(HostErrorCode::SessionNotFound));
        assert!(!format!("{error:?}").contains("RAW_ERROR_CANARY_126"));
        assert!(!error.to_string().contains("RAW_ERROR_CANARY_126"));
        let _ = server.await.unwrap();
    }

    #[test]
    fn turn_operation_conflict_is_typed_only_for_http_conflict() {
        let body =
            br#"{"error":{"code":"turn_operation_conflict","message":"canonical input changed"}}"#;
        let conflict = parse_rejection_body(StatusCode::CONFLICT, body);
        assert_eq!(conflict.kind(), HostBridgeErrorKind::Rejected);
        assert_eq!(conflict.code(), Some(HostErrorCode::TurnOperationConflict));

        for status in [
            StatusCode::BAD_REQUEST,
            StatusCode::UNAUTHORIZED,
            StatusCode::NOT_FOUND,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::BAD_GATEWAY,
        ] {
            let rejected = parse_rejection_body(status, body);
            assert_eq!(rejected.kind(), HostBridgeErrorKind::Protocol);
            assert_eq!(rejected.code(), None);
        }
    }

    #[tokio::test]
    async fn cleanup_complete_and_incomplete_are_content_free_typed_outcomes() {
        let token = TestToken::new(0o600);
        let complete_operation = Uuid::now_v7();
        let incomplete_operation = Uuid::now_v7();
        let complete = serde_json::json!({
            "operation_id": complete_operation,
            "outcome": "complete",
            "surfaces": {
                "runtime_thread_tree": "complete",
                "host_mapping": "complete",
                "host_replay": "complete"
            }
        })
        .to_string();
        let incomplete = serde_json::json!({
            "operation_id": incomplete_operation,
            "outcome": "incomplete",
            "surfaces": {
                "runtime_thread_tree": "complete",
                "host_mapping": "incomplete",
                "host_replay": "not_attempted"
            },
            "error": {
                "code": "cleanup_incomplete",
                "reason_code": "host_mapping_cleanup_failed",
                "message": "content-free cleanup result"
            }
        })
        .to_string();
        let (port, server) = serve(vec![
            ready_response(NONCE),
            json_response("200 OK", &complete),
            ready_response(NONCE),
            json_response("409 Conflict", &incomplete),
        ])
        .await;
        let bridge = bridge(port, token.path.clone(), NONCE);
        let session_id = Uuid::now_v7();
        let complete_result = bridge
            .cleanup_session(session_id, complete_operation, &HostTrace::default())
            .await
            .unwrap();
        assert!(matches!(
            complete_result,
            HostCleanupOutcome::Complete { operation_id } if operation_id == complete_operation
        ));
        let incomplete_result = bridge
            .cleanup_session(session_id, incomplete_operation, &HostTrace::default())
            .await
            .unwrap();
        assert!(matches!(
            incomplete_result,
            HostCleanupOutcome::Incomplete {
                operation_id,
                reason: super::super::host_domain::HostCleanupReason::HostMappingCleanupFailed,
                ..
            } if operation_id == incomplete_operation
        ));
        let _ = server.await.unwrap();
    }
    #[tokio::test]
    async fn feat155_3b2_recovery_gets_use_health_and_owner_without_runtime_ready() {
        let token = TestToken::new(0o600);
        let task = Uuid::now_v7();
        let session = Uuid::now_v7();
        let op = Uuid::now_v7();
        let turn = Uuid::now_v7();
        let health = || {
            response(
                "200 OK",
                &[
                    ("Content-Type", "application/json"),
                    ("Cache-Control", "no-store"),
                    ("X-Yijie-Host-Instance-Nonce", NONCE),
                ],
                r#"{"service":"yijie-agent-host","status":"ok"}"#,
            )
        };
        let mapping = serde_json::json!({"task_id":task,"agent_session_id":session,"mapping_state":"reserved","responding_host_instance_id":NONCE});
        let operation = serde_json::json!({"agent_session_id":session,"operation_id":op,"state":"accepted","turn_id":turn});
        let (port, server) = serve(vec![
            health(),
            json_response("200 OK", &mapping.to_string()),
            health(),
            json_response("200 OK", &operation.to_string()),
        ])
        .await;
        let gate =
            super::super::lifecycle::Lifecycle::new(super::super::lifecycle::Phase::Recovering);
        let host = HostBridge::from_connection(HostConnection {
            port,
            token_path: token.path.clone(),
            instance_nonce: NONCE.into(),
        })
        .unwrap()
        .with_lifecycle(gate);
        assert_eq!(
            host.schedule_session_mapping(task)
                .await
                .unwrap()
                .unwrap()
                .mapping_state,
            super::super::schedules::recovery_generated::MappingState::Reserved
        );
        assert_eq!(
            host.schedule_turn_operation(session, op)
                .await
                .unwrap()
                .unwrap()
                .turn_id,
            Some(turn.to_string())
        );
        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 4);
        assert!(requests
            .iter()
            .all(|r| r.starts_with("GET ") && !r.contains("/readyz")));
        for r in [&requests[1], &requests[3]] {
            assert!(r.to_ascii_lowercase().contains(&format!(
                "authorization: bearer {}",
                TOKEN.to_ascii_lowercase()
            )));
            assert!(!r.lines().next().unwrap().contains('?'));
        }
    }
    #[tokio::test]
    async fn feat155_3b2_missing_recovery_is_not_execution_absence() {
        let token = TestToken::new(0o600);
        let task = Uuid::now_v7();
        let health = response(
            "200 OK",
            &[
                ("Content-Type", "application/json"),
                ("Cache-Control", "no-store"),
                ("X-Yijie-Host-Instance-Nonce", NONCE),
            ],
            r#"{"service":"yijie-agent-host","status":"ok"}"#,
        );
        let (port, server) = serve(vec![
            health,
            json_response(
                "404 Not Found",
                r#"{"error":{"code":"recovery_record_not_found","message":"No current record"}}"#,
            ),
        ])
        .await;
        let host = HostBridge::from_connection(HostConnection {
            port,
            token_path: token.path.clone(),
            instance_nonce: NONCE.into(),
        })
        .unwrap();
        assert!(host.schedule_session_mapping(task).await.unwrap().is_none());
        server.await.unwrap();
    }
    #[test]
    fn feat155_3b2_generated_recovery_validates_dependent_fields_and_emits_native_values() {
        use super::super::schedules::recovery_generated::*;
        let id = NONCE;
        for state in ["reserved", "bound"] {
            let mut v =
                serde_json::json!({"task_id":id,"agent_session_id":id,"mapping_state":state});
            assert_eq!(
                serde_json::from_value::<SessionMapping>(v.clone()).is_ok(),
                state == "reserved"
            );
            v["codex_thread_id"] = id.into();
            assert_eq!(
                serde_json::from_value::<SessionMapping>(v.clone()).is_ok(),
                state == "bound"
            );
        }
        for state in ["pending", "uncertain", "accepted"] {
            let mut v = serde_json::json!({"agent_session_id":id,"operation_id":id,"state":state});
            assert_eq!(
                serde_json::from_value::<TurnOperationResult>(v.clone()).is_ok(),
                state != "accepted"
            );
            v["turn_id"] = id.into();
            assert_eq!(
                serde_json::from_value::<TurnOperationResult>(v).is_ok(),
                state == "accepted"
            );
        }
        let valid =
            serde_json::json!({"task_id":id,"agent_session_id":id,"mapping_state":"reserved"});
        let mut null = valid.clone();
        null["responding_host_instance_id"] = serde_json::Value::Null;
        assert!(serde_json::from_value::<SessionMapping>(null).is_err());
        let mut unknown = valid.clone();
        unknown["mapping_state"] = "future".into();
        assert!(serde_json::from_value::<SessionMapping>(unknown).is_err());
        let mut extra = valid.clone();
        extra["future_field"] = true.into();
        assert!(serde_json::from_value::<SessionMapping>(extra).is_err());
        let mapping: SessionMapping = serde_json::from_value(valid).unwrap();
        let operation = TurnOperationResult {
            agent_session_id: id.into(),
            operation_id: id.into(),
            state: OperationState::Accepted,
            turn_id: Some(id.into()),
            responding_host_instance_id: None,
        };
        operation.validate().unwrap();
        if let Ok(path) = std::env::var("FEAT155_RECOVERY_PRODUCER_OUTPUT") {
            std::fs::write(
                path,
                serde_json::to_vec_pretty(
                    &serde_json::json!({"mapping":mapping,"operation":operation}),
                )
                .unwrap(),
            )
            .unwrap();
        }
    }
    #[tokio::test]
    async fn feat155_3b2_sleep_during_readiness_blocks_permission_turn_before_io() {
        let token = TestToken::new(0o600);
        let gate = super::super::lifecycle::Lifecycle::default();
        let changed = gate.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = read_request(&mut stream).await;
            assert!(request.starts_with("GET /readyz "));
            changed.transition(super::super::lifecycle::Phase::Suspended);
            stream
                .write_all(ready_response(NONCE).as_bytes())
                .await
                .unwrap();
            stream.shutdown().await.unwrap();
        });
        let host = HostBridge::from_connection(HostConnection {
            port,
            token_path: token.path.clone(),
            instance_nonce: NONCE.into(),
        })
        .unwrap()
        .with_lifecycle(gate);
        let result = host
            .start_permission_turn(
                Uuid::now_v7(),
                Uuid::now_v7(),
                &[HostTurnInputBlock::Text {
                    text: "普通测试".into(),
                    skills: Vec::new(),
                }],
                &HostTrace::default(),
                super::super::runtime_permissions::PermissionMode::Ask,
            )
            .await;
        assert_eq!(result.unwrap_err().kind(), HostBridgeErrorKind::NotReady);
        server.await.unwrap();
    }
}

mod scheduled_draft;

// Native question transport shares the existing authenticated loopback client.
impl HostBridge {
    pub async fn context_window(
        &self,
        session: Uuid,
        include_history: bool,
        include_last_observation: bool,
    ) -> Result<super::context_window_generated::ContextWindowSnapshot, HostBridgeError> {
        require_non_nil(session)?;
        let last = if include_last_observation { "&include_last_observation=true" } else { "" };
        let response = self
            .authorized_request(Method::GET, &format!("/v1/agent-sessions/{session}/context-window?include_history={include_history}{last}"))
            .await?
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| transport_error())?;
        if response.status() != StatusCode::OK {
            return Err(parse_rejection(response).await);
        }
        let value: super::context_window_generated::ContextWindowSnapshot =
            serde_json::from_slice(&read_json_body(response).await?).map_err(|_| protocol_error())?;
        value.validate().map_err(|_| protocol_error())?;
        if value.last_observation.is_some() && (!include_last_observation || value.sample.is_some() || value.thread_id.as_deref().is_none_or(str::is_empty)) {
            return Err(protocol_error());
        }
        Ok(value)
    }

    pub async fn user_input_snapshot(
        &self,
        session: Uuid,
    ) -> Result<super::user_input_generated::UserInputSnapshot, HostBridgeError> {
        require_non_nil(session)?;
        let response = self
            .authorized_request(
                Method::GET,
                &format!("/v1/agent-sessions/{session}/user-input"),
            )
            .await?
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| transport_error())?;
        if response.status() != StatusCode::OK {
            return Err(parse_user_input_rejection(response).await);
        }
        let value: super::user_input_generated::UserInputSnapshot =
            serde_json::from_slice(&read_json_body(response).await?)
                .map_err(|_| protocol_error())?;
        value.validate().map_err(|_| protocol_error())?;
        let mut ids = std::collections::HashSet::new();
        if value.requests.iter().any(|r| {
            !ids.insert(r.request_id.clone())
                || !matches!(r.state.as_str(), "pending" | "submitting")
        }) {
            return Err(protocol_error());
        }
        Ok(value)
    }
    pub async fn user_input_request(
        &self,
        session: Uuid,
        id: Uuid,
        action: &str,
        answer: Option<&super::user_input_generated::UserInputAnswerRequest>,
    ) -> Result<super::user_input_generated::UserInputRequest, HostBridgeError> {
        require_non_nil(session)?;
        require_non_nil(id)?;
        let base = format!("/v1/agent-sessions/{session}/user-input/{id}");
        let response = match action {
            "read" => self
                .authorized_request(Method::GET, &base)
                .await?
                .timeout(REQUEST_TIMEOUT)
                .send()
                .await
                .map_err(|_| transport_error())?,
            "touch" => {
                self.send_json(
                    Method::POST,
                    &format!("{base}/touch"),
                    &serde_json::json!({}),
                )
                .await?
            }
            "answer" => {
                let input = answer.ok_or_else(protocol_error)?;
                input.validate().map_err(|_| protocol_error())?;
                self.send_json(
                    Method::POST,
                    &format!("{base}/answer"),
                    &serde_json::to_value(input).map_err(|_| protocol_error())?,
                )
                .await?
            }
            _ => return Err(protocol_error()),
        };
        if response.status() != StatusCode::OK {
            return Err(parse_user_input_rejection(response).await);
        }
        let value: super::user_input_generated::UserInputRequest =
            serde_json::from_slice(&read_json_body(response).await?)
                .map_err(|_| protocol_error())?;
        value.validate().map_err(|_| protocol_error())?;
        if value.request_id != id.to_string() {
            return Err(protocol_error());
        }
        Ok(value)
    }
}

// Question routes have their own existing closed error contract. A plain 404,
// unknown code or malformed body cannot prove that an original request ended.
async fn parse_user_input_rejection(response: Response) -> HostBridgeError {
    let status = response.status();
    let Ok(bytes) = read_json_body(response).await else {
        return protocol_error();
    };
    parse_user_input_rejection_body(status, &bytes)
}

fn parse_user_input_rejection_body(status: StatusCode, bytes: &[u8]) -> HostBridgeError {
    let Ok(value) = serde_json::from_slice::<super::user_input_generated::UserInputError>(bytes)
    else {
        return protocol_error();
    };
    if value.validate().is_err() {
        return protocol_error();
    }
    let code = match (status, value.error.code.as_str()) {
        (StatusCode::BAD_REQUEST, "invalid_request") => HostErrorCode::InvalidRequest,
        (StatusCode::UNAUTHORIZED, "unauthorized") => HostErrorCode::Unauthorized,
        (StatusCode::NOT_FOUND, "not_found") => HostErrorCode::UserInputNotFound,
        (StatusCode::CONFLICT, "conflict") => HostErrorCode::UserInputConflict,
        (StatusCode::SERVICE_UNAVAILABLE, "unavailable") => HostErrorCode::UserInputUnavailable,
        _ => return protocol_error(),
    };
    HostBridgeError::rejected(code)
}
