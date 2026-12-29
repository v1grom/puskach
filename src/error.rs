//! Unified error handling for all puskach operations.
//!
//! [`UpdaterError`] is the single error type used throughout the crate,
//! allowing `?` propagation in command handlers. User-facing messages are
//! localised via [`crate::localization`].
//!
//! The [`Result<T>`] alias is used for all fallible functions in the crate.

use std::fmt;
use std::path::PathBuf;
use thiserror::Error;

use crate::localization;

/// Error type for all puskach operations
#[derive(Debug, Error)]
pub enum UpdaterError {
    /// I/O error (permissions, disk full, etc.)
    FileAccess(#[from] std::io::Error),

    /// Configuration parsing or validation error
    Config(String),

    /// Logging subsystem failed to initialise
    LoggingSetup(String),

    /// File does not exist
    FileNotFound(PathBuf),

    /// Application launch failed (exe not found, spawn error)
    Launch(String),

    /// Application is already registered in the config
    AppAlreadyRegistered(String),

    /// Version is already deployed on SMB
    VersionAlreadyDeployed(String, String),

    /// PE file has no version metadata
    VersionInfoMissing(PathBuf),

    /// Cannot locate the running executable
    ExecutableNotFound,

    /// Registry operation failed (e.g. setting PATH)
    Registry(String),

    /// Application is not registered in the config
    AppNotRegistered(String),
    /// Saved deploy source is missing or no longer valid
    StoredSourceUnavailable { app: String, path: PathBuf },
}

/// Convenience alias for [`UpdaterError`] results
pub type Result<T> = std::result::Result<T, UpdaterError>;

impl fmt::Display for UpdaterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FileAccess(e) => write!(f, "{}\n{}", localization::err_file_access(), e),
            Self::Config(msg) => write!(f, "{}\n{}", localization::err_config(), msg),
            Self::LoggingSetup(msg) => write!(f, "{}\n{}", localization::err_logging_setup(), msg),
            Self::FileNotFound(p) => write!(f, "{}\n{}", localization::err_file_not_found(), p.display()),
            Self::Launch(msg) => write!(f, "{}\n{}", localization::err_launch(), msg),
            Self::AppAlreadyRegistered(app) => write!(f, "{}", localization::err_app_already_registered(app)),
            Self::VersionAlreadyDeployed(app, ver) => {
                write!(f, "{}", localization::err_version_already_deployed(app, ver))
            }
            Self::VersionInfoMissing(p) => write!(f, "{}", localization::err_version_info_missing(p)),
            Self::ExecutableNotFound => write!(f, "{}", localization::err_executable_not_found()),
            Self::Registry(msg) => write!(f, "{}\n{}", localization::err_registry(), msg),
            Self::AppNotRegistered(app) => write!(f, "{}", localization::err_app_not_registered(app)),
            Self::StoredSourceUnavailable { app, path } => {
                write!(f, "{}", localization::err_stored_source_unavailable(app, path))
            }
        }
    }
}

impl From<toml::de::Error> for UpdaterError {
    fn from(err: toml::de::Error) -> Self {
        UpdaterError::Config(err.to_string())
    }
}

impl From<toml::ser::Error> for UpdaterError {
    fn from(err: toml::ser::Error) -> Self {
        UpdaterError::Config(err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_display_config() {
        let err = UpdaterError::Config("bad value".into());
        let msg = err.to_string();
        assert!(msg.contains("bad value"));
    }

    #[test]
    fn error_display_app_already_registered() {
        let err = UpdaterError::AppAlreadyRegistered("myapp".into());
        let msg = err.to_string();
        assert!(msg.contains("myapp"));
        assert!(msg.contains("--force"));
    }

    #[test]
    fn error_from_toml_de() {
        let toml_err = "not valid toml".parse::<toml::Value>().unwrap_err();
        let err: UpdaterError = toml_err.into();
        assert!(matches!(err, UpdaterError::Config(_)));
    }
}
