use super::artifact::{
    decode_artifact_event_envelope_v3, ArtifactProjection, ArtifactTransferService,
    ReadyFileContent, ReadyFileReadError, ReadyImageContent, ReadyImageReadError,
    ReadyReportContent, ReadyReportReadError, ReadyVideoContent, ReadyVideoRangeContent,
    ReadyVideoRangeRequest, ReadyVideoReadError,
};
use super::attachment::PreparedAttachment;
use super::authorization::{ChatAction, ChatAuthorizationManager};
use super::database::{
    ActiveTurnContext, AttachmentSummary, ClaimedDeletion, ClaimedOutbox, CleanupSurfaceState,
    DeletionStatus, DraftContentBlock, DraftTarget, Feat134HistorySnapshot, HistoryPage,
    HistoryReadOptions, MessageContentBlockProjection, OutboxKind, PendingConversation,
    ProjectSummary, PublicTaskBindingState, PublicTaskControlPlaneStatus, ReasoningItem,
    ReasoningPart, ReasoningStatus, RecoverySnapshot, SessionPage, SessionPageCursor,
    SessionSummary, StartTurnDispatchV2, OUTBOX_MAX_ATTEMPTS,
};
use super::error::ChatError;
use super::feat134::{Feat134HistoryProjection, Feat134Hydration, Feat134Projection};
use super::feat136::ExecutionProjection;
use super::feat137::{
    require_pending_decision_authority, ApprovalDecisionFailure, ApprovalDecisionIdentity,
    ApprovalDecisionResult, ApprovalProjection, HostPendingApprovalSnapshot, PendingApproval,
    PendingApprovalSnapshot,
};
use super::host_bridge::{HostBridge, HostTrace};
use super::host_domain::{
    HostApprovalDecision, HostBridgeError, HostBridgeErrorKind, HostCleanupOutcome,
    HostCleanupReason, HostCleanupSurfaceStatus, HostErrorCode, HostEventCursor, HostSessionState,
    HostStreamEvent,
};
#[cfg(test)]
use super::native_project;
use super::public_tasks::{
    PublicTaskControlPlane, PublicTaskCreateIntent, PublicTaskCreateOutcome, PublicTaskIssueCode,
};
use super::worker::DatabaseWorker;
use std::fmt::{Debug, Formatter};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;
use uuid::Uuid;

const OUTBOX_LEASE_SECONDS: i64 = 30;
const RETRY_DELAY_SECONDS: i64 = 5;
const PROGRESS_FLUSH_EVENT_COUNT: usize = 16;
const PROGRESS_FLUSH_INTERVAL: Duration = Duration::from_millis(50);
// The owned MCP call timeout is 60s. Retain its existing event subscription for
// at most that window plus notification delivery slack after a turn terminal.
// This deadline grants no execution time, approval, retry, or history poll.
const MARKET_TERMINAL_DRAIN: Duration = Duration::from_secs(65);

fn market_terminal_deadline(
    terminal: bool,
    pending: bool,
    deadline: &mut Option<tokio::time::Instant>,
    now: tokio::time::Instant,
) -> Option<tokio::time::Instant> {
    if !terminal {
        return None;
    }
    let until = *deadline.get_or_insert(now + MARKET_TERMINAL_DRAIN);
    (pending && now < until).then_some(until)
}

#[derive(Clone)]
pub struct ConversationApplication {
    market_authority: Option<ChatAuthorizationManager>,
    database: DatabaseWorker,
    host: Option<Arc<HostBridge>>,
    public_tasks: Option<Arc<dyn PublicTaskControlPlane>>,
    artifact_transfers: Option<ArtifactTransferService>,
    feat137_streaming_enabled: bool,
    lifecycle: super::lifecycle::Lifecycle,
    schedule_authority: Option<crate::native_auth::NativeAuthRuntime>,
    coordinator_stopping: Arc<std::sync::atomic::AtomicBool>,
    recovery_poll: Arc<std::sync::Mutex<Option<(u64, std::time::Instant)>>>,
    schedule_poll: Arc<std::sync::Mutex<Option<(u64, i64)>>>,
}

#[derive(Clone)]
pub struct AuthorizedConversationApplication {
    application: ConversationApplication,
    authorization: ChatAuthorizationManager,
}

impl Debug for AuthorizedConversationApplication {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuthorizedConversationApplication")
            .field("application", &self.application)
            .field("authorization", &self.authorization)
            .finish()
    }
}

impl AuthorizedConversationApplication {
    pub async fn turn_model(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        turn_id: Uuid,
    ) -> Result<super::turn_model_generated::TurnModelView, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        let profile_id = self
            .application
            .database
            .call(move |r| r.turn_model_profile(session_id, turn_id))
            .await?;
        self.authorize(context_id, ChatAction::ReadSessions)?;
        Ok(super::turn_model_generated::TurnModelView {
            session_id,
            turn_id,
            profile_id,
        })
    }
    pub async fn read_credits(
        &self,
        context: Uuid,
        turn: Option<(Uuid, Uuid)>,
    ) -> Result<super::credits_generated::CreditView, ChatError> {
        self.authorize(context, ChatAction::ReadSessions)?;
        let host = self
            .application
            .host
            .as_deref()
            .ok_or(ChatError::SidecarUnavailable)?;
        let binding = if let Some((session, id)) = turn {
            self.application
                .database
                .call(move |r| r.credit_target(session, id))
                .await?
        } else {
            None
        };
        let value = host
            .read_credits(binding)
            .await
            .map_err(|_| ChatError::SidecarUnavailable)?;
        if let Some((session, id)) = turn {
            if self
                .application
                .database
                .call(move |r| r.credit_target(session, id))
                .await?
                != binding
            {
                return Err(ChatError::ConversationConflict);
            }
        }
        self.authorize(context, ChatAction::ReadSessions)?;
        Ok(value)
    }

    pub async fn turn_timing(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        turn_id: Uuid,
    ) -> Result<super::turn_timing_generated::TurnTimingView, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        let result = super::turn_timing::read(
            &self.application.database,
            self.application.host.as_deref(),
            session_id,
            turn_id,
        )
        .await;
        self.authorize(context_id, ChatAction::ReadSessions)?;
        result
    }
    pub(super) async fn user_message_contains_url(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        turn_id: Uuid,
        item_id: String,
        url: String,
    ) -> Result<bool, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        let contains = self
            .application
            .database
            .call(move |repo| repo.user_message_contains_url(session_id, turn_id, &item_id, &url))
            .await?;
        self.authorize(context_id, ChatAction::ReadSessions)?;
        Ok(contains)
    }

    pub async fn native_history(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        turn_ids: Vec<Uuid>,
    ) -> Result<super::native_conversation_generated::NativeConversationHistory, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        let result = self
            .application
            .native_history(session_id, turn_ids)
            .await?;
        self.authorize(context_id, ChatAction::ReadSessions)?;
        Ok(result)
    }
    pub fn new(
        application: ConversationApplication,
        authorization: ChatAuthorizationManager,
    ) -> Self {
        Self {
            application,
            authorization,
        }
    }

    fn authorize(&self, context_id: Uuid, action: ChatAction) -> Result<(), ChatError> {
        self.authorization
            .authorize(context_id, action, unix_seconds()?)
    }

    fn authorize_draft_target(
        &self,
        context_id: Uuid,
        draft_target: &DraftTarget,
    ) -> Result<(), ChatError> {
        self.authorize(
            context_id,
            match draft_target {
                DraftTarget::New => ChatAction::CreateSession,
                DraftTarget::Session(_) => ChatAction::SubmitTurn,
            },
        )
    }

    pub async fn create_local_session(
        &self,
        context_id: Uuid,
        project_id: Option<Uuid>,
        input: String,
        operation_id: Uuid,
    ) -> Result<PendingConversation, ChatError> {
        self.authorize(context_id, ChatAction::UseProject)?;
        self.authorize(context_id, ChatAction::CreateSession)?;
        let authorization_revision = self
            .authorization
            .authorization_revision(context_id, ChatAction::CreateSession, unix_seconds()?)
            .map_err(|_| ChatError::ScopeDenied)?;
        self.application
            .create_local_session(project_id, input, operation_id, authorization_revision)
            .await
    }

    pub async fn create_local_session_multimodal(
        &self,
        context_id: Uuid,
        project_id: Option<Uuid>,
        blocks: Vec<DraftContentBlock>,
        operation_id: Uuid,
    ) -> Result<PendingConversation, ChatError> {
        self.authorize(context_id, ChatAction::UseProject)?;
        self.authorize(context_id, ChatAction::CreateSession)?;
        let authorization_revision = self
            .authorization
            .authorization_revision(context_id, ChatAction::CreateSession, unix_seconds()?)
            .map_err(|_| ChatError::ScopeDenied)?;
        self.application
            .create_local_session_multimodal(
                project_id,
                blocks,
                operation_id,
                authorization_revision,
            )
            .await
    }

    pub async fn enqueue_turn(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        input: String,
        operation_id: Uuid,
    ) -> Result<Uuid, ChatError> {
        self.authorize(context_id, ChatAction::SubmitTurn)?;
        self.application
            .enqueue_turn(session_id, input, operation_id)
            .await
    }

    pub async fn enqueue_turn_multimodal(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        blocks: Vec<DraftContentBlock>,
        operation_id: Uuid,
    ) -> Result<Uuid, ChatError> {
        self.authorize(context_id, ChatAction::SubmitTurn)?;
        self.application
            .enqueue_turn_multimodal(session_id, blocks, operation_id)
            .await
    }

    pub async fn load_message_content_blocks(
        &self,
        context_id: Uuid,
        message_ids: Vec<Uuid>,
        include_user_message_skills: bool,
    ) -> Result<Vec<(Uuid, Vec<MessageContentBlockProjection>)>, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        let blocks = self
            .application
            .load_message_content_blocks(message_ids, include_user_message_skills)
            .await?;
        self.authorize(context_id, ChatAction::ReadSessions)?;
        Ok(blocks)
    }

    pub async fn load_artifacts_for_turns(
        &self,
        context_id: Uuid,
        turn_ids: Vec<Uuid>,
    ) -> Result<Vec<ArtifactProjection>, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        self.application.load_artifacts_for_turns(turn_ids).await
    }

    pub async fn store_attachments(
        &self,
        context_id: Uuid,
        attachments: Vec<PreparedAttachment>,
        remaining_capacity: usize,
        draft_target: DraftTarget,
    ) -> Result<Vec<AttachmentSummary>, ChatError> {
        self.authorize_draft_target(context_id, &draft_target)?;
        self.application
            .store_attachments(attachments, remaining_capacity, draft_target)
            .await
    }

    pub async fn list_ready_attachments(
        &self,
        context_id: Uuid,
        draft_target: DraftTarget,
    ) -> Result<Vec<AttachmentSummary>, ChatError> {
        self.authorize_draft_target(context_id, &draft_target)?;
        self.application.list_ready_attachments(draft_target).await
    }

    pub async fn remove_ready_attachment(
        &self,
        context_id: Uuid,
        attachment_id: Uuid,
        draft_target: DraftTarget,
    ) -> Result<(), ChatError> {
        self.authorize_draft_target(context_id, &draft_target)?;
        self.application
            .remove_ready_attachment(attachment_id, draft_target)
            .await
    }

    pub async fn list_sessions(
        &self,
        context_id: Uuid,
        cursor: Option<SessionPageCursor>,
        limit: Option<usize>,
    ) -> Result<SessionPage, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        self.application.list_sessions(cursor, limit).await
    }

    pub async fn session_purpose(
        &self,
        context_id: Uuid,
        session_id: Uuid,
    ) -> Result<super::session_purpose_generated::SessionPurposeView, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        let result = self
            .application
            .database
            .call(move |r| r.session_purpose(session_id))
            .await;
        self.authorize(context_id, ChatAction::ReadSessions)?;
        result
    }

    pub async fn resync_session(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        before_ordinal: Option<u64>,
        limit: Option<usize>,
    ) -> Result<ConversationResyncProjection, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        self.application
            .resync_session(session_id, before_ordinal, limit)
            .await
    }

    pub async fn load_history(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        before_ordinal: Option<u64>,
        limit: Option<usize>,
    ) -> Result<HistoryPage, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        self.application
            .load_history(session_id, before_ordinal, limit)
            .await
    }

    pub async fn load_feat134_history_projection(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        turn_ids: Vec<Uuid>,
    ) -> Result<Feat134HistoryProjection, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        self.application
            .load_feat134_history_projection(session_id, turn_ids)
            .await
    }

    pub async fn load_feat136_history_projection(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        turn_ids: Vec<Uuid>,
    ) -> Result<Feat134HistoryProjection, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        self.application
            .load_feat136_history_projection(session_id, turn_ids)
            .await
    }

    pub async fn load_feat134_history_snapshot(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        before_ordinal: Option<u64>,
        options: HistoryReadOptions,
    ) -> Result<Feat134HistorySnapshot, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        let snapshot = self
            .application
            .load_feat134_history_snapshot(session_id, before_ordinal, options)
            .await?;
        self.authorize(context_id, ChatAction::ReadSessions)?;
        Ok(snapshot)
    }

    pub async fn load_feat136_history_snapshot(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        before_ordinal: Option<u64>,
        options: HistoryReadOptions,
    ) -> Result<Feat134HistorySnapshot, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        let snapshot = self
            .application
            .load_feat136_history_snapshot(session_id, before_ordinal, options)
            .await?;
        self.authorize(context_id, ChatAction::ReadSessions)?;
        Ok(snapshot)
    }

    pub async fn load_feat137_history_snapshot(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        before_ordinal: Option<u64>,
        options: HistoryReadOptions,
    ) -> Result<Feat134HistorySnapshot, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        let snapshot = self
            .application
            .load_feat137_history_snapshot(session_id, before_ordinal, options)
            .await?;
        self.authorize(context_id, ChatAction::ReadSessions)?;
        Ok(snapshot)
    }

    pub async fn pending_approvals_v6(
        &self,
        context_id: Uuid,
        session_id: Uuid,
    ) -> Result<PendingApprovalSnapshot, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        self.application.pending_approvals_v6(session_id).await
    }

    pub async fn pending_approvals_for_subscription_v6(
        &self,
        context_id: Uuid,
        session_id: Uuid,
    ) -> Result<PendingApprovalSnapshot, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        self.application
            .pending_approvals_for_subscription_v6(session_id)
            .await
    }

    pub async fn decide_approval_v6(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        desktop_turn_id: Uuid,
        item_id: &str,
        approval_request_id: Uuid,
        decision: HostApprovalDecision,
    ) -> Result<ApprovalDecisionResult, ApprovalDecisionFailure> {
        self.authorize(context_id, ChatAction::SubmitTurn)
            .map_err(|_| ApprovalDecisionFailure::unavailable())?;
        self.application
            .decide_approval_v6(
                session_id,
                desktop_turn_id,
                item_id,
                approval_request_id,
                decision,
            )
            .await
    }

    pub async fn load_reasoning(
        &self,
        context_id: Uuid,
        turn_id: Uuid,
    ) -> Result<Vec<ReasoningItem>, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        self.application.load_reasoning(turn_id).await
    }

    pub async fn rename_session(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        title: String,
    ) -> Result<(), ChatError> {
        self.authorize(context_id, ChatAction::RenameSession)?;
        self.application.rename_session(session_id, title).await
    }

    pub async fn set_session_pinned(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        pinned: bool,
    ) -> Result<(), ChatError> {
        self.authorize(context_id, ChatAction::PinSession)?;
        self.application
            .set_session_pinned(session_id, pinned)
            .await
    }

    pub async fn interrupt_turn(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        operation_id: Uuid,
    ) -> Result<Uuid, ChatError> {
        self.authorize(context_id, ChatAction::InterruptTurn)?;
        self.application
            .interrupt_turn(session_id, operation_id)
            .await
    }

    pub async fn begin_session_deletion(
        &self,
        context_id: Uuid,
        session_id: Uuid,
        operation_id: Uuid,
    ) -> Result<DeletionStatus, ChatError> {
        self.authorize(context_id, ChatAction::DeleteSession)?;
        self.application
            .begin_session_deletion(session_id, operation_id)
            .await
    }

    pub async fn deletion_status(
        &self,
        context_id: Uuid,
        operation_id: Uuid,
    ) -> Result<Option<DeletionStatus>, ChatError> {
        self.authorize(context_id, ChatAction::ReadCleanup)?;
        self.application.deletion_status(operation_id).await
    }

    pub async fn deletion_status_for_session(
        &self,
        context_id: Uuid,
        session_id: Uuid,
    ) -> Result<Option<DeletionStatus>, ChatError> {
        self.authorize(context_id, ChatAction::ReadCleanup)?;
        self.application
            .deletion_status_for_session(session_id)
            .await
    }

    pub async fn public_task_control_plane_status(
        &self,
        context_id: Uuid,
        session_id: Uuid,
    ) -> Result<PublicTaskControlPlaneStatus, ChatError> {
        self.authorize(context_id, ChatAction::ReadSessions)?;
        self.application
            .public_task_control_plane_status(session_id)
            .await
    }

    pub async fn list_projects(&self, context_id: Uuid) -> Result<Vec<ProjectSummary>, ChatError> {
        self.authorize(context_id, ChatAction::ReadProjects)?;
        self.application.list_projects().await
    }

    pub async fn set_project_pinned(
        &self,
        context_id: Uuid,
        project_id: Uuid,
        pinned: bool,
    ) -> Result<(), ChatError> {
        self.authorize(context_id, ChatAction::PinProject)?;
        self.application
            .set_project_pinned(project_id, pinned)
            .await
    }

    pub async fn remove_project(
        &self,
        context_id: Uuid,
        project_id: Uuid,
    ) -> Result<(), ChatError> {
        self.authorize(context_id, ChatAction::RemoveProject)?;
        self.application.remove_project(project_id).await
    }
}

impl Debug for ConversationApplication {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConversationApplication")
            .field("database", &"[SQLCIPHER_WORKER]")
            .field("host_configured", &self.host.is_some())
            .field("public_tasks_configured", &self.public_tasks.is_some())
            .field("artifacts_v3_enabled", &self.artifact_transfers.is_some())
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DispatchOutcome {
    Idle,
    SessionBound {
        session_id: Uuid,
    },
    TurnAccepted {
        session_id: Uuid,
    },
    TurnSubmissionFailed {
        operation_id: Uuid,
        session_id: Uuid,
        turn_id: Uuid,
    },
    TurnSubmissionUncertain {
        operation_id: Uuid,
        session_id: Uuid,
        turn_id: Uuid,
    },
    InterruptAccepted {
        session_id: Uuid,
    },
    RetryScheduled {
        operation_id: Uuid,
    },
    FailedSafely {
        operation_id: Uuid,
    },
    ControlPlaneChanged(PublicTaskControlPlaneStatus),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoordinatorOutcome {
    Idle,
    Dispatched(DispatchOutcome),
    StreamRecovered { session_id: Uuid },
    CleanupRetryScheduled { operation_id: Uuid },
    CleanupComplete(DeletionStatus),
    CleanupHistoryRemoved(DeletionStatus),
}

pub struct ConversationCoordinator {
    lifecycle: super::lifecycle::Lifecycle,
    stop: watch::Sender<bool>,
    stopping: Arc<std::sync::atomic::AtomicBool>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Debug for ConversationCoordinator {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConversationCoordinator")
            .field("running", &!self.is_finished())
            .finish()
    }
}

impl ConversationCoordinator {
    pub fn is_finished(&self) -> bool {
        self.task
            .as_ref()
            .is_none_or(tokio::task::JoinHandle::is_finished)
    }

    pub fn start(
        application: ConversationApplication,
        idle_poll_interval: Duration,
    ) -> Result<Self, ChatError> {
        Self::start_with_projection_sink(
            application,
            idle_poll_interval,
            Arc::new(NoopProjectionSink),
        )
    }

    pub fn start_with_projection_sink(
        application: ConversationApplication,
        idle_poll_interval: Duration,
        projection_sink: Arc<dyn TurnProjectionSink>,
    ) -> Result<Self, ChatError> {
        if !(Duration::from_millis(10)..=Duration::from_secs(60)).contains(&idle_poll_interval) {
            return Err(ChatError::InvalidInput);
        }
        let (stop, mut stop_receiver) = watch::channel(false);
        let stopping = application.coordinator_stopping.clone();
        let lifecycle = application.lifecycle.clone();
        let task = tokio::spawn(async move {
            // Clock reads run beside delivery, under this same stop owner. They
            // cannot delay processing a terminal event or releasing a reservation.
            let timing_task = match (&application.host, &application.schedule_authority) {
                (Some(host), Some(auth)) => Some(tokio::spawn(
                    super::schedules::timing_runtime::run_collector(
                        application.database.clone(),
                        host.clone(),
                        auth.clone(),
                        application.lifecycle.clone(),
                        stop_receiver.clone(),
                    ),
                )),
                _ => None,
            };
            loop {
                if application.stopping() {
                    break;
                }
                let outcome = application
                    .run_background_once_with_projection_sink(projection_sink.as_ref())
                    .await;
                if let Ok(value) = &outcome {
                    let _ = projection_sink.publish_coordinator(value);
                }
                let should_wait = matches!(
                    &outcome,
                    Ok(CoordinatorOutcome::Idle | CoordinatorOutcome::CleanupRetryScheduled { .. })
                        | Err(_)
                );
                if should_wait {
                    tokio::select! {
                        _ = tokio::time::sleep(idle_poll_interval.min(Duration::from_secs(1))) => {}
                        _ = application.database.schedule_changed.notified() => {}
                        changed = stop_receiver.changed() => {
                            if changed.is_err() || *stop_receiver.borrow() {
                                break;
                            }
                        }
                    }
                }
            }
            if let Some(task) = timing_task {
                let _ = task.await;
            }
        });
        Ok(Self {
            lifecycle,
            stop,
            stopping,
            task: Some(task),
        })
    }

    pub fn request_stop(&self) {
        if !self
            .stopping
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            self.lifecycle
                .transition(super::lifecycle::Phase::Recovering);
        }
        let _ = self.stop.send(true);
    }
    pub async fn wait_stopped(&mut self) -> Result<(), ChatError> {
        self.request_stop();
        let result = match self.task.as_mut() {
            Some(task) => task.await.map_err(|_| ChatError::OrchestrationUnavailable),
            None => Ok(()),
        };
        // Cancellation before completion leaves the handle above in place. A
        // completed JoinError must be consumed too, never polled a second time.
        self.task.take();
        result
    }
    pub async fn stop(mut self) -> Result<(), ChatError> {
        self.wait_stopped().await
    }
}
impl Drop for ConversationCoordinator {
    fn drop(&mut self) {
        self.request_stop();
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ConversationResyncProjection {
    pub session: SessionSummary,
    pub history: HistoryPage,
}

impl Debug for ConversationResyncProjection {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConversationResyncProjection")
            .field("session", &self.session)
            .field("history_turn_count", &self.history.turns.len())
            .field(
                "has_more_history",
                &self.history.next_before_ordinal.is_some(),
            )
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct LiveReasoningProjection {
    pub item_id: String,
    pub status: Option<ReasoningStatus>,
    pub parts: Vec<ReasoningPart>,
}

impl Debug for LiveReasoningProjection {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveReasoningProjection")
            .field("item_id", &self.item_id)
            .field("status", &self.status)
            .field("part_count", &self.parts.len())
            .field(
                "utf8_bytes",
                &self.parts.iter().map(|part| part.text.len()).sum::<usize>(),
            )
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct LiveTurnProjection {
    pub session_id: Uuid,
    pub turn_id: Uuid,
    pub assistant_text: String,
    pub reasoning: Vec<LiveReasoningProjection>,
    pub terminal: bool,
    pub terminal_status: Option<String>,
}

impl Debug for LiveTurnProjection {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveTurnProjection")
            .field("session_id", &self.session_id)
            .field("turn_id", &self.turn_id)
            .field("assistant_utf8_bytes", &self.assistant_text.len())
            .field("reasoning_item_count", &self.reasoning.len())
            .field("terminal", &self.terminal)
            .field("terminal_status", &self.terminal_status)
            .finish()
    }
}

pub trait TurnProjectionSink: Send + Sync {
    fn scheduled_run_created(&self) {}

    fn publish_native(
        &self,
        _view: super::native_conversation_generated::NativeConversationView,
    ) -> Result<(), ChatError> {
        Ok(())
    }
    fn publish_with_previews(
        &self,
        view: super::native_conversation_generated::NativeConversationView,
        _previews: &[super::native_conversation_generated::NativeTextPreview],
    ) -> Result<(), ChatError> {
        self.publish_native(view)
    }

    fn publish(&self, projection: LiveTurnProjection) -> Result<(), ChatError>;

    fn publish_feat137(
        &self,
        _projection: Feat134Projection,
        _approval: Option<ApprovalProjection>,
    ) -> Result<(), ChatError> {
        Ok(())
    }

    fn publish_coordinator(&self, _outcome: &CoordinatorOutcome) -> Result<(), ChatError> {
        Ok(())
    }

    fn publish_artifact_changed(
        &self,
        _session_id: Uuid,
        _turn_id: Uuid,
        _event_id: Uuid,
    ) -> Result<(), ChatError> {
        Ok(())
    }

    fn publish_artifact_resync_required(
        &self,
        _session_id: Uuid,
        _turn_id: Uuid,
        _reason: ArtifactResyncReason,
    ) -> Result<(), ChatError> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactResyncReason {
    SequenceGap,
    ProtocolError,
}

struct NoopProjectionSink;

impl TurnProjectionSink for NoopProjectionSink {
    fn publish(&self, _projection: LiveTurnProjection) -> Result<(), ChatError> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingApprovalProjectionMode {
    Strict,
    SubscriptionHandshake,
}

fn project_pending_approval_snapshot(
    snapshot: HostPendingApprovalSnapshot,
    expected_agent_session_id: Uuid,
    local: Option<(&ActiveTurnContext, &Feat134Hydration)>,
    mode: PendingApprovalProjectionMode,
) -> Result<PendingApprovalSnapshot, ChatError> {
    let Some((context, hydration)) = local else {
        if snapshot
            .pending
            .iter()
            .any(|approval| approval.agent_session_id != expected_agent_session_id)
        {
            return Err(ChatError::OrchestrationUnavailable);
        }
        if snapshot.pending.is_empty()
            || mode == PendingApprovalProjectionMode::SubscriptionHandshake
        {
            return Ok(PendingApprovalSnapshot {
                stream_id: snapshot.stream_id,
                snapshot_at: snapshot.snapshot_at,
                pending: Vec::new(),
            });
        }
        return Err(ChatError::OrchestrationUnavailable);
    };
    if context.agent_session_id != expected_agent_session_id
        || context
            .cursor
            .as_ref()
            .is_some_and(|cursor| cursor.stream_id != snapshot.stream_id)
        || snapshot.pending.iter().any(|approval| {
            approval.task_id != context.task_id
                || approval.agent_session_id != context.agent_session_id
                || approval.codex_thread_id != context.codex_thread_id
                || approval.turn_id != context.runtime_turn_id
        })
    {
        return Err(ChatError::OrchestrationUnavailable);
    }

    let local_command_hydration_missing = snapshot.pending.iter().any(|approval| {
        !hydration.items.iter().any(|item| {
            item.item_id == approval.item_id
                && item.item_type == "command"
                && matches!(
                    item.execution.as_ref(),
                    Some(ExecutionProjection::Command(_))
                )
        })
    });
    if local_command_hydration_missing {
        if mode == PendingApprovalProjectionMode::SubscriptionHandshake {
            // The Host snapshot is not action authority until its Command has
            // been durably projected. Keep the already-established local SSE
            // subscription and return an empty, fail-closed snapshot; the
            // persist-before-emit live projection will reconcile it.
            return Ok(PendingApprovalSnapshot {
                stream_id: snapshot.stream_id,
                snapshot_at: snapshot.snapshot_at,
                pending: Vec::new(),
            });
        }
        return Err(ChatError::OrchestrationUnavailable);
    }

    Ok(PendingApprovalSnapshot {
        stream_id: snapshot.stream_id,
        snapshot_at: snapshot.snapshot_at,
        pending: snapshot
            .pending
            .into_iter()
            .map(|approval| PendingApproval {
                approval_request_id: approval.approval_request_id,
                turn_id: context.turn_id,
                item_id: approval.item_id,
                requested_at: approval.requested_at,
                expires_at: approval.expires_at,
            })
            .collect(),
    })
}

impl ConversationApplication {
    pub(crate) fn with_history_host(mut self, host: Option<Arc<HostBridge>>) -> Self {
        self.host = host;
        self
    }
    pub async fn native_history(
        &self,
        session_id: Uuid,
        turn_ids: Vec<Uuid>,
    ) -> Result<super::native_conversation_generated::NativeConversationHistory, ChatError> {
        if turn_ids.len() > 50 {
            return Err(ChatError::InvalidInput);
        }
        let binding = self.database.native_thread_binding(session_id).await?;
        let snapshot = match (&self.host, binding) {
            (Some(host), Some(id)) => host.read_native_thread(id).await.ok().map(Arc::new),
            _ => None,
        };
        let submissions = self
            .database
            .local_submissions(session_id, turn_ids.clone())
            .await?;
        let mut views = Vec::new();
        let mut bytes = 0_usize;
        let mut remaining_turn_ids = Vec::new();
        let mut record_diagnostics = Vec::new();
        for (index, id) in turn_ids.iter().enumerate() {
            let candidates = self
                .database
                .native_recovery_records(session_id, vec![*id], snapshot.clone(), false)
                .await?;
            let size = serde_json::to_vec(&candidates)
                .map_err(|_| ChatError::DatabaseUnavailable)?
                .len();
            if bytes.saturating_add(size) > 7 * 1024 * 1024 {
                remaining_turn_ids = turn_ids[index..].iter().map(Uuid::to_string).collect();
                break;
            }
            bytes += size;
            views.extend(candidates.views);
            record_diagnostics.extend(candidates.record_diagnostics);
        }
        Ok(
            super::native_conversation_generated::NativeConversationHistory {
                record_diagnostics: Some(record_diagnostics),
                submissions,
                views,
                remaining_turn_ids,
                history_availability: if snapshot.is_some() {
                    "partial"
                } else {
                    "unavailable"
                }
                .into(),
            },
        )
    }

    pub fn new(
        database: DatabaseWorker,
        host: Arc<HostBridge>,
        public_tasks: Arc<dyn PublicTaskControlPlane>,
    ) -> Self {
        Self {
            database,
            host: Some(host),
            public_tasks: Some(public_tasks),
            artifact_transfers: None,

            feat137_streaming_enabled: false,
            lifecycle: super::lifecycle::Lifecycle::default(),
            schedule_authority: None,
            market_authority: None,
            coordinator_stopping: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            recovery_poll: Arc::new(std::sync::Mutex::new(None)),
            schedule_poll: Arc::new(std::sync::Mutex::new(None)),
        }
    }

    pub fn new_with_artifacts_v3(
        database: DatabaseWorker,
        host: Arc<HostBridge>,
        public_tasks: Arc<dyn PublicTaskControlPlane>,
    ) -> Self {
        Self {
            artifact_transfers: Some(ArtifactTransferService::new(host.clone(), database.clone())),

            feat137_streaming_enabled: false,
            lifecycle: super::lifecycle::Lifecycle::default(),
            schedule_authority: None,
            market_authority: None,
            coordinator_stopping: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            recovery_poll: Arc::new(std::sync::Mutex::new(None)),
            schedule_poll: Arc::new(std::sync::Mutex::new(None)),
            database,
            host: Some(host),
            public_tasks: Some(public_tasks),
        }
    }

    pub fn new_with_artifacts_v4(
        database: DatabaseWorker,
        host: Arc<HostBridge>,
        public_tasks: Arc<dyn PublicTaskControlPlane>,
    ) -> Self {
        Self {
            artifact_transfers: Some(ArtifactTransferService::new(host.clone(), database.clone())),
            database,
            host: Some(host),
            public_tasks: Some(public_tasks),

            feat137_streaming_enabled: false,
            lifecycle: super::lifecycle::Lifecycle::default(),
            schedule_authority: None,
            market_authority: None,
            coordinator_stopping: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            recovery_poll: Arc::new(std::sync::Mutex::new(None)),
            schedule_poll: Arc::new(std::sync::Mutex::new(None)),
        }
    }

    pub fn new_with_artifacts_v5(
        database: DatabaseWorker,
        host: Arc<HostBridge>,
        public_tasks: Arc<dyn PublicTaskControlPlane>,
    ) -> Self {
        Self {
            artifact_transfers: Some(ArtifactTransferService::new(host.clone(), database.clone())),
            database,
            host: Some(host),
            public_tasks: Some(public_tasks),

            feat137_streaming_enabled: false,
            lifecycle: super::lifecycle::Lifecycle::default(),
            schedule_authority: None,
            market_authority: None,
            coordinator_stopping: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            recovery_poll: Arc::new(std::sync::Mutex::new(None)),
            schedule_poll: Arc::new(std::sync::Mutex::new(None)),
        }
    }

    pub fn new_with_artifacts_v6(
        database: DatabaseWorker,
        host: Arc<HostBridge>,
        public_tasks: Arc<dyn PublicTaskControlPlane>,
    ) -> Self {
        Self {
            artifact_transfers: Some(ArtifactTransferService::new(host.clone(), database.clone())),
            database,
            host: Some(host),
            public_tasks: Some(public_tasks),

            feat137_streaming_enabled: true,
            lifecycle: super::lifecycle::Lifecycle::default(),
            schedule_authority: None,
            market_authority: None,
            coordinator_stopping: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            recovery_poll: Arc::new(std::sync::Mutex::new(None)),
            schedule_poll: Arc::new(std::sync::Mutex::new(None)),
        }
    }

    pub fn new_offline(database: DatabaseWorker) -> Self {
        Self {
            database,
            host: None,
            public_tasks: None,
            artifact_transfers: None,

            feat137_streaming_enabled: false,
            lifecycle: super::lifecycle::Lifecycle::default(),
            schedule_authority: None,
            market_authority: None,
            coordinator_stopping: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            recovery_poll: Arc::new(std::sync::Mutex::new(None)),
            schedule_poll: Arc::new(std::sync::Mutex::new(None)),
        }
    }

    pub(crate) fn require_coordinator_admission(&self) -> Result<(), ChatError> {
        if matches!(
            self.lifecycle.phase(),
            super::lifecycle::Phase::Stopping
                | super::lifecycle::Phase::StopPending
                | super::lifecycle::Phase::Stopped
        ) {
            Err(ChatError::CleanupIncomplete)
        } else {
            Ok(())
        }
    }
    pub(crate) fn with_market_authority(
        mut self,
        authority: Option<ChatAuthorizationManager>,
    ) -> Self {
        self.market_authority = authority;
        self
    }

    pub(crate) fn with_native_lifecycle(
        mut self,
        lifecycle: super::lifecycle::Lifecycle,
        authority: Option<crate::native_auth::NativeAuthRuntime>,
    ) -> Self {
        self.lifecycle = lifecycle;
        self.schedule_authority = authority;
        self
    }
    fn stopping(&self) -> bool {
        self.coordinator_stopping
            .load(std::sync::atomic::Ordering::SeqCst)
    }
    pub(crate) fn feat137_streaming_enabled(&self) -> bool {
        self.feat137_streaming_enabled
    }

    fn host(&self) -> Result<&HostBridge, ChatError> {
        self.host.as_deref().ok_or(ChatError::SidecarUnavailable)
    }

    pub async fn permission_state(
        &self,
        session_id: Option<Uuid>,
    ) -> Result<super::runtime_permissions::PermissionState, ChatError> {
        self.database.permission_state(session_id).await
    }

    pub async fn set_permission_mode(
        &self,
        session_id: Option<Uuid>,
        mode: super::runtime_permissions::PermissionMode,
        confirm_full: bool,
    ) -> Result<super::runtime_permissions::PermissionState, ChatError> {
        if let Some(id) = session_id {
            let state = self.database.permission_state(Some(id)).await?;
            if state.busy {
                return Err(ChatError::ConversationConflict);
            }
            let snapshot = self.runtime_approvals(id).await?;
            if snapshot.requests.iter().any(|r| r.status == "pending") {
                return Err(ChatError::ConversationConflict);
            }
        }
        // Validate confirmation before touching native availability. The database
        // remains the existing FEAT-152 authority for the selected UI mode.
        if mode == super::runtime_permissions::PermissionMode::Full
            && !confirm_full
            && !self
                .database
                .permission_state(session_id)
                .await?
                .full_access_confirmed
        {
            return Err(ChatError::ScopeDenied);
        }
        self.database
            .set_permission_mode(session_id, mode, confirm_full)
            .await
    }

    pub async fn runtime_approvals(
        &self,
        session_id: Uuid,
    ) -> Result<super::runtime_permissions::RuntimeApprovalSnapshot, ChatError> {
        self.runtime_approval_snapshot(session_id, false).await
    }

    pub async fn runtime_approval_snapshot(
        &self,
        session_id: Uuid,
        include_choices: bool,
    ) -> Result<super::runtime_permissions::RuntimeApprovalSnapshot, ChatError> {
        let Some(id) = self
            .database
            .runtime_approval_session_id(session_id)
            .await?
        else {
            // A newly queued task has no Runtime yet and cannot have a
            // Runtime approval. Ownership was checked by the DB query.
            return Ok(super::runtime_permissions::RuntimeApprovalSnapshot::default());
        };
        self.host()?
            .runtime_approval_snapshot(id, include_choices)
            .await
            .map_err(map_host_error)
    }

    pub async fn decide_runtime_approval(
        &self,
        session_id: Uuid,
        approval_id: Uuid,
        decision: &str,
    ) -> Result<super::runtime_permissions::RuntimeApproval, ChatError> {
        let id = self
            .database
            .agent_session_id_for_session(session_id)
            .await?;
        self.host()?
            .decide_runtime_approval(id, approval_id, decision)
            .await
            .map_err(map_host_error)
    }

    fn public_tasks(&self) -> Result<&dyn PublicTaskControlPlane, ChatError> {
        self.public_tasks
            .as_deref()
            .ok_or(ChatError::OrchestrationUnavailable)
    }

    pub async fn create_local_session(
        &self,
        project_id: Option<Uuid>,
        input: String,
        create_operation_id: Uuid,
        authorization_revision: u64,
    ) -> Result<PendingConversation, ChatError> {
        if crate::native_auth::personal::requested() {
            return Err(ChatError::ScopeDenied);
        }
        let project_id = match project_id {
            Some(project_id) => project_id,
            None => {
                self.database
                    .call(move |repository| {
                        repository.ensure_projectless_workspace(create_operation_id)
                    })
                    .await?
            }
        };
        self.database
            .create_session_and_enqueue_with_authority(
                project_id,
                input,
                create_operation_id,
                authorization_revision,
            )
            .await
    }

    pub async fn create_local_session_multimodal(
        &self,
        project_id: Option<Uuid>,
        blocks: Vec<DraftContentBlock>,
        operation_id: Uuid,
        authorization_revision: u64,
    ) -> Result<PendingConversation, ChatError> {
        if crate::native_auth::personal::requested() {
            return Err(ChatError::ScopeDenied);
        }
        let project_id = match project_id {
            Some(project_id) => project_id,
            None => {
                self.database
                    .call(move |repository| repository.ensure_projectless_workspace(operation_id))
                    .await?
            }
        };
        self.database
            .create_session_and_enqueue_multimodal(
                project_id,
                blocks,
                operation_id,
                authorization_revision,
            )
            .await
    }

    pub async fn enqueue_turn(
        &self,
        session_id: Uuid,
        input: String,
        operation_id: Uuid,
    ) -> Result<Uuid, ChatError> {
        if crate::native_auth::personal::requested() {
            return Err(ChatError::ScopeDenied);
        }
        self.database
            .enqueue_turn(session_id, input, operation_id)
            .await
    }

    pub async fn enqueue_turn_multimodal(
        &self,
        session_id: Uuid,
        blocks: Vec<DraftContentBlock>,
        operation_id: Uuid,
    ) -> Result<Uuid, ChatError> {
        if crate::native_auth::personal::requested() {
            return Err(ChatError::ScopeDenied);
        }
        self.database
            .enqueue_turn_multimodal(session_id, blocks, operation_id)
            .await
    }

    pub async fn load_message_content_blocks(
        &self,
        message_ids: Vec<Uuid>,
        include_user_message_skills: bool,
    ) -> Result<Vec<(Uuid, Vec<MessageContentBlockProjection>)>, ChatError> {
        self.database
            .load_message_content_blocks(message_ids, include_user_message_skills)
            .await
    }

    pub async fn load_artifacts_for_turns(
        &self,
        turn_ids: Vec<Uuid>,
    ) -> Result<Vec<ArtifactProjection>, ChatError> {
        self.database.load_artifacts_for_turns(turn_ids).await
    }

    pub(crate) async fn read_ready_image(
        &self,
        session_id: Uuid,
        turn_id: Uuid,
        artifact_id: Uuid,
        now: i64,
    ) -> Result<Result<ReadyImageContent, ReadyImageReadError>, ChatError> {
        self.database
            .read_ready_image(session_id, turn_id, artifact_id, now)
            .await
    }

    pub(crate) async fn read_ready_video(
        &self,
        session_id: Uuid,
        turn_id: Uuid,
        artifact_id: Uuid,
        now: i64,
    ) -> Result<Result<ReadyVideoContent, ReadyVideoReadError>, ChatError> {
        self.database
            .read_ready_video(session_id, turn_id, artifact_id, now)
            .await
    }

    pub(crate) async fn read_ready_file(
        &self,
        session_id: Uuid,
        turn_id: Uuid,
        artifact_id: Uuid,
        now: i64,
        max_bytes: usize,
    ) -> Result<Result<ReadyFileContent, ReadyFileReadError>, ChatError> {
        self.database
            .read_ready_file(session_id, turn_id, artifact_id, now, max_bytes)
            .await
    }

    pub(crate) async fn read_ready_report(
        &self,
        session_id: Uuid,
        turn_id: Uuid,
        artifact_id: Uuid,
        now: i64,
        max_bytes: usize,
    ) -> Result<Result<ReadyReportContent, ReadyReportReadError>, ChatError> {
        self.database
            .read_ready_report(session_id, turn_id, artifact_id, now, max_bytes)
            .await
    }

    pub(crate) async fn read_ready_video_range(
        &self,
        request: ReadyVideoRangeRequest,
    ) -> Result<Result<ReadyVideoRangeContent, ReadyVideoReadError>, ChatError> {
        self.database.read_ready_video_range(request).await
    }

    pub async fn store_attachments(
        &self,
        attachments: Vec<PreparedAttachment>,
        remaining_capacity: usize,
        draft_target: DraftTarget,
    ) -> Result<Vec<AttachmentSummary>, ChatError> {
        self.database
            .store_attachments(attachments, remaining_capacity, draft_target)
            .await
    }

    pub async fn list_ready_attachments(
        &self,
        draft_target: DraftTarget,
    ) -> Result<Vec<AttachmentSummary>, ChatError> {
        self.database.list_ready_attachments(draft_target).await
    }

    pub(super) async fn draft_attachment_presentation(
        &self,
        id: Uuid,
        target: DraftTarget,
    ) -> Result<(String, Option<Vec<u8>>), ChatError> {
        self.database
            .call(move |repo| repo.draft_attachment_presentation(id, target))
            .await
    }

    pub(super) async fn bound_document_preview(
        &self,
        session: Uuid,
        message: Option<Uuid>,
        attachment: Uuid,
    ) -> Result<Result<super::document_preview_native::StoredDocument, ReadyFileReadError>, ChatError>
    {
        self.database
            .call(move |repo| repo.bound_document_preview(session, message, attachment))
            .await
    }

    pub(super) async fn bound_image_presentation(
        &self,
        session: Uuid,
        attachment: Uuid,
    ) -> Result<Result<super::document_preview_native::StoredDocument, ReadyFileReadError>, ChatError>
    {
        self.database
            .call(move |repo| repo.bound_image_presentation(session, attachment))
            .await
    }

    pub(super) async fn bound_image_presentation_current(
        &self,
        session: Uuid,
        attachment: Uuid,
        revision: String,
        now: i64,
    ) -> Result<bool, ChatError> {
        self.database
            .call(move |repo| {
                repo.bound_image_presentation_current(session, attachment, revision, now)
            })
            .await
    }

    pub(super) async fn document_preview_current(
        &self,
        source: super::document_preview_native::DocumentSource,
        revision: String,
        now: i64,
    ) -> Result<bool, ChatError> {
        self.database
            .call(move |repo| repo.document_preview_current(source, revision, now))
            .await
    }

    pub async fn remove_ready_attachment(
        &self,
        attachment_id: Uuid,
        draft_target: DraftTarget,
    ) -> Result<(), ChatError> {
        self.database
            .remove_ready_attachment(attachment_id, draft_target)
            .await
    }

    pub async fn list_sessions(
        &self,
        cursor: Option<SessionPageCursor>,
        limit: Option<usize>,
    ) -> Result<SessionPage, ChatError> {
        self.database.list_sessions(cursor, limit).await
    }

    pub async fn load_history(
        &self,
        session_id: Uuid,
        before_ordinal: Option<u64>,
        limit: Option<usize>,
    ) -> Result<HistoryPage, ChatError> {
        self.database
            .load_history(session_id, before_ordinal, limit)
            .await
    }

    pub async fn load_feat134_history_projection(
        &self,
        session_id: Uuid,
        turn_ids: Vec<Uuid>,
    ) -> Result<Feat134HistoryProjection, ChatError> {
        self.database
            .load_feat134_history_projection(session_id, turn_ids)
            .await
    }

    pub async fn load_feat136_history_projection(
        &self,
        session_id: Uuid,
        turn_ids: Vec<Uuid>,
    ) -> Result<Feat134HistoryProjection, ChatError> {
        self.database
            .load_feat136_history_projection(session_id, turn_ids)
            .await
    }

    pub async fn load_feat134_history_snapshot(
        &self,
        session_id: Uuid,
        before_ordinal: Option<u64>,
        options: HistoryReadOptions,
    ) -> Result<Feat134HistorySnapshot, ChatError> {
        self.database
            .load_feat134_history_snapshot(session_id, before_ordinal, options)
            .await
    }

    pub async fn load_feat136_history_snapshot(
        &self,
        session_id: Uuid,
        before_ordinal: Option<u64>,
        options: HistoryReadOptions,
    ) -> Result<Feat134HistorySnapshot, ChatError> {
        self.database
            .load_feat136_history_snapshot(session_id, before_ordinal, options)
            .await
    }

    pub async fn load_feat137_history_snapshot(
        &self,
        session_id: Uuid,
        before_ordinal: Option<u64>,
        options: HistoryReadOptions,
    ) -> Result<Feat134HistorySnapshot, ChatError> {
        self.database
            .load_feat137_history_snapshot(session_id, before_ordinal, options)
            .await
    }

    pub async fn pending_approvals_v6(
        &self,
        session_id: Uuid,
    ) -> Result<PendingApprovalSnapshot, ChatError> {
        self.pending_approvals_v6_with_mode(session_id, PendingApprovalProjectionMode::Strict)
            .await
    }

    pub async fn pending_approvals_for_subscription_v6(
        &self,
        session_id: Uuid,
    ) -> Result<PendingApprovalSnapshot, ChatError> {
        self.pending_approvals_v6_with_mode(
            session_id,
            PendingApprovalProjectionMode::SubscriptionHandshake,
        )
        .await
    }

    async fn pending_approvals_v6_with_mode(
        &self,
        session_id: Uuid,
        mode: PendingApprovalProjectionMode,
    ) -> Result<PendingApprovalSnapshot, ChatError> {
        let agent_session_id = self
            .database
            .agent_session_id_for_session(session_id)
            .await?;
        let snapshot = self
            .host()?
            .pending_approvals_v6(agent_session_id)
            .await
            .map_err(map_host_error)?;
        match self.database.active_turn_context(session_id).await {
            Ok(context) => {
                let hydration = self
                    .database
                    .load_feat137_hydration(context.turn_id)
                    .await?;
                project_pending_approval_snapshot(
                    snapshot,
                    agent_session_id,
                    Some((&context, &hydration)),
                    mode,
                )
            }
            Err(ChatError::NotFound) => {
                project_pending_approval_snapshot(snapshot, agent_session_id, None, mode)
            }
            Err(error) => Err(error),
        }
    }

    pub async fn decide_approval_v6(
        &self,
        session_id: Uuid,
        desktop_turn_id: Uuid,
        item_id: &str,
        approval_request_id: Uuid,
        decision: HostApprovalDecision,
    ) -> Result<ApprovalDecisionResult, ApprovalDecisionFailure> {
        if !self.feat137_streaming_enabled
            || session_id.is_nil()
            || desktop_turn_id.is_nil()
            || approval_request_id.is_nil()
            || item_id.is_empty()
            || item_id.chars().count() > 256
            || item_id.len() > 1024
            || item_id.contains(['\r', '\n', '\0'])
        {
            return Err(ApprovalDecisionFailure::stale());
        }
        let context = self
            .database
            .active_turn_context(session_id)
            .await
            .map_err(|error| match error {
                ChatError::NotFound => ApprovalDecisionFailure::not_found(),
                _ => ApprovalDecisionFailure::reconciliation_required(),
            })?;
        if context.session_id != session_id || context.turn_id != desktop_turn_id {
            return Err(ApprovalDecisionFailure::stale());
        }
        let hydration = self
            .database
            .load_feat137_hydration(desktop_turn_id)
            .await
            .map_err(|_| ApprovalDecisionFailure::reconciliation_required())?;
        if !hydration.items.iter().any(|item| {
            item.item_id == item_id
                && item.item_type == "command"
                && matches!(
                    item.execution.as_ref(),
                    Some(ExecutionProjection::Command(_))
                )
        }) {
            return Err(ApprovalDecisionFailure::stale());
        }
        let host = self
            .host()
            .map_err(|_| ApprovalDecisionFailure::unavailable())?;
        let snapshot = host
            .pending_approvals_v6(context.agent_session_id)
            .await
            .map_err(|error| ApprovalDecisionFailure::from_host(&error))?;
        let pending = require_pending_decision_authority(
            &snapshot,
            &ApprovalDecisionIdentity {
                desktop_session_id: session_id,
                desktop_turn_id,
                item_id,
                approval_request_id,
                task_id: context.task_id,
                agent_session_id: context.agent_session_id,
                codex_thread_id: context.codex_thread_id,
                runtime_turn_id: context.runtime_turn_id,
                persisted_stream_id: context.cursor.as_ref().map(|cursor| cursor.stream_id),
            },
        )?;
        let decision_id = Uuid::now_v7();
        let result = host
            .decide_approval_v6(
                context.agent_session_id,
                approval_request_id,
                decision_id,
                snapshot.stream_id,
                decision,
            )
            .await
            .map_err(|error| ApprovalDecisionFailure::from_host(&error))?;
        result.validate_window(&pending.requested_at, &pending.expires_at)?;
        Ok(result)
    }

    pub async fn load_reasoning(&self, turn_id: Uuid) -> Result<Vec<ReasoningItem>, ChatError> {
        self.database.load_reasoning(turn_id).await
    }

    pub async fn rename_session(&self, session_id: Uuid, title: String) -> Result<(), ChatError> {
        self.database.rename_session(session_id, title).await
    }

    pub async fn set_session_pinned(
        &self,
        session_id: Uuid,
        pinned: bool,
    ) -> Result<(), ChatError> {
        self.database
            .set_session_pinned(session_id, pinned, unix_seconds()?)
            .await
    }

    pub async fn set_project_pinned(
        &self,
        project_id: Uuid,
        pinned: bool,
    ) -> Result<(), ChatError> {
        self.database
            .set_project_pinned(project_id, pinned, unix_seconds()?)
            .await
    }

    pub async fn remove_project(&self, project_id: Uuid) -> Result<(), ChatError> {
        self.database.remove_project(project_id.to_string()).await
    }

    pub async fn list_projects(&self) -> Result<Vec<ProjectSummary>, ChatError> {
        self.database.list_projects().await
    }

    pub async fn interrupt_turn(
        &self,
        session_id: Uuid,
        operation_id: Uuid,
    ) -> Result<Uuid, ChatError> {
        self.database
            .enqueue_interrupt(session_id, operation_id)
            .await
    }

    pub async fn begin_session_deletion(
        &self,
        session_id: Uuid,
        operation_id: Uuid,
    ) -> Result<DeletionStatus, ChatError> {
        self.database
            .begin_session_deletion(session_id, operation_id, unix_seconds()?)
            .await
    }

    pub async fn deletion_status(
        &self,
        operation_id: Uuid,
    ) -> Result<Option<DeletionStatus>, ChatError> {
        self.database.deletion_status(operation_id).await
    }

    pub async fn deletion_status_for_session(
        &self,
        session_id: Uuid,
    ) -> Result<Option<DeletionStatus>, ChatError> {
        self.database.deletion_status_for_session(session_id).await
    }

    pub async fn recovery_snapshot(&self) -> Result<RecoverySnapshot, ChatError> {
        self.database.recovery_snapshot().await
    }

    pub async fn public_task_control_plane_status(
        &self,
        session_id: Uuid,
    ) -> Result<PublicTaskControlPlaneStatus, ChatError> {
        self.database
            .public_task_control_plane_status(session_id)
            .await
    }

    pub async fn resume_blocked_public_tasks(
        &self,
        authorization_revision: u64,
    ) -> Result<usize, ChatError> {
        self.database
            .resume_blocked_public_tasks(authorization_revision, unix_seconds()?)
            .await
    }

    pub async fn resync_session(
        &self,
        session_id: Uuid,
        before_ordinal: Option<u64>,
        limit: Option<usize>,
    ) -> Result<ConversationResyncProjection, ChatError> {
        let session = self.database.session_summary(session_id).await?;
        let history = self
            .database
            .load_history(session_id, before_ordinal, limit)
            .await?;
        Ok(ConversationResyncProjection { session, history })
    }

    pub async fn apply_model_title(
        &self,
        session_id: Uuid,
        operation_id: Uuid,
        title: String,
    ) -> Result<bool, ChatError> {
        self.database
            .apply_model_title(session_id, operation_id, title)
            .await
    }

    pub async fn dispatch_next(&self) -> Result<DispatchOutcome, ChatError> {
        if self.stopping() {
            return Ok(DispatchOutcome::Idle);
        }
        let Ok(epoch) = self.lifecycle.permit() else {
            return Ok(DispatchOutcome::Idle);
        };
        let now = unix_seconds()?;
        if super::connectors::enabled() {
            if let (Some(authority), Some(host), Some(public_tasks)) =
                (&self.market_authority, &self.host, &self.public_tasks)
            {
                if let Some(outcome) = super::connectors::dispatch::next(
                    &self.database,
                    host,
                    authority,
                    public_tasks.as_ref(),
                    &self.lifecycle,
                    epoch,
                    now,
                )
                .await?
                {
                    return Ok(outcome);
                }
            }
        }
        if self.feat137_streaming_enabled {
            if let Some(status) = self
                .database
                .fail_next_exhausted_public_task_binding(now)
                .await?
            {
                return Ok(DispatchOutcome::ControlPlaneChanged(status));
            }
        }
        let Some(claimed) = self
            .database
            .claim_next_conversation_outbox_gated(
                now,
                OUTBOX_LEASE_SECONDS,
                self.lifecycle.clone(),
                epoch,
            )
            .await?
        else {
            return Ok(DispatchOutcome::Idle);
        };
        if let Err(error) = self
            .database
            .guard_conversation_dispatch(claimed.operation_id)
            .await
        {
            self.scheduled_dispatch_error(claimed.operation_id, error.code().to_owned())
                .await?;
            return Err(error);
        }
        let operation = claimed.operation_id;
        let result = match claimed.kind {
            OutboxKind::CreateSession => self.dispatch_create(claimed, now, epoch).await,
            OutboxKind::StartTurn => self.dispatch_turn(claimed, now, epoch).await,
            OutboxKind::InterruptTurn => self.dispatch_interrupt(claimed, now, epoch).await,
            _ => {
                self.database.fail_outbox(claimed.operation_id).await?;
                Ok(DispatchOutcome::FailedSafely {
                    operation_id: claimed.operation_id,
                })
            }
        };
        if let Err(error) = &result {
            self.scheduled_dispatch_error(operation, error.code().to_owned())
                .await?;
        }
        result
    }

    async fn dispatch_host(&self, operation: Uuid, epoch: u64) -> Result<HostBridge, ChatError> {
        if crate::native_auth::personal::requested() {
            let account = self
                .schedule_authority
                .as_ref()
                .ok_or(ChatError::ScopeDenied)?
                .personal_current()
                .await
                .map_err(|_| ChatError::ScopeDenied)?;
            self.database
                .call(move |r| {
                    if r.scope.owner_uuid()? != account.user_id
                        || r.scope.tenant_uuid()? != account.tenant_id
                    {
                        return Err(ChatError::ScopeDenied);
                    }
                    Ok(())
                })
                .await?;
            self.lifecycle.validate(epoch)?;
        }
        let host = super::schedules::dispatch::admitted_host(
            &self.database,
            self.host()?,
            &self.lifecycle,
            epoch,
            operation,
        )
        .await?;
        let profile = self
            .database
            .call(move |r| r.model_operation_profile(operation))
            .await?;
        if profile.is_some() && !super::models::enabled() {
            return Err(ChatError::OrchestrationUnavailable);
        }
        host.with_model_profile(profile).map_err(map_host_error)
    }
    async fn scheduled_dispatch_error(
        &self,
        operation: Uuid,
        code: String,
    ) -> Result<Option<bool>, ChatError> {
        self.database
            .call(move |r| r.schedule_dispatch_failed(operation, &code))
            .await
    }

    async fn dispatch_create(
        &self,
        claimed: ClaimedOutbox,
        now: i64,
        epoch: u64,
    ) -> Result<DispatchOutcome, ChatError> {
        let dispatch = self
            .database
            .load_create_session_dispatch(claimed.operation_id)
            .await?;
        let public_task_id = match dispatch.public_task_id {
            Some(public_task_id) => public_task_id,
            None => {
                let intent = PublicTaskCreateIntent {
                    operation_id: dispatch.operation_id,
                    client_reference_id: dispatch.client_reference_id,
                    authorization_revision: dispatch.authorization_revision,
                };
                self.lifecycle.validate(epoch)?;
                // Candidate scheduled public-task preparation is exactly the existing
                // local native adapter; an arbitrary control-plane trait cannot run here.
                let operation = dispatch.operation_id;
                let local = self
                    .database
                    .call(move |r| {
                        if r.scheduled_dispatch_context(operation)?.is_some() {
                            Ok(Some((
                                r.schedule_dispatch_authority
                                    .clone()
                                    .ok_or(ChatError::ScopeDenied)?,
                                r.scope.clone(),
                            )))
                        } else if r.draft_dispatch_context(operation)?.is_some() {
                            Ok(Some((
                                r.schedule_draft_dispatch_authority
                                    .clone()
                                    .ok_or(ChatError::ScopeDenied)?,
                                r.scope.clone(),
                            )))
                        } else {
                            Ok(None)
                        }
                    })
                    .await?;
                let delivery_operation = dispatch.operation_id;
                self.database
                    .call(move |r| {
                        if r.delivery_managed_operation(delivery_operation)? {
                            r.begin_delivery_send(delivery_operation, "public")?;
                        }
                        Ok(())
                    })
                    .await?;
                self.lifecycle.validate(epoch)?;
                let outcome = if let Some((authority, scope)) = local {
                    super::public_tasks::NativePublicTaskControlPlane::new(
                        authority,
                        Uuid::parse_str(&scope.owner_user_id)
                            .map_err(|_| ChatError::ScopeDenied)?,
                        Uuid::parse_str(&scope.tenant_id).map_err(|_| ChatError::ScopeDenied)?,
                    )
                    .create_task(intent)
                    .await
                } else {
                    self.public_tasks()?.create_task(intent).await
                };
                match outcome {
                    PublicTaskCreateOutcome::Bound { public_task_id } => {
                        let status = self
                            .database
                            .bind_public_task(dispatch.operation_id, public_task_id, now)
                            .await?;
                        debug_assert_eq!(status.state, PublicTaskBindingState::Bound);
                        self.database
                            .reschedule_outbox(dispatch.operation_id, now)
                            .await?;
                        return Ok(DispatchOutcome::ControlPlaneChanged(status));
                    }
                    PublicTaskCreateOutcome::BlockedAuth => {
                        return self
                            .transition_public_create(
                                dispatch.operation_id,
                                PublicTaskBindingState::BlockedAuth,
                                PublicTaskIssueCode::Unauthenticated,
                                None,
                                now,
                            )
                            .await;
                    }
                    PublicTaskCreateOutcome::Denied => {
                        return self
                            .transition_public_create(
                                dispatch.operation_id,
                                PublicTaskBindingState::Denied,
                                PublicTaskIssueCode::CapabilityDenied,
                                None,
                                now,
                            )
                            .await;
                    }
                    PublicTaskCreateOutcome::RetryWait => {
                        let next = now
                            .checked_add(RETRY_DELAY_SECONDS)
                            .ok_or(ChatError::InvalidInput)?;
                        return self
                            .transition_public_create(
                                dispatch.operation_id,
                                PublicTaskBindingState::RetryWait,
                                PublicTaskIssueCode::TemporarilyUnavailable,
                                Some(next),
                                now,
                            )
                            .await;
                    }
                    PublicTaskCreateOutcome::Conflict => {
                        return self
                            .transition_public_create(
                                dispatch.operation_id,
                                PublicTaskBindingState::Failed,
                                PublicTaskIssueCode::Conflict,
                                None,
                                now,
                            )
                            .await;
                    }
                    PublicTaskCreateOutcome::ProtocolError => {
                        return self
                            .transition_public_create(
                                dispatch.operation_id,
                                PublicTaskBindingState::Failed,
                                PublicTaskIssueCode::ProtocolError,
                                None,
                                now,
                            )
                            .await;
                    }
                }
            }
        };
        let project = dispatch.project_id.to_string();
        let directory = self
            .database
            .call(move |r| r.resolve_schedule_project(&project))
            .await?;
        let trace = HostTrace {
            request_id: Some(dispatch.operation_id),
            ..HostTrace::default()
        };
        let host = self.dispatch_host(dispatch.operation_id, epoch).await?;
        let operation = dispatch.operation_id;
        let draft = self
            .database
            .call(move |r| r.draft_dispatch_context(operation))
            .await?;
        let result = if let Some(draft) = draft {
            host.require_draft_capability()
                .await
                .map_err(|_| ChatError::SidecarUnavailable)?;
            self.lifecycle.validate(epoch)?;
            host.start_draft_session(public_task_id, draft.workspace)
                .await
        } else {
            host.start_session(public_task_id, &directory, &trace).await
        };
        if host.is_schedule_admitted() {
            let code = match &result {
                Err(error) => Some(format!("{:?}:{:?}", error.kind(), error.code())),
                Ok(session)
                    if session.task_id != public_task_id
                        || session.state != HostSessionState::Idle
                        || !session.model_ready
                        || session.codex_thread_id.is_none() =>
                {
                    Some("invalid_create_response".into())
                }
                _ => None,
            };
            if let Some(code) = code {
                let operation = claimed.operation_id;
                if self
                    .database
                    .call(move |r| r.scheduled_operation_cancelled(operation))
                    .await?
                {
                    return Ok(DispatchOutcome::FailedSafely {
                        operation_id: operation,
                    });
                }
                let attempted = self
                    .scheduled_dispatch_error(claimed.operation_id, code)
                    .await?
                    .unwrap_or(true);
                return Ok(if attempted {
                    DispatchOutcome::FailedSafely {
                        operation_id: claimed.operation_id,
                    }
                } else {
                    DispatchOutcome::RetryScheduled {
                        operation_id: claimed.operation_id,
                    }
                });
            }
        }
        match result {
            Ok(session)
                if session.task_id == public_task_id
                    && session.state == HostSessionState::Idle
                    && session.model_ready
                    && session.codex_thread_id.is_some() =>
            {
                self.database
                    .bind_host_session_and_enqueue_turn(
                        dispatch.operation_id,
                        public_task_id,
                        session.agent_session_id,
                        session.codex_thread_id.expect("checked above"),
                    )
                    .await?;
                if !self.feat137_streaming_enabled {
                    return Ok(DispatchOutcome::SessionBound {
                        session_id: dispatch.session_id,
                    });
                }
                let status = self
                    .database
                    .public_task_control_plane_status(dispatch.session_id)
                    .await?;
                debug_assert!(status.host_session_bound);
                Ok(DispatchOutcome::ControlPlaneChanged(status))
            }
            Ok(_) => {
                if !self.feat137_streaming_enabled {
                    self.database.fail_outbox(claimed.operation_id).await?;
                    return Ok(DispatchOutcome::FailedSafely {
                        operation_id: claimed.operation_id,
                    });
                }
                self.fail_host_session_binding(
                    claimed.operation_id,
                    PublicTaskIssueCode::ProtocolError,
                    now,
                )
                .await
            }
            Err(error) if error.kind() == HostBridgeErrorKind::NotReady => {
                if self.feat137_streaming_enabled
                    && i64::from(claimed.attempt_count) >= OUTBOX_MAX_ATTEMPTS
                {
                    self.fail_host_session_binding(
                        claimed.operation_id,
                        PublicTaskIssueCode::TemporarilyUnavailable,
                        now,
                    )
                    .await
                } else {
                    self.handle_dispatch_error(claimed.operation_id, now, error)
                        .await
                }
            }
            Err(error) => {
                if !self.feat137_streaming_enabled {
                    return self
                        .handle_dispatch_error(claimed.operation_id, now, error)
                        .await;
                }
                let issue = if error.kind() == HostBridgeErrorKind::Transport {
                    PublicTaskIssueCode::TemporarilyUnavailable
                } else {
                    PublicTaskIssueCode::ProtocolError
                };
                self.fail_host_session_binding(claimed.operation_id, issue, now)
                    .await
            }
        }
    }

    async fn fail_host_session_binding(
        &self,
        operation_id: Uuid,
        issue_code: PublicTaskIssueCode,
        now: i64,
    ) -> Result<DispatchOutcome, ChatError> {
        let status = self
            .database
            .fail_bound_public_task_binding(operation_id, issue_code.as_str().to_owned(), now)
            .await?;
        Ok(DispatchOutcome::ControlPlaneChanged(status))
    }

    async fn transition_public_create(
        &self,
        operation_id: Uuid,
        state: PublicTaskBindingState,
        issue_code: PublicTaskIssueCode,
        next_attempt_at: Option<i64>,
        now: i64,
    ) -> Result<DispatchOutcome, ChatError> {
        let status = self
            .database
            .transition_public_task_binding(
                operation_id,
                state,
                issue_code.as_str().to_owned(),
                next_attempt_at,
                now,
            )
            .await?;
        Ok(DispatchOutcome::ControlPlaneChanged(status))
    }

    async fn dispatch_turn(
        &self,
        claimed: ClaimedOutbox,
        now: i64,
        epoch: u64,
    ) -> Result<DispatchOutcome, ChatError> {
        match self
            .database
            .start_turn_payload_version(claimed.operation_id)
            .await?
        {
            1 => {
                let dispatch = self
                    .database
                    .load_start_turn_dispatch(claimed.operation_id)
                    .await?;
                let trace = HostTrace {
                    request_id: Some(dispatch.operation_id),
                    ..HostTrace::default()
                };
                let result = if super::runtime_permissions::enabled() {
                    let mode = self
                        .database
                        .permission_state(Some(dispatch.session_id))
                        .await?
                        .mode;
                    self.database
                        .begin_conversation_dispatch(
                            dispatch.operation_id,
                            self.host()?.instance_nonce().to_owned(),
                        )
                        .await?;
                    self.lifecycle.validate(epoch)?;
                    self.host()?
                        .start_permission_turn(
                            dispatch.agent_session_id,
                            dispatch.operation_id,
                            &[super::database::HostTurnInputBlock::Text {
                                text: dispatch.input.clone(),
                                skills: Vec::new(),
                            }],
                            &trace,
                            mode,
                        )
                        .await
                } else {
                    self.database
                        .begin_conversation_dispatch(
                            dispatch.operation_id,
                            self.host()?.instance_nonce().to_owned(),
                        )
                        .await?;
                    self.lifecycle.validate(epoch)?;
                    self.host()?
                        .start_turn(dispatch.agent_session_id, &dispatch.input, &trace)
                        .await
                };
                self.finish_turn_dispatch(
                    now,
                    1,
                    dispatch.operation_id,
                    dispatch.session_id,
                    result,
                )
                .await
            }
            2 => {
                let dispatch = match self
                    .database
                    .load_start_turn_dispatch_v2(claimed.operation_id)
                    .await
                {
                    Ok(dispatch) => dispatch,
                    Err(ChatError::NotFound) => {
                        return self
                            .record_failed_turn_submission(claimed.operation_id, now)
                            .await;
                    }
                    Err(error) => return Err(error),
                };
                let trace = HostTrace {
                    request_id: Some(dispatch.operation_id),
                    ..HostTrace::default()
                };
                let host = self.dispatch_host(dispatch.operation_id, epoch).await?;
                let operation = dispatch.operation_id;
                let draft = self
                    .database
                    .call(move |r| r.draft_dispatch_context(operation))
                    .await?;
                let result = if draft.is_some() {
                    host.require_draft_capability()
                        .await
                        .map_err(|_| ChatError::SidecarUnavailable)?;
                    self.lifecycle.validate(epoch)?;
                    host.start_draft_turn(
                        dispatch.agent_session_id,
                        operation,
                        &dispatch.content_blocks,
                    )
                    .await
                } else if host.is_schedule_admitted() || super::runtime_permissions::enabled() {
                    let mode = if let Some(mode) = host.scheduled_permission_mode() {
                        mode
                    } else {
                        self.database
                            .permission_state(Some(dispatch.session_id))
                            .await?
                            .authorized_mode()
                    };
                    self.lifecycle.validate(epoch)?;
                    host.start_permission_turn(
                        dispatch.agent_session_id,
                        dispatch.operation_id,
                        &dispatch.content_blocks,
                        &trace,
                        mode,
                    )
                    .await
                } else {
                    self.lifecycle.validate(epoch)?;
                    let host_operation = if crate::native_auth::personal::requested() {
                        self.database
                            .call(move |repo| repo.personal_dispatch_id(operation))
                            .await?
                    } else {
                        operation
                    };
                    host.start_turn_v2(
                        dispatch.agent_session_id,
                        host_operation,
                        &dispatch.content_blocks,
                        &trace,
                    )
                    .await
                };
                if draft.is_some() && result.is_err() {
                    let attempted = self
                        .database
                        .call(move |r| {
                            Ok(r.draft_context_for_operation(operation)?
                                .is_some_and(|c| c.turn_attempted))
                        })
                        .await?;
                    if attempted {
                        return self.record_uncertain_turn_submission(&dispatch).await;
                    }
                }
                if host.is_schedule_admitted() {
                    if let Err(error) = &result {
                        let operation = dispatch.operation_id;
                        if self
                            .database
                            .call(move |r| r.scheduled_operation_cancelled(operation))
                            .await?
                        {
                            return Ok(DispatchOutcome::FailedSafely {
                                operation_id: operation,
                            });
                        }
                        let attempted = self
                            .scheduled_dispatch_error(
                                dispatch.operation_id,
                                format!("{:?}:{:?}", error.kind(), error.code()),
                            )
                            .await?
                            .unwrap_or(true);
                        return Ok(if attempted {
                            DispatchOutcome::TurnSubmissionUncertain {
                                operation_id: dispatch.operation_id,
                                session_id: dispatch.session_id,
                                turn_id: dispatch.turn_id,
                            }
                        } else {
                            DispatchOutcome::RetryScheduled {
                                operation_id: dispatch.operation_id,
                            }
                        });
                    }
                }
                if result.as_ref().is_err_and(|error| {
                    matches!(
                        error.kind(),
                        HostBridgeErrorKind::Transport
                            | HostBridgeErrorKind::AcceptedResponseInvalid
                    ) || matches!(
                        error.code(),
                        Some(HostErrorCode::SessionNotUsable | HostErrorCode::RuntimeRequestFailed)
                    )
                }) {
                    return self.record_uncertain_turn_submission(&dispatch).await;
                }
                self.finish_turn_dispatch(
                    now,
                    2,
                    dispatch.operation_id,
                    dispatch.session_id,
                    result,
                )
                .await
            }
            _ => {
                self.database.fail_outbox(claimed.operation_id).await?;
                Ok(DispatchOutcome::FailedSafely {
                    operation_id: claimed.operation_id,
                })
            }
        }
    }

    async fn finish_turn_dispatch(
        &self,
        now: i64,
        payload_version: i64,
        operation_id: Uuid,
        session_id: Uuid,
        result: Result<Uuid, HostBridgeError>,
    ) -> Result<DispatchOutcome, ChatError> {
        let runtime_turn_id = match result {
            Ok(turn_id) => turn_id,
            Err(_) if payload_version == 2 => {
                return self.record_failed_turn_submission(operation_id, now).await;
            }
            Err(error) => {
                return self.handle_dispatch_error(operation_id, now, error).await;
            }
        };
        self.database
            .accept_native_turn(
                operation_id,
                runtime_turn_id,
                self.host()?.instance_nonce().to_owned(),
            )
            .await?;
        Ok(DispatchOutcome::TurnAccepted { session_id })
    }

    async fn record_uncertain_turn_submission(
        &self,
        dispatch: &StartTurnDispatchV2,
    ) -> Result<DispatchOutcome, ChatError> {
        self.database
            .suspend_uncertain_start_turn(dispatch.operation_id)
            .await?;
        Ok(DispatchOutcome::TurnSubmissionUncertain {
            operation_id: dispatch.operation_id,
            session_id: dispatch.session_id,
            turn_id: dispatch.turn_id,
        })
    }

    async fn record_failed_turn_submission(
        &self,
        operation_id: Uuid,
        terminal_at: i64,
    ) -> Result<DispatchOutcome, ChatError> {
        let projection = self
            .database
            .record_failed_start_turn_submission(operation_id, terminal_at)
            .await?;
        Ok(DispatchOutcome::TurnSubmissionFailed {
            operation_id: projection.operation_id,
            session_id: projection.session_id,
            turn_id: projection.turn_id,
        })
    }

    async fn dispatch_interrupt(
        &self,
        claimed: ClaimedOutbox,
        now: i64,
        epoch: u64,
    ) -> Result<DispatchOutcome, ChatError> {
        let dispatch = self
            .database
            .load_interrupt_dispatch(claimed.operation_id)
            .await?;
        let trace = HostTrace {
            request_id: Some(dispatch.operation_id),
            ..HostTrace::default()
        };
        self.lifecycle.validate(epoch)?;
        self.database
            .begin_conversation_dispatch(
                dispatch.operation_id,
                self.host()?.instance_nonce().to_owned(),
            )
            .await?;
        self.lifecycle.validate(epoch)?;
        match self
            .host()?
            .interrupt_turn(dispatch.agent_session_id, dispatch.runtime_turn_id, &trace)
            .await
        {
            Ok(()) => {
                self.database
                    .complete_interrupt(dispatch.operation_id)
                    .await?;
                Ok(DispatchOutcome::InterruptAccepted {
                    session_id: dispatch.session_id,
                })
            }
            Err(error) if error.code() == Some(HostErrorCode::TurnNotActive) => {
                match self.host()?.get_session(dispatch.agent_session_id).await {
                    Ok(session) if session.active_turn_id.is_none() => {
                        self.database
                            .complete_interrupt(dispatch.operation_id)
                            .await?;
                        Ok(DispatchOutcome::InterruptAccepted {
                            session_id: dispatch.session_id,
                        })
                    }
                    _ => {
                        self.database.fail_outbox(dispatch.operation_id).await?;
                        Ok(DispatchOutcome::FailedSafely {
                            operation_id: dispatch.operation_id,
                        })
                    }
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    HostBridgeErrorKind::NotReady | HostBridgeErrorKind::Transport
                ) =>
            {
                self.database
                    .reschedule_outbox(
                        dispatch.operation_id,
                        now.checked_add(RETRY_DELAY_SECONDS)
                            .ok_or(ChatError::InvalidInput)?,
                    )
                    .await?;
                Ok(DispatchOutcome::RetryScheduled {
                    operation_id: dispatch.operation_id,
                })
            }
            Err(_) => {
                self.database.fail_outbox(dispatch.operation_id).await?;
                Ok(DispatchOutcome::FailedSafely {
                    operation_id: dispatch.operation_id,
                })
            }
        }
    }

    /// Both the outer coordinator and an open native SSE use this same tick.
    async fn native_schedule_tick(&self, sink: &dyn TurnProjectionSink) -> Result<(), ChatError> {
        let now = unix_seconds()?;
        self.lifecycle.observe_clock(now);
        let epoch = self.lifecycle.epoch();
        let scan = {
            let mut last = self
                .schedule_poll
                .lock()
                .map_err(|_| ChatError::OrchestrationUnavailable)?;
            let scan = *last != Some((epoch, now));
            if scan {
                *last = Some((epoch, now));
            }
            scan
        };
        let candidates = if scan {
            let lifecycle = self.lifecycle.clone();
            self.database
                .call(move |r| {
                    r.expire_manual(now)?;
                    r.expire_automatic(now)?;
                    r.expire_unstarted_rerun(now)?;
                    if r.schema_version()? < super::migrations::SCHEDULE_TRIGGER_SCHEMA_VERSION {
                        if lifecycle.phase() == super::lifecycle::Phase::Recovering {
                            r.recover_schedule_clocks(now)?;
                        }
                        Ok(Vec::new())
                    } else {
                        r.trigger_clock_tick(&lifecycle, now)
                    }
                })
                .await?
        } else {
            Vec::new()
        };
        if scan {
            if let Some(c) = self.database.call(|r| r.next_draft_recovery()).await? {
                if let Ok(host) = self.host() {
                    let _ = super::schedules::draft_recovery::recover_source(
                        &self.database,
                        host,
                        &self.lifecycle,
                        c,
                    )
                    .await;
                }
            }
        }
        let recovery = self.recover_schedule_once().await;
        if recovery.as_ref().is_ok_and(|ready| *ready) {
            self.lifecycle.ready(epoch);
        }
        for c in candidates {
            let reason = if let Some((session, task, thread)) = c.remote {
                let observed = async {
                    let host = self.host()?;
                    let status = host.get_session(session).await.map_err(map_host_error)?;
                    let approvals = host
                        .runtime_approvals(session)
                        .await
                        .map_err(map_host_error)?;
                    Ok::<_, ChatError>(
                        if status.agent_session_id != session
                            || status.task_id != task
                            || status.codex_thread_id != Some(thread)
                        {
                            Some("target_unavailable")
                        } else if status.active_turn_id.is_some()
                            || status.state != HostSessionState::Idle
                            || approvals.requests.iter().any(|a| a.status == "pending")
                        {
                            Some("busy")
                        } else if !status.model_ready {
                            Some("resource_unavailable")
                        } else {
                            None
                        },
                    )
                }
                .await;
                observed.unwrap_or(Some("resource_unavailable"))
            } else {
                None
            };
            let created = self
                .database
                .call(move |r| r.process_schedule_due(c, reason, unix_seconds()?))
                .await?;
            if created {
                sink.scheduled_run_created();
            }
            tokio::task::yield_now().await;
        }
        recovery.map(|_| ())
    }

    async fn recover_schedule_once(&self) -> Result<bool, ChatError> {
        let Some(authority) = self.schedule_authority.clone() else {
            return Ok(true);
        };
        let epoch = self.lifecycle.epoch();
        {
            let mut last = self
                .recovery_poll
                .lock()
                .map_err(|_| ChatError::OrchestrationUnavailable)?;
            if last.is_some_and(|(e, t)| e == epoch && t.elapsed() < Duration::from_secs(1)) {
                return Ok(false);
            }
            *last = Some((epoch, std::time::Instant::now()));
        }
        let now = unix_seconds()?;
        let a = match authority.schedule_authority(now) {
            Ok(a) => a,
            Err(_) => return Ok(true),
        };
        let candidate = self
            .database
            .call(move |r| r.scheduled_recovery_candidate(&a, now))
            .await?;
        let Some(mut c) = candidate else {
            return Ok(true);
        };
        let host = self.host()?;
        let result = async {
            if let Some(task) = c.task.filter(|_| {
                c.thread.is_none() && matches!(c.create_attempt.as_str(), "attempted" | "unknown")
            }) {
                if let Some(mapping) = host
                    .schedule_session_mapping(task)
                    .await
                    .map_err(map_host_error)?
                {
                    let now = unix_seconds()?;
                    let a = authority
                        .schedule_authority(now)
                        .map_err(|_| ChatError::ScopeDenied)?;
                    let run = c.run.clone();
                    c.thread = mapping
                        .codex_thread_id
                        .as_deref()
                        .map(Uuid::parse_str)
                        .transpose()
                        .map_err(|_| ChatError::OrchestrationUnavailable)?;
                    c.session = Some(
                        Uuid::parse_str(&mapping.agent_session_id)
                            .map_err(|_| ChatError::OrchestrationUnavailable)?,
                    );
                    self.database
                        .call(move |r| r.apply_schedule_mapping(&a, &run, &mapping, now))
                        .await?;
                } else {
                    let run = c.run.clone();
                    self.database
                        .call(move |r| r.schedule_unknown(&run))
                        .await?;
                }
            }
            if c.thread.is_none() {
                let run = c.run.clone();
                let nonce = host.instance_nonce().to_owned();
                let now = unix_seconds()?;
                let a = authority
                    .schedule_authority(now)
                    .map_err(|_| ChatError::ScopeDenied)?;
                self.database
                    .call(move |r| {
                        if r.manual_runtime.enabled {
                            r.release_stopped_schedule(&a, &run, &nonce, now)?;
                        }
                        Ok(())
                    })
                    .await?;
            }
            if let Some(session) = c.session {
                if matches!(c.turn_attempt.as_str(), "attempted" | "unknown") {
                    if let Some(operation) = host
                        .schedule_turn_operation(session, c.operation)
                        .await
                        .map_err(map_host_error)?
                    {
                        let now = unix_seconds()?;
                        let a = authority
                            .schedule_authority(now)
                            .map_err(|_| ChatError::ScopeDenied)?;
                        let run = c.run.clone();
                        self.database
                            .call(move |r| r.apply_schedule_operation(&a, &run, &operation, now))
                            .await?;
                    } else {
                        let run = c.run.clone();
                        self.database
                            .call(move |r| r.schedule_unknown(&run))
                            .await?;
                    }
                }
                // Live session-scoped approvals block conservatively; disappearance
                // is never interpreted as a turn terminal.
                let approvals = host
                    .runtime_approvals(session)
                    .await
                    .map_err(map_host_error)?;
                if approvals.requests.iter().any(|p| p.status == "pending") {
                    let run = c.run.clone();
                    self.database
                        .call(move |r| r.schedule_needs_attention(&run))
                        .await?;
                } else {
                    let status = host.get_session(session).await.map_err(map_host_error)?;
                    if status.agent_session_id == session
                        && Some(status.task_id) == c.task
                        && status.codex_thread_id == c.thread
                        && status.active_turn_id.is_none()
                        && status.state == HostSessionState::Idle
                    {
                        let now = unix_seconds()?;
                        let a = authority
                            .schedule_authority(now)
                            .map_err(|_| ChatError::ScopeDenied)?;
                        let run = c.run.clone();
                        let nonce = host.instance_nonce().to_owned();
                        self.database
                            .call(move |r| r.release_stopped_schedule(&a, &run, &nonce, now))
                            .await?;
                    }
                }
            }
            Ok(())
        }
        .await;
        if result.is_err() {
            let run = c.run;
            self.database
                .call(move |r| r.schedule_unknown(&run))
                .await?;
        }
        result.map(|_| true)
    }

    pub async fn run_background_once(&self) -> Result<CoordinatorOutcome, ChatError> {
        self.run_background_once_with_projection_sink(&NoopProjectionSink)
            .await
    }

    pub async fn run_background_once_with_projection_sink(
        &self,
        sink: &dyn TurnProjectionSink,
    ) -> Result<CoordinatorOutcome, ChatError> {
        if self.stopping() {
            return Ok(CoordinatorOutcome::Idle);
        }
        if matches!(
            self.lifecycle.phase(),
            super::lifecycle::Phase::Suspended
                | super::lifecycle::Phase::Stopping
                | super::lifecycle::Phase::StopPending
                | super::lifecycle::Phase::Stopped
        ) {
            return Ok(CoordinatorOutcome::Idle);
        }
        let recovery_result = self.native_schedule_tick(sink).await;
        let background_only = self
            .database
            .call(|r| Ok(r.schedule_background_only))
            .await?;
        if let Some(artifact_transfers) = &self
            .artifact_transfers
            .as_ref()
            .filter(|_| !background_only)
        {
            artifact_transfers
                .recover_pending_acknowledgements()
                .await?;
        }
        let dispatch = if recovery_result.is_ok() {
            self.dispatch_next().await?
        } else {
            DispatchOutcome::Idle
        };
        if dispatch != DispatchOutcome::Idle {
            return Ok(CoordinatorOutcome::Dispatched(dispatch));
        }
        let recovery = self.database.recovery_snapshot().await?;
        if let Some(session_id) = recovery.active_session_ids.first().copied() {
            self.stream_active_sessions_with_projection_sink(recovery.active_session_ids, sink)
                .await?;
            return Ok(CoordinatorOutcome::StreamRecovered { session_id });
        }
        recovery_result?; // Still permit precise existing native observation above.
        if background_only {
            return Ok(CoordinatorOutcome::Idle);
        }
        let now = unix_seconds()?;
        let Some(claimed) = self
            .database
            .claim_next_deletion(now, OUTBOX_LEASE_SECONDS)
            .await?
        else {
            self.database.purge_expired_deletion_receipts(now).await?;
            return Ok(CoordinatorOutcome::Idle);
        };
        self.drive_cleanup(claimed, now).await
    }

    async fn drive_cleanup(
        &self,
        claimed: ClaimedDeletion,
        now: i64,
    ) -> Result<CoordinatorOutcome, ChatError> {
        if claimed.host_state != CleanupSurfaceState::Complete
            || claimed.runtime_state != CleanupSurfaceState::Complete
        {
            let Some(agent_session_id) = claimed.agent_session_id else {
                self.database
                    .record_cleanup_surfaces(
                        claimed.operation_id,
                        CleanupSurfaceState::Complete,
                        CleanupSurfaceState::Complete,
                        "no_host_mapping".to_owned(),
                        now,
                    )
                    .await?;
                return self.finish_cleanup(claimed.operation_id, now).await;
            };
            let trace = HostTrace {
                request_id: Some(claimed.operation_id),
                ..HostTrace::default()
            };
            match self
                .host()?
                .cleanup_session(agent_session_id, claimed.operation_id, &trace)
                .await
            {
                Ok(HostCleanupOutcome::Complete { operation_id })
                    if operation_id == claimed.operation_id =>
                {
                    self.database
                        .record_cleanup_surfaces(
                            claimed.operation_id,
                            CleanupSurfaceState::Complete,
                            CleanupSurfaceState::Complete,
                            "cleanup_complete".to_owned(),
                            now,
                        )
                        .await?;
                }
                Ok(HostCleanupOutcome::Incomplete {
                    operation_id,
                    surfaces,
                    reason,
                }) if operation_id == claimed.operation_id => {
                    let next = now
                        .checked_add(RETRY_DELAY_SECONDS)
                        .ok_or(ChatError::InvalidInput)?;
                    self.database
                        .record_cleanup_surfaces(
                            operation_id,
                            aggregate_host_surfaces(surfaces.host_mapping, surfaces.host_replay),
                            map_cleanup_surface(surfaces.runtime_thread_tree),
                            cleanup_reason_code(reason).to_owned(),
                            next,
                        )
                        .await?;
                    return Ok(CoordinatorOutcome::CleanupRetryScheduled { operation_id });
                }
                Err(error) if error.code() == Some(HostErrorCode::SessionNotFound) => {
                    let operation_id = claimed.operation_id;
                    let receipt = self
                        .database
                        .call(move |repository| {
                            repository.complete_missing_host_deletion(
                                operation_id,
                                agent_session_id,
                                now,
                            )
                        })
                        .await?;
                    return Ok(CoordinatorOutcome::CleanupHistoryRemoved(receipt));
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        HostBridgeErrorKind::NotReady | HostBridgeErrorKind::Transport
                    ) =>
                {
                    let next = now
                        .checked_add(RETRY_DELAY_SECONDS)
                        .ok_or(ChatError::InvalidInput)?;
                    self.database
                        .reschedule_deletion(claimed.operation_id, next)
                        .await?;
                    return Ok(CoordinatorOutcome::CleanupRetryScheduled {
                        operation_id: claimed.operation_id,
                    });
                }
                _ => {
                    let next = now
                        .checked_add(RETRY_DELAY_SECONDS)
                        .ok_or(ChatError::InvalidInput)?;
                    self.database
                        .record_cleanup_surfaces(
                            claimed.operation_id,
                            CleanupSurfaceState::Incomplete,
                            CleanupSurfaceState::Incomplete,
                            "cleanup_protocol_failure".to_owned(),
                            next,
                        )
                        .await?;
                    return Ok(CoordinatorOutcome::CleanupRetryScheduled {
                        operation_id: claimed.operation_id,
                    });
                }
            }
        }
        self.finish_cleanup(claimed.operation_id, now).await
    }

    async fn finish_cleanup(
        &self,
        operation_id: Uuid,
        now: i64,
    ) -> Result<CoordinatorOutcome, ChatError> {
        self.database.complete_local_deletion(operation_id).await?;
        let receipt = self
            .database
            .finalize_deletion_receipt(operation_id, now)
            .await?;
        Ok(CoordinatorOutcome::CleanupComplete(receipt))
    }

    async fn handle_dispatch_error(
        &self,
        operation_id: Uuid,
        now: i64,
        error: HostBridgeError,
    ) -> Result<DispatchOutcome, ChatError> {
        if error.kind() == HostBridgeErrorKind::NotReady {
            self.database
                .reschedule_outbox(
                    operation_id,
                    now.checked_add(RETRY_DELAY_SECONDS)
                        .ok_or(ChatError::InvalidInput)?,
                )
                .await?;
            Ok(DispatchOutcome::RetryScheduled { operation_id })
        } else {
            // Transport errors may represent an unknown outcome after the Host accepted a
            // request. Failing closed prevents an automatic duplicate session or turn.
            self.database.fail_outbox(operation_id).await?;
            Ok(DispatchOutcome::FailedSafely { operation_id })
        }
    }

    pub async fn stream_active_turn(&self, session_id: Uuid) -> Result<(), ChatError> {
        self.stream_active_turn_with_projection_sink(session_id, &NoopProjectionSink)
            .await
    }

    async fn flush_native_buffer(
        &self,
        buffer: &mut super::native_conversation::NativeDisplayBuffer,
        event: Option<super::native_conversation_generated::NativeEvent>,
        sink: &dyn TurnProjectionSink,
    ) -> Result<(), ChatError> {
        // The coordinator owns writes. UI history reads cannot replace this buffer.
        buffer.view = self
            .database
            .commit_native_view(
                buffer.context().clone(),
                buffer.view.clone(),
                event,
                unix_seconds()?,
            )
            .await?;
        sink.publish_with_previews(buffer.view.clone(), buffer.previews())
    }

    /// Observe every already-running session while retaining one outbox dispatcher.
    /// Waiting for one whole turn before opening the next SSE lets Host's bounded
    /// replay discard the other session's early facts during ordinary overlap.
    async fn stream_active_sessions_with_projection_sink(
        &self,
        mut pending_sessions: Vec<Uuid>,
        sink: &dyn TurnProjectionSink,
    ) -> Result<(), ChatError> {
        type Observation<'a> =
            std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), ChatError>> + Send + 'a>>;
        let mut observations: Vec<(Uuid, Uuid, Observation<'_>)> = Vec::new();
        let mut dispatch = Box::pin(self.dispatch_while_observing(sink));
        loop {
            for session_id in pending_sessions.drain(..) {
                let context = match self.database.active_turn_context(session_id).await {
                    Ok(context) => context,
                    Err(ChatError::NotFound) => continue,
                    Err(error) => {
                        let _ = dispatch.await;
                        return Err(error);
                    }
                };
                if !observations
                    .iter()
                    .any(|(id, turn, _)| *id == session_id && *turn == context.turn_id)
                {
                    observations.push((
                        session_id,
                        context.turn_id,
                        Box::pin(self.stream_native_turn(context, sink, false)),
                    ));
                }
            }
            if observations.is_empty() {
                // Finish any in-flight submission before returning. A completed
                // observer must never cancel an unrelated outbox operation.
                pending_sessions = dispatch.await?;
                if pending_sessions.is_empty() {
                    return Ok(());
                }
                dispatch = Box::pin(self.dispatch_while_observing(sink));
                continue;
            }
            let completed = std::future::poll_fn(|cx| {
                for (index, (_, _, observation)) in observations.iter_mut().enumerate() {
                    if let std::task::Poll::Ready(result) = observation.as_mut().poll(cx) {
                        return std::task::Poll::Ready((index, result));
                    }
                }
                std::task::Poll::Pending
            });
            tokio::select! {
                (index, result) = completed => {
                    // Dropping a completed read future never interrupts a Runtime turn.
                    drop(observations.swap_remove(index));
                    if let Err(error) = result {
                        // A recovery snapshot can outlive a just-completed turn.
                        // Its missing active context is benign; other readers stay live.
                        if error != ChatError::NotFound {
                            let _ = dispatch.await;
                            return Err(error);
                        }
                    }
                }
                sessions = &mut dispatch => {
                    pending_sessions = sessions?;
                    dispatch = Box::pin(self.dispatch_while_observing(sink));
                }
            }
        }
    }

    async fn dispatch_while_observing(
        &self,
        sink: &dyn TurnProjectionSink,
    ) -> Result<Vec<Uuid>, ChatError> {
        tokio::time::sleep(PROGRESS_FLUSH_INTERVAL).await;
        if self.stopping()
            || matches!(
                self.lifecycle.phase(),
                super::lifecycle::Phase::Suspended
                    | super::lifecycle::Phase::Stopping
                    | super::lifecycle::Phase::StopPending
                    | super::lifecycle::Phase::Stopped
            )
        {
            return Ok(vec![]);
        }
        // This future is polled alongside every SSE. A slow normal Host request
        // cannot stop the other sessions' notification readers.
        let _ = self.native_schedule_tick(sink).await;
        if let Ok(outcome) = self.dispatch_next().await {
            if outcome != DispatchOutcome::Idle {
                sink.publish_coordinator(&CoordinatorOutcome::Dispatched(outcome))?;
            }
        }
        Ok(self.database.recovery_snapshot().await?.active_session_ids)
    }

    async fn stream_native_conversation(
        &self,
        session_id: Uuid,
        sink: &dyn TurnProjectionSink,
        dispatch_background: bool,
    ) -> Result<(), ChatError> {
        let context = self.database.active_turn_context(session_id).await?;
        self.stream_native_turn(context, sink, dispatch_background)
            .await
    }

    async fn stream_native_turn(
        &self,
        context: ActiveTurnContext,
        sink: &dyn TurnProjectionSink,
        dispatch_background: bool,
    ) -> Result<(), ChatError> {
        use super::native_conversation::NativeDisplayBuffer;
        let session_id = context.session_id;
        let saved = self
            .database
            .native_views(session_id, vec![context.turn_id])
            .await?
            .into_iter()
            .find(|v| v.turn_id == context.turn_id.to_string());
        let mut buffer = NativeDisplayBuffer::new(context.clone(), saved)?;
        let cursor = buffer
            .view
            .cursor
            .as_ref()
            .map(|c| {
                HostEventCursor::new(
                    Uuid::parse_str(&c.stream_id).map_err(|_| ChatError::DatabaseUnavailable)?,
                    c.sequence
                        .parse()
                        .map_err(|_| ChatError::DatabaseUnavailable)?,
                )
                .map_err(map_host_error)
            })
            .transpose()?;
        let host = self.host()?;
        let origin = self
            .database
            .native_host_origin(session_id, context.turn_id)
            .await?;
        // Old rows are archives even when they contain Runtime IDs. They must
        // finish in the old app before cutover; never promote them by guessing.
        let nonce = host.instance_nonce().to_owned();
        let epoch = self.lifecycle.epoch();
        let (recovered_schedule, recovered_draft) = self
            .database
            .call(move |r| {
                Ok((
                    r.is_recovered_schedule_turn(session_id, context.turn_id)?,
                    r.recovered_draft_observation(session_id, context.turn_id, &nonce, epoch)?,
                ))
            })
            .await?;
        let recovered = recovered_schedule || recovered_draft;
        let verify_draft_observation = || async {
            if recovered_draft {
                let nonce = host.instance_nonce().to_owned();
                let allowed = self
                    .database
                    .call(move |r| {
                        r.recovered_draft_observation(session_id, context.turn_id, &nonce, epoch)
                    })
                    .await?;
                if !allowed {
                    return Err(ChatError::OrchestrationUnavailable);
                }
            }
            Ok(())
        };
        if origin.is_none() && !recovered {
            return Err(ChatError::OrchestrationUnavailable);
        }
        let generation_changed = origin
            .as_deref()
            .is_some_and(|nonce| nonce != host.instance_nonce());
        if generation_changed || recovered {
            let snapshot = host
                .read_native_thread(context.agent_session_id)
                .await
                .map_err(map_host_error)?;
            let restored = self
                .database
                .native_recovery_views(
                    session_id,
                    vec![context.turn_id],
                    Some(Arc::new(snapshot)),
                    true,
                )
                .await?;
            if let Some(view) = restored.into_iter().next() {
                let ended = view.status_source.as_deref() == Some("runtime_read")
                    && view
                        .status
                        .as_deref()
                        .is_some_and(|s| matches!(s, "completed" | "failed" | "interrupted"));
                sink.publish_native(view.clone())?;
                if ended {
                    sink.publish_artifact_resync_required(
                        session_id,
                        context.turn_id,
                        ArtifactResyncReason::ProtocolError,
                    )?;
                    return Ok(());
                }
            }
        }
        verify_draft_observation().await?;
        let mut stream = Some(
            match host
                .open_native_event_stream(context.agent_session_id, cursor)
                .await
            {
                Ok(stream) => stream,
                Err(error)
                    if matches!(
                        error.code(),
                        Some(
                            HostErrorCode::EventStreamChanged
                                | HostErrorCode::EventReplayUnavailable
                        )
                    ) =>
                {
                    // Native history is a separate source, never merged by Item ID
                    // with the observed display copy. No turn submission is retried.
                    if error.code() == Some(HostErrorCode::EventStreamChanged) {
                        if let Ok(snapshot) =
                            host.read_native_thread(context.agent_session_id).await
                        {
                            let views = self
                                .database
                                .native_recovery_views(
                                    session_id,
                                    vec![context.turn_id],
                                    Some(Arc::new(snapshot)),
                                    true,
                                )
                                .await?;
                            if let Some(view) = views
                                .into_iter()
                                .find(|v| v.turn_id == context.turn_id.to_string())
                            {
                                let ended = view.status_source.as_deref() == Some("runtime_read")
                                    && view.status.as_deref().is_some_and(|s| {
                                        matches!(s, "completed" | "failed" | "interrupted")
                                    });
                                sink.publish_native(view.clone())?;
                                if ended {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    buffer.mark_unavailable("stream_changed");
                    host.open_native_event_stream(context.agent_session_id, None)
                        .await
                        .map_err(map_host_error)?
                }
                Err(error) => return Err(map_host_error(error)),
            },
        );
        // Artifact transport remains owned by FEAT-128. No ordinary v3 event
        // enters the native conversation display buffer or changes its result.
        let mut artifacts = if self.artifact_transfers.is_some() {
            match host
                .open_event_stream_v3(context.agent_session_id, None)
                .await
            {
                Ok(stream) => Some(stream),
                Err(_) => {
                    sink.publish_artifact_resync_required(
                        session_id,
                        context.turn_id,
                        ArtifactResyncReason::ProtocolError,
                    )?;
                    None
                }
            }
        } else {
            None
        };
        let mut artifact_delivery_done = artifacts.is_none();
        let mut artifact_sequence = 0_u64;
        let mut dirty = 0_usize;
        let mut flush = tokio::time::interval(PROGRESS_FLUSH_INTERVAL);
        flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut dispatch = tokio::time::interval(PROGRESS_FLUSH_INTERVAL);
        dispatch.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut market_deadline = None;
        let mut deferred_search_titles = false;
        loop {
            if self.stopping()
                || matches!(
                    self.lifecycle.phase(),
                    super::lifecycle::Phase::Suspended
                        | super::lifecycle::Phase::Stopping
                        | super::lifecycle::Phase::StopPending
                        | super::lifecycle::Phase::Stopped
                )
            {
                if dirty > 0 {
                    self.flush_native_buffer(&mut buffer, None, sink).await?;
                }
                return Ok(());
            }
            let drain_until = market_terminal_deadline(
                buffer.view.terminal_observed,
                buffer.has_pending_market_items(),
                &mut market_deadline,
                tokio::time::Instant::now(),
            );
            if buffer.view.terminal_observed && drain_until.is_none() {
                // A disabled select branch still owns its response/socket.
                // Release Native independently of the artifact stream.
                stream = None;
            }
            if stream.is_none() && artifact_delivery_done {
                return Ok(());
            }
            tokio::select! {
                _=dispatch.tick()=>{
                    if dispatch_background {
                        let _=self.native_schedule_tick(sink).await;
                        // Direct single-session observation retains its dispatcher;
                        // the multi-session coordinator dispatches once for all streams.
                        if let Ok(outcome)=self.dispatch_next().await {
                            if outcome!=DispatchOutcome::Idle {
                                sink.publish_coordinator(&CoordinatorOutcome::Dispatched(outcome))?;
                            }
                        }
                    }
                }
                _=async {if let Some(until)=drain_until {tokio::time::sleep_until(until).await}},if stream.is_some() && drain_until.is_some()=>{}
                value=async {match stream.as_mut(){Some(stream)=>stream.next_stream_event().await,None=>std::future::pending().await}},if stream.is_some()=>{
                    let event=match value {
                        Ok(Some(HostStreamEvent::Native(event)))=>event,
                        Ok(None) if buffer.view.terminal_observed=>{
                            // A normally closed, already-ended turn cannot cancel
                            // another turn's observer or manufacture an MCP result.
                            stream=None;
                            if buffer.has_pending_market_items(){
                                buffer.mark_unavailable("native_stream_unavailable");
                                self.flush_native_buffer(&mut buffer,None,sink).await?;
                            }
                            continue;
                        },
                        _=>{
                            buffer.mark_unavailable("native_stream_unavailable");
                            self.flush_native_buffer(&mut buffer,None,sink).await?;
                            return Err(ChatError::OrchestrationUnavailable)
                        }
                    };
                    verify_draft_observation().await?;
                    match buffer.observe(&event) {
                        Ok(false)=>continue,
                        Err(_)=>{
                            buffer.mark_unavailable("native_projection_unavailable");
                            self.flush_native_buffer(&mut buffer,None,sink).await?;continue
                        },
                        Ok(true)=>{}
                    }
                    let notice = &event.payload.native;
                    let same_turn = notice.source == "runtime_notification"
                        && notice.turn_id.as_deref() == Some(buffer.view.runtime_turn_id.as_str());
                    let deferred_now = same_turn && notice.web_search_source_titles_deferred == Some(true)
                        && matches!(notice.method.as_str(), "item/completed" | "turn/completed");
                    let terminal_retry = same_turn && deferred_search_titles && notice.method == "turn/completed";
                    if deferred_now || terminal_retry {
                        deferred_search_titles = !buffer.view.terminal_observed;
                        match host.read_native_thread(context.agent_session_id).await {
                            Ok(snapshot) if snapshot.thread_id == buffer.view.runtime_thread_id => {
                                if let Some(turn) = snapshot.turns.iter().find(|t| t.id == buffer.view.runtime_turn_id) {
                                    if buffer.view.diagnostic.as_deref() == Some("web_search_titles_pending") {
                                        buffer.view.diagnostic = None;
                                    }
                                    super::native_conversation::apply_history_search_titles(&mut buffer.view,turn)?;
                                } else {
                                    buffer.mark_unavailable("web_search_titles_pending");
                                }
                            }
                            _ => buffer.mark_unavailable("web_search_titles_pending"),
                        }
                    }
                    // Anchor before awaiting SQL/IPC, even when the pending-item
                    // display is temporarily empty. Later events cannot renew it.
                    let _=market_terminal_deadline(buffer.view.terminal_observed,buffer.has_pending_market_items(),&mut market_deadline,tokio::time::Instant::now());
                    dirty+=1;
                    // Native snapshots/plans/terminals are facts and commit immediately.
                    // Deltas only modify this disposable display copy, flushed at 50 ms/16 events.
                    if !event.payload.native.method.ends_with("Delta")&&!event.payload.native.method.ends_with("/delta") || dirty>=PROGRESS_FLUSH_EVENT_COUNT {
                        self.flush_native_buffer(&mut buffer,Some(*event),sink).await?;dirty=0;
                    }
                }
                _=flush.tick(),if dirty>0=>{
                    self.flush_native_buffer(&mut buffer,None,sink).await?;dirty=0;
                }
                value=async {match artifacts.as_mut(){Some(stream)=>stream.next_stream_event().await,None=>std::future::pending().await}},if !artifact_delivery_done=>{
                    match value {
                        Ok(Some(HostStreamEvent::Ordinary(event)))=>{
                            if event.turn_id==Some(context.runtime_turn_id)&&event.event_type=="turn.completed"{artifact_delivery_done=true;artifacts=None}
                        }
                        Ok(Some(HostStreamEvent::Artifact(envelope)))=>{
                            if envelope.turn_id!=context.runtime_turn_id||envelope.cursor.sequence<=artifact_sequence{continue}
                            artifact_sequence=envelope.cursor.sequence;
                            let delivered=async {
                                let artifact=decode_artifact_event_envelope_v3(&envelope,context.agent_session_id,context.runtime_turn_id,context.session_id,context.turn_id)?;
                                #[cfg(feature="feat128-s10-runtime")]
                                let measure=match &artifact {
                                    super::artifact::ArtifactEventV3::Started(id)=>Some((id.artifact_id,id.kind,id.ordinal,crate::feat128_s10d_runtime::Feat128S10dArtifactStage::Announced)),
                                    super::artifact::ArtifactEventV3::Progress{identity:id,..}=>Some((id.artifact_id,id.kind,id.ordinal,crate::feat128_s10d_runtime::Feat128S10dArtifactStage::Progress)),
                                    super::artifact::ArtifactEventV3::Completed(m)=>Some((m.artifact_id,m.kind,m.ordinal,crate::feat128_s10d_runtime::Feat128S10dArtifactStage::Ready)),
                                    _=>None,
                                };
                                self.artifact_transfers.as_ref().ok_or(ChatError::InvalidConfiguration)?.ingest_event(artifact).await?;
                                #[cfg(feature="feat128-s10-runtime")]
                                if let Some((id,kind,ordinal,stage))=measure{crate::feat128_s10d_runtime::feat128_s10d_record_native_artifact(id,kind,ordinal,stage).map_err(|_|ChatError::OrchestrationUnavailable)?;}

                                sink.publish_artifact_changed(session_id,context.turn_id,envelope.event_id)
                            }.await;
                            if delivered.is_err(){sink.publish_artifact_resync_required(session_id,context.turn_id,ArtifactResyncReason::ProtocolError)?;}
                        }
                        _=>{artifact_delivery_done=true;artifacts=None;sink.publish_artifact_resync_required(session_id,context.turn_id,ArtifactResyncReason::ProtocolError)?;}
                    }
                }
            }
        }
    }

    pub async fn stream_active_turn_with_projection_sink(
        &self,
        session_id: Uuid,
        sink: &dyn TurnProjectionSink,
    ) -> Result<(), ChatError> {
        self.stream_native_conversation(session_id, sink, true)
            .await
    }
}

fn map_user_input_error(error: HostBridgeError) -> ChatError {
    use super::host_domain::HostErrorCode;
    match error.code() {
        Some(HostErrorCode::UserInputNotFound) => ChatError::NotFound,
        Some(HostErrorCode::UserInputConflict) => ChatError::ConversationConflict,
        Some(HostErrorCode::UserInputUnavailable) => ChatError::Disabled,
        Some(HostErrorCode::InvalidRequest) => ChatError::InvalidInput,
        Some(HostErrorCode::Unauthorized | HostErrorCode::CapabilityDenied) => ChatError::ScopeDenied,
        _ => map_host_error(error),
    }
}

fn map_host_error(_error: HostBridgeError) -> ChatError {
    ChatError::OrchestrationUnavailable
}

fn map_cleanup_surface(status: HostCleanupSurfaceStatus) -> CleanupSurfaceState {
    match status {
        HostCleanupSurfaceStatus::Complete => CleanupSurfaceState::Complete,
        HostCleanupSurfaceStatus::Incomplete => CleanupSurfaceState::Incomplete,
        HostCleanupSurfaceStatus::NotAttempted => CleanupSurfaceState::NotAttempted,
    }
}

fn aggregate_host_surfaces(
    mapping: HostCleanupSurfaceStatus,
    replay: HostCleanupSurfaceStatus,
) -> CleanupSurfaceState {
    match (mapping, replay) {
        (HostCleanupSurfaceStatus::Complete, HostCleanupSurfaceStatus::Complete) => {
            CleanupSurfaceState::Complete
        }
        (HostCleanupSurfaceStatus::Incomplete, _) | (_, HostCleanupSurfaceStatus::Incomplete) => {
            CleanupSurfaceState::Incomplete
        }
        _ => CleanupSurfaceState::NotAttempted,
    }
}

fn cleanup_reason_code(reason: HostCleanupReason) -> &'static str {
    match reason {
        HostCleanupReason::ActiveTurn => "active_turn",
        HostCleanupReason::TerminalUnconfirmed => "terminal_unconfirmed",
        HostCleanupReason::SharedThreadMapping => "shared_thread_mapping",
        HostCleanupReason::RuntimeDeleteFailed => "runtime_delete_failed",
        HostCleanupReason::RuntimeDeleteUnconfirmed => "runtime_delete_unconfirmed",
        HostCleanupReason::HostMappingCleanupFailed => "host_mapping_cleanup_failed",
        HostCleanupReason::HostReplayCleanupFailed => "host_replay_cleanup_failed",
        HostCleanupReason::OperationStateUnavailable => "operation_state_unavailable",
        HostCleanupReason::InternalError => "internal_error",
    }
}

fn unix_seconds() -> Result<i64, ChatError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .map_err(|_| ChatError::OrchestrationUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn market_terminal_drain_is_bounded_and_duplicate_events_never_extend_it() {
        let now = tokio::time::Instant::now();
        let mut deadline = None;
        assert_eq!(
            market_terminal_deadline(false, true, &mut deadline, now),
            None
        );
        assert_eq!(
            market_terminal_deadline(true, false, &mut deadline, now),
            None
        );
        assert_eq!(deadline, Some(now + MARKET_TERMINAL_DRAIN));
        let until = now + MARKET_TERMINAL_DRAIN;
        assert_eq!(
            market_terminal_deadline(true, true, &mut deadline, now),
            Some(until)
        );
        assert_eq!(
            market_terminal_deadline(true, true, &mut deadline, now + Duration::from_secs(30)),
            Some(until)
        );
        assert_eq!(
            market_terminal_deadline(true, false, &mut deadline, now + Duration::from_secs(31)),
            None
        );
        assert_eq!(
            market_terminal_deadline(true, true, &mut deadline, until),
            None
        );
        assert_eq!(deadline, Some(until));
    }
    #[test]
    fn market_terminal_deadline_is_anchored_before_pending_items_or_io() {
        let first_terminal = tokio::time::Instant::now();
        let mut deadline = None;
        assert_eq!(
            market_terminal_deadline(true, false, &mut deadline, first_terminal),
            None
        );
        assert_eq!(
            market_terminal_deadline(
                true,
                true,
                &mut deadline,
                first_terminal + Duration::from_secs(40)
            ),
            Some(first_terminal + MARKET_TERMINAL_DRAIN)
        );
        assert_eq!(
            market_terminal_deadline(
                true,
                true,
                &mut deadline,
                first_terminal + MARKET_TERMINAL_DRAIN
            ),
            None
        );
    }
    #[cfg(target_os = "macos")]
    use crate::chat::keychain::{DatabaseKey, DatabaseKeyStore, ReceiptKey, ReceiptKeyStore};
    #[cfg(target_os = "macos")]
    use crate::chat::public_tasks::FixedPublicTaskControlPlane;
    #[cfg(target_os = "macos")]
    use crate::chat::sidecar::HostConnection;
    #[cfg(target_os = "macos")]
    use crate::native_auth::{
        synthetic_authorization_code_tokens, NativeAuthConfig, NativeAuthRuntime, OidcClient,
    };
    #[cfg(target_os = "macos")]
    use std::fs;
    #[cfg(target_os = "macos")]
    use std::os::unix::fs::PermissionsExt;

    #[cfg(target_os = "macos")]
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[cfg(target_os = "macos")]
    use tokio::net::TcpListener;

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn finished_coordinator_handle_is_not_reported_as_running() {
        let (stop, _stop_receiver) = watch::channel(false);
        let coordinator = ConversationCoordinator {
            lifecycle: super::super::lifecycle::Lifecycle::default(),
            stop,
            stopping: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            task: Some(tokio::spawn(async {})),
        };
        tokio::time::timeout(Duration::from_secs(1), async {
            while !coordinator.is_finished() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("coordinator task finishes");

        assert!(coordinator.is_finished());
        assert!(format!("{coordinator:?}").contains("running: false"));
        coordinator.stop().await.expect("finished task is reaped");
    }

    #[cfg(target_os = "macos")]
    struct TestKeyStore;

    #[cfg(target_os = "macos")]
    impl DatabaseKeyStore for TestKeyStore {
        fn load_or_create(&self, _database_exists: bool) -> Result<DatabaseKey, ChatError> {
            Ok(DatabaseKey::from_bytes([31; 32]))
        }
    }

    #[cfg(target_os = "macos")]
    impl ReceiptKeyStore for TestKeyStore {
        fn load_or_create(&self, _database_exists: bool) -> Result<ReceiptKey, ChatError> {
            Ok(ReceiptKey::from_bytes([32; 32]))
        }
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn user_input_mutations_require_submit_permission_before_session_lookup() {
        use crate::chat::authorization::AuthoritativeChatProjection;
        use crate::chat::database::ChatScope;

        let root = std::env::temp_dir().join(format!("yijie-question-auth-{}", Uuid::now_v7()));
        let tenant = Uuid::now_v7();
        let scope = ChatScope::new(Uuid::now_v7().to_string(), tenant.to_string()).unwrap();
        let authorization = ChatAuthorizationManager::new(&scope).unwrap();
        let now = unix_seconds().unwrap();
        let readonly = authorization
            .bind(
                AuthoritativeChatProjection::from_trusted_native_projection(
                    tenant,
                    1,
                    now + 120,
                    ["task.read".to_owned()],
                )
                .unwrap(),
                now,
            )
            .unwrap();
        let database = DatabaseWorker::start(
            root.join("chat"),
            scope,
            Box::new(TestKeyStore),
            Box::new(TestKeyStore),
        )
        .unwrap();
        let application = AuthorizedConversationApplication::new(
            ConversationApplication::new_offline(database),
            authorization.clone(),
        );
        let session = Uuid::now_v7();
        let request = Uuid::now_v7();
        for action in ["touch", "answer"] {
            assert!(matches!(
                application
                    .user_input_request(readonly.context_id, session, request, action, None)
                    .await,
                Err(ChatError::ScopeDenied)
            ));
        }
        assert!(matches!(
            application
                .user_input_request(readonly.context_id, session, request, "read", None)
                .await,
            Err(ChatError::NotFound)
        ));
        let writable = authorization
            .bind(
                AuthoritativeChatProjection::from_trusted_native_projection(
                    tenant,
                    2,
                    now + 120,
                    ["task.read".to_owned(), "task.create".to_owned()],
                )
                .unwrap(),
                now,
            )
            .unwrap();
        assert!(matches!(
            application
                .user_input_request(writable.context_id, session, request, "touch", None)
                .await,
            Err(ChatError::NotFound)
        ));
        assert!(matches!(
            application
                .user_input_request(writable.context_id, session, request, "future-action", None)
                .await,
            Err(ChatError::InvalidInput)
        ));
        drop(application);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn user_input_errors_preserve_closed_meanings() {
        use crate::chat::host_domain::HostErrorCode;
        for (code, expected) in [
            (HostErrorCode::UserInputNotFound, ChatError::NotFound),
            (
                HostErrorCode::UserInputConflict,
                ChatError::ConversationConflict,
            ),
            (HostErrorCode::UserInputUnavailable, ChatError::Disabled),
        ] {
            assert_eq!(
                map_user_input_error(HostBridgeError::rejected(code)),
                expected
            );
        }
        assert_eq!(
            map_user_input_error(HostBridgeError::new(
                super::super::host_domain::HostBridgeErrorKind::Protocol
            )),
            ChatError::OrchestrationUnavailable,
        );
    }

    #[cfg(target_os = "macos")]
    async fn prepare_v2_turn_outbox(
        label: &str,
    ) -> (
        std::path::PathBuf,
        DatabaseWorker,
        PendingConversation,
        ClaimedOutbox,
        Uuid,
    ) {
        let root = std::env::temp_dir().join(format!("yijie-{label}-{}", Uuid::now_v7()));
        let project_path = root.join("project");
        fs::create_dir_all(&project_path).unwrap();
        let selection = native_project::create_selection(&project_path)
            .unwrap()
            .unwrap();
        let database = DatabaseWorker::start(
            root.join("chat"),
            super::super::database::ChatScope::new(
                Uuid::now_v7().to_string(),
                Uuid::now_v7().to_string(),
            )
            .unwrap(),
            Box::new(TestKeyStore),
            Box::new(TestKeyStore),
        )
        .unwrap();
        let project = database
            .register_project(selection.canonical_path, selection.bookmark)
            .await
            .unwrap();
        let attachment = crate::chat::attachment::prepare_bytes(
            "idempotent.txt".to_owned(),
            b"bounded idempotent context".to_vec(),
            unix_seconds().unwrap(),
        )
        .unwrap();
        let attachment_id = attachment.id;
        database
            .store_attachments(vec![attachment], 1, DraftTarget::New)
            .await
            .unwrap();
        let pending = database
            .create_session_and_enqueue_multimodal(
                Uuid::parse_str(&project.id).unwrap(),
                vec![
                    DraftContentBlock::Text("inspect the attachment".to_owned()),
                    DraftContentBlock::File(attachment_id),
                ],
                Uuid::now_v7(),
                1,
            )
            .await
            .unwrap();
        let now = unix_seconds().unwrap();
        let create = database
            .claim_next_conversation_outbox(now, OUTBOX_LEASE_SECONDS)
            .await
            .unwrap()
            .unwrap();
        let public_task_id = Uuid::now_v7();
        database
            .bind_public_task(create.operation_id, public_task_id, now)
            .await
            .unwrap();
        database
            .reschedule_outbox(create.operation_id, now)
            .await
            .unwrap();
        let create = database
            .claim_next_conversation_outbox(now.max(unix_seconds().unwrap()), OUTBOX_LEASE_SECONDS)
            .await
            .unwrap()
            .unwrap();
        let agent_session_id = Uuid::now_v7();
        database
            .bind_host_session_and_enqueue_turn(
                create.operation_id,
                public_task_id,
                agent_session_id,
                Uuid::now_v7(),
            )
            .await
            .unwrap();
        let turn = database
            .claim_next_conversation_outbox(now.max(unix_seconds().unwrap()), OUTBOX_LEASE_SECONDS)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(turn.operation_id, pending.turn_operation_id);
        assert_eq!(
            database.start_turn_payload_version(turn.operation_id).await,
            Ok(2)
        );
        (root, database, pending, turn, agent_session_id)
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn background_preserves_local_failure_without_inventing_runtime_completion() {
        let (root, database, pending, turn, _agent_session_id) =
            prepare_v2_turn_outbox("feat134-failed-turn-recovery").await;
        database.fail_outbox(turn.operation_id).await.unwrap();
        let application = ConversationApplication::new_offline(database.clone());

        let outcome = application.run_background_once().await.unwrap();
        assert_eq!(outcome, CoordinatorOutcome::Idle);
        let snapshot = database
            .load_feat134_history_snapshot(
                pending.session_id,
                None,
                HistoryReadOptions::new(Some(20), false),
            )
            .await
            .unwrap();
        assert_eq!(
            snapshot.session.latest_turn_status.as_deref(),
            Some("queued")
        );
        assert_eq!(snapshot.history.turns[0].status, "queued");
        assert!(snapshot.history.turns[0].terminal_at.is_none());
        assert_eq!(
            database
                .local_submissions(pending.session_id, vec![pending.turn_id])
                .await
                .unwrap()[0]
                .status,
            "failed"
        );
        assert_eq!(snapshot.feat134.turns[0].terminal_code, None);
        assert!(!snapshot.feat134.turns[0].v4_authority);
        assert_eq!(
            application.run_background_once().await.unwrap(),
            CoordinatorOutcome::Idle
        );

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn legacy_background_does_not_run_feat134_failed_turn_recovery() {
        let (root, database, pending, turn, _agent_session_id) =
            prepare_v2_turn_outbox("legacy-no-feat134-failed-turn-recovery").await;
        database.fail_outbox(turn.operation_id).await.unwrap();
        let application = ConversationApplication::new_offline(database.clone());

        assert_eq!(
            application.run_background_once().await.unwrap(),
            CoordinatorOutcome::Idle
        );
        let history = database
            .load_history(pending.session_id, None, Some(20))
            .await
            .unwrap();
        assert_eq!(history.turns[0].status, "queued");
        assert_eq!(
            database
                .outbox_state(pending.turn_operation_id)
                .await
                .unwrap(),
            super::super::database::OutboxState::Failed
        );

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    fn http_response(status: &str, headers: &[(&str, &str)], body: &str) -> String {
        let mut response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        for (name, value) in headers {
            response.push_str(name);
            response.push_str(": ");
            response.push_str(value);
            response.push_str("\r\n");
        }
        response.push_str("\r\n");
        response.push_str(body);
        response
    }

    #[cfg(target_os = "macos")]
    fn ready_response(nonce: &str) -> String {
        http_response(
            "200 OK",
            &[
                ("Content-Type", "application/json"),
                ("Cache-Control", "no-store"),
                ("X-Yijie-Host-Instance-Nonce", nonce),
            ],
            r#"{"status":"ready","runtime_state":"ready"}"#,
        )
    }

    #[cfg(target_os = "macos")]
    fn not_ready_response(nonce: &str) -> String {
        http_response(
            "503 Service Unavailable",
            &[
                ("Content-Type", "application/json"),
                ("Cache-Control", "no-store"),
                ("X-Yijie-Host-Instance-Nonce", nonce),
            ],
            r#"{"status":"not_ready","runtime_state":"starting"}"#,
        )
    }

    #[cfg(target_os = "macos")]
    fn json_response(status: &str, body: &str) -> String {
        http_response(
            status,
            &[
                ("Content-Type", "application/json"),
                ("Cache-Control", "no-store"),
            ],
            body,
        )
    }

    #[cfg(target_os = "macos")]
    async fn read_request(stream: &mut tokio::net::TcpStream) -> String {
        let mut bytes = Vec::new();
        let mut buffer = [0_u8; 2048];
        loop {
            let count = stream.read(&mut buffer).await.unwrap();
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..count]);
            let Some(headers_end) = bytes.windows(4).position(|value| value == b"\r\n\r\n") else {
                continue;
            };
            let header_text = std::str::from_utf8(&bytes[..headers_end]).unwrap();
            let content_length = header_text
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length: ")
                        .and_then(|value| value.parse::<usize>().ok())
                })
                .unwrap_or(0);
            if bytes.len() >= headers_end + 4 + content_length {
                break;
            }
        }
        String::from_utf8(bytes).unwrap()
    }

    #[cfg(target_os = "macos")]
    async fn serve_http(responses: Vec<String>) -> (u16, tokio::task::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let mut requests = Vec::with_capacity(responses.len());
            for response in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                requests.push(read_request(&mut stream).await);
                stream.write_all(response.as_bytes()).await.unwrap();
                stream.shutdown().await.unwrap();
            }
            requests
        });
        (port, task)
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn deletion_recovery_only_typed_missing_host_removes_terminal_local_history() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa1";
        for missing in [true, false] {
            let (root, database, pending, turn, _) =
                prepare_v2_turn_outbox("deletion-missing-host").await;
            database.fail_outbox(turn.operation_id).await.unwrap();
            database.call(move |repo| {
                repo.connection.execute("UPDATE chat_turns SET status='completed',submission_status='submitted' WHERE id=?1",
                    [pending.turn_id.to_string()]).map_err(|_| ChatError::DatabaseUnavailable)?;
                Ok(())
            }).await.unwrap();
            let token_directory = root.join("host");
            fs::create_dir(&token_directory).unwrap();
            fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
            let token_path = token_directory.join("api-token");
            fs::write(&token_path, "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE\n").unwrap();
            fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
            let body = if missing {
                r#"{"error":{"code":"session_not_found","message":"agent session was not found"}}"#
            } else {
                r#"{"code":"not_found"}"#
            };
            let (port, server) = serve_http(vec![
                ready_response(NONCE),
                json_response("404 Not Found", body),
            ])
            .await;
            let application = ConversationApplication::new(
                database.clone(),
                Arc::new(
                    HostBridge::from_connection(HostConnection {
                        port,
                        token_path,
                        instance_nonce: NONCE.into(),
                    })
                    .unwrap(),
                ),
                Arc::new(FixedPublicTaskControlPlane::new([])),
            );
            let now = unix_seconds().unwrap();
            let operation = Uuid::now_v7();
            application
                .begin_session_deletion(pending.session_id, operation)
                .await
                .unwrap();
            let claimed = database
                .claim_next_deletion(now + 1, 30)
                .await
                .unwrap()
                .unwrap();
            let result = application.drive_cleanup(claimed, now + 1).await.unwrap();
            if missing {
                assert!(
                    matches!(result, CoordinatorOutcome::CleanupHistoryRemoved(ref receipt)
                    if receipt.outcome_code == "local_history_deleted" && receipt.runtime_state == CleanupSurfaceState::Incomplete)
                );
            } else {
                assert!(matches!(
                    result,
                    CoordinatorOutcome::CleanupRetryScheduled { .. }
                ));
            }
            assert_eq!(
                database
                    .list_sessions(None, None)
                    .await
                    .unwrap()
                    .sessions
                    .is_empty(),
                missing
            );
            assert_eq!(server.await.unwrap().len(), 2);
            drop(application);
            drop(database);
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat134_v2_first_claim_starts_same_operation_once_without_resume() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa1";
        const TOKEN: &str = "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE";
        let (root, database, pending, claimed, agent_session_id) =
            prepare_v2_turn_outbox("feat134-first-claim-direct-start").await;
        let runtime_turn_id = Uuid::now_v7();
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, format!("{TOKEN}\n")).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let (port, server) = serve_http(vec![
            ready_response(NONCE),
            json_response(
                "202 Accepted",
                &serde_json::json!({"turn_id": runtime_turn_id}).to_string(),
            ),
        ])
        .await;
        let application = ConversationApplication::new_with_artifacts_v4(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.to_owned(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );

        assert_eq!(
            application
                .dispatch_turn(claimed, unix_seconds().unwrap(), 1)
                .await
                .unwrap(),
            DispatchOutcome::TurnAccepted {
                session_id: pending.session_id
            }
        );
        let active = database
            .active_turn_context(pending.session_id)
            .await
            .unwrap();
        assert_eq!(active.runtime_turn_id, runtime_turn_id);
        assert_eq!(
            database
                .outbox_state(pending.turn_operation_id)
                .await
                .unwrap(),
            super::super::database::OutboxState::Inflight
        );

        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].starts_with("GET /readyz HTTP/1.1"));
        assert!(requests[1].starts_with(&format!(
            "POST /v2/agent-sessions/{agent_session_id}/turns HTTP/1.1"
        )));
        let turn_request: serde_json::Value =
            serde_json::from_str(requests[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(
            turn_request["operation_id"],
            pending.turn_operation_id.to_string()
        );

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat134_first_claim_turn_active_fails_without_binding_or_retry() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa7";
        const TOKEN: &str = "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE";
        let (root, database, pending, claimed, agent_session_id) =
            prepare_v2_turn_outbox("feat134-first-attempt-active-resume").await;
        assert_eq!(claimed.attempt_count, 1);
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, format!("{TOKEN}\n")).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let (port, server) = serve_http(vec![
            ready_response(NONCE),
            json_response(
                "409 Conflict",
                r#"{"error":{"code":"turn_active","message":"active"}}"#,
            ),
        ])
        .await;
        let application = ConversationApplication::new_with_artifacts_v4(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.to_owned(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );

        assert_eq!(
            application
                .dispatch_turn(claimed, unix_seconds().unwrap(), 1)
                .await
                .unwrap(),
            DispatchOutcome::TurnSubmissionFailed {
                operation_id: pending.turn_operation_id,
                session_id: pending.session_id,
                turn_id: pending.turn_id,
            }
        );
        assert_eq!(
            database
                .outbox_state(pending.turn_operation_id)
                .await
                .unwrap(),
            super::super::database::OutboxState::Failed
        );
        let history = database
            .load_history(pending.session_id, None, Some(20))
            .await
            .unwrap();
        assert_eq!(history.turns[0].status, "queued");
        assert!(history.turns[0].terminal_at.is_none());
        assert_eq!(
            database
                .local_submissions(pending.session_id, vec![pending.turn_id])
                .await
                .unwrap()[0]
                .status,
            "failed"
        );
        assert_eq!(history.turns[0].runtime_turn_id, None);

        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].starts_with(&format!(
            "POST /v2/agent-sessions/{agent_session_id}/turns HTTP/1.1"
        )));
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.starts_with(&format!(
                    "POST /v2/agent-sessions/{agent_session_id}/turns HTTP/1.1"
                )))
                .count(),
            1
        );

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat134_first_claim_session_not_usable_suspends_without_replay() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa8";
        const TOKEN: &str = "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE";
        let (root, database, pending, claimed, agent_session_id) =
            prepare_v2_turn_outbox("feat134-first-claim-session-not-usable").await;
        assert_eq!(claimed.attempt_count, 1);
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, format!("{TOKEN}\n")).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let (port, server) = serve_http(vec![
            ready_response(NONCE),
            json_response(
                "409 Conflict",
                r#"{"error":{"code":"session_not_usable","message":"pending"}}"#,
            ),
        ])
        .await;
        let application = ConversationApplication::new_with_artifacts_v4(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.to_owned(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );

        assert_eq!(
            application
                .dispatch_turn(claimed, unix_seconds().unwrap(), 1)
                .await
                .unwrap(),
            DispatchOutcome::TurnSubmissionUncertain {
                operation_id: pending.turn_operation_id,
                session_id: pending.session_id,
                turn_id: pending.turn_id,
            }
        );
        assert_eq!(
            database
                .outbox_state(pending.turn_operation_id)
                .await
                .unwrap(),
            super::super::database::OutboxState::Inflight
        );
        let history = database
            .load_history(pending.session_id, None, Some(20))
            .await
            .unwrap();
        assert_eq!(history.turns[0].status, "queued");
        assert_eq!(history.turns[0].runtime_turn_id, None);

        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.starts_with(&format!(
                    "POST /v2/agent-sessions/{agent_session_id}/turns HTTP/1.1"
                )))
                .count(),
            1
        );

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat134_reclaimed_v2_turn_replays_same_operation_once_without_resume() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa6";
        const TOKEN: &str = "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE";
        let (root, database, pending, original_claim, agent_session_id) =
            prepare_v2_turn_outbox("feat134-reclaimed-active-resume").await;
        let reclaim_at = unix_seconds().unwrap() + OUTBOX_LEASE_SECONDS + 1;
        let reclaimed = database
            .claim_next_conversation_outbox(reclaim_at, OUTBOX_LEASE_SECONDS)
            .await
            .unwrap()
            .expect("expired v2 turn lease is reclaimed");
        assert_eq!(reclaimed.operation_id, original_claim.operation_id);
        assert_eq!(reclaimed.attempt_count, original_claim.attempt_count + 1);

        let runtime_turn_id = Uuid::now_v7();
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, format!("{TOKEN}\n")).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let (port, server) = serve_http(vec![
            ready_response(NONCE),
            json_response(
                "202 Accepted",
                &serde_json::json!({"turn_id": runtime_turn_id}).to_string(),
            ),
        ])
        .await;
        let application = ConversationApplication::new_with_artifacts_v4(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.to_owned(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );

        assert_eq!(
            application
                .dispatch_turn(reclaimed, reclaim_at, 1)
                .await
                .unwrap(),
            DispatchOutcome::TurnAccepted {
                session_id: pending.session_id
            }
        );
        let active_context = database
            .active_turn_context(pending.session_id)
            .await
            .unwrap();
        assert_eq!(active_context.runtime_turn_id, runtime_turn_id);
        assert_eq!(
            database
                .outbox_state(pending.turn_operation_id)
                .await
                .unwrap(),
            super::super::database::OutboxState::Inflight
        );

        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].starts_with("GET /readyz HTTP/1.1"));
        assert!(requests[1].starts_with(&format!(
            "POST /v2/agent-sessions/{agent_session_id}/turns HTTP/1.1"
        )));
        let replay_request: serde_json::Value =
            serde_json::from_str(requests[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(
            replay_request["operation_id"],
            pending.turn_operation_id.to_string()
        );

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat132_invalid_accepted_response_suspends_without_binding_or_replay() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa4";
        const TOKEN: &str = "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE";
        let (root, database, pending, claimed, agent_session_id) =
            prepare_v2_turn_outbox("feat134-reconcile-active-turn").await;
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, format!("{TOKEN}\n")).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let (port, server) = serve_http(vec![
            ready_response(NONCE),
            json_response("202 Accepted", r#"{"turn_id":"#),
        ])
        .await;
        let application = ConversationApplication::new_with_artifacts_v4(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.to_owned(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );

        assert_eq!(
            application
                .dispatch_turn(claimed, unix_seconds().unwrap(), 1)
                .await
                .unwrap(),
            DispatchOutcome::TurnSubmissionUncertain {
                operation_id: pending.turn_operation_id,
                session_id: pending.session_id,
                turn_id: pending.turn_id,
            }
        );
        assert_eq!(
            database
                .outbox_state(pending.turn_operation_id)
                .await
                .unwrap(),
            super::super::database::OutboxState::Inflight
        );
        let history = database
            .load_history(pending.session_id, None, Some(20))
            .await
            .unwrap();
        assert_eq!(history.turns[0].status, "queued");
        assert_eq!(history.turns[0].runtime_turn_id, None);

        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.starts_with(&format!(
                    "POST /v2/agent-sessions/{agent_session_id}/turns HTTP/1.1"
                )))
                .count(),
            1
        );
        assert!(!requests.iter().any(|request| request.starts_with(&format!(
            "GET /v1/agent-sessions/{agent_session_id} HTTP/1.1"
        ))));

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat134_transport_after_direct_start_suspends_without_replay() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa5";
        const TOKEN: &str = "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE";
        let (root, database, pending, claimed, agent_session_id) =
            prepare_v2_turn_outbox("feat134-reconcile-unresolved-turn").await;
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, format!("{TOKEN}\n")).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let (port, server) = serve_http(vec![ready_response(NONCE), String::new()]).await;
        let application = ConversationApplication::new_with_artifacts_v4(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.to_owned(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );

        assert_eq!(
            application
                .dispatch_turn(claimed, unix_seconds().unwrap(), 1)
                .await
                .unwrap(),
            DispatchOutcome::TurnSubmissionUncertain {
                operation_id: pending.turn_operation_id,
                session_id: pending.session_id,
                turn_id: pending.turn_id,
            }
        );
        assert_eq!(
            database
                .outbox_state(pending.turn_operation_id)
                .await
                .unwrap(),
            super::super::database::OutboxState::Inflight
        );
        let history = database
            .load_history(pending.session_id, None, Some(20))
            .await
            .unwrap();
        assert_eq!(history.turns[0].status, "queued");
        assert_eq!(history.turns[0].runtime_turn_id, None);
        assert_eq!(
            application.run_background_once().await.unwrap(),
            CoordinatorOutcome::Idle
        );

        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.starts_with(&format!(
                    "POST /v2/agent-sessions/{agent_session_id}/turns HTTP/1.1"
                )))
                .count(),
            1
        );

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat134_direct_start_not_ready_fails_once_without_turn_post() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa2";
        const TOKEN: &str = "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE";
        let (root, database, pending, claimed, _agent_session_id) =
            prepare_v2_turn_outbox("feat134-resume-not-ready").await;
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, format!("{TOKEN}\n")).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let (port, server) = serve_http(vec![not_ready_response(NONCE)]).await;
        let application = ConversationApplication::new_with_artifacts_v4(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.to_owned(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );

        assert_eq!(
            application
                .dispatch_turn(claimed, unix_seconds().unwrap(), 1)
                .await
                .unwrap(),
            DispatchOutcome::TurnSubmissionFailed {
                operation_id: pending.turn_operation_id,
                session_id: pending.session_id,
                turn_id: pending.turn_id,
            }
        );
        assert_eq!(
            database
                .outbox_state(pending.turn_operation_id)
                .await
                .unwrap(),
            super::super::database::OutboxState::Failed
        );
        let history = database
            .load_history(pending.session_id, None, Some(20))
            .await
            .unwrap();
        assert_eq!(history.turns[0].status, "queued");
        assert!(history.turns[0].terminal_at.is_none());
        assert_eq!(
            database
                .local_submissions(pending.session_id, vec![pending.turn_id])
                .await
                .unwrap()[0]
                .status,
            "failed"
        );
        assert_eq!(history.turns[0].runtime_turn_id, None);
        assert_eq!(history.turns[0].reasoning_status, "pending");
        assert_eq!(
            application.dispatch_next().await.unwrap(),
            DispatchOutcome::Idle
        );
        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].starts_with("GET /readyz HTTP/1.1"));
        assert!(!requests[0].contains("/turns"));

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat134_reclaimed_session_not_usable_suspends_without_retry() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa3";
        const TOKEN: &str = "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE";
        let (root, database, pending, original_claim, agent_session_id) =
            prepare_v2_turn_outbox("feat134-reclaimed-session-not-usable").await;
        let reclaim_at = unix_seconds().unwrap() + OUTBOX_LEASE_SECONDS + 1;
        let reclaimed = database
            .claim_next_conversation_outbox(reclaim_at, OUTBOX_LEASE_SECONDS)
            .await
            .unwrap()
            .expect("expired v2 turn lease is reclaimed");
        assert_eq!(reclaimed.operation_id, original_claim.operation_id);
        assert_eq!(reclaimed.attempt_count, original_claim.attempt_count + 1);
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, format!("{TOKEN}\n")).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let (port, server) = serve_http(vec![
            ready_response(NONCE),
            json_response(
                "409 Conflict",
                r#"{"error":{"code":"session_not_usable","message":"pending"}}"#,
            ),
        ])
        .await;
        let application = ConversationApplication::new_with_artifacts_v4(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.to_owned(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );

        assert_eq!(
            application
                .dispatch_turn(reclaimed, reclaim_at, 1)
                .await
                .unwrap(),
            DispatchOutcome::TurnSubmissionUncertain {
                operation_id: pending.turn_operation_id,
                session_id: pending.session_id,
                turn_id: pending.turn_id,
            }
        );
        assert_eq!(
            database
                .outbox_state(pending.turn_operation_id)
                .await
                .unwrap(),
            super::super::database::OutboxState::Inflight
        );
        let history = database
            .load_history(pending.session_id, None, Some(20))
            .await
            .unwrap();
        assert_eq!(history.turns[0].status, "queued");
        assert_eq!(history.turns[0].runtime_turn_id, None);
        assert_eq!(history.turns[0].reasoning_status, "pending");
        assert_eq!(
            application.dispatch_next().await.unwrap(),
            DispatchOutcome::Idle
        );
        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].starts_with("GET /readyz HTTP/1.1"));
        assert!(requests[1].starts_with(&format!(
            "POST /v2/agent-sessions/{agent_session_id}/turns HTTP/1.1"
        )));
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.starts_with(&format!(
                    "POST /v2/agent-sessions/{agent_session_id}/turns HTTP/1.1"
                )))
                .count(),
            1
        );

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat132_legacy_active_row_cannot_be_promoted_or_closed_by_missing_stream() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa4";
        const TOKEN: &str = "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE";
        let (root, database, pending, turn, _) =
            prepare_v2_turn_outbox("feat132-legacy-active").await;
        let runtime_turn_id = Uuid::now_v7();
        database
            .suspend_started_turn_retry(turn.operation_id, runtime_turn_id)
            .await
            .unwrap();
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, format!("{TOKEN}\n")).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let application = ConversationApplication::new_with_artifacts_v4(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port: 9,
                    token_path,
                    instance_nonce: NONCE.into(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );
        assert_eq!(
            application.stream_active_turn(pending.session_id).await,
            Err(ChatError::OrchestrationUnavailable)
        );
        assert_eq!(
            database
                .active_turn_context(pending.session_id)
                .await
                .unwrap()
                .runtime_turn_id,
            runtime_turn_id
        );
        assert_eq!(
            database.outbox_state(turn.operation_id).await.unwrap(),
            super::super::database::OutboxState::Inflight
        );
        assert!(database
            .native_views(pending.session_id, vec![pending.turn_id])
            .await
            .unwrap()
            .is_empty());
        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn v2_invalid_accepted_response_keeps_original_operation_uncertain_without_repost() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fb0";
        const TOKEN: &str = "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE";
        let (root, database, pending, claimed, _agent_session_id) =
            prepare_v2_turn_outbox("feat127-invalid-accepted-response").await;
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, format!("{TOKEN}\n")).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let (port, server) = serve_http(vec![
            ready_response(NONCE),
            json_response("202 Accepted", r#"{"turn_id":"#),
        ])
        .await;
        let application = ConversationApplication::new(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.to_owned(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );

        database
            .reschedule_outbox(claimed.operation_id, unix_seconds().unwrap())
            .await
            .unwrap();
        assert_eq!(
            application.dispatch_next().await.unwrap(),
            DispatchOutcome::TurnSubmissionUncertain {
                operation_id: pending.turn_operation_id,
                session_id: pending.session_id,
                turn_id: pending.turn_id,
            }
        );
        assert_eq!(
            application.dispatch_next().await.unwrap(),
            DispatchOutcome::Idle
        );
        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests.iter().filter(|r| r.starts_with("POST ")).count(),
            1
        );
        let body = requests[1].split("\r\n\r\n").nth(1).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(body).unwrap()["operation_id"],
            pending.turn_operation_id.to_string()
        );
        assert_eq!(
            database
                .local_submissions(pending.session_id, vec![pending.turn_id])
                .await
                .unwrap()[0]
                .status,
            "uncertain"
        );

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn v2_turn_operation_conflict_is_not_retried() {
        let (root, database, pending, _claimed, _agent_session_id) =
            prepare_v2_turn_outbox("feat127-turn-operation-conflict").await;
        let application = ConversationApplication::new_offline(database.clone());
        assert_eq!(
            application
                .finish_turn_dispatch(
                    unix_seconds().unwrap(),
                    2,
                    pending.turn_operation_id,
                    pending.session_id,
                    Err(HostBridgeError::rejected(
                        HostErrorCode::TurnOperationConflict,
                    )),
                )
                .await
                .unwrap(),
            DispatchOutcome::TurnSubmissionFailed {
                operation_id: pending.turn_operation_id,
                session_id: pending.session_id,
                turn_id: pending.turn_id,
            }
        );
        assert_eq!(
            database
                .outbox_state(pending.turn_operation_id)
                .await
                .unwrap(),
            super::super::database::OutboxState::Failed
        );

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn v2_turn_active_never_binds_an_unrelated_runtime_turn() {
        let (root, database, pending, _claimed, _agent_session_id) =
            prepare_v2_turn_outbox("feat127-turn-active").await;
        let application = ConversationApplication::new_offline(database.clone());
        assert_eq!(
            application
                .finish_turn_dispatch(
                    unix_seconds().unwrap(),
                    2,
                    pending.turn_operation_id,
                    pending.session_id,
                    Err(HostBridgeError::rejected(HostErrorCode::TurnActive)),
                )
                .await
                .unwrap(),
            DispatchOutcome::TurnSubmissionFailed {
                operation_id: pending.turn_operation_id,
                session_id: pending.session_id,
                turn_id: pending.turn_id,
            }
        );
        assert_eq!(
            database
                .outbox_state(pending.turn_operation_id)
                .await
                .unwrap(),
            super::super::database::OutboxState::Failed
        );

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    fn s10p3_access_claim_summary(encoded: &str) -> serde_json::Value {
        fn decode_base64url(value: &str) -> Vec<u8> {
            let mut output = Vec::with_capacity(value.len() * 3 / 4);
            let mut accumulator = 0_u32;
            let mut bits = 0_u8;
            for byte in value.bytes() {
                let digit = match byte {
                    b'A'..=b'Z' => byte - b'A',
                    b'a'..=b'z' => byte - b'a' + 26,
                    b'0'..=b'9' => byte - b'0' + 52,
                    b'-' => 62,
                    b'_' => 63,
                    _ => panic!("invalid base64url token segment"),
                };
                accumulator = (accumulator << 6) | u32::from(digit);
                bits += 6;
                if bits >= 8 {
                    bits -= 8;
                    output.push((accumulator >> bits) as u8);
                    accumulator &= (1_u32 << bits).saturating_sub(1);
                }
            }
            output
        }

        let mut segments = encoded.split('.');
        let _header = segments.next().expect("JWT header");
        let claims = segments.next().expect("JWT claims");
        assert!(segments.next().is_some());
        assert!(segments.next().is_none());
        let claims: serde_json::Value =
            serde_json::from_slice(&decode_base64url(claims)).expect("JWT claims JSON");
        serde_json::json!({
            "iss": claims.get("iss"),
            "sub": claims.get("sub"),
            "aud": claims.get("aud"),
            "iat": claims.get("iat"),
            "nbf": claims.get("nbf"),
            "exp": claims.get("exp"),
        })
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    #[ignore = "S10P3 local integration: requires the explicit S10E synthetic API/identity profile"]
    async fn s10p3_real_desktop_rust_path_binds_public_task_before_host_and_retains_public_row() {
        const OWNER: &str = "12500000-0000-4000-8000-000000000001";
        const TENANT: &str = "12500000-0000-4000-8000-100000000001";
        const TOKEN: &str = "DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD";

        assert_eq!(
            std::env::var("YIJIE_FEAT126_S10P3_REAL_MAIN_CHAIN").as_deref(),
            Ok("true")
        );
        let config = NativeAuthConfig::from_environment()
            .expect("native auth configuration")
            .expect("native auth enabled");
        let oidc = OidcClient::new(config.clone()).expect("OIDC client");
        let tokens = synthetic_authorization_code_tokens(&oidc)
            .await
            .expect("synthetic authorization-code and PKCE login");
        let claims = s10p3_access_claim_summary(tokens.access_token.expose());
        assert_eq!(
            claims["iss"],
            serde_json::json!("https://localhost:8443/realms/yijie-local")
        );
        assert_eq!(claims["sub"], serde_json::json!(OWNER));
        assert!(
            claims["aud"] == serde_json::json!("https://api.yijie.ai")
                || claims["aud"] == serde_json::json!(["https://api.yijie.ai"]),
            "content-free access claim summary: {claims}"
        );
        assert!(claims["iat"].is_number());
        assert!(claims["nbf"].is_number());
        assert!(claims["exp"].is_number());
        let native_auth = NativeAuthRuntime::from_test_oidc_tokens(config, oidc, tokens)
            .await
            .expect("native auth runtime");
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let projection = native_auth
            .chat_projection(TENANT, now)
            .await
            .expect("real capability projection");
        assert!(projection
            .capabilities
            .iter()
            .any(|value| value == "task.create"));

        let root = std::env::temp_dir().join(format!("yijie-s10p3-real-{}", Uuid::now_v7()));
        let project_path = root.join("synthetic-project");
        let host_directory = root.join("host");
        fs::create_dir_all(&project_path).unwrap();
        fs::create_dir(&host_directory).unwrap();
        fs::set_permissions(&host_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = host_directory.join("api-token");
        fs::write(&token_path, format!("{TOKEN}\n")).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let selection = native_project::create_selection(&project_path)
            .unwrap()
            .unwrap();
        let database = DatabaseWorker::start(
            root.join("chat"),
            super::super::database::ChatScope::new(OWNER.to_owned(), TENANT.to_owned()).unwrap(),
            Box::new(TestKeyStore),
            Box::new(TestKeyStore),
        )
        .unwrap();
        let project = database
            .register_project(selection.canonical_path, selection.bookmark)
            .await
            .unwrap();
        let provider = Arc::new(
            super::super::public_tasks::NativePublicTaskControlPlane::new(
                native_auth,
                Uuid::parse_str(OWNER).unwrap(),
                Uuid::parse_str(TENANT).unwrap(),
            ),
        );
        let application = ConversationApplication::new(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port: 9,
                    token_path,
                    instance_nonce: "019fbd88-cbc3-7bf1-934d-7b05cd693f98".to_owned(),
                })
                .unwrap(),
            ),
            provider,
        );
        let operation_id = Uuid::now_v7();
        let pending = application
            .create_local_session(
                Some(Uuid::parse_str(&project.id).unwrap()),
                "S10P3 synthetic local-only canary".to_owned(),
                operation_id,
                projection.authorization_revision,
            )
            .await
            .unwrap();
        assert_eq!(
            application.dispatch_next().await.unwrap(),
            DispatchOutcome::ControlPlaneChanged(PublicTaskControlPlaneStatus {
                session_id: pending.session_id,
                state: PublicTaskBindingState::Bound,
                issue_code: None,
                host_session_bound: false,
            })
        );
        assert_eq!(
            application
                .public_task_control_plane_status(pending.session_id)
                .await
                .unwrap()
                .state,
            PublicTaskBindingState::Bound
        );

        let delete_operation = Uuid::now_v7();
        application
            .begin_session_deletion(pending.session_id, delete_operation)
            .await
            .unwrap();
        assert!(matches!(
            application.run_background_once().await.unwrap(),
            CoordinatorOutcome::CleanupComplete(_)
        ));
        assert!(application
            .list_sessions(None, None)
            .await
            .unwrap()
            .sessions
            .is_empty());
        assert_eq!(
            application
                .public_task_control_plane_status(pending.session_id)
                .await,
            Err(ChatError::NotFound)
        );

        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat158_native_observers_capture_overlapping_sessions() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa6";
        for initially_discovered in [1, 2] {
            let (root, database, first, _, first_host) =
                prepare_v2_turn_outbox("feat158-normal-overlap").await;
            let first_runtime = Uuid::now_v7();
            database
                .accept_native_turn(first.turn_operation_id, first_runtime, NONCE.into())
                .await
                .unwrap();
            let first_session = first.session_id;
            let project = database
                .call(move |r| Ok(r.session_summary(first_session)?.project_id.unwrap()))
                .await
                .unwrap();
            let second = database
                .create_session_and_enqueue_multimodal(
                    project,
                    vec![DraftContentBlock::Text("second ordinary report".into())],
                    Uuid::now_v7(),
                    1,
                )
                .await
                .unwrap();
            let now = unix_seconds().unwrap();
            let create = database
                .claim_next_conversation_outbox(now, OUTBOX_LEASE_SECONDS)
                .await
                .unwrap()
                .unwrap();
            let task = Uuid::now_v7();
            database
                .bind_public_task(create.operation_id, task, now)
                .await
                .unwrap();
            database
                .reschedule_outbox(create.operation_id, now)
                .await
                .unwrap();
            let create = database
                .claim_next_conversation_outbox(now, OUTBOX_LEASE_SECONDS)
                .await
                .unwrap()
                .unwrap();
            let second_host = Uuid::now_v7();
            database
                .bind_host_session_and_enqueue_turn(
                    create.operation_id,
                    task,
                    second_host,
                    Uuid::now_v7(),
                )
                .await
                .unwrap();
            let turn = database
                // Binding enqueues this turn with its own current timestamp.
                // Under full-suite SQLCipher load, setup can cross a second;
                // claiming with the pre-binding clock correctly yields None.
                .claim_next_conversation_outbox(unix_seconds().unwrap(), OUTBOX_LEASE_SECONDS)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(turn.operation_id, second.turn_operation_id);
            database
                .accept_native_turn(turn.operation_id, Uuid::now_v7(), NONCE.into())
                .await
                .unwrap();
            let mut responses = std::collections::BTreeMap::new();
            for (pending, host_id) in [(&first, first_host), (&second, second_host)] {
                let context = database
                    .active_turn_context(pending.session_id)
                    .await
                    .unwrap();
                let stream = Uuid::now_v7();
                let native_turn = context.runtime_turn_id;
                let item = |kind: &str, text: &str| serde_json::json!({"id":format!("{host_id}-{kind}"),"type":kind,"text":text,"availability":"available"});
                let mut start = String::new();
                let mut end = String::new();
                for (index, (method, payload)) in [
                    ("turn/started",serde_json::json!({"turn":{"id":native_turn,"status":"inProgress","items":[],"itemsComplete":false}})),
                    ("item/started",serde_json::json!({"item":item("userMessage","ordinary input")})),
                    ("item/completed",serde_json::json!({"item":item("userMessage","ordinary input")})),
                    ("item/started",serde_json::json!({"item":item("agentMessage","")})),
                    ("item/completed",serde_json::json!({"item":item("agentMessage","ordinary final")})),
                    ("turn/completed",serde_json::json!({"turn":{"id":native_turn,"status":"completed","items":[],"itemsComplete":false}})),
                ].into_iter().enumerate() {
                    let sequence=index+1;
                    let mut n=serde_json::json!({"source":"runtime_notification","method":method,"threadId":context.codex_thread_id,"turnId":native_turn,"availability":"available"});
                    for (k,v) in payload.as_object().unwrap() {n[k]=v.clone();}
                    let event=serde_json::json!({"schema_version":13,"event_id":Uuid::now_v7(),"stream_id":stream,"sequence":sequence,"occurred_at":"2026-10-17T00:00:00Z","task_id":context.task_id,"agent_session_id":host_id,"codex_thread_id":context.codex_thread_id,"turn_id":native_turn,"event_type":"native.notification","terminal":method=="turn/completed","payload":{"native":n}});
                    let message=format!("id: {stream}:{sequence}\nevent: native.notification\ndata: {event}\n\n");
                    if method=="turn/completed" {end.push_str(&message);} else {start.push_str(&message);}
                }
                let headers=format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Accel-Buffering: no\r\nX-Yijie-Event-Schema-Version: 13\r\nX-Yijie-Event-Stream-ID: {stream}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",start.len()+end.len());
                responses.insert(host_id.to_string(), (headers + &start, end));
            }
            let token_directory = root.join("host");
            fs::create_dir(&token_directory).unwrap();
            fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
            let token_path = token_directory.join("api-token");
            fs::write(&token_path, "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF").unwrap();
            fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = tokio::spawn(async move {
                let mut held: Vec<(tokio::net::TcpStream, String)> = Vec::new();
                let mut timely = true;
                let mut opened = 0;
                while opened < 2 {
                    let accepted =
                        tokio::time::timeout(Duration::from_secs(2), listener.accept()).await;
                    if accepted.is_err() && !held.is_empty() {
                        // On a regression, still finish the first ordinary HTTP
                        // response so the test exits without aborting any process.
                        timely = false;
                        for (mut stream, end) in held.drain(..) {
                            stream.write_all(end.as_bytes()).await.unwrap();
                            stream.shutdown().await.unwrap();
                        }
                        continue;
                    }
                    let (mut connection, _) = accepted.unwrap().unwrap();
                    let request = read_request(&mut connection).await;
                    if request.starts_with("GET /readyz ") {
                        connection
                            .write_all(ready_response(NONCE).as_bytes())
                            .await
                            .unwrap();
                        connection.shutdown().await.unwrap();
                        continue;
                    }
                    let id = responses
                        .keys()
                        .find(|id| request.starts_with(&format!("GET /v13/agent-sessions/{id}/")))
                        .unwrap()
                        .clone();
                    let (start, end) = responses.remove(&id).unwrap();
                    connection.write_all(start.as_bytes()).await.unwrap();
                    held.push((connection, end));
                    opened += 1;
                }
                for (mut stream, end) in held {
                    stream.write_all(end.as_bytes()).await.unwrap();
                    stream.shutdown().await.unwrap();
                }
                timely
            });
            let application = ConversationApplication::new(
                database.clone(),
                Arc::new(
                    HostBridge::from_connection(HostConnection {
                        port,
                        token_path,
                        instance_nonce: NONCE.into(),
                    })
                    .unwrap(),
                ),
                Arc::new(FixedPublicTaskControlPlane::new([])),
            );
            let sessions = [first.session_id, second.session_id];
            application
                .stream_active_sessions_with_projection_sink(
                    sessions[..initially_discovered].to_vec(),
                    &NoopProjectionSink,
                )
                .await
                .unwrap();
            assert!(server.await.unwrap(),"second SSE must be observed before the first turn ends, including sessions discovered after observation began");
            for pending in [&first, &second] {
                let views = database
                    .native_views(pending.session_id, vec![pending.turn_id])
                    .await
                    .unwrap();
                assert_eq!(views[0].items.len(), 2);
                assert!(views[0].terminal_observed);
                assert_eq!(views[0].status.as_deref(), Some("completed"));
                assert_eq!(views[0].diagnostic, None);
                assert_eq!(
                    views[0].items[0].item.text.as_deref(),
                    Some("ordinary input")
                );
                assert_eq!(
                    views[0].items[1].item.text.as_deref(),
                    Some("ordinary final")
                );
            }
            application
                .stream_active_sessions_with_projection_sink(
                    vec![first.session_id],
                    &NoopProjectionSink,
                )
                .await
                .unwrap();
            drop(application);
            drop(database);
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn market_terminal_releases_native_and_artifact_streams_independently() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa6";
        for mode in ["complete", "eof", "stop"] {
            let (root, database, pending, _, _) =
                prepare_v2_turn_outbox("market-stream-release").await;
            database
                .accept_native_turn(pending.turn_operation_id, Uuid::now_v7(), NONCE.into())
                .await
                .unwrap();
            let context = database
                .active_turn_context(pending.session_id)
                .await
                .unwrap();
            let stream_id = Uuid::now_v7();
            let frame = |sequence, method, value: serde_json::Value| {
                let mut n = serde_json::json!({"source":"runtime_notification","method":method,"threadId":context.codex_thread_id,"turnId":context.runtime_turn_id,"availability":"available"});
                for (key, value) in value.as_object().unwrap() {
                    n[key] = value.clone();
                }
                let event = serde_json::json!({"schema_version":13,"event_id":Uuid::now_v7(),"stream_id":stream_id,"sequence":sequence,"occurred_at":"2026-11-17T06:00:00Z","task_id":context.task_id,"agent_session_id":context.agent_session_id,"codex_thread_id":context.codex_thread_id,"turn_id":context.runtime_turn_id,"event_type":"native.notification","terminal":method=="turn/completed","payload":{"native":n}});
                format!("id: {stream_id}:{sequence}\nevent: native.notification\ndata: {event}\n\n")
            };
            let item = |status| serde_json::json!({"item":{"id":"pending-local-tool","type":"mcpToolCall","status":status,"availability":"partial","mcp":{"server":"yijie_market","tool":"sample","resultKind":"omitted","texts":[],"diagnostics":[]}}});
            let mut native_body = frame(
                1,
                "turn/started",
                serde_json::json!({"turn":{"id":context.runtime_turn_id,"status":"inProgress","items":[],"itemsComplete":false}}),
            ) + &frame(2, "item/started", item("inProgress"))
                + &frame(
                    3,
                    "turn/completed",
                    serde_json::json!({"turn":{"id":context.runtime_turn_id,"status":"interrupted","items":[],"itemsComplete":false}}),
                );
            if mode == "complete" {
                native_body.push_str(&frame(4, "item/completed", item("failed")));
            }
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            let token_directory = root.join("host");
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&token_directory)
                .unwrap();
            let token_path = token_directory.join("api-token");
            {
                use std::io::Write;
                let mut file = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&token_path)
                    .unwrap();
                file.write_all(b"FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF")
                    .unwrap();
            }
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = tokio::spawn(async move {
                async fn chunk(
                    stream: &mut tokio::net::TcpStream,
                    body: &str,
                ) -> std::io::Result<()> {
                    stream
                        .write_all(format!("{:x}\r\n{}\r\n", body.len(), body).as_bytes())
                        .await
                }
                let mut native = None;
                let mut artifact = None;
                while native.is_none() || artifact.is_none() {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let request = read_request(&mut stream).await;
                    if request.starts_with("GET /readyz ") {
                        stream
                            .write_all(ready_response(NONCE).as_bytes())
                            .await
                            .unwrap();
                        stream.shutdown().await.unwrap();
                        continue;
                    }
                    let is_native = request.starts_with("GET /v13/");
                    let version = request
                        .split_whitespace()
                        .nth(1)
                        .unwrap()
                        .split('/')
                        .nth(1)
                        .unwrap()
                        .trim_start_matches('v');
                    let id = if is_native { stream_id } else { Uuid::now_v7() };
                    stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Accel-Buffering: no\r\nX-Yijie-Event-Schema-Version: {version}\r\nX-Yijie-Event-Stream-ID: {id}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
                    chunk(&mut stream, ": heartbeat\n\n").await.unwrap();
                    if is_native {
                        native = Some(stream)
                    } else {
                        artifact = Some(stream)
                    }
                }
                let mut native = native.unwrap();
                let mut artifact = artifact.unwrap();
                chunk(&mut native, &native_body).await.unwrap();
                if mode == "eof" {
                    native.write_all(b"0\r\n\r\n").await.unwrap();
                }
                let mut heartbeat = tokio::time::interval(Duration::from_millis(20));
                let mut byte = [0u8; 1];
                let closed=tokio::time::timeout(Duration::from_secs(2),async {
                    loop {tokio::select! {
                        value=native.read(&mut byte)=>return matches!(value,Ok(0)),
                        _=heartbeat.tick()=>{let _=chunk(&mut artifact,": heartbeat\n\n").await;}
                    }}
                }).await.unwrap_or(false);
                let artifact_closed = matches!(
                    tokio::time::timeout(Duration::from_millis(40), artifact.read(&mut byte)).await,
                    Ok(Ok(0))
                );
                // Finish both normal responses even if a regression retained a
                // socket. No process signals or broken protocol are used.
                let _ = artifact.write_all(b"0\r\n\r\n").await;
                let _ = artifact.shutdown().await;
                if mode != "eof" {
                    let _ = native.write_all(b"0\r\n\r\n").await;
                }
                let _ = native.shutdown().await;
                (closed, artifact_closed)
            });
            let host = Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.into(),
                })
                .unwrap(),
            );
            let mut application = ConversationApplication::new(
                database.clone(),
                host.clone(),
                Arc::new(FixedPublicTaskControlPlane::new([])),
            );
            application.artifact_transfers =
                Some(ArtifactTransferService::new(host, database.clone()));
            let (terminal_tx, terminal_rx) = tokio::sync::oneshot::channel();
            struct Sink(std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>);
            impl TurnProjectionSink for Sink {
                fn publish(&self, _: LiveTurnProjection) -> Result<(), ChatError> {
                    Ok(())
                }
                fn publish_native(
                    &self,
                    view: super::super::native_conversation_generated::NativeConversationView,
                ) -> Result<(), ChatError> {
                    if view.terminal_observed {
                        if let Some(tx) = self.0.lock().unwrap().take() {
                            let _ = tx.send(());
                        }
                    }
                    Ok(())
                }
            }
            let sink = Sink(std::sync::Mutex::new(Some(terminal_tx)));
            let (done_tx, done_rx) = tokio::sync::oneshot::channel();
            let worker = application.clone();
            let task = tokio::spawn(async move {
                let result = worker.stream_native_turn(context, &sink, false).await;
                let _ = done_tx.send(result);
            });
            let (stop, _receiver) = watch::channel(false);
            let mut coordinator = ConversationCoordinator {
                lifecycle: application.lifecycle.clone(),
                stop,
                stopping: application.coordinator_stopping.clone(),
                task: Some(task),
            };
            terminal_rx.await.unwrap();
            if mode == "stop" {
                coordinator.request_stop();
            }
            let result = done_rx.await.unwrap();
            coordinator.wait_stopped().await.unwrap();
            let (closed, artifact_closed) = server.await.unwrap();
            result.unwrap();
            assert!(closed, "native stream remained open in {mode}");
            assert_eq!(
                artifact_closed,
                mode == "stop",
                "artifact ownership changed in {mode}"
            );
            let views = database
                .native_views(pending.session_id, vec![pending.turn_id])
                .await
                .unwrap();
            assert_eq!(views[0].status.as_deref(), Some("interrupted"));
            assert_eq!(
                views[0].items[0].last_method,
                if mode == "complete" {
                    "item/completed"
                } else {
                    "item/started"
                }
            );
            drop(application);
            drop(database);
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn market_terminal_sse_retains_late_item_without_replaying_execution() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa6";
        let (root, database, pending, _, _) =
            prepare_v2_turn_outbox("market-late-native-item").await;
        database
            .accept_native_turn(pending.turn_operation_id, Uuid::now_v7(), NONCE.into())
            .await
            .unwrap();
        let context = database
            .active_turn_context(pending.session_id)
            .await
            .unwrap();
        let stream_id = Uuid::now_v7();
        let frame = |sequence, method, value: serde_json::Value| {
            let mut native = serde_json::json!({"source":"runtime_notification","method":method,"threadId":context.codex_thread_id,"turnId":context.runtime_turn_id,"availability":"available"});
            for (key, value) in value.as_object().unwrap() {
                native[key] = value.clone();
            }
            let event = serde_json::json!({"schema_version":13,"event_id":Uuid::now_v7(),"stream_id":stream_id,"sequence":sequence,"occurred_at":"2026-11-17T04:30:00Z","task_id":context.task_id,"agent_session_id":context.agent_session_id,"codex_thread_id":context.codex_thread_id,"turn_id":context.runtime_turn_id,"event_type":"native.notification","terminal":method=="turn/completed","payload":{"native":native}});
            format!("id: {stream_id}:{sequence}\nevent: native.notification\ndata: {event}\n\n")
        };
        let tool = |status: &str| serde_json::json!({"item":{"id":"ordinary-market-item","type":"mcpToolCall","status":status,"availability":"available","mcp":{"server":"yijie_market","tool":"sample","resultKind":if status=="failed" {"text"} else {"omitted"},"texts":if status=="failed" {serde_json::json!([{"index":0,"text":"普通取消结果：执行结果未确认。"}])} else {serde_json::json!([])},"diagnostics":[]}}});
        let early = frame(
            1,
            "turn/started",
            serde_json::json!({"turn":{"id":context.runtime_turn_id,"status":"inProgress","items":[],"itemsComplete":false}}),
        ) + &frame(2, "item/started", tool("inProgress"))
            + &frame(
                3,
                "turn/completed",
                serde_json::json!({"turn":{"id":context.runtime_turn_id,"status":"interrupted","items":[],"itemsComplete":false}}),
            );
        let late = frame(4, "item/completed", tool("failed"));
        let token_directory = root.join("host");
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&token_directory)
            .unwrap();
        let token_path = token_directory.join("api-token");
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&token_path)
                .unwrap();
            file.write_all(b"FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF")
                .unwrap();
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (terminal_seen, terminal_ready) = tokio::sync::oneshot::channel();
        struct Sink(std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>);
        impl TurnProjectionSink for Sink {
            fn publish(&self, _: LiveTurnProjection) -> Result<(), ChatError> {
                Ok(())
            }
            fn publish_native(
                &self,
                view: super::super::native_conversation_generated::NativeConversationView,
            ) -> Result<(), ChatError> {
                if view.terminal_observed {
                    if let Some(sender) = self.0.lock().unwrap().take() {
                        let _ = sender.send(());
                    }
                }
                Ok(())
            }
        }
        let sink = Sink(std::sync::Mutex::new(Some(terminal_seen)));
        let server = tokio::spawn(async move {
            let (mut readiness, _) = listener.accept().await.unwrap();
            assert!(read_request(&mut readiness)
                .await
                .starts_with("GET /readyz "));
            readiness
                .write_all(ready_response(NONCE).as_bytes())
                .await
                .unwrap();
            readiness.shutdown().await.unwrap();
            let (mut stream, _) = listener.accept().await.unwrap();
            assert!(read_request(&mut stream)
                .await
                .starts_with("GET /v13/agent-sessions/"));
            let headers = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Accel-Buffering: no\r\nX-Yijie-Event-Schema-Version: 13\r\nX-Yijie-Event-Stream-ID: {stream_id}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",early.len()+late.len());
            stream
                .write_all(format!("{headers}{early}").as_bytes())
                .await
                .unwrap();
            let observed_terminal = terminal_ready.await.is_ok();
            // Normal protocol ordering: only send the Item after Native has
            // published the turn terminal. No transport failure is injected.
            let delivered = stream.write_all(late.as_bytes()).await.is_ok();
            let _ = stream.shutdown().await;
            (observed_terminal, delivered)
        });
        let application = ConversationApplication::new(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.into(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );
        let result = application.stream_native_turn(context, &sink, false).await;
        drop(sink);
        let delivery = server.await.unwrap();
        result.unwrap();
        assert_eq!(delivery, (true, true));
        let views = database
            .native_views(pending.session_id, vec![pending.turn_id])
            .await
            .unwrap();
        assert!(views[0].terminal_observed);
        assert_eq!(views[0].status.as_deref(), Some("interrupted"));
        assert_eq!(views[0].items[0].last_method, "item/completed");
        assert_eq!(views[0].items[0].item.status.as_deref(), Some("failed"));
        assert_eq!(views[0].cursor.as_ref().unwrap().sequence, "4");
        assert_eq!(
            database
                .outbox_state(pending.turn_operation_id)
                .await
                .unwrap(),
            super::super::database::OutboxState::Done
        );
        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat132_open_native_stream_dispatches_interrupt_before_terminal() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa6";
        let (root, database, pending, _claimed, agent_session_id) =
            prepare_v2_turn_outbox("feat132-responsive-interrupt").await;
        let runtime_turn_id = Uuid::now_v7();
        database
            .accept_native_turn(pending.turn_operation_id, runtime_turn_id, NONCE.into())
            .await
            .unwrap();
        let context = database
            .active_turn_context(pending.session_id)
            .await
            .unwrap();
        let stream_id = Uuid::now_v7();
        let event = |sequence, method: &str, status: &str| {
            let e = serde_json::json!({"schema_version":13,"event_id":Uuid::now_v7(),"stream_id":stream_id,"sequence":sequence,"occurred_at":"2026-09-09T00:00:00Z","task_id":context.task_id,"agent_session_id":agent_session_id,"codex_thread_id":context.codex_thread_id,"turn_id":runtime_turn_id,"event_type":"native.notification","terminal":method=="turn/completed","payload":{"native":{"source":"runtime_notification","method":method,"threadId":context.codex_thread_id,"turnId":runtime_turn_id,"availability":"available","turn":{"id":runtime_turn_id,"status":status,"items":[],"itemsComplete":false}}}});
            format!("id: {stream_id}:{sequence}\nevent: native.notification\ndata: {e}\n\n")
        };
        let started = event(1, "turn/started", "inProgress");
        let ended = event(2, "turn/completed", "interrupted");
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF").unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (opened, ready) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut readiness, _) = listener.accept().await.unwrap();
            assert!(read_request(&mut readiness)
                .await
                .starts_with("GET /readyz "));
            readiness
                .write_all(ready_response(NONCE).as_bytes())
                .await
                .unwrap();
            readiness.shutdown().await.unwrap();
            let (mut sse, _) = listener.accept().await.unwrap();
            assert!(read_request(&mut sse)
                .await
                .starts_with("GET /v13/agent-sessions/"));
            let headers=format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Accel-Buffering: no\r\nX-Yijie-Event-Schema-Version: 13\r\nX-Yijie-Event-Stream-ID: {stream_id}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",started.len()+ended.len());
            sse.write_all(format!("{headers}{started}").as_bytes())
                .await
                .unwrap();
            opened.send(()).unwrap();
            let received=tokio::time::timeout(Duration::from_secs(2),async {
                loop {
                    let (mut connection, _)=listener.accept().await.unwrap();
                    let request=read_request(&mut connection).await;
                    if request.starts_with("GET /readyz ") {
                        connection.write_all(ready_response(NONCE).as_bytes()).await.unwrap();
                    } else {
                        assert!(request.starts_with(&format!("POST /v1/agent-sessions/{agent_session_id}/turns/{runtime_turn_id}/interrupt HTTP/1.1")));
                        connection.write_all(http_response("204 No Content",&[("Cache-Control","no-store")],"").as_bytes()).await.unwrap();
                        connection.shutdown().await.unwrap();
                        return;
                    }
                    connection.shutdown().await.unwrap();
                }
            }).await.is_ok();
            // Always finish the ordinary fixture response, including on a test
            // failure. No process kill or broken transport is used as a signal.
            sse.write_all(ended.as_bytes()).await.unwrap();
            sse.shutdown().await.unwrap();
            received
        });
        let application = ConversationApplication::new(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.into(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );
        let worker = application.clone();
        let streaming =
            tokio::spawn(async move { worker.stream_active_turn(pending.session_id).await });
        ready.await.unwrap();
        let operation_id = Uuid::now_v7();
        application
            .interrupt_turn(pending.session_id, operation_id)
            .await
            .unwrap();
        let history = database
            .load_history(pending.session_id, None, Some(20))
            .await
            .unwrap();
        assert_ne!(
            history.turns[0].status, "stopping",
            "an outbox request cannot change native execution truth"
        );
        streaming.await.unwrap().unwrap();
        assert!(
            server.await.unwrap(),
            "interrupt must reach Host while SSE is still open"
        );
        let views = database
            .native_views(pending.session_id, vec![pending.turn_id])
            .await
            .unwrap();
        assert_eq!(views[0].status.as_deref(), Some("interrupted"));
        assert!(views[0].terminal_observed);
        assert_eq!(
            database.outbox_state(operation_id).await.unwrap(),
            super::super::database::OutboxState::Done
        );
        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat132_native_sse_commits_final_objects_without_legacy_body_reconciliation() {
        const NONCE: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa6";
        const TOKEN: &str = "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF";
        let (root, database, pending, _claimed, agent_session_id) =
            prepare_v2_turn_outbox("feat132-native-stream").await;
        let runtime_turn_id = Uuid::now_v7();
        database
            .accept_native_turn(pending.turn_operation_id, runtime_turn_id, NONCE.into())
            .await
            .unwrap();
        let context = database
            .active_turn_context(pending.session_id)
            .await
            .unwrap();
        let stream_id = Uuid::now_v7();
        let mut sse = String::new();
        for (index,(method,payload)) in [
            ("turn/started",serde_json::json!({"turn":{"id":runtime_turn_id,"status":"inProgress","items":[],"itemsComplete":false}})),
            ("item/started",serde_json::json!({"item":{"id":"agent-native","type":"agentMessage","text":"","phase":"commentary","availability":"available"}})),
            ("item/agentMessage/delta",serde_json::json!({"itemId":"agent-native","delta":"draft"})),
            ("item/completed",serde_json::json!({"item":{"id":"agent-native","type":"agentMessage","text":"revised native final","phase":"final_answer","availability":"available"}})),
            ("turn/completed",serde_json::json!({"turn":{"id":runtime_turn_id,"status":"failed","errorCode":"usageLimitExceeded","items":[],"itemsComplete":false}})),
        ].into_iter().enumerate(){
            let sequence=index+1;let mut n=serde_json::json!({"source":"runtime_notification","method":method,"threadId":context.codex_thread_id,"turnId":runtime_turn_id,"availability":"available"});for(k,v)in payload.as_object().unwrap(){n[k]=v.clone();}
            let event=serde_json::json!({"schema_version":13,"event_id":Uuid::now_v7(),"stream_id":stream_id,"sequence":sequence,"occurred_at":"2026-09-08T00:00:00Z","task_id":context.task_id,"agent_session_id":agent_session_id,"codex_thread_id":context.codex_thread_id,"turn_id":runtime_turn_id,"event_type":"native.notification","terminal":method=="turn/completed","payload":{"native":n}});
            sse.push_str(&format!("id: {stream_id}:{sequence}\nevent: native.notification\ndata: {event}\n\n"));
        }
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, TOKEN).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let (port, server) = serve_http(vec![
            ready_response(NONCE),
            http_response(
                "200 OK",
                &[
                    ("Content-Type", "text/event-stream"),
                    ("Cache-Control", "no-store"),
                    ("X-Accel-Buffering", "no"),
                    ("X-Yijie-Event-Schema-Version", "13"),
                    ("X-Yijie-Event-Stream-ID", &stream_id.to_string()),
                ],
                &sse,
            ),
        ])
        .await;
        let application = ConversationApplication::new(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: NONCE.into(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );
        application
            .stream_active_turn(pending.session_id)
            .await
            .unwrap();
        let views = database
            .native_views(pending.session_id, vec![pending.turn_id])
            .await
            .unwrap();
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].items[0].item.id, "agent-native");
        assert_eq!(
            views[0].items[0].item.text.as_deref(),
            Some("revised native final")
        );
        assert_eq!(views[0].status.as_deref(), Some("failed"));
        assert_eq!(
            views[0].terminal_error_code.as_deref(),
            Some("usageLimitExceeded")
        );
        assert!(views[0].terminal_observed);
        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].starts_with(&format!(
            "GET /v13/agent-sessions/{agent_session_id}/events HTTP/1.1"
        )));
        assert!(requests.iter().all(|r| !r.starts_with("POST ")));
        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn feat132_coordinator_recovers_missing_cursor_from_confirmed_previous_host() {
        const OLD: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa5";
        const CURRENT: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693fa6";
        const TOKEN: &str = "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF";
        let (root, database, pending, _claimed, agent_session_id) =
            prepare_v2_turn_outbox("feat132-recover-without-ui").await;
        let runtime_turn_id = Uuid::now_v7();
        database
            .accept_native_turn(pending.turn_operation_id, runtime_turn_id, OLD.into())
            .await
            .unwrap();
        let context = database
            .active_turn_context(pending.session_id)
            .await
            .unwrap();
        let token_directory = root.join("host");
        fs::create_dir(&token_directory).unwrap();
        fs::set_permissions(&token_directory, fs::Permissions::from_mode(0o700)).unwrap();
        let token_path = token_directory.join("api-token");
        fs::write(&token_path, TOKEN).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let snapshot = serde_json::json!({"schema_version":6,"source":"runtime_read","thread_id":context.codex_thread_id,"availability":"partial","turns":[{"id":runtime_turn_id,"status":"completed","itemsComplete":false,"items":[{"id":"item-0","type":"agentMessage","text":"recovered by Codex","phase":"final_answer","availability":"partial"}]}]});
        let (port, server) = serve_http(vec![
            ready_response(CURRENT),
            json_response("200 OK", &snapshot.to_string()),
        ])
        .await;
        let application = ConversationApplication::new(
            database.clone(),
            Arc::new(
                HostBridge::from_connection(HostConnection {
                    port,
                    token_path,
                    instance_nonce: CURRENT.into(),
                })
                .unwrap(),
            ),
            Arc::new(FixedPublicTaskControlPlane::new([])),
        );
        application
            .stream_active_turn(pending.session_id)
            .await
            .unwrap();
        let views = database
            .native_views(pending.session_id, vec![pending.turn_id])
            .await
            .unwrap();
        assert_eq!(views[0].status_source.as_deref(), Some("runtime_read"));
        assert!(!views[0].terminal_observed);
        assert_eq!(views[0].items[0].item.id, "item-0");
        assert_eq!(
            database
                .load_history(pending.session_id, None, Some(20))
                .await
                .unwrap()
                .turns[0]
                .status,
            "completed"
        );
        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].starts_with(&format!(
            "GET /v6/agent-sessions/{agent_session_id}/native-thread HTTP/1.1"
        )));
        assert!(requests.iter().all(|r| !r.starts_with("POST ")));
        drop(application);
        drop(database);
        fs::remove_dir_all(root).unwrap();
    }
    #[tokio::test]
    async fn feat155_3b2_pending_stop_retains_join_until_normal_completion() {
        let (stop, _) = watch::channel(false);
        let (tx, rx) = tokio::sync::oneshot::channel();
        let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = finished.clone();
        let mut coordinator = ConversationCoordinator {
            lifecycle: super::super::lifecycle::Lifecycle::default(),
            stop,
            stopping: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            task: Some(tokio::spawn(async move {
                rx.await.unwrap();
                done.store(true, std::sync::atomic::Ordering::SeqCst);
            })),
        };
        assert!(
            tokio::time::timeout(Duration::from_millis(10), coordinator.wait_stopped())
                .await
                .is_err()
        );
        assert!(coordinator.task.is_some());
        assert!(!coordinator.is_finished());
        coordinator.request_stop();
        tx.send(()).unwrap();
        coordinator.wait_stopped().await.unwrap();
        assert!(finished.load(std::sync::atomic::Ordering::SeqCst));
        assert!(coordinator.is_finished());
        coordinator.wait_stopped().await.unwrap();
    }
}

#[cfg(test)]
#[path = "schedules/dispatch_tests.rs"]
mod scheduled_dispatch_tests;

impl AuthorizedConversationApplication {
    pub async fn model_catalog(
        &self,
        context: Uuid,
    ) -> Result<super::models_generated::Catalog, ChatError> {
        self.authorize(context, ChatAction::ReadSessions)?;
        if !super::models::enabled() {
            return Err(ChatError::OrchestrationUnavailable);
        }
        let out = self
            .application
            .host()?
            .model_catalog()
            .await
            .map_err(map_host_error)?;
        self.authorize(context, ChatAction::ReadSessions)?;
        Ok(out)
    }
    pub async fn model_state(
        &self,
        context: Uuid,
        session: Uuid,
    ) -> Result<super::models::ModelState, ChatError> {
        self.authorize(context, ChatAction::ReadSessions)?;
        #[cfg(feature = "kimi-k31-pro-candidate")]
        if super::models::v2_enabled() {
            return self.read_model_state_v2(context, session).await;
        }
        let host = self
            .application
            .database
            .call(move |r| r.agent_session_id_for_session_optional_model(session))
            .await?;
        if let Some(host) = host {
            let value = self
                .application
                .host()?
                .model_selection(host)
                .await
                .map_err(map_host_error)?;
            self.authorize(context, ChatAction::ReadSessions)?;
            self.application
                .database
                .call(move |r| r.sync_model_selection(session, value))
                .await
        } else {
            self.application
                .database
                .call(move |r| r.model_state(session))
                .await
        }
    }
    pub async fn select_model(
        &self,
        context: Uuid,
        session: Uuid,
        intent: super::models::ModelIntent,
        op: Uuid,
    ) -> Result<super::models::ModelState, ChatError> {
        self.authorize(context, ChatAction::SubmitTurn)?;
        if !super::models::enabled() {
            return Err(ChatError::OrchestrationUnavailable);
        }
        let _expert_gate = self.authorization.market_admission_lock().await;
        #[cfg(feature = "kimi-k31-pro-candidate")]
        if super::models::v2_enabled() {
            return self
                .select_model_v2(context, session, intent, op, false)
                .await;
        }
        #[cfg(feature = "kimi-k31-pro-candidate")]
        let target = match intent.profile_id {
            super::models_generated::ProfileId::KimiK31ProHighV1 => {
                super::models_generated::ActiveProfileId::KimiK31ProHighV1
            }
            super::models_generated::ProfileId::KimiK31ProMaxV1 => {
                super::models_generated::ActiveProfileId::KimiK31ProMaxV1
            }
            super::models_generated::ProfileId::MinimaxM3HighV1 => {
                super::models_generated::ActiveProfileId::MinimaxM3HighV1
            }
            _ => return Err(ChatError::ConversationConflict),
        };
        #[cfg(not(feature = "kimi-k31-pro-candidate"))]
        let target = intent.profile_id;
        let request = super::models_generated::SelectRequest {
            schema_version: super::models::schema_version(),
            profile_id: target,
            expected_revision: intent.expected_revision,
            operation_id: op.to_string(),
        };
        let host = self
            .application
            .database
            .call(move |r| r.begin_model_selection(session, intent, op))
            .await?;
        self.authorize(context, ChatAction::SubmitTurn)?;
        let result = self.application.host()?.select_model(host, request).await;
        match result {
            Ok(value) => {
                self.authorize(context, ChatAction::SubmitTurn)?;
                self.application
                    .database
                    .call(move |r| r.sync_model_selection(session, value))
                    .await
            }
            Err(error) => {
                self.application
                    .database
                    .call(move |r| r.model_selection_unknown(session, op))
                    .await?;
                Err(map_host_error(error))
            }
        }
    }
    #[cfg(feature = "kimi-k31-pro-candidate")]
    async fn read_model_state_v2(
        &self,
        context: Uuid,
        session: Uuid,
    ) -> Result<super::models::ModelState, ChatError> {
        let local = self
            .application
            .database
            .call(move |r| r.model_state(session))
            .await?;
        if let Some(pending) = &local.pending {
            let op = Uuid::parse_str(&pending.operation_id)
                .map_err(|_| ChatError::ConversationConflict)?;
            let proof = self
                .application
                .database
                .call(move |r| r.model_recovery(session, op))
                .await?;
            // An old pending selection has no v2 dispatch proof. Preserve it.
            let Some(proof) = proof else { return Ok(local) };
            let receipt = self
                .application
                .host()?
                .model_operation(proof.host, &proof.request)
                .await;
            self.authorize(context, ChatAction::ReadSessions)?;
            match receipt {
                Ok(Some(value))
                    if value.state == super::models_generated::ModelOperationState::Committed =>
                {
                    self.application
                        .database
                        .call(move |r| r.observe_model_recovery(session, op, value))
                        .await?;
                }
                _ => return Ok(local),
            }
        }
        let host = self
            .application
            .database
            .call(move |r| r.agent_session_id_for_session_optional_model(session))
            .await?;
        let Some(host) = host else { return Ok(local) };
        let current = self
            .application
            .host()?
            .model_selection(host)
            .await
            .map_err(map_host_error)?;
        self.authorize(context, ChatAction::ReadSessions)?;
        self.application
            .database
            .call(move |r| r.sync_model_selection(session, current))
            .await
    }

    pub async fn delivery_state(
        &self,
        context: Uuid,
        session: Uuid,
    ) -> Result<Vec<super::delivery::DeliveryState>, ChatError> {
        self.authorize(context, ChatAction::ReadSessions)?;
        if !super::models::v2_enabled() || !super::models::enabled() {
            return Err(ChatError::OrchestrationUnavailable);
        }
        let result = self
            .application
            .database
            .call(move |r| r.delivery_states(session))
            .await;
        self.authorize(context, ChatAction::ReadSessions)?;
        result
    }
    pub async fn cancel_unsent_delivery(
        &self,
        context: Uuid,
        session: Uuid,
        operation: Uuid,
    ) -> Result<super::delivery::CancelReceipt, ChatError> {
        self.authorize(context, ChatAction::InterruptTurn)?;
        if !super::models::v2_enabled() || !super::models::enabled() {
            return Err(ChatError::OrchestrationUnavailable);
        }
        let _gate = self.authorization.market_admission_lock().await;
        let authority = self.authorization.clone();
        let result = self
            .application
            .database
            .call(move |r| {
                let now = unix_seconds()?;
                authority.authorize(context, ChatAction::InterruptTurn, now)?;
                r.cancel_unsent_delivery(session, operation, now)
            })
            .await;
        self.authorize(context, ChatAction::InterruptTurn)?;
        result
    }

    pub async fn recover_model(
        &self,
        context: Uuid,
        session: Uuid,
        intent: super::models::ModelIntent,
        op: Uuid,
    ) -> Result<super::models::ModelState, ChatError> {
        self.authorize(context, ChatAction::SubmitTurn)?;
        if !super::models::v2_enabled() || !super::models::enabled() {
            return Err(ChatError::OrchestrationUnavailable);
        }
        let _gate = self.authorization.market_admission_lock().await;
        #[cfg(feature = "kimi-k31-pro-candidate")]
        {
            self.select_model_v2(context, session, intent, op, true)
                .await
        }
        #[cfg(not(feature = "kimi-k31-pro-candidate"))]
        {
            let _ = (session, intent, op);
            Err(ChatError::OrchestrationUnavailable)
        }
    }

    #[cfg(feature = "kimi-k31-pro-candidate")]
    async fn select_model_v2(
        &self,
        context: Uuid,
        session: Uuid,
        intent: super::models::ModelIntent,
        op: Uuid,
        recovery: bool,
    ) -> Result<super::models::ModelState, ChatError> {
        use super::model_recovery::RecoveryAction;
        let proof = if recovery {
            let p = self
                .application
                .database
                .call(move |r| r.model_recovery(session, op))
                .await?
                .ok_or(ChatError::ConversationConflict)?;
            if p.request.expected_revision != intent.expected_revision
                || super::models::profile_id(p.request.profile_id)
                    != super::models::profile_id(intent.profile_id)
            {
                return Err(ChatError::ConversationConflict);
            }
            p
        } else {
            self.application
                .database
                .call(move |r| r.begin_model_recovery_intent(session, intent, op))
                .await?
        };
        let outcome = async {
            self.authorize(context, ChatAction::SubmitTurn)?;
            let bridge = self.application.host()?;
            let observed = bridge
                .model_operation(proof.host, &proof.request)
                .await
                .map_err(map_host_error)?;
            self.authorize(context, ChatAction::SubmitTurn)?;
            let receipt = match super::model_recovery::recovery_action(&proof, observed.as_ref())? {
                RecoveryAction::ReadCommitted => observed.ok_or(ChatError::ConversationConflict)?,
                action => {
                    if action == RecoveryAction::Reapply && !recovery {
                        return Err(ChatError::ConversationConflict);
                    }
                    let dispatch = proof.clone();
                    self.application
                        .database
                        .call(move |r| r.mark_model_recovery_dispatched(dispatch))
                        .await?;
                    self.authorize(context, ChatAction::SubmitTurn)?;
                    if action == RecoveryAction::FirstSend {
                        bridge
                            .select_model(proof.host, proof.request.clone())
                            .await
                            .map_err(map_host_error)?;
                        bridge
                            .model_operation(proof.host, &proof.request)
                            .await
                            .map_err(map_host_error)?
                            .ok_or(ChatError::ConversationConflict)?
                    } else {
                        bridge
                            .recover_model_operation(proof.host, &proof.request)
                            .await
                            .map_err(map_host_error)?
                    }
                }
            };
            self.authorize(context, ChatAction::SubmitTurn)?;
            self.application
                .database
                .call(move |r| r.observe_model_recovery(session, op, receipt))
                .await?;
            // Never install the original receipt as the current selection: a
            // higher Host revision may already exist when its response arrives.
            let current = bridge
                .model_selection(proof.host)
                .await
                .map_err(map_host_error)?;
            self.authorize(context, ChatAction::SubmitTurn)?;
            self.application
                .database
                .call(move |r| r.sync_model_selection(session, current))
                .await
        }
        .await;
        if outcome.is_err() {
            self.application
                .database
                .call(move |r| r.model_recovery_unknown(session, op))
                .await?;
        }
        outcome
    }

    pub async fn model_submit(
        &self,
        context: Uuid,
        project: Option<Uuid>,
        session: Option<Uuid>,
        blocks: Vec<DraftContentBlock>,
        op: Uuid,
        intent: super::models::ModelIntent,
    ) -> Result<super::models::ModelSubmission, ChatError> {
        if !super::models::enabled() {
            return Err(ChatError::OrchestrationUnavailable);
        }
        if let Some(session) = session {
            self.authorize(context, ChatAction::SubmitTurn)?;
            let turn = self
                .application
                .database
                .call(move |r| r.enqueue_model_turn(session, blocks, op, intent))
                .await?;
            Ok(super::models::ModelSubmission {
                session_id: session,
                turn_id: turn,
                turn_operation_id: op,
            })
        } else {
            self.authorize(context, ChatAction::UseProject)?;
            self.authorize(context, ChatAction::CreateSession)?;
            let revision = self
                .authorization
                .authorization_revision(context, ChatAction::CreateSession, unix_seconds()?)
                .map_err(|_| ChatError::ScopeDenied)?;
            self.application
                .database
                .call(move |r| r.create_model_session(project, blocks, op, revision, intent))
                .await
                .map(|r| super::models::ModelSubmission {
                    session_id: r.session_id,
                    turn_id: r.turn_id,
                    turn_operation_id: r.turn_operation_id,
                })
        }
    }
}

impl AuthorizedConversationApplication {
    pub async fn user_input_snapshot(
        &self,
        context: Uuid,
        session: Uuid,
    ) -> Result<super::user_input_generated::UserInputSnapshot, ChatError> {
        self.authorize(context, ChatAction::ReadSessions)?;
        let id = self
            .application
            .database
            .runtime_approval_session_id(session)
            .await?;
        self.authorize(context, ChatAction::ReadSessions)?;
        let Some(id) = id else {
            return Ok(super::user_input_generated::UserInputSnapshot {
                enabled: true,
                generation: None,
                requests: Vec::new(),
            });
        };
        let result = self
            .application
            .host()?
            .user_input_snapshot(id)
            .await
            .map_err(map_user_input_error)?;
        self.authorize(context, ChatAction::ReadSessions)?;
        Ok(result)
    }
    pub async fn user_input_request(
        &self,
        context: Uuid,
        session: Uuid,
        id: Uuid,
        action: &str,
        answer: Option<&super::user_input_generated::UserInputAnswerRequest>,
    ) -> Result<super::user_input_generated::UserInputRequest, ChatError> {
        let permission = match action {
            "read" => ChatAction::ReadSessions,
            "touch" | "answer" => ChatAction::SubmitTurn,
            _ => return Err(ChatError::InvalidInput),
        };
        self.authorize(context, permission)?;
        let agent = self
            .application
            .database
            .runtime_approval_session_id(session)
            .await?
            .ok_or(ChatError::InvalidInput)?;
        self.authorize(context, permission)?;
        let result = self
            .application
            .host()?
            .user_input_request(agent, id, action, answer)
            .await
            .map_err(map_user_input_error)?;
        self.authorize(context, permission)?;
        Ok(result)
    }
}

impl AuthorizedConversationApplication {
    pub async fn context_window(
        &self,
        context: Uuid,
        session: Uuid,
        include_history: bool,
        include_last_observation: bool,
    ) -> Result<super::context_window_generated::ContextWindowSnapshot, ChatError> {
        self.authorize(context, ChatAction::ReadSessions)?;
        let id = self.application.database.runtime_approval_session_id(session).await?;
        self.authorize(context, ChatAction::ReadSessions)?;
        let Some(id) = id else {
            return Ok(super::context_window_generated::ContextWindowSnapshot {
                schema_version: 1,
                thread_id: None,
                model_profile: None,
                model_revision: 0,
                sample: None,
                last_observation: None,
                compactions: Vec::new(),
            });
        };
        let result = self.application.host()?.context_window(id, include_history, include_last_observation).await.map_err(map_host_error)?;
        self.authorize(context, ChatAction::ReadSessions)?;
        Ok(result)
    }
}
