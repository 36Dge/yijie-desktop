//! Normal metadata-only storage qualification; no Runtime or external provider.
use super::*;
use crate::chat::keychain::{DatabaseKey, ReceiptKey};

struct Fixture {
    root: std::path::PathBuf,
    repo: Option<ChatRepository>,
    scope: ChatScope,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("feat158-selection-{}", Uuid::now_v7()));
        std::fs::create_dir(&root).unwrap();
        let scope = ChatScope::new(Uuid::now_v7().to_string(), Uuid::now_v7().to_string()).unwrap();
        let mut repo = ChatRepository::open(
            &root.join("chat"),
            &DatabaseKey::from_bytes([71; 32]),
            ReceiptKey::from_bytes([72; 32]),
            scope.clone(),
        )
        .unwrap();
        crate::chat::model_test_support::migrate_active_store(&mut repo.connection, 34);
        Self {
            root,
            repo: Some(repo),
            scope,
        }
    }
    fn repo(&mut self) -> &mut ChatRepository {
        self.repo.as_mut().unwrap()
    }
    fn reopen(&mut self) {
        drop(self.repo.take());
        self.repo = Some(
            ChatRepository::open(
                &self.root.join("chat"),
                &DatabaseKey::from_bytes([71; 32]),
                ReceiptKey::from_bytes([72; 32]),
                self.scope.clone(),
            )
            .unwrap(),
        );
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        drop(self.repo.take());
        std::fs::remove_dir_all(&self.root).unwrap();
    }
}
fn resolved() -> expert_store::ResolvedExpert {
    expert_store::ResolvedExpert {
        reference: expert_wire::ExpertRef {
            expert_id: "sample-expert".into(),
            version: "0.1.0".into(),
            archive_sha256: "a".repeat(64),
            role_sha256: "b".repeat(64),
            knowledge_manifest_sha256: "c".repeat(64),
        },
        display: expert_wire::ExpertDisplay {
            expert_id: "sample-expert".into(),
            version: "0.1.0".into(),
            display_name: "普通合成专家".into(),
            subtitle: "本地参考".into(),
            icon_key: "skillOperations".into(),
        },
    }
}
fn request(expert: bool) -> expert_wire::NativeSubmitPayload {
    serde_json::from_value(serde_json::json!({"submission":{"operationId":Uuid::now_v7(),"projectId":null,"contentBlocks":[{"type":"text","text":"普通专家资源验证"}],"intent":{"profileId":crate::chat::model_test_support::active_profile(),"expectedRevision":0},"selection":[]},"expectedBindingRevision":0,"expert":if expert { serde_json::json!({"expertId":"sample-expert","version":"0.1.0"}) } else { serde_json::Value::Null }})).unwrap()
}

#[test]
fn feat158_expert_turn_freezes_with_existing_queue_and_replays_after_normal_reopen() {
    expert_replay(crate::chat::model_test_support::active_profile());
}

#[cfg(feature = "kimi-k31-pro-candidate")]
#[test]
fn feat164_surfaces_expert_normal_reopen() {
    expert_replay("kimi-k3-1-pro-max-v1");
}

fn expert_replay(profile: &str) {
    let mut fixture = Fixture::new();
    let mut request = request(true);
    request.submission.intent.profile_id =
        serde_json::from_value(serde_json::json!(profile)).unwrap();
    let result = fixture
        .repo()
        .expert_submission_admitted(
            request.clone(),
            1,
            ExecutionAdmission::test(),
            Some(resolved()),
        )
        .unwrap();
    assert_eq!(result.binding_revision, 0);
    assert_eq!(result.expert.as_ref().unwrap().expert_id, "sample-expert");
    let scope = fixture.scope.clone();
    let (snapshot, display) = expert_store::submission(
        &fixture.repo().connection,
        &scope,
        &result.receipt.submission_operation_id,
    )
    .unwrap()
    .unwrap();
    assert_eq!(snapshot.turn_operation_id, result.receipt.turn_operation_id);
    assert_ne!(
        snapshot.turn_operation_id,
        result.receipt.submission_operation_id
    );
    assert_eq!(
        snapshot.snapshot_digest,
        expert_wire::snapshot_digest(&snapshot.turn_operation_id, 0, Some(&resolved().reference))
            .unwrap()
    );
    assert_eq!(display, result.expert);
    let counts:(i64,i64,i64)=fixture.repo().connection.query_row("SELECT (SELECT count(*) FROM chat_market_submissions),(SELECT count(*) FROM chat_expert_submissions),(SELECT count(*) FROM chat_market_dispatch)",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(counts, (1, 1, 1));
    fixture.reopen();
    assert_eq!(
        fixture.repo().expert_submission_replay(&request).unwrap(),
        Some(result.clone())
    );
    // Frozen wrapper remains distinct from the ordinary family after reopen.
    assert!(matches!(
        fixture.repo().market_submission_replay(&request.submission),
        Err(ChatError::ConversationConflict)
    ));
    assert!(fixture
        .repo()
        .claim_next_conversation_outbox(super::super::now().unwrap(), 30)
        .unwrap()
        .is_none());
}

#[test]
fn personal_expert_freezes_the_admitted_task_and_original_send() {
    let mut fixture = Fixture::new();
    let req = request(true);
    let op = id(&req.submission.operation_id).unwrap();
    let digest = fixture.repo().expert_digest(&req).unwrap();
    fixture
        .repo()
        .prepare_personal_intent(
            op,
            None,
            None,
            &blocks(&req.submission).unwrap(),
            Uuid::now_v7(),
            Some(&digest),
        )
        .unwrap();
    let send = Uuid::now_v7();
    let task = Uuid::now_v7();
    let accepted=crate::native_auth::personal::Admission::from_response(serde_json::json!({
        "state":"accepted","task_id":task,"send_id":send,"claim_deadline":chrono::Utc::now()+chrono::Duration::minutes(2)
    })).unwrap();
    let result = fixture
        .repo()
        .commit_expert_submission(
            req.clone(),
            1,
            ExecutionAdmission::test(),
            Some(resolved()),
            Some(&accepted),
        )
        .unwrap();
    assert_eq!(result.receipt.turn_operation_id, send.to_string());
    assert_eq!(result.receipt.submission_operation_id, op.to_string());
    let repeat = fixture
        .repo()
        .expert_submission_replay(&req)
        .unwrap()
        .unwrap();
    assert_eq!(repeat.receipt, result.receipt);
    let repo = fixture.repo();
    assert_eq!(repo.personal_dispatch_id(send).unwrap(), send);
    let bound:String=repo.connection.query_row("SELECT public_task_id FROM chat_public_task_bindings WHERE session_id=?1 AND state='bound'",[result.receipt.session_id],|r|r.get(0)).unwrap();
    assert_eq!(bound, task.to_string());
}

#[cfg(feature = "kimi-k31-pro-candidate")]
impl ChatRepository {
    pub(in crate::chat::connectors) fn enqueue_account_dispatch_fixture(
        &mut self,
        session: Option<Uuid>,
        profile: &str,
        expert: bool,
        account: &crate::native_auth::personal::Admission,
    ) -> wire::SubmissionReceipt {
        let mut req = request(expert);
        req.submission.session_id = session.map(|id| id.to_string());
        let text = if session.is_some() {
            "按十秒细化分镜"
        } else {
            "拟一份分镜草稿"
        };
        req.submission.content_blocks =
            vec![serde_json::from_value(serde_json::json!({"type":"text","text":text})).unwrap()];
        req.submission.intent.expected_revision =
            session.map_or(0, |id| self.model_state(id).unwrap().revision);
        req.submission.intent.profile_id =
            serde_json::from_value(serde_json::json!(profile)).unwrap();
        let digest = if expert {
            self.expert_digest(&req).unwrap()
        } else {
            self.market_digest(&req.submission).unwrap()
        };
        self.prepare_personal_intent(
            id(&req.submission.operation_id).unwrap(),
            session,
            None,
            &blocks(&req.submission).unwrap(),
            Uuid::now_v7(),
            Some(&digest),
        )
        .unwrap();
        if expert {
            self.commit_expert_submission(
                req,
                1,
                ExecutionAdmission::test(),
                Some(resolved()),
                Some(account),
            )
            .unwrap()
            .receipt
        } else {
            self.freeze_submission(
                req.submission,
                1,
                ExecutionAdmission::test(),
                None,
                Some(account),
            )
            .unwrap()
        }
    }
}

#[test]
fn feat158_explicit_ordinary_is_a_frozen_expert_family_snapshot() {
    let mut fixture = Fixture::new();
    let request = request(false);
    let result = fixture
        .repo()
        .expert_submission_admitted(request.clone(), 1, ExecutionAdmission::test(), None)
        .unwrap();
    assert_eq!(result.expert, None);
    let scope = fixture.scope.clone();
    let (snapshot, display) = expert_store::submission(
        &fixture.repo().connection,
        &scope,
        &result.receipt.submission_operation_id,
    )
    .unwrap()
    .unwrap();
    assert_eq!(snapshot.expert, None);
    assert_eq!(display, None);
    assert_eq!(
        snapshot.snapshot_digest,
        expert_wire::snapshot_digest(&snapshot.turn_operation_id, 0, None).unwrap()
    );
    let mut revised = request.clone();
    revised.expected_binding_revision = 1;
    assert!(matches!(
        fixture.repo().expert_submission_replay(&revised),
        Err(ChatError::ConversationConflict)
    ));
    assert_eq!(
        fixture.repo().expert_submission_replay(&request).unwrap(),
        Some(result)
    );
}
