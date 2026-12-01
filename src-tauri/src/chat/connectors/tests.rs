use super::*;
use rusqlite::Connection;

fn database() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    crate::chat::migrations::migrate_to_target(
        &mut db,
        crate::chat::migrations::MARKET_CONNECTORS_SCHEMA_VERSION,
    )
    .unwrap();
    db
}
fn scope() -> ChatScope {
    ChatScope::new(Uuid::now_v7().to_string(), Uuid::now_v7().to_string()).unwrap()
}
fn install_request(service: &str) -> wire::InstallPayload {
    wire::InstallPayload {
        service_id: service.to_owned(),
        operation_id: Uuid::now_v7().to_string(),
        expected_revision: 0,
    }
}

#[test]
fn migration_excludes_demo_chats_and_schedules() {
    use crate::personal_migration::Connector;
    use rusqlite::params;

    let mut db = database();
    let target = scope();
    let other = scope();
    db.execute(
        "INSERT INTO chat_scheduled_plans(plan_id,owner_user_id,tenant_id,revision,schedule_epoch,name,
        content,rule_json,rule_version,tzdb_version,target_mode,target_state,state,effective_from,cursor_at)
        VALUES(?1,?2,?3,1,1,'个人草稿','普通文本','{}',1,'local','new_chat_each_run','unbound','paused',0,0)",
        params![Uuid::now_v7().to_string(),target.owner_user_id,target.tenant_id],
    ).unwrap();
    let counts = |db: &Connection| db.query_row(
        "SELECT (SELECT count(*) FROM chat_sessions), (SELECT count(*) FROM chat_messages),
                (SELECT count(*) FROM chat_scheduled_plans), (SELECT count(*) FROM chat_scheduled_runs)",
        [], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?)),
    ).unwrap();
    let before = counts(&db);
    assert_eq!(before, (0,0,1,0));
    let rows: Vec<_> = ["sorftime", "kimi-web"].into_iter().map(|service| Connector {
        source_installation: Uuid::now_v7().to_string(), service: service.into(),
        desired_enabled: true, requires_reauthorization: true,
    }).collect();
    let existing = import_connectors(&mut db,&other,rows.clone()).unwrap();
    let first = import_connectors(&mut db,&target,rows.clone()).unwrap();
    assert_ne!(first[0].1, existing[0].1);
    assert!(first[0].2 && !first[1].2);
    assert_eq!(first, import_connectors(&mut db,&target,rows).unwrap());
    let imported = |service: &str| db.query_row(
        "SELECT installed,desired_enabled,credential_ref IS NULL FROM chat_connector_installations
         WHERE owner_user_id=?1 AND tenant_id=?2 AND service_id=?3",
        params![target.owner_user_id,target.tenant_id,service],
        |r| Ok((r.get::<_,bool>(0)?,r.get::<_,bool>(1)?,r.get::<_,bool>(2)?)),
    ).unwrap();
    assert_eq!(imported("sorftime"),(true,false,true));
    assert_eq!(imported("kimi-web"),(false,false,true));
    assert_eq!(counts(&db), before);
}
#[test]
fn feat162_catalog_preserves_61_distinct_non_secret_services() {
    let product = catalog();
    assert_eq!(product.catalog_revision, 11);
    assert_eq!(product.catalog.len(), 61);
    assert_eq!(
        product
            .catalog
            .iter()
            .map(|e| &e.service_id)
            .collect::<HashSet<_>>()
            .len(),
        61
    );
    assert_eq!(
        product
            .catalog
            .iter()
            .filter(|e| e.transport == wire::Transport::Http)
            .count(),
        61
    );
    assert!(product.catalog.iter().all(
        |e| e.service_id == e.icon_asset_id && e.availability != wire::Availability::Available
    ));
}
#[test]
fn feat157_cross_border_installations_fit_snapshot_and_keyless_enable_keeps_live_gate() {
    let mut db = database();
    crate::chat::migrations::migrate_to_target(
        &mut db,
        crate::chat::migrations::MARKET_PROVIDER_SCHEMA_VERSION,
    )
    .unwrap();
    let owner = scope();
    for entry in &catalog().catalog {
        store::install(
            &mut db,
            &owner,
            entry,
            catalog().catalog_revision,
            install_request(&entry.service_id),
            100,
        )
        .unwrap();
    }
    let items = store::list(&db, &owner, &catalog().catalog).unwrap();
    assert_eq!(items.len(), 61);
    let snapshot = wire::Snapshot {
        catalog_revision: 10,
        catalog: projected_catalog(true),
        installations: items.clone(),
        capabilities: vec![],
        execution_available: false,
    };
    snapshot.validate().unwrap();
    let public = items.iter().find(|i| i.service_id == "shopify").unwrap();
    assert_eq!(
        public.authorization_status,
        wire::AuthorizationStatus::NotRequired
    );
    assert_eq!(
        public.configuration_status,
        wire::ConfigurationStatus::Configured
    );
    assert!(
        !public.effective_enabled && !public.desired_enabled && public.credential_ref.is_none()
    );
    for service in ["chuhaijiang", "linkfox"] {
        let item = items.iter().find(|i| i.service_id == service).unwrap();
        assert_eq!(
            item.authorization_status,
            wire::AuthorizationStatus::Required
        );
        assert_eq!(item.connection_status, wire::ConnectionStatus::Disconnected);
        assert!(!item.desired_enabled && !item.effective_enabled && item.credential_ref.is_none());
    }
    let kimi = items.iter().find(|i| i.service_id == "kimi-web").unwrap();
    assert_eq!(
        kimi.configuration_status,
        wire::ConfigurationStatus::Unconfigured
    );
    assert_eq!(
        kimi.authorization_status,
        wire::AuthorizationStatus::Unknown
    );
    assert_eq!(kimi.connection_status, wire::ConnectionStatus::Disconnected);
    assert!(!kimi.desired_enabled && !kimi.effective_enabled && kimi.credential_ref.is_none());
    assert!(!uses_credential_form("kimi-web"));
    for service in ["shopify", "sorftime", "chuhaijiang", "linkfox", "kimi-web"] {
        let item = items.iter().find(|i| i.service_id == service).unwrap();
        let key = wire::InstallationOperationPayload {
            installation_id: item.installation_id.clone(),
            operation_id: Uuid::now_v7().to_string(),
            expected_revision: item.revision,
        };
        let result = store::check_provider_change(
            &db,
            &owner,
            &catalog().catalog,
            &key,
            Some(item.generation),
            wire::OperationAction::Enable,
        );
        assert_eq!(result.is_ok(), matches!(service, "shopify" | "kimi-web"));
    }
}
#[test]
fn feat157_retired_service_installation_is_hidden_without_erasing_history() {
    for retired_id in ["taobao-flash-sale-retail", "doukou-doctor"] {
        let mut db = database();
        let owner = scope();
        let mut retired = catalog().catalog[0].clone();
        retired.service_id = retired_id.into();
        retired.server_name = retired.service_id.clone();
        retired.icon_asset_id = retired.service_id.clone();
        let old = store::install(
            &mut db,
            &owner,
            &retired,
            1,
            install_request(&retired.service_id),
            100,
        )
        .unwrap();
        let current = &catalog().catalog[0];
        store::install(
            &mut db,
            &owner,
            current,
            catalog().catalog_revision,
            install_request(&current.service_id),
            101,
        )
        .unwrap();
        let entries = store::list(&db, &owner, &catalog().catalog).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].service_id, current.service_id);
        assert!(!supports_provider(&retired.service_id));
        assert!(catalog()
            .catalog
            .iter()
            .all(|entry| entry.service_id != retired.service_id));
        // Ordinary retained data is still present; catalogue retirement is not a
        // destructive migration or a rewrite of a historical receipt.
        assert_eq!(
            store::lookup(&db, &owner, &retired)
                .unwrap()
                .unwrap()
                .installation_id,
            old.installation.installation_id
        );
    }
}
#[test]
fn feat157_install_receipt_is_atomic_scoped_and_survives_replay() {
    let mut db = database();
    let owner = scope();
    let other = scope();
    let entry = &catalog().catalog[0];
    let request = install_request(&entry.service_id);
    let first = store::install(&mut db, &owner, entry, 1, request.clone(), 100).unwrap();
    assert!(!first.installation.desired_enabled);
    assert!(!first.installation.effective_enabled);
    assert!(first.installation.credential_ref.is_none());
    let again = store::install(&mut db, &owner, entry, 1, request, 101).unwrap();
    assert_eq!(encode(&first).unwrap(), encode(&again).unwrap());
    assert!(store::list(&db, &other, &catalog().catalog)
        .unwrap()
        .is_empty());
    assert_eq!(
        store::operation(&db, &other, &first.operation.operation_id).unwrap_err(),
        Error::NotFound
    );
    assert_eq!(
        store::list(&db, &owner, &catalog().catalog).unwrap().len(),
        1
    );
}
#[test]
fn feat157_uninstall_reinstall_fences_old_generation_without_erasing_receipts() {
    let mut db = database();
    let owner = scope();
    let entry = &catalog().catalog[0];
    let install = store::install(
        &mut db,
        &owner,
        entry,
        1,
        install_request(&entry.service_id),
        100,
    )
    .unwrap();
    let remove = wire::UninstallPayload {
        installation_id: install.installation.installation_id.clone(),
        operation_id: Uuid::now_v7().to_string(),
        expected_revision: 1,
        confirmed: true,
    };
    let removed = store::local_change(
        &mut db,
        &owner,
        &catalog().catalog,
        &wire::InstallationOperationPayload {
            installation_id: remove.installation_id.clone(),
            operation_id: remove.operation_id.clone(),
            expected_revision: remove.expected_revision,
        },
        wire::OperationAction::Uninstall,
        &remove,
        101,
    )
    .unwrap();
    assert_eq!(
        removed.installation.status,
        wire::InstallationStatus::Removed
    );
    assert!(store::list(&db, &owner, &catalog().catalog)
        .unwrap()
        .is_empty());
    let renewed = store::install(
        &mut db,
        &owner,
        entry,
        1,
        install_request(&entry.service_id),
        102,
    )
    .unwrap();
    assert_eq!(
        renewed.installation.installation_id,
        install.installation.installation_id
    );
    assert!(renewed.installation.generation > install.installation.generation);
    assert_eq!(
        store::operation(&db, &owner, &install.operation.operation_id)
            .unwrap()
            .installation
            .generation,
        1
    );
}
#[test]
fn feat157_unconfigured_enable_never_claims_ready() {
    let mut db = database();
    let owner = scope();
    let entry = &catalog().catalog[0];
    let installed = store::install(
        &mut db,
        &owner,
        entry,
        1,
        install_request(&entry.service_id),
        100,
    )
    .unwrap();
    let payload = wire::SetEnabledPayload {
        installation_id: installed.installation.installation_id,
        operation_id: Uuid::now_v7().to_string(),
        expected_revision: 1,
        desired_enabled: true,
    };
    let result = store::local_change(
        &mut db,
        &owner,
        &catalog().catalog,
        &wire::InstallationOperationPayload {
            installation_id: payload.installation_id.clone(),
            operation_id: payload.operation_id.clone(),
            expected_revision: payload.expected_revision,
        },
        wire::OperationAction::Enable,
        &payload,
        101,
    )
    .unwrap();
    assert_eq!(result.operation.status, wire::OperationStatus::Failed);
    assert_eq!(result.operation.error_code, Some(Error::NotConfigured));
    assert!(!result.installation.effective_enabled);
    assert!(!result.installation.desired_enabled);
}
#[test]
fn feat157_same_operation_different_normal_intent_conflicts() {
    let mut db = database();
    let owner = scope();
    let first = install_request(&catalog().catalog[0].service_id);
    store::install(
        &mut db,
        &owner,
        &catalog().catalog[0],
        1,
        first.clone(),
        100,
    )
    .unwrap();
    let mut next_request = first;
    next_request.service_id = catalog().catalog[1].service_id.clone();
    assert_eq!(
        store::install(&mut db, &owner, &catalog().catalog[1], 1, next_request, 101).unwrap_err(),
        Error::RequestConflict
    );
}

#[tokio::test]
async fn market_scope_renewal_uses_the_verified_native_context_and_private_pipe() {
    use crate::chat::{AuthoritativeChatProjection, ChatAuthorizationManager};
    use tokio::io::{duplex, split, AsyncBufReadExt, AsyncWriteExt, BufReader};

    let owner = scope();
    let manager = ChatAuthorizationManager::new(&owner).unwrap();
    let tenant = owner.tenant_uuid().unwrap();
    let projection = |expiry, can_use| {
        let mut permissions = vec!["task.read".to_owned(), "task.create".to_owned()];
        if can_use {
            permissions.push("connector.use".to_owned());
        }
        AuthoritativeChatProjection::from_trusted_native_projection(tenant, 1, expiry, permissions)
            .unwrap()
    };
    let (native, host) = duplex(4096);
    let (read, write) = split(native);
    let host_id = Uuid::now_v7().to_string();
    let pipe = control::MarketControl::from_test_io(Box::new(write), Box::new(read));
    manager.bind_market_control(host_id.clone(), pipe).unwrap();
    let bound = manager.bind(projection(400, true), 100).unwrap();
    let (context, proof) = manager
        .renew(bound.context_id, projection(670, true), 370)
        .unwrap();
    assert_eq!(context.expires_at, 670);
    let (peer_read, mut peer_write) = split(host);
    let peer = async {
        let mut line = String::new();
        BufReader::new(peer_read)
            .read_line(&mut line)
            .await
            .unwrap();
        let received: broker_generated::RenewScopeRequest = serde_json::from_str(&line).unwrap();
        assert_eq!(received.payload.host_instance_id, host_id);
        assert_eq!(received.payload.scope.owner_user_id, owner.owner_user_id);
        assert_eq!(
            received.payload.scope.authorization_expires_at_unix_ms,
            670_000
        );
        assert_eq!(received.payload.sequence, 1);
        let reply = broker_generated::RenewScopeResponse {
            schema_version: 1,
            request_id: received.request_id,
            data: received.payload,
        };
        let mut bytes = serde_json::to_vec(&reply).unwrap();
        bytes.push(b'\n');
        peer_write.write_all(&bytes).await.unwrap();
    };
    let (sent, ()) = tokio::join!(proof.unwrap().deliver(), peer);
    assert!(sent.is_ok());
    assert!(manager
        .renew(bound.context_id, projection(900, false), 600)
        .is_err());

    let readonly = ChatAuthorizationManager::new(&owner).unwrap();
    let bound = readonly.bind(projection(400, false), 100).unwrap();
    assert!(readonly
        .renew(bound.context_id, projection(670, false), 370)
        .unwrap()
        .1
        .is_none());
}

#[test]
fn feat157_connector_permission_lease_fences_context_and_keeps_read_only_scope() {
    let owner = scope();
    let manager = crate::chat::ChatAuthorizationManager::new(&owner).unwrap();
    let projection = crate::chat::AuthoritativeChatProjection::from_trusted_native_projection(
        owner.tenant_uuid().unwrap(),
        1,
        500,
        vec!["connector.read".into()],
    )
    .unwrap();
    let context = manager.bind(projection, 100).unwrap();
    assert!(manager
        .with_connector_context(context.context_id, &owner, "connector.read", 101, |_| ())
        .is_ok());
    assert!(manager
        .with_connector_context(context.context_id, &owner, "connector.manage", 101, |_| ())
        .is_err());
    let replacement = manager
        .bind(
            crate::chat::AuthoritativeChatProjection::from_trusted_native_projection(
                owner.tenant_uuid().unwrap(),
                1,
                501,
                vec!["connector.read".into()],
            )
            .unwrap(),
            101,
        )
        .unwrap();
    assert!(manager
        .with_connector_context(context.context_id, &owner, "connector.read", 102, |_| ())
        .is_err());
    assert!(manager
        .with_connector_context(
            replacement.context_id,
            &owner,
            "connector.read",
            102,
            |_| ()
        )
        .is_ok());
}

#[test]
fn feat157_snapshot_and_mutation_follow_the_generated_wire_contract() {
    let mut db = database();
    let owner = scope();
    let capabilities = wire::CONNECTOR_CAPABILITIES
        .map(str::to_owned)
        .into_iter()
        .collect();
    let data = apply(&mut db, &owner, Action::Snapshot, &capabilities, 100).unwrap();
    let response =
        serde_json::json!({"schemaVersion":1,"requestId":Uuid::now_v7().to_string(),"data":data});
    let validated: wire::SnapshotResponse = serde_json::from_value(response).unwrap();
    assert_eq!(validated.data.catalog.len(), 60);
    assert!(!validated.data.execution_available);
    let installed = apply(
        &mut db,
        &owner,
        Action::Install(install_request("cue")),
        &capabilities,
        101,
    )
    .unwrap();
    let response = serde_json::json!({"schemaVersion":1,"requestId":Uuid::now_v7().to_string(),"data":installed});
    let validated: wire::MutationResponse = serde_json::from_value(response).unwrap();
    assert_eq!(
        validated.data.operation.status,
        wire::OperationStatus::Succeeded
    );
}

#[test]
fn feat175_catalog_retires_picker_entry_but_keeps_local_history(){
    let mut db=database();let owner=scope();
    let entry=catalog().catalog.iter().find(|e|e.service_id=="kimi-web").unwrap();
    let installed=store::install(&mut db,&owner,entry,catalog().catalog_revision,install_request("kimi-web"),100).unwrap();
    let capabilities=wire::CONNECTOR_CAPABILITIES.map(str::to_owned).into_iter().collect();
    let snapshot:wire::Snapshot=serde_json::from_value(apply(&mut db,&owner,Action::Snapshot,&capabilities,101).unwrap()).unwrap();
    assert!(snapshot.catalog.iter().all(|e|e.service_id!="kimi-web"));
    assert!(snapshot.installations.iter().all(|e|e.service_id!="kimi-web"));
    assert!(store::list(&db,&owner,&catalog().catalog).unwrap().iter().any(|i|i.installation_id==installed.installation.installation_id));
}

#[test]
fn feat157_sql30_expands_sql29_preserving_existing_rows_and_ledger() {
    let mut db = Connection::open_in_memory().unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    crate::chat::migrations::migrate_to_target(&mut db, 29).unwrap();
    db.execute("INSERT INTO chat_projects(id,owner_user_id,tenant_id,safe_name,canonical_hash,bookmark_ref,last_used_at) VALUES(?1,?2,?3,'既有普通项目',?4,?5,100)",
        rusqlite::params![Uuid::now_v7().to_string(),Uuid::now_v7().to_string(),Uuid::now_v7().to_string(),"a".repeat(64),b"ordinary-bookmark".to_vec()]).unwrap();
    let project_before: (String, String, Vec<u8>, i64) = db
        .query_row(
            "SELECT id,safe_name,bookmark_ref,last_used_at FROM chat_projects",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    let before: Vec<(String, String)> = {
        let mut q = db
            .prepare("SELECT name,sql FROM sqlite_master WHERE type='table' ORDER BY name")
            .unwrap();
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    crate::chat::migrations::migrate_to_target(&mut db, 30).unwrap();
    for (name, original) in before {
        let current: String = db
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='table' AND name=?1",
                [&name],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(original, current);
    }
    let project_after: (String, String, Vec<u8>, i64) = db
        .query_row(
            "SELECT id,safe_name,bookmark_ref,last_used_at FROM chat_projects",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(project_before, project_after);
    crate::chat::migrations::validate_reader(&db).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        30
    );
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM chat_connector_installations",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn feat157_authorization_adapter_availability_does_not_claim_execution_readiness() {
    let disabled = projected_catalog(false);
    assert!(disabled
        .iter()
        .all(|entry| entry.authorization_available == Some(false)));
    let enabled = projected_catalog(true);
    assert_eq!(
        enabled
            .iter()
            .filter(|entry| entry.availability == wire::Availability::Available)
            .count(),
        61
    );
    assert_eq!(
        enabled
            .iter()
            .filter(|entry| entry.authorization_available == Some(true))
            .count(),
        50
    );
    for entry in enabled {
        assert_eq!(
            entry.authorization_available,
            Some(entry.auth_mode == wire::AuthMode::Oauth)
        );
        if supports_provider(&entry.service_id) {
            assert_eq!(entry.availability, wire::Availability::Available);
            assert!(!entry
                .blocker_codes
                .contains(&Error::ProviderOnboardingRequired));
        } else {
            assert_eq!(
                entry.availability,
                catalog()
                    .catalog
                    .iter()
                    .find(|original| original.service_id == entry.service_id)
                    .unwrap()
                    .availability
            );
            assert_ne!(entry.availability, wire::Availability::Available);
        }
    }
}
