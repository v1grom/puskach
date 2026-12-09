//! Non-Windows stubs for environment configuration.
//!
//! `pusk` runs on Windows only; `install-path` edits the user `PATH` through
//! the Windows registry and is therefore unavailable on other platforms.

use crate::error::{Result, UpdaterError};

pub fn install_path() -> Result<()> {
    Err(UpdaterError::Config(
        "Adding pusk to PATH requires Windows".into(),
    ))
}
