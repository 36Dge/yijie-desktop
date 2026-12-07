//! Authentication boundary for the separately packaged account client.
use super::*;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{LazyLock, OnceLock};
use tokio::sync::{watch, Mutex};
use uuid::Uuid;

#[path = "personal_usage.rs"]
mod usage;
pub(crate) use usage::UsageQuery;

#[derive(Clone, Serialize)]
pub(crate) struct VerifiedSession {
    nickname: Option<String>,
}

static VERIFIED_SESSION: std::sync::Mutex<Option<VerifiedSession>> = std::sync::Mutex::new(None);
static GENERATION: LazyLock<watch::Sender<u64>> = LazyLock::new(|| watch::channel(0).0);
static TRANSITION: Mutex<()> = Mutex::const_new(());
static LOGOUT_PENDING: Mutex<bool> = Mutex::const_new(false);
static ACTIVE: Mutex<Option<Workspace>> = Mutex::const_new(None);
static LOGIN_LINK: std::sync::Mutex<Option<(u64, Url)>> = std::sync::Mutex::new(None);
static HOST: OnceLock<std::sync::Mutex<HostOperator>> = OnceLock::new();
// The database worker is synchronous. Hand it only an expiring projection
// obtained by Native for the active phone login, never a renderer grant.
static SCHEDULE: std::sync::Mutex<Option<(u64, Workspace, NativeChatProjection)>> =
    std::sync::Mutex::new(None);

pub(super) fn schedule_grant(
    now: i64,
) -> Result<crate::chat::schedules::ScheduleAuthority, NativeAuthError> {
    let slot = SCHEDULE
        .lock()
        .map_err(|_| NativeAuthError::InvalidTenant)?;
    let (epoch, workspace, projection) = slot.as_ref().ok_or(NativeAuthError::SignedOut)?;
    if !verified()
        || *epoch != *GENERATION.borrow()
        || projection.tenant_id != workspace.tenant_id
        || projection.expires_at <= now
    {
        return Err(NativeAuthError::SignedOut);
    }
    crate::chat::schedules::ScheduleAuthority::personal(workspace.user_id, projection, now)
        .map_err(|_| NativeAuthError::InvalidTenant)
}

fn remember_schedule(
    epoch: u64,
    ws: Workspace,
    projection: NativeChatProjection,
) -> Result<(), NativeAuthError> {
    let mut slot = SCHEDULE
        .lock()
        .map_err(|_| NativeAuthError::InvalidTenant)?;
    if !verified() || *GENERATION.borrow() != epoch || projection.tenant_id != ws.tenant_id {
        return Err(NativeAuthError::SignedOut);
    }
    if slot.as_ref().is_some_and(|(old, owner, p)| {
        *old == epoch
            && (*owner != ws || p.authorization_revision > projection.authorization_revision)
    }) {
        return Err(NativeAuthError::InvalidTenant);
    }
    *slot = Some((epoch, ws, projection));
    Ok(())
}

pub(crate) fn host_instance() -> Option<Uuid> {
    host_operator().ok()?.lock().ok()?.bound.map(|(_, id)| id)
}

struct HostOperator {
    channel: Option<UnixStream>,
    pending_reply: Option<Vec<u8>>,
    bound: Option<(Workspace, Uuid)>,
}

impl HostOperator {
    fn new(channel: UnixStream) -> Self {
        Self {
            channel: Some(channel),
            pending_reply: None,
            bound: None,
        }
    }

    fn read_reply(&mut self, mut bytes: Vec<u8>) -> Result<Vec<u8>, NativeAuthError> {
        let channel = self
            .channel
            .as_ref()
            .ok_or(NativeAuthError::TransportFailed)?;
        let mut input = BufReader::new(channel.take(40 - bytes.len() as u64));
        match input.read_until(b'\n', &mut bytes) {
            Ok(_) if bytes.pop() == Some(b'\n') => Ok(bytes),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                self.pending_reply = Some(bytes);
                Err(NativeAuthError::TransportFailed)
            }
            _ => {
                self.channel.take();
                Err(NativeAuthError::TransportFailed)
            }
        }
    }

    fn bind(&mut self, workspace: Workspace) -> Result<Uuid, NativeAuthError> {
        if let Some((owner, id)) = self.bound {
            return if owner == workspace {
                Ok(id)
            } else {
                Err(NativeAuthError::InvalidTenant)
            };
        }
        // Finish and discard a late reply before sending another account's request.
        if let Some(partial) = self.pending_reply.take() {
            self.read_reply(partial)?;
        }
        let mut channel = self
            .channel
            .take()
            .ok_or(NativeAuthError::TransportFailed)?;
        channel
            .set_read_timeout(Some(std::time::Duration::from_secs(12)))
            .map_err(|_| NativeAuthError::TransportFailed)?;
        serde_json::to_writer(&mut channel, &workspace)
            .map_err(|_| NativeAuthError::TransportFailed)?;
        channel
            .write_all(b"\n")
            .map_err(|_| NativeAuthError::TransportFailed)?;
        self.channel = Some(channel);
        let reply = self.read_reply(Vec::new())?;
        let id = Uuid::try_parse_ascii(&reply)
            .ok()
            .filter(|id| !id.is_nil())
            .ok_or(NativeAuthError::InvalidConfiguration)?;
        self.bound = Some((workspace, id));
        Ok(id)
    }

    fn release(&mut self) {
        self.bound = None;
    }
}

fn operator_fd() -> Result<std::os::fd::RawFd, NativeAuthError> {
    std::env::var("YIJIE_PERSONAL_OPERATOR_FD")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|v| *v > 2)
        .ok_or(NativeAuthError::InvalidConfiguration)
}

pub(crate) fn protect_operator_fd() -> Result<(), NativeAuthError> {
    use std::os::fd::FromRawFd;
    let fd = operator_fd()?;
    // Keep the inherited operator channel out of the browser and all children.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
        return Err(NativeAuthError::InvalidConfiguration);
    }
    // This startup function takes ownership of the launcher's endpoint once.
    HOST.get_or_init(|| {
        std::sync::Mutex::new(HostOperator::new(unsafe { UnixStream::from_raw_fd(fd) }))
    });
    Ok(())
}

fn host_operator() -> Result<&'static std::sync::Mutex<HostOperator>, NativeAuthError> {
    HOST.get().ok_or(NativeAuthError::InvalidConfiguration)
}

pub(crate) fn bind_host(workspace: Workspace) -> Result<Uuid, NativeAuthError> {
    host_operator()?
        .lock()
        .map_err(|_| NativeAuthError::InvalidConfiguration)?
        .bind(workspace)
}

pub(crate) fn release_host() -> Result<(), NativeAuthError> {
    host_operator()?
        .lock()
        .map_err(|_| NativeAuthError::InvalidConfiguration)?
        .release();
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Workspace {
    pub(crate) user_id: Uuid,
    pub(crate) tenant_id: Uuid,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Admission {
    pub(crate) send_id: Uuid,
    pub(crate) task_id: Uuid,
    pub(crate) state: String,
    claim_deadline: chrono::DateTime<chrono::Utc>,
}

impl Admission {
    pub(crate) fn may_start(&self) -> bool {
        self.state == "accepted" && self.claim_deadline > chrono::Utc::now()
    }
    pub(crate) fn from_response(value: serde_json::Value) -> Result<Self, NativeAuthError> {
        let result: Self =
            serde_json::from_value(value).map_err(|_| NativeAuthError::ResponseRejected)?;
        if result.send_id.is_nil()
            || result.task_id.is_nil()
            || result.claim_deadline.timestamp() <= 0
            || !matches!(
                result.state.as_str(),
                "accepted" | "dispatching" | "confirmed" | "unknown" | "closed"
            )
        {
            return Err(NativeAuthError::ResponseRejected);
        }
        Ok(result)
    }
}

pub(crate) fn admission_error(value: &serde_json::Value) -> NativeAuthError {
    const SAFE_INTEGER: i64 = 9_007_199_254_740_991;
    match (
        value.get("code").and_then(|v| v.as_str()),
        value.get("balance_hundredths").and_then(|v| v.as_i64()),
        value.get("revision").and_then(|v| v.as_i64()),
    ) {
        (Some("insufficient_credits"), Some(balance), Some(revision))
            if (-SAFE_INTEGER..=0).contains(&balance) && (1..=SAFE_INTEGER).contains(&revision) =>
        {
            NativeAuthError::InsufficientCredits { balance, revision }
        }
        _ => NativeAuthError::ResponseRejected,
    }
}

pub(crate) fn verified() -> bool {
    VERIFIED_SESSION
        .lock()
        .is_ok_and(|session| session.is_some())
}

fn set_verified_session(session: Option<VerifiedSession>) -> Result<(), NativeAuthError> {
    *VERIFIED_SESSION
        .lock()
        .map_err(|_| NativeAuthError::AuthenticationFailed)? = session;
    Ok(())
}

pub(crate) fn daily_session() -> bool {
    std::env::var("YIJIE_PERSONAL_DAILY_SESSION").as_deref() == Ok("true")
}

fn logout_pending(marker: &std::path::Path) -> Result<bool, NativeAuthError> {
    marker
        .try_exists()
        .map_err(|_| NativeAuthError::SecureStorageUnavailable)
}
pub(crate) fn requested() -> bool {
    std::env::var("YIJIE_LOGIN_PROFILE").as_deref() == Ok("phone_sms")
}
pub(crate) fn fixed_config(c: &NativeAuthConfig) -> bool {
    c.environment == AuthEnvironment::LocalIntegration
        && c.issuer.as_str() == "https://localhost:18443/realms/yijie-178"
        && c.api_origin.as_str() == "https://localhost:19443/"
        && c.client_id == "yijie-personal-desktop"
}
fn advance() -> watch::Receiver<u64> {
    GENERATION.send_modify(|epoch| *epoch = epoch.wrapping_add(1));
    GENERATION.subscribe()
}

// Only the attempt still listening for its callback may offer a manual link.
struct PendingLoginLink(u64);

impl PendingLoginLink {
    fn publish(epoch: u64, url: &Url) -> Result<Self, NativeAuthError> {
        let mut slot = LOGIN_LINK
            .lock()
            .map_err(|_| NativeAuthError::AuthenticationFailed)?;
        if *GENERATION.borrow() != epoch {
            return Err(NativeAuthError::CallbackRejected);
        }
        *slot = Some((epoch, url.clone()));
        Ok(Self(epoch))
    }
}

impl Drop for PendingLoginLink {
    fn drop(&mut self) {
        if let Ok(mut slot) = LOGIN_LINK.lock() {
            if slot.as_ref().is_some_and(|(epoch, _)| *epoch == self.0) {
                *slot = None;
            }
        }
    }
}

pub(crate) fn with_login_link(
    attempt: u64,
    copy: impl FnOnce(&Url) -> Result<(), NativeAuthError>,
) -> Result<(), NativeAuthError> {
    let slot = LOGIN_LINK
        .lock()
        .map_err(|_| NativeAuthError::AuthenticationFailed)?;
    let current = GENERATION.borrow();
    let (_, url) = slot
        .as_ref()
        .filter(|(id, _)| *id == attempt && *id == *current)
        .ok_or(NativeAuthError::SessionExpired)?;
    copy(url)
}

impl AuthService {
    pub(super) async fn restore_at_startup(
        &self,
        daily: bool,
        logout_marker: &std::path::Path,
    ) -> Result<Option<VerifiedSession>, NativeAuthError> {
        let _transition = TRANSITION.lock().await;
        if !daily || logout_pending(logout_marker)? {
            return Ok(None);
        }
        let _refresh = self.session_write().await?;
        if *self.storage_blocked.lock().await {
            return Ok(None);
        }
        if let Some(session) = VERIFIED_SESSION
            .lock()
            .map_err(|_| NativeAuthError::AuthenticationFailed)?
            .clone()
        {
            return Ok(Some(session));
        }
        // Only cold start can resume. A browser attempt, cancel or explicit logout
        // owns the new generation, including when its callback is still pending.
        if *GENERATION.borrow() != 0 {
            return Ok(None);
        }
        match self.refresh_stored_session(true).await {
            Ok((_, nickname)) => {
                let session = VerifiedSession { nickname };
                advance();
                set_verified_session(Some(session.clone()))?;
                Ok(Some(session))
            }
            Err(NativeAuthError::SignedOut | NativeAuthError::SessionExpired) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

impl NativeAuthRuntime {
    fn personal_service(&self) -> Result<&Arc<AuthService>, NativeAuthError> {
        let service = self.service_native()?;
        if !requested() || !fixed_config(service.oidc.native_auth_config()) {
            return Err(NativeAuthError::InvalidConfiguration);
        }
        Ok(service)
    }

    pub(crate) async fn restore_personal_session(
        &self,
        logout_marker: &std::path::Path,
    ) -> Result<Option<VerifiedSession>, NativeAuthError> {
        self.personal_service()?
            .restore_at_startup(daily_session(), logout_marker)
            .await
    }

    pub(crate) async fn personal_login(
        &self,
        logout_marker: &std::path::Path,
        link_ready: impl FnOnce(u64) -> bool,
    ) -> Result<Option<String>, NativeAuthError> {
        let service = self.personal_service()?;
        let mut cancellation = {
            let pending = LOGOUT_PENDING
                .try_lock()
                .map_err(|_| NativeAuthError::LoginInProgress)?;
            if *pending {
                return Err(NativeAuthError::LoginInProgress);
            }
            let _transition = TRANSITION.lock().await;
            if ACTIVE.lock().await.is_some() {
                return Err(NativeAuthError::LoginInProgress);
            }
            if logout_pending(logout_marker)? {
                // Only a fresh process resumes an unfinished logout. In this
                // process the logout command still owns its marker and cleanup.
                if *GENERATION.borrow() != 0 {
                    return Err(NativeAuthError::LoginInProgress);
                }
                service.finish_personal_logout(&service.oidc).await?;
                std::fs::remove_file(logout_marker)
                    .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
            }
            set_verified_session(None)?;
            advance()
        };
        let epoch = *cancellation.borrow();
        let wait_for_browser = async {
            let callback = LoopbackCallback::bind().await?;
            let attempt = service.oidc.begin_login(callback.redirect_uri()).await?;
            let code = {
                let _link = PendingLoginLink::publish(epoch, &attempt.authorization_url)?;
                let manual_open_available = link_ready(epoch);
                let waiting = callback.wait_for_code(attempt.expected_state.expose(), &attempt.expected_issuer);
                tokio::pin!(waiting);
                // The copied link can complete even while Launch Services is opening the browser.
                tokio::select! {
                    result = &mut waiting => result?,
                    opened = open_system_browser(attempt.authorization_url.clone()) => {
                        if !manual_open_available { opened?; }
                        waiting.await?
                    }
                }
            };
            Ok::<_, NativeAuthError>((attempt, code))
        };
        let (attempt, callback) = tokio::select! {
            biased;
            _=cancellation.changed()=>return Err(NativeAuthError::CallbackRejected),
            value=wait_for_browser=>value,
        }?;
        let login = async {
            let (tokens, nickname) = tokio::select! {
                biased;
                _ = cancellation.changed() => return Err(NativeAuthError::CallbackRejected),
                result = service.oidc.exchange_login(attempt, callback.code) => result?,
            };
            let _transition = TRANSITION.lock().await;
            if *GENERATION.borrow() != epoch {
                service.oidc.revoke(&tokens.refresh_token).await;
                return Err(NativeAuthError::CallbackRejected);
            }
            service.install_issued_tokens(tokens).await?;
            set_verified_session(Some(VerifiedSession {
                nickname: nickname.clone(),
            }))?;
            Ok(nickname)
        };
        let result = login.await;
        callback.reply.complete_personal(result.is_ok()).await;
        result
    }
    pub(crate) async fn personal_cancel(&self) -> Result<(), NativeAuthError> {
        self.personal_service()?;
        let _transition = TRANSITION.lock().await;
        if verified() || ACTIVE.lock().await.is_some() {
            return Err(NativeAuthError::LoginInProgress);
        }
        advance();
        Ok(())
    }
    pub(crate) async fn personal_workspace(
        &self,
        selected: Option<Uuid>,
    ) -> Result<Workspace, NativeAuthError> {
        let service = self.personal_service()?;
        let epoch = *GENERATION.borrow();
        if !verified() {
            return Err(NativeAuthError::SignedOut);
        }
        let token = service.access_token(None).await?;
        let workspace = service.transport.open_personal_workspace(&token).await?;
        let tenants = service.list_my_tenants().await?;
        if tenants.status != 200 {
            return Err(NativeAuthError::InvalidTenant);
        }
        let list = tenants
            .body
            .get("tenants")
            .and_then(|v| v.as_array())
            .ok_or(NativeAuthError::ResponseRejected)?;
        let personal = workspace.tenant_id.to_string();
        if selected.is_some_and(|tenant| tenant != workspace.tenant_id)
            || list
                .iter()
                .filter(|v| {
                    v.get("tenant_id").and_then(|id| id.as_str()) == Some(personal.as_str())
                })
                .count()
                != 1
        {
            return Err(NativeAuthError::InvalidTenant);
        }
        let projection = self
            .chat_projection(&personal, chrono::Utc::now().timestamp())
            .await
            .map_err(|_| NativeAuthError::InvalidTenant)?;
        if !projection.capabilities.iter().any(|c| c == "task.create") {
            return Err(NativeAuthError::InvalidTenant);
        }
        let _transition = TRANSITION.lock().await;
        if !verified() || *GENERATION.borrow() != epoch {
            return Err(NativeAuthError::SignedOut);
        }
        let mut active = ACTIVE.lock().await;
        if active.is_some_and(|previous| previous != workspace) {
            return Err(NativeAuthError::InvalidTenant);
        }
        *active = Some(workspace);
        remember_schedule(epoch, workspace, projection)?;
        Ok(workspace)
    }

    pub(crate) async fn refresh_personal_schedule(&self) -> Result<(), NativeAuthError> {
        let epoch = *GENERATION.borrow();
        let ws = self.personal_current().await?;
        let result = self
            .chat_projection(&ws.tenant_id.to_string(), chrono::Utc::now().timestamp())
            .await;
        match result {
            Ok(projection) => remember_schedule(epoch, ws, projection),
            Err(_) => {
                if let Ok(mut slot) = SCHEDULE.lock() {
                    if slot.as_ref().is_some_and(|(old, _, _)| *old == epoch) {
                        *slot = None;
                    }
                }
                Err(NativeAuthError::InvalidTenant)
            }
        }
    }
    pub(crate) async fn personal_current(&self) -> Result<Workspace, NativeAuthError> {
        self.personal_service()?;
        if !verified() {
            return Err(NativeAuthError::SignedOut);
        }
        ACTIVE
            .lock()
            .await
            .as_ref()
            .copied()
            .ok_or(NativeAuthError::SignedOut)
    }
    pub(crate) async fn personal_balance(
        &self,
        send: Option<Uuid>,
    ) -> Result<serde_json::Value, NativeAuthError> {
        let ws = self.personal_current().await?;
        let service = self.personal_service()?;
        let epoch = *GENERATION.borrow();
        let token = service.access_token(None).await?;
        let result = service
            .transport
            .personal_balance(ws.tenant_id, &token, send)
            .await?;
        if *GENERATION.borrow() != epoch || !verified() {
            return Err(NativeAuthError::SignedOut);
        }
        Ok(result)
    }
    pub(crate) async fn account_migration_preview(&self)->Result<serde_json::Value, NativeAuthError>{
        let ws=self.personal_current().await?;
        let service=self.personal_service()?;
        let token=service.access_token(None).await?;
        let (origin,client)=service.transport.personal_workflow_http()?;
        let response=client.post(origin.join("v1/me/migration-preview").map_err(|_|NativeAuthError::InvalidConfiguration)?)
            .bearer_auth(token.expose()).header("X-Yijie-Tenant-ID",ws.tenant_id.to_string())
            .timeout(std::time::Duration::from_secs(40)).send().await.map_err(|_|NativeAuthError::TransportFailed)?;
        if response.status()!=reqwest::StatusCode::OK || response.content_length().is_some_and(|n|n>8192){return Err(NativeAuthError::ResponseRejected)}
        let body=response.bytes().await.map_err(|_|NativeAuthError::TransportFailed)?;
        if body.len()>8192 || self.personal_current().await?!=ws{return Err(NativeAuthError::ResponseRejected)}
        serde_json::from_slice(&body).map_err(|_|NativeAuthError::ResponseRejected)
    }
    pub(crate) fn personal_workflow_http(&self) -> Result<(url::Url, reqwest::Client), NativeAuthError> {
        self.personal_service()?.transport.personal_workflow_http()
    }
    pub(crate) async fn personal_workflow_access(&self) -> Result<(Workspace, SecretValue), NativeAuthError> {
        let ws=self.personal_current().await?;
        let token=self.personal_service()?.access_token(None).await?;
        if self.personal_current().await? != ws { return Err(NativeAuthError::SignedOut); }
        Ok((ws,token))
    }
    pub(crate) async fn personal_credit_history(
        &self,
        book: Option<&str>,
        posting: Option<Uuid>,
        cursor: Option<&str>,
    ) -> Result<serde_json::Value, NativeAuthError> {
        let epoch = *GENERATION.borrow();
        let ws = self.personal_current().await?;
        let service = self.personal_service()?;
        let token = service.access_token(None).await?;
        let value = service
            .transport
            .personal_credit_history(ws.tenant_id, &token, book, posting, cursor)
            .await?;
        if self.personal_current().await? != ws || *GENERATION.borrow() != epoch {
            return Err(NativeAuthError::SignedOut);
        }
        Ok(value)
    }

    pub(crate) async fn admit_personal_turn(
        &self,
        workspace: Workspace,
        operation: Uuid,
        intent: serde_json::Value,
    ) -> Result<Admission, NativeAuthError> {
        let epoch = *GENERATION.borrow();
        if self.personal_current().await? != workspace {
            return Err(NativeAuthError::InvalidTenant);
        }
        let service = self.personal_service()?;
        let token = service.access_token(None).await?;
        let result = service
            .transport
            .personal_admission(workspace.tenant_id, &token, operation, intent)
            .await;
        if *GENERATION.borrow() != epoch || self.personal_current().await? != workspace {
            return Err(NativeAuthError::SignedOut);
        }
        result
    }
    pub(crate) async fn qualify_personal_binding(&self) -> Result<(), NativeAuthError> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        use tokio::io::AsyncWriteExt;
        if std::env::var("YIJIE_PERSONAL_QUALIFICATION").as_deref() != Ok("true") {
            return Err(NativeAuthError::Disabled);
        }
        let account = self.personal_current().await?;
        let service = self.personal_service()?;
        let epoch = *GENERATION.borrow();
        let instance = bind_host(account)?;
        let bin = std::path::PathBuf::from(
            std::env::var_os("YIJIE_PERSONAL_HOST_BINARY")
                .ok_or(NativeAuthError::InvalidConfiguration)?,
        );
        let expected = std::env::var("YIJIE_PERSONAL_HOST_SHA256")
            .map_err(|_| NativeAuthError::InvalidConfiguration)?;
        let binary = tokio::task::spawn_blocking(move || {
            if !bin.is_absolute() || bin.canonicalize().ok().as_ref() != Some(&bin) {
                return Err(NativeAuthError::InvalidConfiguration);
            }
            let mut f =
                std::fs::File::open(&bin).map_err(|_| NativeAuthError::InvalidConfiguration)?;
            let mut hash = Sha256::new();
            let mut buffer = [0u8; 32768];
            loop {
                let n = f
                    .read(&mut buffer)
                    .map_err(|_| NativeAuthError::InvalidConfiguration)?;
                if n == 0 {
                    break;
                }
                hash.update(&buffer[..n]);
            }
            if format!("{:x}", hash.finalize()) != expected {
                return Err(NativeAuthError::InvalidConfiguration);
            }
            Ok(bin)
        })
        .await
        .map_err(|_| NativeAuthError::InvalidConfiguration)??;
        static INTENT: LazyLock<(Uuid, Uuid, Uuid)> =
            LazyLock::new(|| (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7()));
        let token = service.access_token(None).await?;
        let admission=service.transport.personal_admission(account.tenant_id,&token,INTENT.0,serde_json::json!({
            "conversation_ref":INTENT.1,"intent_revision":INTENT.2,"host_instance_id":instance
        })).await?;
        if *GENERATION.borrow() != epoch || !verified() {
            return Err(NativeAuthError::SignedOut);
        }
        let mut cmd = tokio::process::Command::new(binary);
        cmd.env_clear()
            .env("YIJIE_ENV", "local")
            .env("YIJIE_LOGIN_PROFILE", "phone_sms")
            .env(
                "YIJIE_PERSONAL_HOME",
                std::env::var_os("YIJIE_PERSONAL_HOME")
                    .ok_or(NativeAuthError::InvalidConfiguration)?,
            )
            .env("YIJIE_PERSONAL_HOST_INSTANCE", instance.to_string())
            .arg("--personal-qualify-binding")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        let mut child = cmd.spawn().map_err(|_| NativeAuthError::TransportFailed)?;
        {
            let mut pipe = child.stdin.take().ok_or(NativeAuthError::TransportFailed)?;
            pipe.write_all(admission.send_id.to_string().as_bytes())
                .await
                .map_err(|_| NativeAuthError::TransportFailed)?;
        }
        let result = child
            .wait_with_output()
            .await
            .map_err(|_| NativeAuthError::TransportFailed)?;
        if !result.status.success()
            || result.stdout.len() > 256
            || serde_json::from_slice::<serde_json::Value>(&result.stdout).ok()
                != Some(serde_json::json!({"bound":true,"native_turn_started":false}))
        {
            return Err(NativeAuthError::TransportFailed);
        }
        if *GENERATION.borrow() != epoch || !verified() {
            return Err(NativeAuthError::SignedOut);
        }
        Ok(())
    }
    pub(crate) async fn logout_personal_workspace<G>(
        &self,
        marker: &std::path::Path,
        write_marker: impl FnOnce() -> std::io::Result<()>,
        stop_workspace: impl std::future::Future<Output = Result<G, NativeAuthError>>,
    ) -> Result<G, NativeAuthError> {
        let service = self.personal_service()?;
        service
            .logout_personal_workspace(marker, write_marker, &service.oidc, stop_workspace)
            .await
    }
}

impl AuthService {
    async fn finish_personal_logout(
        &self,
        revoker: &impl RefreshRevoker,
    ) -> Result<(), NativeAuthError> {
        let _guard = self.session_write().await?;
        *self.storage_blocked.lock().await = true;
        *self.access.lock().await = None;
        if let Some(old) = self.load_bound_refresh().await? {
            if old.absolute_expires_at_epoch_seconds > epoch_seconds()? {
                revoker
                    .revoke_refresh(&SecretValue::new(old.refresh_token.clone()))
                    .await?;
            }
        }
        self.store.delete().await
    }

    pub(super) async fn logout_personal_workspace<G>(
        &self,
        marker: &std::path::Path,
        write_marker: impl FnOnce() -> std::io::Result<()>,
        revoker: &impl RefreshRevoker,
        stop_workspace: impl std::future::Future<Output = Result<G, NativeAuthError>>,
    ) -> Result<G, NativeAuthError> {
        // Serialize marker ownership, and keep interactive login closed after
        // an incomplete cleanup even if writing its durable marker failed.
        let mut pending = LOGOUT_PENDING.lock().await;
        *pending = true;
        let marker_write = write_marker();
        {
            let _transition = TRANSITION.lock().await;
            set_verified_session(None)?;
            advance();
            *ACTIVE.lock().await = None;
            if let Ok(mut schedule) = SCHEDULE.lock() {
                *schedule = None;
            }
        }
        let guard = if marker_write.is_err() {
            // Without a durable marker, retire the credential before fallible Host cleanup.
            let revoked = self.finish_personal_logout(revoker).await;
            let guard = stop_workspace.await?;
            revoked?;
            guard
        } else {
            let guard = stop_workspace.await?;
            self.finish_personal_logout(revoker).await?;
            guard
        };
        match std::fs::remove_file(marker) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(NativeAuthError::SecureStorageUnavailable),
        }
        *pending = false;
        Ok(guard)
    }
}

#[cfg(test)]
mod login_guide_tests {
    use super::*;

    #[test]
    fn next_login_binds_its_own_host_on_the_same_operator_connection() {
        let first = Workspace {
            user_id: Uuid::now_v7(),
            tenant_id: Uuid::now_v7(),
        };
        let second = Workspace {
            user_id: Uuid::now_v7(),
            tenant_id: Uuid::now_v7(),
        };
        let (first_id, second_id) = (Uuid::now_v7(), Uuid::now_v7());
        let (client, launcher) = UnixStream::pair().unwrap();
        let replies = std::thread::spawn(move || {
            let mut channel = BufReader::new(launcher);
            for (owner, id) in [(first, first_id), (second, second_id), (first, first_id)] {
                let mut line = String::new();
                channel.read_line(&mut line).unwrap();
                assert!(serde_json::from_str::<Workspace>(&line).unwrap() == owner);
                writeln!(channel.get_mut(), "{id}").unwrap();
            }
        });
        let mut host = HostOperator::new(client);
        assert_eq!(host.bind(first), Ok(first_id));
        assert_eq!(host.bind(first), Ok(first_id));
        assert_eq!(host.bind(second), Err(NativeAuthError::InvalidTenant));
        host.release();
        assert_eq!(host.bind(second), Ok(second_id));
        host.release();
        assert_eq!(host.bind(first), Ok(first_id));
        replies.join().unwrap();
    }

    #[test]
    fn next_login_drains_an_outstanding_host_reply_before_binding() {
        let (client, mut launcher) = UnixStream::pair().unwrap();
        let old = Uuid::now_v7().to_string();
        let next = Uuid::now_v7();
        let mut host = HostOperator::new(client);
        host.pending_reply = Some(old.as_bytes()[..8].to_vec());
        writeln!(launcher, "{}", &old[8..]).unwrap();
        let reply = std::thread::spawn(move || {
            let mut channel = BufReader::new(launcher);
            let mut request = String::new();
            channel.read_line(&mut request).unwrap();
            writeln!(channel.get_mut(), "{next}").unwrap();
        });
        let workspace = Workspace {
            user_id: Uuid::now_v7(),
            tenant_id: Uuid::now_v7(),
        };
        assert_eq!(host.bind(workspace), Ok(next));
        reply.join().unwrap();
    }

    #[tokio::test]
    async fn copies_only_the_current_waiting_attempt() {
        let _transition = TRANSITION.lock().await;
        let url = Url::parse("https://localhost/login").unwrap();
        let first = *advance().borrow();
        let previous = PendingLoginLink::publish(first, &url).unwrap();
        let next = *advance().borrow();
        assert_eq!(with_login_link(first, |_| Ok(())), Err(NativeAuthError::SessionExpired));
        let current = PendingLoginLink::publish(next, &url).unwrap();
        drop(previous);
        with_login_link(next, |link| { assert_eq!(link, &url); Ok(()) }).unwrap();
        drop(current);
        assert_eq!(with_login_link(next, |_| Ok(())), Err(NativeAuthError::SessionExpired));
    }
}
