pub mod chat;
mod builtin_web;
mod document_application;
#[cfg(feature = "feat126-s10-driver")]
mod feat126_s10_driver;
mod feat126_secure_storage;
#[cfg(feature = "feat128-s10-runtime")]
mod feat128_s10d_runtime;
#[cfg(feature = "feat128-s7b-runtime")]
mod feat128_s7b_runtime;
mod feat164_qualification;
mod local_profile;
mod native_auth;
#[cfg(target_os = "macos")]
mod single_instance;
mod skills;
#[cfg(target_os = "macos")]
mod window_chrome;
#[cfg(not(feature = "feat126-s10-driver"))]
mod workflows;

pub use feat126_secure_storage::feat126_secure_storage_test_control;

use chat::{
    ArtifactFileNativeRuntime, ArtifactNativeRuntime, ArtifactReportNativeRuntime,
    ArtifactVideoNativeRuntime, ChatIpcRuntime, ChatRuntime,
};
use local_profile::LocalRuntimeProfile;
#[cfg(not(feature = "feat126-s10-driver"))]
use workspace_state::WorkspaceState;
use native_auth::NativeAuthRuntime;
mod personal_account;
mod workspace_state;
#[cfg(all(feature = "personal-dev-hmr", debug_assertions, target_os = "macos"))]
mod personal_dev_hmr;
mod personal_migration;
#[cfg(not(feature = "feat126-s10-driver"))]
use native_auth::{AuthStatus, CommandError, OperationResponse};
#[cfg(not(feature = "feat126-s10-driver"))]
use serde::Deserialize;
#[cfg(not(feature = "feat126-s10-driver"))]
use skills::SkillRuntime;
use tauri::Manager;
#[cfg(not(feature = "feat126-s10-driver"))]
use tauri::State;
#[cfg(not(feature = "feat126-s10-driver"))]
use zeroize::ZeroizeOnDrop;

#[cfg(not(feature = "feat126-s10-driver"))]
#[derive(Deserialize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
struct LocalWhitelistLoginRequest {
    username: String,
    password: String,
}

#[cfg(not(feature = "feat126-s10-driver"))]
#[tauri::command]
fn runtime_health() -> &'static str {
    "ok"
}

#[cfg(not(feature = "feat126-s10-driver"))]
#[tauri::command]
async fn native_auth_login(
    runtime: State<'_, NativeAuthRuntime>,
) -> Result<AuthStatus, CommandError> {
    runtime.login().await
}

#[cfg(not(feature = "feat126-s10-driver"))]
#[tauri::command]
async fn native_auth_local_whitelist_login(
    request: LocalWhitelistLoginRequest,
    runtime: State<'_, NativeAuthRuntime>,
) -> Result<AuthStatus, CommandError> {
    runtime
        .local_whitelist_login(&request.username, &request.password)
        .await
}

#[cfg(not(feature = "feat126-s10-driver"))]
#[tauri::command]
async fn native_auth_logout(
    app: tauri::AppHandle,
    runtime: State<'_, NativeAuthRuntime>,
    chat_runtime: WorkspaceState<'_, ChatRuntime>,
    chat_ipc_runtime: State<'_, ChatIpcRuntime>,
) -> Result<AuthStatus, CommandError> {
    let status = runtime.logout().await?;
    app.state::<skills::import_dialog::ImportDialogState>().clear();
    if let Ok(manager) = chat_runtime.authorization_manager() {
        let _ = manager.invalidate_all();
    }
    chat_ipc_runtime.invalidate_pending_bindings();
    chat_ipc_runtime.invalidate_all();
    app.state::<ArtifactFileNativeRuntime>().invalidate_all();
    app.state::<ArtifactNativeRuntime>().invalidate_all();
    app.state::<ArtifactReportNativeRuntime>().invalidate_all();
    app.state::<ArtifactVideoNativeRuntime>().invalidate_all();
    Ok(status)
}

#[cfg(not(feature = "feat126-s10-driver"))]
#[tauri::command]
async fn native_auth_status(
    runtime: State<'_, NativeAuthRuntime>,
) -> Result<AuthStatus, CommandError> {
    runtime.status().await
}

#[cfg(not(feature = "feat126-s10-driver"))]
#[tauri::command]
async fn list_my_tenants(
    runtime: State<'_, NativeAuthRuntime>,
) -> Result<OperationResponse, CommandError> {
    runtime.list_my_tenants().await
}

#[cfg(not(feature = "feat126-s10-driver"))]
#[tauri::command]
async fn get_my_capabilities(
    tenant_id: String,
    runtime: State<'_, NativeAuthRuntime>,
) -> Result<OperationResponse, CommandError> {
    runtime.get_my_capabilities(&tenant_id).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let context = tauri::generate_context!();
    let account = native_auth::personal::requested();
    if account != (context.config().identifier == "ai.yijie.feat178.desktop")
        || (account
            && (std::env::var("YIJIE_ENV").as_deref() != Ok("local")
                || std::env::var_os("YIJIE_LOCAL_PROFILE").is_some()
                || native_auth::personal::protect_operator_fd().is_err()))
    {
        eprintln!("Local account client configuration mismatch");
        return;
    }
    if let Err(error) = if account {
        Ok(())
    } else {
        document_application::bootstrap()
    } {
        eprintln!("Document application startup unavailable: {error}");
        return;
    }
    let isolated_migration = std::env::args().any(|arg| arg == "--feat164-migrate-isolated-k3");
    let daily_migration = std::env::args().any(|arg| arg == "--feat164-migrate-daily-k3");
    if isolated_migration || daily_migration {
        // Maintenance returns before auth, DatabaseWorker, sidecars or WebView.
        // The maintenance entry acquires the same App instance guard itself.
        #[cfg(target_os = "macos")]
        match if daily_migration {
            chat::migrate_daily_k3(&context.config().identifier)
        } else {
            chat::migrate_isolated_k3(&context.config().identifier)
        } {
            Ok(result) => println!("{result}"),
            Err(error) => {
                eprintln!("FEAT-164 explicit migration rejected: {}", error.code());
                std::process::exit(1);
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            eprintln!("FEAT-164 isolated migration is unavailable on this platform");
            std::process::exit(1);
        }
        return;
    }
    if !feat164_qualification::admitted(&context.config().identifier) {
        eprintln!("FEAT-164 deployment identity requires its matching canonical assembly");
        std::process::exit(1);
    }
    #[cfg(target_os = "macos")]
    let _single_instance =
        match single_instance::acquire(&context.config().identifier, chat::experts::enabled()) {
            Ok(guard) => guard,
            Err(single_instance::AcquireError::AlreadyRunning)
                if std::env::var("YIJIE_FEAT131_STABLE_ENTRY").as_deref() == Ok("true") =>
            {
                eprintln!("yijie desktop instance is already running");
                std::process::exit(1);
            }
            Err(single_instance::AcquireError::AlreadyRunning) => return,
            Err(
                single_instance::AcquireError::UnsafeLockFile
                | single_instance::AcquireError::Unavailable,
            ) => {
                eprintln!("yijie desktop single-instance guard unavailable");
                std::process::exit(1);
            }
        };
    #[cfg(feature = "feat126-s10-driver")]
    chat::feat126_s10_driver_unregistered_command_guard();
    let secure_storage = feat126_secure_storage::Feat126SecureStorageBootstrap::from_environment();
    let local_profile = LocalRuntimeProfile::from_environment();
    let local_profile_invalid = local_profile.is_err();
    let local_profile = local_profile.unwrap_or_default();
    #[cfg(feature = "feat126-s10-driver")]
    let driver = match feat126_s10_driver::Feat126S10DriverRuntime::from_environment(
        secure_storage.profile(),
    ) {
        Ok(driver) => driver,
        Err(failure_class) => {
            feat126_s10_driver::emit_startup_failure_from_environment(failure_class);
            std::process::exit(1);
        }
    };
    #[cfg(feature = "feat126-s10-driver")]
    driver.start_startup_watchdog();
    let native_auth = NativeAuthRuntime::from_environment_with_test_profile(
        secure_storage.profile(),
        secure_storage.is_invalid() || local_profile_invalid,
        local_profile,
    );
    let chat_native_auth = native_auth.clone();
    let chat_secure_storage = secure_storage.profile();
    let chat_secure_storage_invalid = secure_storage.is_invalid();
    #[cfg(feature = "feat128-s7b-runtime")]
    let feat128_s7b_runtime =
        feat128_s7b_runtime::Feat128S7bRuntimeHarness::from_environment(secure_storage.profile())
            .unwrap_or_else(|failure| panic!("{failure}"));
    #[cfg(feature = "feat128-s10-runtime")]
    let feat128_s10d_runtime =
        feat128_s10d_runtime::Feat128S10dRuntime::from_environment(secure_storage.profile())
            .unwrap_or_else(|failure| panic!("{failure}"));
    let builder = tauri::Builder::default();
    #[cfg(all(feature = "personal-dev-hmr", debug_assertions, target_os = "macos"))]
    let builder = match personal_dev_hmr::attach(builder, account, context.config()) {
        Ok(builder) => builder,
        Err(error) => {
            eprintln!("Account development UI unavailable: {error}");
            std::process::exit(1);
        }
    };
    let builder = builder
        .manage(native_auth)
        .manage(ChatIpcRuntime::new())
        .manage(chat::ipc::web_sources::WebSourceRuntime::default())
        .manage(chat::schedules::ipc::ScheduleIpcRuntime::default())
        .manage(chat::exit_owner::ExitOwner::default())
        .manage(ArtifactFileNativeRuntime::new())
        .manage(ArtifactNativeRuntime::new())
        .manage(ArtifactReportNativeRuntime::new())
        .manage(ArtifactVideoNativeRuntime::new());
    #[cfg(all(target_os = "macos", not(feature = "feat126-s10-driver")))]
    let builder = builder
        .menu(chat::exit_owner::menu)
        .on_menu_event(|app, event| {
            if event.id().as_ref() == chat::exit_owner::QUIT_MENU_ID {
                app.state::<chat::exit_owner::ExitOwner>()
                    .request(app.clone());
            }
        });
    #[cfg(not(feature = "feat126-s10-driver"))]
    let builder = builder
        .manage(skills::import_dialog::ImportDialogState::default())
        .on_webview_event(skills::import_dialog::on_webview_event)
        .on_page_load(|webview, payload| {
            if webview.label() == "main" && matches!(payload.event(), tauri::webview::PageLoadEvent::Started) {
                webview.state::<skills::import_dialog::ImportDialogState>().clear();
            }
        });
    #[cfg(not(feature = "feat126-s10-driver"))]
    let builder = builder.manage(workflows::WorkflowRuntime::new(
        local_profile,
        chat_native_auth.clone(),
    ));
    #[cfg(feature = "feat128-s7b-runtime")]
    let builder = builder.manage(feat128_s7b_runtime);
    #[cfg(feature = "feat128-s10-runtime")]
    let builder = builder.manage(feat128_s10d_runtime);
    let builder = builder.on_window_event(|window, event| {
        #[cfg(target_os = "macos")]
        if matches!(
            event,
            tauri::WindowEvent::Resized(_)
                | tauri::WindowEvent::ScaleFactorChanged { .. }
                | tauri::WindowEvent::Focused(true)
        ) {
            window_chrome::apply(window);
        }
        if matches!(event, tauri::WindowEvent::Destroyed) {
            #[cfg(not(feature = "feat126-s10-driver"))]
            if window.label() == "main" {
                window.state::<skills::import_dialog::ImportDialogState>().clear();
                window
                    .state::<workflows::WorkflowRuntime>()
                    .invalidate_from_window_event();
            }
            window
                .state::<ArtifactFileNativeRuntime>()
                .invalidate_webview(window.label());
            window
                .state::<ArtifactNativeRuntime>()
                .invalidate_webview(window.label());
            window
                .state::<ArtifactReportNativeRuntime>()
                .invalidate_webview(window.label());
            window
                .state::<ArtifactVideoNativeRuntime>()
                .invalidate_webview(window.label());
        }
    });
    #[cfg(not(feature = "feat126-s10-driver"))]
    let builder = builder.register_asynchronous_uri_scheme_protocol(
        "yijie-artifact-preview",
        chat::artifact_native::handle_preview_protocol,
    );
    #[cfg(not(feature = "feat126-s10-driver"))]
    let builder = builder.register_asynchronous_uri_scheme_protocol(
        "yijie-artifact-video",
        chat::artifact_video_native::handle_video_protocol,
    );
    #[cfg(feature = "feat126-s10-driver")]
    let startup_failure_driver = driver.clone();
    #[cfg(feature = "feat126-s10-driver")]
    let page_load_driver = driver.clone();
    #[cfg(feature = "feat126-s10-driver")]
    let builder = builder.manage(driver);
    #[cfg(feature = "feat126-s10-driver")]
    let builder = builder.on_page_load(move |_webview, payload| {
        page_load_driver.record_page_load(payload.event());
    });
    let builder = builder.setup(move |app| {
        #[cfg(target_os = "macos")]
        if native_auth::personal::requested() {
            native_auth::browser_return::register_account_bundle();
        }
        #[cfg(target_os = "macos")]
        if let Some(window) = app.get_window("main") {
            window_chrome::apply(&window);
        }
        #[cfg(feature = "feat126-s10-driver")]
        {
            let setup_driver = app
                .state::<feat126_s10_driver::Feat126S10DriverRuntime>()
                .inner()
                .clone();
            setup_driver.record_setup_entry();
            if let Err(failure_class) = setup_driver.record_app_handle_ready(app.handle()) {
                setup_driver.emit_startup_failure(failure_class);
                return Err(std::io::Error::other(failure_class).into());
            }
            setup_driver.guard_setup(|| {
                let app_data_directory = match app.path().app_data_dir() {
                    Ok(path) => path,
                    Err(error) => {
                        setup_driver.emit_startup_failure("driver_app_data_invalid");
                        return Err(Box::new(error) as Box<dyn std::error::Error>);
                    }
                };
                app.manage(ChatRuntime::from_environment(
                    app_data_directory,
                    chat_secure_storage.clone(),
                    chat_secure_storage_invalid || local_profile_invalid,
                    chat_native_auth.clone(),
                    local_profile,
                    None,
                ));
                if let Err(failure_class) = setup_driver.start_control_monitor(app.handle().clone())
                {
                    setup_driver.emit_startup_failure(failure_class);
                    return Err(std::io::Error::other(failure_class).into());
                }
                Ok(())
            })
        }
        #[cfg(not(feature = "feat126-s10-driver"))]
        {
            let app_data_directory = match app.path().app_data_dir() {
                Ok(path) => path,
                Err(error) => {
                    return Err(Box::new(error) as Box<dyn std::error::Error>);
                }
            };
            let app_data_directory = skills::acceptance_app_data(app_data_directory)
                .map_err(|error| std::io::Error::other(error.code()))?;
            if account {
                app.manage(workspace_state::PersonalRuntimes::default());
                #[cfg(target_os = "macos")]
                chat::exit_owner::install_system_quit(app.handle())?;
                personal_account::start_qualification_deadline(app.handle())?;
                return Ok(());
            }
            let skill_runtime = if local_profile.is_demo_fast() {
                let experts_enabled = chat::experts::enabled();
                match app
                    .path()
                    .resource_dir()
                    .map_err(|_| skills::SkillRootsError::PathUnavailable)
                    .and_then(|resource_directory| {
                        if experts_enabled {
                            skills::resolve_expert_skill_roots(
                                &resource_directory,
                                &app_data_directory,
                            )
                        } else {
                            skills::resolve_skill_roots(&resource_directory, &app_data_directory)
                        }
                    }) {
                    Ok(roots) if experts_enabled => SkillRuntime::from_expert_roots(roots),
                    Ok(roots) => SkillRuntime::from_roots(roots),
                    Err(error) => {
                        eprintln!(
                            "Skill resource initialization unavailable: {}",
                            error.code()
                        );
                        SkillRuntime::unavailable()
                    }
                }
            } else {
                SkillRuntime::disabled()
            };
            let skill_roots = skill_runtime.roots();
            app.manage(skill_runtime);
            app.manage(ChatRuntime::from_environment(
                app_data_directory,
                chat_secure_storage.clone(),
                chat_secure_storage_invalid || local_profile_invalid,
                chat_native_auth.clone(),
                local_profile,
                skill_roots,
            ));
            chat::platform_lifecycle::install(app.state::<ChatRuntime>().lifecycle.clone());
            #[cfg(all(target_os = "macos", not(feature = "feat126-s10-driver")))]
            chat::exit_owner::install_system_quit(app.handle())?;
            let scheduled_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = scheduled_app
                    .state::<ChatIpcRuntime>()
                    .start_scheduled_background(
                        scheduled_app.clone(),
                        &scheduled_app.state::<ChatRuntime>(),
                    )
                    .await
                {
                    eprintln!("Scheduled startup unavailable: {}", error.code());
                }
            });
            if let Some(roots) = app.state::<SkillRuntime>().roots() {
                skills::watch_skill_install_root(app.handle().clone(), roots.install_root.clone());
            }
            workflows::create_main_window(app)?;
            let startup_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let runtime = startup_app.state::<SkillRuntime>();
                let chat = startup_app.state::<ChatRuntime>();
                skills::reconcile_background(&runtime, &chat, "startup").await;
            });
            #[cfg(feature = "feat128-s7b-runtime")]
            feat128_s7b_runtime::Feat128S7bRuntimeHarness::start_watchdog(app.handle().clone());
            #[cfg(feature = "feat128-s10-runtime")]
            feat128_s10d_runtime::Feat128S10dRuntime::start_watchdog(app.handle().clone());
            Ok(())
        }
    });
    #[cfg(not(feature = "feat126-s10-driver"))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        chat::schedules::ipc_commands_generated::schedule_submit_draft_v1,
        chat::schedules::ipc_commands_generated::schedule_preview_draft_v1,
        chat::schedules::ipc_commands_generated::schedule_find_draft_source_v1,
        chat::schedules::ipc_commands_generated::schedule_read_draft_submission_receipt_v1,
        chat::schedules::ipc_commands_generated::schedule_operation_capabilities_v1,
        chat::schedules::ipc_commands_generated::schedule_continue_draft_source_v1,
        chat::schedules::ipc_commands_generated::schedule_confirm_draft_v1,
        chat::schedules::ipc_commands_generated::schedule_availability_v1,
        chat::schedules::ipc_commands_generated::schedule_list_plans_v1,
        chat::schedules::ipc_commands_generated::schedule_list_plan_cards_v1,
        chat::schedules::ipc_commands_generated::schedule_list_record_rows_v1,
        chat::schedules::ipc_commands_generated::schedule_list_important_updates_v1,
        chat::schedules::ipc_commands_generated::schedule_read_plan_mutation_receipt_v1,
        chat::schedules::ipc_commands_generated::schedule_get_plan_v1,
        chat::schedules::ipc_commands_generated::schedule_preview_time_v1,
        chat::schedules::ipc_commands_generated::schedule_list_targets_v1,
        chat::schedules::ipc_commands_generated::schedule_list_records_v1,
        chat::schedules::ipc_commands_generated::schedule_get_record_v1,
        chat::schedules::ipc_commands_generated::schedule_save_plan_v1,
        chat::schedules::ipc_commands_generated::schedule_save_active_plan_v1,
        chat::schedules::ipc_commands_generated::schedule_confirm_active_draft_v1,
        chat::schedules::ipc_commands_generated::schedule_enable_plan_v1,
        chat::schedules::ipc_commands_generated::schedule_pause_plan_v1,
        chat::schedules::ipc_commands_generated::schedule_delete_plan_v1,
        chat::schedules::ipc_commands_generated::schedule_confirm_grant_v1,
        chat::schedules::ipc_commands_generated::schedule_confirm_single_run_v1,
        chat::schedules::ipc_commands_generated::schedule_confirm_enable_v1,
        chat::schedules::ipc_commands_generated::schedule_manual_run_v1,
        chat::schedules::ipc_commands_generated::schedule_read_execution_receipt_v1,
        chat::schedules::ipc_commands_generated::schedule_preview_rerun_v1,
        chat::schedules::ipc_commands_generated::schedule_confirm_rerun_v1,
        runtime_health,
        personal_account::personal_login,
        personal_account::personal_restore_session,
        personal_account::personal_copy_login_link,
        personal_account::personal_cancel_login,
        personal_account::personal_open_workspace,
        personal_account::personal_qualification_enabled,
        personal_account::personal_qualify_binding,
        chat::personal_sends::personal_schedule_refusals,
        chat::personal_sends::personal_take_expert_refusal,
        personal_account::personal_read_balance,
        personal_account::personal_read_credit_history,
        personal_account::personal_read_credit_overview,
        personal_account::personal_claim_credits,
        personal_migration::personal_read_transfer_preview,
        personal_migration::personal_acknowledge_transfer_preview,
        personal_migration::personal_transfer_decision,
        personal_migration::personal_resume_workspace_tasks,
        personal_migration::personal_apply_approved_migration,
        personal_migration::personal_migration_preferences,
        personal_migration::personal_finish_migration,
        chat::personal_sends::personal_submit_turn,
        personal_account::personal_logout,
        native_auth_login,
        native_auth_local_whitelist_login,
        native_auth_logout,
        native_auth_status,
        list_my_tenants,
        get_my_capabilities,
        workflows::workflow_service_status,
        workflows::workflow_list,
        workflows::workflow_create,
        workflows::workflow_delete,
        workflows::workflow_editor_open,
        workflows::workflow_editor_exchange,
        workflows::workflow_editor_close,
        workflows::workflow_run_start,
        workflows::workflow_run_query,
        skills::market_v2::skills_list_v2,
        skills::market_v2::skills_mutate_v2,
        skills::market_v2::skills_operation_v2,
        skills::market_v2::skills_cancel_v2,
        skills::market_v2::skills_import_v2,
        skills::import_dialog::skills_open_import_v2,
        skills::import_dialog::skills_prepare_import_v2,
        skills::import_dialog::skills_confirm_import_v2,
        skills::import_dialog::skills_close_import_v2,
        skills::host::skills_list_v1,
        skills::host::skills_scan_v1,
        skills::host::skills_install_v1,
        skills::host::skills_set_enabled_v1,
        skills::host::skills_uninstall_v1,
        chat::chat_foundation_status,
        chat::chat_start_local_host,
        chat::chat_stop_local_host,
        chat::ipc::chat_bind_context_v1,
        chat::ipc::chat_bind_management_context_v1,
        chat::ipc::chat_renew_context_v1,
        chat::ipc::chat_list_projects_v1,
        chat::ipc::chat_pick_project_v1,
        chat::ipc::workspaces::chat_workspace_catalog_v1,
        chat::ipc::workspaces::chat_create_workspace_v1,
        chat::ipc::chat_revalidate_project_v1,
        chat::ipc::chat_set_project_pinned_v1,
        chat::ipc::chat_remove_project_v1,
        chat::ipc::chat_get_permissions_v1,
        chat::ipc::chat_set_permissions_v1,
        chat::ipc::chat_runtime_approvals_v1,
        chat::ipc::chat_runtime_approvals_v2,
        chat::ipc::chat_user_input_snapshot_v1,
        chat::ipc::chat_context_window_v1,
        chat::ipc::chat_user_input_read_v1,
        chat::ipc::chat_user_input_touch_v1,
        chat::ipc::chat_user_input_answer_v1,
        chat::ipc::chat_decide_runtime_approval_v1,
        chat::ipc::chat_decide_runtime_approval_v2,
        chat::ipc::chat_create_session_v1,
        chat::ipc::chat_submit_turn_v1,
        chat::ipc::chat_pick_attachments_v2,
        chat::ipc::chat_import_attachments_v2,
        chat::ipc::chat_list_draft_attachments_v2,
        chat::ipc::chat_remove_attachment_v2,
        chat::ipc::chat_attachment_presentation_v2,
        chat::ipc::chat_model_catalog_v1,
        chat::ipc::chat_model_state_v1,
        chat::ipc::chat_select_model_v1,
        chat::ipc::chat_recover_model_v2,
        chat::ipc::chat_delivery_state_v1,
        chat::ipc::chat_cancel_unsent_delivery_v1,
        chat::ipc::chat_model_submit_v1,
        chat::connectors::market_connectors_snapshot_v1,
        chat::connectors::market_connectors_install_v1,
        chat::connectors::market_connectors_set_enabled_v1,
        chat::connectors::market_connectors_uninstall_v1,
        chat::connectors::market_connectors_configure_v1,
        chat::connectors::market_connectors_authorize_v1,
        chat::connectors::market_connectors_operation_read_v1,
        chat::connectors::market_connectors_operation_cancel_v1,
        chat::connectors::market_connectors_operation_reopen_v1,
        chat::connectors::market_connectors_selection_validate_v1,
        chat::connectors::selection::chat_market_submit_v1,
        chat::connectors::selection::chat_expert_submit_v1,
        chat::experts::commands::experts_snapshot_v1,
        chat::experts::commands::experts_developer_read_v1,
        chat::experts::commands::experts_prepare_v1,
        chat::experts::commands::experts_remove_v1,
        chat::experts::commands::experts_operation_read_v1,
        chat::experts::commands::experts_operation_recover_v1,
        chat::experts::commands::chat_expert_binding_read_v1,
        chat::experts::commands::chat_expert_binding_set_v1,
        chat::experts::commands::chat_expert_binding_operation_read_v1,
        chat::experts::commands::chat_expert_binding_recover_v1,
        chat::connectors::observe::chat_market_observe_v1,
        chat::connectors::observe::chat_market_approval_decide_v1,
        chat::connectors::observe::chat_market_remembered_rules_v1,
        chat::ipc::chat_create_session_v2,
        chat::ipc::chat_submit_turn_v2,
        chat::ipc::chat_list_sessions_v1,
        chat::ipc::chat_get_session_purpose_v1,
        chat::ipc::chat_read_credits_v1,
        chat::ipc::chat_read_turn_timing_v1,
        chat::ipc::chat_read_turn_model_v1,
        chat::ipc::web_sources::chat_web_source_v1,
        chat::ipc::chat_load_history_v1,
        chat::ipc::chat_load_native_history_v6,
        chat::ipc::chat_load_native_history_v7,
        chat::ipc::chat_load_history_v2,
        chat::ipc::chat_load_history_v3,
        chat::artifact_native::chat_open_artifact_image_preview_v1,
        chat::document_preview_native::chat_document_preview_v1,
        chat::artifact_native::chat_release_artifact_image_preview_v1,
        chat::artifact_native::chat_copy_artifact_image_v1,
        chat::artifact_native::chat_save_artifact_image_v1,
        chat::artifact_video_native::chat_open_artifact_video_preview_v1,
        chat::artifact_video_native::chat_release_artifact_video_preview_v1,
        chat::artifact_video_native::chat_save_artifact_video_v1,
        chat::artifact_file_native::chat_read_artifact_file_preview_v1,
        chat::artifact_file_native::chat_save_artifact_file_v1,
        chat::artifact_media::chat_open_artifact_html_preview_v1,
        chat::artifact_media::chat_close_artifact_html_preview_v1,
        chat::artifact_report_native::chat_read_artifact_report_preview_v1,
        chat::artifact_report_native::chat_save_artifact_report_v1,
        chat::ipc::chat_load_reasoning_v1,
        chat::ipc::chat_rename_session_v1,
        chat::ipc::chat_set_session_pinned_v1,
        chat::ipc::chat_interrupt_turn_v1,
        chat::ipc::chat_delete_session_v1,
        chat::ipc::chat_get_cleanup_status_v1,
        chat::ipc::chat_get_session_control_plane_v1,
        chat::ipc::chat_get_local_readiness_v1,
        chat::ipc::chat_request_local_recovery_v1,
        chat::ipc::chat_subscribe_session_v1,
        chat::ipc::chat_resync_session_v1,
        chat::ipc::chat_resync_session_v2,
        chat::ipc::chat_decide_approval_v6,
        chat::ipc::chat_cancel_request_v1,
        chat::ipc::chat_unsubscribe_session_v1,
        #[cfg(feature = "feat128-s7b-runtime")]
        feat128_s7b_runtime::feat128_s7b_runtime_seed,
        #[cfg(feature = "feat128-s7b-runtime")]
        feat128_s7b_runtime::feat128_s7b_runtime_result,
        #[cfg(feature = "feat128-s10-runtime")]
        feat128_s10d_runtime::feat128_s10d_runtime_prepare_v1,
        #[cfg(feature = "feat128-s10-runtime")]
        feat128_s10d_runtime::feat128_s10d_runtime_checkpoint_v1,
        #[cfg(feature = "feat128-s10-runtime")]
        feat128_s10d_runtime::feat128_s10d_runtime_finish_v1
    ]);
    #[cfg(feature = "feat126-s10-driver")]
    let builder = builder.invoke_handler(tauri::generate_handler![
        chat::schedules::ipc_commands_generated::schedule_submit_draft_v1,
        chat::schedules::ipc_commands_generated::schedule_preview_draft_v1,
        chat::schedules::ipc_commands_generated::schedule_find_draft_source_v1,
        chat::schedules::ipc_commands_generated::schedule_operation_capabilities_v1,
        chat::schedules::ipc_commands_generated::schedule_continue_draft_source_v1,
        chat::schedules::ipc_commands_generated::schedule_confirm_draft_v1,
        chat::schedules::ipc_commands_generated::schedule_availability_v1,
        chat::schedules::ipc_commands_generated::schedule_list_plans_v1,
        chat::schedules::ipc_commands_generated::schedule_list_plan_cards_v1,
        chat::schedules::ipc_commands_generated::schedule_list_record_rows_v1,
        chat::schedules::ipc_commands_generated::schedule_list_important_updates_v1,
        chat::schedules::ipc_commands_generated::schedule_read_plan_mutation_receipt_v1,
        chat::schedules::ipc_commands_generated::schedule_get_plan_v1,
        chat::schedules::ipc_commands_generated::schedule_preview_time_v1,
        chat::schedules::ipc_commands_generated::schedule_list_targets_v1,
        chat::schedules::ipc_commands_generated::schedule_list_records_v1,
        chat::schedules::ipc_commands_generated::schedule_get_record_v1,
        chat::schedules::ipc_commands_generated::schedule_save_plan_v1,
        chat::schedules::ipc_commands_generated::schedule_save_active_plan_v1,
        chat::schedules::ipc_commands_generated::schedule_confirm_active_draft_v1,
        chat::schedules::ipc_commands_generated::schedule_enable_plan_v1,
        chat::schedules::ipc_commands_generated::schedule_pause_plan_v1,
        chat::schedules::ipc_commands_generated::schedule_delete_plan_v1,
        chat::schedules::ipc_commands_generated::schedule_confirm_grant_v1,
        chat::schedules::ipc_commands_generated::schedule_confirm_single_run_v1,
        chat::schedules::ipc_commands_generated::schedule_confirm_enable_v1,
        chat::schedules::ipc_commands_generated::schedule_manual_run_v1,
        chat::schedules::ipc_commands_generated::schedule_read_execution_receipt_v1,
        chat::schedules::ipc_commands_generated::schedule_preview_rerun_v1,
        chat::schedules::ipc_commands_generated::schedule_confirm_rerun_v1,
        feat126_s10_driver::feat126_s10_driver_startup_stage,
        feat126_s10_driver::feat126_s10_driver_login,
        feat126_s10_driver::feat126_s10_driver_register_project,
        feat126_s10_driver::feat126_s10_driver_bind,
        feat126_s10_driver::feat126_s10_driver_list_projects,
        feat126_s10_driver::feat126_s10_driver_list_sessions,
        feat126_s10_driver::feat126_s10_driver_get_local_readiness,
        feat126_s10_driver::feat126_s10_driver_revalidate_project,
        feat126_s10_driver::feat126_s10_driver_request_local_recovery,
        feat126_s10_driver::feat126_s10_driver_component_ready,
        feat126_s10_driver::feat126_s10_driver_case_result,
        feat126_s10_driver::feat126_s10_driver_r8_observation,
        feat126_s10_driver::feat126_s10_driver_r8_phase,
        feat126_s10_driver::feat126_s10_driver_wait_case,
        feat126_s10_driver::feat126_s10_driver_planned_restart,
        feat126_s10_driver::feat126_s10_driver_chat,
        feat126_s10_driver::feat126_s10_driver_wait_abort,
        feat126_s10_driver::feat126_s10_driver_abort_complete,
        feat126_s10_driver::feat126_s10_driver_fail_closed
    ]);
    #[cfg(feature = "feat126-s10-driver")]
    if builder.run(context).is_err() {
        startup_failure_driver.emit_startup_failure("driver_tauri_startup_invalid");
        std::process::exit(1);
    }
    #[cfg(not(feature = "feat126-s10-driver"))]
    builder
        .build(context)
        .expect("error while building tauri application")
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            if matches!(&event, tauri::RunEvent::Opened { urls }
                if urls.iter().any(|url| url.as_str() == "yijie://connectors/return"
                    || (native_auth::personal::requested() && url.as_str() == native_auth::browser_return::APP_URL)))
            {
                // Restore the window without forwarding the link to the renderer.
                if let Some(window) = app.get_window("main") {
                    let _ = app.show();
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            if let tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::CloseRequested { api, .. },
                ..
            } = &event
            {
                if label == "main" && !app.state::<chat::exit_owner::ExitOwner>().ready() {
                    api.prevent_close();
                    app.state::<chat::exit_owner::ExitOwner>()
                        .request(app.clone());
                }
            }
            if matches!(&event, tauri::RunEvent::Exit) {
                personal_account::release_rehearsal_keys(app);
            }
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                let owner = app.state::<chat::exit_owner::ExitOwner>();
                if !owner.ready() {
                    api.prevent_exit();
                    owner.request(app.clone());
                }
            }
        });
}
