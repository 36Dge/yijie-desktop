use super::error::ChatError;
use crate::feat126_secure_storage::{
    EphemeralSecretFile, EphemeralSecretRole, Feat126SecureStorageProfile,
};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::Arc;
use zeroize::{Zeroize, ZeroizeOnDrop};

pub const DATABASE_KEYCHAIN_SERVICE: &str = "com.yijie.ai.chat-db";
pub const DATABASE_KEYCHAIN_ACCOUNT: &str = "default-v1";
pub const RECEIPT_KEYCHAIN_SERVICE: &str = "com.yijie.ai.chat-receipt";
pub const RECEIPT_KEYCHAIN_ACCOUNT: &str = "default-v1";

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct DatabaseKey([u8; 32]);

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct ReceiptKey([u8; 32]);

impl DatabaseKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn expose(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for DatabaseKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DatabaseKey([REDACTED])")
    }
}

impl ReceiptKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub(crate) fn expose(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for ReceiptKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ReceiptKey([REDACTED])")
    }
}

pub trait DatabaseKeyStore: Send + Sync {
    fn load_or_create(&self, database_exists: bool) -> Result<DatabaseKey, ChatError>;
}

pub trait ReceiptKeyStore: Send + Sync {
    fn load_or_create(&self, database_exists: bool) -> Result<ReceiptKey, ChatError>;
}

pub enum ProtectedDatabaseKeyStore {
    Ephemeral(EphemeralSecretFile),
    LocalDemo(LocalDemoSecretFile),
    #[cfg(target_os = "macos")]
    Protected(std::sync::Arc<keyring_core::Entry>),
}

pub enum ProtectedReceiptKeyStore {
    Ephemeral(EphemeralSecretFile),
    LocalDemo(LocalDemoSecretFile),
    #[cfg(target_os = "macos")]
    Protected(std::sync::Arc<keyring_core::Entry>),
}

pub(super) fn personal_stores(
    scope: &super::database::ChatScope,
) -> Result<(ProtectedDatabaseKeyStore, ProtectedReceiptKeyStore), ChatError> {
    #[cfg(target_os = "macos")]
    {
        use keyring_core::api::CredentialStoreApi;
        let store = apple_native_keyring_store::protected::Store::new()
            .map_err(|_| ChatError::SecureStorageUnavailable)?;
        let account = match crate::personal_account::ledger_rehearsal_run() {
            Some(run) => format!(
                "ledger-rehearsal/{run}/{}/{}",
                scope.owner_user_id, scope.tenant_id
            ),
            None => format!("{}/{}", scope.owner_user_id, scope.tenant_id),
        };
        let policy =
            std::collections::HashMap::from([("access-policy", "when-unlocked-this-device-only")]);
        let entry = |service| {
            store
                .build(service, &account, Some(&policy))
                .map(std::sync::Arc::new)
                .map_err(|_| ChatError::SecureStorageUnavailable)
        };
        Ok((
            ProtectedDatabaseKeyStore::Protected(entry("ai.yijie.feat178.chat-db")?),
            ProtectedReceiptKeyStore::Protected(entry("ai.yijie.feat178.receipts")?),
        ))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = scope;
        Err(ChatError::SecureStorageUnavailable)
    }
}
pub(super) fn release_ledger_rehearsal_keys(
    scope: &super::database::ChatScope,
) -> Result<(), ChatError> {
    if crate::personal_account::ledger_rehearsal_run().is_none() {
        return Err(ChatError::ScopeDenied);
    }
    #[cfg(target_os = "macos")]
    if let (
        ProtectedDatabaseKeyStore::Protected(database),
        ProtectedReceiptKeyStore::Protected(receipt),
    ) = personal_stores(scope)?
    {
        for entry in [database, receipt] {
            match entry.delete_credential() {
                Ok(()) | Err(keyring_core::Error::NoEntry) => {}
                Err(_) => return Err(ChatError::SecureStorageUnavailable),
            }
        }
        return Ok(());
    }
    Err(ChatError::SecureStorageUnavailable)
}
impl ProtectedDatabaseKeyStore {
    pub fn new(profile: Option<Arc<Feat126SecureStorageProfile>>) -> Result<Self, ChatError> {
        if let Some(secret) = profile
            .as_ref()
            .and_then(|profile| profile.ephemeral_secret_file(EphemeralSecretRole::ChatSqlcipher))
        {
            return Ok(Self::Ephemeral(secret));
        }
        #[cfg(target_os = "macos")]
        {
            use keyring_core::api::CredentialStoreApi;
            use std::collections::HashMap;

            let store = apple_native_keyring_store::protected::Store::new()
                .map_err(|_| ChatError::SecureStorageUnavailable)?;
            let modifiers = HashMap::from([("access-policy", "when-unlocked-this-device-only")]);
            let (service, account) = profile
                .as_deref()
                .map(|profile| {
                    let namespace = profile.database_namespace();
                    (namespace.service(), namespace.account())
                })
                .unwrap_or((DATABASE_KEYCHAIN_SERVICE, DATABASE_KEYCHAIN_ACCOUNT));
            let entry = store
                .build(service, account, Some(&modifiers))
                .map_err(|_| ChatError::SecureStorageUnavailable)?;
            Ok(Self::Protected(std::sync::Arc::new(entry)))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = profile;
            Err(ChatError::SecureStorageUnavailable)
        }
    }

    pub(crate) fn new_local_demo(path: PathBuf) -> Result<Self, ChatError> {
        Ok(Self::LocalDemo(LocalDemoSecretFile::new(path)?))
    }
}

impl ProtectedReceiptKeyStore {
    pub fn new(profile: Option<Arc<Feat126SecureStorageProfile>>) -> Result<Self, ChatError> {
        if let Some(secret) = profile
            .as_ref()
            .and_then(|profile| profile.ephemeral_secret_file(EphemeralSecretRole::ReceiptHmac))
        {
            return Ok(Self::Ephemeral(secret));
        }
        #[cfg(target_os = "macos")]
        {
            use keyring_core::api::CredentialStoreApi;
            use std::collections::HashMap;

            let store = apple_native_keyring_store::protected::Store::new()
                .map_err(|_| ChatError::SecureStorageUnavailable)?;
            let modifiers = HashMap::from([("access-policy", "when-unlocked-this-device-only")]);
            let (service, account) = profile
                .as_deref()
                .map(|profile| {
                    let namespace = profile.receipt_namespace();
                    (namespace.service(), namespace.account())
                })
                .unwrap_or((RECEIPT_KEYCHAIN_SERVICE, RECEIPT_KEYCHAIN_ACCOUNT));
            let entry = store
                .build(service, account, Some(&modifiers))
                .map_err(|_| ChatError::SecureStorageUnavailable)?;
            Ok(Self::Protected(std::sync::Arc::new(entry)))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = profile;
            Err(ChatError::SecureStorageUnavailable)
        }
    }

    pub(crate) fn new_local_demo(path: PathBuf) -> Result<Self, ChatError> {
        Ok(Self::LocalDemo(LocalDemoSecretFile::new(path)?))
    }
}

impl DatabaseKeyStore for ProtectedDatabaseKeyStore {
    fn load_or_create(&self, database_exists: bool) -> Result<DatabaseKey, ChatError> {
        match self {
            Self::LocalDemo(file) => file
                .load_or_create(database_exists)
                .map(DatabaseKey::from_bytes),
            Self::Ephemeral(file) => match file.load().map_err(map_ephemeral_error)? {
                Some(secret) => decode_key(secret.as_slice()),
                None if database_exists => Err(ChatError::DatabaseKeyMissing),
                None => {
                    let mut bytes = [0_u8; 32];
                    getrandom::fill(&mut bytes).map_err(|_| ChatError::SecureStorageUnavailable)?;
                    if file.create(&bytes).is_err() {
                        bytes.zeroize();
                        return Err(ChatError::SecureStorageUnavailable);
                    }
                    Ok(DatabaseKey::from_bytes(bytes))
                }
            },
            #[cfg(target_os = "macos")]
            Self::Protected(entry) => match entry.get_secret() {
                Ok(secret) => decode_key(&secret),
                Err(keyring_core::Error::NoEntry) if database_exists => {
                    Err(ChatError::DatabaseKeyMissing)
                }
                Err(keyring_core::Error::NoEntry) => {
                    let mut bytes = [0_u8; 32];
                    getrandom::fill(&mut bytes).map_err(|_| ChatError::SecureStorageUnavailable)?;
                    if entry.set_secret(&bytes).is_err() {
                        bytes.zeroize();
                        return Err(ChatError::SecureStorageUnavailable);
                    }
                    Ok(DatabaseKey::from_bytes(bytes))
                }
                Err(_) => Err(ChatError::SecureStorageUnavailable),
            },
        }
    }
}

impl ReceiptKeyStore for ProtectedReceiptKeyStore {
    fn load_or_create(&self, database_exists: bool) -> Result<ReceiptKey, ChatError> {
        match self {
            Self::LocalDemo(file) => file
                .load_or_create(database_exists)
                .map(ReceiptKey::from_bytes),
            Self::Ephemeral(file) => match file.load().map_err(map_ephemeral_error)? {
                Some(secret) => decode_receipt_key(secret.as_slice()),
                None if database_exists => Err(ChatError::DatabaseKeyMissing),
                None => {
                    let mut bytes = [0_u8; 32];
                    getrandom::fill(&mut bytes).map_err(|_| ChatError::SecureStorageUnavailable)?;
                    if file.create(&bytes).is_err() {
                        bytes.zeroize();
                        return Err(ChatError::SecureStorageUnavailable);
                    }
                    Ok(ReceiptKey::from_bytes(bytes))
                }
            },
            #[cfg(target_os = "macos")]
            Self::Protected(entry) => match entry.get_secret() {
                Ok(secret) => decode_receipt_key(&secret),
                Err(keyring_core::Error::NoEntry) if database_exists => {
                    Err(ChatError::DatabaseKeyMissing)
                }
                Err(keyring_core::Error::NoEntry) => {
                    let mut bytes = [0_u8; 32];
                    getrandom::fill(&mut bytes).map_err(|_| ChatError::SecureStorageUnavailable)?;
                    if entry.set_secret(&bytes).is_err() {
                        bytes.zeroize();
                        return Err(ChatError::SecureStorageUnavailable);
                    }
                    Ok(ReceiptKey::from_bytes(bytes))
                }
                Err(_) => Err(ChatError::SecureStorageUnavailable),
            },
        }
    }
}

#[derive(Clone)]
pub(crate) struct LocalDemoSecretFile {
    path: PathBuf,
}

impl std::fmt::Debug for LocalDemoSecretFile {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("LocalDemoSecretFile([OWNER_ONLY])")
    }
}

impl LocalDemoSecretFile {
    fn new(path: PathBuf) -> Result<Self, ChatError> {
        if !path.is_absolute() || path.file_name().is_none() {
            return Err(ChatError::SecureStorageUnavailable);
        }
        Ok(Self { path })
    }

    fn load_or_create(&self, database_exists: bool) -> Result<[u8; 32], ChatError> {
        self.prepare_parent()?;
        if let Some(key) = self.load()? {
            return Ok(key);
        }
        if database_exists {
            return Err(ChatError::DatabaseKeyMissing);
        }
        let mut key = [0_u8; 32];
        getrandom::fill(&mut key).map_err(|_| ChatError::SecureStorageUnavailable)?;
        match self.create(&key) {
            Ok(()) => Ok(key),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                key.zeroize();
                self.load()?.ok_or(ChatError::SecureStorageUnavailable)
            }
            Err(_) => {
                key.zeroize();
                Err(ChatError::SecureStorageUnavailable)
            }
        }
    }

    fn prepare_parent(&self) -> Result<(), ChatError> {
        let parent = self
            .path
            .parent()
            .ok_or(ChatError::SecureStorageUnavailable)?;
        fs::create_dir_all(parent).map_err(|_| ChatError::SecureStorageUnavailable)?;
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
            .map_err(|_| ChatError::SecureStorageUnavailable)?;
        let metadata =
            fs::symlink_metadata(parent).map_err(|_| ChatError::SecureStorageUnavailable)?;
        if metadata.file_type().is_symlink()
            || !metadata.is_dir()
            || metadata.uid() != current_uid()
            || metadata.permissions().mode() & 0o777 != 0o700
        {
            return Err(ChatError::SecureStorageUnavailable);
        }
        Ok(())
    }

    fn load(&self) -> Result<Option<[u8; 32]>, ChatError> {
        let path_metadata = match fs::symlink_metadata(&self.path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(ChatError::SecureStorageUnavailable),
        };
        if path_metadata.file_type().is_symlink()
            || !path_metadata.is_file()
            || path_metadata.uid() != current_uid()
            || path_metadata.permissions().mode() & 0o777 != 0o600
            || path_metadata.len() != 32
        {
            return Err(ChatError::SecureStorageUnavailable);
        }
        let file = File::open(&self.path).map_err(|_| ChatError::SecureStorageUnavailable)?;
        let opened = file
            .metadata()
            .map_err(|_| ChatError::SecureStorageUnavailable)?;
        if opened.dev() != path_metadata.dev() || opened.ino() != path_metadata.ino() {
            return Err(ChatError::SecureStorageUnavailable);
        }
        let mut bytes = Vec::with_capacity(32);
        file.take(33)
            .read_to_end(&mut bytes)
            .map_err(|_| ChatError::SecureStorageUnavailable)?;
        let decoded = decode_local_demo_key(&bytes)?;
        bytes.zeroize();
        Ok(Some(decoded))
    }

    fn create(&self, key: &[u8; 32]) -> Result<(), std::io::Error> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&self.path)?;
        file.write_all(key)?;
        file.sync_all()?;
        Ok(())
    }
}

fn decode_local_demo_key(bytes: &[u8]) -> Result<[u8; 32], ChatError> {
    bytes
        .try_into()
        .map_err(|_| ChatError::SecureStorageUnavailable)
}

fn current_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and does not dereference memory.
    unsafe { libc::geteuid() }
}

fn map_ephemeral_error(_error: crate::feat126_secure_storage::SecureStorageError) -> ChatError {
    ChatError::SecureStorageUnavailable
}

fn decode_key(bytes: &[u8]) -> Result<DatabaseKey, ChatError> {
    let key: [u8; 32] = bytes
        .try_into()
        .map_err(|_| ChatError::SecureStorageUnavailable)?;
    Ok(DatabaseKey::from_bytes(key))
}

fn decode_receipt_key(bytes: &[u8]) -> Result<ReceiptKey, ChatError> {
    let key: [u8; 32] = bytes
        .try_into()
        .map_err(|_| ChatError::SecureStorageUnavailable)?;
    Ok(ReceiptKey::from_bytes(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_debug_is_redacted_and_namespaces_are_separate() {
        let key = DatabaseKey::from_bytes([7; 32]);
        let receipt = ReceiptKey::from_bytes([8; 32]);
        assert_eq!(format!("{key:?}"), "DatabaseKey([REDACTED])");
        assert_eq!(format!("{receipt:?}"), "ReceiptKey([REDACTED])");
        assert_ne!(DATABASE_KEYCHAIN_SERVICE, RECEIPT_KEYCHAIN_SERVICE);
        assert_eq!(DATABASE_KEYCHAIN_ACCOUNT, "default-v1");
        assert_eq!(RECEIPT_KEYCHAIN_ACCOUNT, "default-v1");
    }

    #[test]
    fn malformed_key_is_rejected_without_echoing_it() {
        let error = decode_key(b"secret-canary").expect_err("short key must fail");
        assert_eq!(error, ChatError::SecureStorageUnavailable);
        assert!(!error.to_string().contains("secret-canary"));
        assert!(matches!(
            decode_receipt_key(b"receipt-canary"),
            Err(ChatError::SecureStorageUnavailable)
        ));
    }

    #[test]
    fn local_demo_keys_are_owner_only_separate_and_restart_stable() {
        let root = std::env::temp_dir().join(format!("yijie-local-demo-{}", uuid::Uuid::now_v7()));
        let database_path = root.join("secrets/chat-sqlcipher-v1.secret");
        let receipt_path = root.join("secrets/receipt-hmac-v1.secret");
        let database = ProtectedDatabaseKeyStore::new_local_demo(database_path.clone()).unwrap();
        let receipt = ProtectedReceiptKeyStore::new_local_demo(receipt_path.clone()).unwrap();
        let first_database = database.load_or_create(false).unwrap();
        let first_receipt = receipt.load_or_create(false).unwrap();
        assert_ne!(first_database.expose(), first_receipt.expose());
        assert_eq!(
            fs::metadata(database_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(receipt_path).unwrap().permissions().mode() & 0o777,
            0o600
        );

        let restarted_database = ProtectedDatabaseKeyStore::new_local_demo(
            root.join("secrets/chat-sqlcipher-v1.secret"),
        )
        .unwrap();
        let restarted_receipt =
            ProtectedReceiptKeyStore::new_local_demo(root.join("secrets/receipt-hmac-v1.secret"))
                .unwrap();
        assert_eq!(
            restarted_database.load_or_create(true).unwrap().expose(),
            first_database.expose()
        );
        assert_eq!(
            restarted_receipt.load_or_create(true).unwrap().expose(),
            first_receipt.expose()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ephemeral_chat_keys_are_random_separate_and_restart_stable() {
        let (root, profile) = crate::feat126_secure_storage::ephemeral_test_profile();
        let database = ProtectedDatabaseKeyStore::new(Some(profile.clone())).unwrap();
        let receipt = ProtectedReceiptKeyStore::new(Some(profile.clone())).unwrap();
        let first_database = database.load_or_create(false).unwrap();
        let first_receipt = receipt.load_or_create(false).unwrap();
        assert_ne!(first_database.expose(), first_receipt.expose());

        let restarted_database = ProtectedDatabaseKeyStore::new(Some(profile.clone())).unwrap();
        let restarted_receipt = ProtectedReceiptKeyStore::new(Some(profile.clone())).unwrap();
        assert_eq!(
            restarted_database.load_or_create(true).unwrap().expose(),
            first_database.expose()
        );
        assert_eq!(
            restarted_receipt.load_or_create(true).unwrap().expose(),
            first_receipt.expose()
        );
        crate::feat126_secure_storage::cleanup_ephemeral_test_profile(&profile).unwrap();
        assert!(!root.exists());
    }

    #[tokio::test]
    async fn ephemeral_keys_reopen_the_same_sqlcipher_database() {
        let (root, profile) = crate::feat126_secure_storage::ephemeral_test_profile();
        let chat_directory = profile.desktop_app_data().join("chat");
        let owner = uuid::Uuid::now_v7().to_string();
        let tenant = uuid::Uuid::now_v7().to_string();
        let first = crate::chat::worker::DatabaseWorker::start(
            chat_directory.clone(),
            crate::chat::database::ChatScope::new(owner.clone(), tenant.clone()).unwrap(),
            Box::new(ProtectedDatabaseKeyStore::new(Some(profile.clone())).unwrap()),
            Box::new(ProtectedReceiptKeyStore::new(Some(profile.clone())).unwrap()),
        )
        .unwrap();
        let first_version = first.schema_version().await.unwrap();
        let first_thread = first.thread_lifetime_probe();
        assert!(first_thread.upgrade().is_some());
        drop(first);
        assert!(first_thread.upgrade().is_none());

        let restarted = crate::chat::worker::DatabaseWorker::start(
            chat_directory.clone(),
            crate::chat::database::ChatScope::new(owner, tenant).unwrap(),
            Box::new(ProtectedDatabaseKeyStore::new(Some(profile.clone())).unwrap()),
            Box::new(ProtectedReceiptKeyStore::new(Some(profile.clone())).unwrap()),
        )
        .unwrap();
        assert_eq!(restarted.schema_version().await.unwrap(), first_version);
        let restarted_thread = restarted.thread_lifetime_probe();
        assert!(restarted_thread.upgrade().is_some());
        drop(restarted);
        assert!(restarted_thread.upgrade().is_none());
        std::fs::remove_dir_all(chat_directory).unwrap();
        crate::feat126_secure_storage::cleanup_ephemeral_test_profile(&profile).unwrap();
        assert!(!root.exists());
    }
}
