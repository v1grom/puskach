//! Non-Windows stubs for the Windows service integration.
//!
//! `pusk` runs on Windows only. These stubs keep the crate compiling on other
//! platforms; every operation reports that the platform is unsupported.

use crate::error::{Result, UpdaterError};

/// Parsed service status.
#[derive(Debug, PartialEq, Eq)]
pub enum ServiceStatus {
    Unknown,
}

/// Entry point used by the Windows Service Control Manager.
pub fn service_main() {}

pub fn register() -> Result<()> {
    Err(unsupported())
}

pub fn unregister() -> Result<()> {
    Err(unsupported())
}

pub fn start() -> Result<()> {
    Err(unsupported())
}

pub fn stop() -> Result<()> {
    Err(unsupported())
}

pub fn status() -> Result<ServiceStatus> {
    Err(unsupported())
}

fn unsupported() -> UpdaterError {
    UpdaterError::Config("Windows service management requires Windows".into())
}
