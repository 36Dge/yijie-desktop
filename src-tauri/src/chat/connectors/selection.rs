//! Immutable market selections use the same transaction as messages/outbox.
//! New delivery requires live Native-owned provider evidence; durable replay
//! reads the original receipt without renewing that authority.
use super::{generated as management, selection_generated as wire};
#[path="selection_retirement.rs"]
mod retirement;
use crate::workspace_state::WorkspaceState;
use crate::chat::{
    database::{ChatRepository, ChatScope, ConversationEnqueueContext, DraftContentBlock},
    error::ChatError,
    experts::{generated as expert_wire, store as expert_store},
    models,
};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

fn db_error(_: rusqlite::Error) -> ChatError {
    ChatError::DatabaseUnavailable
}
fn invalid(_: impl std::fmt::Debug) -> ChatError {
    ChatError::InvalidInput
}
fn id(value: &str) -> Result<Uuid, ChatError> {
    Uuid::parse_str(value).map_err(invalid)
}
fn table(db: &Connection) -> Result<bool, ChatError> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='chat_market_submissions')", [], |r| r.get(0)).map_err(db_error)
}
pub(super) fn expert_storage_available(db: &Connection) -> Result<bool, ChatError> {
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='chat_expert_bindings')",
            [],
            |r| r.get(0),
        )
        .map_err(db_error)?;
    Ok(exists)
}
pub(super) fn expert_managed(db: &Connection, session: &str) -> Result<bool, ChatError> {
    if !expert_storage_available(db)? {
        return Ok(false);
    }
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM chat_expert_bindings WHERE session_id=?1)",
        [session],
        |r| r.get(0),
    )
    .map_err(db_error)
}
fn expert_storage_error(error: expert_wire::ErrorCode) -> ChatError {
    match error {
        expert_wire::ErrorCode::InvalidRequest => ChatError::InvalidInput,
        expert_wire::ErrorCode::NotFound => ChatError::NotFound,
        expert_wire::ErrorCode::RevisionConflict | expert_wire::ErrorCode::RequestConflict => {
            ChatError::ConversationConflict
        }
        expert_wire::ErrorCode::TemporarilyUnavailable => ChatError::DatabaseUnavailable,
        _ => ChatError::OrchestrationUnavailable,
    }
}
pub(crate) fn dispatch_predicate(db: &Connection, alias: &str) -> Result<String, ChatError> {
    if !table(db)? {
        return Ok("1=1".into());
    }
    // Only internal, constant SQL aliases may be used here.
    let column = match alias {
        "o" | "chat_outbox" | "b" | "market_outbox" => format!("{alias}.operation_id"),
        "chat_public_task_bindings" => "chat_public_task_bindings.create_operation_id".into(),
        _ => return Err(ChatError::InvalidInput),
    };
    Ok(format!("NOT EXISTS(SELECT 1 FROM chat_market_operation_refs market WHERE market.operation_id={column})"))
}
pub(crate) fn require_legacy_session(
    db: &Connection,
    scope: &ChatScope,
    session: Uuid,
) -> Result<(), ChatError> {
    if !table(db)? {
        return Ok(());
    }
    let marked: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM chat_market_submissions m JOIN chat_sessions s ON s.id=m.session_id WHERE s.id=?1 AND s.owner_user_id=?2 AND s.tenant_id=?3)", params![session.to_string(),scope.owner_user_id,scope.tenant_id], |r|r.get(0)).map_err(db_error)?;
    if marked || expert_managed(db, &session.to_string())? {
        Err(ChatError::OrchestrationUnavailable)
    } else {
        Ok(())
    }
}
pub(crate) fn require_legacy_operation(
    db: &Connection,
    scope: &ChatScope,
    operation: Uuid,
) -> Result<(), ChatError> {
    if !table(db)? {
        return Ok(());
    }
    let marked: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM chat_market_operation_refs a JOIN chat_market_submissions m ON m.submission_operation_id=a.submission_operation_id JOIN chat_sessions s ON s.id=m.session_id WHERE a.operation_id=?1 AND s.owner_user_id=?2 AND s.tenant_id=?3)", params![operation.to_string(),scope.owner_user_id,scope.tenant_id], |r|r.get(0)).map_err(db_error)?;
    if marked {
        Err(ChatError::OrchestrationUnavailable)
    } else {
        Ok(())
    }
}

fn normalize(payload: &wire::SubmitPayload) -> Result<wire::SubmitPayload, ChatError> {
    payload.validate().map_err(invalid)?;
    let mut value = payload.clone();
    value
        .selection
        .sort_by(|a, b| a.installation_id.cmp(&b.installation_id));
    Ok(value)
}
fn blocks(payload: &wire::SubmitPayload) -> Result<Vec<DraftContentBlock>, ChatError> {
    payload
        .content_blocks
        .iter()
        .map(|block| {
            Ok(match block {
                wire::ContentBlock::Text(v) => {
                    DraftContentBlock::selected_text(v.text.clone(), v.skills.clone())?
                }
                wire::ContentBlock::File(v) => DraftContentBlock::File(id(&v.attachment_id)?),
                wire::ContentBlock::Image(v) => DraftContentBlock::Image(id(&v.attachment_id)?),
            })
        })
        .collect()
}

/// Native/Host readiness produces this process-local evidence.
/// No caller or renderer can submit a boolean to bypass this boundary.
pub(crate) struct ExecutionAdmission {
    native_process_epoch: String,
    provider: Option<super::provider::ProviderAdmission>,
    #[cfg(test)]
    storage_only: bool,
}
impl ExecutionAdmission {
    pub(crate) fn from_host(
        host: &crate::chat::host_bridge::HostBridge,
        authority: &crate::chat::authorization::ChatAuthorizationManager,
        provider: super::provider::ProviderAdmission,
    ) -> Result<Self, ChatError> {
        if host.market_control().is_none() {
            return Err(ChatError::OrchestrationUnavailable);
        }
        Ok(Self {
            native_process_epoch: authority
                .market_identity(host.instance_nonce().to_owned())
                .native_process_epoch,
            provider: Some(provider),
            #[cfg(test)]
            storage_only: false,
        })
    }
    #[cfg(test)]
    pub(crate) fn test() -> Self {
        Self {
            native_process_epoch: Uuid::now_v7().to_string(),
            provider: None,
            storage_only: true,
        }
    }
}
#[cfg(test)]
fn require_execution_provider() -> Result<ExecutionAdmission, ChatError> {
    Err(ChatError::OrchestrationUnavailable)
}

impl ChatRepository {
    pub(crate) fn fresh_web_selection(&self,refs:&[management::SelectionRef])->Result<Vec<management::SelectionRef>,ChatError>{retirement::fresh(&self.connection,&self.scope,refs)}
    fn expert_digest(
        &self,
        payload: &expert_wire::NativeSubmitPayload,
    ) -> Result<String, ChatError> {
        let value = serde_json::to_vec(&(
            "yijie.expert-intent/v1",
            &self.scope.owner_user_id,
            &self.scope.tenant_id,
            payload,
        ))
        .map_err(invalid)?;
        Ok(self.market_intent_digest(&value))
    }

    pub(crate) fn expert_submission_replay(
        &self,
        payload: &expert_wire::NativeSubmitPayload,
    ) -> Result<Option<expert_wire::NativeSubmissionResult>, ChatError> {
        payload.validate().map_err(invalid)?;
        let mut payload = payload.clone();
        payload.submission = normalize(&payload.submission)?;
        if !table(&self.connection)? {
            return Err(ChatError::OrchestrationUnavailable);
        }
        let digest = self.expert_digest(&payload)?;
        replay(&self.connection, &self.scope, &payload.submission, &digest)?
            .map(|receipt| {
                if crate::native_auth::personal::requested() {
                    self.personal_dispatch_id(id(&receipt.turn_operation_id)?)?;
                }
                self.expert_native_receipt(receipt, &payload)
            })
            .transpose()
    }

    fn expert_native_receipt(
        &self,
        receipt: wire::SubmissionReceipt,
        request: &expert_wire::NativeSubmitPayload,
    ) -> Result<expert_wire::NativeSubmissionResult, ChatError> {
        let (snapshot, display) = expert_store::submission(
            &self.connection,
            &self.scope,
            &receipt.submission_operation_id,
        )
        .map_err(expert_storage_error)?
        .ok_or(ChatError::DatabaseUnavailable)?;
        if snapshot.turn_operation_id != receipt.turn_operation_id
            || snapshot.binding_revision != request.expected_binding_revision
            || snapshot.expert.as_ref().map(|e| (&e.expert_id, &e.version))
                != request.expert.as_ref().map(|e| (&e.expert_id, &e.version))
        {
            return Err(ChatError::ConversationConflict);
        }
        Ok(expert_wire::NativeSubmissionResult {
            receipt,
            expert: display,
            binding_revision: snapshot.binding_revision,
        })
    }

    #[cfg(test)]
    pub(crate) fn expert_submission_admitted(
        &mut self,
        request: expert_wire::NativeSubmitPayload,
        revision: u64,
        admission: ExecutionAdmission,
        resolved: Option<expert_store::ResolvedExpert>,
    ) -> Result<expert_wire::NativeSubmissionResult, ChatError> {
        self.commit_expert_submission(request, revision, admission, resolved, None)
    }
    fn commit_expert_submission(
        &mut self,
        mut request: expert_wire::NativeSubmitPayload,
        revision: u64,
        admission: ExecutionAdmission,
        resolved: Option<expert_store::ResolvedExpert>,
        account: Option<&crate::native_auth::personal::Admission>,
    ) -> Result<expert_wire::NativeSubmissionResult, ChatError> {
        request.validate().map_err(invalid)?;
        request.submission = normalize(&request.submission)?;
        let receipt = self.freeze_submission(
            request.submission.clone(),
            revision,
            admission,
            Some((&request, resolved.as_ref())),
            account,
        )?;
        self.expert_native_receipt(receipt, &request)
    }
    fn market_digest(&self, payload: &wire::SubmitPayload) -> Result<String, ChatError> {
        let value = serde_json::to_vec(&(
            "yijie.market-intent/v1",
            &self.scope.owner_user_id,
            &self.scope.tenant_id,
            payload,
        ))
        .map_err(invalid)?;
        Ok(self.market_intent_digest(&value))
    }

    fn market_submission_replay(
        &self,
        payload: &wire::SubmitPayload,
    ) -> Result<Option<wire::SubmissionReceipt>, ChatError> {
        if !table(&self.connection)? {
            return Err(ChatError::OrchestrationUnavailable);
        }
        let payload = normalize(payload)?;
        let digest = self.market_digest(&payload)?;
        let receipt=replay(&self.connection,&self.scope,&payload,&digest)?;
        if crate::native_auth::personal::requested() {
            if let Some(row)=receipt.as_ref(){self.personal_dispatch_id(id(&row.turn_operation_id)?)?;}
        }
        Ok(receipt)
    }

    /// Same-scope accepted replay precedes current provider/installation checks.
    #[cfg(test)]
    pub(crate) fn market_submission(
        &mut self,
        payload: wire::SubmitPayload,
        authorization_revision: u64,
    ) -> Result<wire::SubmissionReceipt, ChatError> {
        if !table(&self.connection)? {
            return Err(ChatError::OrchestrationUnavailable);
        }
        let payload = normalize(&payload)?;
        let digest = self.market_digest(&payload)?;
        if let Some(receipt) = replay(&self.connection, &self.scope, &payload, &digest)? {
            return Ok(receipt);
        }
        require_unused_operation(&self.connection, &payload.operation_id)?;
        let admission = require_execution_provider()?;
        self.freeze_market_submission(payload, authorization_revision, admission)
    }

    #[cfg(test)]
    pub(crate) fn market_submission_admitted(
        &mut self,
        payload: wire::SubmitPayload,
        revision: u64,
        admission: ExecutionAdmission,
    ) -> Result<wire::SubmissionReceipt, ChatError> {
        self.freeze_market_submission(payload, revision, admission)
    }

    #[cfg(test)]
    fn freeze_market_submission(
        &mut self,
        payload: wire::SubmitPayload,
        authorization_revision: u64,
        admission: ExecutionAdmission,
    ) -> Result<wire::SubmissionReceipt, ChatError> {
        self.freeze_submission(payload, authorization_revision, admission, None, None)
    }

    fn freeze_submission(
        &mut self,
        payload: wire::SubmitPayload,
        authorization_revision: u64,
        admission: ExecutionAdmission,
        expert: Option<(
            &expert_wire::NativeSubmitPayload,
            Option<&expert_store::ResolvedExpert>,
        )>,
        account: Option<&crate::native_auth::personal::Admission>,
    ) -> Result<wire::SubmissionReceipt, ChatError> {
        if crate::native_auth::personal::requested()
            && !account.is_some_and(|send| send.may_start())
        {
            return Err(ChatError::ScopeDenied);
        }
        if !table(&self.connection)? {
            return Err(ChatError::OrchestrationUnavailable);
        }
        let mut payload = normalize(&payload)?;
        let original_payload=payload.clone();
        let request_digest = if let Some((request, _)) = expert {
            self.expert_digest(request)?
        } else {
            self.market_digest(&payload)?
        };
        if let Some(receipt) = replay(&self.connection, &self.scope, &payload, &request_digest)? {
            return Ok(receipt);
        }
        require_unused_operation(&self.connection, &payload.operation_id)?;
        payload.selection=retirement::fresh(&self.connection,&self.scope,&payload.selection)?;
        if let Some((request, resolved)) = expert {
            expert_store::admit_submission(&self.connection, &self.scope, request, resolved)
                .map_err(expert_storage_error)?;
        } else if let Some(session) = &payload.session_id {
            if expert_managed(&self.connection, session)? {
                return Err(ChatError::OrchestrationUnavailable);
            }
        }
        #[cfg(test)]
        let require_qualification = !admission.storage_only;
        #[cfg(not(test))]
        let require_qualification = true;
        if require_qualification && !payload.selection.is_empty() {
            let provider = admission
                .provider
                .as_ref()
                .ok_or(ChatError::OrchestrationUnavailable)?;
            super::provider::preflight(&self.connection, &self.scope, &payload.selection, provider)
                .map_err(|_| ChatError::OrchestrationUnavailable)?;
        }
        let blocks = blocks(&payload)?;
        crate::chat::database::validate_draft_blocks(&blocks)?;
        if authorization_revision == 0
            || (payload.session_id.is_none() && payload.intent.expected_revision != 0)
        {
            return Err(ChatError::InvalidInput);
        }
        let op = id(&payload.operation_id)?;
        let session = payload.session_id.as_deref().map(id).transpose()?;
        let initial_host_turn = if let Some(session) = session {
            if self.agent_session_id_for_session_optional_model(session)?.is_none() {
                if expert.is_some() || !super::initial_host_turn::proven_unbound(&self.connection, &self.scope, session, None)? {
                    return Err(ChatError::OrchestrationUnavailable);
                }
                true
            } else { false }
        } else { false };
        let permission = self.permission_state(session)?;
        let native_approvals = !payload.selection.is_empty()
            && admission.provider.as_ref().is_some_and(super::provider::ProviderAdmission::native_approvals);
        if !payload.selection.is_empty() && (permission.mode != permission.authorized_mode()
            || (permission.mode != crate::chat::runtime_permissions::PermissionMode::Ask && !native_approvals)) {
            return Err(ChatError::MarketPermissionModeUnavailable);
        }
        let permission_mode = permission.authorized_mode().as_str();
        // Reject known stale references before idempotent projectless workspace
        // provisioning, then check again within the message/outbox transaction.
        display_snapshot(&self.connection, &self.scope, &payload.selection)?;
        let project = match (session, payload.project_id.as_deref()) {
            (None, Some(project)) => Some(id(project)?),
            (None, None) => Some(self.ensure_projectless_workspace(op)?),
            (Some(_), None) => None,
            _ => return Err(ChatError::InvalidInput),
        };
        if initial_host_turn {
            crate::chat::migrations::migrate_to_target(&mut self.connection, crate::chat::migrations::MARKET_INITIAL_HOST_TURN_SCHEMA_VERSION)?;
        }
        let now = super::now().map_err(|_| ChatError::DatabaseUnavailable)?;
        let retired=payload.selection!=original_payload.selection;
        if retired{crate::chat::migrations::migrate_to_target(&mut self.connection,crate::chat::migrations::BUILTIN_WEB_SELECTION_SCHEMA_VERSION)?;}
        if native_approvals {
            crate::chat::migrations::migrate_to_target(&mut self.connection, crate::chat::migrations::MARKET_NATIVE_APPROVAL_SCHEMA_VERSION)?;
        }
        let tx = self.connection.transaction().map_err(db_error)?;
        // Recheck under the same transaction as the existing outbox writer.
        if let Some(receipt) = replay(&tx, &self.scope, &original_payload, &request_digest)? {
            return Ok(receipt);
        }
        require_unused_operation(&tx, &payload.operation_id)?;
        if let Some((request, resolved)) = expert {
            expert_store::admit_submission(&tx, &self.scope, request, resolved)
                .map_err(expert_storage_error)?;
        } else if let Some(session) = &payload.session_id {
            if expert_managed(&tx, session)? {
                return Err(ChatError::OrchestrationUnavailable);
            }
        }
        let display = display_snapshot(&tx, &self.scope, &payload.selection)?;
        let context = ConversationEnqueueContext {
            scope: &self.scope,
            now,
            scheduled: None,
            draft: false,
            market: true,
        };
        let (session, local_turn, turn_operation, create_operation) = if let Some(session) = session
        {
            let turn_op = account.map_or(op, |send| send.send_id);
            let turn = Self::enqueue_turn_in_transaction(&tx, context, session, &blocks, turn_op)?;
            (session, turn, turn_op, None)
        } else {
            let pending = Self::create_with_turn_operation(
                &tx,
                context,
                project.ok_or(ChatError::InvalidInput)?,
                &blocks,
                op,
                authorization_revision,
                account.map(|send| send.send_id),
            )?;
            (
                pending.session_id,
                pending.turn_id,
                pending.turn_operation_id,
                Some(pending.create_operation_id),
            )
        };
        if let Some(send) = account {
            crate::chat::personal_sends::bind_admitted_turn(
                &tx,
                crate::chat::personal_sends::PersonalTurnBinding {
                    operation: op,
                    session,
                    turn: local_turn,
                    turn_operation,
                    create_operation,
                },
                send,
            )?;
        }
        models::freeze_conversation(
            &tx,
            session,
            turn_operation,
            create_operation,
            &models::ModelIntent {
                profile_id: payload.intent.profile_id,
                expected_revision: payload.intent.expected_revision,
            },
        )?;
        let snapshot = wire::freeze_selection(turn_operation.to_string(), payload.selection)
            .map_err(invalid)?;
        let receipt = wire::SubmissionReceipt {
            outcome: "local_durable_accepted".into(),
            session_id: session.to_string(),
            local_turn_id: local_turn.to_string(),
            submission_operation_id: op.to_string(),
            turn_operation_id: turn_operation.to_string(),
            selection_digest: snapshot.selection_digest.clone(),
        };
        receipt.validate().map_err(invalid)?;
        tx.execute("INSERT INTO chat_market_submissions(submission_operation_id,session_id,local_turn_id,turn_operation_id,format_version,request_digest,snapshot_json,display_json,receipt_json,created_at,authorization_revision,permission_mode,native_process_epoch) VALUES(?1,?2,?3,?4,1,?5,?6,?7,?8,?9,?10,?11,?12)",params![receipt.submission_operation_id,receipt.session_id,receipt.local_turn_id,receipt.turn_operation_id,request_digest,serde_json::to_string(&snapshot).map_err(invalid)?,serde_json::to_string(&display).map_err(invalid)?,serde_json::to_string(&receipt).map_err(invalid)?,now,i64::try_from(authorization_revision).map_err(invalid)?,permission_mode,admission.native_process_epoch]).map_err(db_error)?;
        if native_approvals {
            tx.execute("UPDATE chat_market_submissions SET native_approval_version=1 WHERE submission_operation_id=?1",
                [&receipt.submission_operation_id]).map_err(db_error)?;
        }
        if retired{tx.execute("INSERT INTO chat_builtin_web_selection_origins(submission_operation_id,normalization_version,original_selection_json) VALUES(?1,1,?2)",params![receipt.submission_operation_id,serde_json::to_string(&original_payload.selection).map_err(invalid)?]).map_err(db_error)?;}
        if initial_host_turn {
            tx.execute("INSERT INTO chat_market_initial_host_turns(operation_id,session_id,format_version,local_model_revision) VALUES(?1,?2,1,?3)",params![receipt.submission_operation_id,receipt.session_id,payload.intent.expected_revision]).map_err(db_error)?;
        }
        let delivery_family = if expert.is_some() { "expert" } else { "market" };
        if let Some((request, resolved)) = expert {
            expert_store::freeze_submission(&tx, &self.scope, request, resolved, &receipt, now)
                .map_err(expert_storage_error)?;
        }
        tx.execute("INSERT INTO chat_market_dispatch(submission_operation_id,format_version,state,updated_at) VALUES(?1,1,'pending',?2)",params![receipt.submission_operation_id,now]).map_err(db_error)?;
        for alias in std::iter::once(op).chain((op != turn_operation).then_some(turn_operation)) {
            tx.execute("INSERT INTO chat_market_operation_refs(operation_id,submission_operation_id) VALUES(?1,?2)",params![alias.to_string(),op.to_string()]).map_err(db_error)?;
        }
        crate::chat::delivery::initialize(
            &tx,
            session,
            local_turn,
            turn_operation,
            create_operation,
            delivery_family,
            now,
        )?;
        tx.commit().map_err(db_error)?;
        Ok(receipt)
    }
}

fn replay(
    db: &Connection,
    scope: &ChatScope,
    payload: &wire::SubmitPayload,
    digest: &str,
) -> Result<Option<wire::SubmissionReceipt>, ChatError> {
    let stored: Option<(String,String,String)> = db.query_row("SELECT m.request_digest,m.snapshot_json,m.receipt_json FROM chat_market_submissions m JOIN chat_sessions s ON s.id=m.session_id WHERE m.submission_operation_id=?1 AND s.owner_user_id=?2 AND s.tenant_id=?3 AND m.format_version=1", params![payload.operation_id,scope.owner_user_id,scope.tenant_id],|r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(db_error)?;
    stored
        .map(|(saved, snapshot, receipt)| {
            if saved != digest {
                return Err(ChatError::ConversationConflict);
            }
            let snapshot: wire::SelectionSnapshot =
                serde_json::from_str(&snapshot).map_err(|_| ChatError::DatabaseUnavailable)?;
            let receipt: wire::SubmissionReceipt =
                serde_json::from_str(&receipt).map_err(|_| ChatError::DatabaseUnavailable)?;
            if receipt.submission_operation_id != payload.operation_id
                || snapshot.turn_operation_id != receipt.turn_operation_id
                || snapshot.selection_digest != receipt.selection_digest
                || retirement::original(db,&payload.operation_id)?.unwrap_or_else(||snapshot.selection.clone()) != payload.selection
            {
                return Err(ChatError::DatabaseUnavailable);
            }
            Ok(receipt)
        })
        .transpose()
}
fn require_unused_operation(db: &Connection, op: &str) -> Result<(), ChatError> {
    let used: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM chat_outbox WHERE operation_id=?1 UNION ALL SELECT 1 FROM chat_turns WHERE operation_id=?1 UNION ALL SELECT 1 FROM chat_operation_models WHERE operation_id=?1 UNION ALL SELECT 1 FROM chat_market_operation_refs WHERE operation_id=?1)", [op], |r|r.get(0)).map_err(db_error)?;
    if used {
        Err(ChatError::ConversationConflict)
    } else {
        Ok(())
    }
}
fn display_snapshot(
    db: &Connection,
    scope: &ChatScope,
    refs: &[management::SelectionRef],
) -> Result<Vec<management::SelectionDisplay>, ChatError> {
    refs.iter()
        .map(|reference| {
            let item = super::store::find(
                db,
                scope,
                &super::catalog().catalog,
                &reference.installation_id,
            )
            .map_err(|_| ChatError::ConversationConflict)?;
            if item.revision != reference.revision || item.generation != reference.generation {
                return Err(ChatError::ConversationConflict);
            }
            let entry = super::catalog()
                .catalog
                .iter()
                .find(|e| e.service_id == item.service_id)
                .ok_or(ChatError::NotFound)?;
            Ok(management::SelectionDisplay {
                service_id: entry.service_id.clone(),
                display_name: entry.display_name.clone(),
                reference: reference.clone(),
            })
        })
        .collect()
}

fn submission_error(error: ChatError) -> wire::ErrorCode {
    match error {
        ChatError::MarketPermissionModeUnavailable => wire::ErrorCode::PermissionModeUnavailable,
        ChatError::InvalidInput => wire::ErrorCode::InvalidRequest,
        ChatError::ConversationConflict => wire::ErrorCode::RequestConflict,
        ChatError::NotFound => wire::ErrorCode::NotFound,
        ChatError::OrchestrationUnavailable => wire::ErrorCode::ExecutionUnavailable,
        _ => wire::ErrorCode::TemporarilyUnavailable,
    }
}

fn expert_submission_error(error: ChatError) -> expert_wire::ErrorCode {
    match error {
        ChatError::MarketPermissionModeUnavailable => expert_wire::ErrorCode::PermissionModeUnavailable,
        ChatError::InvalidInput => expert_wire::ErrorCode::InvalidRequest,
        ChatError::ConversationConflict => expert_wire::ErrorCode::RequestConflict,
        ChatError::NotFound => expert_wire::ErrorCode::NotFound,
        ChatError::ScopeDenied => expert_wire::ErrorCode::PermissionDenied,
        ChatError::OrchestrationUnavailable | ChatError::SidecarUnavailable => {
            expert_wire::ErrorCode::QualificationRequired
        }
        _ => expert_wire::ErrorCode::TemporarilyUnavailable,
    }
}

/// FEAT-158 wraps the existing admitted queue. A local durable replay is read
/// before resources/Host/provider work and never creates a second turn.
#[tauri::command]
pub(crate) async fn chat_expert_submit_v1(
    request: serde_json::Value,
    app: tauri::AppHandle,
    chat_runtime: WorkspaceState<'_, crate::chat::ChatRuntime>,
    ipc_runtime: tauri::State<'_, crate::chat::ipc::ChatIpcRuntime>,
    skill_runtime: WorkspaceState<'_, crate::skills::SkillRuntime>,
) -> Result<expert_wire::NativeSubmitResponse, expert_wire::Error> {
    use crate::chat::{authorization::AuthorizationFailure, RuntimeMode};
    use expert_wire::ErrorCode as Code;
    use tauri::Manager;
    let auth_error = |error| match error {
        AuthorizationFailure::ContextInvalid => Code::ContextInvalid,
        AuthorizationFailure::CapabilityDenied => Code::PermissionDenied,
    };
    let known_id = request
        .get("requestId")
        .and_then(serde_json::Value::as_str)
        .filter(|s| super::store::id(s).is_ok())
        .map(str::to_owned);
    let result = async {
        let request: expert_wire::NativeSubmitRequest =
            serde_json::from_value(request).map_err(|_| Code::InvalidRequest)?;
        if !crate::chat::experts::enabled() {
            return Err(Code::QualificationRequired);
        }
        let scope = match &chat_runtime.mode {
            RuntimeMode::Local(config) => config.scope.clone(),
            _ => return Err(Code::PermissionDenied),
        };
        let context = id(&request.context_id).map_err(|_| Code::ContextInvalid)?;
        let create = request.payload.submission.session_id.is_none();
        let selected = !request.payload.submission.selection.is_empty();
        let mut required = vec!["task.read", "task.create"];
        if create {
            required.push("workspace.use");
        }
        if selected {
            required.push("connector.use");
        }
        if request.payload.expert.is_some() {
            required.push("plugin.read");
        }
        let authority = chat_runtime
            .authorization_manager()
            .map_err(|_| Code::ContextInvalid)?;
        authority
            .with_market_authority(
                context,
                &scope,
                &required,
                super::now().map_err(|_| Code::TemporarilyUnavailable)?,
                |_| (),
            )
            .map_err(auth_error)?;
        let database = chat_runtime
            .database()
            .await
            .map_err(|_| Code::TemporarilyUnavailable)?;
        let admission_gate = authority.market_admission_lock().await;
        let replay_scope = scope.clone();
        let replay_authority = authority.clone();
        let replay_required = required.clone();
        let replay_payload = request.payload.clone();
        let previous = database
            .call(move |repo| {
                Ok(replay_authority
                    .with_market_authority(
                        context,
                        &replay_scope,
                        &replay_required,
                        super::now().map_err(|_| ChatError::DatabaseUnavailable)?,
                        |_| {
                            repo.expert_submission_replay(&replay_payload)
                                .map_err(expert_submission_error)
                        },
                    )
                    .map_err(auth_error)
                    .and_then(|v| v))
            })
            .await
            .map_err(|_| Code::TemporarilyUnavailable)??;
        if let Some(data) = previous {
            return Ok(expert_wire::NativeSubmitResponse {
                schema_version: 1,
                request_id: request.request_id,
                data,
            });
        }

        chat_runtime
            .ensure_demo_fast_sidecar()
            .await
            .map_err(|_| Code::QualificationRequired)?;
        let host = chat_runtime
            .local_host_bridge()
            .await
            .map_err(|_| Code::QualificationRequired)?;
        let native_scope = authority
            .with_market_authority(
                context,
                &scope,
                &required,
                super::now().map_err(|_| Code::TemporarilyUnavailable)?,
                |value| value,
            )
            .map_err(auth_error)?;
        crate::chat::experts::require_execution(
            &chat_runtime,
            &skill_runtime,
            &host,
            native_scope.clone(),
        )
        .await?;
        let resolved = match &request.payload.expert {
            Some(selection) => Some(
                skill_runtime
                    .expert_resolve(&chat_runtime, selection)
                    .await?,
            ),
            None => None,
        };
        let wanted=request.payload.submission.selection.clone();
        let fresh_selection=database.call(move|repo|repo.fresh_web_selection(&wanted)).await.map_err(|_|Code::SelectionStale)?;
        let provider = super::provider::read_admission(
            &database,
            &host,
            &scope,
            native_scope,
            &fresh_selection,
        )
        .await
        .map_err(|_| Code::SelectionStale)?;
        let admission = ExecutionAdmission::from_host(&host, &authority, provider)
            .map_err(|_| Code::QualificationRequired)?;
        let account = if crate::native_auth::personal::requested() {
            let auth = app.state::<crate::native_auth::NativeAuthRuntime>();
            let ws = auth
                .personal_current()
                .await
                .map_err(|_| Code::PermissionDenied)?;
            if !chat_runtime.matches_personal(ws) {
                return Err(Code::PermissionDenied);
            }
            let instance =
                crate::native_auth::personal::host_instance().ok_or(Code::QualificationRequired)?;
            let payload = request.payload.clone();
            let checked_scope = scope.clone();
            let checked_expert = resolved.clone();
            let op = id(&payload.submission.operation_id).map_err(|_| Code::InvalidRequest)?;
            let intent = database
                .call(move |repo| {
                    expert_store::admit_submission(
                        &repo.connection,
                        &checked_scope,
                        &payload,
                        checked_expert.as_ref(),
                    )
                    .map_err(expert_storage_error)?;
                    let session = payload
                        .submission
                        .session_id
                        .as_deref()
                        .map(id)
                        .transpose()?;
                    let project = payload
                        .submission
                        .project_id
                        .as_deref()
                        .map(id)
                        .transpose()?;
                    let variant = repo.expert_digest(&payload)?;
                    repo.prepare_personal_intent(
                        op,
                        session,
                        project,
                        &blocks(&payload.submission)?,
                        instance,
                        Some(&variant),
                    )
                })
                .await
                .map_err(expert_submission_error)?;
            let model = models::profile_id(request.payload.submission.intent.profile_id);
            match intent.admit(&auth, ws, op, Some(model)).await {
                Ok(receipt) if receipt.may_start() => Some(receipt),
                Err(crate::native_auth::NativeAuthError::InsufficientCredits {
                    balance,
                    revision,
                }) => {
                    crate::chat::personal_sends::remember_expert_refusal(
                        ws,
                        id(&request.request_id).map_err(|_| Code::InvalidRequest)?,
                        balance,
                        revision,
                    );
                    return Err(Code::PermissionDenied);
                }
                _ => return Err(Code::OutcomeUnknown),
            }
        } else {
            None
        };
        let wake_authority = authority.clone();
        let data = database
            .call(move |repo| {
                Ok(authority
                    .with_market_authority(
                        context,
                        &scope,
                        &required,
                        super::now().map_err(|_| ChatError::DatabaseUnavailable)?,
                        |current| {
                            expert_store::admit_submission(
                                &repo.connection,
                                &scope,
                                &request.payload,
                                resolved.as_ref(),
                            )?;
                            let revision = u64::try_from(current.authorization_revision)
                                .map_err(|_| Code::ContextInvalid)?;
                            repo.commit_expert_submission(
                                request.payload,
                                revision,
                                admission,
                                resolved,
                                account.as_ref(),
                            )
                            .map_err(expert_submission_error)
                        },
                    )
                    .map_err(auth_error)
                    .and_then(|v| v))
            })
            .await
            .map_err(|_| Code::TemporarilyUnavailable)??;
        drop(admission_gate);
        if let Ok(application) = chat_runtime.local_conversation_application().await {
            let _ = ipc_runtime
                .ensure_coordinator(app, application, wake_authority)
                .await;
        }
        Ok(expert_wire::NativeSubmitResponse {
            schema_version: 1,
            request_id: request.request_id,
            data,
        })
    }
    .await;
    result.map_err(|code| expert_wire::Error {
        schema_version: 1,
        request_id: known_id,
        retryable: code == expert_wire::ErrorCode::TemporarilyUnavailable,
        code,
    })
}

#[tauri::command]
pub(crate) async fn chat_market_submit_v1(
    request: serde_json::Value,
    app: tauri::AppHandle,
    chat_runtime: WorkspaceState<'_, crate::chat::ChatRuntime>,
    ipc_runtime: tauri::State<'_, crate::chat::ipc::ChatIpcRuntime>,
) -> Result<wire::SubmitResponse, wire::Error> {
    use crate::chat::{authorization::AuthorizationFailure, RuntimeMode};
    use tauri::Manager;
    let auth_error = |e| match e {
        AuthorizationFailure::ContextInvalid => wire::ErrorCode::ContextInvalid,
        AuthorizationFailure::CapabilityDenied => wire::ErrorCode::PermissionDenied,
    };
    let known_id = request
        .get("requestId")
        .and_then(serde_json::Value::as_str)
        .filter(|s| super::store::id(s).is_ok())
        .map(str::to_owned);
    let result = async {
        let request: wire::SubmitRequest =
            serde_json::from_value(request).map_err(|_| wire::ErrorCode::InvalidRequest)?;
        if !super::enabled() || !models::enabled() {
            return Err(wire::ErrorCode::ExecutionUnavailable);
        }
        let scope = match &chat_runtime.mode {
            RuntimeMode::Local(config) => config.scope.clone(),
            _ => return Err(wire::ErrorCode::PermissionDenied),
        };
        let context = id(&request.context_id).map_err(|_| wire::ErrorCode::ContextInvalid)?;
        let mut create = request.payload.session_id.is_none();
        let selected = !request.payload.selection.is_empty();
        let authority = chat_runtime
            .authorization_manager()
            .map_err(|_| wire::ErrorCode::ContextInvalid)?;
        let now = super::now().map_err(|_| wire::ErrorCode::TemporarilyUnavailable)?;
        authority
            .with_market_submit_context(context, &scope, create, selected, now, |_| ())
            .map_err(auth_error)?;
        let database = chat_runtime
            .database()
            .await
            .map_err(|_| wire::ErrorCode::TemporarilyUnavailable)?;
        // Serialize before checking replay too: an identical request queued
        // behind a first submit must observe its receipt before live admission.
        let _admission_gate = authority.market_admission_lock().await;
        let replay_scope = scope.clone();
        let replay_authority = authority.clone();
        let replay_payload = request.payload.clone();
        let previous = database
            .call(move |repo| {
                Ok(replay_authority
                    .with_market_submit_context(
                        context,
                        &replay_scope,
                        create,
                        selected,
                        super::now().map_err(|_| ChatError::DatabaseUnavailable)?,
                        |_| {
                            repo.market_submission_replay(&replay_payload)
                                .map_err(submission_error)
                        },
                    )
                    .map_err(auth_error)
                    .and_then(|value| value))
            })
            .await
            .map_err(|_| wire::ErrorCode::TemporarilyUnavailable)??;
        if let Some(receipt) = previous {
            // Reading a durable receipt neither starts a Host nor renews tool
            // authority. Pending/unknown execution is recovered by original ID.
            return Ok(wire::SubmitResponse {
                schema_version: 1,
                request_id: request.request_id,
                data: receipt,
            });
        }
        if let Some(session) = request.payload.session_id.as_deref() {
            let session = id(session).map_err(|_| wire::ErrorCode::InvalidRequest)?;
            create = database.call(move |repo| Ok(repo.agent_session_id_for_session_optional_model(session)?.is_none()))
                .await.map_err(|_| wire::ErrorCode::TemporarilyUnavailable)?;
        }
        chat_runtime
            .ensure_demo_fast_sidecar()
            .await
            .map_err(|_| wire::ErrorCode::ExecutionUnavailable)?;
        let host = chat_runtime
            .local_host_bridge()
            .await
            .map_err(|_| wire::ErrorCode::ExecutionUnavailable)?;
        let current_time = super::now().map_err(|_| wire::ErrorCode::TemporarilyUnavailable)?;
        let revision = authority
            .with_market_submit_context(context, &scope, create, selected, current_time, |r| r)
            .map_err(auth_error)?;
        let provider_scope = authority
            .market_dispatch_authority(&scope, revision, create, selected, current_time)
            .map_err(auth_error)?;
        let wanted=request.payload.selection.clone();
        let fresh_selection=database.call(move|repo|repo.fresh_web_selection(&wanted)).await.map_err(|_|wire::ErrorCode::SelectionStale)?;
        let provider = super::provider::read_admission(
            &database,
            &host,
            &scope,
            provider_scope,
            &fresh_selection,
        )
        .await
        .map_err(|_| wire::ErrorCode::ExecutionUnavailable)?;
        let admission = ExecutionAdmission::from_host(&host, &authority, provider)
            .map_err(|_| wire::ErrorCode::ExecutionUnavailable)?;
        let account=if crate::native_auth::personal::requested() {
            let auth=app.state::<crate::native_auth::NativeAuthRuntime>();
            let ws=auth.personal_current().await.map_err(|_|wire::ErrorCode::PermissionDenied)?;
            if !chat_runtime.matches_personal(ws){return Err(wire::ErrorCode::PermissionDenied);}
            if selected {
                chat_runtime.require_personal_product_access(&["task.create","task.read","connector.use"]).await
                    .map_err(|_|wire::ErrorCode::PermissionDenied)?;
            }
            let instance=crate::native_auth::personal::host_instance().ok_or(wire::ErrorCode::ExecutionUnavailable)?;
            let payload=request.payload.clone();
            let op=id(&payload.operation_id).map_err(|_|wire::ErrorCode::InvalidRequest)?;
            let intent=database.call(move |repo|{
                let variant=repo.market_digest(&payload)?;
                repo.prepare_personal_intent(op,payload.session_id.as_deref().map(id).transpose()?,
                    payload.project_id.as_deref().map(id).transpose()?,&blocks(&payload)?,instance,Some(&variant))
            }).await.map_err(|_|wire::ErrorCode::InvalidRequest)?;
            let model = models::profile_id(request.payload.intent.profile_id);
            match intent.admit(&auth,ws,op,Some(model)).await {
                Ok(v) if v.may_start()=>Some(v),
                Err(crate::native_auth::NativeAuthError::InsufficientCredits{balance,revision})=>{
                    crate::chat::personal_sends::remember_expert_refusal(ws,id(&request.request_id).map_err(|_|wire::ErrorCode::InvalidRequest)?,balance,revision);
                    return Err(wire::ErrorCode::PermissionDenied);
                }
                _=>return Err(wire::ErrorCode::TemporarilyUnavailable),
            }
        }else{None};
        let wake_authority = authority.clone();
        let receipt = database
            .call(move |repo| {
                let now = super::now().map_err(|_| ChatError::DatabaseUnavailable)?;
                Ok(authority
                    .with_market_submit_context(
                        context,
                        &scope,
                        create,
                        selected,
                        now,
                        |revision| {
                            repo.freeze_submission(request.payload, revision, admission, None, account.as_ref())
                                .map_err(submission_error)
                        },
                    )
                    .map_err(auth_error)
                    .and_then(|value| value))
            })
            .await
            .map_err(|_| wire::ErrorCode::TemporarilyUnavailable)??;
        drop(_admission_gate);
        // Wake the same owner used by ordinary chat. Its explicit market
        // dispatcher cannot fall back to legacy turn submission. A wake error
        // cannot undo the durable receipt or invent a replacement operation.
        if let Ok(application) = chat_runtime.local_conversation_application().await {
            let _ = ipc_runtime
                .ensure_coordinator(app, application, wake_authority)
                .await;
        }
        Ok(wire::SubmitResponse {
            schema_version: 1,
            request_id: request.request_id,
            data: receipt,
        })
    }
    .await;
    result.map_err(|code| wire::Error {
        schema_version: 1,
        request_id: known_id,
        retryable: code == wire::ErrorCode::TemporarilyUnavailable,
        code,
    })
}

#[cfg(test)]
#[path = "selection_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "selection_expert_tests.rs"]
mod expert_tests;
