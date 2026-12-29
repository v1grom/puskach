//! Configuration management for `pusk.toml`.
//!
//! This module handles loading, saving, merging, and validating the
//! `pusk.toml` configuration file. Key features:
//!
//! - **Environment variable expansion**: `%VAR%` tokens in path values are
//!   expanded via [`std::env::var`] at load time.
//! - **Path validation**: [`validate_path_segment`] rejects path traversal
//!   patterns (`..`, `/`, `\`) in app names and versions.
//! - **Atomic merges**: uses `toml_edit` to add or update
//!   app entries without destroying existing comments or formatting.
//! - **Path builders**: [`Config::smb_version_dir`] and [`Config::cache_version_dir`]
//!   construct the canonical directory layout for each version.
//!
//! # Configuration format
//!
//! ```toml
//! [general]
//! smb_root = "\\\\server\\share\\App"
//! cache_root = "%LOCALAPPDATA%\\pusk\\cache"
//! check_interval_seconds = 300
//! prefetch_enabled = true
//! cache_enabled = true
//! max_cached_versions = 3
//! log_level = "info"
//! wait_for_start = false
//! startup_timeout_seconds = 60
//! prefetch_on_launch = false
//!
//! [apps.myapp]
//! exe_name = "myapp.exe"
//! current_version = "1.0.0"
//! args = []
//! source_dir = "C:\\builds\\myapp"   # optional, remembered explicit source
//! ```

use crate::cache::CacheManager;
use crate::error::{Result, UpdaterError};
use log::Level;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Top-level configuration for `puskach`
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Config {
    /// General (shared) settings
    pub general: GeneralConfig,
    /// Per-application settings, keyed by app name (e.g. `myapp`, `otherapp`)
    #[serde(default)]
    pub apps: HashMap<String, AppConfig>,
}

/// Global settings shared across all managed applications
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct GeneralConfig {
    /// Корень на SMB (\\server\share\App)
    pub smb_root: String,
    /// Локальный кэш (%LOCALAPPDATA%\...)
    pub cache_root: String,
    /// Интервал проверки обновлений (сек)
    pub check_interval_seconds: u64,
    /// Префетчить новую версию в фоне
    #[serde(default = "default_true")]
    pub prefetch_enabled: bool,
    /// Использовать локальный кэш (true) или всегда запускать с SMB
    #[serde(default = "default_true")]
    pub cache_enabled: bool,
    /// Сколько версий держать в кэше
    #[serde(default = "default_max_cached")]
    pub max_cached_versions: u32,
    /// Уровень лога
    #[serde(default = "default_log_level")]
    pub log_level: String,
    /// Ждать появления окна приложения при запуске
    #[serde(default)]
    pub wait_for_start: bool,
    /// Таймаут ожидания окна запуска, секунды (0 = без ограничения)
    #[serde(default = "default_startup_timeout")]
    pub startup_timeout_seconds: u64,
    /// Копировать отсутствующую в кэше версию при запуске
    #[serde(default)]
    pub prefetch_on_launch: bool,
}

fn default_true() -> bool {
    true
}
fn default_max_cached() -> u32 {
    3
}
fn default_log_level() -> String {
    "info".to_string()
}
fn default_startup_timeout() -> u64 {
    60
}

/// Per-application configuration block (`[apps.X]`)
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct AppConfig {
    /// Имя exe-файла (напр. "myapp.exe")
    pub exe_name: String,
    /// Текущая развёрнутая версия
    pub current_version: String,
    /// Дополнительные аргументы
    #[serde(default)]
    pub args: Vec<String>,
    /// Каталог, явно указанный при init/deploy (запоминается для следующих запусков)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_dir: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            general: GeneralConfig {
                smb_root: String::new(),
                cache_root: "%LOCALAPPDATA%\\pusk\\cache".to_string(),
                check_interval_seconds: 300,
                prefetch_enabled: true,
                cache_enabled: true,
                max_cached_versions: 3,
                log_level: "info".to_string(),
                wait_for_start: false,
                startup_timeout_seconds: 60,
                prefetch_on_launch: false,
            },
            apps: HashMap::new(),
        }
    }
}

impl Config {
    /// Load configuration from a TOML file.
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self> {
        let path = path.as_ref();
        if !path.exists() {
            return Err(UpdaterError::Config(format!(
                "Конфиг не найден: {}\nЗапустите 'pusk init <app>' для создания.",
                path.display()
            )));
        }
        let data = fs::read_to_string(path)?;
        let config: Self = toml::from_str(&data)?;
        config.validate()?;
        Ok(config)
    }

    /// Save configuration to a TOML file (pretty-printed)
    pub fn save<P: AsRef<Path>>(&self, path: P) -> Result<()> {
        let toml = toml::to_string_pretty(self)?;
        fs::write(path.as_ref(), toml)?;
        Ok(())
    }

    /// Validate config values
    fn validate(&self) -> Result<()> {
        if self.general.smb_root.is_empty() {
            return Err(UpdaterError::Config(
                "smb_root must not be empty".into(),
            ));
        }
        if self.general.check_interval_seconds == 0 {
            return Err(UpdaterError::Config(
                "check_interval_seconds must be > 0".into(),
            ));
        }
        self.general
            .log_level
            .parse::<Level>()
            .map_err(|e| UpdaterError::Config(format!("Invalid log level: {e}")))?;
        if self.apps.is_empty() {
            return Err(UpdaterError::Config(
                "At least one [apps.X] section required".into(),
            ));
        }
        Ok(())
    }

    /// Путь к версии приложения на SMB: `smb_root/apps/<app>/<ver>/`
    pub fn smb_version_dir(&self, app: &str, version: &str) -> PathBuf {
        PathBuf::from(&self.general.smb_root)
            .join("apps")
            .join(app)
            .join(version)
    }

    /// Путь к кэшу версии приложения: `cache_root/<app>/<ver>/`
    pub fn cache_version_dir(&self, app: &str, version: &str) -> PathBuf {
        let expanded = expand_env(&self.general.cache_root);
        PathBuf::from(expanded).join(app).join(version)
    }

    /// Путь к кэш-директории приложения (без версии): `cache_root/<app>/`
    pub fn cache_app_dir(&self, app: &str) -> PathBuf {
        let expanded = expand_env(&self.general.cache_root);
        PathBuf::from(expanded).join(app)
    }

    /// Список доступных версий на SMB: читает поддиректории `smb_root/apps/<app>/`
    pub fn list_smb_versions(&self, app: &str) -> Result<Vec<String>> {
        let app_dir = PathBuf::from(&self.general.smb_root)
            .join("apps")
            .join(app);
        let mut versions: Vec<String> = fs::read_dir(&app_dir)?
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        versions.sort_by(|a, b| CacheManager::compare_versions(b, a));
        Ok(versions)
    }

    /// Получить конфиг приложения
    pub fn get_app(&self, name: &str) -> Result<&AppConfig> {
        self.apps
            .get(name)
            .ok_or_else(|| UpdaterError::Config(format!(
                "Application '{}' not found in config",
                name
            )))
    }

    /// Получить текущую версию приложения
    pub fn get_current(&self, app: &str) -> Result<&str> {
        self.apps
            .get(app)
            .map(|a| a.current_version.as_str())
            .ok_or_else(|| UpdaterError::Config(format!(
                "Application '{}' not found in config",
                app
            )))
    }

    /// Установить текущую версию приложения (создаёт запись, если нет)
    pub fn set_current(&mut self, app: &str, version: &str) {
        self.apps
            .entry(app.to_string())
            .or_insert_with(|| AppConfig {
                exe_name: format!("{app}.exe"),
                current_version: String::new(),
                args: Vec::new(),
                source_dir: None,
            })
            .current_version = version.to_string();
    }

}

/// Validate a path segment (app name, version) against path traversal.
///
/// Rejects empty strings and strings containing path separator characters
/// (`/`, `\`) or `..` components. This prevents path traversal attacks
/// when constructing file paths from user-provided app names or versions.
pub fn validate_path_segment(segment: &str) -> Result<()> {
    if segment.is_empty() {
        return Err(UpdaterError::Config(
            "Path segment cannot be empty".into(),
        ));
    }
    if segment.contains('/') || segment.contains('\\') || segment.contains("..") {
        return Err(UpdaterError::Config(format!(
            "Invalid path segment: '{}'",
            segment
        )));
    }
    Ok(())
}

/// Replace `%VAR%` tokens in a string with environment variable values.
/// Non-existent variables are left as-is (including empty `%%`).
/// Does NOT re-process substituted values (avoids infinite loops).
pub(crate) fn expand_env(s: &str) -> String {
    let mut result = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        result.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        if let Some(end) = rest.find('%') {
            let var = &rest[..end];
            if !var.is_empty() {
                match std::env::var(var) {
                    Ok(val) => result.push_str(&val),
                    Err(_) => {
                        result.push('%');
                        result.push_str(var);
                        result.push('%');
                    }
                }
            } else {
                result.push_str("%%");
            }
            rest = &rest[end + 1..];
        } else {
            result.push('%');
            result.push_str(rest);
            rest = "";
        }
    }
    result.push_str(rest);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn test_config() -> Config {
        let mut apps = HashMap::new();
        apps.insert(
            "myapp".to_string(),
            AppConfig {
                exe_name: "myapp.exe".to_string(),
                current_version: "1.0.0".to_string(),
                args: vec![],
                source_dir: None,
            },
        );
        Config {
            general: GeneralConfig {
                smb_root: "\\\\server\\share\\App".to_string(),
                cache_root: "%LOCALAPPDATA%\\pusk\\cache".to_string(),
                check_interval_seconds: 300,
                prefetch_enabled: true,
                cache_enabled: true,
                max_cached_versions: 3,
                log_level: "info".to_string(),
                wait_for_start: false,
                startup_timeout_seconds: 60,
                prefetch_on_launch: false,
            },
            apps,
        }
    }

    // --- expand_env ---

    #[test]
    fn expand_env_replaces_var() {
        // SAFETY: test runs single-threaded, no other threads reading env
        unsafe {
            std::env::set_var("PUSK_TEST_VAR", "hello");
        }
        let result = expand_env("prefix_%PUSK_TEST_VAR%_suffix");
        assert_eq!(result, "prefix_hello_suffix");
        // SAFETY: same as above
        unsafe {
            std::env::remove_var("PUSK_TEST_VAR");
        }
    }

    #[test]
    fn expand_env_unknown_var_unchanged() {
        let result = expand_env("%PUSK_NONEXISTENT_999%");
        assert_eq!(result, "%PUSK_NONEXISTENT_999%");
    }

    #[test]
    fn expand_env_empty_double_percent() {
        let result = expand_env("a%%b");
        assert_eq!(result, "a%%b");
    }

    #[test]
    fn expand_env_no_vars() {
        let result = expand_env("no vars here");
        assert_eq!(result, "no vars here");
    }

    #[test]
    fn expand_env_unclosed_percent() {
        let result = expand_env("unclosed%");
        assert_eq!(result, "unclosed%");
    }

    // --- validate_path_segment ---

    #[test]
    fn validate_path_segment_ok() {
        assert!(validate_path_segment("myapp").is_ok());
        assert!(validate_path_segment("1.0.0").is_ok());
        assert!(validate_path_segment("my-app_2").is_ok());
    }

    #[test]
    fn validate_path_segment_empty() {
        assert!(validate_path_segment("").is_err());
    }

    #[test]
    fn validate_path_segment_traversal() {
        assert!(validate_path_segment("../etc").is_err());
        assert!(validate_path_segment("a/b").is_err());
        assert!(validate_path_segment("a\\b").is_err());
    }

    // --- Config::validate ---

    #[test]
    fn config_validate_ok() {
        assert!(test_config().validate().is_ok());
    }

    #[test]
    fn config_validate_empty_smb_root() {
        let mut cfg = test_config();
        cfg.general.smb_root = String::new();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn config_validate_zero_interval() {
        let mut cfg = test_config();
        cfg.general.check_interval_seconds = 0;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn config_validate_no_apps() {
        let mut cfg = test_config();
        cfg.apps.clear();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn config_validate_bad_log_level() {
        let mut cfg = test_config();
        cfg.general.log_level = "xyz".to_string();
        assert!(cfg.validate().is_err());
    }

    // --- Path builders ---

    #[test]
    #[cfg(windows)]
    fn smb_version_dir_correct() {
        let cfg = test_config();
        let path = cfg.smb_version_dir("myapp", "1.0.0");
        assert_eq!(path, PathBuf::from("\\\\server\\share\\App\\apps\\myapp\\1.0.0"));
    }

    #[test]
    #[cfg(windows)]
    fn cache_version_dir_expands_env() {
        let cfg = test_config();
        let path = cfg.cache_version_dir("myapp", "1.0.0");
        let local_app_data = std::env::var("LOCALAPPDATA").unwrap_or_default();
        let expected = PathBuf::from(local_app_data)
            .join("pusk")
            .join("cache")
            .join("myapp")
            .join("1.0.0");
        assert_eq!(path, expected);
    }

    #[test]
    #[cfg(windows)]
    fn cache_app_dir_expands_env() {
        let cfg = test_config();
        let path = cfg.cache_app_dir("myapp");
        let local_app_data = std::env::var("LOCALAPPDATA").unwrap_or_default();
        let expected = PathBuf::from(local_app_data)
            .join("pusk")
            .join("cache")
            .join("myapp");
        assert_eq!(path, expected);
    }

    // --- get_app / get_current / set_current ---

    #[test]
    fn get_app_not_found() {
        let cfg = test_config();
        assert!(cfg.get_app("nonexistent").is_err());
    }

    #[test]
    fn set_current_creates_entry() {
        let mut cfg = test_config();
        cfg.set_current("newapp", "2.0.0");
        assert_eq!(cfg.get_current("newapp").unwrap(), "2.0.0");
        assert_eq!(cfg.get_app("newapp").unwrap().exe_name, "newapp.exe");
    }

    #[test]
    fn set_current_updates_existing() {
        let mut cfg = test_config();
        cfg.set_current("myapp", "2.0.0");
        assert_eq!(cfg.get_current("myapp").unwrap(), "2.0.0");
    }

    // --- load / save ---

    #[test]
    fn config_save_and_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.toml");
        let cfg = test_config();
        cfg.save(&path).unwrap();

        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded.general.smb_root, cfg.general.smb_root);
        assert_eq!(loaded.apps.len(), 1);
        assert_eq!(loaded.get_current("myapp").unwrap(), "1.0.0");
    }

    #[test]
    fn config_load_missing_file() {
        let result = Config::load("/nonexistent/path/config.toml");
        assert!(result.is_err());
    }

    #[test]
    fn config_load_invalid_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.toml");
        fs::write(&path, "not valid toml {{{{").unwrap();
        assert!(Config::load(&path).is_err());
    }

    #[test]
    fn launch_settings_default_when_absent() {
        let text = r#"
[general]
smb_root = "\\\\server\\share\\App"
cache_root = "%LOCALAPPDATA%\\pusk\\cache"
check_interval_seconds = 300

[apps.myapp]
exe_name = "myapp.exe"
current_version = "1.0.0"
"#;
        let cfg: Config = toml::from_str(text).unwrap();
        assert!(!cfg.general.wait_for_start);
        assert_eq!(cfg.general.startup_timeout_seconds, 60);
        assert!(!cfg.general.prefetch_on_launch);
    }

    #[test]
    fn startup_timeout_zero_is_allowed() {
        let mut cfg = test_config();
        cfg.general.startup_timeout_seconds = 0;
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn launch_settings_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.toml");
        let mut cfg = test_config();
        cfg.general.wait_for_start = true;
        cfg.general.startup_timeout_seconds = 15;
        cfg.general.prefetch_on_launch = true;
        cfg.save(&path).unwrap();

        let loaded = Config::load(&path).unwrap();
        assert!(loaded.general.wait_for_start);
        assert_eq!(loaded.general.startup_timeout_seconds, 15);
        assert!(loaded.general.prefetch_on_launch);
    }

    #[test]
    fn source_dir_defaults_to_none_when_absent() {
        let text = r#"
[general]
smb_root = "\\\\server\\share\\App"
cache_root = "%LOCALAPPDATA%\\pusk\\cache"
check_interval_seconds = 300
[apps.myapp]
exe_name = "myapp.exe"
current_version = "1.0.0"
"#;
        let cfg: Config = toml::from_str(text).unwrap();
        assert!(cfg.get_app("myapp").unwrap().source_dir.is_none());
    }

    #[test]
    fn source_dir_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.toml");
        let mut cfg = test_config();
        cfg.apps.get_mut("myapp").unwrap().source_dir =
            Some(r"C:\builds\myapp".to_string());
        cfg.save(&path).unwrap();
        let loaded = Config::load(&path).unwrap();
        assert_eq!(
            loaded.get_app("myapp").unwrap().source_dir.as_deref(),
            Some(r"C:\builds\myapp")
        );
    }
}
