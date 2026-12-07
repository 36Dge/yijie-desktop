use super::database::{
    validate_draft_blocks, ChatRepository, ConversationEnqueueContext, DraftContentBlock,
};
use super::error::{map_sqlite_error, ChatError};
use super::{ChatAction, ChatRuntime};
use crate::workspace_state::WorkspaceState;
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

const REFUSALS: &str = "CREATE TABLE IF NOT EXISTS personal_schedule_credit_refusals (
    request_id TEXT PRIMARY KEY, plan_id TEXT NOT NULL REFERENCES chat_scheduled_plans(plan_id),
    balance_hundredths INTEGER NOT NULL CHECK(balance_hundredths<=0), revision INTEGER NOT NULL,
    recorded_at INTEGER NOT NULL, current_rejection INTEGER NOT NULL CHECK(current_rejection IN (0,1))
)";

#[derive(Serialize)]
pub(crate) struct ScheduleCreditRefusal {
    request_id: String,
    plan_id: String,
    plan_name: String,
    balance_hundredths: i64,
    recorded_at: i64,
}

pub(super) struct Intent {
    revision: Uuid,
    host: Uuid,
    conversation: Uuid,
    task: Option<Uuid>,
    title: String,
}

impl Intent {
    pub(super) async fn admit(
        &self,
        auth: &NativeAuthRuntime,
        ws: personal::Workspace,
        operation: Uuid,
        model: Option<&str>,
    ) -> Result<personal::Admission, NativeAuthError> {
        let mut payload = serde_json::json!({"conversation_ref":self.conversation,"intent_revision":self.revision,"host_instance_id":self.host});
        if let Some(task) = self.task {
            payload["task_id"] = serde_json::json!(task);
        }
        payload["display"] = serde_json::json!({"task_title": self.title});
        if let Some(model) = model {
            payload["display"]["model"] = model.into();
        }
        let accepted = auth.admit_personal_turn(ws, operation, payload).await?;
        if self.task.is_some_and(|task| task != accepted.task_id) {
            return Err(NativeAuthError::ResponseRejected);
        }
        Ok(accepted)
    }
}

pub(super) struct PersonalTurnBinding {
    pub operation: Uuid,
    pub session: Uuid,
    pub turn: Uuid,
    pub turn_operation: Uuid,
    pub create_operation: Option<Uuid>,
}

// A typed expert response has its own published error vocabulary. Pair its
// request ID with the actual server decision only until the foreground reads it.
struct ForegroundRefusal {
    workspace: personal::Workspace,
    request: Uuid,
    balance: i64,
    revision: i64,
}
static FOREGROUND_REFUSALS: std::sync::Mutex<std::collections::VecDeque<ForegroundRefusal>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

pub(crate) fn clear_foreground_refusals() {
    if let Ok(mut refusals) = FOREGROUND_REFUSALS.lock() {
        refusals.clear();
    }
}

pub(super) fn remember_expert_refusal(
    workspace: personal::Workspace,
    request: Uuid,
    balance: i64,
    revision: i64,
) {
    if let Ok(mut refusals) = FOREGROUND_REFUSALS.lock() {
        if refusals.len() >= 32 {
            refusals.pop_front();
        }
        refusals.push_back(ForegroundRefusal {
            workspace,
            request,
            balance,
            revision,
        });
    }
}

#[tauri::command]
pub(crate) async fn personal_take_expert_refusal(
    auth: State<'_, NativeAuthRuntime>,
    chat: WorkspaceState<'_, ChatRuntime>,
    context_id: Uuid,
    request_id: Uuid,
) -> Result<Option<serde_json::Value>, super::error::ChatCommandError> {
    let ws = auth
        .personal_current()
        .await
        .map_err(|_| ChatError::ScopeDenied)?;
    if !chat.matches_personal(ws) {
        return Err(ChatError::ScopeDenied.into());
    }
    chat.authorization_manager()?.authorize(
        context_id,
        ChatAction::ReadSessions,
        chrono::Utc::now().timestamp(),
    )?;
    let mut entries = FOREGROUND_REFUSALS
        .lock()
        .map_err(|_| ChatError::OrchestrationUnavailable)?;
    let refusal = entries
        .iter()
        .position(|r| r.workspace == ws && r.request == request_id)
        .and_then(|i| entries.remove(i));
    Ok(refusal.map(|r| serde_json::json!({"balance_hundredths":r.balance,"revision":r.revision})))
}

pub(super) fn bind_admitted_turn(
    tx: &rusqlite::Transaction<'_>,
    binding: PersonalTurnBinding,
    admission: &personal::Admission,
) -> Result<(), ChatError> {
    if let Some(create) = binding.create_operation {
        let n = tx
            .execute(
                "UPDATE chat_public_task_bindings SET state='bound',public_task_id=?1
            WHERE session_id=?2 AND create_operation_id=?3 AND state='pending'",
                params![
                    admission.task_id.to_string(),
                    binding.session.to_string(),
                    create.to_string()
                ],
            )
            .map_err(map_sqlite_error)?;
        if n != 1 {
            return Err(ChatError::ConversationConflict);
        }
    }
    let n = tx.execute("UPDATE personal_send_intents SET send_id=?1,task_id=?2,session_id=?3,turn_id=?4,turn_operation=?5
        WHERE operation_id=?6 AND send_id IS NULL",params![admission.send_id.to_string(),admission.task_id.to_string(),
        binding.session.to_string(),binding.turn.to_string(),binding.turn_operation.to_string(),binding.operation.to_string()]).map_err(map_sqlite_error)?;
    if n != 1 {
        return Err(ChatError::ConversationConflict);
    }
    Ok(())
}

fn first_full_access_group(value: &str) -> Result<String, ChatError> {
    let run = Uuid::parse_str(value).map_err(|_| ChatError::InvalidConfiguration)?;
    if run.get_version_num() != 4 || run.to_string() != value {
        return Err(ChatError::InvalidConfiguration);
    }
    Ok(format!("first-full-access-{run}"))
}

pub(crate) fn account_directory(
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
    let group = match std::env::var_os("YIJIE_FIRST_FULL_ACCESS_RUN") {
        None => "accounts".to_owned(),
        Some(value) => {
            if !cfg!(all(
                target_os = "macos",
                debug_assertions,
                feature = "personal-dev-hmr"
            )) || !personal::requested()
                || std::env::var("YIJIE_ENV").as_deref() != Ok("local")
                || std::env::var("YIJIE_PERSONAL_QUALIFICATION").as_deref() == Ok("true")
            {
                return Err(ChatError::InvalidConfiguration);
            }
            let group =
                first_full_access_group(value.to_str().ok_or(ChatError::InvalidConfiguration)?)?;
            if !base.join(&group).is_dir() {
                return Err(ChatError::InvalidConfiguration);
            }
            group
        }
    };
    for part in [group, ws.user_id.to_string(), ws.tenant_id.to_string()] {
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
    /// Production callers are on the dedicated SQLite worker, before its write
    /// transaction. Reuse the same server admission and original operation key
    /// for manual, automatic and replayed schedule requests.
    pub(super) fn admit_personal_schedule(
        &mut self,
        plan: &str,
        operation: Uuid,
        session: Option<Uuid>,
        project: Option<Uuid>,
        blocks: &[DraftContentBlock],
        variant: &str,
        model: Option<&str>,
    ) -> Result<personal::Admission, ChatError> {
        let auth = self
            .schedule_dispatch_authority
            .clone()
            .ok_or(ChatError::ScopeDenied)?;
        let ws = personal::Workspace {
            user_id: self.scope.owner_uuid()?,
            tenant_id: self.scope.tenant_uuid()?,
        };
        let host = personal::host_instance().ok_or(ChatError::ScopeDenied)?;
        let intent =
            self.prepare_schedule_intent(operation, session, project, blocks, host, variant)?;
        self.clear_schedule_refusal(operation)?;
        let result = tauri::async_runtime::block_on(intent.admit(&auth, ws, operation, model));
        self.record_schedule_admission(operation, plan, result)
    }

    pub(super) fn clear_schedule_refusal(&self, operation: Uuid) -> Result<(), ChatError> {
        self.connection
            .execute_batch(REFUSALS)
            .map_err(map_sqlite_error)?;
        self.connection.execute(
            "UPDATE personal_schedule_credit_refusals SET current_rejection=0 WHERE request_id=?1",
            [operation.to_string()],
        ).map_err(map_sqlite_error)?;
        Ok(())
    }

    pub(super) fn record_schedule_admission(
        &self,
        operation: Uuid,
        plan: &str,
        result: Result<personal::Admission, NativeAuthError>,
    ) -> Result<personal::Admission, ChatError> {
        match result {
            Ok(admission) if admission.may_start() => Ok(admission),
            Err(NativeAuthError::InsufficientCredits { balance, revision }) => {
                self.connection.execute("INSERT INTO personal_schedule_credit_refusals(request_id,plan_id,balance_hundredths,revision,recorded_at,current_rejection)
                    VALUES(?1,?2,?3,?4,?5,1) ON CONFLICT(request_id) DO UPDATE SET balance_hundredths=excluded.balance_hundredths, revision=excluded.revision, recorded_at=excluded.recorded_at, current_rejection=1",
                    params![operation.to_string(),plan,balance,revision,chrono::Utc::now().timestamp()]).map_err(map_sqlite_error)?;
                Err(ChatError::OrchestrationUnavailable)
            }
            Err(
                NativeAuthError::SignedOut
                | NativeAuthError::InvalidTenant
                | NativeAuthError::SessionExpired,
            ) => Err(ChatError::ScopeDenied),
            _ => Err(ChatError::OrchestrationUnavailable),
        }
    }

    pub(super) fn prepare_schedule_intent(
        &mut self,
        operation: Uuid,
        session: Option<Uuid>,
        project: Option<Uuid>,
        blocks: &[DraftContentBlock],
        host: Uuid,
        trigger: &str,
    ) -> Result<Intent, ChatError> {
        // The scheduler has validated the target directory. A new managed
        // project is registered inside its later atomic run transaction.
        let variant = serde_json::to_string(&("schedule-v1", project, trigger))
            .map_err(|_| ChatError::InvalidInput)?;
        self.prepare_personal_intent(operation, session, None, blocks, host, Some(&variant))
    }

    pub(super) fn schedule_credit_refusals(
        &self,
        request: Option<Uuid>,
        plan: Option<Uuid>,
    ) -> Result<Vec<ScheduleCreditRefusal>, ChatError> {
        let present:bool=self.connection.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='personal_schedule_credit_refusals')",[],|r|r.get(0)).map_err(map_sqlite_error)?;
        if !present {
            return Ok(Vec::new());
        }
        let mut stmt=self.connection.prepare("SELECT r.request_id,r.plan_id,r.balance_hundredths,r.recorded_at,p.name
            FROM personal_schedule_credit_refusals r JOIN chat_scheduled_plans p ON p.plan_id=r.plan_id
            WHERE p.owner_user_id=?1 AND p.tenant_id=?2 AND (?3 IS NULL OR (r.request_id=?3 AND r.current_rejection=1)) AND (?4 IS NULL OR r.plan_id=?4)
            ORDER BY r.recorded_at DESC,r.request_id LIMIT 100").map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map(
                params![
                    self.scope.owner_user_id,
                    self.scope.tenant_id,
                    request.map(|v| v.to_string()),
                    plan.map(|v| v.to_string())
                ],
                |r| {
                    Ok(ScheduleCreditRefusal {
                        request_id: r.get(0)?,
                        plan_id: r.get(1)?,
                        balance_hundredths: r.get(2)?,
                        recorded_at: r.get(3)?,
                        plan_name: r.get(4)?,
                    })
                },
            )
            .map_err(map_sqlite_error)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(map_sqlite_error)
    }
    pub(super) fn prepare_personal_intent(
        &mut self,
        operation: Uuid,
        session: Option<Uuid>,
        project: Option<Uuid>,
        blocks: &[DraftContentBlock],
        host: Uuid,
        variant: Option<&str>,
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
        let (conversation, task, title) = if let Some(id) = session {
            let title = self.session_summary(id)?.title;
            let (conversation, task) = self.connection
                .query_row(
                    "SELECT conversation_ref,task_id FROM personal_send_intents
                WHERE session_id=?1 AND existing_task IS NULL AND task_id IS NOT NULL",
                    [id.to_string()],
                    |row| Ok((row.get::<_, String>(0)?, Some(row.get::<_, String>(1)?))),
                )
                .optional()
                .map_err(map_sqlite_error)?
                .ok_or(ChatError::NotFound)?;
            (conversation, task, title)
        } else {
            let text = super::database::draft_text_projection(blocks);
            let title = super::database::initial_task_title(&self.connection, &self.scope, blocks, &text, chrono::Utc::now().timestamp())?;
            (operation.to_string(), None, title)
        };
        let encoded = match variant {
            Some(value) => {
                serde_json::to_vec(&("personal-send-v2", session, project, blocks, value))
            }
            None => serde_json::to_vec(&("personal-send-v1", session, project, blocks)),
        }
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
            title: title.chars().take(255).collect(),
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
        model: Option<&super::models::ModelIntent>,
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
        let creating = session.is_none();
        let (session, turn, turn_op) = if let Some(s) = session {
            (
                s,
                Self::enqueue_turn_in_transaction(&tx, ctx, s, blocks, admission.send_id)?,
                admission.send_id,
            )
        } else {
            let local = Self::create_with_turn_operation(
                &tx,
                ctx,
                project.ok_or(ChatError::InvalidInput)?,
                blocks,
                operation,
                revision,
                Some(admission.send_id),
            )?;
            (local.session_id, local.turn_id, local.turn_operation_id)
        };
        if let Some(model) = model {
            super::models::freeze_conversation(
                &tx,
                session,
                turn_op,
                creating.then_some(operation),
                model,
            )?;
            super::delivery::initialize(
                &tx,
                session,
                turn,
                turn_op,
                creating.then_some(operation),
                "ordinary",
                now,
            )?;
        }
        bind_admitted_turn(
            &tx,
            PersonalTurnBinding {
                operation,
                session,
                turn,
                turn_operation: turn_op,
                create_operation: creating.then_some(operation),
            },
            admission,
        )?;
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

#[tauri::command]
pub(crate) async fn personal_schedule_refusals(
    auth: State<'_, NativeAuthRuntime>,
    chat: WorkspaceState<'_, ChatRuntime>,
    context_id: Uuid,
    request_id: Option<Uuid>,
    plan_id: Option<Uuid>,
) -> Result<Vec<ScheduleCreditRefusal>, super::error::ChatCommandError> {
    let ws = auth
        .personal_current()
        .await
        .map_err(|_| ChatError::ScopeDenied)?;
    if !chat.matches_personal(ws) {
        return Err(ChatError::ScopeDenied.into());
    }
    let authority = chat.authorization_manager()?;
    authority.authorize(
        context_id,
        ChatAction::ReadSessions,
        chrono::Utc::now().timestamp(),
    )?;
    auth.refresh_personal_schedule()
        .await
        .map_err(|_| ChatError::ScopeDenied)?;
    let grant = auth
        .schedule_authority(chrono::Utc::now().timestamp())
        .map_err(|_| ChatError::ScopeDenied)?;
    let results = chat
        .database()
        .await?
        .call(move |r| {
            grant
                .require(
                    &r.scope,
                    super::schedules::execution_generated::ScheduleCapability::ScheduleRead,
                    chrono::Utc::now().timestamp(),
                )
                .map_err(|_| ChatError::ScopeDenied)?;
            r.schedule_credit_refusals(request_id, plan_id)
        })
        .await?;
    if auth
        .personal_current()
        .await
        .map_err(|_| ChatError::ScopeDenied)?
        != ws
    {
        return Err(ChatError::ScopeDenied.into());
    }
    authority.authorize(
        context_id,
        ChatAction::ReadSessions,
        chrono::Utc::now().timestamp(),
    )?;
    Ok(results)
}

impl ChatRuntime {
    pub(crate) async fn require_personal_product_access(
        &self,
        required: &[&str],
    ) -> Result<(), ChatError> {
        if !crate::native_auth::personal::requested() {
            return Ok(());
        }
        let authority = self.schedule_authority.as_ref().ok_or(ChatError::ScopeDenied)?;
        let workspace = authority.personal_current().await.map_err(|_| ChatError::ScopeDenied)?;
        if !self.matches_personal(workspace) {
            return Err(ChatError::ScopeDenied);
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok().and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
            .ok_or(ChatError::ScopeDenied)?;
        let projection = authority.chat_projection(&workspace.tenant_id.to_string(), now)
            .await.map_err(|_| ChatError::ScopeDenied)?;
        if projection.tenant_id != workspace.tenant_id
            || !required.iter().all(|key| projection.capabilities.iter().any(|cap| cap.as_str() == *key))
            || authority.personal_current().await.map_err(|_| ChatError::ScopeDenied)? != workspace
        {
            return Err(ChatError::ScopeDenied);
        }
        Ok(())
    }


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
    chat: WorkspaceState<'_, ChatRuntime>,
    app: tauri::AppHandle,
    ipc: State<'_, super::ChatIpcRuntime>,
    context_id: Uuid,
    operation_id: Uuid,
    session_id: Option<Uuid>,
    project_id: Option<Uuid>,
    content_blocks: serde_json::Value,
    model_intent: Option<super::models::ModelIntent>,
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
    if let Some(model) = model_intent.as_ref() {
        if !super::models::enabled()
            || model.expected_revision < 0
            || (session_id.is_none() && model.expected_revision != 0)
        {
            return Err(ChatError::InvalidInput.into());
        }
    }
    let variant = model_intent
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|_| ChatError::InvalidInput)?;
    let blocks = super::ipc::personal_content_blocks(content_blocks, operation_id)?;
    let host = personal::bind_host(ws).map_err(|_| ChatError::InvalidConfiguration)?;
    let db = chat.database().await?;
    let selected_model = model_intent.clone();
    let (intent, blocks) = db
        .call(move |r| {
            let intent = r.prepare_personal_intent(
                operation_id,
                session_id,
                project_id,
                &blocks,
                host,
                variant.as_deref(),
            )?;
            let committed: bool = r
                .connection
                .query_row(
                    "SELECT send_id IS NOT NULL FROM personal_send_intents WHERE operation_id=?1",
                    [operation_id.to_string()],
                    |row| row.get(0),
                )
                .map_err(map_sqlite_error)?;
            if let Some(model) = selected_model.as_ref().filter(|_| !committed) {
                super::models::validate_conversation_model(&r.connection, session_id, model)?;
            }
            Ok(((intent, committed), blocks))
        })
        .await?;
    let (intent, committed) = intent;
    if let Some(model) = model_intent.as_ref().filter(|_| !committed) {
        let catalog = chat
            .local_host_bridge()
            .await?
            .model_catalog()
            .await
            .map_err(|_| ChatError::OrchestrationUnavailable)?;
        if !catalog.models.iter().any(|item| {
            item.available
                && super::models::profile_id(item.profile.profile_id)
                    == super::models::profile_id(model.profile_id)
        }) {
            return Err(ChatError::OrchestrationUnavailable.into());
        }
    }
    let model = model_intent.as_ref().map(|m| super::models::profile_id(m.profile_id));
    let admission = match intent.admit(&auth, ws, operation_id, model).await {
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
    let result = db
        .call(move |r| {
            r.commit_personal_send(
                operation_id,
                session_id,
                project_id,
                &blocks,
                revision,
                &admission,
                model_intent.as_ref(),
            )
        })
        .await?;
    if matches!(result, Submission::Accepted { .. })
        && auth.personal_current().await.ok() == Some(ws)
    {
        if let Ok(application) = chat.local_conversation_application().await {
            let _ = ipc.ensure_coordinator(app, application, authority).await;
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{
        keychain::{DatabaseKey, ReceiptKey},
        ChatScope,
    };

    #[test]
    fn first_full_access_runs_have_distinct_sibling_data_directories() {
        let a = first_full_access_group("11223344-5566-4778-8aab-ccddeeff0011").unwrap();
        let b = first_full_access_group("11223344-5566-4778-8aab-ccddeeff0022").unwrap();
        assert_ne!(a, b);
        let base = std::path::Path::new("/account-data");
        for group in ["accounts", &a, &b] {
            let workspace = base.join(group).join("owner").join("tenant");
            assert_eq!(workspace.ancestors().nth(3), Some(base));
        }
        assert!(first_full_access_group(&Uuid::nil().to_string()).is_err());
    }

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
            .prepare_personal_intent(operation, None, None, &blocks, host, None)
            .unwrap();
        assert_eq!(before.title, "account A draft");
        assert_eq!(
            first
                .connection
                .query_row("SELECT count(*) FROM chat_messages", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        let replay = first
            .prepare_personal_intent(operation, None, None, &blocks, Uuid::now_v7(), None)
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
            .commit_personal_send(operation, None, None, &blocks, 1, &initial, None)
            .unwrap()
        else {
            panic!("missing local acceptance")
        };
        let _ = first
            .commit_personal_send(operation, None, None, &blocks, 1, &initial, None)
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
            .prepare_personal_intent(next, Some(session), None, &blocks, host, None)
            .unwrap();
        assert_eq!(follow_up.title, first.session_summary(session).unwrap().title);
        assert_eq!(follow_up.conversation, before.conversation);
        assert_eq!(follow_up.task, Some(initial.task_id));
        let second = receipt(initial.task_id);
        let _ = first
            .commit_personal_send(next, Some(session), None, &blocks, 1, &second, None)
            .unwrap();
        let (_, labels) = first.usage_label_batch().unwrap();
        let labels = serde_json::to_value(labels).unwrap();
        assert_eq!(labels, serde_json::json!([
            {"send_id": initial.send_id, "display": {"task_title": before.title}},
            {"send_id": second.send_id, "display": {"task_title": follow_up.title}},
        ]));
        assert_eq!(
            first.personal_dispatch_id(second.send_id).unwrap(),
            second.send_id
        );
        use crate::chat::database::DraftTarget;
        use crate::chat::schedules::generated::SavePlanRequest;
        let now = chrono::Utc::now().timestamp();
        let attachment = crate::chat::attachment::prepare_bytes(
            "account-note.txt".into(),
            b"ordinary private draft".to_vec(),
            now,
        )
        .unwrap();
        first
            .store_attachment(attachment, DraftTarget::New)
            .unwrap();
        let plan: SavePlanRequest = serde_json::from_value(serde_json::json!({
            "request_id":Uuid::now_v7(), "definition":{
                "name":"账户计划", "content":"账户内的普通计划", "rule":{
                    "frequency":"daily", "time_zone":"Asia/Shanghai", "local_time":"09:00"
                }, "target":{"mode":"new_chat_each_run"}
            }
        })).unwrap();
        let saved = first.save_schedule(plan, now).unwrap();
        drop(first);

        let mut other = open(b, 20);
        assert!(other
            .list_ready_attachments(DraftTarget::New)
            .unwrap()
            .is_empty());
        assert!(other.list_schedules().unwrap().is_empty());
        assert!(other.read_schedule(&saved.plan_id).is_err());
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
        let mut reopened = open(a, 10);
        assert_eq!(
            reopened
                .list_ready_attachments(DraftTarget::New)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            reopened
                .read_schedule(&saved.plan_id)
                .unwrap()
                .definition
                .name,
            "账户计划"
        );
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
