//! Opt-in, read-only qualification of the actual managed account Host and Runtime.
use super::*;
use crate::chat::{authorization::ChatAuthorizationManager, database::ChatScope, HostBridge};
use crate::native_auth::personal;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::IntoRawFd;
use std::os::unix::net::UnixStream;
use uuid::Uuid;

#[tokio::test]
#[ignore = "uses a disposable operator identity and the pinned local product build"]
async fn read_account_products() {
    assert_eq!(
        std::env::var("YIJIE_ACCOUNT_PRODUCT_PROBE").as_deref(),
        Ok("read-only")
    );
    let id = |name| Uuid::parse_str(&std::env::var(name).unwrap()).unwrap();
    let ws = personal::Workspace {
        user_id: id("YIJIE_PROBE_OWNER"),
        tenant_id: id("YIJIE_PROBE_TENANT"),
    };
    let instance = id("YIJIE_PROBE_INSTANCE");
    let root = PathBuf::from(std::env::var_os("YIJIE_PROBE_ROOT").unwrap());
    let account = root
        .join("accounts")
        .join(ws.user_id.to_string())
        .join(ws.tenant_id.to_string());
    let (native, mut operator) = UnixStream::pair().unwrap();
    std::env::set_var(
        "YIJIE_PERSONAL_OPERATOR_FD",
        native.into_raw_fd().to_string(),
    );
    let binding = std::thread::spawn(move || {
        let mut request = String::new();
        BufReader::new(operator.try_clone().unwrap())
            .read_line(&mut request)
            .unwrap();
        let requested: personal::Workspace = serde_json::from_str(&request).unwrap();
        assert!(requested == ws);
        writeln!(operator, "{}", instance).unwrap();
    });
    assert_eq!(personal::bind_host(ws).unwrap(), instance);
    binding.join().unwrap();
    let scope = ChatScope::new(ws.user_id.to_string(), ws.tenant_id.to_string()).unwrap();
    let authority = ChatAuthorizationManager::new(&scope).unwrap();
    let resources = PathBuf::from(std::env::var_os("YIJIE_PROBE_RESOURCES").unwrap());
    let roots = crate::skills::resolve_expert_skill_roots(&resources, &account).unwrap();
    let skill_runtime = crate::skills::SkillRuntime::from_expert_roots(roots.clone());
    let mut host =
        SidecarSupervisor::for_personal(&account, &scope, Some(roots), authority).unwrap();
    // Avoid the currently open account's fixed port. All data and the client
    // certificate belong to this probe, whose CA is unknown to the actual API.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    host.config.as_mut().unwrap().port = listener.local_addr().unwrap().port();
    drop(listener);
    let result: Result<(usize, usize, usize, usize), String> = async {
        let state = host
            .start()
            .await
            .map_err(|e| format!("Host startup: {}", e.code()))?;
        if state != SidecarState::RuntimeReady {
            return Err(format!("Host readiness: {state:?}"));
        }
        let (connection, control) = host
            .market_connection()
            .await
            .map_err(|e| format!("control: {}", e.code()))?;
        let bridge = HostBridge::from_connection(connection)
            .map_err(|_| "bridge")?
            .with_market_control(Some(control));
        let models = bridge.model_catalog().await.map_err(|_| "model catalog")?;
        let skills = bridge
            .skill_market_catalog()
            .await
            .map_err(|e| format!("skill catalog: {}", e.code))?;
        use crate::skills::market_v2_generated::{InstallState, MutationKind, Origin};
        let available = models.models.iter().filter(|m| m.available).count();
        let experts = skill_runtime
            .expert_catalog_from_host(&bridge, true, false)
            .await
            .map_err(|e| format!("expert catalog: {e:?}"))?;
        if available == 0 || experts.experts.is_empty() {
            return Err("no usable models or experts".to_owned());
        }
        let first = skills
            .skills
            .iter()
            .find(|entry| {
                entry.origin == Origin::Builtin
                    && !entry.retired
                    && entry.installation_state == InstallState::NotInstalled
            })
            .ok_or("no offered built-in skill")?;
        let id = first.id.clone();
        mutate(&bridge, first, MutationKind::Install).await?;
        let mut current = skill(&bridge, &id).await?;
        if current.installation_state != InstallState::Installed {
            return Err("install not recorded".into());
        }
        if current.enabled {
            mutate(&bridge, &current, MutationKind::Disable).await?;
            current = skill(&bridge, &id).await?;
        }
        mutate(&bridge, &current, MutationKind::Enable).await?;
        host.stop()
            .await
            .map_err(|e| format!("normal restart: {}", e.code()))?;
        host.start()
            .await
            .map_err(|e| format!("reopen: {}", e.code()))?;
        let (conn, ctrl) = host
            .market_connection()
            .await
            .map_err(|_| "reopen control")?;
        let reopened = HostBridge::from_connection(conn)
            .map_err(|_| "reopen bridge")?
            .with_market_control(Some(ctrl));
        let visible = skill(&reopened, &id).await?;
        if visible.installation_state != InstallState::Installed
            || !visible.enabled
            || !visible.runtime_visible
        {
            return Err("installed skill not visible after reopen".into());
        }
        if let Ok(plan) = std::env::var("YIJIE_PROBE_PLAN") {
            let run = Uuid::parse_str(&plan).map_err(|_| "plan identifier")?;
            let dir = PathBuf::from(std::env::var_os("YIJIE_PROBE_PLAN_HOME").ok_or("plan home")?)
                .join(plan);
            let package =
                crate::personal_migration::Package::load(&dir, run, None).map_err(str::to_owned)?;
            let journal = root.join("asset-replay");
            std::fs::create_dir(&journal).map_err(|_| "probe journal")?;
            let initial = package
                .resources(&reopened, &journal)
                .await
                .map_err(str::to_owned)?;
            let repeat = package
                .resources(&reopened, &journal)
                .await
                .map_err(str::to_owned)?;
            if initial.mapping != repeat.mapping
                || initial.skills != repeat.skills
                || initial.experts != repeat.experts
                || initial.enabled != repeat.enabled
            {
                return Err("asset replay did not reconcile".into());
            }
            println!(
                "FEAT179_SOURCE_RESOURCES installed={} enabled={} expert_versions={} replay=true",
                repeat.skills, repeat.enabled, repeat.experts
            );
        }
        Ok((
            models.models.len(),
            available,
            skills.skills.len(),
            experts.experts.len(),
        ))
    }
    .await;
    let stopped = host.stop().await;
    assert!(stopped.is_ok(), "Host did not complete its normal shutdown");
    let (models, available, skills, experts) = result.expect("account product probe");
    println!("FEAT179_ACCOUNT_HOST runtime_ready=true model_entries={models} available_models={available} skill_entries={skills} experts={experts} skill_install_enable_reopen=true normal_exit=true");
}

async fn skill(
    bridge: &HostBridge,
    id: &str,
) -> Result<crate::skills::market_v2_generated::Skill, String> {
    bridge
        .skill_market_catalog()
        .await
        .map_err(|e| e.code)?
        .skills
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| "skill missing".into())
}
async fn mutate(
    bridge: &HostBridge,
    skill: &crate::skills::market_v2_generated::Skill,
    kind: crate::skills::market_v2_generated::MutationKind,
) -> Result<(), String> {
    use crate::skills::market_v2_generated::{Mutation, OperationState};
    let request = Mutation {
        operation_id: Uuid::now_v7().to_string(),
        skill_id: skill.id.clone(),
        expected_epoch: skill.epoch,
        kind,
    };
    let mut op = bridge
        .skill_market_mutate(&request)
        .await
        .map_err(|e| e.code)?;
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    while op.state == OperationState::Pending && tokio::time::Instant::now() < until {
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        op = bridge
            .skill_market_operation(&request.operation_id, false)
            .await
            .map_err(|e| e.code)?;
    }
    if op.state != OperationState::Complete {
        return Err(format!("skill {kind:?}: {}", op.error_code));
    }
    Ok(())
}
