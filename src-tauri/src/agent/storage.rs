use crate::config::AgentConfig;
use crate::error::AppError;
use directories::ProjectDirs;
use openssl::base64::{decode_block, encode_block};
use openssl::rand::rand_bytes;
use openssl::symm::{decrypt_aead, encrypt_aead, Cipher};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

const KEYRING_SERVICE: &str = "com.happyhackingtools.app";
const KEYRING_ACCOUNT: &str = "llm_api_key";
const SETTINGS_FILENAME: &str = "agent-settings.json";
const ENCRYPTED_SECRET_FILENAME: &str = "agent-secret.enc";
const ENCRYPTION_KEY_FILENAME: &str = "agent-secret.key";
const SECRET_KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;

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
            .field(
                "api_key",
                &self.api_key.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedSettings {
    base_url: String,
    model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EncryptedSecretPayload {
    version: u8,
    nonce_b64: String,
    tag_b64: String,
    ciphertext_b64: String,
}

pub struct AgentSettingsStore {
    config_dir: PathBuf,
    defaults: AgentConfig,
    use_os_keyring: bool,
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
            use_os_keyring: true,
        })
    }

    #[cfg(test)]
    pub fn with_config_dir(
        config_dir: PathBuf,
        defaults: AgentConfig,
        use_os_keyring: bool,
    ) -> Self {
        Self {
            config_dir,
            defaults,
            use_os_keyring,
        }
    }

    pub fn get_status(&self) -> Result<AgentSettingsStatus, AppError> {
        let persisted = self.load_persisted_settings()?;
        let (api_key, backend) = self.load_api_key_with_backend()?;

        Ok(AgentSettingsStatus {
            base_url: persisted.base_url,
            model: persisted.model,
            has_api_key: api_key.is_some(),
            api_key_hint: api_key.as_deref().map(mask_api_key),
            storage_backend: backend,
        })
    }

    pub fn save_settings(
        &self,
        base_url: &str,
        model: &str,
        api_key: Option<&str>,
    ) -> Result<AgentSettingsStatus, AppError> {
        let validated_url = validate_base_url(base_url)?;
        let validated_model = validate_model(model)?;
        let previous_settings = self.load_persisted_settings()?;
        let origin_changed = !same_endpoint_origin(&previous_settings.base_url, &validated_url);

        self.ensure_config_dir()?;
        let persisted = PersistedSettings {
            base_url: validated_url,
            model: validated_model,
        };
        let serialized = serde_json::to_string_pretty(&persisted)
            .map_err(|err| AppError::Config(format!("設定のシリアライズに失敗しました: {}", err)))?;
        fs::write(self.settings_path(), serialized)?;

        let trimmed_key = api_key.map(str::trim).filter(|key| !key.is_empty());
        if let Some(new_key) = trimmed_key {
            self.store_api_key(new_key)?;
        } else if origin_changed {
            self.remove_api_key_from_all_backends()?;
        }

        self.get_status()
    }

    pub fn delete_api_key(&self) -> Result<AgentSettingsStatus, AppError> {
        self.remove_api_key_from_all_backends()?;
        self.get_status()
    }

    pub fn reset_settings(&self) -> Result<AgentSettingsStatus, AppError> {
        self.remove_api_key_from_all_backends()?;
        let key_path = self.encryption_key_path();
        if key_path.exists() {
            fs::remove_file(key_path)?;
        }
        let path = self.settings_path();
        if path.exists() {
            fs::remove_file(path)?;
        }
        self.get_status()
    }

    pub fn load_runtime_credentials(&self) -> Result<RuntimeAgentCredentials, AppError> {
        let persisted = self.load_persisted_settings()?;
        let (api_key, _) = self.load_api_key_with_backend()?;
        Ok(RuntimeAgentCredentials {
            base_url: persisted.base_url,
            model: persisted.model,
            api_key,
        })
    }

    fn settings_path(&self) -> PathBuf {
        self.config_dir.join(SETTINGS_FILENAME)
    }

    fn encrypted_secret_path(&self) -> PathBuf {
        self.config_dir.join(ENCRYPTED_SECRET_FILENAME)
    }

    fn encryption_key_path(&self) -> PathBuf {
        self.config_dir.join(ENCRYPTION_KEY_FILENAME)
    }

    fn ensure_config_dir(&self) -> Result<(), AppError> {
        if !self.config_dir.exists() {
            fs::create_dir_all(&self.config_dir)?;
            set_restrictive_dir_permissions(&self.config_dir)?;
        }
        Ok(())
    }

    fn load_persisted_settings(&self) -> Result<PersistedSettings, AppError> {
        let path = self.settings_path();
        if !path.exists() {
            return Ok(PersistedSettings {
                base_url: self.defaults.default_base_url.clone(),
                model: self.defaults.default_model.clone(),
            });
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
        })
    }

    fn store_api_key(&self, api_key: &str) -> Result<String, AppError> {
        if self.use_os_keyring {
            if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT) {
                if entry.set_password(api_key).is_ok() {
                    let _ = self.remove_encrypted_fallback_file();
                    return Ok("os-keyring".to_string());
                }
            }
        }

        self.store_api_key_encrypted_file(api_key)?;
        Ok("encrypted-file".to_string())
    }

    fn load_api_key_with_backend(&self) -> Result<(Option<String>, String), AppError> {
        if self.use_os_keyring {
            if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT) {
                match entry.get_password() {
                    Ok(secret) if !secret.trim().is_empty() => {
                        return Ok((Some(secret), "os-keyring".to_string()));
                    }
                    Ok(_) | Err(keyring::Error::NoEntry) => {}
                    Err(_) => {}
                }
            }
        }

        if let Some(secret) = self.load_api_key_encrypted_file()? {
            return Ok((Some(secret), "encrypted-file".to_string()));
        }

        Ok((None, "none".to_string()))
    }

    fn remove_api_key_from_all_backends(&self) -> Result<(), AppError> {
        if self.use_os_keyring {
            if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT) {
                let _ = entry.delete_credential();
            }
        }
        self.remove_encrypted_fallback_file()?;
        Ok(())
    }

    fn remove_encrypted_fallback_file(&self) -> Result<(), AppError> {
        let secret_path = self.encrypted_secret_path();
        if secret_path.exists() {
            fs::remove_file(secret_path)?;
        }
        Ok(())
    }

    fn load_or_create_encryption_key(&self) -> Result<[u8; SECRET_KEY_LEN], AppError> {
        self.ensure_config_dir()?;
        let key_path = self.encryption_key_path();
        if key_path.exists() {
            let encoded = fs::read_to_string(&key_path)?;
            let decoded = decode_block(encoded.trim()).map_err(|_| {
                AppError::Config("ローカル暗号鍵の復号に失敗しました。".to_string())
            })?;
            if decoded.len() == SECRET_KEY_LEN {
                let mut key = [0u8; SECRET_KEY_LEN];
                key.copy_from_slice(&decoded);
                return Ok(key);
            }
        }

        let mut key = [0u8; SECRET_KEY_LEN];
        rand_bytes(&mut key)
            .map_err(|_| AppError::Config("暗号鍵の生成に失敗しました。".to_string()))?;
        let encoded = encode_block(&key);
        fs::write(&key_path, encoded)?;
        set_restrictive_file_permissions(&key_path)?;
        Ok(key)
    }

    fn store_api_key_encrypted_file(&self, api_key: &str) -> Result<(), AppError> {
        let key = self.load_or_create_encryption_key()?;
        let payload = encrypt_secret(api_key, &key)?;
        let serialized = serde_json::to_string_pretty(&payload).map_err(|_| {
            AppError::Config("暗号化データの保存形式変換に失敗しました。".to_string())
        })?;
        let secret_path = self.encrypted_secret_path();
        fs::write(&secret_path, serialized)?;
        set_restrictive_file_permissions(&secret_path)?;
        Ok(())
    }

    fn load_api_key_encrypted_file(&self) -> Result<Option<String>, AppError> {
        let secret_path = self.encrypted_secret_path();
        if !secret_path.exists() {
            return Ok(None);
        }

        let key = self.load_or_create_encryption_key()?;
        let content = fs::read_to_string(&secret_path)?;
        let payload: EncryptedSecretPayload = serde_json::from_str(&content).map_err(|_| {
            AppError::Config("暗号化済みAPIキーの読み込みに失敗しました。".to_string())
        })?;
        let decrypted = decrypt_secret(&payload, &key)?;
        if decrypted.trim().is_empty() {
            Ok(None)
        } else {
            Ok(Some(decrypted))
        }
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
        && l.host_str()
            .map(|h| h.to_ascii_lowercase())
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

fn encrypt_secret(
    plaintext: &str,
    key: &[u8; SECRET_KEY_LEN],
) -> Result<EncryptedSecretPayload, AppError> {
    let mut nonce = [0u8; NONCE_LEN];
    rand_bytes(&mut nonce)
        .map_err(|_| AppError::Config("暗号化ナンスの生成に失敗しました。".to_string()))?;
    let mut tag = [0u8; TAG_LEN];

    let ciphertext = encrypt_aead(
        Cipher::aes_256_gcm(),
        key,
        Some(&nonce),
        b"happyhackingtools-agent-api-key-v1",
        plaintext.as_bytes(),
        &mut tag,
    )
    .map_err(|_| AppError::Config("APIキーの暗号化に失敗しました。".to_string()))?;

    Ok(EncryptedSecretPayload {
        version: 1,
        nonce_b64: encode_block(&nonce),
        tag_b64: encode_block(&tag),
        ciphertext_b64: encode_block(&ciphertext),
    })
}

fn decrypt_secret(
    payload: &EncryptedSecretPayload,
    key: &[u8; SECRET_KEY_LEN],
) -> Result<String, AppError> {
    let nonce = decode_block(&payload.nonce_b64)
        .map_err(|_| AppError::Config("暗号化ナンスの復号に失敗しました。".to_string()))?;
    let tag = decode_block(&payload.tag_b64)
        .map_err(|_| AppError::Config("認証タグの復号に失敗しました。".to_string()))?;
    let ciphertext = decode_block(&payload.ciphertext_b64)
        .map_err(|_| AppError::Config("暗号文の復号に失敗しました。".to_string()))?;

    let plaintext = decrypt_aead(
        Cipher::aes_256_gcm(),
        key,
        Some(&nonce),
        b"happyhackingtools-agent-api-key-v1",
        &ciphertext,
        &tag,
    )
    .map_err(|_| AppError::Config("APIキーの復号に失敗しました。".to_string()))?;

    String::from_utf8(plaintext)
        .map_err(|_| AppError::Config("復号したAPIキーが不正なUTF-8です。".to_string()))
}

#[cfg(unix)]
fn set_restrictive_file_permissions(path: &Path) -> Result<(), AppError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_restrictive_file_permissions(_path: &Path) -> Result<(), AppError> {
    Ok(())
}

#[cfg(unix)]
fn set_restrictive_dir_permissions(path: &Path) -> Result<(), AppError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_restrictive_dir_permissions(_path: &Path) -> Result<(), AppError> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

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
            validate_base_url("https://example.openai.azure.com/openai/deployments/gpt4?prefix=/foo/")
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
    fn switching_endpoint_origin_without_new_key_clears_previous_api_key() {
        let dir = create_temp_dir("origin-switch");
        let store = AgentSettingsStore::with_config_dir(dir.clone(), AgentConfig::default(), false);

        store
            .save_settings("https://api.openai.com/v1", "gpt-4o-mini", Some("sk-openai-1234567890"))
            .unwrap();
        assert!(store.get_status().unwrap().has_api_key);

        // Switching to a different provider origin without supplying a new key clears the old key
        let switched = store
            .save_settings("https://other-provider.example/v1", "other-model", None)
            .unwrap();
        assert!(!switched.has_api_key);
        assert_eq!(store.load_runtime_credentials().unwrap().api_key, None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn encrypted_file_fallback_never_stores_plaintext_and_supports_crud() {
        let dir = create_temp_dir("crud");
        let store = AgentSettingsStore::with_config_dir(dir.clone(), AgentConfig::default(), false);

        let initial = store.get_status().unwrap();
        assert_eq!(initial.base_url, "https://api.openai.com/v1");
        assert_eq!(initial.model, "gpt-4o-mini");
        assert!(!initial.has_api_key);
        assert_eq!(initial.api_key_hint, None);

        let secret = "sk-live-super-secret-key-9876";
        let saved = store
            .save_settings("http://127.0.0.1:11434/v1/", "llama3.1", Some(secret))
            .unwrap();
        assert_eq!(saved.base_url, "http://127.0.0.1:11434/v1");
        assert_eq!(saved.model, "llama3.1");
        assert!(saved.has_api_key);
        assert_eq!(saved.api_key_hint.as_deref(), Some("sk-...9876"));
        assert_eq!(saved.storage_backend, "encrypted-file");

        // Ensure raw API key is never present in any file in config_dir
        for entry in fs::read_dir(&dir).unwrap() {
            let content = fs::read_to_string(entry.unwrap().path()).unwrap();
            assert!(!content.contains(secret));
        }

        // Updating model without re-entering API key preserves existing key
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

        // Resetting restores defaults and cleans up local files
        let after_reset = store.reset_settings().unwrap();
        assert_eq!(after_reset.base_url, "https://api.openai.com/v1");
        assert_eq!(after_reset.model, "gpt-4o-mini");
        assert!(!after_reset.has_api_key);
        assert!(!dir.join(ENCRYPTION_KEY_FILENAME).exists());
        assert!(!dir.join(ENCRYPTED_SECRET_FILENAME).exists());
        assert!(!dir.join(SETTINGS_FILENAME).exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
