use super::error::ChatError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use crate::skills::SkillRoots;

const SORFTIME_SECRET_ENV: &str = "YIJIE_FEAT144_SORFTIME_ACCOUNT_SK";
const SORFTIME_PROXY_ENV: &str = "YIJIE_FEAT144_HTTPS_PROXY";
const SORFTIME_ENABLED_ENV: &str = "YIJIE_FEAT144_SORFTIME_ENABLED";

const STARTUP_TIMEOUT: Duration = Duration::from_secs(5);
const FEAT126_FAKE_RESPONSES_BASE_URL: &str = "http://127.0.0.1:18082/v1";
const FEAT126_DRIVER_NONCE_ENV: &str = "YIJIE_FEAT126_S10_DRIVER_NONCE";
const FEAT128_S10_PROFILE_ENV: &str = "YIJIE_FEAT128_S10_TEST_PROFILE_ENABLED";
const CHAT_ARTIFACTS_V3_ENV: &str = "YIJIE_CHAT_ARTIFACTS_V3_ENABLED";
const FEAT128_IMAGE_GENERATION_ENV: &str = "YIJIE_FEAT128_IMAGE_GENERATION_ENABLED";
const FEAT134_STREAMING_ENV: &str = "YIJIE_FEAT134_STREAMING_ENABLED";
const FEAT136_COMMAND_TOOL_ITEMS_ENV: &str = "YIJIE_FEAT136_COMMAND_TOOL_ITEMS_ENABLED";
const FEAT137_COMMAND_APPROVAL_ENV: &str = "YIJIE_FEAT137_COMMAND_APPROVAL_ENABLED";
const MODEL_PROVIDER_ENV: &str = "YIJIE_MODEL_PROVIDER";
const MINIMAX_PROVIDER_ID: &str = "minimax";
const MINIMAX_API_KEY_FILE_ENV: &str = "YIJIE_MINIMAX_API_KEY_FILE";
const AGENT_HOST_PARENT_PID_ENV: &str = "YIJIE_AGENT_HOST_PARENT_PID";
const FEAT128_SYNTHETIC_MANIFEST: &str = "feat128-artifact-v1";
const MAX_CHILD_LOG_BYTES: u64 = 256 << 10;
const MAX_PROVIDER_KEY_FILE_BYTES: u64 = 16 << 10;

fn permission_child_environment(
    enabled: bool,
    meter_url: Option<&str>,
    review_policy_file: Option<&str>,
) -> Vec<(&'static str, String)> {
    if !enabled {
        return Vec::new();
    }
    let mut values = vec![
        (
            "YIJIE_ARTIFACT_MEDIA_ENABLED",
            super::artifact_media::enabled().to_string(),
        ),
        ("YIJIE_RUNTIME_PERMISSIONS_ENABLED", "true".to_owned()),
    ];
    if meter_url == Some("http://127.0.0.1:18083/v1") {
        values.push((
            "YIJIE_PERMISSION_VERIFICATION_BASE_URL",
            "http://127.0.0.1:18083/v1".to_owned(),
        ));
        if let Some(path) = review_policy_file.filter(|path| !path.is_empty()) {
            values.push(("YIJIE_PERMISSION_VERIFICATION_POLICY_FILE", path.to_owned()));
        }
    }
    values
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FEAT126TestProfile {
    run_id: String,
    fake_responses_base_url: String,
    run_root: PathBuf,
    instance_nonce: String,
}

#[derive(Clone)]
pub struct SidecarConfig {
    binary: PathBuf,
    host_home: PathBuf,
    port: u16,
    codex_binary: Option<PathBuf>,
    codex_manifest: Option<PathBuf>,
    codex_home: Option<PathBuf>,
    test_profile: Option<FEAT126TestProfile>,
    artifact_v3_enabled: bool,
    feat128_s10_profile: bool,
    minimax_provider_enabled: bool,
    image_generation_enabled: bool,
    feat134_streaming_enabled: bool,
    feat136_command_tool_items_enabled: bool,
    feat137_command_approval_enabled: bool,
    minimax_api_key_file: Option<PathBuf>,
    chat_models_enabled: bool,
    kimi_api_key_file: Option<PathBuf>,
    kimi_k31_execution_paused: bool,
    kimi_k31_allow_managed_predecessor: bool,
}

impl SidecarConfig {
    pub fn from_environment() -> Result<Option<Self>, ChatError> {
        // Legacy inputs have no authority. New Sorftime credentials stay in the
        // Connectors worker; never read or retain their old environment values.
        for key in [
            SORFTIME_SECRET_ENV,
            SORFTIME_PROXY_ENV,
            SORFTIME_ENABLED_ENV,
        ] {
            std::env::remove_var(key);
        }

        if std::env::var("YIJIE_CHAT_LOCAL_HOST_ENABLED").as_deref() != Ok("true") {
            if std::env::var("YIJIE_FEAT126_S10_TEST_PROFILE_ENABLED").as_deref() == Ok("true")
                || std::env::var_os("YIJIE_FEAT126_S10_RUN_ID").is_some()
                || std::env::var_os("YIJIE_FEAT126_FAKE_RESPONSES_BASE_URL").is_some()
                || std::env::var_os("YIJIE_FEAT126_S10_RUN_ROOT").is_some()
                || std::env::var_os(FEAT126_DRIVER_NONCE_ENV).is_some()
                || std::env::var_os(FEAT128_S10_PROFILE_ENV).is_some()
                || std::env::var_os(CHAT_ARTIFACTS_V3_ENV).is_some()
                || std::env::var_os(FEAT128_IMAGE_GENERATION_ENV).is_some()
                || std::env::var_os(FEAT134_STREAMING_ENV).is_some()
                || std::env::var_os(FEAT136_COMMAND_TOOL_ITEMS_ENV).is_some()
                || std::env::var_os(FEAT137_COMMAND_APPROVAL_ENV).is_some()
                || feat128_provider_environment_is_present()
                || feat128_child_profile_is_present()
            {
                return Err(ChatError::InvalidConfiguration);
            }
            return Ok(None);
        }
        if std::env::var("YIJIE_ENV").as_deref() != Ok("local") {
            return Err(ChatError::InvalidConfiguration);
        }
        let binary = required_absolute_file("YIJIE_AGENT_HOST_BINARY")?;
        let host_home = required_absolute_directory("YIJIE_AGENT_HOST_HOME")?;
        let port = std::env::var("YIJIE_AGENT_HOST_PORT")
            .map_err(|_| ChatError::InvalidConfiguration)?
            .parse::<u16>()
            .map_err(|_| ChatError::InvalidConfiguration)?;
        if port == 0 {
            return Err(ChatError::InvalidConfiguration);
        }
        let codex_binary = optional_absolute_file("YIJIE_CODEX_BINARY")?;
        let codex_manifest = optional_absolute_regular_file("YIJIE_CODEX_MANIFEST")?;
        let codex_home = optional_absolute_directory("YIJIE_CODEX_HOME")?;
        let configured_count = [
            codex_binary.is_some(),
            codex_manifest.is_some(),
            codex_home.is_some(),
        ]
        .into_iter()
        .filter(|configured| *configured)
        .count();
        if configured_count != 0 && configured_count != 3 {
            return Err(ChatError::InvalidConfiguration);
        }
        if codex_home.as_ref() == Some(&host_home) {
            return Err(ChatError::InvalidConfiguration);
        }
        let test_profile = load_feat126_test_profile()?;
        let artifact_v3_enabled = read_exact_boolean_environment(CHAT_ARTIFACTS_V3_ENV)?;
        let feat128_s10_profile = read_exact_boolean_environment(FEAT128_S10_PROFILE_ENV)?;
        let image_generation_enabled =
            read_exact_boolean_environment(FEAT128_IMAGE_GENERATION_ENV)?;
        let feat134_streaming_enabled = super::feat134::exact_local_enabled(
            std::env::var(FEAT134_STREAMING_ENV).ok().as_deref(),
            std::env::var("YIJIE_ENV").ok().as_deref(),
            std::env::var("YIJIE_LOCAL_PROFILE").ok().as_deref(),
        )?;
        let feat136_command_tool_items_enabled = feat136_exact_local_enabled(
            std::env::var(FEAT136_COMMAND_TOOL_ITEMS_ENV)
                .ok()
                .as_deref(),
            std::env::var("YIJIE_ENV").ok().as_deref(),
            std::env::var("YIJIE_LOCAL_PROFILE").ok().as_deref(),
            feat134_streaming_enabled,
        )?;
        let feat137_command_approval_enabled = feat137_exact_local_enabled(
            std::env::var(FEAT137_COMMAND_APPROVAL_ENV).ok().as_deref(),
            std::env::var("YIJIE_ENV").ok().as_deref(),
            std::env::var("YIJIE_LOCAL_PROFILE").ok().as_deref(),
            feat134_streaming_enabled,
            feat136_command_tool_items_enabled,
        )?;
        let minimax_provider_enabled =
            parse_minimax_provider(&read_optional_environment(MODEL_PROVIDER_ENV)?)?;
        let chat_models_enabled = super::models::enabled();
        let kimi_k31_execution_paused = kimi_k31_pause_setting(
            super::models::v2_enabled() && chat_models_enabled,
            std::env::var("YIJIE_KIMI_K31_EXECUTION_PAUSED")
                .ok()
                .as_deref(),
        )?;
        let kimi_k31_allow_managed_predecessor = kimi_k31_predecessor_setting(
            super::models::v2_enabled() && chat_models_enabled,
            std::env::var("YIJIE_FEAT164_QUALIFICATION").as_deref() == Ok("true")
                || crate::feat164_qualification::daily_admitted(
                    crate::feat164_qualification::DAILY_IDENTIFIER,
                ),
            std::env::var("YIJIE_KIMI_K31_ALLOW_MANAGED_PREDECESSOR")
                .ok()
                .as_deref(),
        )?;
        kimi_k31_surface_settings(
            super::models::v2_enabled(),
            std::env::var("YIJIE_KIMI_K31_CALL_SURFACES")
                .ok()
                .as_deref(),
            super::connectors::enabled(),
            super::experts::enabled(),
            super::artifact_media::enabled(),
        )?;
        let kimi_api_key_file = if chat_models_enabled {
            optional_owner_only_provider_key_file("YIJIE_KIMI_API_KEY_FILE")?
        } else {
            None
        };
        if std::env::var_os("YIJIE_KIMI_API_KEY").is_some() {
            return Err(ChatError::InvalidConfiguration);
        }
        let minimax_api_key_file = optional_owner_only_provider_key_file(MINIMAX_API_KEY_FILE_ENV)?;
        validate_minimax_provider_configuration(
            minimax_provider_enabled,
            image_generation_enabled,
            artifact_v3_enabled,
            minimax_api_key_file.is_some(),
            std::env::var_os("YIJIE_MINIMAX_API_KEY").is_some(),
        )?;
        if feat128_child_profile_is_present() {
            return Err(ChatError::InvalidConfiguration);
        }
        validate_feat128_s10_profile_values(
            feat128_s10_profile,
            artifact_v3_enabled,
            test_profile.is_some(),
            cfg!(feature = "feat128-s10-runtime"),
            feat128_provider_environment_is_present(),
        )?;
        let secure_storage =
            std::env::var("YIJIE_FEAT126_S10_SECURE_STORAGE_ENABLED").unwrap_or_default();
        let ephemeral_storage =
            std::env::var("YIJIE_FEAT126_S10_EPHEMERAL_SECRET_BACKEND_ENABLED").unwrap_or_default();
        if !matches!(secure_storage.as_str(), "" | "false" | "true")
            || !matches!(ephemeral_storage.as_str(), "" | "false" | "true")
        {
            return Err(ChatError::InvalidConfiguration);
        }
        if secure_storage == "true" || ephemeral_storage == "true" {
            let secure_storage =
                crate::feat126_secure_storage::Feat126SecureStorageProfile::from_environment()
                    .map_err(|_| ChatError::InvalidConfiguration)?
                    .ok_or(ChatError::InvalidConfiguration)?;
            secure_storage
                .validate_child_homes(&host_home, codex_home.as_deref())
                .map_err(|_| ChatError::InvalidConfiguration)?;
        }
        Ok(Some(Self {
            binary,
            host_home,
            port,
            codex_binary,
            codex_manifest,
            codex_home,
            test_profile,
            artifact_v3_enabled,
            feat128_s10_profile,
            minimax_provider_enabled,
            image_generation_enabled,
            feat134_streaming_enabled,
            feat136_command_tool_items_enabled,
            feat137_command_approval_enabled,
            minimax_api_key_file,
            chat_models_enabled,
            kimi_api_key_file,
            kimi_k31_execution_paused,
            kimi_k31_allow_managed_predecessor,
        }))
    }

    fn endpoint(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn environment(
        &self,
        instance_nonce: &str,
        log_directory: Option<&Path>,
        process_manifest: Option<&Path>,
        demo_fast: bool,
        skill_roots: Option<&SkillRoots>,
    ) -> Vec<(&'static str, String)> {
        let test_enabled = self.test_profile.is_some();
        let daily_chat = demo_fast || crate::native_auth::personal::requested();
        let native_reasoning = daily_chat
            && self.minimax_provider_enabled
            && super::runtime_permissions::enabled()
            && !test_enabled
            && !self.feat128_s10_profile;
        let mut values = vec![
            ("YIJIE_ENV", "local".to_owned()),
            ("YIJIE_AGENT_HOST_PORT", self.port.to_string()),
            (
                "YIJIE_AGENT_HOST_HOME",
                self.host_home.to_string_lossy().into_owned(),
            ),
            (
                "YIJIE_AGENT_HOST_V2_RAW_REASONING_ENABLED",
                test_enabled.to_string(),
            ),
            ("YIJIE_AGENT_HOST_V2_TITLE_ENABLED", "false".to_owned()),
            (
                "YIJIE_NATIVE_REASONING_ENABLED",
                native_reasoning.to_string(),
            ),
            ("YIJIE_AGENT_HOST_V2_CLEANUP_ENABLED", "true".to_owned()),
            (
                "YIJIE_AGENT_HOST_V2_MULTIMODAL_TURNS_ENABLED",
                "true".to_owned(),
            ),
            ("YIJIE_AGENT_HOST_INSTANCE_NONCE", instance_nonce.to_owned()),
            (AGENT_HOST_PARENT_PID_ENV, std::process::id().to_string()),
            ("PATH", "/usr/bin:/bin".to_owned()),
        ];
        if demo_fast {
            values.push(("YIJIE_LOCAL_PROFILE", "demo_fast".to_owned()));
        }
        if daily_chat && self.minimax_provider_enabled {
            values.extend(permission_child_environment(
                super::runtime_permissions::enabled(),
                demo_fast.then(|| std::env::var("YIJIE_PERMISSION_VERIFICATION_BASE_URL").ok()).flatten().as_deref(),
                demo_fast.then(|| std::env::var("YIJIE_PERMISSION_VERIFICATION_POLICY_FILE").ok()).flatten().as_deref(),
            ));
        }
        if self.feat134_streaming_enabled {
            values.push((FEAT134_STREAMING_ENV, "true".to_owned()));
            if self.feat136_command_tool_items_enabled {
                values.push((FEAT136_COMMAND_TOOL_ITEMS_ENV, "true".to_owned()));
                if self.feat137_command_approval_enabled {
                    values.push((FEAT137_COMMAND_APPROVAL_ENV, "true".to_owned()));
                }
            }
        }
        if let Some(roots) = skill_roots {
            values.extend([
                (
                    "YIJIE_SKILL_BUNDLE_ROOT",
                    roots.bundle_root.to_string_lossy().into_owned(),
                ),
                (
                    "YIJIE_SKILL_INSTALL_ROOT",
                    roots.install_root.to_string_lossy().into_owned(),
                ),
            ]);
            // The Native runtime selected and validated this dedicated bundle
            // slot. Host independently checks its fixed source manifest pin;
            // no ambient path or caller-supplied hash becomes authority.
            if (demo_fast || super::experts::personal_enabled())
                && super::experts::enabled()
                && roots
                    .bundle_root
                    .file_name()
                    .is_some_and(|name| name == "skill-packages-experts")
                && !test_enabled
                && !self.feat128_s10_profile
            {
                values.push(("YIJIE_EXPERTS_ENABLED", "true".to_owned()));
            }
        }
        if let Some(profile) = &self.test_profile {
            values.extend([
                ("YIJIE_FEAT126_S10_TEST_PROFILE_ENABLED", "true".to_owned()),
                ("YIJIE_FEAT126_S10_RUN_ID", profile.run_id.clone()),
                (
                    "YIJIE_FEAT126_FAKE_RESPONSES_BASE_URL",
                    profile.fake_responses_base_url.clone(),
                ),
                (
                    "YIJIE_FEAT126_S10_PARENT_PID",
                    std::process::id().to_string(),
                ),
                (
                    "YIJIE_FEAT126_S10_HOST_LOG_DIR",
                    log_directory
                        .expect("test profile log directory is prepared")
                        .to_string_lossy()
                        .into_owned(),
                ),
                (
                    "YIJIE_FEAT126_S10_PROCESS_MANIFEST",
                    process_manifest
                        .expect("test profile process manifest is prepared")
                        .to_string_lossy()
                        .into_owned(),
                ),
            ]);
        }
        if self.artifact_v3_enabled {
            values.push(("YIJIE_AGENT_HOST_V3_ARTIFACTS_ENABLED", "true".to_owned()));
        }
        if self.feat128_s10_profile {
            values.extend([
                (FEAT128_S10_PROFILE_ENV, "true".to_owned()),
                ("YIJIE_FEAT128_SYNTHETIC_ENABLED", "true".to_owned()),
                (
                    "YIJIE_FEAT128_SYNTHETIC_MANIFEST",
                    FEAT128_SYNTHETIC_MANIFEST.to_owned(),
                ),
            ]);
        }
        if std::env::var("YIJIE_FEAT168_HOST_IMAGES").as_deref() == Ok("true")
            && self.chat_models_enabled
            && self.artifact_v3_enabled
            && cfg!(feature = "kimi-k31-pro-candidate")
        {
            values.push(("YIJIE_FEAT168_HOST_IMAGES", "true".to_owned()));
        }
        if self.image_generation_enabled {
            values.push((FEAT128_IMAGE_GENERATION_ENV, "true".to_owned()));
        }
        if self.minimax_provider_enabled {
            let key_file = self
                .minimax_api_key_file
                .as_ref()
                .expect("validated MiniMax provider requires a key file");
            values.extend([
                (MODEL_PROVIDER_ENV, MINIMAX_PROVIDER_ID.to_owned()),
                (
                    MINIMAX_API_KEY_FILE_ENV,
                    key_file.to_string_lossy().into_owned(),
                ),
            ]);
        }
        if self.chat_models_enabled {
            values.push(("YIJIE_CHAT_MODELS_ENABLED", "true".to_owned()));
            if cfg!(feature = "kimi-k31-pro-candidate") {
                values.push(("YIJIE_KIMI_K31_PRO_CANDIDATE", "true".to_owned()));
                values.extend(kimi_k31_activation_environment(
                    self.kimi_k31_execution_paused,
                ));
                if self.kimi_k31_allow_managed_predecessor {
                    values.push((
                        "YIJIE_KIMI_K31_ALLOW_MANAGED_PREDECESSOR",
                        "true".to_owned(),
                    ));
                }
            }
            if let Some(file) = &self.kimi_api_key_file {
                values.push((
                    "YIJIE_KIMI_API_KEY_FILE",
                    file.to_string_lossy().into_owned(),
                ));
            }
        }
        if let Some(value) = &self.codex_binary {
            values.push(("YIJIE_CODEX_BINARY", value.to_string_lossy().into_owned()));
        }
        if let Some(value) = &self.codex_manifest {
            values.push(("YIJIE_CODEX_MANIFEST", value.to_string_lossy().into_owned()));
        }
        if let Some(value) = &self.codex_home {
            values.push(("YIJIE_CODEX_HOME", value.to_string_lossy().into_owned()));
        }
        values
    }

    fn validate_provider_key_file(&self) -> Result<(), ChatError> {
        if let Some(file) = &self.kimi_api_key_file {
            if validate_owner_only_provider_key_file(file)? != *file {
                return Err(ChatError::InvalidConfiguration);
            }
        }
        if !self.minimax_provider_enabled {
            return Ok(());
        }
        let expected = self
            .minimax_api_key_file
            .as_deref()
            .ok_or(ChatError::InvalidConfiguration)?;
        let actual = validate_owner_only_provider_key_file(expected)?;
        if actual != expected {
            return Err(ChatError::InvalidConfiguration);
        }
        Ok(())
    }

    fn forceful_child_cleanup_enabled(&self) -> bool {
        // Normal lifecycle never escalates to a kill, including non-provider mode.
        false
    }
}

fn feat136_exact_local_enabled(
    flag: Option<&str>,
    environment: Option<&str>,
    profile: Option<&str>,
    feat134_streaming_enabled: bool,
) -> Result<bool, ChatError> {
    let enabled = super::feat134::exact_local_enabled(flag, environment, profile)?;
    if enabled && !feat134_streaming_enabled {
        return Err(ChatError::InvalidConfiguration);
    }
    Ok(enabled)
}

fn feat137_exact_local_enabled(
    flag: Option<&str>,
    environment: Option<&str>,
    profile: Option<&str>,
    _feat134_streaming_enabled: bool,
    _feat136_command_tool_items_enabled: bool,
) -> Result<bool, ChatError> {
    let enabled = super::feat134::exact_local_enabled(flag, environment, profile)?;
    // Retired permanently, including the former exact local-only profile.
    if enabled {
        return Err(ChatError::InvalidConfiguration);
    }
    Ok(enabled)
}

fn kimi_k31_surface_settings(
    candidate: bool,
    profile: Option<&str>,
    market: bool,
    experts: bool,
    media: bool,
) -> Result<(), ChatError> {
    if !candidate {
        return if profile.is_none() {
            Ok(())
        } else {
            Err(ChatError::InvalidConfiguration)
        };
    }
    let expected = match profile.unwrap_or("ordinary") {
        "ordinary" => (false, false, false),
        "market" => (true, false, false),
        "experts" => (true, true, false),
        "media" => (true, true, true),
        "documents" if super::document_runtime::enabled() => (false, false, true),
        _ => return Err(ChatError::InvalidConfiguration),
    };
    if (market, experts, media) == expected {
        Ok(())
    } else {
        Err(ChatError::InvalidConfiguration)
    }
}

// The compiled qualification or daily identity is checked before Native startup. This permission
// admits only Host's already-reviewed exact predecessor pair, never a turn.
fn kimi_k31_predecessor_setting(
    candidate: bool,
    qualification: bool,
    value: Option<&str>,
) -> Result<bool, ChatError> {
    match value {
        None | Some("") | Some("false") => Ok(false),
        Some("true") if candidate && qualification => Ok(true),
        _ => Err(ChatError::InvalidConfiguration),
    }
}

fn kimi_k31_pause_setting(candidate: bool, value: Option<&str>) -> Result<bool, ChatError> {
    match value {
        None | Some("") | Some("false") => Ok(false),
        Some("true") if candidate => Ok(true),
        _ => Err(ChatError::InvalidConfiguration),
    }
}
fn kimi_k31_activation_environment(paused: bool) -> Vec<(&'static str, String)> {
    if paused {
        vec![("YIJIE_KIMI_K31_EXECUTION_PAUSED", "true".to_owned())]
    } else {
        Vec::new()
    }
}

fn read_exact_boolean_environment(name: &str) -> Result<bool, ChatError> {
    match std::env::var(name) {
        Ok(value) => parse_exact_boolean_value(&value),
        Err(std::env::VarError::NotUnicode(_)) => Err(ChatError::InvalidConfiguration),
        Err(std::env::VarError::NotPresent) => Ok(false),
    }
}

fn parse_exact_boolean_value(value: &str) -> Result<bool, ChatError> {
    match value {
        "true" => Ok(true),
        "" | "false" => Ok(false),
        _ => Err(ChatError::InvalidConfiguration),
    }
}

fn read_optional_environment(name: &str) -> Result<String, ChatError> {
    match std::env::var(name) {
        Ok(value) => Ok(value),
        Err(std::env::VarError::NotPresent) => Ok(String::new()),
        Err(std::env::VarError::NotUnicode(_)) => Err(ChatError::InvalidConfiguration),
    }
}

fn parse_minimax_provider(value: &str) -> Result<bool, ChatError> {
    match value {
        "" => Ok(false),
        MINIMAX_PROVIDER_ID => Ok(true),
        _ => Err(ChatError::InvalidConfiguration),
    }
}

fn feat128_child_profile_is_present() -> bool {
    [
        "YIJIE_AGENT_HOST_V3_ARTIFACTS_ENABLED",
        "YIJIE_FEAT128_SYNTHETIC_ENABLED",
        "YIJIE_FEAT128_SYNTHETIC_MANIFEST",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some())
}

fn feat128_provider_environment_is_present() -> bool {
    [
        "YIJIE_MODEL_PROVIDER",
        "YIJIE_MINIMAX_API_KEY",
        "YIJIE_MINIMAX_API_KEY_FILE",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some())
}

fn validate_feat128_s10_profile_values(
    profile_enabled: bool,
    artifact_v3_enabled: bool,
    feat126_profile_enabled: bool,
    feature_compiled: bool,
    provider_environment_present: bool,
) -> Result<(), ChatError> {
    if profile_enabled
        && (!artifact_v3_enabled
            || !feat126_profile_enabled
            || !feature_compiled
            || provider_environment_present)
    {
        return Err(ChatError::InvalidConfiguration);
    }
    Ok(())
}

fn validate_minimax_provider_configuration(
    minimax_provider_enabled: bool,
    image_generation_enabled: bool,
    artifact_v3_enabled: bool,
    key_file_present: bool,
    direct_key_present: bool,
) -> Result<(), ChatError> {
    if direct_key_present
        || minimax_provider_enabled != key_file_present
        || (image_generation_enabled && (!artifact_v3_enabled || !minimax_provider_enabled))
    {
        return Err(ChatError::InvalidConfiguration);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SidecarState {
    Disabled,
    Stopped,
    Starting,
    HostLive,
    RuntimeReady,
    Failed,
}

struct SupervisorState {
    state: SidecarState,
    child: Option<Child>,
    child_identity: Option<OwnedProcessIdentity>,
    instance_nonce: Option<String>,
    capture: Option<ProcessCapture>,
    cleanup_unknown: bool,
    last_stopped_nonce: Option<String>,
    market_control: Option<super::connectors::control::MarketControl>,
    market_hello: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OwnedProcessIdentity {
    pid: u32,
    ppid: u32,
    binary: PathBuf,
    process_binary: PathBuf,
    binary_sha256: String,
    instance_nonce: String,
    start_time_seconds: u64,
    start_time_microseconds: u64,
}

enum SpawnIdentityOutcome {
    Owned(OwnedProcessIdentity),
    Exited(ExitStatus),
    Unknown,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProcessEvidence {
    schema_version: u32,
    run_id: String,
    role: String,
    pid: Option<u32>,
    ppid: u32,
    binary_sha256: String,
    instance_nonce: String,
    started_at_unix_ms: u64,
    ended_at_unix_ms: Option<u64>,
    state: String,
    exit_code: Option<i32>,
    stdout_bytes: u64,
    stderr_bytes: u64,
    stdout_truncated: bool,
    stderr_truncated: bool,
    log_limit_bytes: u64,
}

struct ProcessCapture {
    stdout_task: JoinHandle<LogCaptureResult>,
    stderr_task: JoinHandle<LogCaptureResult>,
    evidence_path: PathBuf,
    evidence: ProcessEvidence,
}

struct PreparedCapture {
    log_directory: PathBuf,
    process_manifest: PathBuf,
    stdout_file: File,
    stderr_file: File,
    evidence: ProcessEvidence,
}

#[derive(Default)]
struct LogCaptureResult {
    bytes: u64,
    truncated: bool,
}

#[derive(Clone)]
pub(super) struct HostConnection {
    pub(super) port: u16,
    pub(super) token_path: PathBuf,
    pub(super) instance_nonce: String,
}

pub struct SidecarSupervisor {
    // Frozen at Native assembly, not re-read from ambient state during retries.
    market_provider_only: bool,
    market_authority: Option<super::authorization::ChatAuthorizationManager>,
    scheduled_candidate: Option<(super::schedules::candidate::Launch, bool)>,
    config: Option<SidecarConfig>,
    demo_fast: bool,
    skill_roots: Option<SkillRoots>,
    client: reqwest::Client,
    inner: Mutex<SupervisorState>,
}

impl SidecarSupervisor {
    pub fn from_environment_for_desktop(
        demo_fast: bool,
        skill_roots: Option<SkillRoots>,
    ) -> Result<Self, ChatError> {
        if !demo_fast && skill_roots.is_some() {
            return Err(ChatError::InvalidConfiguration);
        }
        let config = SidecarConfig::from_environment()?;
        Self::new_supervisor(config, demo_fast, skill_roots)
    }

    pub(super) fn for_personal(
        root: &Path,
        scope: &super::database::ChatScope,
        roots: Option<SkillRoots>,
        authority: super::authorization::ChatAuthorizationManager,
    ) -> Result<Self, ChatError> {
        let host_home = root.join("host");
        let runtime_home = root.join("runtime");
        super::schedules::candidate::private_directory(&host_home)?;
        super::schedules::candidate::private_directory(&runtime_home)?;
        let binary = required_absolute_file("YIJIE_PERSONAL_HOST_BINARY")?;
        if Some(file_sha256(&binary)?) != std::env::var("YIJIE_PERSONAL_HOST_SHA256").ok() {
            return Err(ChatError::InvalidConfiguration);
        }
        let key = optional_absolute_regular_file("YIJIE_PERSONAL_MODEL_KEY_FILE")?
            .ok_or(ChatError::InvalidConfiguration)?;
        let model_selection = super::models::enabled();
        let kimi_key = if model_selection {
            optional_owner_only_provider_key_file("YIJIE_PERSONAL_KIMI_KEY_FILE")?
        } else {
            None
        };
        let config = SidecarConfig {
            binary,
            host_home,
            port: 19446,
            codex_binary: Some(required_absolute_file("YIJIE_PERSONAL_RUNTIME_BINARY")?),
            codex_manifest: Some(
                optional_absolute_regular_file("YIJIE_PERSONAL_RUNTIME_MANIFEST")?
                    .ok_or(ChatError::InvalidConfiguration)?,
            ),
            codex_home: Some(runtime_home),
            test_profile: None,
            artifact_v3_enabled: super::artifact_media::enabled(),
            feat128_s10_profile: false,
            minimax_provider_enabled: true,
            image_generation_enabled: false,
            feat134_streaming_enabled: false,
            feat136_command_tool_items_enabled: false,
            feat137_command_approval_enabled: false,
            minimax_api_key_file: Some(key),
            chat_models_enabled: model_selection,
            kimi_api_key_file: kimi_key,
            kimi_k31_execution_paused: false,
            kimi_k31_allow_managed_predecessor: false,
        };
        let enable_experts = roots.is_some() && super::experts::personal_enabled();
        let mut supervisor = Self::new_supervisor(Some(config), false, roots)?;
        if enable_experts {
            supervisor.market_authority = Some(authority);
        }
        let chat = root.join("chat");
        super::schedules::candidate::private_directory(&chat)?;
        let launch = super::schedules::candidate::Launch::prepare(&chat, scope)?;
        supervisor.scheduled_candidate = Some((launch, false));
        Ok(supervisor)
    }

    fn new_supervisor(
        config: Option<SidecarConfig>,
        demo_fast: bool,
        skill_roots: Option<SkillRoots>,
    ) -> Result<Self, ChatError> {
        let state = if config.is_some() {
            SidecarState::Stopped
        } else {
            SidecarState::Disabled
        };
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_millis(250))
            .timeout(Duration::from_millis(500))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| ChatError::InvalidConfiguration)?;
        Ok(Self {
            market_provider_only: false,
            market_authority: None,
            scheduled_candidate: None,
            config,
            demo_fast,
            skill_roots,
            client,
            inner: Mutex::new(SupervisorState {
                state,
                child: None,
                child_identity: None,
                instance_nonce: None,
                capture: None,
                cleanup_unknown: false,
                last_stopped_nonce: None,
                market_control: None,
                market_hello: false,
            }),
        })
    }

    pub(crate) fn with_market_authority(
        mut self,
        authority: super::authorization::ChatAuthorizationManager,
    ) -> Result<Self, ChatError> {
        if !super::connectors::enabled()
            || !self.demo_fast
            || self
                .config
                .as_ref()
                .is_none_or(|config| config.test_profile.is_some())
        {
            return Err(ChatError::InvalidConfiguration);
        }
        let provider_only = read_exact_boolean_environment("YIJIE_MARKET_PROVIDER_ONLY")?;
        if provider_only
            && self.config.as_ref().is_some_and(|config| {
                config.minimax_provider_enabled || config.minimax_api_key_file.is_some()
            })
        {
            return Err(ChatError::InvalidConfiguration);
        }
        self.market_provider_only = provider_only;
        self.market_authority = Some(authority);
        Ok(self)
    }

    fn market_management_only(&self) -> bool {
        self.market_authority.is_some()
            && self.market_provider_only
            && self
                .config
                .as_ref()
                .is_some_and(|config| !config.minimax_provider_enabled)
    }

    pub(super) fn has_market_control(&self) -> bool {
        self.market_authority.is_some()
    }

    pub(crate) fn with_scheduled_tasks(
        mut self,
        base: &Path,
        launch: super::schedules::candidate::Launch,
        isolated: bool,
    ) -> Result<Self, ChatError> {
        let config = self
            .config
            .as_mut()
            .ok_or(ChatError::InvalidConfiguration)?;
        if !self.demo_fast
            || config.test_profile.is_some()
            || (isolated && config.image_generation_enabled)
        {
            return Err(ChatError::InvalidConfiguration);
        }
        if isolated {
            let host = base.join("host");
            let runtime = base.join("runtime");
            super::schedules::candidate::private_directory(&host)?;
            super::schedules::candidate::private_directory(&runtime)?;
            config.host_home = host;
            config.codex_home = Some(runtime);
        }
        // Daily activation must retain the original Host mappings, Runtime
        // rollouts, image configuration and optional ordinary MCP credentials.
        self.scheduled_candidate = Some((launch, isolated));
        Ok(self)
    }

    pub async fn status(&self) -> SidecarState {
        self.refresh_child_state().await;
        self.inner.lock().await.state
    }

    pub async fn start(&self) -> Result<SidecarState, ChatError> {
        let config = self.config.as_ref().ok_or(ChatError::Disabled)?;
        self.refresh_child_state().await;
        let mut state = self.inner.lock().await;
        if state.cleanup_unknown {
            return Err(ChatError::CleanupIncomplete);
        }
        if state.state == SidecarState::RuntimeReady {
            if state
                .market_control
                .as_ref()
                .is_some_and(|pipe| !pipe.is_open())
            {
                return Err(ChatError::CleanupIncomplete);
            }
            return Ok(state.state);
        }
        if state.state == SidecarState::HostLive
            && state.market_hello
            && state
                .market_control
                .as_ref()
                .is_some_and(|pipe| pipe.is_open())
        {
            let nonce = state
                .instance_nonce
                .clone()
                .ok_or(ChatError::SidecarUnavailable)?;
            // Continue waiting on this same owned child after an interrupted
            // start. A completed control hello does not make the model ready.
            return self.wait_for_startup(config, &mut state, &nonce).await;
        }
        if state.child.is_some() {
            return Err(ChatError::SidecarUnavailable);
        }
        let result = self.launch(config, &mut state).await;
        if result.is_err() && state.child.is_none() && !state.cleanup_unknown {
            state.state = SidecarState::Failed;
        }
        result
    }

    async fn launch(&self, config: &SidecarConfig, state: &mut SupervisorState) -> Result<SidecarState, ChatError> {
        config.validate_provider_key_file()?;
        state.state = SidecarState::Starting;
        let instance_nonce = match resolve_instance_nonce(config.test_profile.as_ref()) {
            Ok(nonce) => nonce,
            Err(error) => {
                state.state = SidecarState::Failed;
                return Err(error);
            }
        };
        let binary_sha256 = file_sha256(&config.binary)?;
        let prepared = if config.test_profile.is_some() {
            Some(prepare_capture(config, &instance_nonce)?)
        } else {
            None
        };
        let mut command = Command::new(&config.binary);
        command
            .env_clear()
            .envs(
                config.environment(
                    &instance_nonce,
                    prepared
                        .as_ref()
                        .map(|capture| capture.log_directory.as_path()),
                    prepared
                        .as_ref()
                        .map(|capture| capture.process_manifest.as_path()),
                    self.demo_fast,
                    self.skill_roots.as_ref(),
                ),
            )
            .stdin(Stdio::null())
            .kill_on_drop(config.forceful_child_cleanup_enabled());
        if prepared.is_some() {
            command.stdout(Stdio::piped()).stderr(Stdio::piped());
        } else {
            command.stdout(Stdio::null()).stderr(Stdio::null());
        }
        if self.demo_fast && !self.market_management_only() {
            if let Some(dsn_file) = std::env::var_os("YIJIE_CREDIT_DSN_FILE") {
                command.env("YIJIE_CREDIT_DSN_FILE", dsn_file);
            }
        }
        // A personal Host is created only after Native verifies the workspace and
        // binds its own mTLS instance. It uses the same pinned tool and skill
        // release under that workspace's private Host and Runtime directories.
        let managed_tools = self.demo_fast || (crate::native_auth::personal::requested()
            && crate::native_auth::personal::host_instance().is_some());
        if managed_tools && !self.market_management_only() {
            if let Some(account) = std::env::var_os("YIJIE_ARK_KEYCHAIN_ACCOUNT") {
                command.env("YIJIE_ARK_KEYCHAIN_ACCOUNT", account);
            }
        }
        if read_exact_boolean_environment("YIJIE_FEAT169_NATIVE_TOOLS")? {
            if !managed_tools || self.market_management_only() {
                return Err(ChatError::InvalidConfiguration);
            }
            command.env("YIJIE_FEAT169_NATIVE_TOOLS", "true");
        }
        if read_exact_boolean_environment("YIJIE_FEAT169_INTERACTION_TOOLS")? {
            if !managed_tools
                || self.market_management_only()
                || !read_exact_boolean_environment("YIJIE_FEAT169_NATIVE_TOOLS")?
            {
                return Err(ChatError::InvalidConfiguration);
            }
            command.env("YIJIE_FEAT169_INTERACTION_TOOLS", "true");
        }
        if read_exact_boolean_environment("YIJIE_FEAT170_TOOL_SEARCH")? {
            if !managed_tools
                || self.market_management_only()
                || !read_exact_boolean_environment("YIJIE_FEAT169_INTERACTION_TOOLS")?
            {
                return Err(ChatError::InvalidConfiguration);
            }
            command.env("YIJIE_FEAT170_TOOL_SEARCH", "true");
        }
        if read_exact_boolean_environment("YIJIE_FEAT171_DOCUMENT_RUNTIME")? {
            if !managed_tools
                || self.market_management_only()
                || !read_exact_boolean_environment("YIJIE_FEAT169_INTERACTION_TOOLS")?
            {
                return Err(ChatError::InvalidConfiguration);
            }
            command.env("YIJIE_FEAT171_DOCUMENT_RUNTIME", "true");
            for key in [
                "YIJIE_DOCUMENT_BUNDLE_DIR",
                "YIJIE_DOCUMENT_BUNDLE_SHA256",
                "YIJIE_DOCUMENT_STATE_ROOT",
            ] {
                command.env(
                    key,
                    std::env::var(key).unwrap_or_default(),
                );
            }
        }
        if read_exact_boolean_environment("YIJIE_FEAT174_NATIVE_SKILLS")? {
            if !managed_tools || self.market_management_only() || !read_exact_boolean_environment("YIJIE_FEAT169_NATIVE_TOOLS")? {return Err(ChatError::InvalidConfiguration);}
            let roots=self.skill_roots.as_ref().ok_or(ChatError::InvalidConfiguration)?;
            let (bundle,market,digest)=crate::skills::native_market_roots(roots).map_err(|_| ChatError::InvalidConfiguration)?;
            command.env("YIJIE_FEAT174_NATIVE_SKILLS","true").env("YIJIE_NATIVE_SKILL_BUNDLE_ROOT",bundle).env("YIJIE_NATIVE_SKILL_BUNDLE_SHA256",digest).env("YIJIE_SKILL_MARKET_ROOT",market);
        }
        // Only an exact developer rollback selector crosses the existing child
        // boundary. Host still admits video solely in its complete media profile.
        let video_selector = read_optional_environment("YIJIE_FEAT173_VIDEO_MCP")?;
        if !video_selector.is_empty() {
            parse_exact_boolean_value(&video_selector)?;
            command.env("YIJIE_FEAT173_VIDEO_MCP", video_selector);
        }
        if self.market_authority.is_some() {
            if let Some(label)=super::connectors::local_acceptance::label().map_err(|_|ChatError::InvalidConfiguration)? {
                let suffix=PathBuf::from(".local/market-local-acceptance").join(&label).join("host-home");
                if !config.host_home.ends_with(suffix) {return Err(ChatError::InvalidConfiguration)}
                command.env("YIJIE_MARKET_LOCAL_ACCEPTANCE",label).env("YIJIE_DEVELOPMENT_CLIENT","true").env("YIJIE_BUILTIN_WEB_ENABLED","false");
            }
            let manifest = std::env::var("YIJIE_MARKET_WORKER_MANIFEST")
                .ok()
                .map(PathBuf::from)
                .filter(|p| p.is_absolute() && p.is_file())
                .ok_or(ChatError::InvalidConfiguration)?;
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(false)
                // The private expert-submit pipe has no HTTP header. Opt in only for this owned child.
                .env("YIJIE_NATIVE_PIPE_PUBLIC_PREVIEW", "1")
                .env("YIJIE_MARKET_CONNECTORS_ENABLED", "true")
                .env("YIJIE_MARKET_WORKER_MANIFEST", manifest);
            if let Ok(origin)=std::env::var("YIJIE_DESKTOP_API_ORIGIN"){command.env("YIJIE_WEB_API_ORIGIN",origin);}
            if std::env::var("YIJIE_BUILTIN_WEB_ENABLED").ok().as_deref()==Some("false"){command.env("YIJIE_BUILTIN_WEB_ENABLED","false");}
            if self.market_management_only() {
                if config.minimax_provider_enabled || config.minimax_api_key_file.is_some() {
                    return Err(ChatError::InvalidConfiguration);
                }
                command.env("YIJIE_MARKET_PROVIDER_ONLY", "true");
            }
        }
        if let Some((candidate, _)) = &self.scheduled_candidate {
            command.env(super::schedules::candidate::CHILD_ENV, candidate.encode()?);
        }
        if self.market_management_only() {
            let manifest = optional_absolute_regular_file("YIJIE_MARKET_WORKER_MANIFEST")?
                .ok_or(ChatError::InvalidConfiguration)?;
            command.env_clear().envs([
                ("YIJIE_ENV", "local".to_owned()),
                ("YIJIE_LOCAL_PROFILE", "demo_fast".to_owned()),
                (
                    "YIJIE_AGENT_HOST_HOME",
                    config.host_home.to_string_lossy().into_owned(),
                ),
                ("YIJIE_AGENT_HOST_PORT", config.port.to_string()),
                ("YIJIE_AGENT_HOST_INSTANCE_NONCE", instance_nonce.clone()),
                (AGENT_HOST_PARENT_PID_ENV, std::process::id().to_string()),
                ("YIJIE_MARKET_CONNECTORS_ENABLED", "true".to_owned()),
                ("YIJIE_MARKET_PROVIDER_ONLY", "true".to_owned()),
                (
                    "YIJIE_MARKET_WORKER_MANIFEST",
                    manifest.to_string_lossy().into_owned(),
                ),
                ("PATH", "/usr/bin:/bin".to_owned()),
            ]);
        }
        if crate::native_auth::personal::requested() {
            let id = crate::native_auth::personal::host_instance()
                .ok_or(ChatError::InvalidConfiguration)?;
            if let Some(roots) = std::env::var_os("YIJIE_PLATFORM_PRIVATE_ROOTS") {
                command.env("YIJIE_PLATFORM_PRIVATE_ROOTS", roots);
            }
            command
                .env("YIJIE_LOGIN_PROFILE", "phone_sms")
                .env("YIJIE_PERSONAL_HOST_INSTANCE", id.to_string())
                .env(
                    "YIJIE_PERSONAL_HOME",
                    std::env::var_os("YIJIE_PERSONAL_HOME")
                        .ok_or(ChatError::InvalidConfiguration)?,
                );
        }
        if super::connectors::local_acceptance::enabled() {
            let mut options=std::fs::OpenOptions::new();options.create(true).append(true);
            #[cfg(unix)] {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
            }
            let file=options.open(config.host_home.join("local-market-startup.log")).map_err(|_|ChatError::SidecarUnavailable)?;
            if file.metadata().map_err(|_|ChatError::SidecarUnavailable)?.len()>1<<20 {return Err(ChatError::SidecarUnavailable)}
            command.stderr(Stdio::from(file));
        }
        let spawned = command.spawn();
        // Drop Command's transient environment copy promptly, before polling.
        drop(command);
        let mut child = match spawned {
            Ok(child) => child,
            Err(_) => {
                if let Some(mut capture) = prepared {
                    capture.evidence.state = "spawn_failed".to_owned();
                    capture.evidence.ended_at_unix_ms = Some(now_unix_ms());
                    let _ = write_process_evidence(&capture.process_manifest, &capture.evidence);
                }
                state.state = SidecarState::Failed;
                return Err(ChatError::SidecarUnavailable);
            }
        };
        let child_pid = child.id().ok_or(ChatError::SidecarUnavailable)?;
        state.market_control = if self.market_authority.is_some() {
            Some(super::connectors::control::MarketControl::new(
                child.stdin.take().ok_or(ChatError::SidecarUnavailable)?,
                child.stdout.take().ok_or(ChatError::SidecarUnavailable)?,
            ))
        } else {
            None
        };
        state.market_hello = false;
        let capture = if let Some(mut prepared) = prepared {
            prepared.evidence.pid = child.id();
            prepared.evidence.state = "starting".to_owned();
            write_process_evidence(&prepared.process_manifest, &prepared.evidence)?;
            let stdout = child.stdout.take().ok_or(ChatError::SidecarUnavailable)?;
            let stderr = child.stderr.take().ok_or(ChatError::SidecarUnavailable)?;
            Some(ProcessCapture {
                stdout_task: tokio::spawn(capture_bounded_log(stdout, prepared.stdout_file)),
                stderr_task: tokio::spawn(capture_bounded_log(stderr, prepared.stderr_file)),
                evidence_path: prepared.process_manifest,
                evidence: prepared.evidence,
            })
        } else {
            None
        };
        state.child = Some(child);
        state.instance_nonce = Some(instance_nonce.clone());
        state.capture = capture;
        let child_identity = match observe_spawn_identity(
            state
                .child
                .as_mut()
                .expect("spawned child is retained until identity capture"),
            child_pid,
            &config.binary,
            &binary_sha256,
            &instance_nonce,
        )
        .await
        {
            SpawnIdentityOutcome::Owned(identity) => identity,
            SpawnIdentityOutcome::Exited(exit_status) => {
                state.child = None;
                state.instance_nonce = None;
                finalize_capture(state, Some(exit_status), "exited_during_startup").await;
                state.state = SidecarState::Failed;
                return Err(ChatError::SidecarUnavailable);
            }
            SpawnIdentityOutcome::Unknown => {
                retain_unknown_child(state, "spawn_identity_unknown");
                return Err(ChatError::CleanupIncomplete);
            }
        };
        state.child_identity = Some(child_identity);
        self.wait_for_startup(config, state, &instance_nonce)
            .await
    }

    async fn wait_for_startup(
        &self,
        config: &SidecarConfig,
        state: &mut SupervisorState,
        instance_nonce: &str,
    ) -> Result<SidecarState, ChatError> {
        let deadline = tokio::time::Instant::now() + STARTUP_TIMEOUT;
        loop {
            let child_status = match state.child.as_mut() {
                Some(child) => child.try_wait(),
                None => Ok(None),
            };
            match child_status {
                Ok(Some(exit_status)) => {
                    state.child = None;
                    state.child_identity = None;
                    state.instance_nonce = None;
                    finalize_capture(state, Some(exit_status), "exited_during_startup").await;
                    state.state = SidecarState::Failed;
                    return Err(ChatError::SidecarUnavailable);
                }
                Err(_) => {
                    retain_unknown_child(state, "startup_status_unknown");
                    return Err(ChatError::CleanupIncomplete);
                }
                Ok(None) => {}
            }
            if self.liveness(config, instance_nonce).await {
                state.state = SidecarState::HostLive;
                if let Some(authority) = &self.market_authority {
                    if !state.market_hello {
                        use super::connectors::host_generated as wire;
                        let request = wire::HelloRequest {
                            schema_version: 1,
                            request_id: uuid::Uuid::now_v7().to_string(),
                            method: "hello".into(),
                            payload: authority.market_identity(instance_nonce.to_owned()),
                        };
                        let pipe = state
                            .market_control
                            .clone()
                            .ok_or(ChatError::SidecarUnavailable)?;
                        let response = pipe
                            .request::<_, wire::HelloResponse>(&request.request_id, &request)
                            .await;
                        let matches = response.is_ok_and(|response| {
                            let actual = response.data;
                            let bound = actual.ready
                                && actual.host_instance_id == request.payload.host_instance_id
                                && actual.native_process_epoch
                                    == request.payload.native_process_epoch
                                && actual.owner_user_id == request.payload.owner_user_id
                                && actual.tenant_id == request.payload.tenant_id;
                            pipe.set_native_approvals(bound && actual.native_approval_version == Some(1));
                            bound
                        });
                        if !matches {
                            pipe.close().await;
                            retain_unknown_child(state, "market_control_handshake_unavailable");
                            return Err(ChatError::CleanupIncomplete);
                        }
                        authority.bind_market_control(instance_nonce.to_owned(), pipe)?;
                        state.market_hello = true;
                    }
                }
                if state.market_hello && self.market_management_only() {
                    // This explicit mode starts no Runtime. OAuth readiness is
                    // the owned Host and control hello, independent of models.
                    return Ok(state.state);
                }
                if self.runtime_ready(config, instance_nonce).await {
                    if let Some(capture) = state.capture.as_mut() {
                        capture.evidence.state = "ready".to_owned();
                        write_process_evidence(&capture.evidence_path, &capture.evidence)?;
                    }
                    state.state = SidecarState::RuntimeReady;
                    return Ok(state.state);
                }
            }
            if tokio::time::Instant::now() >= deadline {
                let identity = state.child_identity.clone();
                let exit_status = if let Some(pipe) = state.market_control.take() {
                    pipe.close().await;
                    state.market_hello = false;
                    match state.child.as_mut() {
                        Some(child) => tokio::time::timeout(Duration::from_secs(3), child.wait())
                            .await
                            .ok()
                            .and_then(Result::ok),
                        None => None,
                    }
                } else {
                    match (state.child.as_mut(), identity.as_ref()) {
                        (Some(child), Some(identity)) => {
                            terminate_child(
                                child,
                                identity,
                                config.forceful_child_cleanup_enabled(),
                            )
                            .await
                        }
                        _ => None,
                    }
                };
                if exit_status.is_none() && state.child.is_some() {
                    retain_unknown_child(state, "startup_timeout_cleanup_unknown");
                    return Err(ChatError::CleanupIncomplete);
                }
                state.child = None;
                state.child_identity = None;
                state.instance_nonce = None;
                finalize_capture(state, exit_status, "startup_timeout").await;
                state.state = SidecarState::Failed;
                return Err(ChatError::SidecarUnavailable);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub async fn stop(&self) -> Result<SidecarState, ChatError> {
        let mut state = self.inner.lock().await;
        let already_stopping = state.cleanup_unknown;
        let market_stopping = state.market_control.is_some();
        if let Some(pipe) = state.market_control.take() {
            pipe.close().await;
        }
        state.market_hello = false;
        let identity = state.child_identity.clone();
        let had_child = state.child.is_some();
        let exit_status = match (state.child.as_mut(), identity.as_ref()) {
            (Some(child), Some(_)) if already_stopping || market_stopping => {
                tokio::time::timeout(Duration::from_secs(3), child.wait())
                    .await
                    .ok()
                    .and_then(Result::ok)
            }
            (Some(child), Some(identity)) => {
                terminate_child(
                    child,
                    identity,
                    self.config
                        .as_ref()
                        .is_none_or(SidecarConfig::forceful_child_cleanup_enabled),
                )
                .await
            }
            _ => None,
        };
        if had_child && !exit_status.as_ref().is_some_and(ExitStatus::success) {
            retain_unknown_child(&mut state, "stop_outcome_unknown");
            return Err(ChatError::CleanupIncomplete);
        }
        if had_child {
            state.last_stopped_nonce = state.instance_nonce.clone();
        }
        state.cleanup_unknown = false;
        state.child = None;
        state.child_identity = None;
        state.instance_nonce = None;
        finalize_capture(&mut state, exit_status, "stopped").await;
        state.state = if self.config.is_some() {
            SidecarState::Stopped
        } else {
            SidecarState::Disabled
        };
        Ok(state.state)
    }

    pub(crate) async fn stopped_generation(&self) -> Option<String> {
        self.inner.lock().await.last_stopped_nonce.clone()
    }

    #[cfg(feature = "feat126-s10-driver")]
    pub async fn stop_strict_for_driver(&self) -> Result<SidecarState, ChatError> {
        let mut state = self.inner.lock().await;
        if state.cleanup_unknown {
            return Err(ChatError::CleanupIncomplete);
        }
        let had_child = state.child.is_some();
        let identity = state.child_identity.clone();
        let exit_status = match (state.child.as_mut(), identity.as_ref()) {
            (Some(child), Some(identity)) => {
                terminate_child(
                    child,
                    identity,
                    self.config
                        .as_ref()
                        .is_none_or(SidecarConfig::forceful_child_cleanup_enabled),
                )
                .await
            }
            _ => None,
        };
        if !strict_driver_stop_outcome_known(had_child, exit_status.as_ref()) {
            retain_unknown_child(&mut state, "stop_outcome_unknown");
            return Err(ChatError::CleanupIncomplete);
        }
        state.child = None;
        state.child_identity = None;
        state.instance_nonce = None;
        finalize_capture(&mut state, exit_status, "stopped").await;
        state.state = if self.config.is_some() {
            SidecarState::Stopped
        } else {
            SidecarState::Disabled
        };
        Ok(state.state)
    }

    pub(super) async fn connection(&self) -> Result<HostConnection, ChatError> {
        let config = self.config.as_ref().ok_or(ChatError::Disabled)?;
        self.refresh_child_state().await;
        let state = self.inner.lock().await;
        if state.state != SidecarState::RuntimeReady || state.child.is_none() {
            return Err(ChatError::SidecarUnavailable);
        }
        let instance_nonce = state
            .instance_nonce
            .clone()
            .ok_or(ChatError::SidecarUnavailable)?;
        Ok(HostConnection {
            port: config.port,
            token_path: config.host_home.join("api-token"),
            instance_nonce,
        })
    }

    pub(crate) async fn market_connection(
        &self,
    ) -> Result<(HostConnection, super::connectors::control::MarketControl), ChatError> {
        self.refresh_child_state().await;
        let state = self.inner.lock().await;
        let config = self.config.as_ref().ok_or(ChatError::Disabled)?;
        if !state.market_hello || state.child.is_none() || state.cleanup_unknown {
            return Err(ChatError::SidecarUnavailable);
        }
        let pipe = state
            .market_control
            .clone()
            .filter(|pipe| pipe.is_open())
            .ok_or(ChatError::SidecarUnavailable)?;
        Ok((
            HostConnection {
                port: config.port,
                token_path: config.host_home.join("api-token"),
                instance_nonce: state
                    .instance_nonce
                    .clone()
                    .ok_or(ChatError::SidecarUnavailable)?,
            },
            pipe,
        ))
    }

    async fn refresh_child_state(&self) {
        let mut state = self.inner.lock().await;
        let child_status = match state.child.as_mut() {
            Some(child) => child.try_wait(),
            None => Ok(None),
        };
        match child_status {
            Ok(Some(exit_status)) => {
                if let Some(pipe) = state.market_control.take() {
                    pipe.close().await;
                }
                state.market_hello = false;
                state.child = None;
                state.child_identity = None;
                state.instance_nonce = None;
                finalize_capture(&mut state, Some(exit_status), "unexpected_exit").await;
                state.state = SidecarState::Failed;
            }
            Err(_) => retain_unknown_child(&mut state, "status_unknown"),
            Ok(None) => {}
        }
    }

    async fn liveness(&self, config: &SidecarConfig, instance_nonce: &str) -> bool {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct HealthResponse {
            service: String,
            status: String,
        }

        let Ok(response) = self.client.get(config.endpoint("/healthz")).send().await else {
            return false;
        };
        if !valid_instance_response(&response, instance_nonce) || !response.status().is_success() {
            return false;
        }
        let Ok(body) = response.bytes().await else {
            return false;
        };
        if body.len() > 1024 {
            return false;
        }
        serde_json::from_slice::<HealthResponse>(&body)
            .is_ok_and(|health| health.service == "yijie-agent-host" && health.status == "ok")
    }

    async fn runtime_ready(&self, config: &SidecarConfig, instance_nonce: &str) -> bool {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct ReadyResponse {
            status: String,
            runtime_state: String,
        }

        let Ok(response) = self.client.get(config.endpoint("/readyz")).send().await else {
            return false;
        };
        if !valid_instance_response(&response, instance_nonce) || !response.status().is_success() {
            return false;
        }
        let Ok(body) = response.bytes().await else {
            return false;
        };
        if body.len() > 1024 {
            return false;
        }
        serde_json::from_slice::<ReadyResponse>(&body)
            .is_ok_and(|ready| ready.status == "ready" && ready.runtime_state == "ready")
    }
}

fn resolve_instance_nonce(test_profile: Option<&FEAT126TestProfile>) -> Result<String, ChatError> {
    let Some(profile) = test_profile else {
        return Ok(uuid::Uuid::now_v7().to_string());
    };
    if !is_canonical_uuid_v4(&profile.instance_nonce) {
        return Err(ChatError::InvalidConfiguration);
    }
    Ok(profile.instance_nonce.clone())
}

fn is_canonical_uuid_v4(value: &str) -> bool {
    uuid::Uuid::parse_str(value).is_ok_and(|parsed| {
        parsed.get_version_num() == 4
            && parsed.as_bytes()[8] & 0xc0 == 0x80
            && parsed.hyphenated().to_string() == value
    })
}

#[cfg(feature = "feat126-s10-driver")]
fn strict_driver_stop_outcome_known(had_child: bool, exit_status: Option<&ExitStatus>) -> bool {
    !had_child || exit_status.is_some()
}

fn valid_instance_response(response: &reqwest::Response, instance_nonce: &str) -> bool {
    response
        .headers()
        .get("X-Yijie-Host-Instance-Nonce")
        .and_then(|value| value.to_str().ok())
        == Some(instance_nonce)
        && response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("application/json"))
        && response
            .content_length()
            .is_some_and(|length| length <= 1024)
}

async fn terminate_child(
    child: &mut Child,
    expected: &OwnedProcessIdentity,
    _forceful_cleanup_enabled: bool,
) -> Option<ExitStatus> {
    match child.try_wait() {
        Ok(Some(status)) => return Some(status),
        Ok(None) => {}
        Err(_) => return None,
    }
    if child.id() != Some(expected.pid)
        || owned_process_identity_matches(expected).ok() != Some(true)
        || unsafe { libc::kill(expected.pid as i32, libc::SIGTERM) } != 0
    {
        return None;
    }
    match tokio::time::timeout(Duration::from_secs(3), child.wait()).await {
        Ok(Ok(status)) => Some(status),
        Ok(Err(_)) => None,
        Err(_) => child.try_wait().ok().flatten(),
    }
}

fn retain_unknown_child(state: &mut SupervisorState, final_state: &str) {
    state.cleanup_unknown = true;
    state.state = SidecarState::Failed;
    // Keep the child, identity, nonce and capture tasks alive for normal waiting.
    if let Some(capture) = state.capture.as_mut() {
        capture.evidence.state = final_state.to_owned();
        let _ = write_process_evidence(&capture.evidence_path, &capture.evidence);
    }
}

fn owned_process_identity_matches(expected: &OwnedProcessIdentity) -> Result<bool, ()> {
    if expected.pid <= 1 || expected.pid > i32::MAX as u32 {
        return Err(());
    }
    let (ppid, start_time_seconds, start_time_microseconds) = process_start_identity(expected.pid)?;
    let binary = process_binary_path(expected.pid)?;
    let binary_sha256 = file_sha256(&expected.binary).map_err(|_| ())?;
    Ok(owned_process_identity_fields_match(
        expected,
        ppid,
        &binary,
        &binary_sha256,
        start_time_seconds,
        start_time_microseconds,
    ))
}

fn capture_owned_process_identity(
    pid: u32,
    expected_binary: &Path,
    expected_binary_sha256: &str,
    instance_nonce: &str,
) -> Result<OwnedProcessIdentity, ()> {
    if pid <= 1 || pid > i32::MAX as u32 {
        return Err(());
    }
    let (ppid, start_time_seconds, start_time_microseconds) = process_start_identity(pid)?;
    let process_binary = process_binary_path(pid)?;
    if ppid != std::process::id()
        || process_binary != expected_binary
        || start_time_seconds == 0
        || !uuid::Uuid::parse_str(instance_nonce).is_ok_and(|nonce| !nonce.is_nil())
    {
        return Err(());
    }
    Ok(OwnedProcessIdentity {
        pid,
        ppid,
        binary: expected_binary.to_path_buf(),
        process_binary,
        binary_sha256: expected_binary_sha256.to_owned(),
        instance_nonce: instance_nonce.to_owned(),
        start_time_seconds,
        start_time_microseconds,
    })
}

async fn observe_spawn_identity(
    child: &mut Child,
    pid: u32,
    expected_binary: &Path,
    expected_binary_sha256: &str,
    instance_nonce: &str,
) -> SpawnIdentityOutcome {
    let deadline = tokio::time::Instant::now() + STARTUP_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(exit_status)) => return SpawnIdentityOutcome::Exited(exit_status),
            Err(_) => return SpawnIdentityOutcome::Unknown,
            Ok(None) => {}
        }
        if let Ok(identity) = capture_owned_process_identity(
            pid,
            expected_binary,
            expected_binary_sha256,
            instance_nonce,
        ) {
            return SpawnIdentityOutcome::Owned(identity);
        }
        if tokio::time::Instant::now() >= deadline {
            return SpawnIdentityOutcome::Unknown;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn owned_process_identity_fields_match(
    expected: &OwnedProcessIdentity,
    ppid: u32,
    process_binary: &Path,
    binary_sha256: &str,
    start_time_seconds: u64,
    start_time_microseconds: u64,
) -> bool {
    ppid == expected.ppid
        && process_binary == expected.process_binary
        && binary_sha256 == expected.binary_sha256
        && expected.start_time_seconds != 0
        && start_time_seconds == expected.start_time_seconds
        && start_time_microseconds == expected.start_time_microseconds
        && uuid::Uuid::parse_str(&expected.instance_nonce).is_ok_and(|nonce| !nonce.is_nil())
}

#[cfg(target_os = "macos")]
fn process_binary_path(pid: u32) -> Result<PathBuf, ()> {
    const MAX_PATH_BYTES: usize = 4096;
    let mut buffer = vec![0_u8; MAX_PATH_BYTES];
    let length = unsafe {
        libc::proc_pidpath(
            pid as libc::c_int,
            buffer.as_mut_ptr().cast(),
            MAX_PATH_BYTES as u32,
        )
    };
    if length <= 0 || length as usize >= buffer.len() {
        return Err(());
    }
    buffer.truncate(length as usize);
    let path = std::str::from_utf8(&buffer).map_err(|_| ())?;
    fs::canonicalize(path).map_err(|_| ())
}

#[cfg(not(target_os = "macos"))]
fn process_binary_path(pid: u32) -> Result<PathBuf, ()> {
    fs::canonicalize(format!("/proc/{pid}/exe")).map_err(|_| ())
}

#[cfg(target_os = "macos")]
fn process_start_identity(pid: u32) -> Result<(u32, u64, u64), ()> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let expected_size = std::mem::size_of::<libc::proc_bsdinfo>();
    let actual_size = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            expected_size as libc::c_int,
        )
    };
    if actual_size != expected_size as libc::c_int {
        return Err(());
    }
    let info = unsafe { info.assume_init() };
    if info.pbi_pid != pid || info.pbi_ppid == 0 || info.pbi_start_tvsec == 0 {
        return Err(());
    }
    Ok((info.pbi_ppid, info.pbi_start_tvsec, info.pbi_start_tvusec))
}

#[cfg(not(target_os = "macos"))]
fn process_start_identity(pid: u32) -> Result<(u32, u64, u64), ()> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).map_err(|_| ())?;
    let fields = stat
        .rsplit_once(')')
        .ok_or(())?
        .1
        .split_whitespace()
        .collect::<Vec<_>>();
    let ppid = fields.get(1).ok_or(())?.parse::<u32>().map_err(|_| ())?;
    let start_ticks = fields.get(19).ok_or(())?.parse::<u64>().map_err(|_| ())?;
    if ppid == 0 || start_ticks == 0 {
        return Err(());
    }
    Ok((ppid, start_ticks, 0))
}

fn load_feat126_test_profile() -> Result<Option<FEAT126TestProfile>, ChatError> {
    const MASTER: &str = "YIJIE_FEAT126_S10_TEST_PROFILE_ENABLED";
    const RUN_ID: &str = "YIJIE_FEAT126_S10_RUN_ID";
    const BASE_URL: &str = "YIJIE_FEAT126_FAKE_RESPONSES_BASE_URL";
    const RUN_ROOT: &str = "YIJIE_FEAT126_S10_RUN_ROOT";
    let master = read_profile_environment(MASTER)?;
    let run_id = read_profile_environment(RUN_ID)?;
    let base_url = read_profile_environment(BASE_URL)?;
    let run_root = read_profile_environment(RUN_ROOT)?;
    let instance_nonce = read_profile_environment(FEAT126_DRIVER_NONCE_ENV)?;
    validate_feat126_test_profile_values(&master, &run_id, &base_url, &run_root, &instance_nonce)
}

fn read_profile_environment(name: &str) -> Result<String, ChatError> {
    match std::env::var(name) {
        Ok(value) => Ok(value),
        Err(std::env::VarError::NotPresent) => Ok(String::new()),
        Err(std::env::VarError::NotUnicode(_)) => Err(ChatError::InvalidConfiguration),
    }
}

fn validate_feat126_test_profile_values(
    master: &str,
    run_id: &str,
    base_url: &str,
    run_root: &str,
    instance_nonce: &str,
) -> Result<Option<FEAT126TestProfile>, ChatError> {
    if master != "true" {
        if (!master.is_empty() && master != "false")
            || !run_id.is_empty()
            || !base_url.is_empty()
            || !run_root.is_empty()
            || !instance_nonce.is_empty()
        {
            return Err(ChatError::InvalidConfiguration);
        }
        return Ok(None);
    }
    let parsed = uuid::Uuid::parse_str(run_id).map_err(|_| ChatError::InvalidConfiguration)?;
    if parsed.is_nil()
        || parsed.to_string() != run_id
        || base_url != FEAT126_FAKE_RESPONSES_BASE_URL
        || !is_canonical_uuid_v4(instance_nonce)
    {
        return Err(ChatError::InvalidConfiguration);
    }
    let run_root = validate_directory(Path::new(run_root))?;
    recover_stale_process_evidence(&run_root, run_id)?;
    Ok(Some(FEAT126TestProfile {
        run_id: run_id.to_owned(),
        fake_responses_base_url: base_url.to_owned(),
        run_root,
        instance_nonce: instance_nonce.to_owned(),
    }))
}

fn prepare_capture(
    config: &SidecarConfig,
    instance_nonce: &str,
) -> Result<PreparedCapture, ChatError> {
    let profile = config
        .test_profile
        .as_ref()
        .ok_or(ChatError::InvalidConfiguration)?;
    let host_root = create_private_directory(&profile.run_root.join("host"))?;
    let log_directory = create_private_directory(&host_root.join(instance_nonce))?;
    let stdout_file = create_private_file(&log_directory.join("stdout.log"))?;
    let stderr_file = create_private_file(&log_directory.join("stderr.log"))?;
    let process_manifest = log_directory.join("process.json");
    let evidence = ProcessEvidence {
        schema_version: 1,
        run_id: profile.run_id.clone(),
        role: "agent_host_child".to_owned(),
        pid: None,
        ppid: std::process::id(),
        binary_sha256: file_sha256(&config.binary)?,
        instance_nonce: instance_nonce.to_owned(),
        started_at_unix_ms: now_unix_ms(),
        ended_at_unix_ms: None,
        state: "prepared".to_owned(),
        exit_code: None,
        stdout_bytes: 0,
        stderr_bytes: 0,
        stdout_truncated: false,
        stderr_truncated: false,
        log_limit_bytes: MAX_CHILD_LOG_BYTES,
    };
    write_process_evidence(&process_manifest, &evidence)?;
    Ok(PreparedCapture {
        log_directory,
        process_manifest,
        stdout_file,
        stderr_file,
        evidence,
    })
}

fn create_private_directory(path: &Path) -> Result<PathBuf, ChatError> {
    match fs::create_dir(path) {
        Ok(()) => fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|_| ChatError::InvalidConfiguration)?,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(ChatError::InvalidConfiguration),
    }
    validate_directory(path)
}

fn create_private_file(path: &Path) -> Result<File, ChatError> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|_| ChatError::InvalidConfiguration)
}

fn file_sha256(path: &Path) -> Result<String, ChatError> {
    let mut file = File::open(path).map_err(|_| ChatError::InvalidConfiguration)?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 << 10];
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|_| ChatError::InvalidConfiguration)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

async fn capture_bounded_log<R>(mut reader: R, mut file: File) -> LogCaptureResult
where
    R: AsyncRead + Unpin,
{
    let mut result = LogCaptureResult::default();
    let mut buffer = [0_u8; 8 << 10];
    loop {
        let count = match reader.read(&mut buffer).await {
            Ok(0) => break,
            Ok(count) => count,
            Err(_) => {
                result.truncated = true;
                break;
            }
        };
        let remaining = MAX_CHILD_LOG_BYTES.saturating_sub(result.bytes) as usize;
        let write_count = count.min(remaining);
        if write_count > 0 {
            if file.write_all(&buffer[..write_count]).is_err() {
                result.truncated = true;
                break;
            }
            result.bytes += write_count as u64;
        }
        if write_count < count {
            result.truncated = true;
        }
    }
    let _ = file.sync_all();
    result
}

async fn finalize_capture(
    state: &mut SupervisorState,
    exit_status: Option<ExitStatus>,
    final_state: &str,
) {
    let Some(mut capture) = state.capture.take() else {
        return;
    };
    let stdout = capture.stdout_task.await.unwrap_or_default();
    let stderr = capture.stderr_task.await.unwrap_or_default();
    capture.evidence.ended_at_unix_ms = Some(now_unix_ms());
    capture.evidence.state = final_state.to_owned();
    capture.evidence.exit_code = exit_status.and_then(|status| status.code());
    capture.evidence.stdout_bytes = stdout.bytes;
    capture.evidence.stderr_bytes = stderr.bytes;
    capture.evidence.stdout_truncated = stdout.truncated;
    capture.evidence.stderr_truncated = stderr.truncated;
    let _ = write_process_evidence(&capture.evidence_path, &capture.evidence);
}

fn write_process_evidence(path: &Path, evidence: &ProcessEvidence) -> Result<(), ChatError> {
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if metadata.file_type().is_symlink()
            || !metadata.is_file()
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.mode() & 0o077 != 0
        {
            return Err(ChatError::InvalidConfiguration);
        }
    }
    let content = serde_json::to_vec(evidence).map_err(|_| ChatError::InvalidConfiguration)?;
    let temporary = path.with_extension(format!("json.tmp.{}", uuid::Uuid::now_v7()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .map_err(|_| ChatError::InvalidConfiguration)?;
    if file
        .write_all(&content)
        .and_then(|_| file.write_all(b"\n"))
        .and_then(|_| file.sync_all())
        .is_err()
    {
        let _ = fs::remove_file(&temporary);
        return Err(ChatError::InvalidConfiguration);
    }
    if fs::rename(&temporary, path).is_err() {
        let _ = fs::remove_file(&temporary);
        return Err(ChatError::InvalidConfiguration);
    }
    Ok(())
}

fn recover_stale_process_evidence(run_root: &Path, run_id: &str) -> Result<(), ChatError> {
    let host_root = run_root.join("host");
    let Ok(entries) = fs::read_dir(&host_root) else {
        return Ok(());
    };
    for entry in entries {
        let entry = entry.map_err(|_| ChatError::InvalidConfiguration)?;
        let directory = validate_directory(&entry.path())?;
        let path = directory.join("process.json");
        let Ok(content) = fs::read(&path) else {
            continue;
        };
        if content.len() > 16 << 10 {
            return Err(ChatError::InvalidConfiguration);
        }
        let mut evidence: ProcessEvidence =
            serde_json::from_slice(&content).map_err(|_| ChatError::InvalidConfiguration)?;
        if evidence.run_id != run_id || evidence.schema_version != 1 {
            return Err(ChatError::InvalidConfiguration);
        }
        if evidence.ended_at_unix_ms.is_some() {
            continue;
        }
        if let Some(pid) = evidence.pid {
            let result = unsafe { libc::kill(pid as i32, 0) };
            if result == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH) {
                return Err(ChatError::SidecarUnavailable);
            }
        }
        evidence.state = "stale_after_restart".to_owned();
        evidence.ended_at_unix_ms = Some(now_unix_ms());
        write_process_evidence(&path, &evidence)?;
    }
    Ok(())
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

fn required_absolute_file(name: &str) -> Result<PathBuf, ChatError> {
    let value = std::env::var(name).map_err(|_| ChatError::InvalidConfiguration)?;
    validate_executable(Path::new(&value))
}

fn optional_absolute_file(name: &str) -> Result<Option<PathBuf>, ChatError> {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => validate_executable(Path::new(&value)).map(Some),
        _ => Ok(None),
    }
}

fn optional_absolute_regular_file(name: &str) -> Result<Option<PathBuf>, ChatError> {
    let value = match std::env::var(name) {
        Ok(value) if !value.is_empty() => value,
        _ => return Ok(None),
    };
    let path = Path::new(&value);
    if !path.is_absolute() {
        return Err(ChatError::InvalidConfiguration);
    }
    let metadata = fs::symlink_metadata(path).map_err(|_| ChatError::InvalidConfiguration)?;
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o022 != 0
    {
        return Err(ChatError::InvalidConfiguration);
    }
    fs::canonicalize(path)
        .map(Some)
        .map_err(|_| ChatError::InvalidConfiguration)
}

fn optional_owner_only_provider_key_file(name: &str) -> Result<Option<PathBuf>, ChatError> {
    match std::env::var(name) {
        Ok(value) if value.is_empty() => Ok(None),
        Ok(value) => validate_owner_only_provider_key_file(Path::new(&value)).map(Some),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(ChatError::InvalidConfiguration),
    }
}

fn validate_owner_only_provider_key_file(path: &Path) -> Result<PathBuf, ChatError> {
    if !path.is_absolute() {
        return Err(ChatError::InvalidConfiguration);
    }
    let path_metadata = fs::symlink_metadata(path).map_err(|_| ChatError::InvalidConfiguration)?;
    if path_metadata.file_type().is_symlink()
        || !path_metadata.is_file()
        || path_metadata.uid() != unsafe { libc::geteuid() }
        || !matches!(path_metadata.mode() & 0o777, 0o400 | 0o600)
        || path_metadata.len() == 0
        || path_metadata.len() > MAX_PROVIDER_KEY_FILE_BYTES
    {
        return Err(ChatError::InvalidConfiguration);
    }
    let file = File::open(path).map_err(|_| ChatError::InvalidConfiguration)?;
    let metadata = file
        .metadata()
        .map_err(|_| ChatError::InvalidConfiguration)?;
    if !metadata.is_file()
        || metadata.dev() != path_metadata.dev()
        || metadata.ino() != path_metadata.ino()
        || metadata.uid() != unsafe { libc::geteuid() }
        || !matches!(metadata.mode() & 0o777, 0o400 | 0o600)
        || metadata.len() != path_metadata.len()
    {
        return Err(ChatError::InvalidConfiguration);
    }
    fs::canonicalize(path).map_err(|_| ChatError::InvalidConfiguration)
}

fn validate_executable(path: &Path) -> Result<PathBuf, ChatError> {
    if !path.is_absolute() {
        return Err(ChatError::InvalidConfiguration);
    }
    let metadata = fs::symlink_metadata(path).map_err(|_| ChatError::InvalidConfiguration)?;
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o022 != 0
        || metadata.mode() & 0o100 == 0
    {
        return Err(ChatError::InvalidConfiguration);
    }
    fs::canonicalize(path).map_err(|_| ChatError::InvalidConfiguration)
}

fn required_absolute_directory(name: &str) -> Result<PathBuf, ChatError> {
    let value = std::env::var(name).map_err(|_| ChatError::InvalidConfiguration)?;
    validate_directory(Path::new(&value))
}

fn optional_absolute_directory(name: &str) -> Result<Option<PathBuf>, ChatError> {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => validate_directory(Path::new(&value)).map(Some),
        _ => Ok(None),
    }
}

fn validate_directory(path: &Path) -> Result<PathBuf, ChatError> {
    if !path.is_absolute() {
        return Err(ChatError::InvalidConfiguration);
    }
    let metadata = fs::symlink_metadata(path).map_err(|_| ChatError::InvalidConfiguration)?;
    if metadata.file_type().is_symlink()
        || !metadata.is_dir()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
    {
        return Err(ChatError::InvalidConfiguration);
    }
    fs::canonicalize(path).map_err(|_| ChatError::InvalidConfiguration)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn feat164_surfaces_config_is_explicit_and_paired() {
        for (profile, flags) in [
            ("ordinary", (false, false, false)),
            ("market", (true, false, false)),
            ("experts", (true, true, false)),
            ("media", (true, true, true)),
        ] {
            assert!(
                kimi_k31_surface_settings(true, Some(profile), flags.0, flags.1, flags.2).is_ok()
            );
            assert!(
                kimi_k31_surface_settings(true, Some(profile), !flags.0, flags.1, flags.2).is_err()
            );
        }
        assert!(kimi_k31_surface_settings(true, None, false, false, false).is_ok());
        assert!(kimi_k31_surface_settings(false, Some("market"), true, false, false).is_err());
    }

    #[test]
    fn feat152_permission_policy_reaches_the_allowlisted_child_environment() {
        let path = "/local-verification/native-review-policy.md";
        let values =
            permission_child_environment(true, Some("http://127.0.0.1:18083/v1"), Some(path));
        assert!(values.iter().any(|(name, value)| {
            *name == "YIJIE_PERMISSION_VERIFICATION_POLICY_FILE" && value == path
        }));
        assert!(
            permission_child_environment(false, Some("http://127.0.0.1:18083/v1"), Some(path))
                .is_empty()
        );
        for meter in [None, Some("http://127.0.0.1:18084/v1")] {
            let values = permission_child_environment(true, meter, Some(path));
            assert!(!values
                .iter()
                .any(|(name, _)| { *name == "YIJIE_PERMISSION_VERIFICATION_POLICY_FILE" }));
        }
        let without_policy =
            permission_child_environment(true, Some("http://127.0.0.1:18083/v1"), None);
        assert_eq!(without_policy.len(), 3);
        assert!(without_policy.iter().any(|(name, value)| {
            *name == "YIJIE_PERMISSION_VERIFICATION_BASE_URL"
                && value == "http://127.0.0.1:18083/v1"
        }));
        assert!(!without_policy
            .iter()
            .any(|(name, _)| *name == "YIJIE_PERMISSION_VERIFICATION_POLICY_FILE"));
    }

    #[cfg(feature = "feat126-s10-driver")]
    #[test]
    fn strict_driver_stop_never_reports_an_unknown_child_outcome_as_complete() {
        assert!(!strict_driver_stop_outcome_known(true, None));
        assert!(strict_driver_stop_outcome_known(false, None));
    }

    #[cfg(feature = "feat126-s10-driver")]
    #[test]
    fn pid_reuse_or_start_identity_drift_is_never_treated_as_owned() {
        let expected = OwnedProcessIdentity {
            pid: 42,
            ppid: 7,
            binary: PathBuf::from("/synthetic/host"),
            process_binary: PathBuf::from("/synthetic/host"),
            binary_sha256: "a".repeat(64),
            instance_nonce: "019fbd88-cbc3-4bf1-934d-7b05cd693f80".to_owned(),
            start_time_seconds: 100,
            start_time_microseconds: 200,
        };
        assert!(owned_process_identity_fields_match(
            &expected,
            7,
            Path::new("/synthetic/host"),
            &"a".repeat(64),
            100,
            200,
        ));
        assert!(!owned_process_identity_fields_match(
            &expected,
            7,
            Path::new("/synthetic/host"),
            &"a".repeat(64),
            100,
            201,
        ));
        assert!(!owned_process_identity_fields_match(
            &expected,
            8,
            Path::new("/synthetic/host"),
            &"a".repeat(64),
            100,
            200,
        ));
    }

    #[cfg(feature = "feat126-s10-driver")]
    #[tokio::test]
    async fn strict_termination_rechecks_live_spawn_identity_before_signalling() {
        let binary = fs::canonicalize("/bin/sleep").unwrap();
        let nonce = "12600000-0000-4000-8000-000000000001";
        let mut child = Command::new(&binary)
            .arg("30")
            .env_clear()
            .env("YIJIE_AGENT_HOST_INSTANCE_NONCE", nonce)
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let pid = child.id().unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let binary_sha256 = file_sha256(&binary).unwrap();
        let expected = capture_owned_process_identity(pid, &binary, &binary_sha256, nonce).unwrap();
        assert_eq!(process_binary_path(pid).unwrap(), expected.process_binary);
        assert_eq!(file_sha256(&binary).unwrap(), expected.binary_sha256);
        assert!(owned_process_identity_matches(&expected).unwrap());

        let reused = OwnedProcessIdentity {
            start_time_microseconds: expected.start_time_microseconds.saturating_add(1),
            ..expected.clone()
        };
        assert!(terminate_child(&mut child, &reused, true).await.is_none());
        assert!(child.try_wait().unwrap().is_none());
        assert!(terminate_child(&mut child, &expected, true).await.is_some());
    }

    #[test]
    fn test_profile_consumes_infra_nonce_and_default_nonce_stays_uuid_v7() {
        const FIRST: &str = "12600000-0000-4000-8000-000000000001";
        const SECOND: &str = "12600000-0000-4000-8000-000000000002";
        let first_lifecycle = FEAT126TestProfile {
            run_id: "12600000-0000-4000-8000-100000000001".to_owned(),
            fake_responses_base_url: FEAT126_FAKE_RESPONSES_BASE_URL.to_owned(),
            run_root: PathBuf::from("/synthetic/first"),
            instance_nonce: FIRST.to_owned(),
        };
        let second_lifecycle = FEAT126TestProfile {
            instance_nonce: SECOND.to_owned(),
            ..first_lifecycle.clone()
        };
        assert_eq!(
            resolve_instance_nonce(Some(&first_lifecycle)).unwrap(),
            FIRST
        );
        assert_eq!(
            resolve_instance_nonce(Some(&second_lifecycle)).unwrap(),
            SECOND
        );
        assert_ne!(
            first_lifecycle.instance_nonce,
            second_lifecycle.instance_nonce
        );

        for _ in 0..16 {
            let production_nonce = resolve_instance_nonce(None).unwrap();
            let parsed_production = uuid::Uuid::parse_str(&production_nonce).unwrap();
            assert_eq!(parsed_production.hyphenated().to_string(), production_nonce);
            assert_eq!(parsed_production.get_version_num(), 7);
        }
    }

    #[test]
    fn feat164_predecessor_permission_requires_candidate_and_fixed_qualification() {
        for candidate in [false, true] {
            for qualification in [false, true] {
                for value in [None, Some(""), Some("false")] {
                    assert_eq!(
                        kimi_k31_predecessor_setting(candidate, qualification, value),
                        Ok(false)
                    );
                }
                assert_eq!(
                    kimi_k31_predecessor_setting(candidate, qualification, Some("true")).is_ok(),
                    candidate && qualification
                );
                assert!(
                    kimi_k31_predecessor_setting(candidate, qualification, Some("yes")).is_err()
                );
            }
        }
    }

    #[test]
    fn feat164_pause_is_explicit_and_reaches_only_candidate_child() {
        for candidate in [false, true] {
            for value in [None, Some(""), Some("false")] {
                assert_eq!(kimi_k31_pause_setting(candidate, value), Ok(false));
            }
            assert_eq!(
                kimi_k31_pause_setting(candidate, Some("true")).is_ok(),
                candidate
            );
            assert!(kimi_k31_pause_setting(candidate, Some("yes")).is_err());
        }
        assert!(kimi_k31_activation_environment(false).is_empty());
        assert_eq!(
            kimi_k31_activation_environment(true),
            vec![("YIJIE_KIMI_K31_EXECUTION_PAUSED", "true".into())]
        );
    }

    #[test]
    fn sidecar_environment_is_allowlisted_and_contains_no_provider_secret() {
        let config = SidecarConfig {
            binary: PathBuf::from("/synthetic/host"),
            host_home: PathBuf::from("/synthetic/home"),
            port: 18080,
            codex_binary: None,
            codex_manifest: None,
            codex_home: None,
            test_profile: None,
            artifact_v3_enabled: false,
            feat134_streaming_enabled: false,
            feat136_command_tool_items_enabled: false,
            feat137_command_approval_enabled: false,
            feat128_s10_profile: false,
            minimax_provider_enabled: false,
            image_generation_enabled: false,
            minimax_api_key_file: None,
            chat_models_enabled: false,
            kimi_api_key_file: None,
            kimi_k31_execution_paused: false,
            kimi_k31_allow_managed_predecessor: false,
        };
        let environment = config.environment(
            "019fbd88-cbc3-7bf1-934d-7b05cd693f80",
            None,
            None,
            false,
            None,
        );
        let names = environment
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec![
                "YIJIE_ENV",
                "YIJIE_AGENT_HOST_PORT",
                "YIJIE_AGENT_HOST_HOME",
                "YIJIE_AGENT_HOST_V2_RAW_REASONING_ENABLED",
                "YIJIE_AGENT_HOST_V2_TITLE_ENABLED",
                "YIJIE_NATIVE_REASONING_ENABLED",
                "YIJIE_AGENT_HOST_V2_CLEANUP_ENABLED",
                "YIJIE_AGENT_HOST_V2_MULTIMODAL_TURNS_ENABLED",
                "YIJIE_AGENT_HOST_INSTANCE_NONCE",
                "YIJIE_AGENT_HOST_PARENT_PID",
                "PATH",
            ]
        );
        assert!(environment
            .iter()
            .any(|(name, value)| *name == "YIJIE_NATIVE_REASONING_ENABLED" && value == "false"));
        assert!(!names.iter().any(|name| name.contains("KEY")));
        assert!(!names.iter().any(|name| name.contains("MINIMAX")));
        assert_eq!(
            config.endpoint("/healthz"),
            "http://127.0.0.1:18080/healthz"
        );
        assert!(environment.iter().any(|(name, value)| {
            *name == "YIJIE_AGENT_HOST_INSTANCE_NONCE"
                && value == "019fbd88-cbc3-7bf1-934d-7b05cd693f80"
        }));
        assert!(environment.iter().any(|(name, value)| {
            *name == AGENT_HOST_PARENT_PID_ENV && value == &std::process::id().to_string()
        }));
        assert!(environment.iter().any(|(name, value)| {
            *name == "YIJIE_AGENT_HOST_V2_MULTIMODAL_TURNS_ENABLED" && value == "true"
        }));
        assert!(environment.iter().any(|(name, value)| {
            *name == "YIJIE_AGENT_HOST_V2_CLEANUP_ENABLED" && value == "true"
        }));
        let mut candidate = config.clone();
        candidate.chat_models_enabled = true;
        candidate.kimi_k31_allow_managed_predecessor = true;
        let child = candidate.environment(
            "019fbd88-cbc3-7bf1-934d-7b05cd693f80",
            None,
            None,
            false,
            None,
        );
        assert_eq!(
            child
                .iter()
                .filter(
                    |(name, value)| *name == "YIJIE_KIMI_K31_ALLOW_MANAGED_PREDECESSOR"
                        && value == "true"
                )
                .count(),
            usize::from(cfg!(feature = "kimi-k31-pro-candidate")),
        );
    }

    #[test]
    fn feat136_sidecar_gate_is_exact_local_and_depends_on_feat134() {
        assert_eq!(
            feat136_exact_local_enabled(None, Some("local"), Some("demo_fast"), true),
            Ok(false)
        );
        assert_eq!(
            feat136_exact_local_enabled(Some("false"), Some("local"), Some("demo_fast"), true,),
            Ok(false)
        );
        assert_eq!(
            feat136_exact_local_enabled(Some("true"), Some("local"), Some("demo_fast"), true,),
            Ok(true)
        );
        assert_eq!(
            feat136_exact_local_enabled(Some("true"), Some("local"), Some("demo_fast"), false,),
            Err(ChatError::InvalidConfiguration)
        );
        for (flag, environment, profile) in [
            (Some("true"), Some("production"), Some("demo_fast")),
            (Some("true"), Some("local"), Some("default")),
            (Some("TRUE"), Some("local"), Some("demo_fast")),
        ] {
            assert_eq!(
                feat136_exact_local_enabled(flag, environment, profile, true),
                Err(ChatError::InvalidConfiguration)
            );
        }
    }

    #[test]
    fn feat137_retirement_rejects_former_exact_activation() {
        assert_eq!(
            feat137_exact_local_enabled(Some("true"), Some("local"), Some("demo_fast"), true, true,),
            Err(ChatError::InvalidConfiguration)
        );
        for (flag, environment, profile, feat134, feat136) in [
            (Some("true"), Some("local"), Some("demo_fast"), false, true),
            (Some("true"), Some("local"), Some("demo_fast"), true, false),
            (
                Some("true"),
                Some("production"),
                Some("demo_fast"),
                true,
                true,
            ),
            (Some("true"), Some("local"), Some("default"), true, true),
            (Some("TRUE"), Some("local"), Some("demo_fast"), true, true),
        ] {
            assert_eq!(
                feat137_exact_local_enabled(flag, environment, profile, feat134, feat136),
                Err(ChatError::InvalidConfiguration)
            );
        }
    }

    #[test]
    fn native_daily_reasoning_uses_only_the_current_provider_environment() {
        // Run with the canonical local permission environment. No executable,
        // credential, permissions mutation, or child process is needed.
        let permissions = super::super::runtime_permissions::enabled();
        let config = SidecarConfig {
            binary: PathBuf::from("/ordinary/host"),
            host_home: PathBuf::from("/ordinary/home"),
            port: 18080,
            codex_binary: None,
            codex_manifest: None,
            codex_home: None,
            test_profile: None,
            artifact_v3_enabled: true,
            feat134_streaming_enabled: false,
            feat136_command_tool_items_enabled: false,
            feat137_command_approval_enabled: false,
            feat128_s10_profile: false,
            minimax_provider_enabled: true,
            image_generation_enabled: true,
            minimax_api_key_file: Some(PathBuf::from("/ordinary/key-file")),
            chat_models_enabled: false,
            kimi_api_key_file: None,
            kimi_k31_execution_paused: false,
            kimi_k31_allow_managed_predecessor: false,
        };
        for demo in [false, true] {
            let values = config.environment("native-check", None, None, demo, None);
            assert!(values
                .iter()
                .any(|(key, value)| *key == "YIJIE_NATIVE_REASONING_ENABLED"
                    && value == &(demo && permissions).to_string()));
            assert!(!values.iter().any(|(key, _)| *key == FEAT134_STREAMING_ENV));
            assert!(values.iter().any(|(key, value)| *key
                == "YIJIE_AGENT_HOST_V2_RAW_REASONING_ENABLED"
                && value == "false"));
            assert!(values
                .iter()
                .any(|(key, value)| *key == FEAT128_IMAGE_GENERATION_ENV && value == "true"));
        }
        let no_provider = SidecarConfig {
            minimax_provider_enabled: false,
            ..config
        };
        assert!(no_provider
            .environment("native-check", None, None, true, None)
            .iter()
            .any(|(key, value)| *key == "YIJIE_NATIVE_REASONING_ENABLED" && value == "false"));
    }

    #[test]
    fn feat136_sidecar_child_environment_is_closed_and_dependent() {
        let disabled = SidecarConfig {
            binary: PathBuf::from("/synthetic/host"),
            host_home: PathBuf::from("/synthetic/home"),
            port: 18080,
            codex_binary: None,
            codex_manifest: None,
            codex_home: None,
            test_profile: None,
            artifact_v3_enabled: false,
            feat134_streaming_enabled: false,
            feat136_command_tool_items_enabled: false,
            feat137_command_approval_enabled: false,
            feat128_s10_profile: false,
            minimax_provider_enabled: false,
            image_generation_enabled: false,
            minimax_api_key_file: None,
            chat_models_enabled: false,
            kimi_api_key_file: None,
            kimi_k31_execution_paused: false,
            kimi_k31_allow_managed_predecessor: false,
        };
        let child_environment = |config: &SidecarConfig| {
            config.environment(
                "019fbd88-cbc3-7bf1-934d-7b05cd693f80",
                None,
                None,
                true,
                None,
            )
        };

        let disabled_environment = child_environment(&disabled);
        assert!(!disabled_environment.iter().any(|(name, _)| {
            matches!(
                *name,
                FEAT134_STREAMING_ENV
                    | FEAT136_COMMAND_TOOL_ITEMS_ENV
                    | FEAT137_COMMAND_APPROVAL_ENV
            )
        }));

        let inconsistent = SidecarConfig {
            feat136_command_tool_items_enabled: true,
            ..disabled.clone()
        };
        assert!(!child_environment(&inconsistent)
            .iter()
            .any(|(name, _)| *name == FEAT136_COMMAND_TOOL_ITEMS_ENV));

        let enabled = SidecarConfig {
            feat134_streaming_enabled: true,
            feat136_command_tool_items_enabled: true,
            ..disabled
        };
        let enabled_environment = child_environment(&enabled);
        for expected_name in [FEAT134_STREAMING_ENV, FEAT136_COMMAND_TOOL_ITEMS_ENV] {
            let entries = enabled_environment
                .iter()
                .filter(|(name, value)| *name == expected_name && value == "true")
                .count();
            assert_eq!(
                entries, 1,
                "unexpected child gate entry for {expected_name}"
            );
        }
        assert!(!enabled_environment
            .iter()
            .any(|(name, _)| *name == FEAT137_COMMAND_APPROVAL_ENV));
        let feat137_enabled = SidecarConfig {
            feat137_command_approval_enabled: true,
            ..enabled
        };
        let feat137_environment = child_environment(&feat137_enabled);
        assert_eq!(
            feat137_environment
                .iter()
                .filter(|(name, value)| {
                    *name == FEAT137_COMMAND_APPROVAL_ENV && value == "true"
                })
                .count(),
            1
        );
        assert!(!enabled_environment
            .iter()
            .any(|(name, _)| *name == "VITE_YIJIE_FEAT136_EXECUTION_ENABLED"));
    }

    #[test]
    fn demo_fast_forwards_exact_profile_and_native_skill_roots_without_bearer() {
        let config = SidecarConfig {
            binary: PathBuf::from("/synthetic/host"),
            host_home: PathBuf::from("/synthetic/home"),
            port: 18080,
            codex_binary: None,
            codex_manifest: None,
            codex_home: None,
            test_profile: None,
            artifact_v3_enabled: false,
            feat134_streaming_enabled: false,
            feat136_command_tool_items_enabled: false,
            feat137_command_approval_enabled: false,
            feat128_s10_profile: false,
            minimax_provider_enabled: false,
            image_generation_enabled: false,
            minimax_api_key_file: None,
            chat_models_enabled: false,
            kimi_api_key_file: None,
            kimi_k31_execution_paused: false,
            kimi_k31_allow_managed_predecessor: false,
        };
        let roots = SkillRoots {
            bundle_root: PathBuf::from("/Applications/YiJie.app/Contents/Resources/skill-packages"),
            install_root: PathBuf::from(
                "/Users/test/Library/Application Support/YiJieAI/skills/installed",
            ),
        };
        let environment = config.environment(
            "019fbd88-cbc3-7bf1-934d-7b05cd693f80",
            None,
            None,
            true,
            Some(&roots),
        );
        for (name, expected) in [
            ("YIJIE_LOCAL_PROFILE", "demo_fast"),
            (
                "YIJIE_SKILL_BUNDLE_ROOT",
                "/Applications/YiJie.app/Contents/Resources/skill-packages",
            ),
            (
                "YIJIE_SKILL_INSTALL_ROOT",
                "/Users/test/Library/Application Support/YiJieAI/skills/installed",
            ),
        ] {
            assert!(environment.iter().any(|(actual_name, actual_value)| {
                *actual_name == name && actual_value == expected
            }));
        }
        assert!(!environment.iter().any(|(name, _)| {
            name.to_ascii_lowercase().contains("bearer")
                || name.to_ascii_lowercase().contains("token")
        }));
    }

    #[test]
    fn minimax_key_file_path_is_owner_only_revalidated_and_narrowly_forwarded() {
        let root = private_test_directory("minimax-key-file");
        let path = root.join("minimax-api-key");
        fs::write(&path, b"test-only-placeholder\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let canonical = validate_owner_only_provider_key_file(&path).unwrap();
        let config = SidecarConfig {
            binary: PathBuf::from("/synthetic/host"),
            host_home: PathBuf::from("/synthetic/home"),
            port: 18080,
            codex_binary: None,
            codex_manifest: None,
            codex_home: None,
            test_profile: None,
            artifact_v3_enabled: true,
            feat134_streaming_enabled: false,
            feat136_command_tool_items_enabled: false,
            feat137_command_approval_enabled: false,
            feat128_s10_profile: false,
            minimax_provider_enabled: true,
            image_generation_enabled: true,
            minimax_api_key_file: Some(canonical.clone()),
            chat_models_enabled: false,
            kimi_api_key_file: None,
            kimi_k31_execution_paused: false,
            kimi_k31_allow_managed_predecessor: false,
        };
        assert_eq!(config.validate_provider_key_file(), Ok(()));
        let environment = config.environment(
            "019fbd88-cbc3-7bf1-934d-7b05cd693f80",
            None,
            None,
            false,
            None,
        );
        let provider_entries = environment
            .iter()
            .filter(|(name, _)| {
                matches!(
                    *name,
                    FEAT128_IMAGE_GENERATION_ENV | MODEL_PROVIDER_ENV | MINIMAX_API_KEY_FILE_ENV
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(provider_entries.len(), 3);
        assert_eq!(provider_entries[0].0, FEAT128_IMAGE_GENERATION_ENV);
        assert_eq!(provider_entries[0].1, "true");
        assert_eq!(provider_entries[1].0, MODEL_PROVIDER_ENV);
        assert_eq!(provider_entries[1].1, MINIMAX_PROVIDER_ID);
        assert_eq!(provider_entries[2].0, MINIMAX_API_KEY_FILE_ENV);
        assert_eq!(provider_entries[2].1, canonical.to_string_lossy());
        assert!(!environment
            .iter()
            .any(|(name, _)| *name == "YIJIE_MINIMAX_API_KEY"));
        assert!(!environment
            .iter()
            .any(|(name, _)| *name == CHAT_ARTIFACTS_V3_ENV));

        let stable_api_only = SidecarConfig {
            image_generation_enabled: false,
            ..config.clone()
        };
        let stable_environment = stable_api_only.environment(
            "019fbd88-cbc3-7bf1-934d-7b05cd693f80",
            None,
            None,
            false,
            None,
        );
        assert!(!stable_environment
            .iter()
            .any(|(name, _)| *name == FEAT128_IMAGE_GENERATION_ENV));
        assert!(stable_environment
            .iter()
            .any(|(name, value)| *name == MODEL_PROVIDER_ENV && value == MINIMAX_PROVIDER_ID));
        assert!(stable_environment.iter().any(|(name, value)| {
            *name == MINIMAX_API_KEY_FILE_ENV && value == &canonical.to_string_lossy()
        }));
        assert!(!config.forceful_child_cleanup_enabled());
        assert!(!stable_api_only.forceful_child_cleanup_enabled());
        assert_eq!(stable_api_only.validate_provider_key_file(), Ok(()));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn minimax_key_file_configuration_rejects_direct_keys_and_unsafe_files() {
        assert_eq!(parse_minimax_provider(""), Ok(false));
        assert_eq!(parse_minimax_provider(MINIMAX_PROVIDER_ID), Ok(true));
        assert_eq!(
            parse_minimax_provider("unsupported"),
            Err(ChatError::InvalidConfiguration)
        );
        assert_eq!(
            validate_minimax_provider_configuration(true, true, true, true, false),
            Ok(())
        );
        assert_eq!(
            validate_minimax_provider_configuration(true, false, false, true, false),
            Ok(())
        );
        assert_eq!(
            validate_minimax_provider_configuration(false, false, false, false, false),
            Ok(())
        );
        assert_eq!(
            validate_minimax_provider_configuration(true, false, false, false, false),
            Err(ChatError::InvalidConfiguration)
        );
        assert_eq!(
            validate_minimax_provider_configuration(false, false, false, true, false),
            Err(ChatError::InvalidConfiguration)
        );
        assert_eq!(
            validate_minimax_provider_configuration(true, true, false, true, false),
            Err(ChatError::InvalidConfiguration)
        );
        assert_eq!(
            validate_minimax_provider_configuration(false, true, true, false, false),
            Err(ChatError::InvalidConfiguration)
        );
        assert_eq!(
            validate_minimax_provider_configuration(true, false, false, true, true),
            Err(ChatError::InvalidConfiguration)
        );

        let root = private_test_directory("minimax-key-file-invalid");
        let empty = root.join("empty");
        fs::write(&empty, b"").unwrap();
        fs::set_permissions(&empty, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            validate_owner_only_provider_key_file(&empty),
            Err(ChatError::InvalidConfiguration)
        );

        let oversized = root.join("oversized");
        fs::write(
            &oversized,
            vec![b'x'; MAX_PROVIDER_KEY_FILE_BYTES as usize + 1],
        )
        .unwrap();
        fs::set_permissions(&oversized, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            validate_owner_only_provider_key_file(&oversized),
            Err(ChatError::InvalidConfiguration)
        );

        let target = root.join("target");
        let link = root.join("link");
        fs::write(&target, b"test-only-placeholder\n").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(
            validate_owner_only_provider_key_file(&link),
            Err(ChatError::InvalidConfiguration)
        );
        assert_eq!(
            validate_owner_only_provider_key_file(Path::new("relative-key")),
            Err(ChatError::InvalidConfiguration)
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn feat126_test_profile_is_exact_closed_and_allowlisted() {
        const RUN_ID: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693f80";
        const NONCE: &str = "12600000-0000-4000-8000-000000000001";
        let root = private_test_directory("profile");
        assert!(validate_feat126_test_profile_values(
            "true",
            RUN_ID,
            FEAT126_FAKE_RESPONSES_BASE_URL,
            root.to_str().unwrap(),
            NONCE,
        )
        .unwrap()
        .is_some());
        for values in [
            ("TRUE", RUN_ID, FEAT126_FAKE_RESPONSES_BASE_URL, NONCE),
            ("false", RUN_ID, FEAT126_FAKE_RESPONSES_BASE_URL, NONCE),
            ("true", "not-a-uuid", FEAT126_FAKE_RESPONSES_BASE_URL, NONCE),
            ("true", RUN_ID, "http://localhost:18082/v1", NONCE),
            ("true", RUN_ID, "https://127.0.0.1:18082/v1", NONCE),
            ("true", RUN_ID, FEAT126_FAKE_RESPONSES_BASE_URL, ""),
            (
                "true",
                RUN_ID,
                FEAT126_FAKE_RESPONSES_BASE_URL,
                "019fbd88-cbc3-7bf1-934d-7b05cd693f80",
            ),
            (
                "true",
                RUN_ID,
                FEAT126_FAKE_RESPONSES_BASE_URL,
                "12600000-0000-4000-800A-000000000001",
            ),
            (
                "true",
                RUN_ID,
                FEAT126_FAKE_RESPONSES_BASE_URL,
                "12600000-0000-4000-0000-000000000001",
            ),
        ] {
            assert_eq!(
                validate_feat126_test_profile_values(
                    values.0,
                    values.1,
                    values.2,
                    root.to_str().unwrap(),
                    values.3,
                ),
                Err(ChatError::InvalidConfiguration)
            );
        }
        assert_eq!(
            validate_feat126_test_profile_values("false", "", "", "", NONCE),
            Err(ChatError::InvalidConfiguration)
        );

        let binary = root.join("agent-host");
        fs::write(&binary, b"synthetic executable").unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
        let profile = FEAT126TestProfile {
            run_id: RUN_ID.to_owned(),
            fake_responses_base_url: FEAT126_FAKE_RESPONSES_BASE_URL.to_owned(),
            run_root: root.clone(),
            instance_nonce: NONCE.to_owned(),
        };
        let config = SidecarConfig {
            binary,
            host_home: root.join("host-home"),
            port: 18081,
            codex_binary: Some(root.join("codex")),
            codex_manifest: Some(root.join("runtime-manifest.json")),
            codex_home: Some(root.join("codex-home")),
            test_profile: Some(profile),
            artifact_v3_enabled: false,
            feat134_streaming_enabled: false,
            feat136_command_tool_items_enabled: false,
            feat137_command_approval_enabled: false,
            feat128_s10_profile: false,
            minimax_provider_enabled: false,
            image_generation_enabled: false,
            minimax_api_key_file: None,
            chat_models_enabled: false,
            kimi_api_key_file: None,
            kimi_k31_execution_paused: false,
            kimi_k31_allow_managed_predecessor: false,
        };
        let nonce = NONCE;
        let prepared = prepare_capture(&config, nonce).unwrap();
        let prepared_evidence: ProcessEvidence =
            serde_json::from_slice(&fs::read(&prepared.process_manifest).unwrap()).unwrap();
        assert_eq!(prepared_evidence.state, "prepared");
        assert_eq!(prepared_evidence.pid, None);
        let environment = config.environment(
            nonce,
            Some(&prepared.log_directory),
            Some(&prepared.process_manifest),
            false,
            None,
        );
        let names = environment
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>();
        let expected = vec![
            "YIJIE_ENV",
            "YIJIE_AGENT_HOST_PORT",
            "YIJIE_AGENT_HOST_HOME",
            "YIJIE_AGENT_HOST_V2_RAW_REASONING_ENABLED",
            "YIJIE_AGENT_HOST_V2_TITLE_ENABLED",
            "YIJIE_AGENT_HOST_V2_CLEANUP_ENABLED",
            "YIJIE_AGENT_HOST_V2_MULTIMODAL_TURNS_ENABLED",
            "YIJIE_AGENT_HOST_INSTANCE_NONCE",
            "YIJIE_AGENT_HOST_PARENT_PID",
            "PATH",
            "YIJIE_FEAT126_S10_TEST_PROFILE_ENABLED",
            "YIJIE_FEAT126_S10_RUN_ID",
            "YIJIE_FEAT126_FAKE_RESPONSES_BASE_URL",
            "YIJIE_FEAT126_S10_PARENT_PID",
            "YIJIE_FEAT126_S10_HOST_LOG_DIR",
            "YIJIE_FEAT126_S10_PROCESS_MANIFEST",
            "YIJIE_CODEX_BINARY",
            "YIJIE_CODEX_MANIFEST",
            "YIJIE_CODEX_HOME",
        ];
        assert_eq!(names, expected);
        assert!(environment.iter().any(|(name, value)| {
            *name == "YIJIE_AGENT_HOST_V2_RAW_REASONING_ENABLED" && value == "true"
        }));
        assert!(environment.iter().any(|(name, value)| {
            *name == "YIJIE_AGENT_HOST_V2_CLEANUP_ENABLED" && value == "true"
        }));
        assert!(environment.iter().any(|(name, value)| {
            *name == "YIJIE_AGENT_HOST_V2_TITLE_ENABLED" && value == "false"
        }));
        assert!(environment.iter().any(|(name, value)| {
            *name == "YIJIE_AGENT_HOST_V2_MULTIMODAL_TURNS_ENABLED" && value == "true"
        }));
        assert!(!names
            .iter()
            .any(|name| name.contains("KEY") || name.contains("MINIMAX")));
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(feature = "feat128-s10-runtime")]
    #[test]
    fn feat128_s10_profile_maps_the_exact_child_capabilities() {
        const RUN_ID: &str = "12800000-0000-4000-8000-000000000010";
        const NONCE: &str = "12800000-0000-4000-8000-000000000011";
        let root = private_test_directory("feat128-s10-red");
        let config = SidecarConfig {
            binary: PathBuf::from("/synthetic/host"),
            host_home: root.join("host-home"),
            port: 18080,
            codex_binary: None,
            codex_manifest: None,
            codex_home: None,
            test_profile: Some(FEAT126TestProfile {
                run_id: RUN_ID.to_owned(),
                fake_responses_base_url: FEAT126_FAKE_RESPONSES_BASE_URL.to_owned(),
                run_root: root.clone(),
                instance_nonce: NONCE.to_owned(),
            }),
            artifact_v3_enabled: true,
            feat128_s10_profile: true,
            minimax_provider_enabled: false,
            image_generation_enabled: false,
            minimax_api_key_file: None,
            chat_models_enabled: false,
            kimi_api_key_file: None,
            kimi_k31_execution_paused: false,
            kimi_k31_allow_managed_predecessor: false,
        };
        let host_root = create_private_directory(&root.join("host")).unwrap();
        let log_directory = create_private_directory(&host_root.join(NONCE)).unwrap();
        let process_manifest = log_directory.join("process.json");
        let environment = config.environment(
            NONCE,
            Some(&log_directory),
            Some(&process_manifest),
            false,
            None,
        );
        for (name, value) in [
            ("YIJIE_AGENT_HOST_V3_ARTIFACTS_ENABLED", "true"),
            ("YIJIE_FEAT128_S10_TEST_PROFILE_ENABLED", "true"),
            ("YIJIE_FEAT128_SYNTHETIC_ENABLED", "true"),
            ("YIJIE_FEAT128_SYNTHETIC_MANIFEST", "feat128-artifact-v1"),
        ] {
            assert!(
                environment.iter().any(|(actual_name, actual_value)| {
                    *actual_name == name && actual_value == value
                }),
                "child environment omitted {name}"
            );
        }
        assert!(!environment
            .iter()
            .any(|(name, _)| *name == "YIJIE_CHAT_ARTIFACTS_V3_ENABLED"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn feat128_s10_profile_is_exact_closed_and_default_off() {
        assert_eq!(parse_exact_boolean_value(""), Ok(false));
        assert_eq!(parse_exact_boolean_value("false"), Ok(false));
        assert_eq!(parse_exact_boolean_value("true"), Ok(true));
        for value in ["TRUE", "False", "1", " true", "true "] {
            assert_eq!(
                parse_exact_boolean_value(value),
                Err(ChatError::InvalidConfiguration)
            );
        }

        assert_eq!(
            validate_feat128_s10_profile_values(false, false, false, false, false),
            Ok(())
        );
        assert_eq!(
            validate_feat128_s10_profile_values(true, true, true, true, false),
            Ok(())
        );
        for values in [
            (true, false, true, true, false),
            (true, true, false, true, false),
            (true, true, true, false, false),
            (true, true, true, true, true),
        ] {
            assert_eq!(
                validate_feat128_s10_profile_values(
                    values.0, values.1, values.2, values.3, values.4
                ),
                Err(ChatError::InvalidConfiguration)
            );
        }
    }

    #[tokio::test]
    async fn child_log_capture_is_owner_only_and_bounded() {
        let root = private_test_directory("bounded-log");
        let path = root.join("stdout.log");
        let file = create_private_file(&path).unwrap();
        let (mut writer, reader) = tokio::io::duplex((MAX_CHILD_LOG_BYTES as usize) + 4096);
        let capture = tokio::spawn(capture_bounded_log(reader, file));
        let payload = vec![b'x'; (MAX_CHILD_LOG_BYTES as usize) + 1024];
        writer.write_all(&payload).await.unwrap();
        writer.shutdown().await.unwrap();
        let result = capture.await.unwrap();
        assert_eq!(result.bytes, MAX_CHILD_LOG_BYTES);
        assert!(result.truncated);
        let metadata = fs::symlink_metadata(&path).unwrap();
        assert_eq!(metadata.len(), MAX_CHILD_LOG_BYTES);
        assert_eq!(metadata.mode() & 0o777, 0o600);
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn distinct_test_profile_lifecycles_record_content_free_child_crash_evidence() {
        const RUN_ID: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693f80";
        const NONCES: [&str; 2] = [
            "12600000-0000-4000-8000-000000000001",
            "12600000-0000-4000-8000-000000000002",
        ];
        let root = private_test_directory("child-crash");
        for name in ["host-home", "codex-home"] {
            create_private_directory(&root.join(name)).unwrap();
        }
        let binary = root.join("agent-host");
        fs::write(
            &binary,
            b"#!/bin/sh\necho host_started\necho host_failed >&2\nexit 7\n",
        )
        .unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
        for nonce in NONCES {
            let config = SidecarConfig {
                binary: binary.clone(),
                host_home: root.join("host-home"),
                port: 18081,
                codex_binary: None,
                codex_manifest: None,
                codex_home: None,
                test_profile: Some(FEAT126TestProfile {
                    run_id: RUN_ID.to_owned(),
                    fake_responses_base_url: FEAT126_FAKE_RESPONSES_BASE_URL.to_owned(),
                    run_root: root.clone(),
                    instance_nonce: nonce.to_owned(),
                }),
                artifact_v3_enabled: false,
                feat134_streaming_enabled: false,
                feat136_command_tool_items_enabled: false,
                feat137_command_approval_enabled: false,
                feat128_s10_profile: false,
                minimax_provider_enabled: false,
                image_generation_enabled: false,
                minimax_api_key_file: None,
                chat_models_enabled: false,
                kimi_api_key_file: None,
                kimi_k31_execution_paused: false,
                kimi_k31_allow_managed_predecessor: false,
            };
            let supervisor = SidecarSupervisor {
                market_provider_only: false,
                market_authority: None,
                scheduled_candidate: None,
                config: Some(config),
                demo_fast: false,
                skill_roots: None,
                client: reqwest::Client::builder().no_proxy().build().unwrap(),
                inner: Mutex::new(SupervisorState {
                    state: SidecarState::Stopped,
                    child: None,
                    child_identity: None,
                    instance_nonce: None,
                    capture: None,
                    cleanup_unknown: false,
                    last_stopped_nonce: None,
                    market_control: None,
                    market_hello: false,
                }),
            };
            assert_eq!(supervisor.start().await, Err(ChatError::SidecarUnavailable));
            assert_eq!(supervisor.status().await, SidecarState::Failed);
        }
        let entries = fs::read_dir(root.join("host"))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(entries.len(), 2);
        for entry in entries {
            let directory = entry.path();
            let evidence_bytes = fs::read(directory.join("process.json")).unwrap();
            let evidence: ProcessEvidence = serde_json::from_slice(&evidence_bytes).unwrap();
            assert_eq!(evidence.run_id, RUN_ID);
            assert!(NONCES.contains(&evidence.instance_nonce.as_str()));
            assert_eq!(
                directory.file_name().unwrap(),
                evidence.instance_nonce.as_str()
            );
            assert_eq!(evidence.state, "exited_during_startup");
            assert_eq!(evidence.exit_code, Some(7));
            assert!(evidence.pid.is_some());
            assert!(evidence.stdout_bytes > 0 && evidence.stderr_bytes > 0);
            let evidence_text = String::from_utf8(evidence_bytes).unwrap();
            assert!(!evidence_text.contains(root.to_str().unwrap()));
            assert!(!evidence_text.contains("host_started"));
            assert!(!evidence_text.contains("host_failed"));
            for name in ["process.json", "stdout.log", "stderr.log"] {
                assert_eq!(
                    fs::symlink_metadata(directory.join(name)).unwrap().mode() & 0o777,
                    0o600
                );
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn fixed_host_child_profile_integration() {
        if std::env::var("YIJIE_RUN_FEAT126_S10P1_DESKTOP_INTEGRATION").as_deref() != Ok("1") {
            return;
        }
        const RUN_ID: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693f80";
        const NONCE: &str = "12600000-0000-4000-8000-000000000001";
        let host_binary = PathBuf::from(
            std::env::var("YIJIE_FEAT126_INTEGRATION_HOST_BINARY").expect("Host binary path"),
        );
        let codex_binary = PathBuf::from(
            std::env::var("YIJIE_CODEX_INTEGRATION_BINARY").expect("Runtime binary path"),
        );
        let codex_manifest = PathBuf::from(
            std::env::var("YIJIE_CODEX_INTEGRATION_MANIFEST").expect("Runtime manifest path"),
        );
        let root = private_test_directory("fixed-host");
        let host_home = create_private_directory(&root.join("host-home")).unwrap();
        let codex_home = create_private_directory(&root.join("codex-home")).unwrap();
        let config = SidecarConfig {
            binary: validate_executable(&host_binary).unwrap(),
            host_home,
            port: 18081,
            codex_binary: Some(validate_executable(&codex_binary).unwrap()),
            codex_manifest: Some(optional_absolute_regular_file_value(&codex_manifest).unwrap()),
            codex_home: Some(codex_home),
            test_profile: Some(FEAT126TestProfile {
                run_id: RUN_ID.to_owned(),
                fake_responses_base_url: FEAT126_FAKE_RESPONSES_BASE_URL.to_owned(),
                run_root: root.clone(),
                instance_nonce: NONCE.to_owned(),
            }),
            artifact_v3_enabled: false,
            feat134_streaming_enabled: false,
            feat136_command_tool_items_enabled: false,
            feat137_command_approval_enabled: false,
            feat128_s10_profile: false,
            minimax_provider_enabled: false,
            image_generation_enabled: false,
            minimax_api_key_file: None,
            chat_models_enabled: false,
            kimi_api_key_file: None,
            kimi_k31_execution_paused: false,
            kimi_k31_allow_managed_predecessor: false,
        };
        let supervisor = SidecarSupervisor {
            market_provider_only: false,
            market_authority: None,
            scheduled_candidate: None,
            config: Some(config),
            demo_fast: false,
            skill_roots: None,
            client: reqwest::Client::builder()
                .no_proxy()
                .connect_timeout(Duration::from_millis(250))
                .timeout(Duration::from_millis(500))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
            inner: Mutex::new(SupervisorState {
                state: SidecarState::Stopped,
                child: None,
                child_identity: None,
                instance_nonce: None,
                capture: None,
                cleanup_unknown: false,
                last_stopped_nonce: None,
                market_control: None,
                market_hello: false,
            }),
        };
        assert_eq!(
            supervisor.start().await.unwrap(),
            SidecarState::RuntimeReady
        );
        let connection = supervisor.connection().await.unwrap();
        assert_eq!(connection.port, 18081);
        assert_eq!(supervisor.stop().await.unwrap(), SidecarState::Stopped);
        let entries = fs::read_dir(root.join("host"))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(entries.len(), 1);
        let directory = entries[0].path();
        let evidence_bytes = fs::read(directory.join("process.json")).unwrap();
        let evidence: ProcessEvidence = serde_json::from_slice(&evidence_bytes).unwrap();
        assert_eq!(evidence.run_id, RUN_ID);
        assert_eq!(evidence.state, "stopped");
        assert!(evidence.pid.is_some() && evidence.ended_at_unix_ms.is_some());
        let evidence_text = String::from_utf8(evidence_bytes).unwrap();
        assert!(!evidence_text.contains(root.to_str().unwrap()));
        for name in ["stdout.log", "stderr.log"] {
            let content = fs::read_to_string(directory.join(name)).unwrap();
            for forbidden in [
                "MINIMAX_API_KEY",
                "synthetic S10P1 input",
                "CODEX_HOME=",
                root.to_str().unwrap(),
                host_binary.to_str().unwrap(),
                codex_binary.to_str().unwrap(),
                codex_manifest.to_str().unwrap(),
            ] {
                assert!(!content.contains(forbidden), "log contained {forbidden}");
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(feature = "feat128-s10-runtime")]
    #[tokio::test]
    async fn feat128_s10_local_profile_integration() {
        if std::env::var("YIJIE_RUN_FEAT128_S10_DESKTOP_INTEGRATION").as_deref() != Ok("1") {
            return;
        }
        let project = PathBuf::from(
            std::env::var("YIJIE_FEAT128_S10_PROJECT_DIR").expect("test project authority"),
        );
        let supervisor = SidecarSupervisor::from_environment_for_desktop(false, None)
            .expect("exact sidecar profile");
        assert_eq!(
            supervisor.start().await.expect("start exact Host child"),
            SidecarState::RuntimeReady
        );
        let connection = supervisor
            .connection()
            .await
            .expect("ready Host connection");
        let bridge = crate::chat::host_bridge::HostBridge::from_connection(connection.clone())
            .expect("exact Host bridge");
        let trace = crate::chat::host_bridge::HostTrace {
            trace_id: Some(feat128_test_uuid(1)),
            request_id: Some(feat128_test_uuid(2)),
            tenant_id: Some(feat128_test_uuid(3)),
            user_id: Some(feat128_test_uuid(4)),
        };
        let session = bridge
            .start_session(feat128_test_uuid(5), &project, &trace)
            .await
            .expect("start strict-local session");
        let turn_id = bridge
            .start_turn(
                session.agent_session_id,
                "emit strict-local structured artifacts",
                &trace,
            )
            .await
            .expect("start strict-local turn");
        let token = fs::read_to_string(&connection.token_path).expect("owner-only Host token");
        let token = token.trim();
        assert!(!token.is_empty());
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("loopback event client");
        let mut response = client
            .get(format!(
                "http://127.0.0.1:{}/v3/agent-sessions/{}/events?event_schema_version=3",
                connection.port, session.agent_session_id
            ))
            .bearer_auth(token)
            .send()
            .await
            .expect("subscribe v3 events");
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get("X-Yijie-Event-Schema-Version")
                .and_then(|value| value.to_str().ok()),
            Some("3")
        );
        let mut buffer = Vec::new();
        let mut started = 0usize;
        let mut progress = 0usize;
        let mut completed = Vec::new();
        let mut turn_terminal = false;
        let turn_id_text = turn_id.to_string();
        while completed.len() < 4 || !turn_terminal {
            let chunk = tokio::time::timeout(Duration::from_secs(30), response.chunk())
                .await
                .expect("v3 event timeout")
                .expect("v3 event stream")
                .expect("v3 event stream ended early");
            buffer.extend_from_slice(&chunk);
            while let Some(frame_end) = buffer.windows(2).position(|pair| pair == b"\n\n") {
                let frame = buffer.drain(..frame_end + 2).collect::<Vec<_>>();
                let Some(data) = frame
                    .split(|byte| *byte == b'\n')
                    .find_map(|line| line.strip_prefix(b"data: "))
                else {
                    continue;
                };
                let event: serde_json::Value =
                    serde_json::from_slice(data).expect("closed v3 event JSON");
                if event.get("turn_id").and_then(serde_json::Value::as_str)
                    != Some(turn_id_text.as_str())
                {
                    continue;
                }
                match event
                    .get("event_type")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                {
                    "item.artifact.started" => started += 1,
                    "item.artifact.progress" => progress += 1,
                    "item.artifact.completed" => {
                        completed.push(feat128_manifest_from_event(
                            &event,
                            session.agent_session_id,
                            turn_id,
                        ));
                    }
                    "turn.completed" => turn_terminal = true,
                    _ => {}
                }
            }
        }
        drop(response);
        assert_eq!((started, progress, completed.len()), (4, 4, 4));
        let mut kinds = Vec::new();
        for manifest in &completed {
            let _downloaded = bridge
                .download_artifact(manifest)
                .await
                .expect("download exact Artifact resource");
            let commit = crate::chat::artifact::ArtifactCommit {
                artifact_id: manifest.artifact_id,
                ack_id: feat128_test_uuid(10 + kinds.len()),
                local_committed_at: 1,
                expires_at: 2,
            };
            bridge
                .acknowledge_artifact(manifest, &commit, "2026-08-22T00:00:00Z")
                .await
                .expect("acknowledge exact Artifact resource");
            kinds.push(manifest.kind.as_str());
        }
        kinds.sort_unstable();
        assert_eq!(kinds, ["file", "image", "report", "video"]);
        assert_eq!(
            supervisor.stop().await.expect("stop exact Host child"),
            SidecarState::Stopped
        );
    }

    #[cfg(feature = "feat128-s10-runtime")]
    fn feat128_manifest_from_event(
        event: &serde_json::Value,
        session_id: uuid::Uuid,
        turn_id: uuid::Uuid,
    ) -> crate::chat::artifact::ArtifactManifest {
        let payload = event.get("payload").expect("Artifact payload");
        let text = |name: &str| {
            payload
                .get(name)
                .and_then(serde_json::Value::as_str)
                .expect("Artifact payload text")
        };
        let kind = match text("kind") {
            "image" => crate::chat::artifact::ArtifactKind::Image,
            "video" => crate::chat::artifact::ArtifactKind::Video,
            "file" => crate::chat::artifact::ArtifactKind::File,
            "report" => crate::chat::artifact::ArtifactKind::Report,
            _ => panic!("unsupported Artifact kind"),
        };
        let manifest = crate::chat::artifact::ArtifactManifest {
            artifact_id: uuid::Uuid::parse_str(text("artifact_id")).expect("Artifact ID"),
            agent_session_id: session_id,
            local_session_id: session_id,
            local_turn_id: turn_id,
            kind,
            provenance: crate::chat::artifact::ArtifactProvenance::Synthetic,
            ordinal: payload
                .get("ordinal")
                .and_then(serde_json::Value::as_u64)
                .and_then(|value| usize::try_from(value).ok())
                .expect("Artifact ordinal"),
            display_name: payload
                .get("display_name")
                .and_then(serde_json::Value::as_str)
                .map(ToOwned::to_owned),
            media_type: text("media_type").to_owned(),
            size_bytes: payload
                .get("size_bytes")
                .and_then(serde_json::Value::as_u64)
                .and_then(|value| usize::try_from(value).ok())
                .expect("Artifact size"),
            sha256: text("sha256").to_owned(),
            content_href: text("content_href").to_owned(),
            poster_href: payload
                .get("poster_href")
                .and_then(serde_json::Value::as_str)
                .map(ToOwned::to_owned),
        };
        manifest.validate().expect("valid completed manifest");
        manifest
    }

    #[cfg(feature = "feat128-s10-runtime")]
    fn feat128_test_uuid(suffix: usize) -> uuid::Uuid {
        uuid::Uuid::parse_str(&format!("12800000-0000-4000-8000-{suffix:012}"))
            .expect("canonical synthetic UUIDv4")
    }

    #[test]
    fn stale_child_evidence_is_reconciled_without_killing_unknown_processes() {
        const RUN_ID: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693f80";
        let root = private_test_directory("stale");
        let host = create_private_directory(&root.join("host")).unwrap();
        let instance =
            create_private_directory(&host.join("019fbd88-cbc3-7bf1-934d-7b05cd693f81")).unwrap();
        let path = instance.join("process.json");
        let evidence = ProcessEvidence {
            schema_version: 1,
            run_id: RUN_ID.to_owned(),
            role: "agent_host_child".to_owned(),
            pid: Some(2_000_000_000),
            ppid: std::process::id(),
            binary_sha256: "0".repeat(64),
            instance_nonce: "019fbd88-cbc3-7bf1-934d-7b05cd693f81".to_owned(),
            started_at_unix_ms: 1,
            ended_at_unix_ms: None,
            state: "ready".to_owned(),
            exit_code: None,
            stdout_bytes: 0,
            stderr_bytes: 0,
            stdout_truncated: false,
            stderr_truncated: false,
            log_limit_bytes: MAX_CHILD_LOG_BYTES,
        };
        write_process_evidence(&path, &evidence).unwrap();
        recover_stale_process_evidence(&root, RUN_ID).unwrap();
        let updated: ProcessEvidence = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(updated.state, "stale_after_restart");
        assert!(updated.ended_at_unix_ms.is_some());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn arbitrary_or_group_writable_executables_are_rejected() {
        assert_eq!(
            validate_executable(Path::new("relative-host")),
            Err(ChatError::InvalidConfiguration)
        );
        let path = std::env::temp_dir().join(format!("yijie-sidecar-{}", uuid::Uuid::now_v7()));
        fs::write(&path, b"fixture").unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o722)).unwrap();
        assert_eq!(
            validate_executable(&path),
            Err(ChatError::InvalidConfiguration)
        );
        fs::remove_file(path).unwrap();
    }

    fn private_test_directory(label: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("yijie-s10p1-{label}-{}", uuid::Uuid::now_v7()));
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    fn optional_absolute_regular_file_value(path: &Path) -> Result<PathBuf, ChatError> {
        if !path.is_absolute() {
            return Err(ChatError::InvalidConfiguration);
        }
        let metadata = fs::symlink_metadata(path).map_err(|_| ChatError::InvalidConfiguration)?;
        if metadata.file_type().is_symlink()
            || !metadata.is_file()
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.mode() & 0o022 != 0
        {
            return Err(ChatError::InvalidConfiguration);
        }
        fs::canonicalize(path).map_err(|_| ChatError::InvalidConfiguration)
    }

    async fn one_response(status: &str, nonce: &str, body: &str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let response = format!(
			"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nX-Yijie-Host-Instance-Nonce: {nonce}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
			body.len()
		);
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request).await;
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        port
    }

    fn probe(port: u16) -> (SidecarConfig, SidecarSupervisor) {
        let config = SidecarConfig {
            binary: PathBuf::from("/synthetic/host"),
            host_home: PathBuf::from("/synthetic/home"),
            port,
            codex_binary: None,
            codex_manifest: None,
            codex_home: None,
            test_profile: None,
            artifact_v3_enabled: false,
            feat134_streaming_enabled: false,
            feat136_command_tool_items_enabled: false,
            feat137_command_approval_enabled: false,
            feat128_s10_profile: false,
            minimax_provider_enabled: false,
            image_generation_enabled: false,
            minimax_api_key_file: None,
            chat_models_enabled: false,
            kimi_api_key_file: None,
            kimi_k31_execution_paused: false,
            kimi_k31_allow_managed_predecessor: false,
        };
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let supervisor = SidecarSupervisor {
            market_provider_only: false,
            market_authority: None,
            scheduled_candidate: None,
            config: None,
            demo_fast: false,
            skill_roots: None,
            client,
            inner: Mutex::new(SupervisorState {
                state: SidecarState::Stopped,
                child: None,
                child_identity: None,
                instance_nonce: None,
                capture: None,
                cleanup_unknown: false,
                last_stopped_nonce: None,
                market_control: None,
                market_hello: false,
            }),
        };
        (config, supervisor)
    }

    // Ordinary loopback readiness transitions only. These tests do not spawn,
    // modify or replace any executable and close their listener normally.
    async fn market_startup_probe(
        ready_after: Option<usize>,
    ) -> (
        u16,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
        tokio::sync::oneshot::Sender<()>,
        JoinHandle<()>,
    ) {
        const NONCE: &str = "15700000-0000-4000-8000-000000000001";
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let polls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = polls.clone();
        let (stop, mut stopped) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            loop {
                let incoming = tokio::select! {
                    _ = &mut stopped => break,
                    incoming = listener.accept() => incoming,
                };
                let (mut stream, _) = incoming.unwrap();
                let mut request = [0_u8; 1024];
                let bytes = stream.read(&mut request).await.unwrap();
                let (status, body) = if request[..bytes].starts_with(b"GET /readyz ") {
                    let attempt = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    if ready_after.is_some_and(|target| attempt >= target) {
                        ("200 OK", r#"{"status":"ready","runtime_state":"ready"}"#)
                    } else {
                        (
                            "503 Service Unavailable",
                            r#"{"status":"not_ready","runtime_state":"starting"}"#,
                        )
                    }
                } else {
                    assert!(request[..bytes].starts_with(b"GET /healthz "));
                    ("200 OK", r#"{"service":"yijie-agent-host","status":"ok"}"#)
                };
                let response = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nX-Yijie-Host-Instance-Nonce: {NONCE}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                stream.write_all(response.as_bytes()).await.unwrap();
                stream.shutdown().await.unwrap();
            }
        });
        (port, polls, stop, server)
    }

    fn market_probe_authority() -> super::super::authorization::ChatAuthorizationManager {
        let scope = super::super::database::ChatScope::new(
            "15700000-0000-4000-8000-000000000002".into(),
            "15700000-0000-4000-8000-000000000003".into(),
        )
        .unwrap();
        super::super::authorization::ChatAuthorizationManager::new(&scope).unwrap()
    }

    #[tokio::test]
    async fn native_market_startup_full_model_waits_beyond_control_hello() {
        let (port, polls, stop, server) = market_startup_probe(Some(3)).await;
        let (mut config, mut supervisor) = probe(port);
        config.minimax_provider_enabled = true;
        config.chat_models_enabled = true;
        supervisor.config = Some(config.clone());
        supervisor.market_authority = Some(market_probe_authority());
        let mut state = supervisor.inner.lock().await;
        state.state = SidecarState::HostLive;
        state.market_hello = true; // The preceding, separate hello already passed.
        let result = supervisor
            .wait_for_startup(&config, &mut state, "15700000-0000-4000-8000-000000000001")
            .await;
        stop.send(()).unwrap();
        server.await.unwrap();
        assert_eq!(result, Ok(SidecarState::RuntimeReady));
        assert_eq!(polls.load(std::sync::atomic::Ordering::SeqCst), 3);
        assert!(state.child.is_none()); // This verifies probes, not a surrogate process.
    }

    #[tokio::test]
    async fn native_market_startup_provider_only_returns_without_model_probe() {
        let (port, polls, stop, server) = market_startup_probe(None).await;
        let (config, mut supervisor) = probe(port);
        supervisor.config = Some(config.clone());
        supervisor.market_authority = Some(market_probe_authority());
        supervisor.market_provider_only = true;
        let mut state = supervisor.inner.lock().await;
        state.state = SidecarState::HostLive;
        state.market_hello = true;
        let result = supervisor
            .wait_for_startup(&config, &mut state, "15700000-0000-4000-8000-000000000001")
            .await;
        stop.send(()).unwrap();
        server.await.unwrap();
        assert_eq!(result, Ok(SidecarState::HostLive));
        assert_eq!(polls.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn native_market_startup_provider_only_flag_without_authority_is_not_ready() {
        let (port, polls, stop, server) = market_startup_probe(Some(2)).await;
        let (config, mut supervisor) = probe(port);
        supervisor.config = Some(config.clone());
        supervisor.market_provider_only = true;
        let mut state = supervisor.inner.lock().await;
        state.state = SidecarState::HostLive;
        state.market_hello = true;
        let result = supervisor
            .wait_for_startup(&config, &mut state, "15700000-0000-4000-8000-000000000001")
            .await;
        stop.send(()).unwrap();
        server.await.unwrap();
        assert_eq!(result, Ok(SidecarState::RuntimeReady));
        assert_eq!(polls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn readiness_is_bound_to_spawn_nonce_and_separate_from_liveness() {
        const EXPECTED: &str = "019fbd88-cbc3-7bf1-934d-7b05cd693f80";
        let port = one_response(
            "200 OK",
            "019fbd88-cbc3-7bf1-934d-7b05cd693f81",
            r#"{"service":"yijie-agent-host","status":"ok"}"#,
        )
        .await;
        let (config, supervisor) = probe(port);
        assert!(!supervisor.liveness(&config, EXPECTED).await);

        let port = one_response(
            "200 OK",
            EXPECTED,
            r#"{"service":"yijie-agent-host","status":"ok"}"#,
        )
        .await;
        let (config, supervisor) = probe(port);
        assert!(supervisor.liveness(&config, EXPECTED).await);

        let port = one_response(
            "503 Service Unavailable",
            EXPECTED,
            r#"{"status":"not_ready","runtime_state":"starting"}"#,
        )
        .await;
        let (config, supervisor) = probe(port);
        assert!(!supervisor.runtime_ready(&config, EXPECTED).await);

        let port = one_response(
            "200 OK",
            EXPECTED,
            r#"{"status":"ready","runtime_state":"ready"}"#,
        )
        .await;
        let (config, supervisor) = probe(port);
        assert!(supervisor.runtime_ready(&config, EXPECTED).await);
    }
}

#[cfg(all(test, target_os = "macos", feature = "kimi-k31-pro-candidate"))]
#[path = "personal_product_probe.rs"]
mod personal_product_probe;
