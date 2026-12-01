use super::artifact::{
    ArtifactCommit, ArtifactIdentity, ArtifactManifest, ArtifactProgressStage, ArtifactProjection,
    DownloadedArtifact, PendingArtifactAcknowledgement, ReadyFileContent, ReadyFileReadError,
    ReadyImageContent, ReadyImageReadError, ReadyReportContent, ReadyReportReadError,
    ReadyVideoContent, ReadyVideoRangeContent, ReadyVideoRangeRequest, ReadyVideoReadError,
    StoredArtifactCommit, TransferDisposition,
};
use super::attachment::PreparedAttachment;
use super::database::Feat126ResumeCandidate;
use super::database::{
    ActiveTurnContext, AttachmentSummary, ChatRepository, ChatScope, ClaimedDeletion,
    ClaimedOutbox, CleanupSurfaceState, CreateSessionDispatch, DeletionStatus, DraftContentBlock,
    DraftTarget, Feat134HistorySnapshot, HistoryPage, HistoryReadOptions, InterruptTurnDispatch,
    MessageContentBlockProjection, OutboxState, PendingConversation, ProjectSummary,
    PublicTaskBindingState, PublicTaskControlPlaneStatus, ReasoningItem, RecoverySnapshot,
    SessionPage, SessionPageCursor, SessionSummary, StartTurnDispatch, StartTurnDispatchV2,
};
use super::error::ChatError;
use super::feat134::{Feat134HistoryProjection, Feat134Hydration};
use super::keychain::{DatabaseKeyStore, ReceiptKeyStore};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use tokio::sync::oneshot;

type DatabaseJob = Box<dyn FnOnce(&mut ChatRepository) + Send + 'static>;

#[cfg(test)]
mod feat144_reader_tests {
    use super::super::keychain::{DatabaseKey, ReceiptKey};
    use super::*;
    use uuid::Uuid;

    struct Keys;
    impl DatabaseKeyStore for Keys {
        fn load_or_create(&self, _: bool) -> Result<DatabaseKey, ChatError> {
            Ok(DatabaseKey::from_bytes([44; 32]))
        }
    }
    impl ReceiptKeyStore for Keys {
        fn load_or_create(&self, _: bool) -> Result<ReceiptKey, ChatError> {
            Ok(ReceiptKey::from_bytes([45; 32]))
        }
    }

    #[tokio::test]
    async fn feat144_unknown_format_crosses_worker_and_history_without_rebuilding() {
        let root = std::env::temp_dir().join(format!("feat144-worker-{}", Uuid::now_v7()));
        let project_path = root.join("project");
        std::fs::create_dir_all(&project_path).unwrap();
        let scope = ChatScope::new(Uuid::now_v7().to_string(), Uuid::now_v7().to_string()).unwrap();
        let worker =
            DatabaseWorker::start(root.join("chat"), scope, Box::new(Keys), Box::new(Keys))
                .unwrap();
        let project = worker
            .register_project(project_path, b"ordinary-bookmark".to_vec())
            .await
            .unwrap();
        let pending = worker
            .call(move |repo| {
                repo.create_session_and_enqueue(
                    Uuid::parse_str(&project.id).unwrap(),
                    "首条消息",
                    Uuid::now_v7(),
                )
            })
            .await
            .unwrap();
        let session = pending.session_id;
        let turn = pending.turn_id;
        worker.call(move |repo| {
            repo.connection.execute("INSERT INTO chat_native_views(turn_id,session_id,source,revision,view_json,format_version) VALUES(?1,?2,'native_observed',1,?3,8)",rusqlite::params![turn.to_string(),session.to_string(),"{\"futureFormat\":true}"]).map_err(|_|ChatError::DatabaseUnavailable)?;
            Ok(())
        }).await.unwrap();
        let app = super::super::application::ConversationApplication::new_offline(worker.clone());
        let history = app.native_history(session, vec![turn]).await.unwrap();
        assert!(history.views.is_empty());
        assert!(history.remaining_turn_ids.is_empty());
        let json = serde_json::to_value(history).unwrap();
        assert_eq!(json["recordDiagnostics"][0]["turnId"], turn.to_string());
        assert_eq!(json["recordDiagnostics"][0]["code"], "format_unsupported");
        assert!(worker.native_views(session, vec![turn]).await.is_err());
        worker
            .call(|repo| {
                let row: (String, i64) = repo
                    .connection
                    .query_row(
                        "SELECT view_json,format_version FROM chat_native_views",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .unwrap();
                assert_eq!(row, ("{\"futureFormat\":true}".into(), 8));
                assert_eq!(
                    repo.connection
                        .query_row("SELECT COUNT(*) FROM chat_native_facts", [], |r| r
                            .get::<_, i64>(0))
                        .unwrap(),
                    0
                );
                Ok(())
            })
            .await
            .unwrap();
        drop(app);
        drop(worker);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[derive(Clone)]
pub struct DatabaseWorker {
    inner: Arc<DatabaseWorkerInner>,
    pub(crate) schedule_changed: Arc<tokio::sync::Notify>,
    pub(crate) timing_changed: Arc<tokio::sync::Notify>,
    pub(crate) timing_lane: Arc<tokio::sync::Mutex<()>>,
}

struct DatabaseWorkerInner {
    sender: Option<mpsc::Sender<DatabaseJob>>,
    thread: Option<std::thread::JoinHandle<()>>,
    #[cfg(test)]
    thread_lifetime: std::sync::Weak<()>,
}

impl Drop for DatabaseWorkerInner {
    fn drop(&mut self) {
        self.sender.take();
        let Some(thread) = self.thread.take() else {
            return;
        };
        if thread.thread().id() == std::thread::current().id() {
            return;
        }
        let _ = thread.join();
    }
}

impl DatabaseWorker {
    pub(crate) async fn claim_next_conversation_outbox_gated(
        &self,
        now: i64,
        lease: i64,
        gate: super::lifecycle::Lifecycle,
        epoch: u64,
    ) -> Result<Option<ClaimedOutbox>, ChatError> {
        self.call(move |r| {
            gate.validate(epoch)?;
            r.claim_next_conversation_outbox(now, lease)
        })
        .await
    }
    pub(crate) async fn begin_conversation_dispatch(
        &self,
        operation: uuid::Uuid,
        host: String,
    ) -> Result<(), ChatError> {
        self.call(move |r| r.begin_conversation_dispatch(operation, &host))
            .await
    }
    pub async fn guard_conversation_dispatch(
        &self,
        operation_id: uuid::Uuid,
    ) -> Result<(), ChatError> {
        self.call(move |repo| repo.guard_conversation_dispatch(operation_id))
            .await
    }

    pub async fn native_thread_binding(
        &self,
        session_id: uuid::Uuid,
    ) -> Result<Option<uuid::Uuid>, ChatError> {
        self.call(move |r| r.native_thread_binding(session_id))
            .await
    }

    pub async fn local_submissions(
        &self,
        session_id: uuid::Uuid,
        turn_ids: Vec<uuid::Uuid>,
    ) -> Result<Vec<super::native_conversation_generated::LocalSubmissionView>, ChatError> {
        self.call(move |r| r.local_submissions(session_id, &turn_ids))
            .await
    }
    pub async fn native_views(
        &self,
        session_id: uuid::Uuid,
        turn_ids: Vec<uuid::Uuid>,
    ) -> Result<Vec<super::native_conversation_generated::NativeConversationView>, ChatError> {
        self.call(move |r| r.native_views(session_id, &turn_ids))
            .await
    }
    pub async fn native_recovery_views(
        &self,
        session_id: uuid::Uuid,
        turn_ids: Vec<uuid::Uuid>,
        snapshot: Option<
            std::sync::Arc<super::native_conversation_generated::NativeThreadSnapshot>,
        >,
        recover: bool,
    ) -> Result<Vec<super::native_conversation_generated::NativeConversationView>, ChatError> {
        self.call(move |r| {
            r.native_recovery_views(session_id, &turn_ids, snapshot.as_deref(), recover)
        })
        .await
    }
    pub async fn native_recovery_records(
        &self,
        session_id: uuid::Uuid,
        turn_ids: Vec<uuid::Uuid>,
        snapshot: Option<
            std::sync::Arc<super::native_conversation_generated::NativeThreadSnapshot>,
        >,
        recover: bool,
    ) -> Result<super::native_conversation_generated::NativeViewRecords, ChatError> {
        self.call(move |r| {
            r.native_recovery_records(session_id, &turn_ids, snapshot.as_deref(), recover)
        })
        .await
    }
    pub async fn commit_native_view(
        &self,
        context: ActiveTurnContext,
        view: super::native_conversation_generated::NativeConversationView,
        event: Option<super::native_conversation_generated::NativeEvent>,
        now: i64,
    ) -> Result<super::native_conversation_generated::NativeConversationView, ChatError> {
        self.call(move |r| r.commit_native_view(&context, view, event.as_ref(), now))
            .await
    }

    pub fn start(
        chat_directory: PathBuf,
        scope: ChatScope,
        key_store: Box<dyn DatabaseKeyStore>,
        receipt_key_store: Box<dyn ReceiptKeyStore>,
    ) -> Result<Self, ChatError> {
        Self::start_with_schedule_storage(
            chat_directory,
            scope,
            key_store,
            receipt_key_store,
            super::schedules::ScheduleStorageMode::CompatibleReader,
        )
    }

    pub fn start_with_schedule_storage(
        chat_directory: PathBuf,
        scope: ChatScope,
        key_store: Box<dyn DatabaseKeyStore>,
        receipt_key_store: Box<dyn ReceiptKeyStore>,
        mode: super::schedules::ScheduleStorageMode,
    ) -> Result<Self, ChatError> {
        let database_exists = ChatRepository::database_exists(&chat_directory);
        let key = key_store.load_or_create(database_exists)?;
        let deletion_identity_exists =
            ChatRepository::deletion_identity_exists(&chat_directory, &key)?;
        let receipt_key = receipt_key_store.load_or_create(deletion_identity_exists)?;
        let repository = ChatRepository::open_with_schedule_storage(
            &chat_directory,
            &key,
            receipt_key,
            scope,
            mode,
        )?;
        let (sender, receiver) = mpsc::channel::<DatabaseJob>();
        #[cfg(test)]
        let thread_lifetime = Arc::new(());
        #[cfg(test)]
        let thread_lifetime_probe = Arc::downgrade(&thread_lifetime);
        let thread = std::thread::Builder::new()
            .name("yijie-chat-database".to_owned())
            .spawn(move || {
                #[cfg(test)]
                let _thread_lifetime = thread_lifetime;
                let mut repository = repository;
                while let Ok(job) = receiver.recv() {
                    job(&mut repository);
                }
            })
            .map_err(|_| ChatError::DatabaseUnavailable)?;
        Ok(Self {
            schedule_changed: Arc::new(tokio::sync::Notify::new()),
            timing_changed: Arc::new(tokio::sync::Notify::new()),
            timing_lane: Arc::new(tokio::sync::Mutex::new(())),
            inner: Arc::new(DatabaseWorkerInner {
                sender: Some(sender),
                thread: Some(thread),
                #[cfg(test)]
                thread_lifetime: thread_lifetime_probe,
            }),
        })
    }

    /// One native candidate worker; storage and per-operation authority stay distinct.
    pub(crate) async fn start_scheduled_candidate(
        chat_directory: PathBuf,
        scope: ChatScope,
        key_store: Box<dyn DatabaseKeyStore>,
        receipt_key_store: Box<dyn ReceiptKeyStore>,
        authority: crate::native_auth::NativeAuthRuntime,
        lifecycle: super::lifecycle::Lifecycle,
    ) -> Result<Self, ChatError> {
        let worker = Self::start_with_schedule_storage(
            chat_directory,
            scope,
            key_store,
            receipt_key_store,
            super::schedules::ScheduleStorageMode::TimingFoundation,
        )?;
        worker
            .call(move |r| {
                let now = super::schedules::dispatch::timestamp()?;
                let schedule_read = authority
                    .schedule_authority(now)
                    .map_err(|_| ChatError::ScopeDenied)?
                    .require(
                        &r.scope,
                        super::schedules::execution_generated::ScheduleCapability::ScheduleRead,
                        now,
                    );
                if schedule_read.is_err() && crate::native_auth::personal::requested() {
                    // A signed-in workspace can still use ordinary chat without
                    // scheduling privileges. No schedule authority is installed.
                    return Ok(());
                }
                schedule_read.map_err(|_| ChatError::ScopeDenied)?;
                // Startup must not revive unrelated foreground outbox work.
                r.schedule_background_only = true;
                // Manual actions retain volatile permits; automatic runs require durable consent.
                r.schedule_dispatch_authority = Some(authority.clone());
                r.manual_runtime.enabled = true;
                r.manual_runtime.lifecycle = Some(lifecycle.clone());
                r.schedule_trigger_lifecycle = Some(lifecycle.clone());
                if !crate::native_auth::personal::requested() {
                    r.schedule_draft_dispatch_authority = Some(authority);
                    r.draft_runtime.lifecycle = Some(lifecycle);
                }
                Ok(())
            })
            .await?;
        Ok(worker)
    }

    /// Explicit native candidate constructor. No launcher, IPC, environment flag
    /// or stored value selects this; normal opens always retain default denial.
    #[allow(dead_code)]
    pub(crate) async fn start_schedule_draft_candidate(
        chat_directory: PathBuf,
        scope: ChatScope,
        key_store: Box<dyn DatabaseKeyStore>,
        receipt_key_store: Box<dyn ReceiptKeyStore>,
        authority: crate::native_auth::NativeAuthRuntime,
    ) -> Result<Self, ChatError> {
        let worker = Self::start_with_schedule_storage(
            chat_directory,
            scope,
            key_store,
            receipt_key_store,
            super::schedules::ScheduleStorageMode::DraftFoundation,
        )?;
        worker
            .call(move |r| {
                let now = super::schedules::dispatch::timestamp()?;
                authority
                    .schedule_authority(now)
                    .map_err(|_| ChatError::ScopeDenied)?
                    .require(
                        &r.scope,
                        super::schedules::execution_generated::ScheduleCapability::ScheduleRun,
                        now,
                    )
                    .map_err(|_| ChatError::ScopeDenied)?;
                r.schedule_draft_dispatch_authority = Some(authority);
                Ok(())
            })
            .await?;
        Ok(worker)
    }

    /// Explicit native candidate constructor. No launcher, IPC, environment flag
    /// or stored value selects this; normal opens always retain default denial.
    #[allow(dead_code)]
    pub(crate) async fn start_schedule_dispatch_candidate(
        chat_directory: PathBuf,
        scope: ChatScope,
        key_store: Box<dyn DatabaseKeyStore>,
        receipt_key_store: Box<dyn ReceiptKeyStore>,
        authority: crate::native_auth::NativeAuthRuntime,
    ) -> Result<Self, ChatError> {
        let worker = Self::start_with_schedule_storage(
            chat_directory,
            scope,
            key_store,
            receipt_key_store,
            super::schedules::ScheduleStorageMode::DispatchFoundation,
        )?;
        worker
            .call(move |r| {
                let now = super::schedules::dispatch::timestamp()?;
                authority
                    .schedule_authority(now)
                    .map_err(|_| ChatError::ScopeDenied)?
                    .require(
                        &r.scope,
                        super::schedules::execution_generated::ScheduleCapability::ScheduleRun,
                        now,
                    )
                    .map_err(|_| ChatError::ScopeDenied)?;
                r.schedule_dispatch_authority = Some(authority);
                Ok(())
            })
            .await?;
        Ok(worker)
    }

    /// Schema and authority opt-in remain separate; no ordinary caller selects this candidate.
    #[allow(dead_code)]
    pub(crate) async fn start_schedule_trigger_candidate(
        chat_directory: PathBuf,
        scope: ChatScope,
        key_store: Box<dyn DatabaseKeyStore>,
        receipt_key_store: Box<dyn ReceiptKeyStore>,
        authority: crate::native_auth::NativeAuthRuntime,
        lifecycle: super::lifecycle::Lifecycle,
    ) -> Result<Self, ChatError> {
        let worker = Self::start_with_schedule_storage(
            chat_directory,
            scope,
            key_store,
            receipt_key_store,
            super::schedules::ScheduleStorageMode::TriggerFoundation,
        )?;
        worker
            .call(move |r| {
                let now = super::schedules::dispatch::timestamp()?;
                authority
                    .schedule_authority(now)
                    .map_err(|_| ChatError::ScopeDenied)?
                    .require(
                        &r.scope,
                        super::schedules::execution_generated::ScheduleCapability::ScheduleRun,
                        now,
                    )
                    .map_err(|_| ChatError::ScopeDenied)?;
                r.schedule_dispatch_authority = Some(authority);
                r.schedule_trigger_lifecycle = Some(lifecycle);
                Ok(())
            })
            .await?;
        Ok(worker)
    }

    pub(crate) fn has_other_owners(&self) -> bool {
        Arc::strong_count(&self.inner) != 1
    }
    pub(crate) async fn checkpoint_for_exit(&self) -> Result<(), ChatError> {
        self.call(|r| r.checkpoint_after_delete()).await
    }

    #[cfg(feature = "feat128-s10-runtime")]
    pub(super) async fn feat128_s10d_checkpoint(&self) -> Result<(), ChatError> {
        self.call(|repository| repository.checkpoint_after_delete())
            .await
    }

    pub(super) async fn call<T, F>(&self, operation: F) -> Result<T, ChatError>
    where
        T: Send + 'static,
        F: FnOnce(&mut ChatRepository) -> Result<T, ChatError> + Send + 'static,
    {
        let (result_sender, result_receiver) = oneshot::channel();
        self.inner
            .sender
            .as_ref()
            .ok_or(ChatError::DatabaseUnavailable)?
            .send(Box::new(move |repository| {
                let _ = result_sender.send(operation(repository));
            }))
            .map_err(|_| ChatError::DatabaseUnavailable)?;
        result_receiver
            .await
            .map_err(|_| ChatError::DatabaseUnavailable)?
    }

    #[cfg(test)]
    pub(super) fn thread_lifetime_probe(&self) -> std::sync::Weak<()> {
        self.inner.thread_lifetime.clone()
    }

    pub async fn schema_version(&self) -> Result<i64, ChatError> {
        self.call(|repository| repository.schema_version()).await
    }

    pub async fn probe_storage(&self) -> Result<(), ChatError> {
        self.call(|repository| repository.probe_storage()).await
    }

    pub async fn register_project(
        &self,
        canonical_path: PathBuf,
        bookmark: Vec<u8>,
    ) -> Result<ProjectSummary, ChatError> {
        self.call(move |repository| repository.register_project(&canonical_path, &bookmark))
            .await
    }

    pub async fn list_projects(&self) -> Result<Vec<ProjectSummary>, ChatError> {
        self.call(|repository| repository.list_projects()).await
    }

    pub async fn project_bookmark(&self, project_id: String) -> Result<Vec<u8>, ChatError> {
        self.call(move |repository| repository.project_bookmark(&project_id))
            .await
    }

    pub async fn refresh_project(
        &self,
        project_id: String,
        canonical_path: PathBuf,
        bookmark: Vec<u8>,
    ) -> Result<ProjectSummary, ChatError> {
        self.call(move |repository| {
            repository.refresh_project(&project_id, &canonical_path, &bookmark)
        })
        .await
    }

    pub async fn remove_project(&self, project_id: String) -> Result<(), ChatError> {
        self.call(move |repository| repository.remove_project(&project_id))
            .await
    }

    pub async fn set_project_pinned(
        &self,
        project_id: uuid::Uuid,
        pinned: bool,
        now: i64,
    ) -> Result<(), ChatError> {
        self.call(move |repository| repository.set_project_pinned(project_id, pinned, now))
            .await
    }

    pub async fn store_attachment(
        &self,
        attachment: PreparedAttachment,
        draft_target: DraftTarget,
    ) -> Result<AttachmentSummary, ChatError> {
        self.call(move |repository| repository.store_attachment(attachment, draft_target))
            .await
    }

    pub async fn store_attachments(
        &self,
        attachments: Vec<PreparedAttachment>,
        remaining_capacity: usize,
        draft_target: DraftTarget,
    ) -> Result<Vec<AttachmentSummary>, ChatError> {
        self.call(move |repository| {
            repository.store_attachments(attachments, remaining_capacity, draft_target)
        })
        .await
    }

    pub async fn list_ready_attachments(
        &self,
        draft_target: DraftTarget,
    ) -> Result<Vec<AttachmentSummary>, ChatError> {
        self.call(move |repository| repository.list_ready_attachments(draft_target))
            .await
    }

    pub async fn remove_ready_attachment(
        &self,
        attachment_id: uuid::Uuid,
        draft_target: DraftTarget,
    ) -> Result<(), ChatError> {
        self.call(move |repository| repository.remove_ready_attachment(attachment_id, draft_target))
            .await
    }

    pub async fn expire_attachments(&self, now: i64) -> Result<usize, ChatError> {
        self.call(move |repository| repository.expire_attachments(now))
            .await
    }

    pub async fn load_message_content_blocks(
        &self,
        message_ids: Vec<uuid::Uuid>,
        include_user_message_skills: bool,
    ) -> Result<Vec<(uuid::Uuid, Vec<MessageContentBlockProjection>)>, ChatError> {
        self.call(move |repository| {
            repository.load_message_content_blocks(message_ids, include_user_message_skills)
        })
        .await
    }

    pub async fn begin_artifact_transfer(
        &self,
        manifest: ArtifactManifest,
    ) -> Result<TransferDisposition, ChatError> {
        self.call(move |repository| repository.begin_artifact_transfer(&manifest))
            .await
    }

    pub async fn record_artifact_started(
        &self,
        identity: ArtifactIdentity,
    ) -> Result<(), ChatError> {
        self.call(move |repository| repository.record_artifact_started(&identity))
            .await
    }

    pub async fn record_artifact_progress(
        &self,
        identity: ArtifactIdentity,
        stage: Option<ArtifactProgressStage>,
        progress_percent: Option<f64>,
    ) -> Result<(), ChatError> {
        self.call(move |repository| {
            repository.record_artifact_progress(&identity, stage, progress_percent)
        })
        .await
    }

    pub async fn record_artifact_failed(
        &self,
        identity: ArtifactIdentity,
        error_code: String,
        retryable: bool,
    ) -> Result<(), ChatError> {
        self.call(move |repository| {
            repository.record_artifact_failed(&identity, &error_code, retryable)
        })
        .await
    }

    pub async fn cancel_inflight_artifacts(
        &self,
        session_id: uuid::Uuid,
        turn_id: uuid::Uuid,
    ) -> Result<usize, ChatError> {
        self.call(move |repository| repository.cancel_inflight_artifacts(session_id, turn_id))
            .await
    }

    pub async fn commit_artifact(
        &self,
        manifest: ArtifactManifest,
        downloaded: DownloadedArtifact,
        local_committed_at: i64,
        ack_id: uuid::Uuid,
    ) -> Result<ArtifactCommit, ChatError> {
        self.call(move |repository| {
            repository.commit_artifact(&manifest, &downloaded, local_committed_at, ack_id)
        })
        .await
    }

    pub async fn artifact_commit(
        &self,
        manifest: ArtifactManifest,
    ) -> Result<StoredArtifactCommit, ChatError> {
        self.call(move |repository| repository.artifact_commit(&manifest))
            .await
    }

    pub async fn pending_artifact_acknowledgements(
        &self,
    ) -> Result<Vec<PendingArtifactAcknowledgement>, ChatError> {
        self.call(|repository| repository.pending_artifact_acknowledgements(64))
            .await
    }

    pub async fn mark_artifact_acknowledged(
        &self,
        artifact_id: uuid::Uuid,
        ack_id: uuid::Uuid,
        acknowledged_at: i64,
    ) -> Result<(), ChatError> {
        self.call(move |repository| {
            repository.mark_artifact_acknowledged(artifact_id, ack_id, acknowledged_at)
        })
        .await
    }

    pub async fn load_artifacts_for_turns(
        &self,
        turn_ids: Vec<uuid::Uuid>,
    ) -> Result<Vec<ArtifactProjection>, ChatError> {
        self.call(move |repository| repository.load_artifacts_for_turns(&turn_ids))
            .await
    }

    pub(crate) async fn read_ready_image(
        &self,
        session_id: uuid::Uuid,
        turn_id: uuid::Uuid,
        artifact_id: uuid::Uuid,
        now: i64,
    ) -> Result<Result<ReadyImageContent, ReadyImageReadError>, ChatError> {
        self.call(move |repository| {
            repository.read_ready_image(session_id, turn_id, artifact_id, now)
        })
        .await
    }

    pub(crate) async fn read_ready_video(
        &self,
        session_id: uuid::Uuid,
        turn_id: uuid::Uuid,
        artifact_id: uuid::Uuid,
        now: i64,
    ) -> Result<Result<ReadyVideoContent, ReadyVideoReadError>, ChatError> {
        self.call(move |repository| {
            repository.read_ready_video(session_id, turn_id, artifact_id, now)
        })
        .await
    }

    pub(crate) async fn read_ready_file(
        &self,
        session_id: uuid::Uuid,
        turn_id: uuid::Uuid,
        artifact_id: uuid::Uuid,
        now: i64,
        max_bytes: usize,
    ) -> Result<Result<ReadyFileContent, ReadyFileReadError>, ChatError> {
        self.call(move |repository| {
            repository.read_ready_file(session_id, turn_id, artifact_id, now, max_bytes)
        })
        .await
    }

    pub(crate) async fn read_ready_report(
        &self,
        session_id: uuid::Uuid,
        turn_id: uuid::Uuid,
        artifact_id: uuid::Uuid,
        now: i64,
        max_bytes: usize,
    ) -> Result<Result<ReadyReportContent, ReadyReportReadError>, ChatError> {
        self.call(move |repository| {
            repository.read_ready_report(session_id, turn_id, artifact_id, now, max_bytes)
        })
        .await
    }

    pub(crate) async fn read_ready_video_range(
        &self,
        request: ReadyVideoRangeRequest,
    ) -> Result<Result<ReadyVideoRangeContent, ReadyVideoReadError>, ChatError> {
        self.call(move |repository| repository.read_ready_video_range(request))
            .await
    }

    pub async fn purge_expired_artifacts(&self, now: i64) -> Result<usize, ChatError> {
        self.call(move |repository| repository.purge_expired_artifacts(now))
            .await
    }

    pub async fn create_session_and_enqueue(
        &self,
        project_id: uuid::Uuid,
        input: String,
        operation_id: uuid::Uuid,
    ) -> Result<PendingConversation, ChatError> {
        self.create_session_and_enqueue_with_authority(project_id, input, operation_id, 1)
            .await
    }

    pub async fn create_session_and_enqueue_with_authority(
        &self,
        project_id: uuid::Uuid,
        input: String,
        operation_id: uuid::Uuid,
        authorization_revision: u64,
    ) -> Result<PendingConversation, ChatError> {
        self.call(move |repository| {
            repository.create_session_and_enqueue_with_authority(
                project_id,
                &input,
                operation_id,
                authorization_revision,
            )
        })
        .await
    }

    pub async fn create_session_and_enqueue_multimodal(
        &self,
        project_id: uuid::Uuid,
        blocks: Vec<DraftContentBlock>,
        operation_id: uuid::Uuid,
        authorization_revision: u64,
    ) -> Result<PendingConversation, ChatError> {
        self.call(move |repository| {
            repository.create_session_and_enqueue_multimodal(
                project_id,
                &blocks,
                operation_id,
                authorization_revision,
            )
        })
        .await
    }

    pub async fn enqueue_turn(
        &self,
        session_id: uuid::Uuid,
        input: String,
        operation_id: uuid::Uuid,
    ) -> Result<uuid::Uuid, ChatError> {
        self.call(move |repository| repository.enqueue_turn(session_id, &input, operation_id))
            .await
    }

    pub async fn enqueue_turn_multimodal(
        &self,
        session_id: uuid::Uuid,
        blocks: Vec<DraftContentBlock>,
        operation_id: uuid::Uuid,
    ) -> Result<uuid::Uuid, ChatError> {
        self.call(move |repository| {
            repository.enqueue_turn_multimodal(session_id, &blocks, operation_id)
        })
        .await
    }

    pub async fn claim_next_conversation_outbox(
        &self,
        now: i64,
        lease_seconds: i64,
    ) -> Result<Option<ClaimedOutbox>, ChatError> {
        self.call(move |repository| repository.claim_next_conversation_outbox(now, lease_seconds))
            .await
    }

    pub async fn fail_next_exhausted_public_task_binding(
        &self,
        now: i64,
    ) -> Result<Option<PublicTaskControlPlaneStatus>, ChatError> {
        self.call(move |repository| repository.fail_next_exhausted_public_task_binding(now))
            .await
    }

    pub async fn load_create_session_dispatch(
        &self,
        operation_id: uuid::Uuid,
    ) -> Result<CreateSessionDispatch, ChatError> {
        self.call(move |repository| repository.load_create_session_dispatch(operation_id))
            .await
    }

    pub async fn bind_public_task(
        &self,
        create_operation_id: uuid::Uuid,
        public_task_id: uuid::Uuid,
        now: i64,
    ) -> Result<PublicTaskControlPlaneStatus, ChatError> {
        self.call(move |repository| {
            repository.bind_public_task(create_operation_id, public_task_id, now)
        })
        .await
    }

    pub async fn transition_public_task_binding(
        &self,
        create_operation_id: uuid::Uuid,
        state: PublicTaskBindingState,
        issue_code: String,
        next_attempt_at: Option<i64>,
        now: i64,
    ) -> Result<PublicTaskControlPlaneStatus, ChatError> {
        self.call(move |repository| {
            repository.transition_public_task_binding(
                create_operation_id,
                state,
                &issue_code,
                next_attempt_at,
                now,
            )
        })
        .await
    }

    pub async fn public_task_control_plane_status(
        &self,
        session_id: uuid::Uuid,
    ) -> Result<PublicTaskControlPlaneStatus, ChatError> {
        self.call(move |repository| repository.public_task_control_plane_status(session_id))
            .await
    }

    pub async fn fail_bound_public_task_binding(
        &self,
        create_operation_id: uuid::Uuid,
        issue_code: String,
        now: i64,
    ) -> Result<PublicTaskControlPlaneStatus, ChatError> {
        self.call(move |repository| {
            repository.fail_bound_public_task_binding(create_operation_id, &issue_code, now)
        })
        .await
    }

    pub async fn resume_blocked_public_tasks(
        &self,
        authorization_revision: u64,
        now: i64,
    ) -> Result<usize, ChatError> {
        self.call(move |repository| {
            repository.resume_blocked_public_tasks(authorization_revision, now)
        })
        .await
    }

    pub async fn bind_host_session_and_enqueue_turn(
        &self,
        create_operation_id: uuid::Uuid,
        task_id: uuid::Uuid,
        agent_session_id: uuid::Uuid,
        codex_thread_id: uuid::Uuid,
    ) -> Result<(), ChatError> {
        self.call(move |repository| {
            repository.bind_host_session_and_enqueue_turn(
                create_operation_id,
                task_id,
                agent_session_id,
                codex_thread_id,
            )
        })
        .await
    }

    pub async fn load_start_turn_dispatch(
        &self,
        operation_id: uuid::Uuid,
    ) -> Result<StartTurnDispatch, ChatError> {
        self.call(move |repository| repository.load_start_turn_dispatch(operation_id))
            .await
    }

    pub async fn start_turn_payload_version(
        &self,
        operation_id: uuid::Uuid,
    ) -> Result<i64, ChatError> {
        self.call(move |repository| repository.start_turn_payload_version(operation_id))
            .await
    }

    pub async fn load_start_turn_dispatch_v2(
        &self,
        operation_id: uuid::Uuid,
    ) -> Result<StartTurnDispatchV2, ChatError> {
        self.call(move |repository| repository.load_start_turn_dispatch_v2(operation_id))
            .await
    }

    pub async fn enqueue_interrupt(
        &self,
        session_id: uuid::Uuid,
        operation_id: uuid::Uuid,
    ) -> Result<uuid::Uuid, ChatError> {
        self.call(move |repository| repository.enqueue_interrupt(session_id, operation_id))
            .await
    }

    pub async fn load_interrupt_dispatch(
        &self,
        operation_id: uuid::Uuid,
    ) -> Result<InterruptTurnDispatch, ChatError> {
        self.call(move |repository| repository.load_interrupt_dispatch(operation_id))
            .await
    }

    pub async fn complete_interrupt(&self, operation_id: uuid::Uuid) -> Result<(), ChatError> {
        self.call(move |repository| repository.complete_interrupt(operation_id))
            .await
    }

    pub async fn accept_native_turn(
        &self,
        operation_id: uuid::Uuid,
        runtime_turn_id: uuid::Uuid,
        host_instance_nonce: String,
    ) -> Result<(), ChatError> {
        self.call(move |r| {
            r.accept_native_turn(operation_id, runtime_turn_id, &host_instance_nonce)
        })
        .await
    }
    pub async fn native_host_origin(
        &self,
        session_id: uuid::Uuid,
        turn_id: uuid::Uuid,
    ) -> Result<Option<String>, ChatError> {
        self.call(move |r| r.native_host_origin(session_id, turn_id))
            .await
    }
    #[cfg(test)]
    pub async fn suspend_started_turn_retry(
        &self,
        operation_id: uuid::Uuid,
        runtime_turn_id: uuid::Uuid,
    ) -> Result<(), ChatError> {
        self.call(move |repository| {
            repository.suspend_started_turn_retry(operation_id, runtime_turn_id)
        })
        .await
    }

    pub async fn suspend_uncertain_start_turn(
        &self,
        operation_id: uuid::Uuid,
    ) -> Result<(), ChatError> {
        self.call(move |repository| repository.suspend_uncertain_start_turn(operation_id))
            .await
    }

    pub async fn reschedule_outbox(
        &self,
        operation_id: uuid::Uuid,
        next_attempt_at: i64,
    ) -> Result<(), ChatError> {
        self.call(move |repository| repository.reschedule_outbox(operation_id, next_attempt_at))
            .await
    }

    pub async fn fail_outbox(&self, operation_id: uuid::Uuid) -> Result<(), ChatError> {
        self.call(move |repository| repository.fail_outbox(operation_id))
            .await
    }

    pub async fn record_failed_start_turn_submission(
        &self,
        operation_id: uuid::Uuid,
        terminal_at: i64,
    ) -> Result<super::database::FailedStartTurnProjection, ChatError> {
        self.call(move |repository| {
            repository.record_failed_start_turn_submission(operation_id, terminal_at)
        })
        .await
    }

    pub async fn active_turn_context(
        &self,
        session_id: uuid::Uuid,
    ) -> Result<ActiveTurnContext, ChatError> {
        self.call(move |repository| repository.active_turn_context(session_id))
            .await
    }

    pub async fn permission_state(
        &self,
        session_id: Option<uuid::Uuid>,
    ) -> Result<super::runtime_permissions::PermissionState, ChatError> {
        self.call(move |r| r.permission_state(session_id)).await
    }

    pub async fn set_permission_mode(
        &self,
        session_id: Option<uuid::Uuid>,
        mode: super::runtime_permissions::PermissionMode,
        confirm_full: bool,
    ) -> Result<super::runtime_permissions::PermissionState, ChatError> {
        self.call(move |r| r.set_permission_mode(session_id, mode, confirm_full))
            .await
    }

    pub async fn runtime_approval_session_id(
        &self,
        session_id: uuid::Uuid,
    ) -> Result<Option<uuid::Uuid>, ChatError> {
        self.call(move |repository| repository.runtime_approval_session_id(session_id))
            .await
    }

    pub async fn agent_session_id_for_session(
        &self,
        session_id: uuid::Uuid,
    ) -> Result<uuid::Uuid, ChatError> {
        self.call(move |repository| repository.agent_session_id_for_session(session_id))
            .await
    }

    pub async fn clear_event_cursor_after_stream_change(
        &self,
        session_id: uuid::Uuid,
        expected: super::database::StoredEventCursor,
    ) -> Result<(), ChatError> {
        self.call(move |repository| {
            repository.clear_event_cursor_after_stream_change(session_id, &expected)
        })
        .await
    }

    pub async fn load_feat134_hydration(
        &self,
        turn_id: uuid::Uuid,
    ) -> Result<Feat134Hydration, ChatError> {
        self.call(move |repository| repository.load_feat134_hydration(turn_id))
            .await
    }

    pub async fn turn_projection_schema_version(
        &self,
        turn_id: uuid::Uuid,
    ) -> Result<Option<u8>, ChatError> {
        self.call(move |repository| repository.turn_projection_schema_version(turn_id))
            .await
    }

    pub async fn load_feat136_hydration(
        &self,
        turn_id: uuid::Uuid,
    ) -> Result<Feat134Hydration, ChatError> {
        self.call(move |repository| repository.load_feat136_hydration(turn_id))
            .await
    }

    pub async fn load_feat137_hydration(
        &self,
        turn_id: uuid::Uuid,
    ) -> Result<Feat134Hydration, ChatError> {
        self.call(move |repository| repository.load_feat137_hydration(turn_id))
            .await
    }

    pub async fn load_feat134_history_projection(
        &self,
        session_id: uuid::Uuid,
        turn_ids: Vec<uuid::Uuid>,
    ) -> Result<Feat134HistoryProjection, ChatError> {
        self.call(move |repository| {
            repository.load_feat134_history_projection(session_id, &turn_ids)
        })
        .await
    }

    pub async fn load_feat136_history_projection(
        &self,
        session_id: uuid::Uuid,
        turn_ids: Vec<uuid::Uuid>,
    ) -> Result<Feat134HistoryProjection, ChatError> {
        self.call(move |repository| {
            repository.load_feat136_history_projection(session_id, &turn_ids)
        })
        .await
    }

    pub async fn load_feat134_history_snapshot(
        &self,
        session_id: uuid::Uuid,
        before_ordinal: Option<u64>,
        options: HistoryReadOptions,
    ) -> Result<Feat134HistorySnapshot, ChatError> {
        self.call(move |repository| {
            repository.load_feat134_history_snapshot(session_id, before_ordinal, options)
        })
        .await
    }

    pub async fn load_feat136_history_snapshot(
        &self,
        session_id: uuid::Uuid,
        before_ordinal: Option<u64>,
        options: HistoryReadOptions,
    ) -> Result<Feat134HistorySnapshot, ChatError> {
        self.call(move |repository| {
            repository.load_feat136_history_snapshot(session_id, before_ordinal, options)
        })
        .await
    }

    pub async fn load_feat137_history_snapshot(
        &self,
        session_id: uuid::Uuid,
        before_ordinal: Option<u64>,
        options: HistoryReadOptions,
    ) -> Result<Feat134HistorySnapshot, ChatError> {
        self.call(move |repository| {
            repository.load_feat137_history_snapshot(session_id, before_ordinal, options)
        })
        .await
    }

    pub async fn list_sessions(
        &self,
        cursor: Option<SessionPageCursor>,
        requested_limit: Option<usize>,
    ) -> Result<SessionPage, ChatError> {
        self.call(move |repository| repository.list_sessions(cursor.as_ref(), requested_limit))
            .await
    }

    pub async fn session_summary(
        &self,
        session_id: uuid::Uuid,
    ) -> Result<SessionSummary, ChatError> {
        self.call(move |repository| repository.session_summary(session_id))
            .await
    }

    pub async fn load_history(
        &self,
        session_id: uuid::Uuid,
        before_ordinal: Option<u64>,
        requested_limit: Option<usize>,
    ) -> Result<HistoryPage, ChatError> {
        self.call(move |repository| {
            repository.load_history(session_id, before_ordinal, requested_limit)
        })
        .await
    }

    pub async fn load_reasoning(
        &self,
        turn_id: uuid::Uuid,
    ) -> Result<Vec<ReasoningItem>, ChatError> {
        self.call(move |repository| repository.load_reasoning(&turn_id.to_string()))
            .await
    }

    pub async fn enqueue_title_job(
        &self,
        session_id: uuid::Uuid,
        operation_id: uuid::Uuid,
    ) -> Result<bool, ChatError> {
        self.call(move |repository| repository.enqueue_title_job(session_id, operation_id))
            .await
    }

    pub async fn apply_model_title(
        &self,
        session_id: uuid::Uuid,
        operation_id: uuid::Uuid,
        title: String,
    ) -> Result<bool, ChatError> {
        self.call(move |repository| repository.apply_model_title(session_id, operation_id, &title))
            .await
    }

    pub async fn rename_session(
        &self,
        session_id: uuid::Uuid,
        title: String,
    ) -> Result<(), ChatError> {
        self.call(move |repository| repository.rename_session(session_id, &title))
            .await
    }

    pub async fn set_session_pinned(
        &self,
        session_id: uuid::Uuid,
        pinned: bool,
        now: i64,
    ) -> Result<(), ChatError> {
        self.call(move |repository| repository.set_session_pinned(session_id, pinned, now))
            .await
    }

    pub async fn begin_session_deletion(
        &self,
        session_id: uuid::Uuid,
        operation_id: uuid::Uuid,
        now: i64,
    ) -> Result<DeletionStatus, ChatError> {
        self.call(move |repository| {
            repository.begin_session_deletion(session_id, operation_id, now)
        })
        .await
    }

    pub async fn claim_next_deletion(
        &self,
        now: i64,
        lease_seconds: i64,
    ) -> Result<Option<ClaimedDeletion>, ChatError> {
        self.call(move |repository| repository.claim_next_deletion(now, lease_seconds))
            .await
    }

    pub async fn record_cleanup_surfaces(
        &self,
        operation_id: uuid::Uuid,
        host_state: CleanupSurfaceState,
        runtime_state: CleanupSurfaceState,
        outcome_code: String,
        next_attempt_at: i64,
    ) -> Result<(), ChatError> {
        self.call(move |repository| {
            repository.record_cleanup_surfaces(
                operation_id,
                host_state,
                runtime_state,
                &outcome_code,
                next_attempt_at,
            )
        })
        .await
    }

    pub async fn reschedule_deletion(
        &self,
        operation_id: uuid::Uuid,
        next_attempt_at: i64,
    ) -> Result<(), ChatError> {
        self.call(move |repository| repository.reschedule_deletion(operation_id, next_attempt_at))
            .await
    }

    pub async fn complete_local_deletion(&self, operation_id: uuid::Uuid) -> Result<(), ChatError> {
        self.call(move |repository| repository.complete_local_deletion(operation_id))
            .await
    }

    pub async fn finalize_deletion_receipt(
        &self,
        operation_id: uuid::Uuid,
        completed_at: i64,
    ) -> Result<DeletionStatus, ChatError> {
        self.call(move |repository| {
            repository.finalize_deletion_receipt(operation_id, completed_at)
        })
        .await
    }

    pub async fn deletion_status(
        &self,
        operation_id: uuid::Uuid,
    ) -> Result<Option<DeletionStatus>, ChatError> {
        self.call(move |repository| repository.deletion_status(operation_id))
            .await
    }

    pub async fn deletion_status_for_session(
        &self,
        session_id: uuid::Uuid,
    ) -> Result<Option<DeletionStatus>, ChatError> {
        self.call(move |repository| repository.deletion_status_for_session(session_id))
            .await
    }

    pub async fn recovery_snapshot(&self) -> Result<RecoverySnapshot, ChatError> {
        self.call(|repository| repository.recovery_snapshot()).await
    }

    pub(crate) async fn feat126_resume_candidates(
        &self,
    ) -> Result<Vec<Feat126ResumeCandidate>, ChatError> {
        self.call(|repository| repository.feat126_resume_candidates())
            .await
    }

    pub async fn purge_expired_deletion_receipts(&self, now: i64) -> Result<usize, ChatError> {
        self.call(move |repository| repository.purge_expired_deletion_receipts(now))
            .await
    }

    pub async fn outbox_state(&self, operation_id: uuid::Uuid) -> Result<OutboxState, ChatError> {
        self.call(move |repository| repository.outbox_state(operation_id))
            .await
    }
}
