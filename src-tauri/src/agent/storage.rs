use crate::config::AgentConfig;
use crate::error::AppError;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const KEYRING_SERVICE: &str = "com.happyhackingtools.app";
const KEYRING_ACCOUNT: &str = "llm_api_key";
const SETTINGS_FILENAME: &str = "agent-settings.json";
const LEGACY_ENCRYPTED_SECRET_FILENAME: &str = "agent-secret.enc";
const LEGACY_ENCRYPTION_KEY_FILENAME: &str = "agent-secret.key";

static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);
static INSTANCE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn generate_instance_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = INSTANCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{}-{}", std::process::id(), nanos, seq)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentSettingsStatus {
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
    pub api_key_hint: Option<String>,
    pub storage_backend: String,
}

#[derive(Clone)]
pub struct RuntimeAgentCredentials {
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
}

impl fmt::Debug for RuntimeAgentCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RuntimeAgentCredentials")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum StoredKeyBackend {
    #[default]
    None,
    OsKeyring,
    SessionMemory,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedSettings {
    base_url: String,
    model: String,
    #[serde(default)]
    api_key_backend: StoredKeyBackend,
    #[serde(default)]
    session_id: Option<String>,
}

#[derive(Debug, Default)]
struct SessionSecretState {
    session_api_key: Option<String>,
    session_base_url: Option<String>,
}

#[derive(Debug, Clone)]
pub enum KeyringOpError {
    Unavailable(String),
    Failure(String),
}

impl fmt::Display for KeyringOpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyringOpError::Unavailable(msg) | KeyringOpError::Failure(msg) => {
                write!(f, "{}", msg)
            }
        }
    }
}

pub trait KeyringBackend: Send + Sync {
    fn get_secret(&self) -> Result<Option<String>, KeyringOpError>;
    fn set_secret(&self, secret: &str) -> Result<(), KeyringOpError>;
    fn delete_secret(&self) -> Result<(), KeyringOpError>;
}

struct OsKeyringBackend;

impl OsKeyringBackend {
    fn entry() -> Result<keyring::Entry, KeyringOpError> {
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
            .map_err(|err| KeyringOpError::Unavailable(err.to_string()))
    }

    fn map_err(err: keyring::Error) -> KeyringOpError {
        match err {
            keyring::Error::NoStorageAccess(inner) | keyring::Error::PlatformFailure(inner) => {
                KeyringOpError::Unavailable(inner.to_string())
            }
            other => KeyringOpError::Failure(other.to_string()),
        }
    }
}

impl KeyringBackend for OsKeyringBackend {
    fn get_secret(&self) -> Result<Option<String>, KeyringOpError> {
        let entry = Self::entry()?;
        match entry.get_password() {
            Ok(secret) if !secret.trim().is_empty() => Ok(Some(secret)),
            Ok(_) | Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(Self::map_err(err)),
        }
    }

    fn set_secret(&self, secret: &str) -> Result<(), KeyringOpError> {
        let entry = Self::entry()?;
        entry.set_password(secret).map_err(Self::map_err)
    }

    fn delete_secret(&self) -> Result<(), KeyringOpError> {
        let entry = Self::entry()?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(Self::map_err(err)),
        }
    }
}

pub struct AgentSettingsStore {
    config_dir: PathBuf,
    defaults: AgentConfig,
    keyring: Box<dyn KeyringBackend>,
    instance_id: String,
    state: Mutex<SessionSecretState>,
}

impl AgentSettingsStore {
    pub fn default_store(defaults: AgentConfig) -> Result<Self, AppError> {
        let project_dirs = ProjectDirs::from("com", "happyhackingtools", "HappyHackingTools")
            .ok_or_else(|| {
                AppError::Config("設定保存ディレクトリの解決に失敗しました。".to_string())
            })?;

        Ok(Self {
            config_dir: project_dirs.config_dir().to_path_buf(),
            defaults,
            keyring: Box::new(OsKeyringBackend),
            instance_id: generate_instance_id(),
            state: Mutex::new(SessionSecretState::default()),
        })
    }

    #[cfg(test)]
    pub fn with_backend(
        config_dir: PathBuf,
        defaults: AgentConfig,
        keyring: Box<dyn KeyringBackend>,
    ) -> Self {
        Self {
            config_dir,
            defaults,
            keyring,
            instance_id: generate_instance_id(),
            state: Mutex::new(SessionSecretState::default()),
        }
    }

    fn lock_state(&self) -> Result<std::sync::MutexGuard<'_, SessionSecretState>, AppError> {
        self.state
            .lock()
            .map_err(|_| AppError::Config("AI設定状態のロック取得に失敗しました。".to_string()))
    }

    pub fn get_status(&self) -> Result<AgentSettingsStatus, AppError> {
        let guard = self.lock_state()?;
        let persisted = self.load_persisted_settings()?;
        self.build_status_locked(&persisted, &guard)
    }

    pub fn save_settings(
        &self,
        base_url: &str,
        model: &str,
        api_key: Option<&str>,
    ) -> Result<AgentSettingsStatus, AppError> {
        let validated_url = validate_base_url(base_url)?;
        let validated_model = validate_model(model)?;
        let trimmed_key = api_key.map(str::trim).filter(|key| !key.is_empty());

        let mut guard = self.lock_state()?;
        let previous_settings = self.load_persisted_settings()?;
        let origin_changed = !same_endpoint_origin(&previous_settings.base_url, &validated_url);

        self.ensure_config_dir()?;

        let previous_session_key = guard.session_api_key.clone();
        let previous_session_base_url = guard.session_base_url.clone();
        let previous_keyring_key =
            if previous_settings.api_key_backend == StoredKeyBackend::OsKeyring {
                self.keyring.get_secret().ok().flatten()
            } else {
                None
            };

        let (next_backend, next_session_id) = if let Some(new_key) = trimmed_key {
            match self.keyring.set_secret(new_key) {
                Ok(()) => {
                    guard.session_api_key = None;
                    guard.session_base_url = None;
                    (StoredKeyBackend::OsKeyring, None)
                }
                Err(_) => {
                    if previous_settings.api_key_backend == StoredKeyBackend::OsKeyring {
                        self.keyring.delete_secret().map_err(|err| {
                            AppError::Config(format!(
                                "OS Keyring の既存APIキーを削除できなかったため設定変更を中止しました: {}",
                                err
                            ))
                        })?;
                    }
                    guard.session_api_key = Some(new_key.to_string());
                    guard.session_base_url = Some(validated_url.clone());
                    (
                        StoredKeyBackend::SessionMemory,
                        Some(self.instance_id.clone()),
                    )
                }
            }
        } else if origin_changed {
            if previous_settings.api_key_backend == StoredKeyBackend::OsKeyring {
                self.keyring.delete_secret().map_err(|err| {
                    AppError::Config(format!(
                        "接続先変更に伴う既存APIキーの削除に失敗したため設定変更を中止しました: {}",
                        err
                    ))
                })?;
            }
            guard.session_api_key = None;
            guard.session_base_url = None;
            (StoredKeyBackend::None, None)
        } else {
            (
                previous_settings.api_key_backend,
                previous_settings.session_id.clone(),
            )
        };

        let persisted = PersistedSettings {
            base_url: validated_url,
            model: validated_model,
            api_key_backend: next_backend,
            session_id: next_session_id,
        };
        let serialized = serde_json::to_string_pretty(&persisted).map_err(|err| {
            AppError::Config(format!("設定のシリアライズに失敗しました: {}", err))
        })?;

        if let Err(write_err) =
            write_file_atomic_restrictive(&self.settings_path(), serialized.as_bytes())
        {
            // Roll back secret state to avoid partial persistence
            guard.session_api_key = previous_session_key;
            guard.session_base_url = previous_session_base_url;
            if next_backend == StoredKeyBackend::OsKeyring
                || previous_settings.api_key_backend == StoredKeyBackend::OsKeyring
            {
                if let Some(old_kr) = previous_keyring_key {
                    let _ = self.keyring.set_secret(&old_kr);
                } else {
                    let _ = self.keyring.delete_secret();
                }
            }
            return Err(write_err);
        }

        let _ = self.remove_legacy_secret_files();
        self.build_status_locked(&persisted, &guard)
    }

    pub fn delete_api_key(&self) -> Result<AgentSettingsStatus, AppError> {
        let mut guard = self.lock_state()?;
        let mut persisted = self.load_persisted_settings()?;

        if persisted.api_key_backend == StoredKeyBackend::OsKeyring {
            self.keyring.delete_secret().map_err(|err| {
                AppError::Config(format!(
                    "OS Keyring からのAPIキー削除に失敗しました: {}",
                    err
                ))
            })?;
        }
        guard.session_api_key = None;
        guard.session_base_url = None;
        self.remove_legacy_secret_files()?;

        if self.settings_path().exists() && persisted.api_key_backend != StoredKeyBackend::None {
            persisted.api_key_backend = StoredKeyBackend::None;
            persisted.session_id = None;
            let serialized = serde_json::to_string_pretty(&persisted).map_err(|err| {
                AppError::Config(format!("設定のシリアライズに失敗しました: {}", err))
            })?;
            write_file_atomic_restrictive(&self.settings_path(), serialized.as_bytes())?;
        } else {
            persisted.api_key_backend = StoredKeyBackend::None;
            persisted.session_id = None;
        }

        self.build_status_locked(&persisted, &guard)
    }

    pub fn reset_settings(&self) -> Result<AgentSettingsStatus, AppError> {
        let mut guard = self.lock_state()?;
        let path = self.settings_path();

        match self.load_persisted_settings() {
            Ok(previous) => {
                let previous_session_key = guard.session_api_key.clone();
                let previous_session_base_url = guard.session_base_url.clone();
                let previous_keyring_key =
                    if previous.api_key_backend == StoredKeyBackend::OsKeyring {
                        self.keyring.get_secret().ok().flatten()
                    } else {
                        None
                    };

                if previous.api_key_backend == StoredKeyBackend::OsKeyring {
                    self.keyring.delete_secret().map_err(|err| {
                        AppError::Config(format!(
                            "OS Keyring からのAPIキー削除に失敗したため初期化を中止しました: {}",
                            err
                        ))
                    })?;
                }
                guard.session_api_key = None;
                guard.session_base_url = None;

                let remove_result = (|| -> Result<(), AppError> {
                    self.remove_legacy_secret_files()?;
                    if path.exists() {
                        fs::remove_file(&path)?;
                    }
                    Ok(())
                })();

                if let Err(err) = remove_result {
                    guard.session_api_key = previous_session_key;
                    guard.session_base_url = previous_session_base_url;
                    if let Some(old_kr) = previous_keyring_key {
                        let _ = self.keyring.set_secret(&old_kr);
                    }
                    return Err(err);
                }
            }
            Err(AppError::Config(_)) => {
                // Settings JSON is corrupted: remove the broken file first, then best-effort cleanup
                if path.exists() {
                    fs::remove_file(&path)?;
                }
                self.remove_legacy_secret_files()?;
                let _ = self.keyring.delete_secret();
                guard.session_api_key = None;
                guard.session_base_url = None;
            }
            Err(err) => {
                // Preserve stored secrets on I/O errors reading settings
                return Err(err);
            }
        }

        let defaults = self.default_persisted_settings();
        self.build_status_locked(&defaults, &guard)
    }

    pub fn load_runtime_credentials(&self) -> Result<RuntimeAgentCredentials, AppError> {
        let guard = self.lock_state()?;
        let persisted = self.load_persisted_settings()?;
        let (api_key, _) = self.load_api_key_with_backend_locked(&persisted, &guard)?;
        Ok(RuntimeAgentCredentials {
            base_url: persisted.base_url,
            model: persisted.model,
            api_key,
        })
    }

    fn default_persisted_settings(&self) -> PersistedSettings {
        PersistedSettings {
            base_url: self.defaults.default_base_url.clone(),
            model: self.defaults.default_model.clone(),
            api_key_backend: StoredKeyBackend::None,
            session_id: None,
        }
    }

    fn settings_path(&self) -> PathBuf {
        self.config_dir.join(SETTINGS_FILENAME)
    }

    fn remove_legacy_secret_files(&self) -> Result<(), AppError> {
        for filename in [
            LEGACY_ENCRYPTED_SECRET_FILENAME,
            LEGACY_ENCRYPTION_KEY_FILENAME,
        ] {
            let path = self.config_dir.join(filename);
            if path.exists() {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    fn ensure_config_dir(&self) -> Result<(), AppError> {
        create_or_tighten_dir(&self.config_dir)
    }

    fn load_persisted_settings(&self) -> Result<PersistedSettings, AppError> {
        let path = self.settings_path();
        if !path.exists() {
            return Ok(self.default_persisted_settings());
        }

        let content = fs::read_to_string(&path)?;
        let parsed: PersistedSettings = serde_json::from_str(&content).map_err(|err| {
            AppError::Config(format!("保存済みAI設定の読み込みに失敗しました: {}", err))
        })?;

        Ok(PersistedSettings {
            base_url: if parsed.base_url.trim().is_empty() {
                self.defaults.default_base_url.clone()
            } else {
                parsed.base_url
            },
            model: if parsed.model.trim().is_empty() {
                self.defaults.default_model.clone()
            } else {
                parsed.model
            },
            api_key_backend: parsed.api_key_backend,
            session_id: parsed.session_id,
        })
    }

    fn load_api_key_with_backend_locked(
        &self,
        persisted: &PersistedSettings,
        guard: &SessionSecretState,
    ) -> Result<(Option<String>, String), AppError> {
        match persisted.api_key_backend {
            StoredKeyBackend::OsKeyring => match self.keyring.get_secret() {
                Ok(Some(secret)) => Ok((Some(secret), "os-keyring".to_string())),
                Ok(None) => Ok((None, "none".to_string())),
                Err(err) => Err(AppError::Config(format!(
                    "OS Keyring からのAPIキー読み込みに失敗しました: {}",
                    err
                ))),
            },
            StoredKeyBackend::SessionMemory => {
                let same_instance =
                    persisted.session_id.as_deref() == Some(self.instance_id.as_str());
                let same_origin = guard
                    .session_base_url
                    .as_deref()
                    .map(|saved_url| same_endpoint_origin(saved_url, &persisted.base_url))
                    .unwrap_or(false);
                if !same_instance || !same_origin {
                    return Ok((None, "none".to_string()));
                }
                match guard
                    .session_api_key
                    .as_deref()
                    .filter(|key| !key.trim().is_empty())
                {
                    Some(secret) => Ok((Some(secret.to_string()), "session-memory".to_string())),
                    None => Ok((None, "none".to_string())),
                }
            }
            StoredKeyBackend::None => Ok((None, "none".to_string())),
        }
    }

    fn build_status_locked(
        &self,
        persisted: &PersistedSettings,
        guard: &SessionSecretState,
    ) -> Result<AgentSettingsStatus, AppError> {
        let (api_key, backend) = self.load_api_key_with_backend_locked(persisted, guard)?;
        Ok(AgentSettingsStatus {
            base_url: persisted.base_url.clone(),
            model: persisted.model.clone(),
            has_api_key: api_key.is_some(),
            api_key_hint: api_key.as_deref().map(mask_api_key),
            storage_backend: backend,
        })
    }
}

pub fn validate_base_url(input: &str) -> Result<String, AppError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(AppError::Agent(
            "Provider Endpoint (Base URL) を入力してください。".to_string(),
        ));
    }

    let parsed = reqwest::Url::parse(trimmed).map_err(|_| {
        AppError::Agent(
            "Provider Endpoint は有効な http:// または https:// URL を入力してください。"
                .to_string(),
        )
    })?;

    let host = parsed.host_str().ok_or_else(|| {
        AppError::Agent("Provider Endpoint にホスト名が含まれていません。".to_string())
    })?;

    match parsed.scheme() {
        "https" => {}
        "http" if is_loopback_host(host) => {}
        "http" => {
            return Err(AppError::Agent(
                "リモート接続先には https:// を使用してください（http:// は localhost / 127.0.0.1 / ::1 のみ許可されます）。"
                    .to_string(),
            ));
        }
        _ => {
            return Err(AppError::Agent(
                "Provider Endpoint は http:// または https:// のみ対応しています。".to_string(),
            ));
        }
    }

    if parsed.query().is_none() && parsed.fragment().is_none() {
        Ok(trimmed.trim_end_matches('/').to_string())
    } else {
        Ok(trimmed.to_string())
    }
}

pub fn is_loopback_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1" | "[::1]"
    )
}

fn same_endpoint_origin(left: &str, right: &str) -> bool {
    let (Ok(l), Ok(r)) = (reqwest::Url::parse(left), reqwest::Url::parse(right)) else {
        return false;
    };
    l.scheme() == r.scheme()
        && l.host_str().map(|h| h.to_ascii_lowercase())
            == r.host_str().map(|h| h.to_ascii_lowercase())
        && l.port_or_known_default() == r.port_or_known_default()
}

pub fn validate_model(input: &str) -> Result<String, AppError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(AppError::Agent("モデル名を入力してください。".to_string()));
    }
    Ok(trimmed.to_string())
}

pub fn mask_api_key(key: &str) -> String {
    let trimmed = key.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() < 10 {
        return "****".to_string();
    }
    let prefix: String = chars[..3].iter().collect();
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    format!("{}...{}", prefix, suffix)
}

fn create_or_tighten_dir(path: &Path) -> Result<(), AppError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        if !path.exists() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(path)?;
        }
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    {
        if !path.exists() {
            fs::create_dir_all(path)?;
        }
    }
    Ok(())
}

fn write_file_atomic_restrictive(path: &Path, content: &[u8]) -> Result<(), AppError> {
    let parent = path.parent().ok_or_else(|| {
        AppError::Config("設定ファイルの親ディレクトリを解決できませんでした。".to_string())
    })?;
    let seq = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.tmp.{}.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("settings"),
        std::process::id(),
        seq
    );
    let tmp_path = parent.join(tmp_name);

    let mut open_options = OpenOptions::new();
    open_options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open_options.mode(0o600);
    }

    let write_result = (|| -> Result<(), AppError> {
        let mut file = open_options.open(&tmp_path)?;
        file.write_all(content)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(AppError::Io(err));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[derive(Default)]
    struct MockKeyringState {
        secret: Option<String>,
        fail_get: bool,
        fail_set: bool,
        fail_delete: bool,
    }

    struct MockKeyring {
        inner: Arc<Mutex<MockKeyringState>>,
    }

    impl MockKeyring {
        fn unavailable() -> Self {
            Self {
                inner: Arc::new(Mutex::new(MockKeyringState {
                    secret: None,
                    fail_get: true,
                    fail_set: true,
                    fail_delete: true,
                })),
            }
        }

        fn working() -> (Self, Arc<Mutex<MockKeyringState>>) {
            let state = Arc::new(Mutex::new(MockKeyringState::default()));
            (
                Self {
                    inner: Arc::clone(&state),
                },
                state,
            )
        }
    }

    impl KeyringBackend for MockKeyring {
        fn get_secret(&self) -> Result<Option<String>, KeyringOpError> {
            let state = self.inner.lock().unwrap();
            if state.fail_get {
                return Err(KeyringOpError::Unavailable("mock get failed".to_string()));
            }
            Ok(state.secret.clone())
        }

        fn set_secret(&self, secret: &str) -> Result<(), KeyringOpError> {
            let mut state = self.inner.lock().unwrap();
            if state.fail_set {
                return Err(KeyringOpError::Unavailable("mock set failed".to_string()));
            }
            state.secret = Some(secret.to_string());
            Ok(())
        }

        fn delete_secret(&self) -> Result<(), KeyringOpError> {
            let mut state = self.inner.lock().unwrap();
            if state.fail_delete {
                return Err(KeyringOpError::Failure("mock delete failed".to_string()));
            }
            state.secret = None;
            Ok(())
        }
    }

    fn create_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time went backwards")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "hhtools-agent-test-{}-{}-{}",
            label,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).expect("failed to create temp dir");
        dir
    }

    #[test]
    fn mask_api_key_redacts_secret_content() {
        assert_eq!(mask_api_key("sk-test-1234567890abcd"), "sk-...abcd");
        assert_eq!(mask_api_key("short"), "****");
    }

    #[test]
    fn validate_base_url_accepts_https_and_local_http_and_rejects_remote_http() {
        assert_eq!(
            validate_base_url("https://api.openai.com/v1/").unwrap(),
            "https://api.openai.com/v1"
        );
        assert_eq!(
            validate_base_url(
                "https://example.openai.azure.com/openai/deployments/gpt4?prefix=/foo/"
            )
            .unwrap(),
            "https://example.openai.azure.com/openai/deployments/gpt4?prefix=/foo/"
        );
        assert_eq!(
            validate_base_url("http://localhost:11434/v1").unwrap(),
            "http://localhost:11434/v1"
        );
        assert_eq!(
            validate_base_url("http://127.0.0.1:8000/v1").unwrap(),
            "http://127.0.0.1:8000/v1"
        );
        assert!(validate_base_url("http://api.example.com/v1").is_err());
        assert!(validate_base_url("file:///etc/passwd").is_err());
        assert!(validate_base_url("").is_err());
    }

    #[test]
    fn session_memory_fallback_never_writes_secret_to_disk_and_supports_crud() {
        let dir = create_temp_dir("session-crud");
        let store = AgentSettingsStore::with_backend(
            dir.clone(),
            AgentConfig::default(),
            Box::new(MockKeyring::unavailable()),
        );

        let initial = store.get_status().unwrap();
        assert_eq!(initial.base_url, "https://api.openai.com/v1");
        assert_eq!(initial.model, "gpt-4o-mini");
        assert!(!initial.has_api_key);
        assert_eq!(initial.api_key_hint, None);
        assert_eq!(initial.storage_backend, "none");

        let secret = "sk-live-super-secret-key-9876";
        let saved = store
            .save_settings("http://127.0.0.1:11434/v1/", "llama3.1", Some(secret))
            .unwrap();
        assert_eq!(saved.base_url, "http://127.0.0.1:11434/v1");
        assert_eq!(saved.model, "llama3.1");
        assert!(saved.has_api_key);
        assert_eq!(saved.api_key_hint.as_deref(), Some("sk-...9876"));
        assert_eq!(saved.storage_backend, "session-memory");

        // Ensure raw API key is never written to any file in config_dir
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let content = fs::read_to_string(&path).unwrap();
            assert!(!content.contains(secret));
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            let file_mode = fs::metadata(dir.join(SETTINGS_FILENAME))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(file_mode, 0o600);
        }

        // Updating model without re-entering API key preserves existing session key
        let updated = store
            .save_settings("http://127.0.0.1:11434/v1", "qwen2.5", None)
            .unwrap();
        assert_eq!(updated.model, "qwen2.5");
        assert!(updated.has_api_key);
        assert_eq!(
            store.load_runtime_credentials().unwrap().api_key.as_deref(),
            Some(secret)
        );

        // Debug representation must redact API key
        let debug_text = format!("{:?}", store.load_runtime_credentials().unwrap());
        assert!(!debug_text.contains(secret));
        assert!(debug_text.contains("[REDACTED]"));

        // Deleting API key keeps endpoint/model
        let after_key_delete = store.delete_api_key().unwrap();
        assert!(!after_key_delete.has_api_key);
        assert_eq!(after_key_delete.model, "qwen2.5");
        assert_eq!(after_key_delete.storage_backend, "none");

        // Resetting restores defaults and cleans up settings file
        let after_reset = store.reset_settings().unwrap();
        assert_eq!(after_reset.base_url, "https://api.openai.com/v1");
        assert_eq!(after_reset.model, "gpt-4o-mini");
        assert!(!after_reset.has_api_key);
        assert!(!dir.join(SETTINGS_FILENAME).exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn switching_endpoint_origin_without_new_key_clears_previous_api_key() {
        let dir = create_temp_dir("origin-switch");
        let (mock_kr, kr_state) = MockKeyring::working();
        let store =
            AgentSettingsStore::with_backend(dir.clone(), AgentConfig::default(), Box::new(mock_kr));

        store
            .save_settings(
                "https://api.openai.com/v1",
                "gpt-4o-mini",
                Some("sk-openai-1234567890"),
            )
            .unwrap();
        assert_eq!(store.get_status().unwrap().storage_backend, "os-keyring");

        let switched = store
            .save_settings("https://other-provider.example/v1", "other-model", None)
            .unwrap();
        assert!(!switched.has_api_key);
        assert_eq!(switched.storage_backend, "none");
        assert_eq!(store.load_runtime_credentials().unwrap().api_key, None);
        assert_eq!(kr_state.lock().unwrap().secret, None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_keyring_entry_never_shadows_session_memory_key() {
        let dir = create_temp_dir("no-shadow");
        let (mock_kr, kr_state) = MockKeyring::working();
        // Simulate a stale entry already sitting in OS Keyring from before
        kr_state.lock().unwrap().secret = Some("sk-stale-old-provider-0000".to_string());
        // Keyring set fails so store falls back to session-memory
        kr_state.lock().unwrap().fail_set = true;

        let store =
            AgentSettingsStore::with_backend(dir.clone(), AgentConfig::default(), Box::new(mock_kr));

        let saved = store
            .save_settings(
                "https://new-provider.example/v1",
                "new-model",
                Some("sk-new-session-key-1111"),
            )
            .unwrap();
        assert_eq!(saved.storage_backend, "session-memory");
        assert_eq!(saved.api_key_hint.as_deref(), Some("sk-...1111"));
        assert_eq!(
            store.load_runtime_credentials().unwrap().api_key.as_deref(),
            Some("sk-new-session-key-1111")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keyring_delete_failure_is_propagated_and_does_not_partially_persist_new_endpoint() {
        let dir = create_temp_dir("delete-fail");
        let (mock_kr, kr_state) = MockKeyring::working();
        let store =
            AgentSettingsStore::with_backend(dir.clone(), AgentConfig::default(), Box::new(mock_kr));

        store
            .save_settings(
                "https://api.openai.com/v1",
                "gpt-4o-mini",
                Some("sk-openai-1234567890"),
            )
            .unwrap();

        kr_state.lock().unwrap().fail_delete = true;

        // Switching endpoint without new key must fail and keep previous endpoint
        let switch_err =
            store.save_settings("https://other-provider.example/v1", "other-model", None);
        assert!(switch_err.is_err());
        let status = store.get_status().unwrap();
        assert_eq!(status.base_url, "https://api.openai.com/v1");
        assert!(status.has_api_key);

        // Explicit delete_api_key must also propagate the error
        assert!(store.delete_api_key().is_err());

        // reset_settings must also propagate the error
        assert!(store.reset_settings().is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn existing_config_dir_with_loose_permissions_is_tightened_to_0700() {
        use std::os::unix::fs::PermissionsExt;
        let dir = create_temp_dir("tighten-dir");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();

        let store = AgentSettingsStore::with_backend(
            dir.clone(),
            AgentConfig::default(),
            Box::new(MockKeyring::unavailable()),
        );
        store
            .save_settings("http://localhost:11434/v1", "llama3.1", None)
            .unwrap();

        let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_write_failure_rolls_back_keyring_mutation() {
        let dir = create_temp_dir("rollback");
        let (mock_kr, kr_state) = MockKeyring::working();
        // Make settings_path a directory so fs::rename over it fails
        fs::create_dir_all(dir.join(SETTINGS_FILENAME)).unwrap();

        let store =
            AgentSettingsStore::with_backend(dir.clone(), AgentConfig::default(), Box::new(mock_kr));

        let err = store.save_settings(
            "https://api.openai.com/v1",
            "gpt-4o-mini",
            Some("sk-should-rollback-1234"),
        );
        assert!(err.is_err());
        assert_eq!(kr_state.lock().unwrap().secret, None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_instance_session_memory_never_sends_old_key_to_new_provider() {
        let dir = create_temp_dir("multi-instance");
        let store_a = AgentSettingsStore::with_backend(
            dir.clone(),
            AgentConfig::default(),
            Box::new(MockKeyring::unavailable()),
        );
        let store_b = AgentSettingsStore::with_backend(
            dir.clone(),
            AgentConfig::default(),
            Box::new(MockKeyring::unavailable()),
        );

        store_a
            .save_settings(
                "https://provider-a.example/v1",
                "model-a",
                Some("sk-provider-a-secret-1111"),
            )
            .unwrap();
        assert_eq!(
            store_a.load_runtime_credentials().unwrap().api_key.as_deref(),
            Some("sk-provider-a-secret-1111")
        );

        // Instance B changes endpoint and saves its own session-memory key
        store_b
            .save_settings(
                "https://provider-b.example/v1",
                "model-b",
                Some("sk-provider-b-secret-2222"),
            )
            .unwrap();

        // Instance A sees provider-b on disk, and MUST NOT reuse its stale provider-a memory key
        let creds_a = store_a.load_runtime_credentials().unwrap();
        assert_eq!(creds_a.base_url, "https://provider-b.example/v1");
        assert_eq!(creds_a.api_key, None);
        assert!(!store_a.get_status().unwrap().has_api_key);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reset_settings_recovers_from_corrupted_settings_json() {
        let dir = create_temp_dir("corrupted-json");
        fs::write(dir.join(SETTINGS_FILENAME), "{ invalid json !!!").unwrap();

        let (mock_kr, kr_state) = MockKeyring::working();
        kr_state.lock().unwrap().secret = Some("sk-leftover-key-1234".to_string());
        let store =
            AgentSettingsStore::with_backend(dir.clone(), AgentConfig::default(), Box::new(mock_kr));

        assert!(store.get_status().is_err());

        let reset = store.reset_settings().unwrap();
        assert_eq!(reset.base_url, "https://api.openai.com/v1");
        assert_eq!(reset.model, "gpt-4o-mini");
        assert!(!reset.has_api_key);
        assert!(!dir.join(SETTINGS_FILENAME).exists());
        assert_eq!(kr_state.lock().unwrap().secret, None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reset_settings_preserves_keyring_secret_when_settings_io_fails() {
        let dir = create_temp_dir("reset-io-fail");
        // Make settings_path a directory so reading/removing it fails with I/O error
        fs::create_dir_all(dir.join(SETTINGS_FILENAME)).unwrap();

        let (mock_kr, kr_state) = MockKeyring::working();
        kr_state.lock().unwrap().secret = Some("sk-must-not-vanish-1234".to_string());
        let store =
            AgentSettingsStore::with_backend(dir.clone(), AgentConfig::default(), Box::new(mock_kr));

        assert!(store.reset_settings().is_err());
        assert_eq!(
            kr_state.lock().unwrap().secret.as_deref(),
            Some("sk-must-not-vanish-1234")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn updating_model_in_second_instance_preserves_first_instance_session_memory_key() {
        let dir = create_temp_dir("multi-instance-model-update");
        let store_a = AgentSettingsStore::with_backend(
            dir.clone(),
            AgentConfig::default(),
            Box::new(MockKeyring::unavailable()),
        );
        let store_b = AgentSettingsStore::with_backend(
            dir.clone(),
            AgentConfig::default(),
            Box::new(MockKeyring::unavailable()),
        );

        store_a
            .save_settings(
                "https://provider-a.example/v1",
                "model-1",
                Some("sk-instance-a-key-1234"),
            )
            .unwrap();

        // Instance B updates only model on the same endpoint without supplying a key
        let status_b = store_b
            .save_settings("https://provider-a.example/v1", "model-2", None)
            .unwrap();
        assert_eq!(status_b.model, "model-2");
        assert!(!status_b.has_api_key);
        assert_eq!(store_b.load_runtime_credentials().unwrap().api_key, None);

        // Instance A still retains its valid session-memory key and sees the updated model
        let creds_a = store_a.load_runtime_credentials().unwrap();
        assert_eq!(creds_a.model, "model-2");
        assert_eq!(creds_a.api_key.as_deref(), Some("sk-instance-a-key-1234"));

        let _ = fs::remove_dir_all(&dir);
    }
}
