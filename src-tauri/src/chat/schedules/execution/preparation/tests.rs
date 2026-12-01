use super::*;
use crate::chat::{
    keychain::{DatabaseKey, ReceiptKey},
    schedules::{generated::*, ScheduleStorageMode},
};
use crate::local_profile::{DEMO_FAST_OWNER_USER_ID, DEMO_FAST_TENANT_ID};
use std::path::Path;

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("feat155-3b1-{}", Uuid::now_v7()));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
fn open(root: &Path, mode: ScheduleStorageMode) -> ChatRepository {
    ChatRepository::open_with_schedule_storage(
        &root.join("chat"),
        &DatabaseKey::from_bytes([155; 32]),
        ReceiptKey::from_bytes([156; 32]),
        ChatScope::new(DEMO_FAST_OWNER_USER_ID.into(), DEMO_FAST_TENANT_ID.into()).unwrap(),
        mode,
    )
    .unwrap()
}
fn plan_request(mode: TargetMode, conversation: Option<String>) -> SavePlanRequest {
    SavePlanRequest {
        request_id: Uuid::now_v7().to_string(),
        plan_id: None,
        expected_revision: None,
        definition: PlanDefinition {
            model_profile: None,
            name: "合成准备".into(),
            content: "本地事务检查".into(),
            rule: TimeRule {
                frequency: TimeRuleFrequency::Daily,
                time_zone: "Asia/Shanghai".into(),
                local_time: "09:00".into(),
                local_date: None,
                weekdays: None,
            },
            target: TargetReference {
                mode,
                conversation_id: conversation,
            },
        },
    }
}
fn confirmed(
    r: &mut ChatRepository,
    mode: TargetMode,
    conversation: Option<String>,
    n: i64,
    max: i64,
) -> (PlanView, GrantConfirmation, GrantView) {
    let p = r
        .save_schedule(plan_request(mode, conversation), n)
        .unwrap();
    let c = GrantConfirmation {
        request_id: Uuid::now_v7().to_string(),
        plan_id: p.plan_id.clone(),
        expected_revision: p.revision,
        max_runs: max,
        expires_at: n + 3600,
    };
    let g = r
        .confirm_schedule_grant(&ScheduleAuthority::local(n).unwrap(), c.clone(), n)
        .unwrap();
    (r.read_schedule(&p.plan_id).unwrap(), c, g)
}
fn count(r: &ChatRepository, table: &str) -> i64 {
    r.connection
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn personal_schedule_commits_the_server_task_and_reuses_the_same_turn() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut repo = open(&root.0, ScheduleStorageMode::LocalPreparation);
    let (plan, _, grant) = confirmed(&mut repo, TargetMode::NewChatEachRun, None, n, 1);
    let request = Uuid::now_v7();
    let key = request.to_string();
    let target = repo.prepare_target(&plan, &key).unwrap();
    let project = Uuid::parse_str(&target.project).unwrap();
    let blocks = [DraftContentBlock::Text(plan.definition.content.clone())];
    let variant = Trigger::Manual
        .hash(&grant.grant_id, plan.revision, &key)
        .unwrap();
    repo.prepare_schedule_intent(
        request,
        None,
        Some(project),
        &blocks,
        Uuid::now_v7(),
        &variant,
    )
    .unwrap();
    assert_eq!(count(&repo, "chat_turns"), 0);
    let send = Uuid::now_v7();
    let task = Uuid::now_v7();
    let accepted=crate::native_auth::personal::Admission::from_response(serde_json::json!({
        "state":"accepted","task_id":task,"send_id":send,"claim_deadline":chrono::Utc::now()+chrono::Duration::minutes(2)
    })).unwrap();
    let a = ScheduleAuthority::local(n).unwrap();
    let run = repo
        .commit_trigger_preparation(
            &a,
            &grant.grant_id,
            plan.revision,
            &key,
            &target,
            &Trigger::Manual,
            n,
            Some(&accepted),
        )
        .unwrap();
    assert_eq!(run.operation_id, send.to_string());
    let (chat, _, _, local_turn) = binding(&repo, &run);
    assert_eq!(
        repo.personal_turn_send(
            Uuid::parse_str(&chat).unwrap(),
            Uuid::parse_str(&local_turn).unwrap()
        )
        .unwrap(),
        send
    );
    let bound:String=repo.connection.query_row("SELECT public_task_id FROM chat_public_task_bindings WHERE session_id=?1 AND state='bound'",[chat],|r|r.get(0)).unwrap();
    assert_eq!(bound, task.to_string());
    let replay = repo
        .prepare_manual_local(&a, &grant.grant_id, plan.revision, &key, n)
        .unwrap();
    assert_eq!(replay.run_id, run.run_id);
    assert_eq!(count(&repo, "chat_turns"), 1);
}
#[test]
fn personal_schedule_credit_refusals_keep_history_without_enqueuing_a_turn() {
    let root = Temp::new();
    let mut repo = open(&root.0, ScheduleStorageMode::LocalPreparation);
    let (plan, _, _) = confirmed(
        &mut repo,
        TargetMode::NewChatEachRun,
        None,
        now().unwrap(),
        2,
    );
    let plan_id = Uuid::parse_str(&plan.plan_id).unwrap();
    let request = Uuid::now_v7();
    for (revision, balance) in [(1, 0), (2, -25)] {
        repo.clear_schedule_refusal(request).unwrap();
        let decision =
            crate::native_auth::NativeAuthError::InsufficientCredits { balance, revision };
        assert!(matches!(
            repo.record_schedule_admission(request, &plan.plan_id, Err(decision)),
            Err(crate::chat::error::ChatError::OrchestrationUnavailable)
        ));
        let rows = repo
            .schedule_credit_refusals(Some(request), Some(plan_id))
            .unwrap();
        let rows = serde_json::to_value(rows).unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["balance_hundredths"], balance);
        assert_eq!(count(&repo, "chat_turns"), 0);
        assert_eq!(count(&repo, "chat_outbox"), 0);
    }
    repo.clear_schedule_refusal(request).unwrap();
    assert!(repo
        .schedule_credit_refusals(Some(request), None)
        .unwrap()
        .is_empty());
    assert_eq!(
        repo.schedule_credit_refusals(None, Some(plan_id))
            .unwrap()
            .len(),
        1
    );
    assert!(repo
        .schedule_credit_refusals(None, Some(Uuid::now_v7()))
        .unwrap()
        .is_empty());
}

fn binding(r: &ChatRepository, run: &RunView) -> (String, String, Option<String>, String) {
    r.connection.query_row("SELECT conversation_id,project_id,create_operation_id,local_turn_id FROM chat_scheduled_run_bindings WHERE run_id=?1",[&run.run_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap()
}
// Ordinary declared terminal fixture; no process failure, no actual execution,
// and no production reservation-release API is introduced for these tests.
fn finished_fixture(r: &mut ChatRepository, run: &RunView, n: i64) {
    let (chat, _, create, _) = binding(r, run);
    if let Some(create) = create {
        r.connection
            .execute(
                "UPDATE chat_outbox SET state='inflight' WHERE operation_id=?1",
                [&create],
            )
            .unwrap();
        r.connection.execute("UPDATE chat_public_task_bindings SET state='inflight',lease_expires_at=created_at+30,last_error_code=NULL WHERE create_operation_id=?1",[&create]).unwrap();
        let create = Uuid::parse_str(&create).unwrap();
        let task = Uuid::parse_str(&chat).unwrap();
        r.bind_public_task(create, task, n).unwrap();
        r.bind_host_session_and_enqueue_turn(create, task, Uuid::now_v7(), Uuid::now_v7())
            .unwrap();
        let tag: String = r
            .connection
            .query_row(
                "SELECT scheduled_run_id FROM chat_outbox WHERE operation_id=?1",
                [&run.operation_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tag, run.run_id);
        assert_eq!(
            r.guard_conversation_dispatch(Uuid::parse_str(&run.operation_id).unwrap()),
            Err(ChatError::OrchestrationUnavailable)
        );
    }
    let tx = r.connection.transaction().unwrap();
    tx.execute(
        "UPDATE chat_outbox SET state='done' WHERE scheduled_run_id=?1",
        [&run.run_id],
    )
    .unwrap();
    tx.execute(
        "UPDATE chat_turns SET status='failed',submission_status='failed' WHERE session_id=?1",
        [&chat],
    )
    .unwrap();
    tx.execute("UPDATE chat_scheduled_runs SET delivery_state='terminal',native_outcome='failed' WHERE run_id=?1",[&run.run_id]).unwrap();
    tx.execute(
        "DELETE FROM chat_scheduled_reservation WHERE run_id=?1",
        [&run.run_id],
    )
    .unwrap();
    tx.commit().unwrap();
}

#[test]
fn feat155_3b1_old_grant_reopens_and_dedicated_binding_preserves_authority() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::ExecutionFoundation);
    let (p, c, g) = confirmed(&mut r, TargetMode::DedicatedChat, None, n, 3);
    drop(r);
    let mut r = open(&root.0, ScheduleStorageMode::LocalPreparation);
    assert_eq!(r.schema_version().unwrap(), 18);
    assert_eq!(grant(&r.connection, &r.scope, &g.grant_id, n).unwrap(), g);
    let a = ScheduleAuthority::local(n).unwrap();
    r.connection.execute("INSERT INTO chat_permission_preferences(owner_user_id,tenant_id,draft_mode) VALUES(?1,?2,'full')",params![r.scope.owner_user_id,r.scope.tenant_id]).unwrap();
    let request = Uuid::now_v7().to_string();
    let run = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &request, n)
        .unwrap();
    let first = binding(&r, &run);
    assert_eq!(r.read_schedule(&p.plan_id).unwrap(), p);
    assert_eq!(
        grant(&r.connection, &r.scope, &g.grant_id, n)
            .unwrap()
            .definition_digest,
        g.definition_digest
    );
    validate_grant(&r.connection, &r.scope, &a, &g.grant_id, p.revision, n).unwrap();
    let mode: String = r
        .connection
        .query_row(
            "SELECT mode FROM chat_task_permissions WHERE session_id=?1",
            [&first.0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(mode, "ask");
    let draft: String = r
        .connection
        .query_row(
            "SELECT draft_mode FROM chat_permission_preferences",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(draft, "full");
    assert!(r.list_projects().unwrap().is_empty());
    assert_eq!(
        r.session_summary(Uuid::parse_str(&first.0).unwrap())
            .unwrap()
            .session_id
            .to_string(),
        first.0
    );
    assert_eq!(
        r.project_bookmark(&first.1),
        Err(ChatError::ProjectUnavailable)
    );
    assert_eq!(
        r.remove_project(&first.1),
        Err(ChatError::ProjectUnavailable)
    );
    assert_eq!(
        r.set_project_pinned(Uuid::parse_str(&first.1).unwrap(), true, n),
        Err(ChatError::ProjectUnavailable)
    );
    let directory = r.resolve_schedule_project(&first.1).unwrap();
    assert!(r
        .register_project(&directory, b"ordinary-bookmark")
        .is_err());
    assert!(r
        .refresh_project(&first.1, &directory, b"ordinary-bookmark")
        .is_err());
    assert_eq!(
        r.prepare_manual_local(&a, &g.grant_id, p.revision, &request, n)
            .unwrap(),
        run
    );
    assert_eq!(
        r.prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n),
        Err(Error::ReservationBusy)
    );
    assert_eq!(count(&r, "chat_scheduled_runs"), 1);
    assert_eq!(count(&r, "chat_outbox"), 1);
    assert!(r.claim_next_conversation_outbox(n, 30).unwrap().is_none());
    assert_eq!(
        r.guard_conversation_dispatch(Uuid::parse_str(first.2.as_ref().unwrap()).unwrap()),
        Err(ChatError::OrchestrationUnavailable)
    );
    drop(r);
    let mut reader = open(&root.0, ScheduleStorageMode::CompatibleReader);
    assert_eq!(reader.schema_version().unwrap(), 18);
    assert!(reader
        .claim_next_conversation_outbox(n, 30)
        .unwrap()
        .is_none());
    assert_eq!(
        reader.prepare_manual_local(&a, &g.grant_id, p.revision, &request, n),
        Err(Error::StorageDisabled)
    );
    drop(reader);
    let mut r = open(&root.0, ScheduleStorageMode::LocalPreparation);
    finished_fixture(&mut r, &run, n);
    r.connection
        .execute(
            "UPDATE chat_task_permissions SET mode='auto' WHERE session_id=?1",
            [&first.0],
        )
        .unwrap();
    assert_eq!(
        r.prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n),
        Err(Error::PermissionDenied)
    );
    r.connection
        .execute(
            "UPDATE chat_task_permissions SET mode='ask' WHERE session_id=?1",
            [&first.0],
        )
        .unwrap();
    let next = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n)
        .unwrap();
    let second = binding(&r, &next);
    assert_eq!((&first.0, &first.1), (&second.0, &second.1));
    assert!(second.2.is_none());
    assert_ne!(first.3, second.3);
    assert_eq!(
        grant(&r.connection, &r.scope, &g.grant_id, n)
            .unwrap()
            .occupied_runs,
        2
    );
    if let Some(out) = std::env::var_os("YIJIE_FEAT155_CONFORMANCE_DIR") {
        std::fs::write(Path::new(&out).join("phase-3b1-native-producer.json"),serde_json::to_vec_pretty(&serde_json::json!({"GrantConfirmation":c,"GrantView":grant(&r.connection,&r.scope,&g.grant_id,n).unwrap(),"RunView":next})).unwrap()).unwrap();
    }
}

#[test]
fn feat155_3b1_replay_precedes_own_quota_expiry_and_request_conflicts() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::LocalPreparation);
    let (p, _, g) = confirmed(&mut r, TargetMode::NewChatEachRun, None, n, 1);
    let a = ScheduleAuthority::local(n).unwrap();
    let request = Uuid::now_v7().to_string();
    let run = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &request, n)
        .unwrap();
    assert_eq!(
        r.prepare_manual_local(
            &ScheduleAuthority::local(n + 3601).unwrap(),
            &g.grant_id,
            p.revision,
            &request,
            n + 3601
        )
        .unwrap(),
        run
    );
    assert_eq!(
        r.prepare_manual_local(&a, &g.grant_id, p.revision + 1, &request, n),
        Err(Error::RequestConflict)
    );
    assert_eq!(
        r.prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n),
        Err(Error::GrantExhausted)
    );
    assert_eq!(count(&r, "chat_scheduled_runs"), 1);
    assert_eq!(count(&r, "chat_projects"), 1);
    let scope = r.scope.clone();
    r.scope = ChatScope::new(Uuid::now_v7().to_string(), Uuid::now_v7().to_string()).unwrap();
    assert_eq!(
        r.prepare_manual_local(&a, &g.grant_id, p.revision, &request, n),
        Err(Error::ScopeDenied)
    );
    r.scope = scope;
}

#[test]
fn feat155_3b1_new_each_run_and_existing_managed_history_keep_distinct_targets() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::LocalPreparation);
    let (p, _, g) = confirmed(&mut r, TargetMode::NewChatEachRun, None, n, 3);
    let a = ScheduleAuthority::local(n).unwrap();
    let first = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n)
        .unwrap();
    let b1 = binding(&r, &first);
    finished_fixture(&mut r, &first, n);
    let second = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n)
        .unwrap();
    let b2 = binding(&r, &second);
    assert_ne!(b1.0, b2.0);
    assert_ne!(b1.1, b2.1);
    finished_fixture(&mut r, &second, n);
    let (existing, _, eg) = confirmed(&mut r, TargetMode::ExistingChat, Some(b1.0.clone()), n, 2);
    assert_eq!(eg.workspace.source, WorkspaceSource::ManagedSchedule);
    let third = r
        .prepare_manual_local(
            &a,
            &eg.grant_id,
            existing.revision,
            &Uuid::now_v7().to_string(),
            n,
        )
        .unwrap();
    assert_eq!(binding(&r, &third).0, b1.0);
    finished_fixture(&mut r, &third, n);
    r.delete_session_local(&b1.0).unwrap();
    assert_eq!(r.read_schedule(&p.plan_id).unwrap(), p);
    assert_eq!(
        r.read_schedule(&existing.plan_id).unwrap().target_state,
        TargetState::Missing
    );
    assert_eq!(
        r.connection
            .query_row(
                "SELECT target_deleted FROM chat_scheduled_run_bindings WHERE run_id=?1",
                [&third.run_id],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
}

#[test]
fn feat155_3b1_delete_inflight_is_rejected_and_finished_dedicated_invalidates() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::LocalPreparation);
    let (p, _, g) = confirmed(&mut r, TargetMode::DedicatedChat, None, n, 2);
    let a = ScheduleAuthority::local(n).unwrap();
    let run = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n)
        .unwrap();
    let (chat, project, _, _) = binding(&r, &run);
    assert_eq!(
        r.begin_session_deletion(Uuid::parse_str(&chat).unwrap(), Uuid::now_v7(), n),
        Err(ChatError::ConversationConflict)
    );
    assert_eq!(
        r.delete_session_local(&chat),
        Err(ChatError::ConversationConflict)
    );
    assert_eq!(count(&r, "chat_scheduled_reservation"), 1);
    finished_fixture(&mut r, &run, n);
    r.delete_session_local(&chat).unwrap();
    let missing = r.read_schedule(&p.plan_id).unwrap();
    assert_eq!(missing.target_state, TargetState::Missing);
    assert_eq!(missing.state, PlanState::Paused);
    assert!(missing.authorization_ref.is_none());
    assert!(r.resolve_schedule_project(&project).unwrap().is_dir());
    assert_eq!(
        grant(&r.connection, &r.scope, &g.grant_id, n)
            .unwrap()
            .state,
        GrantState::Stale
    );
}

#[test]
fn feat155_3b1_prepared_directory_then_revision_conflict_leaves_no_partial_rows() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::LocalPreparation);
    let (p, _, g) = confirmed(&mut r, TargetMode::DedicatedChat, None, n, 2);
    let a = ScheduleAuthority::local(n).unwrap();
    let request = Uuid::now_v7().to_string();
    let target = r.prepare_target(&p, &request).unwrap();
    let same = r.prepare_target(&p, &request).unwrap();
    assert_eq!(target.directory, same.directory);
    let mut edit = plan_request(TargetMode::DedicatedChat, None);
    edit.plan_id = Some(p.plan_id.clone());
    edit.expected_revision = Some(p.revision);
    edit.definition.content = "已确认的新内容".into();
    r.save_schedule(edit, n).unwrap();
    assert_eq!(
        r.commit_manual_preparation(&a, &g.grant_id, p.revision, &request, &target, n),
        Err(Error::GrantStale)
    );
    for table in [
        "chat_scheduled_runs",
        "chat_scheduled_reservation",
        "chat_scheduled_run_bindings",
        "chat_outbox",
        "chat_sessions",
        "chat_projects",
    ] {
        assert_eq!(count(&r, table), 0, "{table}")
    }
    assert_eq!(
        grant(&r.connection, &r.scope, &g.grant_id, n)
            .unwrap()
            .occupied_runs,
        0
    );
    assert!(target.directory.is_dir());
}

#[test]
fn feat155_3b1_normal_directory_resolution_failure_and_expired_grant_have_no_writes() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::LocalPreparation);
    let (p, _, g) = confirmed(&mut r, TargetMode::DedicatedChat, None, n, 2);
    // A never-prepared native resource is an ordinary unavailable input.
    assert!(directories::managed_path(
        &root.0.join("chat"),
        &r.scope,
        &Uuid::now_v7().to_string(),
        false
    )
    .is_err());
    assert_eq!(
        r.prepare_manual_local(
            &ScheduleAuthority::local(n + 3601).unwrap(),
            &g.grant_id,
            p.revision,
            &Uuid::now_v7().to_string(),
            n + 3601
        ),
        Err(Error::GrantExpired)
    );
    assert_eq!(count(&r, "chat_scheduled_runs"), 0);
    assert_eq!(count(&r, "chat_outbox"), 0);
}

#[cfg(target_os = "macos")]
#[test]
fn feat155_3b1_existing_user_directory_and_transaction_rollback_after_reservation() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::CompatibleReader);
    assert_eq!(r.schema_version().unwrap(), 15);
    let dir = root.0.join("user-project");
    std::fs::create_dir(&dir).unwrap();
    let selection = crate::chat::native_project::create_selection(&dir)
        .unwrap()
        .unwrap();
    let project = r
        .register_project(&selection.canonical_path, &selection.bookmark)
        .unwrap();
    let chat = r
        .create_session_and_enqueue_multimodal(
            Uuid::parse_str(&project.id).unwrap(),
            &[DraftContentBlock::Text("普通聊天".into())],
            Uuid::now_v7(),
            1,
        )
        .unwrap();
    drop(r);
    let mut r = open(&root.0, ScheduleStorageMode::ExecutionFoundation);
    let (p, _, g) = confirmed(
        &mut r,
        TargetMode::ExistingChat,
        Some(chat.session_id.to_string()),
        n,
        2,
    );
    let original_bookmark = r.project_bookmark(&project.id).unwrap();
    drop(r);
    let r = open(&root.0, ScheduleStorageMode::LocalPreparation);
    assert_eq!(r.schema_version().unwrap(), 18);
    assert_eq!(r.project_bookmark(&project.id).unwrap(), original_bookmark);
    assert_eq!(grant(&r.connection, &r.scope, &g.grant_id, n).unwrap(), g);
    assert_eq!(count(&r, "chat_messages"), 1);
    assert_eq!(count(&r, "chat_turns"), 1);
    assert_eq!(count(&r, "chat_outbox"), 1);
    drop(r);
    let reader = open(&root.0, ScheduleStorageMode::CompatibleReader);
    assert_eq!(reader.schema_version().unwrap(), 18);
    assert_eq!(
        reader
            .load_history(chat.session_id, None, Some(20))
            .unwrap()
            .turns
            .len(),
        1
    );
    drop(reader);
    let mut r = open(&root.0, ScheduleStorageMode::LocalPreparation);
    let a = ScheduleAuthority::local(n).unwrap();
    assert_eq!(g.workspace.source, WorkspaceSource::UserProject);
    assert_eq!(
        r.prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n),
        Err(Error::ReservationBusy)
    );
    // A normal cancelled, never-bound local chat is not a usable Host target.
    r.connection
        .execute("UPDATE chat_public_task_bindings SET state='failed',last_error_code='chat_conflict',lease_expires_at=NULL", [])
        .unwrap();
    r.connection
        .execute("UPDATE chat_outbox SET state='failed'", [])
        .unwrap();
    r.connection
        .execute(
            "UPDATE chat_turns SET status='failed',submission_status='failed'",
            [],
        )
        .unwrap();
    let before = count(&r, "chat_outbox");
    assert_eq!(
        r.prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n),
        Err(Error::ReservationBusy)
    );
    assert_eq!(count(&r, "chat_scheduled_runs"), 0);
    assert_eq!(count(&r, "chat_scheduled_reservation"), 0);
    assert_eq!(count(&r, "chat_outbox"), before);
    assert_eq!(
        grant(&r.connection, &r.scope, &g.grant_id, n)
            .unwrap()
            .occupied_runs,
        0
    );
    // Separately declare an ordinary existing bound-chat fixture, not a real run.
    r.connection
        .execute("UPDATE chat_public_task_bindings SET state='inflight',lease_expires_at=created_at+30,last_error_code=NULL", [])
        .unwrap();
    r.connection
        .execute(
            "UPDATE chat_outbox SET state='inflight' WHERE operation_id=?1",
            [chat.create_operation_id.to_string()],
        )
        .unwrap();
    r.bind_public_task(chat.create_operation_id, chat.task_id, n)
        .unwrap();
    r.bind_host_session_and_enqueue_turn(
        chat.create_operation_id,
        chat.task_id,
        Uuid::now_v7(),
        Uuid::now_v7(),
    )
    .unwrap();
    r.connection
        .execute("UPDATE chat_outbox SET state='done'", [])
        .unwrap();
    let run = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n)
        .unwrap();
    assert_eq!(binding(&r, &run).0, chat.session_id.to_string());
    assert_eq!(binding(&r, &run).1, project.id);
    assert_eq!(
        r.resolve_schedule_project(&project.id).unwrap(),
        selection.canonical_path
    );
    assert_eq!(r.list_projects().unwrap().len(), 1);
}

#[tokio::test]
async fn feat155_3b1_native_worker_service_prepares_once_without_enabling_run() {
    use crate::chat::keychain::{DatabaseKeyStore, ReceiptKeyStore};
    use crate::local_profile::LocalRuntimeProfile;
    struct Keys;
    impl DatabaseKeyStore for Keys {
        fn load_or_create(&self, _: bool) -> Result<DatabaseKey, ChatError> {
            Ok(DatabaseKey::from_bytes([155; 32]))
        }
    }
    impl ReceiptKeyStore for Keys {
        fn load_or_create(&self, _: bool) -> Result<ReceiptKey, ChatError> {
            Ok(ReceiptKey::from_bytes([156; 32]))
        }
    }
    let root = Temp::new();
    let n = now().unwrap();
    let scope = ChatScope::new(DEMO_FAST_OWNER_USER_ID.into(), DEMO_FAST_TENANT_ID.into()).unwrap();
    let worker = DatabaseWorker::start_with_schedule_storage(
        root.0.join("chat"),
        scope.clone(),
        Box::new(Keys),
        Box::new(Keys),
        ScheduleStorageMode::LocalPreparation,
    )
    .unwrap();
    let (p, _, g) = worker
        .call(move |r| Ok(confirmed(r, TargetMode::DedicatedChat, None, n, 2)))
        .await
        .unwrap();
    let service = ScheduleExecutionService::new(
        worker.clone(),
        NativeAuthRuntime::from_environment_with_test_profile(
            None,
            false,
            LocalRuntimeProfile::DemoFast,
        ),
        ChatAuthorizationManager::new(&scope).unwrap(),
    );
    assert_eq!(
        service.check_run(g.grant_id.clone(), p.revision).await,
        Err(Error::ExecutionNotReady)
    );
    let request = Uuid::now_v7().to_string();
    let (a, b) = tokio::join!(
        service.prepare_manual(g.grant_id.clone(), p.revision, request.clone()),
        service.prepare_manual(g.grant_id.clone(), p.revision, request)
    );
    assert_eq!(a.unwrap(), b.unwrap());
    worker
        .call(move |r| {
            assert_eq!(count(r, "chat_scheduled_runs"), 1);
            assert!(r
                .claim_next_conversation_outbox(now().unwrap(), 30)?
                .is_none());
            Ok(())
        })
        .await
        .unwrap();
    drop(service);
    drop(worker);
}

fn recovery_fixture(r: &mut ChatRepository, n: i64) -> (RunView, Uuid, Uuid, Uuid) {
    use crate::chat::schedules::recovery_generated::*;
    let (p, _, g) = confirmed(r, TargetMode::DedicatedChat, None, n, 3);
    let a = ScheduleAuthority::local(n).unwrap();
    let run = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n)
        .unwrap();
    let (chat, _, create, local) = binding(r, &run);
    let task = Uuid::now_v7();
    let session = Uuid::now_v7();
    let thread = Uuid::now_v7();
    let create = create.unwrap();
    r.connection.execute("UPDATE chat_public_task_bindings SET state='inflight',lease_expires_at=created_at+30,last_error_code=NULL WHERE create_operation_id=?1",[&create]).unwrap();
    r.bind_public_task(Uuid::parse_str(&create).unwrap(), task, n)
        .unwrap();
    r.apply_schedule_mapping(
        &a,
        &run.run_id,
        &SessionMapping {
            task_id: task.to_string(),
            agent_session_id: session.to_string(),
            mapping_state: MappingState::Bound,
            codex_thread_id: Some(thread.to_string()),
            responding_host_instance_id: Some(Uuid::now_v7().to_string()),
        },
        n,
    )
    .unwrap();
    let rt = Uuid::now_v7();
    r.apply_schedule_operation(
        &a,
        &run.run_id,
        &TurnOperationResult {
            agent_session_id: session.to_string(),
            operation_id: run.operation_id.clone(),
            state: OperationState::Accepted,
            turn_id: Some(rt.to_string()),
            responding_host_instance_id: Some(Uuid::now_v7().to_string()),
        },
        n,
    )
    .unwrap();
    assert!(r
        .native_host_origin(
            Uuid::parse_str(&chat).unwrap(),
            Uuid::parse_str(&local).unwrap()
        )
        .unwrap()
        .is_none());
    (run, Uuid::parse_str(&chat).unwrap(), rt, thread)
}
#[test]
fn feat155_3b2_forward_reader_keeps_old_unknown_and_default_15() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::LocalPreparation);
    let (p, _, g) = confirmed(&mut r, TargetMode::DedicatedChat, None, n, 3);
    let run = r
        .prepare_manual_local(
            &ScheduleAuthority::local(n).unwrap(),
            &g.grant_id,
            p.revision,
            &Uuid::now_v7().to_string(),
            n,
        )
        .unwrap();
    drop(r);
    let r = open(&root.0, ScheduleStorageMode::RecoveryFoundation);
    assert_eq!(r.schema_version().unwrap(), 19);
    let attempts: (String, String) = r
        .connection
        .query_row(
            "SELECT create_attempt,turn_attempt FROM chat_scheduled_recovery WHERE run_id=?1",
            [&run.run_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(attempts, ("unknown".into(), "unknown".into()));
    drop(r);
    let mut r = open(&root.0, ScheduleStorageMode::CompatibleReader);
    assert_eq!(r.schema_version().unwrap(), 19);
    assert!(r
        .cancel_unsent_schedule(&ScheduleAuthority::local(n).unwrap(), &run.run_id, n)
        .is_err());
    assert!(guard::held(&r.connection).unwrap());
    finished_fixture(&mut r, &run, n);
    assert!(
        r.scheduled_recovery_candidate(&ScheduleAuthority::local(n).unwrap(), n)
            .unwrap()
            .is_none(),
        "closed old history must not be reopened by recovery"
    );
    let empty = Temp::new();
    assert_eq!(
        open(&empty.0, ScheduleStorageMode::CompatibleReader)
            .schema_version()
            .unwrap(),
        15
    );
}
#[test]
fn feat155_3b2_cancel_never_sent_is_atomic_and_refunds_once() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::RecoveryFoundation);
    let (p, _, g) = confirmed(&mut r, TargetMode::DedicatedChat, None, n, 3);
    let a = ScheduleAuthority::local(n).unwrap();
    let run = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n)
        .unwrap();
    r.cancel_unsent_schedule(&a, &run.run_id, n).unwrap();
    r.cancel_unsent_schedule(&a, &run.run_id, n).unwrap();
    assert!(!guard::held(&r.connection).unwrap());
    assert!(!guard::foreground_busy(&r.connection).unwrap());
    assert_eq!(
        grant(&r.connection, &r.scope, &g.grant_id, n)
            .unwrap()
            .occupied_runs,
        0
    );
    assert!(r.claim_next_conversation_outbox(n, 30).unwrap().is_none());
}
#[test]
fn feat155_3b2_native_read_terminal_releases_in_original_fact_transaction() {
    use crate::chat::native_conversation_generated::{NativeThreadSnapshot, NativeTurn};
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::RecoveryFoundation);
    let (run, chat, rt, thread) = recovery_fixture(&mut r, n);
    let (_, _, _, local) = binding(&r, &run);
    let local = Uuid::parse_str(&local).unwrap();
    let snapshot = NativeThreadSnapshot {
        schema_version: 2,
        source: "runtime_read".into(),
        thread_id: thread.to_string(),
        turns: vec![NativeTurn {
            id: rt.to_string(),
            status: Some("failed".into()),
            error_code: None,
            items: vec![],
            items_complete: false,
            error: None,
        }],
        availability: "partial".into(),
    };
    r.native_recovery_views(chat, &[local], Some(&snapshot), true)
        .unwrap();
    assert!(!guard::held(&r.connection).unwrap());
    assert!(!guard::foreground_busy(&r.connection).unwrap());
    let state: (String, String) = r
        .connection
        .query_row(
            "SELECT delivery_state,native_outcome FROM chat_scheduled_runs WHERE run_id=?1",
            [&run.run_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(state, ("terminal".into(), "failed".into()));
    assert_eq!(count(&r, "chat_native_facts"), 1);
}
#[test]
fn feat155_3b2_stopped_unknown_releases_index_without_changing_history_or_quota() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::RecoveryFoundation);
    let (run, chat, _, _) = recovery_fixture(&mut r, n);
    let a = ScheduleAuthority::local(n).unwrap();
    let current = Uuid::now_v7().to_string();
    r.release_stopped_schedule(&a, &run.run_id, &current, n)
        .unwrap();
    assert!(guard::held(&r.connection).unwrap());
    let interrupt = Uuid::now_v7();
    r.enqueue_interrupt(chat, interrupt).unwrap();
    let claim_time = now().unwrap() + 30;
    let claimed = r
        .claim_next_conversation_outbox(claim_time, 30)
        .unwrap()
        .unwrap();
    assert_eq!(claimed.operation_id, interrupt);
    r.guard_conversation_dispatch(interrupt).unwrap();
    let original = Uuid::now_v7().to_string();
    // Ordinary declared historical-send/normal-stop facts; no process is killed.
    r.connection.execute("UPDATE chat_scheduled_recovery SET create_host_instance=?2,original_host_instance=?2,create_attempt='attempted',turn_attempt='attempted' WHERE run_id=?1",params![run.run_id,original]).unwrap();
    r.record_stopped_schedule_generation(&original).unwrap();
    r.release_stopped_schedule(&a, &run.run_id, &current, n)
        .unwrap();
    assert!(r.guard_conversation_dispatch(interrupt).is_err());
    assert!(!guard::held(&r.connection).unwrap());
    assert!(!guard::foreground_busy(&r.connection).unwrap());
    assert!(r.recovery_snapshot().unwrap().active_session_ids.is_empty());
    assert!(!r.permission_state(Some(chat)).unwrap().busy);
    r.release_stopped_schedule(&a, &run.run_id, &current, n)
        .unwrap();
    assert!(r.active_turn_context(chat).is_err());
    assert!(r.enqueue_interrupt(chat, Uuid::now_v7()).is_err());
    let (_, _, _, local) = binding(&r, &run);
    let state:(String,String,i64)=r.connection.query_row("SELECT r.delivery_state,t.status,g.occupied_runs FROM chat_scheduled_runs r JOIN chat_scheduled_run_bindings b ON b.run_id=r.run_id JOIN chat_turns t ON t.id=b.local_turn_id JOIN chat_scheduled_grants g ON g.grant_id=r.grant_id WHERE r.run_id=?1",[&run.run_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(state, ("uncertain".into(), "streaming".into(), 1));
    // Query after the real enqueue time and claim lease; the fixture's earlier
    // second could hide an eligible stale retry. No system clock is changed.
    assert!(r
        .claim_next_conversation_outbox(claim_time + 31, 30)
        .unwrap()
        .is_none());
    // Reuse the existing ordinary submission API: the old index must no longer
    // occupy this chat, while the unknown row remains present and unchanged.
    let next = r.enqueue_turn(chat, "正常下一轮", Uuid::now_v7()).unwrap();
    assert_ne!(next.to_string(), local);
    assert!(guard::foreground_busy(&r.connection).unwrap());
    drop(r);
    let r = open(&root.0, ScheduleStorageMode::CompatibleReader);
    assert!(guard::foreground_busy(&r.connection).unwrap());
}
#[test]
fn feat155_3b2_recovery_reads_survive_grant_expiry_and_reject_different_identity() {
    use crate::chat::schedules::recovery_generated::*;
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::RecoveryFoundation);
    let (run, _, rt, _) = recovery_fixture(&mut r, n);
    let later = n + 7200;
    let a = ScheduleAuthority::local(later).unwrap();
    let c = r.scheduled_recovery_candidate(&a, later).unwrap().unwrap();
    let mut receipt = TurnOperationResult {
        agent_session_id: c.session.unwrap().to_string(),
        operation_id: run.operation_id.clone(),
        state: OperationState::Accepted,
        turn_id: Some(rt.to_string()),
        responding_host_instance_id: None,
    };
    r.apply_schedule_operation(&a, &run.run_id, &receipt, later)
        .unwrap();
    let mut pending = receipt.clone();
    pending.state = OperationState::Pending;
    pending.turn_id = None;
    r.apply_schedule_operation(&a, &run.run_id, &pending, later)
        .unwrap();
    assert!(r.cancel_unsent_schedule(&a, &run.run_id, later).is_err());
    assert_eq!(
        r.scheduled_recovery_candidate(&a, later)
            .unwrap()
            .unwrap()
            .runtime_turn,
        Some(rt)
    );
    let attempt: String = r
        .connection
        .query_row(
            "SELECT turn_attempt FROM chat_scheduled_recovery WHERE run_id=?1",
            [&run.run_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(attempt, "attempted");
    receipt.turn_id = Some(Uuid::now_v7().to_string());
    assert!(r
        .apply_schedule_operation(&a, &run.run_id, &receipt, later)
        .is_err());
    assert!(guard::held(&r.connection).unwrap());
}

#[test]
fn feat155_3b2_released_queued_history_is_not_cancelled_by_deletion() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::RecoveryFoundation);
    let (run, chat, _, _) = recovery_fixture(&mut r, n);
    let a = ScheduleAuthority::local(n).unwrap();
    let (_, _, _, local) = binding(&r, &run);
    // Declared unknown submission with a known, normally stopped owner generation.
    let old = Uuid::now_v7().to_string();
    r.connection.execute("UPDATE chat_scheduled_recovery SET create_attempt='attempted',create_host_instance=?2,turn_attempt='attempted',original_host_instance=?2 WHERE run_id=?1",params![run.run_id,old]).unwrap();
    r.connection
        .execute(
            "UPDATE chat_turns SET status='queued',submission_status='uncertain' WHERE id=?1",
            [&local],
        )
        .unwrap();
    r.record_stopped_schedule_generation(&old).unwrap();
    r.release_stopped_schedule(&a, &run.run_id, &Uuid::now_v7().to_string(), n)
        .unwrap();
    let deletion = Uuid::now_v7();
    r.begin_session_deletion(chat, deletion, n).unwrap();
    let submission: String = r
        .connection
        .query_row(
            "SELECT submission_status FROM chat_turns WHERE id=?1",
            [&local],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(submission, "uncertain");
    assert!(r.claim_next_deletion(n, 30).unwrap().is_some());
    assert!(r.claim_next_conversation_outbox(n, 30).unwrap().is_none());
}

#[test]
fn feat155_3c2_schema21_reopens_old_manual_receipts_and_chat_without_activation() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::DispatchFoundation);
    let a = ScheduleAuthority::local(n).unwrap();
    let (p, _, g) = confirmed(&mut r, TargetMode::DedicatedChat, None, n, 1);
    let request = Uuid::now_v7().to_string();
    let run = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &request, n)
        .unwrap();
    let hash: String = r
        .connection
        .query_row(
            "SELECT request_digest FROM chat_scheduled_runs WHERE run_id=?1",
            [&run.run_id],
            |r| r.get(0),
        )
        .unwrap();
    let before = count(&r, "chat_sessions");
    drop(r);
    let mut r = open(&root.0, ScheduleStorageMode::TriggerFoundation);
    assert_eq!(r.schema_version().unwrap(), 21);
    assert_eq!(
        r.prepare_manual_local(&a, &g.grant_id, p.revision, &request, n)
            .unwrap(),
        run
    );
    assert_eq!(
        r.connection
            .query_row(
                "SELECT request_digest FROM chat_scheduled_runs WHERE run_id=?1",
                [&run.run_id],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        hash
    );
    assert_eq!(count(&r, "chat_sessions"), before);
    assert_eq!(count(&r, "chat_scheduled_trigger_facts"), 0);
    drop(r);
    let mut reader = open(&root.0, ScheduleStorageMode::CompatibleReader);
    assert_eq!(reader.schema_version().unwrap(), 21);
    assert_eq!(reader.read_scheduled_run(&a, &run.run_id, n).unwrap(), run);
    assert!(reader
        .claim_next_conversation_outbox(n, 10)
        .unwrap()
        .is_none());
    assert_eq!(
        reader.prepare_manual_local(&a, &g.grant_id, p.revision, &request, n),
        Err(Error::StorageDisabled)
    );
    let fresh = Temp::new();
    let normal = open(&fresh.0, ScheduleStorageMode::CompatibleReader);
    assert_eq!(normal.schema_version().unwrap(), 15);
}

#[path = "timing_tests.rs"]
mod timing_tests;

#[cfg(target_os = "macos")]
fn cleanup_chat(r: &mut ChatRepository, root: &Path) -> crate::chat::database::PendingConversation {
    let dir = root.join("ordinary");
    std::fs::create_dir(&dir).unwrap();
    let selection = crate::chat::native_project::create_selection(&dir)
        .unwrap()
        .unwrap();
    let project = r
        .register_project(&selection.canonical_path, &selection.bookmark)
        .unwrap();
    r.create_session_and_enqueue(
        Uuid::parse_str(&project.id).unwrap(),
        "普通清理回归",
        Uuid::now_v7(),
    )
    .unwrap()
}

#[cfg(target_os = "macos")]
#[test]
fn cancelled_queue_cleanup_recovers_persisted_unstarted_chats_and_releases_lane() {
    for attempts in [0, 16] {
        let root = Temp::new();
        let n = now().unwrap();
        let mut r = open(&root.0, ScheduleStorageMode::TimingFoundation);
        let chat = cleanup_chat(&mut r, &root.0);
        if attempts > 0 {
            // Declared exhausted session-initialization history. No start_turn
            // has been queued, and no Host or model is called by this test.
            r.connection
                .execute(
                    "UPDATE chat_outbox SET state='failed',attempt_count=?1 WHERE operation_id=?2",
                    params![attempts, chat.create_operation_id.to_string()],
                )
                .unwrap();
        }
        let deletion = Uuid::now_v7();
        r.begin_session_deletion(chat.session_id, deletion, n)
            .unwrap();
        assert!(guard::foreground_busy(&r.connection).unwrap());
        drop(r);
        let mut r = open(&root.0, ScheduleStorageMode::TimingFoundation);
        let claimed = r.claim_next_deletion(n + 1, 30).unwrap().unwrap();
        assert_eq!(claimed.operation_id, deletion);
        assert!(r.claim_next_deletion(n + 1, 30).unwrap().is_none());
        r.complete_local_deletion(deletion).unwrap();
        let receipt = r.finalize_deletion_receipt(deletion, n + 1).unwrap();
        assert_eq!(receipt.completed_at, Some(n + 1));
        assert_eq!(count(&r, "chat_deletion_jobs"), 0);
        assert!(!guard::foreground_busy(&r.connection).unwrap());
        let (plan, _, grant) = confirmed(&mut r, TargetMode::DedicatedChat, None, n + 2, 1);
        assert!(r
            .prepare_manual_local(
                &ScheduleAuthority::local(n + 2).unwrap(),
                &grant.grant_id,
                plan.revision,
                &Uuid::now_v7().to_string(),
                n + 2
            )
            .is_ok());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn cancelled_queue_cleanup_distinguishes_unstarted_from_attempted_turns() {
    for attempted in [false, true] {
        let root = Temp::new();
        let mut r = open(&root.0, ScheduleStorageMode::TimingFoundation);
        let chat = cleanup_chat(&mut r, &root.0);
        let n = now().unwrap();
        r.claim_next_conversation_outbox(n + 1, 30)
            .unwrap()
            .unwrap();
        r.bind_public_task(chat.create_operation_id, chat.task_id, n + 1)
            .unwrap();
        r.bind_host_session_and_enqueue_turn(
            chat.create_operation_id,
            chat.task_id,
            Uuid::now_v7(),
            Uuid::now_v7(),
        )
        .unwrap();
        if attempted {
            r.claim_next_conversation_outbox(n + 2, 30)
                .unwrap()
                .unwrap();
        }
        let deletion = Uuid::now_v7();
        r.begin_session_deletion(chat.session_id, deletion, n + 3)
            .unwrap();
        let claimed = r.claim_next_deletion(n + 4, 30).unwrap();
        assert!(claimed.is_some());
        // Both unstarted and attempted submissions require the existing Host
        // cleanup receipt; claiming work never proves Runtime cessation.
        assert!(r.complete_local_deletion(deletion).is_err());
        assert!(guard::foreground_busy(&r.connection).unwrap());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn cancelled_queue_cleanup_keeps_live_uncertain_and_bound_turns_blocked() {
    for (status, submission, runtime_bound) in [
        ("queued", "uncertain", false),
        ("queued", "submitted", false),
        ("queued", "cancelled", true),
        ("streaming", "cancelled", false),
        ("stopping", "cancelled", false),
    ] {
        let root = Temp::new();
        let n = now().unwrap();
        let mut r = open(&root.0, ScheduleStorageMode::TimingFoundation);
        let chat = cleanup_chat(&mut r, &root.0);
        r.begin_session_deletion(chat.session_id, Uuid::now_v7(), n)
            .unwrap();
        // Ordinary declared persisted states; no process failures or injection.
        r.connection.execute("UPDATE chat_turns SET status=?1,submission_status=?2,runtime_turn_id=?3 WHERE id=?4", params![status, submission, runtime_bound.then(||Uuid::now_v7().to_string()), chat.turn_id.to_string()]).unwrap();
        assert!(
            r.claim_next_deletion(n + 1, 30).unwrap().is_none(),
            "{status}/{submission}/{runtime_bound}"
        );
        assert!(guard::foreground_busy(&r.connection).unwrap());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn feat155_daily_failed_legacy_queue_and_exhausted_cleanup_do_not_hold_global_lane() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::TimingFoundation);
    let dir = root.0.join("ordinary");
    std::fs::create_dir(&dir).unwrap();
    let selection = crate::chat::native_project::create_selection(&dir)
        .unwrap()
        .unwrap();
    let project = r
        .register_project(&selection.canonical_path, &selection.bookmark)
        .unwrap();
    let chat = r
        .create_session_and_enqueue(
            Uuid::parse_str(&project.id).unwrap(),
            "declared legacy history",
            Uuid::now_v7(),
        )
        .unwrap();
    assert!(guard::foreground_busy(&r.connection).unwrap());
    // Declared historical v1 failure, no process or request is executed.
    r.connection
        .execute(
            "UPDATE chat_outbox SET state='failed',attempt_count=1 WHERE session_id=?1",
            [chat.session_id.to_string()],
        )
        .unwrap();
    r.connection
        .execute(
            "UPDATE chat_public_task_bindings SET state='failed',last_error_code='chat_protocol_error' WHERE session_id=?1",
            [chat.session_id.to_string()],
        )
        .unwrap();
    assert!(!guard::foreground_busy(&r.connection).unwrap());
    let state = || {
        r.connection
            .query_row(
                "SELECT status FROM chat_turns WHERE session_id=?1",
                [chat.session_id.to_string()],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
    };
    assert_eq!(state(), "queued");
    for submission in ["uncertain", "submitted"] {
        r.connection
            .execute(
                "UPDATE chat_turns SET submission_status=?2 WHERE session_id=?1",
                params![chat.session_id.to_string(), submission],
            )
            .unwrap();
        assert!(guard::foreground_busy(&r.connection).unwrap());
    }
    r.connection.execute("UPDATE chat_turns SET submission_status='queued',runtime_turn_id=?2 WHERE session_id=?1", params![chat.session_id.to_string(),Uuid::now_v7().to_string()]).unwrap();
    assert!(guard::foreground_busy(&r.connection).unwrap());
    r.connection
        .execute(
            "UPDATE chat_turns SET runtime_turn_id=NULL WHERE session_id=?1",
            [chat.session_id.to_string()],
        )
        .unwrap();
    r.connection
        .execute(
            "UPDATE chat_outbox SET state='inflight' WHERE session_id=?1",
            [chat.session_id.to_string()],
        )
        .unwrap();
    assert!(guard::foreground_busy(&r.connection).unwrap());
    r.connection
        .execute(
            "UPDATE chat_outbox SET state='failed' WHERE session_id=?1",
            [chat.session_id.to_string()],
        )
        .unwrap();
    let deletion = Uuid::now_v7();
    r.begin_session_deletion(chat.session_id, deletion, n)
        .unwrap();
    assert!(guard::foreground_busy(&r.connection).unwrap());
    r.connection.execute("UPDATE chat_deletion_jobs SET outcome_code='retry_limit_exceeded',lease_expires_at=0 WHERE operation_id=?1", [deletion.to_string()]).unwrap();
    assert!(!guard::foreground_busy(&r.connection).unwrap());
    r.connection
        .execute(
            "UPDATE chat_deletion_jobs SET lease_expires_at=?2 WHERE operation_id=?1",
            params![deletion.to_string(), n + 30],
        )
        .unwrap();
    assert!(guard::foreground_busy(&r.connection).unwrap());
    r.connection
        .execute(
            "UPDATE chat_deletion_jobs SET lease_expires_at=0 WHERE operation_id=?1",
            [deletion.to_string()],
        )
        .unwrap();
    let (plan, _, grant) = confirmed(&mut r, TargetMode::DedicatedChat, None, n, 1);
    let run = r
        .prepare_manual_local(
            &ScheduleAuthority::local(n).unwrap(),
            &grant.grant_id,
            plan.revision,
            &Uuid::now_v7().to_string(),
            n,
        )
        .unwrap();
    assert_eq!(count(&r, "chat_scheduled_runs"), 1);
    assert_eq!(count(&r, "chat_deletion_jobs"), 1);
    let (_, _, create, _) = binding(&r, &run);
    assert!(super::super::dispatch::validate_operation(
        &r.connection,
        &r.scope,
        &ScheduleAuthority::local(n).unwrap(),
        Uuid::parse_str(&create.unwrap()).unwrap(),
        n,
        false,
        None
    )
    .is_ok());
    assert!(read_run(&r.connection, &r.scope, &run.run_id).is_ok());
}

#[test]
fn feat155_daily_cancelled_uncreated_dedicated_target_gets_fresh_operation() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::TimingFoundation);
    let (p, _, g) = confirmed(&mut r, TargetMode::DedicatedChat, None, n, 2);
    let a = ScheduleAuthority::local(n).unwrap();
    let first = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n)
        .unwrap();
    let before = binding(&r, &first);
    r.cancel_unsent_schedule(&a, &first.run_id, n).unwrap();
    let second = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n)
        .unwrap();
    let after = binding(&r, &second);
    assert_ne!(before.0, after.0);
    assert_eq!(before.1, after.1);
    assert_ne!(before.2, after.2);
    assert_eq!(binding(&r, &first), before);
    let old:(String,i64)=r.connection.query_row("SELECT r.delivery_state,e.refunded FROM chat_scheduled_runs r JOIN chat_scheduled_recovery e ON e.run_id=r.run_id WHERE r.run_id=?1",[&first.run_id],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(old, ("cancelled".into(), 1));
    assert!(super::super::dispatch::validate_operation(
        &r.connection,
        &r.scope,
        &a,
        Uuid::parse_str(&after.2.unwrap()).unwrap(),
        n,
        false,
        None
    )
    .is_ok());
    assert!(super::super::dispatch::validate_operation(
        &r.connection,
        &r.scope,
        &a,
        Uuid::parse_str(&before.2.unwrap()).unwrap(),
        n,
        false,
        None
    )
    .is_err());
}

#[test]
fn feat156_schedule_model_is_in_grant_run_and_first_turn_snapshot() {
    #[cfg(feature = "kimi-k31-pro-candidate")]
    if crate::chat::model_test_support::run_in_current_model_environment(concat!(
        module_path!(),
        "::feat156_schedule_model_is_in_grant_run_and_first_turn_snapshot"
    )) {
        return;
    }
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::LocalPreparation);
    let (old, _, old_grant) = confirmed(&mut r, TargetMode::NewChatEachRun, None, n, 1);
    crate::chat::model_test_support::migrate_active_store(&mut r.connection, 28);
    assert_eq!(
        grant(&r.connection, &r.scope, &old_grant.grant_id, n)
            .unwrap()
            .definition_digest,
        old_grant.definition_digest
    );
    assert!(r
        .read_schedule(&old.plan_id)
        .unwrap()
        .definition
        .model_profile
        .is_none());
    let mut request = plan_request(TargetMode::NewChatEachRun, None);
    request.definition.model_profile = Some(
        serde_json::from_value(serde_json::json!(
            crate::chat::model_test_support::active_profile()
        ))
        .unwrap(),
    );
    let p = r.save_schedule(request, n).unwrap();
    let g = r
        .confirm_schedule_grant(
            &ScheduleAuthority::local(n).unwrap(),
            GrantConfirmation {
                request_id: Uuid::now_v7().to_string(),
                plan_id: p.plan_id.clone(),
                expected_revision: p.revision,
                max_runs: 1,
                expires_at: n + 3600,
            },
            n,
        )
        .unwrap();
    let p = r.read_schedule(&p.plan_id).unwrap();
    let operation = Uuid::now_v7().to_string();
    let run = r
        .prepare_manual_local(
            &ScheduleAuthority::local(n).unwrap(),
            &g.grant_id,
            p.revision,
            &operation,
            n,
        )
        .unwrap();
    let raw: String = r
        .connection
        .query_row(
            "SELECT snapshot_json FROM chat_scheduled_runs WHERE run_id=?1",
            [&run.run_id],
            |r| r.get(0),
        )
        .unwrap();
    let snapshot: PlanView = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        snapshot.definition.model_profile,
        Some(
            serde_json::from_value(serde_json::json!(
                crate::chat::model_test_support::active_profile()
            ))
            .unwrap()
        )
    );
    assert_eq!(
        r.model_operation_profile(Uuid::parse_str(&run.operation_id).unwrap())
            .unwrap()
            .as_deref(),
        Some(crate::chat::model_test_support::active_profile())
    );
    let (_, _, create, _) = binding(&r, &run);
    assert_eq!(
        r.model_operation_profile(Uuid::parse_str(&create.unwrap()).unwrap())
            .unwrap()
            .as_deref(),
        Some(crate::chat::model_test_support::active_profile())
    );
    assert_eq!(
        r.prepare_manual_local(
            &ScheduleAuthority::local(n).unwrap(),
            &g.grant_id,
            p.revision,
            &operation,
            n
        )
        .unwrap(),
        run
    );
}

#[test]
#[ignore = "requires explicit local demo_fast model writer environment"]
fn feat156_bound_targets_reject_changed_model_without_consuming_grant() {
    assert!(crate::chat::models::enabled());
    for mode in [TargetMode::DedicatedChat, TargetMode::ExistingChat] {
        let root = Temp::new();
        let n = now().unwrap();
        let mut r = open(&root.0, ScheduleStorageMode::LocalPreparation);
        crate::chat::migrations::migrate_to_target(&mut r.connection, 28).unwrap();
        let a = ScheduleAuthority::local(n).unwrap();
        let mut initial = plan_request(TargetMode::DedicatedChat, None);
        initial.definition.model_profile = Some(PlanDefinitionModelProfile::KimiK3MaxV1);
        let original = r.save_schedule(initial, n).unwrap();
        let approve = |r: &mut ChatRepository, p: &PlanView| {
            r.confirm_schedule_grant(
                &a,
                GrantConfirmation {
                    request_id: Uuid::now_v7().to_string(),
                    plan_id: p.plan_id.clone(),
                    expected_revision: p.revision,
                    max_runs: 2,
                    expires_at: n + 3600,
                },
                n,
            )
            .unwrap()
        };
        let g = approve(&mut r, &original);
        let p = r.read_schedule(&original.plan_id).unwrap();
        let first = r
            .prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n)
            .unwrap();
        let (chat, _, _, _) = binding(&r, &first);
        finished_fixture(&mut r, &first, n);
        let (p, g) = if mode == TargetMode::ExistingChat {
            let mut request = plan_request(mode, Some(chat.clone()));
            request.definition.model_profile = Some(PlanDefinitionModelProfile::KimiK3MaxV1);
            let p = r.save_schedule(request, n).unwrap();
            let g = approve(&mut r, &p);
            (r.read_schedule(&p.plan_id).unwrap(), g)
        } else {
            (p, g)
        };
        let chat_id = Uuid::parse_str(&chat).unwrap();
        let host = r
            .agent_session_id_for_session_optional_model(chat_id)
            .unwrap()
            .unwrap();
        r.sync_model_selection(
            chat_id,
            crate::chat::models_generated::Selection {
                schema_version: crate::chat::models::schema_version(),
                #[cfg(feature = "kimi-k31-pro-candidate")]
                availability: crate::chat::models_generated::SelectionAvailability::Ready,
                agent_session_id: host.to_string(),
                revision: 2,
                profile_id: Some(crate::chat::models_generated::ProfileId::MinimaxM3HighV1),
                state: crate::chat::models_generated::SelectionState::Ready,
                operation_id: None,
            },
        )
        .unwrap();
        let before = grant(&r.connection, &r.scope, &g.grant_id, n).unwrap();
        let rejected = Uuid::now_v7().to_string();
        assert_eq!(
            r.prepare_manual_local(&a, &g.grant_id, p.revision, &rejected, n),
            Err(Error::GrantStale)
        );
        assert_eq!(
            grant(&r.connection, &r.scope, &g.grant_id, n).unwrap(),
            before
        );
        assert_eq!(
            r.connection
                .query_row(
                    "SELECT count(*) FROM chat_scheduled_runs WHERE request_id=?1",
                    [&rejected],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            0
        );
        assert_eq!(
            r.model_operation_profile(Uuid::parse_str(&first.operation_id).unwrap())
                .unwrap()
                .as_deref(),
            Some("kimi-k3-max-v1")
        );
        let mut update = SavePlanRequest {
            request_id: Uuid::now_v7().to_string(),
            plan_id: Some(p.plan_id.clone()),
            expected_revision: Some(p.revision),
            definition: p.definition.clone(),
        };
        assert_eq!(
            r.save_schedule(update.clone(), n),
            Err(ScheduleErrorCode::TargetUnavailable)
        );
        update.definition.model_profile = Some(PlanDefinitionModelProfile::MinimaxM3HighV1);
        let changed = r.save_schedule(update, n).unwrap();
        assert!(r
            .prepare_manual_local(
                &a,
                &g.grant_id,
                changed.revision,
                &Uuid::now_v7().to_string(),
                n
            )
            .is_err());
        let renewed = approve(&mut r, &changed);
        let changed = r.read_schedule(&changed.plan_id).unwrap();
        let next = r
            .prepare_manual_local(
                &a,
                &renewed.grant_id,
                changed.revision,
                &Uuid::now_v7().to_string(),
                n,
            )
            .unwrap();
        assert_eq!(binding(&r, &next).0, chat);
        assert_eq!(
            r.model_operation_profile(Uuid::parse_str(&next.operation_id).unwrap())
                .unwrap()
                .as_deref(),
            Some("minimax-m3-high-v1")
        );
    }
}

#[test]
fn feat156_workspace_migration_retains_prior_grant_run_and_proofs() {
    let root = Temp::new();
    let n = now().unwrap();
    let mut r = open(&root.0, ScheduleStorageMode::TimingFoundation);
    let (p, _, g) = confirmed(&mut r, TargetMode::DedicatedChat, None, n, 2);
    let a = ScheduleAuthority::local(n).unwrap();
    let run = r
        .prepare_manual_local(&a, &g.grant_id, p.revision, &Uuid::now_v7().to_string(), n)
        .unwrap();
    finished_fixture(&mut r, &run, n);
    let before_grant = grant(&r.connection, &r.scope, &g.grant_id, n).unwrap();
    let before_run = read_run(&r.connection, &r.scope, &run.run_id).unwrap();
    let before_snapshot: String = r
        .connection
        .query_row(
            "SELECT snapshot_json FROM chat_scheduled_runs WHERE run_id=?1",
            [&run.run_id],
            |row| row.get(0),
        )
        .unwrap();
    crate::chat::migrations::migrate_to_target(&mut r.connection, 29).unwrap();
    assert_eq!(
        grant(&r.connection, &r.scope, &g.grant_id, n).unwrap(),
        before_grant
    );
    assert_eq!(
        read_run(&r.connection, &r.scope, &run.run_id).unwrap(),
        before_run
    );
    assert_eq!(
        r.connection
            .query_row(
                "SELECT snapshot_json FROM chat_scheduled_runs WHERE run_id=?1",
                [&run.run_id],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        before_snapshot
    );
    assert_eq!(
        r.connection
            .query_row("PRAGMA foreign_keys", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        r.connection
            .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap(),
        0
    );
    assert_eq!(r.connection.query_row("SELECT count(*) FROM sqlite_master WHERE type='trigger' AND name IN ('chat_scheduled_quiescent_proof','chat_scheduled_timing_ended')", [], |row| row.get::<_, i64>(0)).unwrap(), 2);
    crate::chat::migrations::migrate_to_target(&mut r.connection, 28).unwrap();
    assert_eq!(r.schema_version().unwrap(), 29);
    assert_eq!(
        read_run(&r.connection, &r.scope, &run.run_id).unwrap(),
        before_run
    );
}
