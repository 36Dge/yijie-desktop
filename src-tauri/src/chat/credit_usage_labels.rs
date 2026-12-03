use super::database::ChatRepository;
use super::error::{map_sqlite_error, ChatError};
use super::ChatRuntime;
use crate::native_auth::{personal::Workspace, NativeAuthError, NativeAuthRuntime};
use rusqlite::params;
use serde::Serialize;
use uuid::Uuid;

#[derive(Serialize)]
struct DisplayLabel {
    task_title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct SendLabel {
    send_id: Uuid,
    display: DisplayLabel,
}

impl ChatRepository {
    pub(super) fn usage_label_batch(&self) -> Result<(i64, Vec<SendLabel>), ChatError> {
        let exists: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='personal_send_intents')", [], |r| r.get(0)
        ).map_err(map_sqlite_error)?;
        if !exists {
            return Ok((0, Vec::new()));
        }
        self.connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS personal_usage_label_progress (
            singleton INTEGER PRIMARY KEY CHECK(singleton=1), last_row INTEGER NOT NULL)",
            )
            .map_err(map_sqlite_error)?;
        let mut query = self.connection.prepare("SELECT i.rowid,i.send_id,i.session_id,i.turn_id FROM personal_send_intents i
            JOIN chat_sessions s ON s.id=i.session_id JOIN chat_turns t ON t.session_id=s.id AND t.id=i.turn_id
            WHERE s.owner_user_id=?1 AND s.tenant_id=?2 AND i.send_id IS NOT NULL
            AND NOT EXISTS(SELECT 1 FROM chat_deletion_jobs j WHERE j.session_id=s.id)
            AND i.rowid>coalesce((SELECT last_row FROM personal_usage_label_progress WHERE singleton=1),0)
            ORDER BY i.rowid LIMIT 10").map_err(map_sqlite_error)?;
        let mut rows = query
            .query(params![self.scope.owner_user_id, self.scope.tenant_id])
            .map_err(map_sqlite_error)?;
        let mut labels = Vec::new();
        let mut last = 0;
        while let Some(row) = rows.next().map_err(map_sqlite_error)? {
            let id = |index| {
                let text: String = row.get(index).map_err(map_sqlite_error)?;
                Uuid::parse_str(&text).map_err(|_| ChatError::DatabaseCorrupt)
            };
            let session = id(2)?;
            let display = DisplayLabel {
                task_title: self
                    .session_summary(session)?
                    .title
                    .chars()
                    .take(255)
                    .collect(),
                model: self.turn_model_profile(session, id(3)?)?,
            };
            labels.push(SendLabel {
                send_id: id(1)?,
                display,
            });
            last = row.get(0).map_err(map_sqlite_error)?;
        }
        Ok((last, labels))
    }
}

impl ChatRuntime {
    pub(crate) async fn sync_usage_labels(
        &self,
        auth: &NativeAuthRuntime,
        ws: Workspace,
    ) -> Result<(), NativeAuthError> {
        static SYNC: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _guard = SYNC.lock().await;
        if !self.matches_personal(ws) || auth.personal_current().await? != ws {
            return Err(NativeAuthError::InvalidTenant);
        }
        let db = self
            .database()
            .await
            .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
        loop {
            let (last, batch) = db
                .call(|r| r.usage_label_batch())
                .await
                .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
            if batch.is_empty() {
                return Ok(());
            }
            auth.fill_usage_labels(ws, &batch).await?;
            // Advance only after the server acknowledged the whole batch. A replay is idempotent.
            db.call(move |r| {
                r.connection
                    .execute(
                        "INSERT INTO personal_usage_label_progress VALUES(1,?1)
                    ON CONFLICT(singleton) DO UPDATE SET last_row=max(last_row,excluded.last_row)",
                        [last],
                    )
                    .map_err(map_sqlite_error)?;
                Ok(())
            })
            .await
            .map_err(|_| NativeAuthError::SecureStorageUnavailable)?;
        }
    }
}
