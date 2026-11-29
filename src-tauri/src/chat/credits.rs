use super::database::ChatRepository;
use super::error::ChatError;
use rusqlite::{params, OptionalExtension};
use uuid::Uuid;

impl ChatRepository {
    /// Historical turns retain their own native thread even if the session has
    /// subsequently selected another model/thread. Only Native can resolve it.
    pub(super) fn credit_target(
        &self,
        session: Uuid,
        turn: Uuid,
    ) -> Result<Option<(Uuid, Uuid)>, ChatError> {
        self.session_summary(session)?;
        if self.deletion_status_for_session(session)?.is_some() {
            return Err(ChatError::NotFound);
        }
        let row: Option<(String, String)> = self
            .connection
            .query_row(
                "SELECT b.runtime_thread_id,b.runtime_turn_id FROM chat_native_bindings b
             JOIN chat_turns t ON t.id=b.turn_id AND t.session_id=b.session_id
             JOIN chat_sessions s ON s.id=b.session_id
             WHERE b.session_id=?1 AND b.turn_id=?2 AND t.runtime_turn_id=b.runtime_turn_id
               AND s.owner_user_id=?3 AND s.tenant_id=?4",
                params![
                    session.to_string(),
                    turn.to_string(),
                    self.scope.owner_user_id,
                    self.scope.tenant_id
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|_| ChatError::DatabaseUnavailable)?;
        row.map(|(thread, turn)| {
            let parse = |s: &str| {
                Uuid::parse_str(s)
                    .ok()
                    .filter(|id| !id.is_nil())
                    .ok_or(ChatError::ConversationConflict)
            };
            Ok((parse(&thread)?, parse(&turn)?))
        })
        .transpose()
    }
}
