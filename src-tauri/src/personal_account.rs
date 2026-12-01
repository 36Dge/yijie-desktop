use crate::chat::{ChatIpcRuntime, ChatRuntime};
use crate::native_auth::{personal, CommandError, NativeAuthError, NativeAuthRuntime};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};
use uuid::Uuid;

fn directory(app: &AppHandle) -> Result<PathBuf, CommandError> {
    if !personal::requested() || app.config().identifier != "ai.yijie.feat178.desktop" {
        return Err(NativeAuthError::Disabled.into());
    }
    app.path()
        .app_data_dir()
        .map_err(|_| NativeAuthError::InvalidConfiguration.into())
}

#[tauri::command]
pub(crate) async fn personal_login(
    app: AppHandle,
    auth: State<'_, NativeAuthRuntime>,
) -> Result<(), CommandError> {
    let folder = directory(&app)?;
    if folder.join("logout-pending").exists() {
        auth.finish_personal_logout().await?;
        std::fs::remove_file(folder.join("logout-pending"))
            .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
    }
    auth.personal_login().await.map_err(Into::into)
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
    selected: Option<Uuid>,
) -> Result<personal::Workspace, CommandError> {
    let folder = directory(&app)?;
    let ws = auth.personal_workspace(selected).await?;
    tokio::task::spawn_blocking(move || personal::bind_host(ws))
        .await
        .map_err(|_| NativeAuthError::InvalidConfiguration)??;
    if auth.personal_current().await? != ws {
        return Err(NativeAuthError::SignedOut.into());
    }
    if let Some(active) = app.try_state::<ChatRuntime>() {
        if !active.matches_personal(ws) {
            return Err(NativeAuthError::InvalidTenant.into());
        }
    } else {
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
        app.manage(skills);
        let roots = app.state::<crate::skills::SkillRuntime>().roots();
        let chat = ChatRuntime::from_personal(&folder, ws, auth.inner().clone(), roots)
            .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
        if app.manage(chat) {
            let lifecycle = app.state::<ChatRuntime>().lifecycle.clone();
            app.run_on_main_thread(move || crate::chat::platform_lifecycle::install(lifecycle))
                .map_err(|_| NativeAuthError::InvalidConfiguration)?;
            if !personal_qualification_enabled(app.clone()) {
                // Open only this authenticated account's Host. A failed start
                // still permits history and the existing user-initiated retry.
                let runtime = app.state::<ChatRuntime>();
                if let Err(error) = runtime.start_personal_sidecar(ws).await {
                    eprintln!("Account Host startup unavailable: {}", error.code());
                } else if let Err(error) = app
                    .state::<ChatIpcRuntime>()
                    .start_scheduled_background(app.clone(), &runtime)
                    .await
                {
                    eprintln!("Account schedule startup unavailable: {}", error.code());
                }
            }
        } else if !app.state::<ChatRuntime>().matches_personal(ws) {
            return Err(NativeAuthError::InvalidTenant.into());
        }
    }
    if auth.personal_current().await? != ws {
        return Err(NativeAuthError::SignedOut.into());
    }
    Ok(ws)
}
#[tauri::command]
pub(crate) async fn personal_qualify_binding(
    app: AppHandle,
    auth: State<'_, NativeAuthRuntime>,
) -> Result<(), CommandError> {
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
    app.state::<ChatRuntime>()
        .verify_personal_storage(ws)
        .await
        .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
    let balance = auth.personal_balance(None).await?;
    let opening_balance = balance["balance_hundredths"]
        .as_i64()
        .ok_or(NativeAuthError::ResponseRejected)?;
    let revision = balance["revision"]
        .as_i64()
        .ok_or(NativeAuthError::ResponseRejected)?;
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
        return Ok(());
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
    Ok(())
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
            let chat = app
                .try_state::<ChatRuntime>()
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
) -> Result<(), CommandError> {
    let folder = directory(&app)?;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::create_dir_all(&folder).map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
    let marker = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .custom_flags(libc::O_NOFOLLOW)
        .write(true)
        .mode(0o600)
        .open(folder.join("logout-pending"))
        .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
    marker
        .sync_all()
        .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
    auth.personal_lock().await?;
    if let Some(chat) = app.try_state::<ChatRuntime>() {
        chat.lifecycle
            .transition(crate::chat::lifecycle::Phase::Stopping);
        if let Ok(authority) = chat.authorization_manager() {
            let _ = authority.invalidate_all();
        }
    }
    app.state::<ChatIpcRuntime>().invalidate_pending_bindings();
    app.state::<ChatIpcRuntime>().invalidate_all();
    app.state::<ChatIpcRuntime>()
        .stop_coordinator()
        .await
        .map_err(|_| NativeAuthError::TransportFailed)?;
    if let Some(chat) = app.try_state::<ChatRuntime>() {
        chat.shutdown_for_app_exit()
            .await
            .map_err(|_| NativeAuthError::TransportFailed)?;
    }
    auth.finish_personal_logout().await?;
    std::fs::remove_file(folder.join("logout-pending"))
        .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
    app.state::<crate::chat::exit_owner::ExitOwner>()
        .reopen_personal_login(app.clone());
    Ok(())
}
