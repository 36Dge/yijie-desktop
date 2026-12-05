use super::*;
use crate::chat::native_conversation::NativeDisplayBuffer;
use crate::native_auth::personal::Admission;

fn admitted(task: Uuid) -> Admission {
    Admission::from_response(serde_json::json!({
        "state": "accepted", "task_id": task, "send_id": Uuid::now_v7(),
        "claim_deadline": chrono::Utc::now() + chrono::Duration::minutes(2)
    }))
    .unwrap()
}

fn complete_turn(repo: &mut ChatRepository, session: Uuid, now: i64) {
    let ctx = repo.active_turn_context(session).unwrap();
    let event = serde_json::from_value(serde_json::json!({
        "schema_version":13, "event_id":Uuid::now_v7(), "stream_id":Uuid::now_v7(),
        "sequence":1, "occurred_at":chrono::Utc::now(), "task_id":ctx.task_id,
        "agent_session_id":ctx.agent_session_id, "codex_thread_id":ctx.codex_thread_id,
        "event_type":"native.notification", "terminal":true,
        "payload":{"native":{"source":"runtime_notification","method":"turn/completed",
            "threadId":ctx.codex_thread_id,"turnId":ctx.runtime_turn_id,"availability":"available",
            "turn":{"id":ctx.runtime_turn_id,"status":"completed","items":[],"itemsComplete":true}}}
    }))
    .unwrap();
    let mut buffer = NativeDisplayBuffer::new(ctx.clone(), None).unwrap();
    buffer.observe(&event).unwrap();
    repo.commit_native_view(&ctx, buffer.view, Some(&event), now)
        .unwrap();
}

fn deliver_and_complete(
    repo: &mut ChatRepository,
    local: selection_generated::SubmissionReceipt,
    revision: i64,
    now: i64,
    agent: Uuid,
    thread: Uuid,
) -> Pending {
    let p = repo
        .pending_market_with_experts(now, true)
        .unwrap()
        .unwrap();
    assert_eq!(local.submission_operation_id, p.operation.to_string());
    assert_eq!(p.turn_operation.to_string(), local.turn_operation_id);
    assert_ne!(p.operation, p.turn_operation);
    repo.claim_market_delivery(p.turn_operation).unwrap();
    let host = Uuid::now_v7();
    let body = repo.market_body(&p, now, None).unwrap();
    assert_eq!(body.intent.expected_revision, revision);
    assert_eq!(
        body.agent_session_id,
        (revision != 0).then(|| agent.to_string())
    );
    let expected_text = if revision == 0 {
        "拟一份分镜草稿"
    } else {
        "按十秒细化分镜"
    };
    assert!(
        matches!(body.content_blocks.as_slice(), [wire::ContentBlock::Text(v)] if v.text == expected_text)
    );
    assert_eq!(body.snapshot.turn_operation_id, local.turn_operation_id);
    assert_eq!(body.submission_operation_id, local.submission_operation_id);
    repo.begin_delivery_send(p.turn_operation, "create")
        .unwrap();
    repo.begin_market_turn_send(p.operation, p.turn_operation, &host.to_string(), now)
        .unwrap();
    let receipt = wire::SubmissionReceipt {
        host_instance_id: host.to_string(),
        runtime_generation: Some(Uuid::now_v7().to_string()),
        task_id: p.task.unwrap().to_string(),
        local_session_id: p.session.to_string(),
        submission_operation_id: local.submission_operation_id,
        turn_operation_id: local.turn_operation_id,
        selection_digest: local.selection_digest,
        state: wire::SubmissionState::Accepted,
        agent_session_id: Some(agent.to_string()),
        native_thread_id: Some(thread.to_string()),
        native_turn_id: Some(Uuid::now_v7().to_string()),
        profile_id: body.intent.profile_id,
        model_revision: revision.max(1),
    };
    if let Some(snapshot) = p.expert_snapshot.clone() {
        repo.expert_accept(
            &p,
            &expert_wire::PrivateReceipt {
                receipt,
                expert_snapshot: snapshot,
            },
        )
        .unwrap();
    } else {
        repo.market_accept(&p, &receipt).unwrap();
    }
    assert_eq!(
        repo.local_submissions(p.session, &[p.turn]).unwrap()[0].status,
        "submitted"
    );
    complete_turn(repo, p.session, now);
    assert!(repo
        .pending_market_with_experts(now + 10, true)
        .unwrap()
        .is_none());
    assert!(repo
        .claim_next_conversation_outbox(now + 10, 30)
        .unwrap()
        .is_none());
    p
}

#[test]
fn account_first_and_followup_dispatch_across_models_and_families() {
    if crate::chat::model_test_support::run_in_current_model_environment(concat!(
        module_path!(),
        "::account_first_and_followup_dispatch_across_models_and_families"
    )) {
        return;
    }
    for profile in [
        "minimax-m3-high-v1",
        "kimi-k3-1-pro-high-v1",
        "kimi-k3-1-pro-max-v1",
    ] {
        for expert in [true, false] {
            let mut f = Fixture::new();
            let task = Uuid::now_v7();
            let agent = Uuid::now_v7();
            let thread = Uuid::now_v7();
            let now = crate::chat::connectors::now().unwrap();
            let mut session = None;
            for revision in [0, 2] {
                let send = admitted(task);
                let local = f
                    .repo()
                    .enqueue_account_dispatch_fixture(session, profile, expert, &send);
                assert_eq!(local.turn_operation_id, send.send_id.to_string());
                let p = deliver_and_complete(f.repo(), local, revision, now, agent, thread);
                if session.is_none() {
                    session = Some(p.session);
                    let selection = serde_json::from_value(serde_json::json!({
                        "schema_version": 2, "agent_session_id": agent, "profile_id": profile,
                        "state": "ready", "revision": 2, "availability": "ready"
                    }))
                    .unwrap();
                    f.repo().sync_model_selection(p.session, selection).unwrap();
                }
            }
        }
    }
}

#[tokio::test]
async fn account_deferred_reply_yields_and_old_requests_settle_after_reopen() {
    use crate::chat::{
        authorization::AuthoritativeChatProjection,
        keychain::{ProtectedDatabaseKeyStore, ProtectedReceiptKeyStore},
        public_tasks::FixedPublicTaskControlPlane,
        sidecar::HostConnection,
    };
    if crate::chat::model_test_support::run_in_current_model_environment(concat!(
        module_path!(),
        "::account_deferred_reply_yields_and_old_requests_settle_after_reopen"
    )) {
        return;
    }
    // This exact-test child owns its local environment and temporary account.
    for flag in [
        "YIJIE_EXPERTS_ENABLED",
        "YIJIE_MARKET_CONNECTORS_ENABLED",
        "YIJIE_RUNTIME_PERMISSIONS_ENABLED",
    ] {
        std::env::set_var(flag, "true");
    }
    let root = std::env::temp_dir().join(format!("account-dispatch-{}", Uuid::now_v7()));
    let scope = ChatScope::new(Uuid::now_v7().to_string(), Uuid::now_v7().to_string()).unwrap();
    let open = || {
        DatabaseWorker::start(
            root.join("chat"),
            scope.clone(),
            Box::new(ProtectedDatabaseKeyStore::new_local_demo(root.join("keys/db")).unwrap()),
            Box::new(ProtectedReceiptKeyStore::new_local_demo(root.join("keys/receipt")).unwrap()),
        )
        .unwrap()
    };
    let worker = open();
    let now = crate::chat::connectors::now().unwrap();
    let (reply, next_chat) = worker
        .call(move |repo| {
            crate::chat::model_test_support::migrate_active_store(&mut repo.connection, 34);
            let task = Uuid::now_v7();
            let profile = "minimax-m3-high-v1";
            let first = repo.enqueue_account_dispatch_fixture(None, profile, true, &admitted(task));
            let first = deliver_and_complete(repo, first, 0, now, Uuid::now_v7(), Uuid::now_v7());
            let reply = repo.enqueue_account_dispatch_fixture(
                Some(first.session),
                profile,
                true,
                &admitted(task),
            );
            let next_chat = repo.enqueue_account_dispatch_fixture(
                None,
                "kimi-k3-1-pro-high-v1",
                true,
                &admitted(Uuid::now_v7()),
            );
            let oldest = repo.pending_market(now)?.unwrap();
            assert_eq!(oldest.operation.to_string(), reply.submission_operation_id);
            repo.defer_pending_market(oldest.operation, ChatError::SidecarUnavailable, now)?;
            assert_eq!(
                repo.pending_market(now)?.unwrap().operation.to_string(),
                next_chat.submission_operation_id
            );
            Ok((reply, next_chat))
        })
        .await
        .unwrap();
    drop(worker);

    let worker = open();
    let authority = ChatAuthorizationManager::new(&scope).unwrap();
    let projection = AuthoritativeChatProjection::from_trusted_native_projection(
        scope.tenant_uuid().unwrap(),
        1,
        now + 120,
        crate::local_profile::demo_fast_capabilities(),
    )
    .unwrap();
    authority.bind(projection, now).unwrap();
    let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let host = HostBridge::from_connection(HostConnection {
        port: socket.local_addr().unwrap().port(),
        token_path: root.join("token"),
        instance_nonce: Uuid::now_v7().to_string(),
    })
    .unwrap();
    let lifecycle = Lifecycle::default();
    let public_tasks = FixedPublicTaskControlPlane::new([]);
    for (local, at) in [(next_chat, now), (reply, now + 5)] {
        let outcome = next(
            &worker,
            &host,
            &authority,
            &public_tasks,
            &lifecycle,
            lifecycle.permit().unwrap(),
            at,
        )
        .await
        .unwrap();
        let session = id(&local.session_id).unwrap();
        let turn = id(&local.local_turn_id).unwrap();
        assert_eq!(
            outcome,
            Some(DispatchOutcome::TurnSubmissionFailed {
                operation_id: id(&local.turn_operation_id).unwrap(),
                session_id: session,
                turn_id: turn,
            })
        );
        assert_eq!(
            worker.local_submissions(session, vec![turn]).await.unwrap()[0].status,
            "failed"
        );
        worker
            .call(move |repo| {
                let (issue, attempts): (String, i64) = repo
                    .connection
                    .query_row(
                        "SELECT d.issue_code,p.turn_attempts FROM chat_market_dispatch d
                 JOIN chat_market_submissions m USING(submission_operation_id)
                 JOIN chat_delivery_proofs p ON p.operation_id=m.turn_operation_id
                 WHERE d.submission_operation_id=?1",
                        [local.submission_operation_id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .unwrap();
                assert_eq!(issue, "native_epoch_expired");
                assert_eq!(attempts, 0);
                Ok(())
            })
            .await
            .unwrap();
    }
    assert!(worker
        .call(move |repo| repo.pending_market(now + 10))
        .await
        .unwrap()
        .is_none());
    socket.set_nonblocking(true).unwrap();
    assert_eq!(
        socket.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(worker);
    std::fs::remove_dir_all(root).unwrap();
}
