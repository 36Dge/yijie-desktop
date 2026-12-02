use super::error::ChatError;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    #[default]
    Ask,
    Auto,
    Full,
}

impl PermissionMode {
    pub(super) fn new_chat_default() -> Self {
        if enabled() {
            Self::Full
        } else {
            Self::Ask
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Auto => "auto",
            Self::Full => "full",
        }
    }
    pub fn parse(value: &str) -> Result<Self, ChatError> {
        match value {
            "ask" => Ok(Self::Ask),
            "auto" => Ok(Self::Auto),
            "full" => Ok(Self::Full),
            _ => Err(ChatError::DatabaseUnavailable),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PermissionState {
    pub mode: PermissionMode,
    pub full_access_confirmed: bool,
    pub busy: bool,
}

impl PermissionState {
    pub(super) fn authorized_mode(&self) -> PermissionMode {
        if self.mode == PermissionMode::Full && !self.full_access_confirmed {
            PermissionMode::Ask
        } else {
            self.mode
        }
    }
}

// Workspace-only approvals issued by older account clients cannot authorize
// machine-wide access. Older writers never populate this consent ledger.
pub(super) fn upgrade_workspace_consent(
    db: &mut rusqlite::Connection,
    scope: &super::database::ChatScope,
) -> Result<(), ChatError> {
    use super::error::map_sqlite_error;
    use rusqlite::params;
    let tx = db.transaction().map_err(map_sqlite_error)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS personal_machine_consents (
        owner_user_id TEXT NOT NULL, tenant_id TEXT NOT NULL, resource TEXT NOT NULL,
        PRIMARY KEY(owner_user_id,tenant_id,resource))",
    )
    .map_err(map_sqlite_error)?;
    let ids = params![scope.owner_user_id, scope.tenant_id];
    if tx
        .execute(
            "INSERT OR IGNORE INTO personal_machine_consents VALUES(?1,?2,'upgrade')",
            ids,
        )
        .map_err(map_sqlite_error)?
        == 1
    {
        tx.execute(
            "UPDATE chat_permission_preferences SET full_access_confirmed=0
            WHERE owner_user_id=?1 AND tenant_id=?2",
            ids,
        )
        .map_err(map_sqlite_error)?;
        tx.execute(
            "UPDATE chat_task_permissions SET mode='ask' WHERE mode='full' AND session_id IN
            (SELECT id FROM chat_sessions WHERE owner_user_id=?1 AND tenant_id=?2)",
            ids,
        )
        .map_err(map_sqlite_error)?;
    }
    tx.commit().map_err(map_sqlite_error)
}

pub(super) fn machine_consent(
    db: &rusqlite::Connection,
    owner: &str,
    tenant: &str,
    resource: &str,
) -> Result<bool, ChatError> {
    if !crate::native_auth::personal::requested() {
        return Ok(true);
    }
    db.query_row("SELECT EXISTS(SELECT 1 FROM personal_machine_consents WHERE owner_user_id=?1 AND tenant_id=?2 AND resource=?3)",
        rusqlite::params![owner,tenant,resource], |row| row.get(0)).map_err(super::error::map_sqlite_error)
}

pub(super) fn record_machine_consent(
    db: &rusqlite::Connection,
    owner: &str,
    tenant: &str,
    resource: &str,
) -> Result<(), ChatError> {
    if crate::native_auth::personal::requested() {
        db.execute(
            "INSERT OR IGNORE INTO personal_machine_consents VALUES(?1,?2,?3)",
            rusqlite::params![owner, tenant, resource],
        )
        .map_err(super::error::map_sqlite_error)?;
    }
    Ok(())
}

// Same-source adapter for the dedicated Host Runtime permissions OpenAPI.
// Neither raw JSON-RPC IDs nor raw commands are persisted in this projection.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeApproval {
    pub id: uuid::Uuid,
    pub kind: String,
    pub summary: String,
    pub scope: String,
    pub reason: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<super::native_conversation_generated::McpApprovalScope>,
}

// Only a local handle leaves the callback owner; executable response JSON
// and rule payloads cannot be supplied by the renderer.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeApprovalOption {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

pub fn native_choice_handle(value: &str) -> bool {
    value
        .strip_prefix("native_")
        .and_then(|s| s.parse::<u8>().ok().map(|n| (s, n)))
        .is_some_and(|(s, n)| n < 128 && n.to_string() == s)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntimeApprovalSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_choices: Option<std::collections::BTreeMap<uuid::Uuid, Vec<NativeApprovalOption>>>,
    pub requests: Vec<RuntimeApproval>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_prefixes: Option<std::collections::BTreeMap<uuid::Uuid, Vec<String>>>,
}

impl RuntimeApprovalSnapshot {
    pub fn validate(&self) -> Result<(), ChatError> {
        let mut ids = std::collections::HashSet::new();
        if self.requests.len() > 128 {
            return Err(ChatError::OrchestrationUnavailable);
        }
        for item in &self.requests {
            let mcp_valid = match &item.mcp {
                Some(scope) => {
                    item.kind == "mcp"
                        && scope.server == "sorftime"
                        && scope.tool == "product_detail"
                        && scope.marketplace == "US"
                        && scope.asin.len() == 10
                        && scope
                            .asin
                            .bytes()
                            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                }
                None => item.kind != "mcp",
            };
            if !mcp_valid
                || item.id.is_nil()
                || !ids.insert(item.id)
                || ![
                    "command",
                    "file_change",
                    "permissions",
                    "auto_review",
                    "mcp",
                ]
                .contains(&item.kind.as_str())
                || ![
                    "pending",
                    "approved",
                    "rejected",
                    "unavailable",
                    "cancelled",
                ]
                .contains(&item.status.as_str())
                || [&item.summary, &item.scope, &item.reason]
                    .iter()
                    .any(|s| s.len() > 16384)
            {
                return Err(ChatError::OrchestrationUnavailable);
            }
        }
        if let Some(choices) = &self.command_prefixes {
            for (id, prefix) in choices {
                if !self
                    .requests
                    .iter()
                    .any(|r| r.id == *id && r.kind == "command" && r.status == "pending")
                    || prefix.is_empty()
                    || prefix.len() > 64
                    || prefix.iter().any(|arg| arg.is_empty() || arg.len() > 256)
                {
                    return Err(ChatError::OrchestrationUnavailable);
                }
            }
        }
        if let Some(choices) = &self.native_choices {
            for (id, offers) in choices {
                let mut unique = std::collections::HashSet::new();
                if !self
                    .requests
                    .iter()
                    .any(|r| r.id == *id && r.status == "pending")
                    || offers.is_empty()
                    || offers.len() > 128
                    || offers.iter().any(|o| {
                        !native_choice_handle(&o.id)
                            || !unique.insert(&o.id)
                            || o.label.is_empty()
                            || o.label.len() > 16384
                            || o.kind.as_deref().is_some_and(|s| s.len() > 64)
                            || o.detail.as_deref().is_some_and(|s| s.len() > 4096)
                    })
                {
                    return Err(ChatError::OrchestrationUnavailable);
                }
            }
        }
        Ok(())
    }
}

pub fn enabled() -> bool {
    std::env::var("YIJIE_RUNTIME_PERMISSIONS_ENABLED").as_deref() == Ok("true")
        && (crate::native_auth::personal::requested()
            || crate::local_profile::LocalRuntimeProfile::from_environment()
                .is_ok_and(|p| p.is_demo_fast()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workspace_consent_upgrade_is_scoped_and_idempotent() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE chat_sessions(id TEXT PRIMARY KEY,owner_user_id TEXT,tenant_id TEXT);
            CREATE TABLE chat_task_permissions(session_id TEXT, mode TEXT);
            CREATE TABLE chat_permission_preferences(owner_user_id TEXT,tenant_id TEXT,full_access_confirmed INTEGER);").unwrap();
        let scope = super::super::database::ChatScope::new(
            uuid::Uuid::now_v7().to_string(),
            uuid::Uuid::now_v7().to_string(),
        )
        .unwrap();
        let ids = rusqlite::params![scope.owner_user_id, scope.tenant_id];
        db.execute("INSERT INTO chat_sessions VALUES('own',?1,?2)", ids)
            .unwrap();
        db.execute(
            "INSERT INTO chat_permission_preferences VALUES(?1,?2,1)",
            ids,
        )
        .unwrap();
        db.execute_batch(
            "INSERT INTO chat_sessions VALUES('other','other-owner','other-tenant');
            INSERT INTO chat_task_permissions VALUES('own','full'),('other','full');",
        )
        .unwrap();
        upgrade_workspace_consent(&mut db, &scope).unwrap();
        let mode = |db: &rusqlite::Connection, session: &str| {
            db.query_row(
                "SELECT mode FROM chat_task_permissions WHERE session_id=?1",
                [session],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
        };
        assert_eq!(mode(&db, "own"), "ask");
        assert_eq!(mode(&db, "other"), "full");
        let confirmed: bool = db
            .query_row(
                "SELECT full_access_confirmed FROM chat_permission_preferences",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!confirmed);
        db.execute(
            "UPDATE chat_task_permissions SET mode='full' WHERE session_id='own'",
            [],
        )
        .unwrap();
        upgrade_workspace_consent(&mut db, &scope).unwrap();
        assert_eq!(mode(&db, "own"), "full");
    }

    #[test]
    fn feat152_permission_state_matches_private_contract() {
        let schema: serde_json::Value = serde_json::from_str(include_str!(
            "../../schemas/chat-runtime-permissions-v1.schema.json"
        ))
        .unwrap();
        let state = PermissionState {
            mode: PermissionMode::Auto,
            full_access_confirmed: false,
            busy: false,
        };
        let value = serde_json::to_value(&state).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"mode":"auto","fullAccessConfirmed":false,"busy":false})
        );
        for key in schema["definitions"]["PermissionState"]["required"]
            .as_array()
            .unwrap()
        {
            assert!(value.get(key.as_str().unwrap()).is_some());
        }
        assert_eq!(
            schema["definitions"]["PermissionMode"]["enum"],
            serde_json::json!(["ask", "auto", "full"])
        );
    }
}
