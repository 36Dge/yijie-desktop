use super::*;
use crate::native_auth::oidc::IssuedTokens;
use std::{fs, io, path::Path, process::Command};

// A file-backed Keychain double lets a separate test process read exactly what logout left.
struct FixtureStore {
    credential: std::path::PathBuf,
    reads: AtomicUsize,
}

#[async_trait]
impl RefreshTokenStore for FixtureStore {
    async fn save(&self, token: &StoredRefreshToken) -> Result<(), NativeAuthError> {
        fs::write(&self.credential, serde_json::to_vec(token).unwrap()).unwrap();
        Ok(())
    }

    async fn load(&self) -> Result<RefreshTokenRecord, NativeAuthError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        match fs::read(&self.credential) {
            Ok(bytes) => Ok(RefreshTokenRecord::Current(
                serde_json::from_slice(&bytes).unwrap(),
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(RefreshTokenRecord::Missing)
            }
            Err(error) => panic!("could not read the test credential: {error}"),
        }
    }

    async fn delete(&self) -> Result<(), NativeAuthError> {
        fs::remove_file(&self.credential).unwrap();
        Ok(())
    }
}

const PHASE: &str = "YIJIE_TEST_LOGOUT_MARKER_PHASE";
const DIRECTORY_PREFIX: &str = "yijie-logout-restart-";

#[tokio::test]
async fn confirmed_logout_retires_the_credential_and_accepts_a_new_login_in_place() {
    // Personal auth has process-wide login state. Keep the normal sign-out and
    // the following sign-in in one process, independent of other auth tests.
    if std::env::var_os(PHASE).is_none() {
        let name = concat!(
            module_path!(),
            "::confirmed_logout_retires_the_credential_and_accepts_a_new_login_in_place"
        );
        run_phase(
            name.split_once("::").unwrap().1,
            &std::env::temp_dir(),
            "in-place",
        )
        .unwrap();
        return;
    }
    let previous = stored(epoch_seconds().unwrap());
    let (mut auth, _) = service(RefreshTokenRecord::Missing);
    auth.store = Arc::new(TestRefreshTokenStore::new(&previous).unwrap());
    let revoker = TestRevoker {
        revoked: StdMutex::new(Vec::new()),
    };
    let marker = std::env::temp_dir().join(format!("yijie-logout-{}", uuid::Uuid::now_v7()));
    auth.logout_personal_workspace(&marker, || fs::write(&marker, []), &revoker, async {
        assert!(marker.is_file());
        Ok(())
    })
    .await
    .unwrap();

    assert!(!marker.exists());
    assert_eq!(
        revoker.revoked.lock().unwrap().as_slice(),
        [previous.refresh_token.as_str()]
    );
    assert!(auth.load_bound_refresh().await.unwrap().is_none());
    assert!(auth
        .restore_at_startup(true, &marker)
        .await
        .unwrap()
        .is_none());
    auth.install_issued_tokens(IssuedTokens {
        access_token: SecretValue::new("second-test-access".into()),
        refresh_token: SecretValue::new("second-test-refresh".into()),
        expires_in: Duration::from_secs(600),
    })
    .await
    .unwrap();
    assert!(auth.usable_access_token().await.is_some());
    assert_eq!(
        auth.load_bound_refresh()
            .await
            .unwrap()
            .unwrap()
            .refresh_token,
        "second-test-refresh"
    );
}

#[tokio::test]
async fn failed_logout_marker_keeps_account_signed_out_after_restart() {
    let Some(phase) = std::env::var_os(PHASE) else {
        let full_name = concat!(
            module_path!(),
            "::failed_logout_marker_keeps_account_signed_out_after_restart"
        );
        let name = full_name
            .strip_prefix(concat!(env!("CARGO_CRATE_NAME"), "::"))
            .unwrap();
        let root = std::env::temp_dir().join(format!("{DIRECTORY_PREFIX}{}", uuid::Uuid::now_v7()));
        fs::create_dir(&root).unwrap();
        let permissions = fs::metadata(&root).unwrap().permissions();
        let outcome =
            run_phase(name, &root, "logout").and_then(|()| run_phase(name, &root, "restart"));
        let final_permissions = fs::metadata(&root).unwrap().permissions();
        fs::remove_dir_all(root).unwrap();
        outcome.unwrap();
        assert_eq!(permissions, final_permissions);
        return;
    };

    let root = std::env::current_dir().unwrap();
    assert_eq!(
        root.parent(),
        Some(std::env::temp_dir().canonicalize().unwrap().as_path())
    );
    let id = root
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix(DIRECTORY_PREFIX)
        .unwrap();
    uuid::Uuid::parse_str(id).unwrap();
    let marker = root.join("logout-pending");
    let store = Arc::new(FixtureStore {
        credential: root.join("credential.json"),
        reads: AtomicUsize::new(0),
    });
    let (mut auth, _) = service(RefreshTokenRecord::Missing);
    auth.store = store.clone();
    assert!(!marker.try_exists().unwrap());

    match phase.to_str().unwrap() {
        "logout" => {
            let refresh = "marker-regression-test-refresh";
            auth.install_issued_tokens(IssuedTokens {
                access_token: SecretValue::new("marker-regression-test-access".into()),
                refresh_token: SecretValue::new(refresh.into()),
                expires_in: Duration::from_secs(600),
            })
            .await
            .unwrap();
            let record = auth
                .load_bound_refresh()
                .await
                .unwrap()
                .expect("saved, bound credential");
            validate_stored_refresh(&record, epoch_seconds().unwrap()).unwrap();
            assert!(auth.usable_access_token().await.is_some());

            let revoker = TestRevoker {
                revoked: StdMutex::new(Vec::new()),
            };
            let marker_write = Err(io::Error::other("test marker writer unavailable"));
            auth.logout_personal_workspace(&marker, || marker_write, &revoker, async {
                // Host cleanup may fail. Revocation and durable deletion must already be complete.
                assert_eq!(revoker.revoked.lock().unwrap().as_slice(), [refresh]);
                assert!(!store.credential.try_exists().unwrap());
                assert!(auth.access.lock().await.is_none());
                Ok(())
            })
            .await
            .unwrap();
            assert!(!marker.try_exists().unwrap());
        }
        "restart" => {
            assert!(!*auth.storage_blocked.lock().await);
            assert!(!store.credential.try_exists().unwrap());
            assert!(auth
                .restore_at_startup(true, &marker)
                .await
                .unwrap()
                .is_none());
            // A pending marker, a prior generation or a volatile lock could also return None.
            // Requiring a read proves that cold start actually consulted durable storage.
            assert_eq!(store.reads.load(Ordering::Relaxed), 1);
            assert!(auth.access.lock().await.is_none());
            assert!(!personal::verified());
        }
        _ => panic!("unexpected test phase"),
    }
}

fn run_phase(name: &str, root: &Path, phase: &str) -> Result<(), String> {
    let result = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--format", "pretty"])
        .current_dir(root)
        .env(PHASE, phase)
        .output()
        .map_err(|error| error.to_string())?;
    let stdout = String::from_utf8_lossy(&result.stdout);
    if result.status.success()
        && stdout
            .lines()
            .any(|line| line == format!("test {name} ... ok"))
    {
        Ok(())
    } else {
        Err(format!(
            "{phase} phase did not pass: {stdout}{}",
            String::from_utf8_lossy(&result.stderr)
        ))
    }
}
