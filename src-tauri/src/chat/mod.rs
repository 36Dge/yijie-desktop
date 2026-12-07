mod application;
mod artifact;
pub(crate) mod artifact_file_native;
pub(crate) mod artifact_native;
pub(crate) mod artifact_report_native;
pub(crate) mod artifact_video_native;
mod attachment;
mod authorization;
pub(crate) mod connectors;
mod database;
mod document_preview_content;
mod document_preview_location;
pub(crate) mod document_preview_native;
mod document_preview_pdf;
mod document_preview_pdf_pages;
mod document_preview_save;

/// Shared admission/renderer for the application-owned document QA executable.
/// This is an in-process Rust interface, not a renderer IPC or permission grant.
pub fn render_document_pdf_for_cli(
    bytes: &[u8],
    page: usize,
) -> Result<(usize, usize, Vec<u8>), String> {
    attachment::validate_pdf_artifact_content(bytes)
        .map_err(|_| "PDF does not satisfy the existing document admission limits".to_owned())?;
    document_preview_pdf::render(bytes, page)
        .map_err(|_| "PDF page is unavailable or exceeds the existing rendering limits".to_owned())
}
mod message_file_preview;
#[cfg(target_os = "macos")]
pub(crate) use database::isolated_model_migration::{
    run as migrate_isolated_k3, run_daily as migrate_daily_k3,
};
mod error;
pub(crate) mod exit_owner;
pub(crate) mod experts;
mod feat134;
mod feat136;
mod feat137;
mod host_bridge;
mod host_domain;
pub(crate) mod ipc;
mod keychain;
pub(crate) fn release_rehearsal_keys(
    ws: crate::native_auth::personal::Workspace,
) -> Result<(), ChatError> {
    keychain::release_ledger_rehearsal_keys(&ChatScope::new(
        ws.user_id.to_string(),
        ws.tenant_id.to_string(),
    )?)
}
pub(crate) mod lifecycle;
mod migrations;
mod native_project;
pub(crate) mod platform_lifecycle;
mod projectless;
pub(crate) mod personal_sends;
pub(crate) mod credit_usage_labels;
mod public_tasks;
mod runtime_permissions;
pub mod schedules;
pub(crate) mod session_purpose_generated;
mod sidecar;
pub(crate) mod user_input_generated;
pub(crate) mod context_window_generated;
mod worker;

use crate::workspace_state::WorkspaceState;
use crate::feat126_secure_storage::Feat126SecureStorageProfile;
use crate::local_profile::LocalRuntimeProfile;
use crate::native_auth::NativeAuthRuntime;
use crate::skills::SkillRoots;
pub use application::{
    ArtifactResyncReason, AuthorizedConversationApplication, ConversationApplication,
    ConversationCoordinator, ConversationResyncProjection, CoordinatorOutcome, DispatchOutcome,
    LiveReasoningProjection, LiveTurnProjection, TurnProjectionSink,
};
pub use artifact::{
    decode_artifact_event_envelope_v3, decode_artifact_event_v3, ArtifactCommit, ArtifactEventV3,
    ArtifactIdentity, ArtifactKind, ArtifactManifest, ArtifactProgressStage, ArtifactProjection,
    ArtifactProvenance, ArtifactTransferOutcome, ArtifactTransferService, DownloadedArtifact,
    DownloadedResource, PendingArtifactAcknowledgement, StoredArtifactCommit, TransferDisposition,
    ARTIFACT_RETENTION_SECONDS,
};
pub use artifact_file_native::ArtifactFileNativeRuntime;
pub use artifact_native::ArtifactNativeRuntime;
pub use artifact_report_native::ArtifactReportNativeRuntime;
pub use artifact_video_native::ArtifactVideoNativeRuntime;
pub use authorization::{
    AuthoritativeChatProjection, ChatAction, ChatAuthorizationContext, ChatAuthorizationManager,
};
pub use database::{
    ActiveTurnContext, ChatRepository, ChatScope, ClaimedDeletion, ClaimedOutbox,
    CleanupSurfaceState, CreateSessionDispatch, DeletionStatus, HistoryMessage, HistoryPage,
    HistoryReasoningMetadata, HistoryTurn, InterruptTurnDispatch, OutboxKind, OutboxState,
    PendingConversation, ProjectSummary, PublicTaskBindingState, PublicTaskControlPlaneStatus,
    ReasoningItem, ReasoningPart, ReasoningStatus, RecoverySnapshot, SessionPage,
    SessionPageCursor, SessionSummary, SessionTitleSource, StartTurnDispatch, StoredEventCursor,
};
pub use error::{ChatCommandError, ChatError};
pub use feat134::{
    exact_local_enabled as feat134_exact_local_enabled, Feat134HistoryProjection,
    Feat134HistoryTurn, Feat134Hydration, Feat134Projection, SourceIdentity, TimelineDelta,
    TimelineItem, TimelineItemStatus, TimelineNotice, TimelineNoticeScope, TimelineNoticeSeverity,
    TimelinePhase, TimelinePlan, TimelinePlanStep, TimelineReasoningPart, TimelineReasoningStatus,
    TimelineTerminal, FEAT134_FLAG,
};
pub use feat136::{
    CommandCwdProjection, CommandOutputProjection, CommandProjection, CommandStatus,
    ExecutionProjection, ProjectionError, ProjectionErrorCode, SafeTextProjection,
    ToolIdentityProjection, ToolProgressProjection, ToolProjection, ToolStatus, TruncationReason,
    FEAT136_FLAG,
};
pub use feat137::{
    ApprovalProjection, ApprovalProjectionStatus, PendingApproval, PendingApprovalSnapshot,
    FEAT137_FLAG,
};
pub use host_bridge::{HostBridge, HostEventStream, HostTrace};
pub(crate) use host_bridge::{HostManagedSkill, HostSkillSnapshot};
pub use host_domain::{
    HostAgentMessagePhase, HostApprovalDecision, HostApprovalOutcome, HostApprovalRequested,
    HostApprovalResolved, HostArtifactEventV3, HostBridgeError, HostBridgeErrorKind,
    HostCleanupOutcome, HostCleanupReason, HostCleanupSurfaceStatus, HostCleanupSurfaces,
    HostErrorCode, HostEvent, HostEventCursor, HostEventKind, HostPlanStep, HostPlanStepStatus,
    HostReasoningPart, HostReasoningReason, HostReasoningStatus, HostSession, HostSessionFailure,
    HostSessionState, HostStreamEvent, HostTurnStatus,
};
pub use ipc::{
    ChatIpcRuntime, CHAT_ARTIFACT_LIVE_EVENT_CHANNEL, CHAT_EVENT_CHANNEL, CHAT_IPC_SCHEMA_VERSION,
    CHAT_IPC_V3_SCHEMA_VERSION,
};
pub use keychain::{
    DatabaseKey, DatabaseKeyStore, ReceiptKey, ReceiptKeyStore, DATABASE_KEYCHAIN_ACCOUNT,
    DATABASE_KEYCHAIN_SERVICE, RECEIPT_KEYCHAIN_ACCOUNT, RECEIPT_KEYCHAIN_SERVICE,
};
use keychain::{ProtectedDatabaseKeyStore, ProtectedReceiptKeyStore};
pub use migrations::{catalog_digests, validate_embedded_migrations, LATEST_SCHEMA_VERSION};
pub use public_tasks::{
    NativePublicTaskControlPlane, PublicTaskControlPlane, PublicTaskCreateIntent,
    PublicTaskCreateOutcome, PublicTaskIssueCode,
};
use serde::Serialize;
use sidecar::{SidecarState, SidecarSupervisor};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;
use uuid::Uuid;
use worker::DatabaseWorker;

// The feature handler deliberately omits these production commands and private URI protocols.
// Referencing the function items keeps their normal compile coverage without making them
// invokable from the WebView.
#[cfg(feature = "feat126-s10-driver")]
pub(crate) fn feat126_s10_driver_unregistered_command_guard() {
    let _ = ipc::chat_pick_project_v1;
    let _ = ipc::chat_set_project_pinned_v1;
    let _ = ipc::chat_remove_project_v1;
    let _ = ipc::chat_create_session_v1;
    let _ = ipc::chat_submit_turn_v1;
    let _ = ipc::chat_pick_attachments_v2;
    let _ = ipc::chat_attachment_presentation_v2;
    let _ = ipc::chat_list_draft_attachments_v2;
    let _ = ipc::chat_import_attachments_v2;
    let _ = ipc::chat_remove_attachment_v2;
    let _ = ipc::chat_create_session_v2;
    let _ = ipc::chat_submit_turn_v2;
    let _ = ipc::chat_load_history_v2;
    let _ = ipc::chat_load_history_v3;
    let _ = ipc::chat_resync_session_v2;
    let _ = ipc::chat_decide_approval_v6;
    let _ = ipc::chat_list_sessions_v1;
    let _ = ipc::chat_load_history_v1;
    let _ = ipc::chat_load_reasoning_v1;
    let _ = ipc::chat_rename_session_v1;
    let _ = ipc::chat_set_session_pinned_v1;
    let _ = ipc::chat_interrupt_turn_v1;
    let _ = ipc::chat_delete_session_v1;
    let _ = ipc::chat_get_cleanup_status_v1;
    let _ = ipc::chat_get_session_control_plane_v1;
    let _ = ipc::chat_resync_session_v1;
    let _ = ipc::chat_subscribe_session_v1;
    let _ = ipc::chat_unsubscribe_session_v1;
    let _ = ipc::chat_cancel_request_v1;
    let _ = artifact_native::chat_open_artifact_image_preview_v1;
    let _ = artifact_native::chat_release_artifact_image_preview_v1;
    let _ = artifact_native::chat_save_artifact_image_v1;
    let _ = artifact_native::handle_preview_protocol;
    let _ = artifact_video_native::chat_open_artifact_video_preview_v1;
    let _ = artifact_video_native::chat_release_artifact_video_preview_v1;
    let _ = artifact_video_native::chat_save_artifact_video_v1;
    let _ = artifact_video_native::handle_video_protocol;
    let _ = artifact_file_native::chat_read_artifact_file_preview_v1;
    let _ = artifact_file_native::chat_save_artifact_file_v1;
    let _ = artifact_report_native::chat_read_artifact_report_preview_v1;
    let _ = artifact_report_native::chat_save_artifact_report_v1;
}

const CONTRACT_COMMIT: &str = "aeccf5d561bd4259389cdb325bae84ce3e0dea86";
const ARTIFACTS_V3_FLAG: &str = "YIJIE_CHAT_ARTIFACTS_V3_ENABLED";

fn artifacts_v3_transfer_enabled(value: Option<&str>) -> bool {
    value == Some("true")
}

// Built-in media is a producer/receiver pair. Legacy artifact-only clients
// can still opt into transfer independently.
fn artifact_delivery_enabled() -> bool {
    artifact_media::enabled() || artifacts_v3_transfer_enabled(std::env::var(ARTIFACTS_V3_FLAG).ok().as_deref())
}

#[derive(Clone)]
struct LocalChatConfig {
    schedule_selection: schedules::candidate::Selection,
    chat_directory: PathBuf,
    demo_fast_secret_directory: Option<PathBuf>,
    scope: database::ChatScope,
    secure_storage: Option<Arc<Feat126SecureStorageProfile>>,
    public_tasks: Arc<dyn PublicTaskControlPlane>,
    demo_fast: bool,
    feat134_streaming_enabled: bool,
    feat136_streaming_enabled: bool,
    feat137_streaming_enabled: bool,
}

enum RuntimeMode {
    Disabled,
    Invalid,
    Local(LocalChatConfig),
}

pub struct ChatRuntime {
    pub(crate) lifecycle: lifecycle::Lifecycle,
    schedule_authority: Option<NativeAuthRuntime>,
    mode: RuntimeMode,
    authorization: Option<ChatAuthorizationManager>,
    worker: Mutex<Option<DatabaseWorker>>,
    initialization: Mutex<()>,
    connector_startup: Mutex<connectors::StartupState>,
    sidecar: Option<Arc<SidecarSupervisor>>,
    host_bridge: Mutex<Option<Arc<HostBridge>>>,
}

#[derive(Debug, Serialize)]
pub struct ChatFoundationStatus {
    pub state: &'static str,
    pub schema_version: Option<i64>,
    pub contract_commit: &'static str,
    pub sidecar: SidecarState,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChatReadinessLifecycle {
    Starting,
    Ready,
    Blocked,
    Recovering,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChatHostReadiness {
    Starting,
    Ready,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChatRuntimeReadiness {
    Starting,
    Ready,
    Unavailable,
    VersionMismatch,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChatStorageReadiness {
    Ready,
    ReadOnly,
    Full,
    Corrupt,
    MigrationFailed,
    Unavailable,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatLocalReadiness {
    pub lifecycle: ChatReadinessLifecycle,
    pub host: ChatHostReadiness,
    pub runtime: ChatRuntimeReadiness,
    pub storage: ChatStorageReadiness,
    pub can_send: bool,
    pub issue_code: Option<&'static str>,
    pub retryable: bool,
    pub recovery: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

impl ChatRuntime {
    pub(crate) fn from_environment(
        app_data_directory: PathBuf,
        secure_storage: Option<Arc<Feat126SecureStorageProfile>>,
        secure_storage_invalid: bool,
        native_auth: NativeAuthRuntime,
        local_profile: LocalRuntimeProfile,
        skill_roots: Option<SkillRoots>,
    ) -> Self {
        let feat134_streaming_enabled = match feat134::exact_local_enabled(
            std::env::var(feat134::FEAT134_FLAG).ok().as_deref(),
            std::env::var("YIJIE_ENV").ok().as_deref(),
            std::env::var("YIJIE_LOCAL_PROFILE").ok().as_deref(),
        ) {
            Ok(enabled) => enabled,
            Err(_) => {
                return Self {
                    mode: RuntimeMode::Invalid,
                    authorization: None,
                    worker: Mutex::new(None),
                    initialization: Mutex::new(()),
                    connector_startup: Mutex::new(connectors::StartupState::default()),
                    sidecar: None,
                    host_bridge: Mutex::new(None),
                    lifecycle: lifecycle::Lifecycle::new(lifecycle::Phase::Recovering),
                    schedule_authority: Some(native_auth.clone()),
                };
            }
        };
        let feat136_streaming_enabled = match feat134::exact_local_enabled(
            std::env::var(feat136::FEAT136_FLAG).ok().as_deref(),
            std::env::var("YIJIE_ENV").ok().as_deref(),
            std::env::var("YIJIE_LOCAL_PROFILE").ok().as_deref(),
        ) {
            Ok(enabled) if !enabled || feat134_streaming_enabled => enabled,
            Ok(_) | Err(_) => {
                return Self {
                    mode: RuntimeMode::Invalid,
                    authorization: None,
                    worker: Mutex::new(None),
                    initialization: Mutex::new(()),
                    connector_startup: Mutex::new(connectors::StartupState::default()),
                    sidecar: None,
                    host_bridge: Mutex::new(None),
                    lifecycle: lifecycle::Lifecycle::new(lifecycle::Phase::Recovering),
                    schedule_authority: Some(native_auth.clone()),
                };
            }
        };
        let feat137_streaming_enabled = match feat134::exact_local_enabled(
            std::env::var(feat137::FEAT137_FLAG).ok().as_deref(),
            std::env::var("YIJIE_ENV").ok().as_deref(),
            std::env::var("YIJIE_LOCAL_PROFILE").ok().as_deref(),
        ) {
            // Owner permanently terminated FEAT-137; stale opt-ins fail closed.
            Ok(false) => false,
            Ok(_) | Err(_) => {
                return Self {
                    mode: RuntimeMode::Invalid,
                    authorization: None,
                    worker: Mutex::new(None),
                    initialization: Mutex::new(()),
                    connector_startup: Mutex::new(connectors::StartupState::default()),
                    sidecar: None,
                    host_bridge: Mutex::new(None),
                    lifecycle: lifecycle::Lifecycle::new(lifecycle::Phase::Recovering),
                    schedule_authority: Some(native_auth.clone()),
                };
            }
        };
        if std::env::var("YIJIE_CHAT_LOCAL_ENABLED").as_deref() != Ok("true") {
            return Self {
                mode: if feat134_streaming_enabled
                    || feat136_streaming_enabled
                    || feat137_streaming_enabled
                {
                    RuntimeMode::Invalid
                } else {
                    RuntimeMode::Disabled
                },
                authorization: None,
                worker: Mutex::new(None),
                initialization: Mutex::new(()),
                connector_startup: Mutex::new(connectors::StartupState::default()),
                sidecar: None,
                host_bridge: Mutex::new(None),
                lifecycle: lifecycle::Lifecycle::new(lifecycle::Phase::Recovering),
                schedule_authority: Some(native_auth.clone()),
            };
        }
        let candidate_requested = std::env::var(schedules::candidate::FLAG).ok();
        let daily_requested = std::env::var(schedules::candidate::DAILY_FLAG).ok();
        let selection = schedules::candidate::Selection::resolve(
            local_profile.is_demo_fast(),
            candidate_requested.as_deref(),
            daily_requested.as_deref(),
        );
        let candidate_invalid = selection.is_err();
        let selection = selection.unwrap_or(schedules::candidate::Selection::Disabled);
        let local_data = app_data_directory.join(selection.data_directory());
        let mut mode = if secure_storage_invalid
            || candidate_invalid
            || std::env::var("YIJIE_ENV").as_deref() != Ok("local")
        {
            RuntimeMode::Invalid
        } else {
            match (
                std::env::var("YIJIE_CHAT_LOCAL_OWNER_USER_ID"),
                std::env::var("YIJIE_CHAT_LOCAL_TENANT_ID"),
            ) {
                (Ok(owner), Ok(tenant)) => match database::ChatScope::new(owner, tenant) {
                    Ok(scope) => match (scope.owner_uuid(), scope.tenant_uuid()) {
                        (Ok(owner_user_id), Ok(tenant_id)) => RuntimeMode::Local(LocalChatConfig {
                            schedule_selection: selection,
                            chat_directory: if local_profile.is_demo_fast() {
                                local_data.join("chat")
                            } else {
                                secure_storage
                                    .as_ref()
                                    .map(|profile| profile.desktop_app_data().join("chat"))
                                    .unwrap_or_else(|| app_data_directory.join("chat"))
                            },
                            demo_fast_secret_directory: local_profile
                                .is_demo_fast()
                                .then(|| local_data.join("secrets")),
                            public_tasks: Arc::new(NativePublicTaskControlPlane::new(
                                native_auth.clone(),
                                owner_user_id,
                                tenant_id,
                            )),
                            demo_fast: local_profile.is_demo_fast(),
                            feat134_streaming_enabled,
                            feat136_streaming_enabled,
                            feat137_streaming_enabled,
                            scope,
                            secure_storage: secure_storage.clone(),
                        }),
                        _ => RuntimeMode::Invalid,
                    },
                    Err(_) => RuntimeMode::Invalid,
                },
                _ => RuntimeMode::Invalid,
            }
        };
        let authorization = match &mode {
            RuntimeMode::Local(config) => ChatAuthorizationManager::new(&config.scope).ok(),
            RuntimeMode::Disabled | RuntimeMode::Invalid => None,
        };
        let sidecar = match SidecarSupervisor::from_environment_for_desktop(
            local_profile.is_demo_fast(),
            skill_roots,
        ) {
            Ok(supervisor) => {
                let prepared: Result<SidecarSupervisor, ChatError> = (|| {
                    let mut supervisor = supervisor;
                    if let RuntimeMode::Local(config) = &mode {
                        if config.schedule_selection.enabled() {
                            let base = config
                                .chat_directory
                                .parent()
                                .ok_or(ChatError::InvalidConfiguration)?;
                            let isolated = config.schedule_selection
                                == schedules::candidate::Selection::Isolated;
                            if isolated {
                                schedules::candidate::private_directory(base)?;
                                schedules::candidate::private_directory(&base.join("secrets"))?;
                            } else {
                                schedules::candidate::prepare_daily_directory(base)?;
                            }
                            schedules::candidate::private_directory(&config.chat_directory)?;
                            let launch = schedules::candidate::Launch::prepare(
                                &config.chat_directory,
                                &config.scope,
                            )?;
                            supervisor = supervisor.with_scheduled_tasks(base, launch, isolated)?;
                        }
                    }
                    if connectors::enabled() {
                        supervisor = supervisor.with_market_authority(
                            authorization
                                .clone()
                                .ok_or(ChatError::InvalidConfiguration)?,
                        )?;
                    }
                    Ok(supervisor)
                })();
                match prepared {
                    Ok(supervisor) => Some(Arc::new(supervisor)),
                    Err(error) => {
                        models::report_candidate_startup_error("scheduled_paths", error);
                        mode = RuntimeMode::Invalid;
                        None
                    }
                }
            }
            Err(error) => {
                models::report_candidate_startup_error("sidecar_configuration", error);
                mode = RuntimeMode::Invalid;
                None
            }
        };
        Self {
            mode,
            authorization,
            worker: Mutex::new(None),
            initialization: Mutex::new(()),
            connector_startup: Mutex::new(connectors::StartupState::default()),
            sidecar,
            host_bridge: Mutex::new(None),
            lifecycle: lifecycle::Lifecycle::new(lifecycle::Phase::Recovering),
            schedule_authority: Some(native_auth.clone()),
        }
    }

    /// Each verified login receives its own account-scoped runtime.
    pub(crate) fn from_personal(
        base: &std::path::Path,
        ws: crate::native_auth::personal::Workspace,
        auth: NativeAuthRuntime,
        skill_roots: Option<crate::skills::SkillRoots>,
    ) -> Result<Self, ChatError> {
        let scope = database::ChatScope::new(ws.user_id.to_string(), ws.tenant_id.to_string())?;
        let account_root = personal_sends::account_directory(base, ws)?;
        let directory = account_root.join("chat");
        schedules::candidate::private_directory(&directory)?;
        let authorization = ChatAuthorizationManager::new(&scope)?;
        let sidecar = if std::env::var("YIJIE_PERSONAL_QUALIFICATION").as_deref() == Ok("true") {
            None
        } else {
            match SidecarSupervisor::for_personal(
                &account_root,
                &scope,
                skill_roots,
                authorization.clone(),
            ) {
                Ok(supervisor) => Some(Arc::new(supervisor)),
                Err(error) => {
                    models::report_candidate_startup_error("personal_host", error);
                    None
                }
            }
        };
        Ok(Self {
            mode: RuntimeMode::Local(LocalChatConfig {
                schedule_selection: if sidecar.is_some() {
                    schedules::candidate::Selection::Personal
                } else {
                    schedules::candidate::Selection::Disabled
                },
                chat_directory: directory,
                demo_fast_secret_directory: None,
                scope,
                secure_storage: None,
                public_tasks: Arc::new(NativePublicTaskControlPlane::new(
                    auth.clone(),
                    ws.user_id,
                    ws.tenant_id,
                )),
                demo_fast: false,
                feat134_streaming_enabled: false,
                feat136_streaming_enabled: false,
                feat137_streaming_enabled: false,
            }),
            authorization: Some(authorization),
            worker: Mutex::new(None),
            initialization: Mutex::new(()),
            connector_startup: Mutex::new(connectors::StartupState::default()),
            sidecar,
            host_bridge: Mutex::new(None),
            lifecycle: lifecycle::Lifecycle::new(lifecycle::Phase::Recovering),
            schedule_authority: Some(auth),
        })
    }
    pub(crate) fn matches_personal(&self, ws: crate::native_auth::personal::Workspace) -> bool {
        matches!(&self.mode,RuntimeMode::Local(c) if c.scope.owner_uuid().ok()==Some(ws.user_id) && c.scope.tenant_uuid().ok()==Some(ws.tenant_id))
    }
    pub(crate) async fn start_personal_sidecar(
        &self,
        ws: crate::native_auth::personal::Workspace,
    ) -> Result<(), ChatError> {
        if !crate::native_auth::personal::requested() || !self.matches_personal(ws) {
            return Err(ChatError::ScopeDenied);
        }
        self.start_sidecar().await.map(|_| ())
    }
    pub(crate) async fn verify_personal_storage(
        &self,
        workspace: crate::native_auth::personal::Workspace,
    ) -> Result<(), ChatError> {
        if !self.matches_personal(workspace) {
            return Err(ChatError::ScopeDenied);
        }
        self.database().await.map(|_| ())
    }
    async fn database(&self) -> Result<DatabaseWorker, ChatError> {
        if matches!(
            self.lifecycle.phase(),
            lifecycle::Phase::Stopping | lifecycle::Phase::StopPending | lifecycle::Phase::Stopped
        ) {
            return Err(ChatError::CleanupIncomplete);
        }
        let config = match &self.mode {
            RuntimeMode::Disabled => return Err(ChatError::Disabled),
            RuntimeMode::Invalid => return Err(ChatError::InvalidConfiguration),
            RuntimeMode::Local(config) => config.clone(),
        };
        if let Some(worker) = self.worker.lock().await.clone() {
            return Ok(worker);
        }
        let _initialization = self.initialization.lock().await;
        if let Some(worker) = self.worker.lock().await.clone() {
            return Ok(worker);
        }
        let candidate = config.schedule_selection.enabled();
        let directory = config.chat_directory.clone();
        let scope = config.scope.clone();
        let (key_store, receipt_key_store) = tokio::task::spawn_blocking(move || {
            let (key_store, receipt_key_store) = match config.demo_fast_secret_directory {
                Some(directory) => (
                    ProtectedDatabaseKeyStore::new_local_demo(
                        directory.join("chat-sqlcipher-v1.secret"),
                    )?,
                    ProtectedReceiptKeyStore::new_local_demo(
                        directory.join("receipt-hmac-v1.secret"),
                    )?,
                ),
                None if crate::native_auth::personal::requested() => {
                    keychain::personal_stores(&config.scope)?
                }
                None => (
                    ProtectedDatabaseKeyStore::new(config.secure_storage.clone())?,
                    ProtectedReceiptKeyStore::new(config.secure_storage.clone())?,
                ),
            };
            Ok::<_, ChatError>((key_store, receipt_key_store))
        })
        .await
        .map_err(|_| ChatError::DatabaseUnavailable)??;
        let worker = if candidate {
            DatabaseWorker::start_scheduled_candidate(
                directory,
                scope,
                Box::new(key_store),
                Box::new(receipt_key_store),
                self.schedule_authority
                    .clone()
                    .ok_or(ChatError::ScopeDenied)?,
                self.lifecycle.clone(),
            )
            .await?
        } else if crate::native_auth::personal::requested() {
            DatabaseWorker::start_with_schedule_storage(
                directory,
                scope,
                Box::new(key_store),
                Box::new(receipt_key_store),
                schedules::ScheduleStorageMode::ManagementFoundation,
            )?
        } else {
            DatabaseWorker::start(
                directory,
                scope,
                Box::new(key_store),
                Box::new(receipt_key_store),
            )?
        };
        *self.worker.lock().await = Some(worker.clone());
        Ok(worker)
    }

    async fn foundation_status(&self) -> Result<ChatFoundationStatus, ChatError> {
        let sidecar = match &self.sidecar {
            Some(supervisor) => supervisor.status().await,
            None => SidecarState::Disabled,
        };
        match self.mode {
            RuntimeMode::Disabled => Ok(ChatFoundationStatus {
                state: "disabled",
                schema_version: None,
                contract_commit: CONTRACT_COMMIT,
                sidecar,
            }),
            RuntimeMode::Invalid => Err(ChatError::InvalidConfiguration),
            RuntimeMode::Local(_) => {
                let version = self.database().await?.schema_version().await?;
                Ok(ChatFoundationStatus {
                    state: "ready",
                    schema_version: Some(version),
                    contract_commit: CONTRACT_COMMIT,
                    sidecar,
                })
            }
        }
    }

    async fn storage_readiness(&self) -> ChatStorageReadiness {
        match self.database().await {
            Ok(worker) => match worker.probe_storage().await {
                Ok(_) => ChatStorageReadiness::Ready,
                Err(error) => storage_readiness_for_error(error),
            },
            Err(error) => {
                models::report_candidate_startup_error("storage", error);
                storage_readiness_for_error(error)
            }
        }
    }

    pub async fn local_readiness(&self, recovering: bool) -> ChatLocalReadiness {
        let storage = self.storage_readiness().await;
        let sidecar = match &self.sidecar {
            Some(supervisor) => supervisor.status().await,
            None => SidecarState::Disabled,
        };
        let bridge_ready = self.host_bridge.lock().await.is_some();
        let (host, runtime) = match sidecar {
            SidecarState::Starting => (ChatHostReadiness::Starting, ChatRuntimeReadiness::Starting),
            SidecarState::HostLive => (ChatHostReadiness::Ready, ChatRuntimeReadiness::Starting),
            SidecarState::RuntimeReady if bridge_ready => {
                (ChatHostReadiness::Ready, ChatRuntimeReadiness::Ready)
            }
            SidecarState::RuntimeReady => {
                (ChatHostReadiness::Unavailable, ChatRuntimeReadiness::Ready)
            }
            SidecarState::Disabled | SidecarState::Stopped | SidecarState::Failed => (
                ChatHostReadiness::Unavailable,
                ChatRuntimeReadiness::Unavailable,
            ),
        };

        let issue = match storage {
            ChatStorageReadiness::ReadOnly => {
                Some(("chat_storage_read_only", false, "repair_or_restore", None))
            }
            ChatStorageReadiness::Full => Some(("chat_storage_full", true, "free_space", None)),
            ChatStorageReadiness::Corrupt => {
                Some(("chat_storage_corrupt", false, "repair_or_restore", None))
            }
            ChatStorageReadiness::MigrationFailed => {
                Some(("chat_storage_migration_failed", false, "restart_app", None))
            }
            ChatStorageReadiness::Unavailable => {
                Some(("chat_storage_unavailable", true, "retry", Some(1000)))
            }
            ChatStorageReadiness::Ready => match (host, runtime) {
                (ChatHostReadiness::Starting, _) => {
                    Some(("chat_host_starting", true, "start_or_retry", Some(250)))
                }
                (ChatHostReadiness::Unavailable, _) => {
                    Some(("chat_host_unavailable", true, "start_or_retry", Some(1000)))
                }
                (_, ChatRuntimeReadiness::Starting) => {
                    Some(("chat_runtime_starting", true, "start_or_retry", Some(250)))
                }
                (_, ChatRuntimeReadiness::Unavailable) => Some((
                    "chat_runtime_unavailable",
                    true,
                    "start_or_retry",
                    Some(1000),
                )),
                (_, ChatRuntimeReadiness::VersionMismatch) => {
                    Some(("chat_runtime_version_mismatch", false, "restart_app", None))
                }
                (ChatHostReadiness::Ready, ChatRuntimeReadiness::Ready) => None,
            },
        };
        let can_send = issue.is_none();
        let (issue_code, retryable, recovery, retry_after_ms) = issue
            .map(|(code, retryable, recovery, delay)| (Some(code), retryable, recovery, delay))
            .unwrap_or((None, false, "none", None));
        ChatLocalReadiness {
            lifecycle: if can_send {
                ChatReadinessLifecycle::Ready
            } else if recovering {
                ChatReadinessLifecycle::Recovering
            } else if host == ChatHostReadiness::Starting
                || runtime == ChatRuntimeReadiness::Starting
            {
                ChatReadinessLifecycle::Starting
            } else {
                ChatReadinessLifecycle::Blocked
            },
            host,
            runtime,
            storage,
            can_send,
            issue_code,
            retryable,
            recovery,
            retry_after_ms,
        }
    }

    pub async fn request_local_recovery(&self) -> ChatLocalReadiness {
        let before = self.local_readiness(true).await;
        if before.storage != ChatStorageReadiness::Ready {
            return before;
        }
        if self.start_sidecar().await.is_err() {
            return self.local_readiness(false).await;
        }
        #[cfg(feature = "feat126-s10-driver")]
        if self.feat126_resume_bound_sessions().await.is_err() {
            *self.host_bridge.lock().await = None;
        }
        self.local_readiness(false).await
    }

    #[cfg(feature = "feat126-s10-driver")]
    async fn feat126_resume_bound_sessions(&self) -> Result<(), ChatError> {
        let candidates = self.database().await?.feat126_resume_candidates().await?;
        let host = self.local_host_bridge().await?;
        for candidate in candidates {
            let id = candidate.session_id;
            let draft = self
                .database()
                .await?
                .call(move |r| r.draft_conversation(id))
                .await?;
            if draft {
                continue;
            }
            let profile = self
                .database()
                .await?
                .call(move |r| r.resume_model_profile(id))
                .await?;
            let host = host
                .with_model_profile(profile)
                .map_err(|_| ChatError::SidecarUnavailable)?;
            let resumed = host
                .resume_session(candidate.agent_session_id, &HostTrace::default())
                .await
                .map_err(|_| ChatError::SidecarUnavailable)?;
            validate_feat126_resumed_session(&candidate, &resumed)?;
        }
        Ok(())
    }

    pub(crate) async fn host_resume_authority(
        &self,
    ) -> Result<(String, Arc<HostBridge>), ChatError> {
        let host = self.local_host_bridge().await?;
        Ok((host.instance_nonce().to_owned(), host))
    }

    pub(crate) async fn invalidate_host_bridge(&self) {
        self.lifecycle.transition(lifecycle::Phase::Recovering);
        *self.host_bridge.lock().await = None;
    }

    pub(crate) async fn feat137_resume_bound_sessions_with_host(
        &self,
        host: Arc<HostBridge>,
    ) -> Result<(), ChatError> {
        let database = self.database().await?;
        let candidates = database.feat126_resume_candidates().await?;
        let model_catalog = if models::enabled() {
            Some(
                host.model_catalog()
                    .await
                    .map_err(|_| ChatError::SidecarUnavailable)?,
            )
        } else {
            None
        };
        for candidate in candidates {
            let id = candidate.session_id;
            let draft = database.call(move |r| r.draft_conversation(id)).await?;
            if draft {
                continue;
            }
            // An unresolved selection is recovered explicitly by its original operation.
            let profile = match database.call(move |r| r.resume_model_profile(id)).await {
                Ok(profile) => profile,
                Err(ChatError::ConversationConflict) => continue,
                Err(error) => return Err(error),
            };
            if retain_unavailable_model_history(
                &candidate,
                profile.as_deref(),
                model_catalog.as_ref(),
            ) {
                continue;
            }
            let host = host
                .with_model_profile(profile)
                .map_err(|_| ChatError::SidecarUnavailable)?;
            let resumed = match host
                .resume_session(candidate.agent_session_id, &HostTrace::default())
                .await
            {
                Ok(resumed) => resumed,
                Err(error) => {
                    // Missing transport/session authority is a recovery issue. It
                    // supplies no native execution result and cannot close an outbox.
                    if matches!(
                        feat137_missing_session_recovery(&candidate, &error),
                        Some(Feat137MissingSessionRecovery::RetainTerminalHistory)
                    ) {
                        continue;
                    }
                    return Err(ChatError::SidecarUnavailable);
                }
            };
            validate_feat137_resumed_session(&candidate, &resumed)?;
        }
        Ok(())
    }

    async fn pick_project(&self) -> Result<Option<database::ProjectSummary>, ChatError> {
        let worker = self.database().await?;
        let Some(selection) = native_project::pick_project().await? else {
            return Ok(None);
        };
        self.register_project_selection(worker, selection)
            .await
            .map(Some)
    }

    async fn register_project_selection(
        &self,
        worker: DatabaseWorker,
        selection: native_project::ProjectSelection,
    ) -> Result<database::ProjectSummary, ChatError> {
        if let RuntimeMode::Local(config) = &self.mode {
            if let Some(profile) = &config.secure_storage {
                profile
                    .validate_project_path(&selection.canonical_path)
                    .map_err(|_| ChatError::ProjectUnavailable)?;
            }
        }
        worker
            .register_project(selection.canonical_path, selection.bookmark)
            .await
    }

    #[cfg(feature = "feat126-s10-driver")]
    pub(crate) async fn feat126_s10_register_project(
        &self,
    ) -> Result<database::ProjectSummary, ChatError> {
        let profile = match &self.mode {
            RuntimeMode::Local(config) => config
                .secure_storage
                .clone()
                .ok_or(ChatError::InvalidConfiguration)?,
            RuntimeMode::Disabled => return Err(ChatError::Disabled),
            RuntimeMode::Invalid => return Err(ChatError::InvalidConfiguration),
        };
        let project_path = profile.project_path().to_path_buf();
        profile
            .validate_project_path(&project_path)
            .map_err(|_| ChatError::ProjectUnavailable)?;
        let selection = tokio::task::spawn_blocking(move || {
            native_project::create_selection(&project_path)?.ok_or(ChatError::ProjectUnavailable)
        })
        .await
        .map_err(|_| ChatError::ProjectUnavailable)??;
        self.register_project_selection(self.database().await?, selection)
            .await
    }

    #[cfg(feature = "feat128-s10-runtime")]
    pub(crate) async fn feat128_s10d_register_profile_project(
        &self,
        project_path: PathBuf,
    ) -> Result<database::ProjectSummary, ChatError> {
        let profile = match &self.mode {
            RuntimeMode::Local(config) => config
                .secure_storage
                .clone()
                .ok_or(ChatError::InvalidConfiguration)?,
            RuntimeMode::Disabled => return Err(ChatError::Disabled),
            RuntimeMode::Invalid => return Err(ChatError::InvalidConfiguration),
        };
        let canonical = database::validate_project_path(&project_path)
            .map_err(|_| ChatError::ProjectUnavailable)?;
        if canonical != project_path {
            return Err(ChatError::ProjectUnavailable);
        }
        profile
            .validate_project_path(&canonical)
            .map_err(|_| ChatError::ProjectUnavailable)?;
        let selection = tokio::task::spawn_blocking(move || {
            native_project::create_selection(&canonical)?.ok_or(ChatError::ProjectUnavailable)
        })
        .await
        .map_err(|_| ChatError::ProjectUnavailable)??;
        self.register_project_selection(self.database().await?, selection)
            .await
    }

    #[cfg(feature = "feat128-s10-runtime")]
    pub(crate) async fn feat128_s10d_shutdown(&self) -> Result<(), ChatError> {
        *self.host_bridge.lock().await = None;
        let sidecar_result = match &self.sidecar {
            Some(sidecar) => sidecar.stop().await.map(|_| ()),
            None => Ok(()),
        };
        let database_result = match self.worker.lock().await.take() {
            Some(worker) => {
                let checkpoint = worker.feat128_s10d_checkpoint().await;
                let closed = tokio::task::spawn_blocking(move || drop(worker))
                    .await
                    .map_err(|_| ChatError::DatabaseUnavailable);
                checkpoint.and(closed)
            }
            None => Ok(()),
        };
        sidecar_result.and(database_result)
    }

    #[cfg(feature = "feat126-s10-driver")]
    pub(crate) async fn feat126_s10_verify_project_and_readiness(
        &self,
        project_id: &str,
    ) -> Result<(), ChatError> {
        let parsed = uuid::Uuid::parse_str(project_id).map_err(|_| ChatError::InvalidInput)?;
        if parsed.is_nil() || parsed.hyphenated().to_string() != project_id {
            return Err(ChatError::InvalidInput);
        }
        let project = self.revalidate_project(project_id.to_owned()).await?;
        if project.id != project_id || !project.available {
            return Err(ChatError::ProjectUnavailable);
        }
        let readiness = self.local_readiness(false).await;
        if readiness.lifecycle != ChatReadinessLifecycle::Ready
            || readiness.host != ChatHostReadiness::Ready
            || readiness.runtime != ChatRuntimeReadiness::Ready
            || readiness.storage != ChatStorageReadiness::Ready
            || !readiness.can_send
        {
            return Err(ChatError::SidecarUnavailable);
        }
        Ok(())
    }

    #[cfg(feature = "feat126-s10-driver")]
    pub(crate) async fn feat126_s10_stop_owned_host(&self) -> Result<(), ChatError> {
        match self.mode {
            RuntimeMode::Local(_) => {
                *self.host_bridge.lock().await = None;
                self.sidecar
                    .as_ref()
                    .ok_or(ChatError::InvalidConfiguration)?
                    .stop_strict_for_driver()
                    .await
                    .map(|_| ())
            }
            RuntimeMode::Disabled => Err(ChatError::Disabled),
            RuntimeMode::Invalid => Err(ChatError::InvalidConfiguration),
        }
    }

    #[cfg(feature = "feat126-s10-driver")]
    pub(crate) async fn feat126_s10_close_owned_runtime(&self) -> Result<(), ChatError> {
        self.feat126_s10_stop_owned_host().await?;
        self.worker.lock().await.take();
        Ok(())
    }

    #[cfg(feature = "feat126-s10-driver")]
    pub(crate) async fn feat126_s10_run_r8_probe(
        &self,
    ) -> Result<database::R8ProbeProjection, ChatError> {
        let (profile, scope) = match &self.mode {
            RuntimeMode::Local(config) => (
                config
                    .secure_storage
                    .clone()
                    .ok_or(ChatError::InvalidConfiguration)?,
                config.scope.clone(),
            ),
            RuntimeMode::Disabled => return Err(ChatError::Disabled),
            RuntimeMode::Invalid => return Err(ChatError::InvalidConfiguration),
        };
        let probe_root = profile.run_root().join("r8-probe");
        tokio::task::spawn_blocking(move || {
            database::ChatRepository::run_r8_probe_at(&probe_root, scope)
        })
        .await
        .map_err(|_| ChatError::DatabaseUnavailable)?
    }

    async fn revalidate_project(
        &self,
        project_id: String,
    ) -> Result<database::ProjectSummary, ChatError> {
        let worker = self.database().await?;
        let bookmark = worker.project_bookmark(project_id.clone()).await?;
        let selection =
            tokio::task::spawn_blocking(move || native_project::resolve_bookmark(&bookmark))
                .await
                .map_err(|_| ChatError::ProjectUnavailable)??;
        if let RuntimeMode::Local(config) = &self.mode {
            if let Some(profile) = &config.secure_storage {
                profile
                    .validate_project_path(&selection.canonical_path)
                    .map_err(|_| ChatError::ProjectUnavailable)?;
            }
        }
        worker
            .refresh_project(project_id, selection.canonical_path, selection.bookmark)
            .await
    }

    async fn list_projects(&self) -> Result<Vec<database::ProjectSummary>, ChatError> {
        self.database().await?.list_projects().await
    }

    async fn remove_project(&self, project_id: String) -> Result<(), ChatError> {
        self.database().await?.remove_project(project_id).await
    }

    async fn start_sidecar(&self) -> Result<SidecarState, ChatError> {
        if matches!(
            self.lifecycle.phase(),
            lifecycle::Phase::Stopping | lifecycle::Phase::StopPending | lifecycle::Phase::Stopped
        ) {
            return Err(ChatError::CleanupIncomplete);
        }
        match self.mode {
            RuntimeMode::Local(_) => {
                let supervisor = self
                    .sidecar
                    .as_ref()
                    .ok_or(ChatError::InvalidConfiguration)?;
                let state = supervisor.start().await.inspect_err(|error| {
                    if connectors::local_acceptance::enabled() {
                        eprintln!("Local market acceptance startup code={}",error.code());
                    }
                })?;
                let (connection, market_control) = if supervisor.has_market_control() {
                    let (connection, control) = supervisor.market_connection().await?;
                    (connection, Some(control))
                } else {
                    (supervisor.connection().await?, None)
                };
                let bridge = HostBridge::from_connection(connection)
                    .map_err(|_| ChatError::SidecarUnavailable)?
                    .with_market_control(market_control.clone());
                if let (Some(auth),Some(pipe),Some(authority))=(&self.schedule_authority,market_control,&self.authorization){
                    let identity=authority.market_identity(bridge.instance_nonce().to_owned());
                    if let Ok(tenant)=uuid::Uuid::parse_str(&identity.tenant_id){
                        crate::builtin_web::start(auth.clone(),pipe,identity.host_instance_id,identity.native_process_epoch,tenant).await;
                    }
                }
                self.lifecycle.host(bridge.instance_nonce());
                let bridge = bridge.with_lifecycle(self.lifecycle.clone());
                *self.host_bridge.lock().await = Some(Arc::new(bridge));
                Ok(state)
            }
            RuntimeMode::Disabled => Err(ChatError::Disabled),
            RuntimeMode::Invalid => Err(ChatError::InvalidConfiguration),
        }
    }

    /// Called by native setup only. Management IPC does not start any service.
    pub(crate) async fn scheduled_startup_needed(&self) -> Result<bool, ChatError> {
        if !matches!(&self.mode, RuntimeMode::Local(c) if c.schedule_selection.enabled()) {
            return Ok(false);
        }
        let worker = self.database().await?;
        let gate = self.lifecycle.clone();
        worker
            .call(move |r| {
                let n = schedules::dispatch::timestamp()?;
                gate.observe_clock(n);
                // Local never-sent cleanup does not require Host readiness.
                r.expire_manual(n)?;
                r.expire_automatic(n)?;
                r.expire_unstarted_rerun(n)?;
                r.trigger_clock_tick(&gate, n)?;
                let (future, pending) = r.automatic_startup_work(n)?;
                Ok(future || pending)
            })
            .await
    }
    pub(crate) async fn allow_foreground_dispatch(&self) -> Result<(), ChatError> {
        self.database()
            .await?
            .call(|r| {
                r.schedule_background_only = false;
                Ok(())
            })
            .await
    }

    pub(crate) async fn ensure_demo_fast_sidecar(&self) -> Result<(), ChatError> {
        if crate::native_auth::personal::requested() {
            let auth = self.schedule_authority.as_ref().ok_or(ChatError::ScopeDenied)?;
            let workspace = auth.personal_current().await.map_err(|_| ChatError::ScopeDenied)?;
            return self.start_personal_sidecar(workspace).await;
        }

        let enabled = matches!(
            &self.mode,
            RuntimeMode::Local(config) if config.demo_fast
        );
        if !enabled {
            return Ok(());
        }
        // `start_sidecar` is idempotent while the owned process is healthy and
        // refreshes Supervisor state before rebuilding the nonce-bound bridge.
        // Never trust a cached bridge after the child may have exited.
        self.start_sidecar().await.map(|_| ())
    }

    pub(crate) async fn shutdown_for_app_exit(&self) -> Result<(), ChatError> {
        if let Some(sidecar) = &self.sidecar {
            sidecar.stop().await?;
            if let Some(nonce) = sidecar.stopped_generation().await {
                if let Some(worker) = self.worker.lock().await.as_ref() {
                    worker
                        .call(move |r| r.record_stopped_schedule_generation(&nonce))
                        .await?;
                }
            }
        }
        self.wait_builtin_web_shutdown().await?;
        *self.host_bridge.lock().await = None;
        // A closed preview's monitor releases its database handle on its next tick.
        // Give existing readers time to finish before reporting incomplete cleanup.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            let mut slot = self.worker.lock().await;
            if !document_runtime::work_pending()
                && !slot.as_ref().is_some_and(DatabaseWorker::has_other_owners)
            {
                if let Some(worker) = slot.as_ref() {
                    worker.checkpoint_for_exit().await?;
                }
                slot.take();
                return Ok(());
            }
            drop(slot);
            if tokio::time::Instant::now() >= deadline {
                return Err(ChatError::CleanupIncomplete);
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }

    async fn wait_builtin_web_shutdown(&self) -> Result<(), ChatError> {
        let host = self
            .host_bridge
            .lock()
            .await
            .as_ref()
            .map(|bridge| bridge.instance_nonce().to_owned());
        if let Some(host) = host {
            if !crate::builtin_web::wait_stopped(&host).await {
                return Err(ChatError::CleanupIncomplete);
            }
        }
        Ok(())
    }

    async fn stop_sidecar(&self) -> Result<SidecarState, ChatError> {
        match self.mode {
            RuntimeMode::Local(_) => {
                self.lifecycle.transition(lifecycle::Phase::Recovering);
                let state = self
                    .sidecar
                    .as_ref()
                    .ok_or(ChatError::InvalidConfiguration)?
                    .stop()
                    .await?;
                self.wait_builtin_web_shutdown().await?;
                *self.host_bridge.lock().await = None;
                Ok(state)
            }
            RuntimeMode::Disabled => Err(ChatError::Disabled),
            RuntimeMode::Invalid => Err(ChatError::InvalidConfiguration),
        }
    }

    pub async fn local_host_bridge(&self) -> Result<Arc<HostBridge>, ChatError> {
        match self.mode {
            RuntimeMode::Disabled => Err(ChatError::Disabled),
            RuntimeMode::Invalid => Err(ChatError::InvalidConfiguration),
            RuntimeMode::Local(_) => self
                .host_bridge
                .lock()
                .await
                .clone()
                .ok_or(ChatError::SidecarUnavailable),
        }
    }

    /// Rust-owned authorization state for the future private IPC adapter. This is not a
    /// Tauri command and does not expose the bound owner or tenant to the WebView.
    pub fn authorization_manager(&self) -> Result<ChatAuthorizationManager, ChatError> {
        self.authorization.clone().ok_or(match self.mode {
            RuntimeMode::Disabled => ChatError::Disabled,
            RuntimeMode::Invalid | RuntimeMode::Local(_) => ChatError::InvalidConfiguration,
        })
    }

    pub(crate) fn feat134_streaming_enabled(&self) -> bool {
        matches!(
            &self.mode,
            RuntimeMode::Local(config) if config.feat134_streaming_enabled
        )
    }

    pub(crate) fn feat136_streaming_enabled(&self) -> bool {
        matches!(
            &self.mode,
            RuntimeMode::Local(config) if config.feat136_streaming_enabled
        )
    }

    pub(crate) fn feat137_streaming_enabled(&self) -> bool {
        matches!(
            &self.mode,
            RuntimeMode::Local(config) if config.feat137_streaming_enabled
        )
    }

    pub async fn local_conversation_application(
        &self,
    ) -> Result<ConversationApplication, ChatError> {
        Ok(self
            .build_local_conversation_application()
            .await?
            .with_native_lifecycle(self.lifecycle.clone(), self.schedule_authority.clone())
            .with_market_authority(self.authorization.clone()))
    }
    async fn build_local_conversation_application(
        &self,
    ) -> Result<ConversationApplication, ChatError> {
        let database = self.database().await?;
        let host = self.local_host_bridge().await?;
        let public_tasks = match &self.mode {
            RuntimeMode::Local(config) => config.public_tasks.clone(),
            RuntimeMode::Disabled => return Err(ChatError::Disabled),
            RuntimeMode::Invalid => return Err(ChatError::InvalidConfiguration),
        };
        if matches!(
            &self.mode,
            RuntimeMode::Local(config) if config.feat137_streaming_enabled
        ) {
            return Ok(ConversationApplication::new_with_artifacts_v6(
                database,
                host,
                public_tasks,
            ));
        }
        if matches!(
            &self.mode,
            RuntimeMode::Local(config) if config.feat136_streaming_enabled
        ) {
            return Ok(ConversationApplication::new_with_artifacts_v5(
                database,
                host,
                public_tasks,
            ));
        }
        if matches!(
            &self.mode,
            RuntimeMode::Local(config) if config.feat134_streaming_enabled
        ) {
            return Ok(ConversationApplication::new_with_artifacts_v4(
                database,
                host,
                public_tasks,
            ));
        }
        if artifact_delivery_enabled() {
            Ok(ConversationApplication::new_with_artifacts_v3(
                database,
                host,
                public_tasks,
            ))
        } else {
            Ok(ConversationApplication::new(database, host, public_tasks))
        }
    }

    pub async fn local_offline_conversation_application(
        &self,
    ) -> Result<ConversationApplication, ChatError> {
        Ok(ConversationApplication::new_offline(self.database().await?)
            .with_native_lifecycle(self.lifecycle.clone(), self.schedule_authority.clone())
            .with_market_authority(self.authorization.clone()))
    }

    pub async fn local_authorized_conversation_application(
        &self,
    ) -> Result<AuthorizedConversationApplication, ChatError> {
        Ok(AuthorizedConversationApplication::new(
            self.local_conversation_application().await?,
            self.authorization_manager()?,
        ))
    }

    pub async fn local_artifact_transfer_service(
        &self,
    ) -> Result<ArtifactTransferService, ChatError> {
        if !artifact_delivery_enabled() {
            return Err(ChatError::Disabled);
        }
        Ok(ArtifactTransferService::new(
            self.local_host_bridge().await?,
            self.database().await?,
        ))
    }
}

#[cfg(feature = "feat126-s10-driver")]
fn validate_feat126_resumed_session(
    candidate: &database::Feat126ResumeCandidate,
    resumed: &HostSession,
) -> Result<(), ChatError> {
    if resumed.task_id != candidate.task_id
        || resumed.agent_session_id != candidate.agent_session_id
        || resumed.codex_thread_id != Some(candidate.codex_thread_id)
        || resumed.active_turn_id.is_some()
        || resumed.state != HostSessionState::Idle
        || !resumed.model_ready
        || resumed.failure_code.is_some()
    {
        return Err(ChatError::SidecarUnavailable);
    }
    Ok(())
}

// Missing credentials or an explicitly paused Kimi do not make terminal local
// history unreadable. Active or uncertain operations retain their recovery checks.
fn retain_unavailable_model_history(
    candidate: &database::Feat126ResumeCandidate,
    profile: Option<&str>,
    catalog: Option<&models_generated::Catalog>,
) -> bool {
    candidate.active_local_turn_id.is_none()
        && candidate.active_runtime_turn_id.is_none()
        && candidate.active_turn_operation_id.is_none()
        && profile.is_some_and(|profile| {
            // Retired-known identity is readable but cannot be eagerly resumed
            // as an executable model. Explicit selection owns the later switch.
            #[cfg(feature = "kimi-k31-pro-candidate")]
            if profile == "kimi-k3-max-v1" {
                return catalog.is_some_and(|catalog| catalog.schema_version == 2);
            }
            catalog.is_some_and(|catalog| {
                catalog.models.iter().any(|entry| {
                    models::profile_id(entry.profile.profile_id) == profile
                        && !entry.available
                        && match entry.reason {
                            models_generated::ModelAvailabilityReason::NotConfigured => true,
                            #[cfg(feature = "kimi-k31-pro-candidate")]
                            models_generated::ModelAvailabilityReason::ActivationRequired => {
                                models::kimi_k31_profile(profile)
                            }
                            _ => false,
                        }
                })
            })
        })
}

fn validate_feat137_resumed_session(
    candidate: &database::Feat126ResumeCandidate,
    resumed: &HostSession,
) -> Result<(), ChatError> {
    let lifecycle_matches = match candidate.active_runtime_turn_id {
        Some(active_turn_id) => {
            (resumed.state == HostSessionState::Active
                && resumed.active_turn_id == Some(active_turn_id))
                || (resumed.state == HostSessionState::Idle && resumed.active_turn_id.is_none())
        }
        None => resumed.state == HostSessionState::Idle && resumed.active_turn_id.is_none(),
    };
    if resumed.task_id != candidate.task_id
        || resumed.agent_session_id != candidate.agent_session_id
        || resumed.codex_thread_id != Some(candidate.codex_thread_id)
        || !lifecycle_matches
        || !resumed.model_ready
        || resumed.failure_code.is_some()
    {
        return Err(ChatError::SidecarUnavailable);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Feat137MissingSessionRecovery {
    RetainTerminalHistory,
    FinalizeOrphanedQueuedTurn {
        session_id: Uuid,
        turn_id: Uuid,
        operation_id: Uuid,
    },
    FinalizeOrphanedActiveTurn {
        session_id: Uuid,
        turn_id: Uuid,
        runtime_turn_id: Uuid,
    },
}

fn feat137_missing_session_recovery(
    candidate: &database::Feat126ResumeCandidate,
    error: &HostBridgeError,
) -> Option<Feat137MissingSessionRecovery> {
    if error.code() != Some(HostErrorCode::SessionNotFound) {
        return None;
    }
    match (
        candidate.active_local_turn_id,
        candidate.active_runtime_turn_id,
        candidate.active_turn_operation_id,
    ) {
        (None, None, None) => Some(Feat137MissingSessionRecovery::RetainTerminalHistory),
        (Some(turn_id), None, Some(operation_id)) => {
            Some(Feat137MissingSessionRecovery::FinalizeOrphanedQueuedTurn {
                session_id: candidate.session_id,
                turn_id,
                operation_id,
            })
        }
        (Some(turn_id), Some(runtime_turn_id), Some(_)) => {
            Some(Feat137MissingSessionRecovery::FinalizeOrphanedActiveTurn {
                session_id: candidate.session_id,
                turn_id,
                runtime_turn_id,
            })
        }
        _ => None,
    }
}

fn storage_readiness_for_error(error: ChatError) -> ChatStorageReadiness {
    match error {
        ChatError::DatabaseReadOnly => ChatStorageReadiness::ReadOnly,
        ChatError::DatabaseFull => ChatStorageReadiness::Full,
        ChatError::DatabaseCorrupt | ChatError::DatabaseUnsafe => ChatStorageReadiness::Corrupt,
        ChatError::MigrationFailed => ChatStorageReadiness::MigrationFailed,
        ChatError::DatabaseBusy
        | ChatError::DatabaseUnavailable
        | ChatError::DatabaseKeyMissing
        | ChatError::SecureStorageUnavailable
        | ChatError::Disabled
        | ChatError::InvalidConfiguration
        | ChatError::InvalidInput
        | ChatError::ProjectionLimitExceeded
        | ChatError::NotFound
        | ChatError::ScopeDenied
        | ChatError::ProjectUnavailable
        | ChatError::NativePickerUnavailable
        | ChatError::SidecarUnavailable
        | ChatError::ConversationConflict
        | ChatError::ProjectionReconciliationFailed
        | ChatError::OrchestrationUnavailable
        | ChatError::MarketPermissionModeUnavailable
        | ChatError::CleanupIncomplete => ChatStorageReadiness::Unavailable,
    }
}

#[tauri::command]
pub async fn chat_foundation_status(
    runtime: WorkspaceState<'_, ChatRuntime>,
) -> Result<ChatFoundationStatus, ChatCommandError> {
    runtime.foundation_status().await.map_err(Into::into)
}

#[tauri::command]
pub async fn chat_pick_project(
    runtime: WorkspaceState<'_, ChatRuntime>,
) -> Result<Option<database::ProjectSummary>, ChatCommandError> {
    runtime.pick_project().await.map_err(Into::into)
}

#[tauri::command]
pub async fn chat_revalidate_project(
    project_id: String,
    runtime: WorkspaceState<'_, ChatRuntime>,
) -> Result<database::ProjectSummary, ChatCommandError> {
    runtime
        .revalidate_project(project_id)
        .await
        .map_err(Into::into)
}

#[tauri::command]
pub async fn chat_list_projects(
    runtime: WorkspaceState<'_, ChatRuntime>,
) -> Result<Vec<database::ProjectSummary>, ChatCommandError> {
    runtime.list_projects().await.map_err(Into::into)
}

#[tauri::command]
pub async fn chat_remove_project(
    project_id: String,
    runtime: WorkspaceState<'_, ChatRuntime>,
) -> Result<(), ChatCommandError> {
    runtime.remove_project(project_id).await.map_err(Into::into)
}

#[tauri::command]
pub async fn chat_start_local_host(
    runtime: WorkspaceState<'_, ChatRuntime>,
) -> Result<SidecarState, ChatCommandError> {
    runtime.start_sidecar().await.map_err(Into::into)
}

#[tauri::command]
pub async fn chat_stop_local_host(
    runtime: WorkspaceState<'_, ChatRuntime>,
) -> Result<SidecarState, ChatCommandError> {
    runtime.stop_sidecar().await.map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[cfg(feature = "feat128-s10-runtime")]
    fn feat128_s10d_test_runtime(profile: Arc<Feat126SecureStorageProfile>) -> ChatRuntime {
        let scope = database::ChatScope::new(
            "12800000-0000-4000-8000-000000000001".to_owned(),
            "12800000-0000-4000-8000-100000000001".to_owned(),
        )
        .expect("test chat scope");
        let authorization = ChatAuthorizationManager::new(&scope).ok();
        ChatRuntime {
            mode: RuntimeMode::Local(LocalChatConfig {
                schedule_selection: schedules::candidate::Selection::Disabled,
                chat_directory: profile.desktop_app_data().join("chat"),
                demo_fast_secret_directory: None,
                scope,
                secure_storage: Some(profile),
                public_tasks: Arc::new(public_tasks::FixedPublicTaskControlPlane::new([])),
                demo_fast: false,
                feat134_streaming_enabled: false,
                feat136_streaming_enabled: false,
                feat137_streaming_enabled: false,
            }),
            authorization,
            worker: Mutex::new(None),
            initialization: Mutex::new(()),
            connector_startup: Mutex::new(connectors::StartupState::default()),
            sidecar: None,
            host_bridge: Mutex::new(None),
            lifecycle: lifecycle::Lifecycle::new(lifecycle::Phase::Recovering),
            schedule_authority: None,
        }
    }

    fn resumed_session(candidate: &database::Feat126ResumeCandidate) -> HostSession {
        HostSession {
            task_id: candidate.task_id,
            agent_session_id: candidate.agent_session_id,
            codex_thread_id: Some(candidate.codex_thread_id),
            active_turn_id: None,
            state: HostSessionState::Idle,
            cwd: PathBuf::from("/private/tmp/feat126-synthetic-project"),
            model_ready: true,
            failure_code: None,
            created_at: "2026-08-15T00:00:00Z".to_owned(),
            updated_at: "2026-08-15T00:00:01Z".to_owned(),
        }
    }

    #[test]
    fn feat156_unconfigured_model_history_preserves_unfinished_recovery() {
        let terminal = database::Feat126ResumeCandidate {
            task_id: Uuid::now_v7(),
            session_id: Uuid::now_v7(),
            agent_session_id: Uuid::now_v7(),
            codex_thread_id: Uuid::now_v7(),
            active_local_turn_id: None,
            active_runtime_turn_id: None,
            active_turn_operation_id: None,
        };
        let active_profile = model_test_support::active_profile();
        let effort = if models::v2_enabled() { "high" } else { "max" };
        let mut catalog: models_generated::Catalog = serde_json::from_value(serde_json::json!({
            "schema_version": models::schema_version(), "default_profile": active_profile, "models": [{
                "profile": {"profile_id":active_profile, "label":"Kimi", "provider":"kimi", "model":"test-model", "effort":effort, "context_window":1048576},
                "available":false, "reason":"not_configured"
            }]
        })).unwrap();
        let profile = Some(active_profile);
        assert!(retain_unavailable_model_history(
            &terminal,
            profile,
            Some(&catalog)
        ));
        assert!(!retain_unavailable_model_history(
            &terminal,
            None,
            Some(&catalog)
        ));
        assert!(!retain_unavailable_model_history(&terminal, profile, None));
        assert!(!retain_unavailable_model_history(
            &terminal,
            Some("minimax-m3-high-v1"),
            Some(&catalog)
        ));
        for unfinished in [
            database::Feat126ResumeCandidate {
                active_local_turn_id: Some(Uuid::now_v7()),
                ..terminal.clone()
            },
            database::Feat126ResumeCandidate {
                active_runtime_turn_id: Some(Uuid::now_v7()),
                ..terminal.clone()
            },
            database::Feat126ResumeCandidate {
                active_turn_operation_id: Some(Uuid::now_v7()),
                ..terminal.clone()
            },
        ] {
            assert!(!retain_unavailable_model_history(
                &unfinished,
                profile,
                Some(&catalog)
            ));
        }
        catalog.models[0].available = true;
        catalog.models[0].reason = models_generated::ModelAvailabilityReason::Ready;
        assert!(!retain_unavailable_model_history(
            &terminal,
            profile,
            Some(&catalog)
        ));
    }

    #[cfg(feature = "kimi-k31-pro-candidate")]
    #[test]
    fn feat164_retired_terminal_history_is_read_only_until_explicit_selection() {
        let terminal = database::Feat126ResumeCandidate {
            task_id: Uuid::now_v7(),
            session_id: Uuid::now_v7(),
            agent_session_id: Uuid::now_v7(),
            codex_thread_id: Uuid::now_v7(),
            active_local_turn_id: None,
            active_runtime_turn_id: None,
            active_turn_operation_id: None,
        };
        let catalog: models_generated::Catalog = serde_json::from_value(serde_json::json!({
            "schema_version":2,"default_profile":"kimi-k3-1-pro-max-v1","models":[{
                "profile":{"profile_id":"kimi-k3-1-pro-max-v1","label":"Kimi K3.1 Pro","provider":"kimi","model":"kimi-k3.1-pro","effort":"max","context_window":1048576},
                "available":true,"reason":"ready"
            }]
        })).unwrap();
        let profile = Some("kimi-k3-max-v1");
        assert!(retain_unavailable_model_history(
            &terminal,
            profile,
            Some(&catalog)
        ));
        for active in [
            database::Feat126ResumeCandidate {
                active_local_turn_id: Some(Uuid::now_v7()),
                ..terminal.clone()
            },
            database::Feat126ResumeCandidate {
                active_runtime_turn_id: Some(Uuid::now_v7()),
                ..terminal.clone()
            },
            database::Feat126ResumeCandidate {
                active_turn_operation_id: Some(Uuid::now_v7()),
                ..terminal.clone()
            },
        ] {
            assert!(!retain_unavailable_model_history(
                &active,
                profile,
                Some(&catalog)
            ));
        }
        assert!(!retain_unavailable_model_history(&terminal, profile, None));
        for current in [None, Some("unknown-profile"), Some("kimi-k3-1-pro-max-v1")] {
            assert!(!retain_unavailable_model_history(
                &terminal,
                current,
                Some(&catalog)
            ));
        }
    }

    #[cfg(feature = "kimi-k31-pro-candidate")]
    #[test]
    fn feat164_paused_terminal_history_does_not_require_model_resume() {
        let terminal = database::Feat126ResumeCandidate {
            task_id: Uuid::now_v7(),
            session_id: Uuid::now_v7(),
            agent_session_id: Uuid::now_v7(),
            codex_thread_id: Uuid::now_v7(),
            active_local_turn_id: None,
            active_runtime_turn_id: None,
            active_turn_operation_id: None,
        };
        let mut catalog: models_generated::Catalog = serde_json::from_value(serde_json::json!({
            "schema_version": 2, "default_profile": "kimi-k3-1-pro-max-v1", "models": [{
                "profile": {"profile_id":"kimi-k3-1-pro-max-v1", "label":"Kimi K3.1 Pro", "provider":"kimi", "model":"kimi-k3.1-pro", "effort":"max", "context_window":1048576},
                "available":false, "reason":"activation_required"
            }]
        })).unwrap();
        let profile = Some("kimi-k3-1-pro-max-v1");
        assert!(retain_unavailable_model_history(
            &terminal,
            profile,
            Some(&catalog)
        ));
        for unfinished in [
            database::Feat126ResumeCandidate {
                active_local_turn_id: Some(Uuid::now_v7()),
                ..terminal.clone()
            },
            database::Feat126ResumeCandidate {
                active_runtime_turn_id: Some(Uuid::now_v7()),
                ..terminal.clone()
            },
            database::Feat126ResumeCandidate {
                active_turn_operation_id: Some(Uuid::now_v7()),
                ..terminal.clone()
            },
        ] {
            assert!(!retain_unavailable_model_history(
                &unfinished,
                profile,
                Some(&catalog)
            ));
        }
        assert!(!retain_unavailable_model_history(&terminal, profile, None));
        assert!(!retain_unavailable_model_history(
            &terminal,
            None,
            Some(&catalog)
        ));
        assert!(!retain_unavailable_model_history(
            &terminal,
            Some("minimax-m3-high-v1"),
            Some(&catalog)
        ));
        catalog.models[0].available = true;
        assert!(!retain_unavailable_model_history(
            &terminal,
            profile,
            Some(&catalog)
        ));
        catalog.models[0].available = false;
        catalog.models[0].reason = models_generated::ModelAvailabilityReason::RuntimeUnavailable;
        assert!(!retain_unavailable_model_history(
            &terminal,
            profile,
            Some(&catalog)
        ));
    }

    #[test]
    fn feat137_resume_projection_accepts_only_exact_durable_idle_or_active_identity() {
        let candidate = database::Feat126ResumeCandidate {
            task_id: Uuid::now_v7(),
            session_id: Uuid::now_v7(),
            agent_session_id: Uuid::now_v7(),
            codex_thread_id: Uuid::now_v7(),
            active_local_turn_id: None,
            active_runtime_turn_id: None,
            active_turn_operation_id: None,
        };
        let valid = resumed_session(&candidate);
        assert_eq!(validate_feat137_resumed_session(&candidate, &valid), Ok(()));

        let mut mismatched = resumed_session(&candidate);
        mismatched.codex_thread_id = Some(Uuid::now_v7());
        assert_eq!(
            validate_feat137_resumed_session(&candidate, &mismatched),
            Err(ChatError::SidecarUnavailable)
        );
        let mut active = resumed_session(&candidate);
        active.active_turn_id = Some(Uuid::now_v7());
        active.state = HostSessionState::Active;
        assert_eq!(
            validate_feat137_resumed_session(&candidate, &active),
            Err(ChatError::SidecarUnavailable)
        );

        let active_turn_id = Uuid::now_v7();
        let active_candidate = database::Feat126ResumeCandidate {
            active_local_turn_id: Some(Uuid::now_v7()),
            active_runtime_turn_id: Some(active_turn_id),
            active_turn_operation_id: Some(Uuid::now_v7()),
            ..candidate.clone()
        };
        let mut exact_active = resumed_session(&active_candidate);
        exact_active.active_turn_id = Some(active_turn_id);
        exact_active.state = HostSessionState::Active;
        assert_eq!(
            validate_feat137_resumed_session(&active_candidate, &exact_active),
            Ok(())
        );
        let idle_after_normal_restart = resumed_session(&active_candidate);
        assert_eq!(
            validate_feat137_resumed_session(&active_candidate, &idle_after_normal_restart),
            Ok(())
        );
        exact_active.active_turn_id = Some(Uuid::now_v7());
        assert_eq!(
            validate_feat137_resumed_session(&active_candidate, &exact_active),
            Err(ChatError::SidecarUnavailable)
        );
    }

    #[test]
    fn feat137_missing_host_session_recovers_terminal_history_and_orphaned_active_turn() {
        let terminal_candidate = database::Feat126ResumeCandidate {
            task_id: Uuid::now_v7(),
            session_id: Uuid::now_v7(),
            agent_session_id: Uuid::now_v7(),
            codex_thread_id: Uuid::now_v7(),
            active_local_turn_id: None,
            active_runtime_turn_id: None,
            active_turn_operation_id: None,
        };
        let missing = HostBridgeError::rejected(HostErrorCode::SessionNotFound);
        assert_eq!(
            feat137_missing_session_recovery(&terminal_candidate, &missing),
            Some(Feat137MissingSessionRecovery::RetainTerminalHistory)
        );

        let local_turn_id = Uuid::now_v7();
        let runtime_turn_id = Uuid::now_v7();
        let active_candidate = database::Feat126ResumeCandidate {
            active_local_turn_id: Some(local_turn_id),
            active_runtime_turn_id: Some(runtime_turn_id),
            active_turn_operation_id: Some(Uuid::now_v7()),
            ..terminal_candidate.clone()
        };
        assert_eq!(
            feat137_missing_session_recovery(&active_candidate, &missing),
            Some(Feat137MissingSessionRecovery::FinalizeOrphanedActiveTurn {
                session_id: active_candidate.session_id,
                turn_id: local_turn_id,
                runtime_turn_id,
            })
        );

        let unavailable = HostBridgeError::rejected(HostErrorCode::RuntimeUnavailable);
        assert_eq!(
            feat137_missing_session_recovery(&terminal_candidate, &unavailable),
            None
        );
        let queued_turn_id = Uuid::now_v7();
        let queued_operation_id = Uuid::now_v7();
        let queued = database::Feat126ResumeCandidate {
            active_local_turn_id: Some(queued_turn_id),
            active_runtime_turn_id: None,
            active_turn_operation_id: Some(queued_operation_id),
            ..terminal_candidate.clone()
        };
        assert_eq!(
            feat137_missing_session_recovery(&queued, &missing),
            Some(Feat137MissingSessionRecovery::FinalizeOrphanedQueuedTurn {
                session_id: queued.session_id,
                turn_id: queued_turn_id,
                operation_id: queued_operation_id,
            })
        );
        let inconsistent = database::Feat126ResumeCandidate {
            active_local_turn_id: Some(Uuid::now_v7()),
            active_runtime_turn_id: None,
            active_turn_operation_id: None,
            ..terminal_candidate
        };
        assert_eq!(
            feat137_missing_session_recovery(&inconsistent, &missing),
            None
        );
    }

    #[cfg(feature = "feat126-s10-driver")]
    #[test]
    fn feat126_s10_resume_projection_remains_exact_idle_only() {
        let candidate = database::Feat126ResumeCandidate {
            task_id: Uuid::now_v7(),
            session_id: Uuid::now_v7(),
            agent_session_id: Uuid::now_v7(),
            codex_thread_id: Uuid::now_v7(),
            active_local_turn_id: None,
            active_runtime_turn_id: None,
            active_turn_operation_id: None,
        };
        let idle = resumed_session(&candidate);
        assert_eq!(validate_feat126_resumed_session(&candidate, &idle), Ok(()));

        let mut active = resumed_session(&candidate);
        active.state = HostSessionState::Active;
        active.active_turn_id = Some(Uuid::now_v7());
        assert_eq!(
            validate_feat126_resumed_session(&candidate, &active),
            Err(ChatError::SidecarUnavailable)
        );
    }

    #[tokio::test]
    async fn disabled_foundation_does_not_open_database_or_sidecar() {
        let runtime = ChatRuntime {
            mode: RuntimeMode::Disabled,
            authorization: None,
            worker: Mutex::new(None),
            initialization: Mutex::new(()),
            connector_startup: Mutex::new(connectors::StartupState::default()),
            sidecar: None,
            host_bridge: Mutex::new(None),
            lifecycle: lifecycle::Lifecycle::new(lifecycle::Phase::Recovering),
            schedule_authority: None,
        };
        let status = runtime.foundation_status().await.unwrap();
        assert_eq!(status.state, "disabled");
        assert_eq!(status.schema_version, None);
        assert_eq!(status.contract_commit, CONTRACT_COMMIT);
        assert_eq!(status.sidecar, SidecarState::Disabled);
    }

    #[tokio::test]
    async fn app_exit_shutdown_clears_host_bridge_and_is_idempotent() {
        let bridge = HostBridge::from_connection(sidecar::HostConnection {
            port: 18080,
            token_path: PathBuf::from("/private/tmp/yijie-test-api-token"),
            instance_nonce: "019fbd88-cbc3-7bf1-934d-7b05cd693f80".to_owned(),
        })
        .expect("synthetic loopback Host connection");
        let runtime = ChatRuntime {
            mode: RuntimeMode::Disabled,
            authorization: None,
            worker: Mutex::new(None),
            initialization: Mutex::new(()),
            connector_startup: Mutex::new(connectors::StartupState::default()),
            sidecar: None,
            host_bridge: Mutex::new(Some(Arc::new(bridge))),
            lifecycle: lifecycle::Lifecycle::default(),
            schedule_authority: None,
        };

        runtime
            .shutdown_for_app_exit()
            .await
            .expect("first app-exit shutdown");
        assert!(runtime.host_bridge.lock().await.is_none());
        runtime
            .shutdown_for_app_exit()
            .await
            .expect("idempotent app-exit shutdown");
    }

    #[tokio::test]
    async fn disabled_runtime_projects_one_closed_non_sendable_readiness_state() {
        let runtime = ChatRuntime {
            mode: RuntimeMode::Disabled,
            authorization: None,
            worker: Mutex::new(None),
            initialization: Mutex::new(()),
            connector_startup: Mutex::new(connectors::StartupState::default()),
            sidecar: None,
            host_bridge: Mutex::new(None),
            lifecycle: lifecycle::Lifecycle::new(lifecycle::Phase::Recovering),
            schedule_authority: None,
        };
        let readiness = runtime.local_readiness(false).await;
        assert_eq!(readiness.lifecycle, ChatReadinessLifecycle::Blocked);
        assert_eq!(readiness.host, ChatHostReadiness::Unavailable);
        assert_eq!(readiness.runtime, ChatRuntimeReadiness::Unavailable);
        assert_eq!(readiness.storage, ChatStorageReadiness::Unavailable);
        assert!(!readiness.can_send);
        assert_eq!(readiness.issue_code, Some("chat_storage_unavailable"));
        let encoded = serde_json::to_string(&readiness).unwrap();
        for forbidden in ["bearer", "sqlcipher", "projectPath", "binary", "token"] {
            assert!(!encoded.contains(forbidden));
        }
    }

    #[cfg(feature = "feat128-s10-runtime")]
    #[tokio::test]
    async fn feat128_s10d_bootstrap_registers_only_the_exact_profile_project_idempotently() {
        let (root, profile) = crate::feat126_secure_storage::ephemeral_test_profile();
        let project_path = root.join("project");
        let runtime = feat128_s10d_test_runtime(profile.clone());

        let first = runtime
            .feat128_s10d_register_profile_project(project_path.clone())
            .await
            .expect("register exact profile project");
        let second = runtime
            .feat128_s10d_register_profile_project(project_path)
            .await
            .expect("repeat exact profile project registration");
        assert_eq!(first.id, second.id);

        let projects = runtime
            .list_projects()
            .await
            .expect("production project list");
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].id, first.id);
        let worker = runtime
            .database()
            .await
            .expect("production database authority");
        assert!(worker
            .list_sessions(None, None)
            .await
            .expect("session authority")
            .sessions
            .is_empty());
        let lifetime = worker.thread_lifetime_probe();
        drop(worker);
        drop(runtime);
        assert!(lifetime.upgrade().is_none());
        std::fs::remove_dir_all(profile.desktop_app_data().join("chat"))
            .expect("remove closed isolated chat database");
        crate::feat126_secure_storage::cleanup_ephemeral_test_profile(&profile)
            .expect("cleanup isolated profile");
        assert!(!root.exists());
    }

    #[cfg(feature = "feat128-s10-runtime")]
    #[tokio::test]
    async fn feat128_s10d_bootstrap_rejects_noncanonical_mismatched_and_missing_projects() {
        let (root, profile) = crate::feat126_secure_storage::ephemeral_test_profile();
        let runtime = feat128_s10d_test_runtime(profile.clone());
        let exact = root.join("project");

        for rejected in [
            exact.join("..").join("project"),
            profile.desktop_app_data().to_path_buf(),
            root.join("missing"),
        ] {
            assert_eq!(
                runtime
                    .feat128_s10d_register_profile_project(rejected)
                    .await,
                Err(ChatError::ProjectUnavailable)
            );
        }
        drop(runtime);
        crate::feat126_secure_storage::cleanup_ephemeral_test_profile(&profile)
            .expect("cleanup isolated profile");
        assert!(!root.exists());
    }

    #[cfg(feature = "feat128-s10-runtime")]
    #[tokio::test]
    async fn feat128_s10d_shutdown_checkpoints_and_drops_the_database_worker() {
        let (root, profile) = crate::feat126_secure_storage::ephemeral_test_profile();
        let runtime = feat128_s10d_test_runtime(profile.clone());
        let worker = runtime.database().await.expect("database worker");
        worker
            .schema_version()
            .await
            .expect("initialize production database");
        let lifetime = worker.thread_lifetime_probe();
        drop(worker);

        runtime
            .feat128_s10d_shutdown()
            .await
            .expect("feature-only graceful shutdown");

        assert!(lifetime.upgrade().is_none());
        assert!(!profile
            .desktop_app_data()
            .join("chat/conversations.db-wal")
            .exists());
        std::fs::remove_dir_all(profile.desktop_app_data().join("chat"))
            .expect("remove closed isolated chat database");
        crate::feat126_secure_storage::cleanup_ephemeral_test_profile(&profile)
            .expect("cleanup isolated profile");
        assert!(!root.exists());
    }

    #[test]
    fn artifact_transfer_flag_is_exact_true_and_defaults_off() {
        for disabled in [None, Some(""), Some("false"), Some("TRUE"), Some("1")] {
            assert!(!artifacts_v3_transfer_enabled(disabled));
        }
        assert!(artifacts_v3_transfer_enabled(Some("true")));
    }
}
// FEAT-167: old native record readers are retired; fresh sessions write format6.
pub mod native_conversation;
pub mod native_conversation_generated;
mod native_conversation_storage;

pub(crate) mod turn_model_generated;
mod turn_timing;
pub(crate) mod turn_timing_generated;
mod credits;
pub(crate) mod credits_generated;

pub(crate) mod delivery;
#[cfg(test)]
mod kimi_k31_tests;
#[cfg(feature = "kimi-k31-pro-candidate")]
pub(crate) mod model_recovery;
pub(crate) mod models;
#[cfg(not(feature = "kimi-k31-pro-candidate"))]
pub(crate) mod models_generated;
#[cfg(feature = "kimi-k31-pro-candidate")]
#[allow(dead_code)]
#[path = "models_v2_generated.rs"]
pub(crate) mod models_generated;

pub mod artifact_media;
#[allow(dead_code)] // Shared generated tool DTOs are consumed by the Host adapter.
mod artifact_media_generated;

#[cfg(all(test, feature = "kimi-k31-pro-candidate"))]
mod feat164_boundary_tests;

#[cfg(test)]
mod model_test_support;
pub(crate) mod document_runtime;
#[allow(dead_code)]
mod document_runtime_generated;
