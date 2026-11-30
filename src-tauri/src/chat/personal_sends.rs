use super::database::{
    validate_draft_blocks, ChatRepository, ConversationEnqueueContext, DraftContentBlock,
};
use super::error::{map_sqlite_error, ChatError};
use super::{ChatAction, ChatRuntime};
use crate::native_auth::{personal, NativeAuthError, NativeAuthRuntime};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use tauri::State;
use uuid::Uuid;

// This table lives only in the already-authenticated account's SQLCipher database.
// A prepared intent contains no message or task. The outbox becomes visible only
// after the server accepts it and the local transaction commits.
const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS personal_send_intents (
    operation_id TEXT PRIMARY KEY, intent_hash TEXT NOT NULL, intent_revision TEXT NOT NULL,
    host_instance TEXT NOT NULL, conversation_ref TEXT NOT NULL, existing_task TEXT,
    send_id TEXT UNIQUE, task_id TEXT, session_id TEXT, turn_id TEXT, turn_operation TEXT UNIQUE,
    UNIQUE(session_id,turn_id)
)";

struct Intent {
    revision: Uuid,
    host: Uuid,
    conversation: Uuid,
    task: Option<Uuid>,
}

pub(super) fn account_directory(
    base: &std::path::Path,
    ws: personal::Workspace,
) -> Result<std::path::PathBuf, ChatError> {
    use std::os::unix::fs::DirBuilderExt;
    if ws.user_id.is_nil() || ws.tenant_id.is_nil() {
        return Err(ChatError::ScopeDenied);
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(base)
        .map_err(|_| ChatError::InvalidConfiguration)?;
    let mut root = base.to_path_buf();
    for part in [
        "accounts".to_owned(),
        ws.user_id.to_string(),
        ws.tenant_id.to_string(),
    ] {
        root = root.join(part);
        super::schedules::candidate::private_directory(&root)?;
    }
    Ok(root)
}
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum Submission {
    AlreadyProcessed,
    Accepted {
        #[serde(rename = "sessionId")]
        session: Uuid,
        #[serde(rename = "turnId")]
        turn: Uuid,
        #[serde(rename = "operationId")]
        operation: Uuid,
    },
    InsufficientCredits {
        balance_hundredths: i64,
        revision: i64,
    },
}

impl ChatRepository {
    fn prepare_personal_send(
        &mut self,
        operation: Uuid,
        session: Option<Uuid>,
        project: Option<Uuid>,
        blocks: &[DraftContentBlock],
        host: Uuid,
    ) -> Result<Intent, ChatError> {
        if operation.is_nil() || host.is_nil() || session.is_some() && project.is_some() {
            return Err(ChatError::InvalidInput);
        }
        validate_draft_blocks(blocks)?;
        if let Some(id) = project {
            self.resolve_schedule_project(&id.to_string())?;
        }
        self.connection
            .execute_batch(SCHEMA)
            .map_err(map_sqlite_error)?;
        let (conversation, task) = if let Some(id) = session {
            self.session_summary(id)?;
            self.connection
                .query_row(
                    "SELECT conversation_ref,task_id FROM personal_send_intents
                WHERE session_id=?1 AND existing_task IS NULL AND task_id IS NOT NULL",
                    [id.to_string()],
                    |row| Ok((row.get::<_, String>(0)?, Some(row.get::<_, String>(1)?))),
                )
                .optional()
                .map_err(map_sqlite_error)?
                .ok_or(ChatError::NotFound)?
        } else {
            (operation.to_string(), None)
        };
        let encoded = serde_json::to_vec(&("personal-send-v1", session, project, blocks))
            .map_err(|_| ChatError::InvalidInput)?;
        let digest = self.market_intent_digest(&encoded);
        self.connection.execute("INSERT INTO personal_send_intents(operation_id,intent_hash,intent_revision,host_instance,conversation_ref,existing_task)
            VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(operation_id) DO NOTHING",
            params![operation.to_string(),digest,Uuid::now_v7().to_string(),host.to_string(),conversation,task]).map_err(map_sqlite_error)?;
        let (saved,rev,original_host):(String,String,String)=self.connection.query_row(
            "SELECT intent_hash,intent_revision,host_instance FROM personal_send_intents WHERE operation_id=?1",
            [operation.to_string()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(map_sqlite_error)?;
        if saved != digest {
            return Err(ChatError::ConversationConflict);
        }
        let parse = |v: &str| Uuid::parse_str(v).map_err(|_| ChatError::DatabaseCorrupt);
        Ok(Intent {
            revision: parse(&rev)?,
            host: parse(&original_host)?,
            conversation: parse(&conversation)?,
            task: task.as_deref().map(parse).transpose()?,
        })
    }

    fn commit_personal_send(
        &mut self,
        operation: Uuid,
        session: Option<Uuid>,
        project: Option<Uuid>,
        blocks: &[DraftContentBlock],
        revision: u64,
        admission: &personal::Admission,
    ) -> Result<Submission, ChatError> {
        let old: Option<(String,String,String,String)>=self.connection.query_row(
            "SELECT send_id,task_id,session_id,turn_id FROM personal_send_intents WHERE operation_id=?1 AND send_id IS NOT NULL",
            [operation.to_string()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional().map_err(map_sqlite_error)?;
        if let Some((send, task, s, t)) = old {
            if send != admission.send_id.to_string() || task != admission.task_id.to_string() {
                return Err(ChatError::ConversationConflict);
            }
            return Ok(Submission::Accepted {
                session: Uuid::parse_str(&s).map_err(|_| ChatError::DatabaseCorrupt)?,
                turn: Uuid::parse_str(&t).map_err(|_| ChatError::DatabaseCorrupt)?,
                operation,
            });
        }
        if !admission.may_start() {
            return Ok(Submission::AlreadyProcessed);
        }
        let project = match (session, project) {
            (None, None) => Some(self.ensure_projectless_workspace(operation)?),
            (_, project) => project,
        };
        let now = chrono::Utc::now().timestamp();
        self.expire_attachments(now)?;
        let tx = self.connection.transaction().map_err(map_sqlite_error)?;
        let ctx = ConversationEnqueueContext {
            scope: &self.scope,
            now,
            scheduled: None,
            draft: false,
            market: false,
        };
        let (session, turn, turn_op) = if let Some(s) = session {
            (
                s,
                Self::enqueue_turn_in_transaction(&tx, ctx, s, blocks, operation)?,
                operation,
            )
        } else {
            let local = Self::create_session_and_enqueue_in_transaction(
                &tx,
                ctx,
                project.ok_or(ChatError::InvalidInput)?,
                blocks,
                operation,
                revision,
            )?;
            // The public creator-private task was created in the admission transaction.
            let changed = tx
                .execute(
                    "UPDATE chat_public_task_bindings SET state='bound',public_task_id=?1
                WHERE session_id=?2 AND create_operation_id=?3 AND state='pending'",
                    params![
                        admission.task_id.to_string(),
                        local.session_id.to_string(),
                        operation.to_string()
                    ],
                )
                .map_err(map_sqlite_error)?;
            if changed != 1 {
                return Err(ChatError::ConversationConflict);
            }
            (local.session_id, local.turn_id, local.turn_operation_id)
        };
        let changed=tx.execute("UPDATE personal_send_intents SET send_id=?1,task_id=?2,session_id=?3,turn_id=?4,turn_operation=?5
            WHERE operation_id=?6 AND send_id IS NULL",params![admission.send_id.to_string(),admission.task_id.to_string(),
            session.to_string(),turn.to_string(),turn_op.to_string(),operation.to_string()]).map_err(map_sqlite_error)?;
        if changed != 1 {
            return Err(ChatError::ConversationConflict);
        }
        tx.commit().map_err(map_sqlite_error)?;
        Ok(Submission::Accepted {
            session,
            turn,
            operation,
        })
    }

    pub(super) fn personal_turn_send(&self, session: Uuid, turn: Uuid) -> Result<Uuid, ChatError> {
        self.session_summary(session)?;
        let id: String = self
            .connection
            .query_row(
                "SELECT send_id FROM personal_send_intents WHERE session_id=?1 AND turn_id=?2",
                params![session.to_string(), turn.to_string()],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?
            .ok_or(ChatError::NotFound)?;
        Uuid::parse_str(&id).map_err(|_| ChatError::DatabaseCorrupt)
    }

    pub(super) fn personal_dispatch_id(&self, operation: Uuid) -> Result<Uuid, ChatError> {
        let id: String = self
            .connection
            .query_row(
                "SELECT send_id FROM personal_send_intents WHERE turn_operation=?1",
                [operation.to_string()],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?
            .ok_or(ChatError::ScopeDenied)?;
        Uuid::parse_str(&id).map_err(|_| ChatError::DatabaseCorrupt)
    }
}

impl ChatRuntime {
    pub(crate) async fn personal_turn_for_read(
        &self,
        context: Uuid,
        session: Uuid,
        turn: Uuid,
    ) -> Result<Uuid, ChatError> {
        let auth = self.authorization_manager()?;
        auth.authorize(
            context,
            ChatAction::ReadSessions,
            chrono::Utc::now().timestamp(),
        )?;
        let result = self
            .database()
            .await?
            .call(move |r| r.personal_turn_send(session, turn))
            .await?;
        auth.authorize(
            context,
            ChatAction::ReadSessions,
            chrono::Utc::now().timestamp(),
        )?;
        Ok(result)
    }
}

#[tauri::command]
pub(crate) async fn personal_submit_turn(
    auth: State<'_, NativeAuthRuntime>,
    chat: State<'_, ChatRuntime>,
    context_id: Uuid,
    operation_id: Uuid,
    session_id: Option<Uuid>,
    project_id: Option<Uuid>,
    content_blocks: serde_json::Value,
) -> Result<Submission, super::error::ChatCommandError> {
    let ws = auth
        .personal_current()
        .await
        .map_err(|_| ChatError::ScopeDenied)?;
    if !chat.matches_personal(ws) {
        return Err(ChatError::ScopeDenied.into());
    }
    let authority = chat.authorization_manager()?;
    let action = if session_id.is_some() {
        ChatAction::SubmitTurn
    } else {
        ChatAction::CreateSession
    };
    let revision = authority
        .authorization_revision(context_id, action, chrono::Utc::now().timestamp())
        .map_err(|_| ChatError::ScopeDenied)?;
    if session_id.is_none() {
        authority.authorize(
            context_id,
            ChatAction::UseProject,
            chrono::Utc::now().timestamp(),
        )?
    }
    let blocks = super::ipc::personal_content_blocks(content_blocks, operation_id)?;
    let host = personal::bind_host(ws).map_err(|_| ChatError::InvalidConfiguration)?;
    let db = chat.database().await?;
    let (intent, blocks) = db
        .call(move |r| {
            let intent =
                r.prepare_personal_send(operation_id, session_id, project_id, &blocks, host)?;
            Ok((intent, blocks))
        })
        .await?;
    let mut payload = serde_json::json!({"conversation_ref":intent.conversation,"intent_revision":intent.revision,"host_instance_id":intent.host});
    if let Some(task) = intent.task {
        payload["task_id"] = serde_json::json!(task);
    }
    let admission = match auth.admit_personal_turn(ws, operation_id, payload).await {
        Ok(value) => value,
        Err(NativeAuthError::InsufficientCredits { balance, revision }) => {
            return Ok(Submission::InsufficientCredits {
                balance_hundredths: balance,
                revision,
            })
        }
        Err(
            NativeAuthError::SessionExpired
            | NativeAuthError::SignedOut
            | NativeAuthError::InvalidTenant,
        ) => return Err(ChatError::ScopeDenied.into()),
        Err(_) => return Err(ChatError::OrchestrationUnavailable.into()),
    };
    authority.authorize(context_id, action, chrono::Utc::now().timestamp())?;
    if intent.task.is_some_and(|task| task != admission.task_id) {
        return Err(ChatError::ConversationConflict.into());
    }
    db.call(move |r| {
        r.commit_personal_send(
            operation_id,
            session_id,
            project_id,
            &blocks,
            revision,
            &admission,
        )
    })
    .await
    .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{
        keychain::{DatabaseKey, ReceiptKey},
        ChatScope,
    };

    #[test]
    fn personal_sessions_reopen_in_the_original_workspace_only() {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("yijie-account-test-{}", Uuid::now_v7()));
        let account = || personal::Workspace {
            user_id: Uuid::now_v7(),
            tenant_id: Uuid::now_v7(),
        };
        let a = account();
        let b = account();
        let open = |ws: personal::Workspace, key| {
            let dir = account_directory(&root, ws).unwrap().join("chat");
            ChatRepository::open_with_schedule_storage(
                &dir,
                &DatabaseKey::from_bytes([key; 32]),
                ReceiptKey::from_bytes([key + 1; 32]),
                ChatScope::new(ws.user_id.to_string(), ws.tenant_id.to_string()).unwrap(),
                crate::chat::schedules::ScheduleStorageMode::ManagementFoundation,
            )
            .unwrap()
        };
        let mut first = open(a, 10);
        let host = Uuid::now_v7();
        let operation = Uuid::now_v7();
        let blocks = vec![DraftContentBlock::Text("account A draft".to_owned())];
        let before = first
            .prepare_personal_send(operation, None, None, &blocks, host)
            .unwrap();
        assert_eq!(
            first
                .connection
                .query_row("SELECT count(*) FROM chat_messages", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        let replay = first
            .prepare_personal_send(operation, None, None, &blocks, Uuid::now_v7())
            .unwrap();
        assert_eq!(
            (replay.host, replay.revision),
            (before.host, before.revision)
        );
        let receipt = |task| {
            personal::Admission::from_response(serde_json::json!({"send_id":Uuid::now_v7(),"task_id":task,"state":"accepted","claim_deadline":chrono::Utc::now()+chrono::Duration::minutes(2)})).unwrap()
        };
        let initial = receipt(Uuid::now_v7());
        let Submission::Accepted { session, turn, .. } = first
            .commit_personal_send(operation, None, None, &blocks, 1, &initial)
            .unwrap()
        else {
            panic!("missing local acceptance")
        };
        let _ = first
            .commit_personal_send(operation, None, None, &blocks, 1, &initial)
            .unwrap();
        assert_eq!(
            first.personal_turn_send(session, turn).unwrap(),
            initial.send_id
        );
        let opening = first
            .claim_next_conversation_outbox(chrono::Utc::now().timestamp(), 30)
            .unwrap()
            .unwrap();
        assert_eq!(opening.operation_id, operation);
        first
            .bind_host_session_and_enqueue_turn(
                operation,
                initial.task_id,
                Uuid::now_v7(),
                Uuid::now_v7(),
            )
            .unwrap();
        // A component account has no live model. Record the ordinary pre-dispatch
        // rejection before trying a new turn in this conversation.
        let pending = first
            .claim_next_conversation_outbox(chrono::Utc::now().timestamp(), 30)
            .unwrap()
            .unwrap();
        first
            .record_failed_start_turn_submission(
                pending.operation_id,
                chrono::Utc::now().timestamp(),
            )
            .unwrap();
        let next = Uuid::now_v7();
        let follow_up = first
            .prepare_personal_send(next, Some(session), None, &blocks, host)
            .unwrap();
        assert_eq!(follow_up.conversation, before.conversation);
        assert_eq!(follow_up.task, Some(initial.task_id));
        let second = receipt(initial.task_id);
        let _ = first
            .commit_personal_send(next, Some(session), None, &blocks, 1, &second)
            .unwrap();
        assert_eq!(first.personal_dispatch_id(next).unwrap(), second.send_id);
        drop(first);

        let other = open(b, 20);
        assert!(matches!(
            other.session_summary(session),
            Err(ChatError::NotFound)
        ));
        assert_eq!(
            other
                .connection
                .query_row("SELECT count(*) FROM chat_messages", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        drop(other);
        let reopened = open(a, 10);
        assert_eq!(
            reopened.personal_turn_send(session, turn).unwrap(),
            initial.send_id
        );
        assert_eq!(
            reopened
                .connection
                .query_row("SELECT count(*) FROM chat_messages", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            2
        );
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }
}
