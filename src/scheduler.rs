//! Windows Scheduled Task management via `schtasks.exe`.
//!
//! Provides [`install`], [`remove`], and [`status`] for creating, deleting,
//! and querying a scheduled task that runs `pusk.exe daemon --oneshot` at a
//! configurable interval.
//!
//! The task runs as `SYSTEM` so prefetch works even when no user is logged
//! in. Creating and removing the task requires **administrator privileges**.
//!
//! # Why not a Windows service?
//!
//! A service holds the running executable open, preventing updates to
//! `pusk.exe` on the SMB share.  A scheduled task only locks the file
//! during its brief execution window, so you can overwrite `pusk.exe` at
//! any time.

use crate::error::{Result, UpdaterError};
use log::info;
use std::process::Command;

const TASK_NAME: &str = "PuskachDaemon";

/// Create the scheduled task.
///
/// `interval_min` – how often the task runs (in minutes).
/// `pusk_exe`     – full path to the `pusk.exe` binary.
pub fn install(interval_min: u64, pusk_exe: &std::path::Path) -> Result<()> {
    let tr = format!("\"{}\" daemon --oneshot", pusk_exe.display());
    let interval_str = interval_min.to_string();
    info!(
        "Creating scheduled task '{TASK_NAME}': interval={interval_min} min, cmd={tr}"
    );
    let output = Command::new("schtasks")
        .args([
            "/create",
            "/tn",
            TASK_NAME,
            "/tr",
            &tr,
            "/sc",
            "minute",
            "/mo",
            &interval_str,
            "/ru",
            "SYSTEM",
            "/f",
        ])
        .output()?;
    if !output.status.success() {
        let stderr = crate::decode_oem(&output.stderr);
        return Err(UpdaterError::Config(format!(
            "Failed to create scheduled task: {stderr}"
        )));
    }
    println!("Scheduled task '{TASK_NAME}' created (every {interval_min} min).");
    Ok(())
}

/// Remove the scheduled task.
pub fn remove() -> Result<()> {
    info!("Removing scheduled task '{TASK_NAME}'");
    let output = Command::new("schtasks")
        .args(["/delete", "/tn", TASK_NAME, "/f"])
        .output()?;
    if !output.status.success() {
        let stderr = crate::decode_oem(&output.stderr);
        return Err(UpdaterError::Config(format!(
            "Failed to remove scheduled task: {stderr}"
        )));
    }
    println!("Scheduled task '{TASK_NAME}' removed.");
    Ok(())
}

/// Query and display the scheduled task status.
///
/// If the task does not exist, prints a friendly message instead of an error.
pub fn status() -> Result<()> {
    info!("Querying scheduled task '{TASK_NAME}'");
    let output = Command::new("schtasks")
        .args(["/query", "/tn", TASK_NAME, "/fo", "LIST"])
        .output()?;
    if !output.status.success() {
        println!("Scheduled task '{TASK_NAME}' not found.");
        println!("  Install: pusk schedule install");
        return Ok(());
    }
    let stdout = crate::decode_oem(&output.stdout);
    println!("{stdout}");
    Ok(())
}
