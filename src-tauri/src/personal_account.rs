use crate::chat::{ChatIpcRuntime, ChatRuntime};
use crate::native_auth::{personal, CommandError, NativeAuthError, NativeAuthRuntime};
use crate::workspace_state::{PersonalRuntimes, WorkspaceRuntimes, WorkspaceState};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};
use uuid::Uuid;

pub(crate) fn ledger_rehearsal_run() -> Option<Uuid> {
    if !personal::requested()
        || std::env::var("YIJIE_PERSONAL_QUALIFICATION").as_deref() != Ok("true")
        || std::env::var("YIJIE_ACCOUNT_LEDGER_REHEARSAL").as_deref() != Ok("true")
    {
        return None;
    }
    Uuid::parse_str(&std::env::var("YIJIE_PERSONAL_RUN").ok()?)
        .ok()
        .filter(|id| !id.is_nil())
}
#[derive(Default)]
struct RehearsalWorkspaces(std::sync::Mutex<Vec<personal::Workspace>>);

fn directory(app: &AppHandle) -> Result<PathBuf, CommandError> {
    if !personal::requested() || app.config().identifier != "ai.yijie.feat178.desktop" {
        return Err(NativeAuthError::Disabled.into());
    }
    if ledger_rehearsal_run().is_some() {
        let (_, dir) = qualification_directory(app)?;
        return Ok(dir.join("native"));
    }
    app.path()
        .app_data_dir()
        .map_err(|_| NativeAuthError::InvalidConfiguration.into())
}

fn logout_marker_name() -> &'static str {
    if personal::daily_session() {
        "logout-pending"
    } else {
        "verification-logout-pending"
    }
}

fn persist_logout_marker(
    folder: &std::path::Path,
    marker: &std::path::Path,
) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::create_dir_all(folder)?;
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .custom_flags(libc::O_NOFOLLOW)
        .write(true)
        .mode(0o600)
        .open(marker)?
        .sync_all()
}

#[cfg(test)]
#[test]
fn personal_logout_marker_is_repeatable_and_contains_no_account_data() {
    let folder = std::env::temp_dir().join(format!("yijie-logout-{}", Uuid::now_v7()));
    let marker = folder.join("logout-pending");
    persist_logout_marker(&folder, &marker).unwrap();
    persist_logout_marker(&folder, &marker).unwrap();
    assert_eq!(std::fs::metadata(&marker).unwrap().len(), 0);
    std::fs::remove_file(marker).unwrap();
    std::fs::remove_dir(folder).unwrap();
}

#[tauri::command]
pub(crate) async fn personal_restore_session(
    webview: tauri::Webview,
    auth: State<'_, NativeAuthRuntime>,
) -> Result<Option<personal::VerifiedSession>, CommandError> {
    if webview.label() != "main" {
        return Err(NativeAuthError::Disabled.into());
    }
    let marker = directory(webview.app_handle())?.join(logout_marker_name());
    auth.restore_personal_session(&marker)
        .await
        .map_err(Into::into)
}

#[tauri::command]
pub(crate) async fn personal_login(
    app: AppHandle,
    webview: tauri::Webview,
    auth: State<'_, NativeAuthRuntime>,
    on_link_ready: Option<tauri::ipc::JavaScriptChannelId>,
    include_nickname: Option<bool>,
) -> Result<Option<String>, CommandError> {
    if webview.label() != "main" {
        return Err(NativeAuthError::Disabled.into());
    }
    let marker = directory(&app)?.join(logout_marker_name());
    let channel = on_link_ready.map(|id| id.channel_on(webview));
    let nickname = auth.personal_login(&marker, |epoch| {
        channel.is_some_and(|c| c.send(epoch).is_ok())
    })
    .await?;
    Ok(nickname.filter(|_| include_nickname == Some(true)))
}

#[tauri::command]
pub(crate) fn personal_copy_login_link(
    webview: tauri::Webview,
    attempt: u64,
) -> Result<(), CommandError> {
    if webview.label() != "main" {
        return Err(NativeAuthError::Disabled.into());
    }
    directory(webview.app_handle())?;
    #[cfg(target_os = "macos")]
    return personal::with_login_link(attempt, |url| {
        write_login_link(&objc2_app_kit::NSPasteboard::generalPasteboard(), url)
    }).map_err(Into::into);
    #[cfg(not(target_os = "macos"))]
    Err(NativeAuthError::Disabled.into())
}

#[cfg(target_os = "macos")]
fn write_login_link(
    board: &objc2_app_kit::NSPasteboard,
    url: &url::Url,
) -> Result<(), NativeAuthError> {
    use objc2_app_kit::NSPasteboardTypeString;
    use objc2_foundation::NSString;
    let text = NSString::from_str(url.as_str());
    board.clearContents();
    if board.setString_forType(&text, unsafe { NSPasteboardTypeString }) {
        Ok(())
    } else {
        Err(NativeAuthError::TransportFailed)
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn login_guide_pasteboard_round_trip() {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    let board = NSPasteboard::pasteboardWithUniqueName();
    let url = url::Url::parse("https://localhost/login?test=manual").unwrap();
    write_login_link(&board, &url).unwrap();
    let text = board.stringForType(unsafe { NSPasteboardTypeString }).unwrap();
    assert_eq!(text.to_string(), url.as_str());
    board.clearContents();
}
#[tauri::command]
pub(crate) async fn personal_cancel_login(
    auth: State<'_, NativeAuthRuntime>,
) -> Result<(), CommandError> {
    auth.personal_cancel().await.map_err(Into::into)
}
#[tauri::command]
pub(crate) async fn personal_open_workspace(
    app: AppHandle,
    auth: State<'_, NativeAuthRuntime>,
    exit: State<'_, crate::chat::exit_owner::ExitOwner>,
    selected: Option<Uuid>,
) -> Result<personal::Workspace, CommandError> {
    let folder = directory(&app)?;
    let _opening = exit.personal_workspace_guard().await?;
    let ws = auth.personal_workspace(selected).await?;
    let receiving = crate::personal_migration::preparing_receiver(ws)?;
    if ledger_rehearsal_run().is_some() {
        app.manage(RehearsalWorkspaces::default());
        let visited = app.state::<RehearsalWorkspaces>();
        let mut accounts = visited
            .0
            .lock()
            .map_err(|_| NativeAuthError::InvalidConfiguration)?;
        if !accounts.contains(&ws) {
            accounts.push(ws);
        }
    }
    tokio::task::spawn_blocking(move || personal::bind_host(ws))
        .await
        .map_err(|_| NativeAuthError::InvalidConfiguration)??;
    if auth.personal_current().await? != ws {
        return Err(NativeAuthError::SignedOut.into());
    }
    let new_workspace = WorkspaceState::<ChatRuntime>::get(&app).is_none();
    if new_workspace {
        let account_dir = crate::chat::personal_sends::account_directory(&folder, ws)
            .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
        let skills = if crate::chat::experts::personal_enabled()
            && !personal_qualification_enabled(app.clone())
        {
            match app
                .path()
                .resource_dir()
                .ok()
                .and_then(|p| crate::skills::resolve_expert_skill_roots(&p, &account_dir).ok())
            {
                Some(roots) => crate::skills::SkillRuntime::from_expert_roots(roots),
                None => crate::skills::SkillRuntime::unavailable(),
            }
        } else {
            crate::skills::SkillRuntime::disabled()
        };
        let chat = ChatRuntime::from_personal(&folder, ws, auth.inner().clone(), skills.roots())
            .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
        let lifecycle = chat.lifecycle.clone();
        app.run_on_main_thread(move || crate::chat::platform_lifecycle::install(lifecycle))
            .map_err(|_| NativeAuthError::InvalidConfiguration)?;
        *app.state::<PersonalRuntimes>().write().await = Some(WorkspaceRuntimes { chat, skills });
    }
    let runtime = WorkspaceState::<ChatRuntime>::get(&app).ok_or(NativeAuthError::SignedOut)?;
    if !runtime.matches_personal(ws) {
        return Err(NativeAuthError::InvalidTenant.into());
    }
    if new_workspace && !personal_qualification_enabled(app.clone()) {
        if let Err(error) = runtime.start_personal_sidecar(ws).await {
            eprintln!("Account Host startup unavailable: {}", error.code());
        } else if !receiving && std::env::var_os("YIJIE_ACCOUNT_PREVIEW_RUN").is_none() {
            if let Err(error) = app
                .state::<ChatIpcRuntime>()
                .start_scheduled_background(app.clone(), &runtime)
                .await
            {
                eprintln!("Account schedule startup unavailable: {}", error.code());
            }
        }
    }
    if auth.personal_current().await? != ws {
        return Err(NativeAuthError::SignedOut.into());
    }
    if receiving {
        crate::personal_migration::apply(&auth, &runtime, ws).await?;
    }
    if !receiving && !personal_qualification_enabled(app.clone()) {
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Some(chat) = WorkspaceState::<ChatRuntime>::get(&handle) {
                let _ = chat
                    .sync_usage_labels(&handle.state::<NativeAuthRuntime>(), ws)
                    .await;
            }
        });
    }
    Ok(ws)
}
#[tauri::command]
pub(crate) async fn personal_qualify_binding(
    app: AppHandle,
    auth: State<'_, NativeAuthRuntime>,
    chat: WorkspaceState<'_, ChatRuntime>,
    rendered_posting_id: Option<Uuid>,
) -> Result<Option<&'static str>, CommandError> {
    directory(&app)?;
    let (run, receipt_dir) = qualification_directory(&app)?;
    let page = app
        .get_webview_window("main")
        .ok_or(NativeAuthError::InvalidConfiguration)?;
    if page
        .url()
        .map_err(|_| NativeAuthError::ResponseRejected)?
        .path()
        != "/chat"
    {
        return Err(NativeAuthError::ResponseRejected.into());
    }
    let ws = auth.personal_current().await?;
    if let Some(posting) = rendered_posting_id {
        if ledger_rehearsal_run() != Some(run)
            || !receipt_dir.join("ledger-readback.json").is_file()
        {
            return Err(NativeAuthError::InvalidConfiguration.into());
        }
        let book = auth
            .personal_credit_history(Some("account"), None, None)
            .await?;
        let head = book["items"]
            .as_array()
            .and_then(|rows| rows.first())
            .ok_or(NativeAuthError::ResponseRejected)?;
        if head["posting_id"] != posting.to_string() || head["kind"] != "migration_transfer" {
            return Err(NativeAuthError::ResponseRejected.into());
        }
        write_qualification_receipt(
            &receipt_dir.join("ledger-rendered.json"),
            &serde_json::json!({"run":run,"visible_transfer":true}),
        )?;
        app.state::<crate::chat::exit_owner::ExitOwner>()
            .request(app.clone());
        return Ok(None);
    }
    chat.verify_personal_storage(ws)
        .await
        .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
    let balance = auth.personal_balance(None).await?;
    let opening_balance = balance["balance_hundredths"]
        .as_i64()
        .ok_or(NativeAuthError::ResponseRejected)?;
    let revision = balance["revision"]
        .as_i64()
        .ok_or(NativeAuthError::ResponseRejected)?;
    if ledger_rehearsal_run() == Some(run) {
        observe_ledger_transition(&auth, ws, run, &receipt_dir, opening_balance, revision).await?;
        return Ok(Some("ledger_ready"));
    }
    if std::env::var("YIJIE_ACCOUNT_OBSERVE_LOGIN").as_deref() == Ok("true") {
        if auth.personal_current().await? != ws {
            return Err(NativeAuthError::SignedOut.into());
        }
        // This local operator receipt stays in the protected run directory.
        // A returning account can have a later revision and a different balance.
        write_qualification_receipt(
            &receipt_dir.join("account-login.json"),
            &serde_json::json!({"run":run,"route":"/chat","user_id":ws.user_id,
                "tenant_id":ws.tenant_id,"revision":revision,"balance_hundredths":opening_balance}),
        )?;
        app.state::<crate::chat::exit_owner::ExitOwner>()
            .request(app.clone());
        return Ok(None);
    }
    if opening_balance != 3000 || revision != 1 {
        write_qualification_receipt(
            &receipt_dir.join("opening-balance.json"),
            &serde_json::json!({
                "run":run, "balance_hundredths":opening_balance, "revision":revision
            }),
        )?;
        return Err(NativeAuthError::ResponseRejected.into());
    }
    auth.qualify_personal_binding().await?;
    let receipt = serde_json::json!({"run":run,"route":"/chat","fresh_sms":true,"workspace":true,"protected_storage":true,"balance_hundredths":opening_balance,"host_bound":true,"native_turn_started":false});
    write_qualification_receipt(&receipt_dir.join("binding.json"), &receipt)?;
    Ok(None)
}

async fn wait_for_ledger_event(
    dir: &std::path::Path,
    name: &str,
    run: Uuid,
) -> Result<serde_json::Value, NativeAuthError> {
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(90);
    let path = dir.join(name);
    while std::time::Instant::now() < limit {
        if dir.join("ledger-error.json").exists() {
            return Err(NativeAuthError::ResponseRejected);
        }
        if let Ok(data) = tokio::fs::read(&path).await {
            if data.len() > 4096 {
                return Err(NativeAuthError::ResponseRejected);
            }
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&data) {
                if v["run"].as_str() != Some(run.to_string().as_str()) {
                    return Err(NativeAuthError::ResponseRejected);
                }
                return Ok(v);
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    Err(NativeAuthError::TransportFailed)
}

async fn observe_ledger_transition(
    auth: &NativeAuthRuntime,
    ws: personal::Workspace,
    run: Uuid,
    dir: &std::path::Path,
    balance: i64,
    revision: i64,
) -> Result<(), NativeAuthError> {
    let make_proof = |amount: i64, rev: i64, rows: usize| {
        serde_json::json!({"run":run,"route":"/chat","user_id":ws.user_id,
        "tenant_id":ws.tenant_id,"balance_hundredths":amount,"revision":rev,"imported_rows":rows})
    };
    let first = auth
        .personal_credit_history(Some("imported"), None, None)
        .await?;
    let items = first["items"]
        .as_array()
        .ok_or(NativeAuthError::ResponseRejected)?;
    write_qualification_receipt(
        &dir.join("ledger-initial.json"),
        &make_proof(balance, revision, items.len()),
    )?;
    wait_for_ledger_event(dir, "ledger-staged.json", run).await?;
    let staged = auth.personal_balance(None).await?;
    let page = auth
        .personal_credit_history(Some("imported"), None, None)
        .await?;
    let amount = staged["balance_hundredths"]
        .as_i64()
        .ok_or(NativeAuthError::ResponseRejected)?;
    let rev = staged["revision"]
        .as_i64()
        .ok_or(NativeAuthError::ResponseRejected)?;
    let count = page["items"]
        .as_array()
        .ok_or(NativeAuthError::ResponseRejected)?
        .len();
    write_qualification_receipt(
        &dir.join("ledger-stage-read.json"),
        &make_proof(amount, rev, count),
    )?;
    let published = wait_for_ledger_event(dir, "ledger-published.json", run).await?;
    let final_balance = auth.personal_balance(None).await?;
    let account = auth
        .personal_credit_history(Some("account"), None, None)
        .await?;
    let imported = auth
        .personal_credit_history(Some("imported"), None, None)
        .await?;
    let entries = account["items"]
        .as_array()
        .ok_or(NativeAuthError::ResponseRejected)?;
    let archived = imported["items"]
        .as_array()
        .ok_or(NativeAuthError::ResponseRejected)?;
    let head = entries.first().ok_or(NativeAuthError::ResponseRejected)?;
    let net = published["source_net"]
        .as_i64()
        .ok_or(NativeAuthError::ResponseRejected)?;
    let expected = balance
        .checked_add(net)
        .ok_or(NativeAuthError::ResponseRejected)?;
    if head["kind"] != "migration_transfer"
        || head["delta_hundredths"] != net
        || archived.is_empty()
        || final_balance["balance_hundredths"] != expected
        || final_balance["revision"] != published["published_revision"]
        || auth.personal_current().await? != ws
    {
        return Err(NativeAuthError::ResponseRejected);
    }
    write_qualification_receipt(
        &dir.join("ledger-readback.json"),
        &serde_json::json!({"run":run,"route":"/chat","balance_hundredths":expected,
        "revision":final_balance["revision"],"imported_first_page":archived.len(),"latest_posting":"migration_transfer"}),
    )?;
    Ok(())
}

pub(crate) fn release_rehearsal_keys(app: &AppHandle) {
    let Some(run) = ledger_rehearsal_run() else {
        return;
    };
    let Ok((_, dir)) = qualification_directory(app) else {
        return;
    };
    if let Some(visited) = app.try_state::<RehearsalWorkspaces>() {
        let Ok(accounts) = visited.0.lock() else {
            return;
        };
        for ws in accounts.iter() {
            if crate::chat::release_rehearsal_keys(*ws).is_err() {
                return;
            }
        }
    }
    let _ = write_qualification_receipt(
        &dir.join("ledger-keys-released.json"),
        &serde_json::json!({"run":run,"released":true}),
    );
}

fn qualification_directory(app: &AppHandle) -> Result<(Uuid, PathBuf), NativeAuthError> {
    if app.config().identifier != "ai.yijie.feat178.desktop"
        || !personal::requested()
        || std::env::var("YIJIE_PERSONAL_QUALIFICATION").as_deref() != Ok("true")
    {
        return Err(NativeAuthError::InvalidConfiguration);
    }
    let run = std::env::var("YIJIE_PERSONAL_RUN")
        .ok()
        .and_then(|v| Uuid::parse_str(&v).ok())
        .ok_or(NativeAuthError::InvalidConfiguration)?;
    let home =
        std::env::var_os("YIJIE_PERSONAL_HOME").ok_or(NativeAuthError::InvalidConfiguration)?;
    Ok((
        run,
        PathBuf::from(home)
            .join("qualification")
            .join(run.to_string()),
    ))
}

fn write_qualification_receipt(
    target: &std::path::Path,
    value: &serde_json::Value,
) -> Result<(), NativeAuthError> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(target)
        .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
    f.write_all(value.to_string().as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
    Ok(())
}

/// Only the dedicated qualification launch has a deadline. Use the same
/// orderly shutdown as the user's Quit action, including Host cleanup.
pub(crate) fn start_qualification_deadline(app: &AppHandle) -> Result<(), std::io::Error> {
    if std::env::var("YIJIE_PERSONAL_QUALIFICATION").as_deref() != Ok("true") {
        return Ok(());
    }
    let (run, dir) = qualification_directory(app).map_err(std::io::Error::other)?;
    let seconds: u64 = std::env::var("YIJIE_PERSONAL_QUALIFY_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|s| (1..=3600).contains(s))
        .ok_or_else(|| std::io::Error::other("invalid qualification deadline"))?;
    let started = serde_json::json!({"run":run,"seconds":seconds});
    write_qualification_receipt(&dir.join("started.json"), &started)
        .map_err(std::io::Error::other)?;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(seconds)).await;
        if write_qualification_receipt(&dir.join("timeout.json"), &started).is_err() {
            eprintln!("Qualification deadline receipt unavailable");
        }
        app.state::<crate::chat::exit_owner::ExitOwner>()
            .request(app.clone());
    });
    Ok(())
}
#[tauri::command]
pub(crate) fn personal_qualification_enabled(app: AppHandle) -> bool {
    directory(&app).is_ok()
        && std::env::var("YIJIE_PERSONAL_QUALIFICATION").as_deref() == Ok("true")
}
#[tauri::command]
pub(crate) async fn personal_claim_credits(
    app: AppHandle,
    webview: tauri::Webview,
    auth: State<'_, NativeAuthRuntime>,
    workspace: personal::Workspace,
    operation_id: Uuid,
    expected_revision: i64,
) -> Result<serde_json::Value, CommandError> {
    directory(&app)?;
    if webview.label() != "main" {
        return Err(NativeAuthError::Disabled.into());
    }
    auth.claim_credits(workspace, operation_id, expected_revision).await.map_err(Into::into)
}
#[tauri::command]
pub(crate) async fn personal_read_credit_overview(
    app: AppHandle,
    auth: State<'_, NativeAuthRuntime>,
) -> Result<serde_json::Value, CommandError> {
    directory(&app)?;
    auth.credit_overview().await.map_err(Into::into)
}
#[tauri::command]
pub(crate) async fn personal_read_credit_history(
    app: AppHandle,
    auth: State<'_, NativeAuthRuntime>,
    book: Option<String>,
    posting_id: Option<Uuid>,
    cursor: Option<String>,
    usage: Option<personal::UsageQuery>,
) -> Result<serde_json::Value, CommandError> {
    directory(&app)?;
    if let Some(query) = usage {
        if book.is_some() || posting_id.is_some() || cursor.is_some() {
            return Err(NativeAuthError::InvalidConfiguration.into());
        }
        if query.starts_snapshot() {
            let ws = auth.personal_current().await?;
            if let Some(chat) = WorkspaceState::<ChatRuntime>::get(&app) {
                let _ = chat.sync_usage_labels(&auth, ws).await;
            }
            if auth.personal_current().await? != ws {
                return Err(NativeAuthError::SignedOut.into());
            }
        }
        return auth.credit_usage(&query).await.map_err(Into::into);
    }
    auth.personal_credit_history(book.as_deref(), posting_id, cursor.as_deref())
        .await
        .map_err(Into::into)
}
#[tauri::command]
pub(crate) async fn personal_read_balance(
    app: AppHandle,
    auth: State<'_, NativeAuthRuntime>,
    context_id: Option<Uuid>,
    session_id: Option<Uuid>,
    turn_id: Option<Uuid>,
) -> Result<serde_json::Value, CommandError> {
    let send = match (session_id, turn_id) {
        (None, None) => None,
        (Some(s), Some(t)) => {
            let workspace = auth.personal_current().await?;
            let chat = WorkspaceState::<ChatRuntime>::get(&app)
                .ok_or(NativeAuthError::SignedOut)?;
            if !chat.matches_personal(workspace) {
                return Err(NativeAuthError::InvalidTenant.into());
            }
            let context = context_id.ok_or(NativeAuthError::InvalidConfiguration)?;
            Some(
                chat.personal_turn_for_read(context, s, t)
                    .await
                    .map_err(|_| NativeAuthError::ResponseRejected)?,
            )
        }
        _ => return Err(NativeAuthError::InvalidConfiguration.into()),
    };
    auth.personal_balance(send).await.map_err(Into::into)
}
#[tauri::command]
pub(crate) async fn personal_logout(
    app: AppHandle,
    auth: State<'_, NativeAuthRuntime>,
    exit: State<'_, crate::chat::exit_owner::ExitOwner>,
) -> Result<(), CommandError> {
    let folder = directory(&app)?;
    let marker_path = folder.join(logout_marker_name());
    let _workspace = auth
        .logout_personal_workspace(
            &marker_path,
            || persist_logout_marker(&folder, &marker_path),
            stop_personal_workspace(&app, &exit),
        )
        .await?;
    Ok(())
}

async fn stop_personal_workspace<'a>(
    app: &AppHandle,
    exit: &'a crate::chat::exit_owner::ExitOwner,
) -> Result<tokio::sync::MutexGuard<'a, ()>, NativeAuthError> {
    let workspace = exit.personal_workspace_guard().await?;
    if let Some(chat) = WorkspaceState::<ChatRuntime>::get(app) {
        chat.lifecycle
            .transition(crate::chat::lifecycle::Phase::Stopping);
        if let Ok(authority) = chat.authorization_manager() {
            let _ = authority.invalidate_all();
        }
    }
    let ipc = app.state::<ChatIpcRuntime>();
    ipc.invalidate_pending_bindings();
    ipc.invalidate_all();
    let slot = app.state::<PersonalRuntimes>();
    let mut runtimes = slot.write().await;
    #[cfg(target_os = "macos")]
    {
        let handle = app.clone();
        let (done, closed) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            crate::chat::platform_lifecycle::uninstall();
            crate::chat::document_preview_native::close_workspace_preview();
            let _ = done.send(crate::chat::artifact_media::close_workspace_previews(
                &handle,
            ));
        })
        .map_err(|_| NativeAuthError::TransportFailed)?;
        closed
            .await
            .map_err(|_| NativeAuthError::TransportFailed)?
            .map_err(|_| NativeAuthError::TransportFailed)?;
    }
    ipc.finish_personal_logout()
        .await
        .map_err(|_| NativeAuthError::TransportFailed)?;
    app.state::<crate::chat::schedules::ipc::ScheduleIpcRuntime>()
        .clear();
    app.state::<crate::chat::ipc::web_sources::WebSourceRuntime>()
        .clear()
        .await;
    crate::chat::personal_sends::clear_foreground_refusals();
    app.state::<crate::ArtifactFileNativeRuntime>()
        .invalidate_all();
    app.state::<crate::ArtifactNativeRuntime>().invalidate_all();
    app.state::<crate::ArtifactReportNativeRuntime>()
        .invalidate_all();
    app.state::<crate::ArtifactVideoNativeRuntime>()
        .invalidate_all();
    #[cfg(not(feature = "feat126-s10-driver"))]
    {
        app.state::<crate::skills::import_dialog::ImportDialogState>()
            .clear();
        app.state::<crate::workflows::WorkflowRuntime>()
            .invalidate_local()
            .await;
    }
    if let Some(current) = runtimes.as_ref() {
        current
            .chat
            .shutdown_for_app_exit()
            .await
            .map_err(|_| NativeAuthError::TransportFailed)?;
        current
            .chat
            .lifecycle
            .transition(crate::chat::lifecycle::Phase::Stopped);
    }
    personal::release_host()?;
    runtimes.take();
    Ok(workspace)
}
