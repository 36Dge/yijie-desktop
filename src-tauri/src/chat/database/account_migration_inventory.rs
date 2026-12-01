use super::{
    apply_raw_key, validate_owner_only_directory, validate_owner_only_file, DATABASE_FILE_NAME,
};
use crate::chat::keychain::{DatabaseKeyStore, ProtectedDatabaseKeyStore};
use crate::local_profile::{DEMO_FAST_OWNER_USER_ID, DEMO_FAST_TENANT_ID};
use rusqlite::{params, Connection, OpenFlags};
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

/// Operator-only inspection of the original daily database. It returns aggregate
/// counts; no session content, file path, key, or reusable authorization leaves Native.
#[test]
#[ignore = "explicit FEAT-179 read-only inventory of the original daily installation"]
fn inspect_daily_source_counts() {
    assert_eq!(
        std::env::var("YIJIE_ACCOUNT_SOURCE_INVENTORY").as_deref(),
        Ok("read-only")
    );
    let _guard = crate::single_instance::acquire("com.yijie.ai", false)
        .expect("close the daily application normally before inspecting its source");
    let root = PathBuf::from(std::env::var_os("HOME").unwrap())
        .join("Library/Application Support/com.yijie.ai/demo-fast-v1");
    assert_eq!(root.canonicalize().unwrap(), root);
    let metadata = root.metadata().unwrap();
    assert!(
        metadata.is_dir()
            && metadata.uid() == unsafe { libc::geteuid() }
            && metadata.mode() & 0o022 == 0
    );
    let chat = root.join("chat");
    let secrets = root.join("secrets");
    for dir in [&chat, &secrets] {
        validate_owner_only_directory(dir).unwrap();
    }
    let file = chat.join(DATABASE_FILE_NAME);
    let keyfile = secrets.join("chat-sqlcipher-v1.secret");
    validate_owner_only_file(&file).unwrap();
    validate_owner_only_file(&keyfile).unwrap();
    let key = ProtectedDatabaseKeyStore::new_local_demo(keyfile)
        .unwrap()
        .load_or_create(true)
        .unwrap();
    let mut db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    apply_raw_key(&db, &key).unwrap();
    db.pragma_update(None, "query_only", true).unwrap();
    let tx = db.transaction().unwrap();
    let mut counts = BTreeMap::new();
    for (name, query) in [
        ("projects", "SELECT count(*) FROM chat_projects WHERE owner_user_id=?1 AND tenant_id=?2"),
        ("user_project_active", "SELECT count(*) FROM chat_projects WHERE owner_user_id=?1 AND tenant_id=?2 AND workspace_source='user_project' AND removed_at IS NULL"),
        ("user_project_removed", "SELECT count(*) FROM chat_projects WHERE owner_user_id=?1 AND tenant_id=?2 AND workspace_source='user_project' AND removed_at IS NOT NULL"),
        ("managed_chat_projects", "SELECT count(*) FROM chat_projects WHERE owner_user_id=?1 AND tenant_id=?2 AND workspace_source='managed_chat'"),
        ("managed_schedule_projects", "SELECT count(*) FROM chat_projects WHERE owner_user_id=?1 AND tenant_id=?2 AND workspace_source='managed_schedule'"),
        ("sessions", "SELECT count(*) FROM chat_sessions WHERE owner_user_id=?1 AND tenant_id=?2"),
        ("messages", "SELECT count(*) FROM chat_messages m JOIN chat_sessions s ON s.id=m.session_id WHERE s.owner_user_id=?1 AND s.tenant_id=?2"),
        ("turns", "SELECT count(*) FROM chat_turns t JOIN chat_sessions s ON s.id=t.session_id WHERE s.owner_user_id=?1 AND s.tenant_id=?2"),
        ("task_bindings", "SELECT count(*) FROM chat_public_task_bindings b JOIN chat_sessions s ON s.id=b.session_id WHERE s.owner_user_id=?1 AND s.tenant_id=?2"),
        ("attachments", "SELECT count(*) FROM chat_attachments WHERE owner_user_id=?1 AND tenant_id=?2"),
        ("attachment_content_within_retention", "SELECT count(*) FROM chat_attachments WHERE owner_user_id=?1 AND tenant_id=?2 AND state<>'expired' AND expires_at>unixepoch() AND content_blob IS NOT NULL"),
        ("artifacts", "SELECT count(*) FROM chat_output_artifacts WHERE owner_user_id=?1 AND tenant_id=?2"),
        ("plans", "SELECT count(*) FROM chat_scheduled_plans WHERE owner_user_id=?1 AND tenant_id=?2"),
        ("scheduled_runs", "SELECT count(*) FROM chat_scheduled_runs WHERE owner_user_id=?1 AND tenant_id=?2"),
        ("connector_installations", "SELECT count(*) FROM chat_connector_installations WHERE owner_user_id=?1 AND tenant_id=?2 AND installed=1"),
        ("connector_credential_references", "SELECT count(*) FROM chat_connector_installations WHERE owner_user_id=?1 AND tenant_id=?2 AND credential_ref IS NOT NULL"),
        ("outbox_pending_or_inflight", "SELECT count(*) FROM chat_outbox o JOIN chat_sessions s ON s.id=o.session_id WHERE s.owner_user_id=?1 AND s.tenant_id=?2 AND o.state IN ('pending','inflight')"),
    ] {
        let count: i64 = tx.query_row(query, params![DEMO_FAST_OWNER_USER_ID, DEMO_FAST_TENANT_ID], |row| row.get(0))
            .unwrap_or_else(|_| panic!("source schema unavailable for {name}"));
        counts.insert(name, count);
    }
    assert_eq!(counts["projects"], counts["user_project_active"] + counts["user_project_removed"]
        + counts["managed_chat_projects"] + counts["managed_schedule_projects"]);
    if let Some(run) = std::env::var_os("YIJIE_ACCOUNT_ASSET_PLAN") {
        let run=uuid::Uuid::parse_str(run.to_str().unwrap()).unwrap();
        let folder=PathBuf::from(std::env::var_os("HOME").unwrap()).join("Library/Application Support/ai.yijie.feat178/environment/migrations").join(run.to_string());
        validate_owner_only_directory(&folder).unwrap();
        assert_eq!(folder.canonicalize().unwrap(),folder);
        let mut q=tx.prepare("SELECT installation_id,service_id,desired_enabled,credential_ref IS NOT NULL FROM chat_connector_installations WHERE owner_user_id=?1 AND tenant_id=?2 AND installed=1 ORDER BY service_id").unwrap();
        let rows:Vec<_>=q.query_map(params![DEMO_FAST_OWNER_USER_ID,DEMO_FAST_TENANT_ID],|row|Ok(serde_json::json!({
            "source_installation":row.get::<_,String>(0)?, "service":row.get::<_,String>(1)?,
            "desired_enabled":row.get::<_,bool>(2)?, "requires_reauthorization":row.get::<_,bool>(3)?
        }))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        drop(q);
        // New live folder grants require an explicit choice by the receiver.
        // The original installation currently has zero live user bookmarks.
        assert_eq!(counts["user_project_active"],0,"live user projects require separate bookmark review");
        let content=serde_json::to_vec(&serde_json::json!({"schema_version":1,"run":run,"counts":counts,"connectors":rows})).unwrap();
        let file=folder.join("native-assets.json");
        use std::os::unix::fs::OpenOptionsExt;
        use std::io::Write;
        match std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&file) {
            Ok(mut f)=>{f.write_all(&content).unwrap();f.sync_all().unwrap();}
            Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{validate_owner_only_file(&file).unwrap();assert!(std::fs::read(file).unwrap()==content,"native inventory has changed");}
            Err(_)=>panic!("unable to persist private source facts")
        }
    }
    tx.rollback().unwrap();
    println!(
        "FEAT179_DAILY_COUNTS {}",
        serde_json::to_string(&counts).unwrap()
    );
}
