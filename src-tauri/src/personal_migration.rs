//! Operator-authorized, owner-bound transfer of non-conversation resources.
use crate::chat::{ChatRuntime, HostBridge};
use crate::native_auth::{personal, NativeAuthError, NativeAuthRuntime};
use crate::skills::market_v2_generated::{
    InstallState, Mutation, MutationKind, Operation, OperationState,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

type TransferResult<T> = Result<T, &'static str>;
#[derive(Deserialize)]
struct Skill {
    id: String,
    origin: String,
    version: String,
    filename: Option<String>,
    data: Option<String>,
    installed: bool,
    enabled: bool,
}
#[derive(Deserialize)]
struct Expert {
    id: String,
    version: String,
    digest: String,
    enabled: bool,
}
#[derive(Clone, Deserialize)]
pub(crate) struct Connector {
    pub source_installation: String,
    pub service: String,
    pub desired_enabled: bool,
    pub requires_reauthorization: bool,
}
#[derive(Deserialize)]
struct NativeItems {
    run: Uuid,
    connectors: Vec<Connector>,
}
#[derive(Deserialize)]
struct Binding {
    run: Uuid,
    user: Uuid,
    tenant: Uuid,
}
#[derive(Deserialize, PartialEq, Eq)]
struct Stage {
    run: Uuid,
    user: Uuid,
    tenant: Uuid,
    files: BTreeMap<String, String>,
    manifest: String,
}
#[derive(Serialize, Deserialize)]
struct Intent {
    keep_existing: bool,
}
#[derive(Serialize)]
pub(crate) struct Resources {
    pub skills: usize,
    pub enabled: usize,
    pub experts: usize,
    pub mapping: BTreeMap<String, String>,
}
pub(crate) struct Package {
    dir: PathBuf,
    run: Uuid,
    skills: Vec<Skill>,
    experts: Vec<Expert>,
    pub(crate) connectors: Vec<Connector>,
    preferences: BTreeMap<String, String>,
}

fn read(dir: &Path, name: &str, max: u64) -> TransferResult<Vec<u8>> {
    if dir.canonicalize().ok().as_deref() != Some(dir) {
        return Err("plan directory");
    }
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join(name))
        .map_err(|_| "missing plan file")?;
    let m = f.metadata().map_err(|_| "file metadata")?;
    if !m.is_file()
        || m.uid() != unsafe { libc::geteuid() }
        || m.mode() & 0o077 != 0
        || m.nlink() != 1
        || m.len() > max
    {
        return Err("file protection");
    }
    let mut v = Vec::new();
    f.take(max + 1)
        .read_to_end(&mut v)
        .map_err(|_| "read plan")?;
    if v.len() as u64 != m.len() {
        return Err("file changed");
    }
    Ok(v)
}
fn json<T: serde::de::DeserializeOwned>(b: &[u8]) -> TransferResult<T> {
    serde_json::from_slice(b).map_err(|_| "invalid plan")
}
fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn once(dir: &Path, name: &str, b: &[u8]) -> TransferResult<()> {
    let directory = File::open(dir).map_err(|_| "receipt directory")?;
    // Serialize the existence check and rename. A stopped writer can leave
    // an unused temporary file, never a partially readable committed record.
    if unsafe { libc::flock(directory.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err("receipt lock");
    }
    let dest = dir.join(name);
    if dest.try_exists().map_err(|_| "receipt metadata")? {
        return directory.sync_all().map_err(|_| "receipt sync");
    }
    let temp = dir.join(format!(".{}.tmp", Uuid::now_v7()));
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp)
        .map_err(|_| "receipt initialization")?;
    let result = (|| {
        f.write_all(b)
            .and_then(|_| f.sync_all())
            .map_err(|_| "receipt write")?;
        std::fs::rename(&temp, &dest).map_err(|_| "receipt publication")?;
        directory.sync_all().map_err(|_| "receipt sync")
    })();
    if result.is_err() && temp.exists() {
        let _ = std::fs::remove_file(temp);
    }
    result
}
impl Package {
    pub(crate) fn load(
        dir: &Path,
        run: Uuid,
        files: Option<&BTreeMap<String, String>>,
    ) -> TransferResult<Self> {
        let get = |name: &str| -> TransferResult<Vec<u8>> {
            let b = read(dir, name, 96 << 20)?;
            if let Some(h) = files {
                if h.get(name) != Some(&digest(&b)) {
                    return Err("source changed");
                }
            }
            Ok(b)
        };
        let native: NativeItems = json(&get("native-assets.json")?)?;
        if native.run != run {
            return Err("wrong source run");
        }
        Ok(Self {
            dir: dir.to_owned(),
            run,
            skills: json(&get("skills.json")?)?,
            experts: json(&get("experts.json")?)?,
            connectors: native.connectors,
            preferences: json(&get("preferences.json")?)?,
        })
    }
    fn operation(&self, action: &str, id: &str) -> Uuid {
        let mut h = Sha256::new();
        h.update(self.run.as_bytes());
        h.update(action);
        h.update([0]);
        h.update(id);
        let mut b: [u8; 16] = h.finalize()[..16].try_into().expect("SHA-256 prefix");
        b[6] = (b[6] & 15) | 0x80;
        b[8] = (b[8] & 63) | 0x80;
        Uuid::from_bytes(b)
    }
    fn retain(&self, journal: &Path, kind: &str, id: &str, already: bool) -> TransferResult<bool> {
        let name = self.operation(kind, id).to_string();
        once(
            journal,
            &name,
            &serde_json::to_vec(&Intent {
                keep_existing: already,
            })
            .map_err(|_| "intent")?,
        )?;
        Ok(json::<Intent>(&read(journal, &name, 512)?)?.keep_existing)
    }
    async fn completion(host: &HostBridge, mut op: Operation) -> TransferResult<Operation> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
        while op.state == OperationState::Pending && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(150)).await;
            op = host
                .skill_market_operation(&op.operation_id, false)
                .await
                .map_err(|_| "skill operation status")?;
        }
        if op.state != OperationState::Complete {
            return Err("skill operation incomplete");
        }
        Ok(op)
    }
    pub(crate) async fn resources(
        &self,
        host: &HostBridge,
        journal: &Path,
    ) -> TransferResult<Resources> {
        let mut result = Resources {
            skills: 0,
            enabled: 0,
            experts: 0,
            mapping: BTreeMap::new(),
        };
        let mut catalog = host
            .skill_market_catalog()
            .await
            .map_err(|_| "skill catalog")?;
        for source in &self.skills {
            let initial = catalog.skills.iter().find(|s| s.id == source.id);
            let keep = self.retain(
                journal,
                "skill",
                &source.id,
                initial.is_some_and(|s| s.installation_state == InstallState::Installed),
            )?;
            let mut target = source.id.clone();
            if !keep && source.origin == "user" {
                let bytes = STANDARD
                    .decode(source.data.as_ref().ok_or("custom source")?)
                    .map_err(|_| "custom package")?;
                let sha = digest(&bytes);
                let op = self.operation("import", &source.id).to_string();
                let imported = host
                    .skill_market_import(
                        &op,
                        source.filename.as_deref().ok_or("custom filename")?,
                        &sha,
                        bytes,
                    )
                    .await
                    .map_err(|_| "custom import")?;
                target = Self::completion(host, imported).await?.skill_id;
                catalog = host
                    .skill_market_catalog()
                    .await
                    .map_err(|_| "custom inventory")?;
            }
            result.mapping.insert(source.id.clone(), target.clone());
            if !source.installed {
                continue;
            }
            for action in ["install", "enabled"] {
                let row = catalog
                    .skills
                    .iter()
                    .find(|s| s.id == target)
                    .ok_or("missing skill")?;
                if keep {
                    break;
                }
                if source.origin != "user" && row.version != source.version {
                    return Err("skill version conflict");
                }
                let kind = match action {
                    "install" if row.installation_state == InstallState::NotInstalled => {
                        MutationKind::Install
                    }
                    "install" if row.installation_state == InstallState::Installed => continue,
                    "enabled" if row.enabled != source.enabled => {
                        if source.enabled {
                            MutationKind::Enable
                        } else {
                            MutationKind::Disable
                        }
                    }
                    "enabled" => continue,
                    _ => return Err("skill source conflict"),
                };
                let mutation = Mutation {
                    operation_id: self.operation(action, &source.id).to_string(),
                    skill_id: target.clone(),
                    kind,
                    expected_epoch: row.epoch,
                };
                Self::completion(
                    host,
                    host.skill_market_mutate(&mutation)
                        .await
                        .map_err(|_| "skill mutation")?,
                )
                .await?;
                catalog = host
                    .skill_market_catalog()
                    .await
                    .map_err(|_| "skill readback")?;
            }
            let row = catalog
                .skills
                .iter()
                .find(|s| s.id == target)
                .ok_or("skill readback")?;
            if row.installation_state != InstallState::Installed
                || (!keep && row.enabled != source.enabled)
            {
                return Err("skill did not reconcile");
            }
            result.skills += 1;
            if row.enabled {
                result.enabled += 1
            }
        }
        let snapshot = host
            .list_managed_skills()
            .await
            .map_err(|_| "expert inventory")?;
        for source in &self.experts {
            let row = snapshot
                .skills
                .iter()
                .find(|e| e.id == source.id)
                .ok_or("missing expert")?;
            if row.version != source.version {
                return Err("expert version conflict");
            }
            let keep = self.retain(
                journal,
                "expert",
                &source.id,
                row.installation_status == "installed",
            )?;
            if !keep {
                let current = if row.installation_status != "installed" {
                    host.install_managed_skill(
                        &source.id,
                        self.operation("expert-install", &source.id),
                        &source.version,
                        &source.digest,
                        &snapshot.catalog_revision,
                    )
                    .await
                    .map_err(|_| "expert install")?
                } else {
                    row.clone()
                };
                if current.enabled != source.enabled {
                    host.set_managed_skill_enabled(
                        &source.id,
                        self.operation("expert-enable", &source.id),
                        source.enabled,
                    )
                    .await
                    .map_err(|_| "expert state")?;
                }
            }
            result.experts += 1;
        }
        let installed = host
            .list_managed_skills()
            .await
            .map_err(|_| "expert readback")?;
        if !self.experts.iter().all(|e| {
            installed.skills.iter().any(|v| {
                v.id == e.id && v.version == e.version && v.installation_status == "installed"
            })
        }) {
            return Err("expert resources did not reconcile");
        }
        Ok(result)
    }
}

#[derive(Deserialize)]
struct ActiveBatch {
    run: Uuid,
    manifest: String,
}

pub(crate) fn preparing_receiver(ws: personal::Workspace) -> Result<bool, NativeAuthError> {
    let Some(run) = std::env::var_os("YIJIE_ACCOUNT_CUTOVER_RUN") else {
        return Ok(false);
    };
    let run = run
        .to_str()
        .and_then(|v| Uuid::parse_str(v).ok())
        .ok_or(NativeAuthError::InvalidConfiguration)?;
    let home = PathBuf::from(
        std::env::var_os("YIJIE_PERSONAL_HOME").ok_or(NativeAuthError::InvalidConfiguration)?,
    );
    if !home
        .join("active-account-cutover.json")
        .try_exists()
        .map_err(|_| NativeAuthError::InvalidConfiguration)?
    {
        return Ok(false); // Isolated preview before approval.
    }
    let batch: ActiveBatch = json(
        &read(&home, "active-account-cutover.json", 8192)
            .map_err(|_| NativeAuthError::InvalidConfiguration)?,
    )
    .map_err(|_| NativeAuthError::InvalidConfiguration)?;
    if batch.run != run {
        return Err(NativeAuthError::InvalidConfiguration);
    }
    receiver_state(&home.join("migrations").join(run.to_string()), &batch, ws)
}

fn receiver_state(
    dir: &Path,
    batch: &ActiveBatch,
    ws: personal::Workspace,
) -> Result<bool, NativeAuthError> {
    let invalid = NativeAuthError::InvalidConfiguration;
    let approved: Stage =
        json(&read(dir, "owner-approval.json", 8192).map_err(|_| invalid)?).map_err(|_| invalid)?;
    if approved.run != batch.run || approved.manifest != batch.manifest {
        return Err(invalid);
    }
    if approved.user != ws.user_id || approved.tenant != ws.tenant_id {
        return Ok(false);
    }
    if !dir.join("staged.json").try_exists().map_err(|_| invalid)?
        || !dir
            .join("source-retired.json")
            .try_exists()
            .map_err(|_| invalid)?
    {
        return Err(NativeAuthError::HandoverPending);
    }
    let staged: Stage =
        json(&read(dir, "staged.json", 8192).map_err(|_| invalid)?).map_err(|_| invalid)?;
    let retired: serde_json::Value =
        json(&read(dir, "source-retired.json", 8192).map_err(|_| invalid)?).map_err(|_| invalid)?;
    if staged != approved || retired["run"] != batch.run.to_string() || retired["retired"] != true {
        return Err(invalid);
    }
    if !dir
        .join("published.json")
        .try_exists()
        .map_err(|_| invalid)?
    {
        return Ok(true);
    }
    let published: serde_json::Value =
        json(&read(dir, "published.json", 8192).map_err(|_| invalid)?).map_err(|_| invalid)?;
    if published["run"] != batch.run.to_string() || published["manifest"] != batch.manifest {
        return Err(invalid);
    }
    Ok(false)
}

// Called only by the signed Native login flow after real OAuth verification.
pub(crate) async fn apply(
    auth: &NativeAuthRuntime,
    chat: &ChatRuntime,
    ws: personal::Workspace,
) -> Result<(), NativeAuthError> {
    let Some(run) = std::env::var_os("YIJIE_ACCOUNT_CUTOVER_RUN") else {
        return Ok(());
    };
    let denied = NativeAuthError::InvalidConfiguration;
    let run = Uuid::parse_str(run.to_str().ok_or(denied)?)
        .map_err(|_| NativeAuthError::InvalidConfiguration)?;
    let home =
        std::env::var_os("YIJIE_PERSONAL_HOME").ok_or(NativeAuthError::InvalidConfiguration)?;
    let dir = PathBuf::from(home).join("migrations").join(run.to_string());
    if !dir
        .join("staged.json")
        .try_exists()
        .map_err(|_| NativeAuthError::InvalidConfiguration)?
    {
        return Ok(());
    }
    let stage: Stage =
        json(&read(&dir, "staged.json", 8192).map_err(|_| NativeAuthError::InvalidConfiguration)?)
            .map_err(|_| NativeAuthError::InvalidConfiguration)?;
    if stage.run != run || stage.user != ws.user_id || stage.tenant != ws.tenant_id {
        return Ok(());
    }
    let binding: Binding =
        json(&read(&dir, "binding.json", 8192).map_err(|_| NativeAuthError::InvalidConfiguration)?)
            .map_err(|_| NativeAuthError::InvalidConfiguration)?;
    if binding.run != run
        || binding.user != ws.user_id
        || binding.tenant != ws.tenant_id
        || !chat.matches_personal(ws)
        || auth.personal_current().await? != ws
    {
        return Err(NativeAuthError::InvalidTenant);
    }
    if dir.join("published.json").is_file() {
        return Ok(());
    }
    chat.require_personal_product_access(&["plugin.manage", "connector.manage"])
        .await
        .map_err(|_| NativeAuthError::InvalidTenant)?;
    let package = Package::load(&dir, run, Some(&stage.files))
        .map_err(|_| NativeAuthError::InvalidConfiguration)?;
    chat.start_personal_sidecar(ws)
        .await
        .map_err(|_| NativeAuthError::TransportFailed)?;
    let host = chat
        .local_host_bridge()
        .await
        .map_err(|_| NativeAuthError::TransportFailed)?;
    let resources = package.resources(&host, &dir).await.map_err(|reason| {
        eprintln!("Account transfer pending: {reason}");
        NativeAuthError::TransportFailed
    })?;
    let connectors = chat
        .import_account_connectors(ws, package.connectors.clone())
        .await
        .map_err(|_| NativeAuthError::TransportFailed)?;
    if auth.personal_current().await? != ws {
        return Err(NativeAuthError::SignedOut);
    }
    let receipt = serde_json::json!({"run":run,"user":ws.user_id,"tenant":ws.tenant_id,"manifest":stage.manifest,"skills":resources.skills,"enabled":resources.enabled,"experts":resources.experts,"skill_mapping":resources.mapping,"connectors":connectors});
    once(
        &package.dir,
        "resources-ready.json",
        &serde_json::to_vec(&receipt).map_err(|_| NativeAuthError::ResponseRejected)?,
    )
    .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
    if read(&package.dir, "resources-ready.json", 1 << 20)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .as_ref()
        != Some(&receipt)
    {
        return Err(NativeAuthError::ResponseRejected);
    }
    Ok(())
}

async fn active_plan(
    auth: &NativeAuthRuntime,
) -> Result<Option<(PathBuf, Stage)>, NativeAuthError> {
    let Some(value) = std::env::var_os("YIJIE_ACCOUNT_CUTOVER_RUN") else {
        return Ok(None);
    };
    let run = Uuid::parse_str(
        value
            .to_str()
            .ok_or(NativeAuthError::InvalidConfiguration)?,
    )
    .map_err(|_| NativeAuthError::InvalidConfiguration)?;
    let home =
        std::env::var_os("YIJIE_PERSONAL_HOME").ok_or(NativeAuthError::InvalidConfiguration)?;
    let dir = PathBuf::from(home).join("migrations").join(run.to_string());
    if !dir
        .join("staged.json")
        .try_exists()
        .map_err(|_| NativeAuthError::InvalidConfiguration)?
    {
        return Ok(None);
    }
    let stage: Stage =
        json(&read(&dir, "staged.json", 8192).map_err(|_| NativeAuthError::InvalidConfiguration)?)
            .map_err(|_| NativeAuthError::InvalidConfiguration)?;
    let ws = auth.personal_current().await?;
    if stage.run != run {
        return Err(NativeAuthError::InvalidConfiguration);
    }
    if stage.user != ws.user_id || stage.tenant != ws.tenant_id {
        return Ok(None);
    }
    Ok(Some((dir, stage)))
}
#[tauri::command]
pub(crate) async fn personal_migration_preferences(
    auth: tauri::State<'_, NativeAuthRuntime>,
) -> Result<Option<BTreeMap<String, String>>, crate::native_auth::CommandError> {
    let Some((dir, stage)) = active_plan(&auth).await? else {
        return Ok(None);
    };
    let package = Package::load(&dir, stage.run, Some(&stage.files))
        .map_err(|_| NativeAuthError::InvalidConfiguration)?;
    Ok(Some(package.preferences))
}
#[tauri::command]
pub(crate) async fn personal_finish_migration(
    auth: tauri::State<'_, NativeAuthRuntime>,
) -> Result<(), crate::native_auth::CommandError> {
    let Some((dir, stage)) = active_plan(&auth).await? else {
        return Ok(());
    };
    let ready = read(&dir, "resources-ready.json", 1 << 20)
        .map_err(|_| NativeAuthError::ResponseRejected)?;
    once(&dir, "native-ready.json", &ready)
        .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(150);
    while tokio::time::Instant::now() < deadline {
        if let Ok(bytes) = read(&dir, "published.json", 8192) {
            let result: serde_json::Value =
                json(&bytes).map_err(|_| NativeAuthError::ResponseRejected)?;
            let ws = auth.personal_current().await?;
            if result["run"] == stage.run.to_string()
                && result["manifest"] == stage.manifest
                && ws.user_id == stage.user
                && ws.tenant_id == stage.tenant
            {
                return Ok(());
            }
            return Err(NativeAuthError::ResponseRejected.into());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err(NativeAuthError::TransportFailed.into())
}

fn preview_dir() -> Result<Option<(Uuid, PathBuf)>, NativeAuthError> {
    let Some(id) = std::env::var_os("YIJIE_ACCOUNT_PREVIEW_RUN") else {
        return Ok(None);
    };
    let id = Uuid::parse_str(id.to_str().ok_or(NativeAuthError::InvalidConfiguration)?)
        .map_err(|_| NativeAuthError::InvalidConfiguration)?;
    let home = PathBuf::from(
        std::env::var_os("YIJIE_PERSONAL_HOME").ok_or(NativeAuthError::InvalidConfiguration)?,
    );
    Ok(Some((id, home.join("migrations").join(id.to_string()))))
}
#[tauri::command]
pub(crate) async fn personal_read_transfer_preview(
    auth: tauri::State<'_, NativeAuthRuntime>,
) -> Result<Option<serde_json::Value>, crate::native_auth::CommandError> {
    let Some((run, dir)) = preview_dir()? else {
        return Ok(None);
    };
    let ws = auth.personal_current().await?;
    let binding: Binding =
        json(&read(&dir, "binding.json", 8192).map_err(|_| NativeAuthError::InvalidConfiguration)?)
            .map_err(|_| NativeAuthError::InvalidConfiguration)?;
    if binding.user != ws.user_id || binding.tenant != ws.tenant_id {
        return Err(NativeAuthError::InvalidTenant.into());
    }
    if dir.join("published.json").is_file() {
        return Ok(None);
    }
    let v = auth.account_migration_preview().await?;
    if v["run"] != run.to_string() || v["head"] != "migration_transfer" || v["released"] != true {
        return Err(NativeAuthError::ResponseRejected.into());
    }
    Ok(Some(v))
}
#[tauri::command]
pub(crate) async fn personal_acknowledge_transfer_preview(
    auth: tauri::State<'_, NativeAuthRuntime>,
    run: Uuid,
    displayed: i64,
) -> Result<(), crate::native_auth::CommandError> {
    let (actual, dir) = preview_dir()?.ok_or(NativeAuthError::InvalidConfiguration)?;
    let ws = auth.personal_current().await?;
    let v: serde_json::Value = json(
        &read(&dir, "signed-preview-api.json", 8192)
            .map_err(|_| NativeAuthError::ResponseRejected)?,
    )
    .map_err(|_| NativeAuthError::ResponseRejected)?;
    if actual != run || v["run"] != run.to_string() || v["published"] != displayed {
        return Err(NativeAuthError::ResponseRejected.into());
    }
    let stamp = serde_json::json!({"run":run,"user":ws.user_id,"tenant":ws.tenant_id,"pid":std::process::id(),"displayed":displayed,"maintenance":true});
    once(
        &dir,
        "signed-preview-ui.json",
        &serde_json::to_vec(&stamp).map_err(|_| NativeAuthError::ResponseRejected)?,
    )
    .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
    Ok(())
}
#[tauri::command]
pub(crate) async fn personal_transfer_decision(
    auth: tauri::State<'_, NativeAuthRuntime>,
) -> Result<&'static str, crate::native_auth::CommandError> {
    let Some((_, dir)) = preview_dir()? else {
        return Ok("continue");
    };
    let _ = auth.personal_current().await?;
    if dir.join("source-retired.json").is_file() && dir.join("staged.json").is_file() {
        return Ok("apply");
    }
    if dir.join("deferred.json").is_file() {
        return Ok("continue");
    }
    Ok("waiting")
}
#[tauri::command]
pub(crate) async fn personal_apply_approved_migration(
    chat: crate::workspace_state::WorkspaceState<'_, ChatRuntime>,
    auth: tauri::State<'_, NativeAuthRuntime>,
) -> Result<(), crate::native_auth::CommandError> {
    let ws = auth.personal_current().await?;
    apply(&auth, &chat, ws).await?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn personal_resume_workspace_tasks(
    app: tauri::AppHandle,
    auth: tauri::State<'_, NativeAuthRuntime>,
) -> Result<(), crate::native_auth::CommandError> {
    use tauri::Manager;
    if preview_dir()?.is_some() || std::env::var_os("YIJIE_ACCOUNT_CUTOVER_RUN").is_some() {
        let current = auth.personal_current().await?;
        if preparing_receiver(current)? {
            return Err(NativeAuthError::HandoverPending.into());
        }
        let chat = crate::workspace_state::WorkspaceState::<ChatRuntime>::get(&app)
            .ok_or(NativeAuthError::SignedOut)?;
        if !chat.matches_personal(current) {
            return Err(NativeAuthError::InvalidTenant.into());
        }
        app.state::<crate::chat::ChatIpcRuntime>()
            .start_scheduled_background(app.clone(), &chat)
            .await
            .map_err(|_| NativeAuthError::TransportFailed)?;
    }
    Ok(())
}

#[cfg(test)]
mod handover_tests {
    use super::*;
    #[test]
    fn account_handover_blocks_only_its_recipient_until_retired() {
        let dir = std::env::temp_dir().join(format!("yijie-handover-{}", Uuid::now_v7()));
        std::fs::create_dir(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let run = Uuid::now_v7();
        let owner = personal::Workspace {
            user_id: Uuid::now_v7(),
            tenant_id: Uuid::now_v7(),
        };
        let other = personal::Workspace {
            user_id: Uuid::now_v7(),
            tenant_id: Uuid::now_v7(),
        };
        let batch = ActiveBatch {
            run,
            manifest: "0".repeat(64),
        };
        let stamp = serde_json::json!({"run":run,"user":owner.user_id,"tenant":owner.tenant_id,"manifest":"0".repeat(64),"files":{}});
        once(
            &dir,
            "owner-approval.json",
            &serde_json::to_vec(&stamp).unwrap(),
        )
        .unwrap();
        assert_eq!(
            receiver_state(&dir, &batch, owner),
            Err(NativeAuthError::HandoverPending)
        );
        assert_eq!(receiver_state(&dir, &batch, other), Ok(false));
        once(&dir, "staged.json", &serde_json::to_vec(&stamp).unwrap()).unwrap();
        assert_eq!(
            receiver_state(&dir, &batch, owner),
            Err(NativeAuthError::HandoverPending)
        );
        once(
            &dir,
            "source-retired.json",
            &serde_json::to_vec(&serde_json::json!({"run":run,"retired":true})).unwrap(),
        )
        .unwrap();
        assert_eq!(receiver_state(&dir, &batch, owner), Ok(true));
        once(
            &dir,
            "published.json",
            &serde_json::to_vec(&serde_json::json!({"run":run,"manifest":batch.manifest})).unwrap(),
        )
        .unwrap();
        assert_eq!(receiver_state(&dir, &batch, owner), Ok(false));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
