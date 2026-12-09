//! Windows service integration for the background daemon.
//!
//! This module implements the Windows Service Control Manager (SCM)
//! lifecycle using minimal raw Win32 API bindings (`advapi32.dll`).
//!
//! # Service lifecycle
//!
//! ```text
//! pusk daemon register   ──▶  sc create PuskachDaemon ...
//! pusk daemon start      ──▶  sc start  PuskachDaemon
//! pusk daemon stop       ──▶  sc stop   PuskachDaemon
//! pusk daemon unregister ──▶  sc delete PuskachDaemon
//! ```
//!
//! When registered, the service runs as `SYSTEM` under the SCM. On boot,
//! SCM invokes `pusk.exe --service` which calls [`service_main`],
//! registers a control handler, and runs the [`DeliveryService`] loop
//! until a stop signal is received.
//!
//! # Requirements
//!
//! Registering/unregistering the service requires **administrator
//! privileges**. The `--service` flag is hidden from the CLI help and
//! is only used internally by the SCM.

use crate::delivery::DeliveryService;
use crate::error::{Result, UpdaterError};
use crate::logging;
use log::{error, info};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

const SERVICE_NAME: &str = "PuskachDaemon";
const DISPLAY_NAME: &str = "Puskach Daemon";

// ---------------------------------------------------------------------------
// Windows API bindings (minimal)
// ---------------------------------------------------------------------------

#[allow(non_snake_case)]
#[allow(clippy::upper_case_acronyms)]
mod winapi {
    use std::ffi::c_void;

    pub type HANDLE = *mut c_void;
    pub type DWORD = u32;
    pub type BOOL = i32;

    pub const SERVICE_RUNNING: DWORD = 4;
    pub const SERVICE_START_PENDING: DWORD = 2;
    pub const SERVICE_STOPPED: DWORD = 1;

    pub const SERVICE_ACCEPT_STOP: DWORD = 0x0001;
    pub const SERVICE_ACCEPT_SHUTDOWN: DWORD = 0x0004;

    #[repr(C)]
    pub struct SERVICE_STATUS {
        pub dwServiceType: DWORD,
        pub dwCurrentState: DWORD,
        pub dwControlsAccepted: DWORD,
        pub dwWin32ExitCode: DWORD,
        pub dwServiceSpecificExitCode: DWORD,
        pub dwCheckPoint: DWORD,
        pub dwWaitHint: DWORD,
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        pub fn RegisterServiceCtrlHandlerW(
            lpServiceName: *const u16,
            lpHandlerProc: *const c_void,
        ) -> HANDLE;

        pub fn SetServiceStatus(
            hServiceStatus: HANDLE,
            lpServiceStatus: *const SERVICE_STATUS,
        ) -> BOOL;
    }
}

// ---------------------------------------------------------------------------
// Service control handler
// ---------------------------------------------------------------------------

static SERVICE_RUNNING: AtomicBool = AtomicBool::new(true);

/// Safety: this function is called by Windows SCM as a callback.
/// It must be `system` ABI and receive the correct signature.
#[allow(non_snake_case)]
unsafe extern "system" fn service_control_handler(control: u32) {
    // SERVICE_CONTROL_STOP = 1, SERVICE_CONTROL_SHUTDOWN = 5
    if control == 1 || control == 5 {
        info!("Service stop signal received");
        SERVICE_RUNNING.store(false, Ordering::SeqCst);
    }
}

fn set_service_status(state: winapi::DWORD, handle: winapi::HANDLE) {
    let status = winapi::SERVICE_STATUS {
        dwServiceType: 0x00000010, // SERVICE_WIN32_OWN_PROCESS
        dwCurrentState: state,
        dwControlsAccepted: match state {
            winapi::SERVICE_RUNNING => {
                winapi::SERVICE_ACCEPT_STOP | winapi::SERVICE_ACCEPT_SHUTDOWN
            }
            _ => 0,
        },
        dwWin32ExitCode: 0,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 0,
    };
    unsafe {
        winapi::SetServiceStatus(handle, &status);
    }
}

// ---------------------------------------------------------------------------
// Service entry point (called by SCM via StartServiceCtrlDispatcher)
// ---------------------------------------------------------------------------

/// Entry point when running as a Windows service.
///
/// 1. Registers service control handler
/// 2. Reports START_PENDING
/// 3. Loads config via locate_config()
/// 4. Reports RUNNING
/// 5. Runs DeliveryService loop
/// 6. Reports STOPPED
pub fn service_main() {
    // SAFETY: RegisterServiceCtrlHandlerW is safe to call from a single thread.
    let handler = unsafe {
        winapi::RegisterServiceCtrlHandlerW(
            to_wide(SERVICE_NAME).as_ptr(),
            service_control_handler as *const _,
        )
    };

    if handler.is_null() {
        error!("Failed to register service control handler");
        return;
    }

    set_service_status(winapi::SERVICE_START_PENDING, handler);

    let config_path = match crate::locate_config() {
        Ok(p) => p,
        Err(e) => {
            error!("Config not found: {e}");
            set_service_status(winapi::SERVICE_STOPPED, handler);
            return;
        }
    };

    let config = match crate::config::Config::load(&config_path) {
        Ok(c) => c,
        Err(e) => {
            error!("Failed to load config: {e}");
            set_service_status(winapi::SERVICE_STOPPED, handler);
            return;
        }
    };

    if let Err(e) = logging::init_logging(&config.general.log_level) {
        error!("Failed to init logging: {e}");
        set_service_status(winapi::SERVICE_STOPPED, handler);
        return;
    }

    info!("Puskach service starting");

    set_service_status(winapi::SERVICE_RUNNING, handler);

    let service = match DeliveryService::new(&config) {
        Ok(s) => s,
        Err(e) => {
            error!("Failed to create delivery service: {e}");
            set_service_status(winapi::SERVICE_STOPPED, handler);
            return;
        }
    };

    if let Err(e) = service.run(&SERVICE_RUNNING) {
        error!("Delivery service error: {e}");
    }

    info!("Puskach service stopped");
    set_service_status(winapi::SERVICE_STOPPED, handler);
}

// ---------------------------------------------------------------------------
// Public API: register / unregister / start / stop / status
// ---------------------------------------------------------------------------

/// Register as a Windows service with auto-start and failure recovery.
pub fn register() -> Result<()> {
    let exe = std::env::current_exe()
        .map_err(|_| UpdaterError::ExecutableNotFound)?;

    // sc create PuskachDaemon binPath= "<exe> --service" start= auto DisplayName= "Puskach Daemon"
    let output = Command::new("sc")
        .args([
            "create",
            SERVICE_NAME,
            &format!("binPath= \"{}\" --service", exe.display()),
            "start=",
            "auto",
            &format!("DisplayName= {DISPLAY_NAME}"),
        ])
        .output()?;

    if !output.status.success() {
        let stderr = crate::decode_oem(&output.stderr);
        return Err(UpdaterError::Config(format!(
            "Failed to register service: {stderr}"
        )));
    }

    // sc failure PuskachDaemon reset= 86400 actions= restart/5000/restart/10000/restart/30000
    let _ = Command::new("sc")
        .args([
            "failure",
            SERVICE_NAME,
            "reset=",
            "86400",
            "actions=",
            "restart/5000/restart/10000/restart/30000",
        ])
        .output();

    println!("Service '{DISPLAY_NAME}' registered successfully.");
    println!("It will start automatically on next boot.");
    Ok(())
}

/// Unregister the Windows service.
pub fn unregister() -> Result<()> {
    // sc stop first (ignore errors if already stopped)
    let _ = Command::new("sc").args(["stop", SERVICE_NAME]).output();

    let output = Command::new("sc")
        .args(["delete", SERVICE_NAME])
        .output()?;

    if !output.status.success() {
        let stderr = crate::decode_oem(&output.stderr);
        return Err(UpdaterError::Config(format!(
            "Failed to unregister service: {stderr}"
        )));
    }

    println!("Service '{DISPLAY_NAME}' unregistered.");
    Ok(())
}

/// Start the Windows service.
pub fn start() -> Result<()> {
    let output = Command::new("sc")
        .args(["start", SERVICE_NAME])
        .output()?;

    if !output.status.success() {
        let stderr = crate::decode_oem(&output.stderr);
        return Err(UpdaterError::Config(format!(
            "Failed to start service: {stderr}"
        )));
    }

    println!("Service '{DISPLAY_NAME}' starting...");
    Ok(())
}

/// Stop the Windows service.
pub fn stop() -> Result<()> {
    let output = Command::new("sc")
        .args(["stop", SERVICE_NAME])
        .output()?;

    if !output.status.success() {
        let stderr = crate::decode_oem(&output.stderr);
        return Err(UpdaterError::Config(format!(
            "Failed to stop service: {stderr}"
        )));
    }

    println!("Service '{DISPLAY_NAME}' stopping...");
    Ok(())
}

/// Parsed service status.
#[derive(Debug, PartialEq, Eq)]
pub enum ServiceStatus {
    Running,
    Stopped,
    StartPending,
    StopPending,
    Other(String),
}

/// Query the Windows service status.
pub fn status() -> Result<ServiceStatus> {
    let output = Command::new("sc")
        .args(["query", SERVICE_NAME])
        .output()?;

    if !output.status.success() {
        let stderr = crate::decode_oem(&output.stderr);
        if stderr.contains("1060") {
            // SERVICE_DOES_NOT_EXIST
            return Ok(ServiceStatus::Stopped);
        }
        return Err(UpdaterError::Config(format!(
            "Failed to query service: {stderr}"
        )));
    }

    let stdout = crate::decode_oem(&output.stdout);
    Ok(parse_service_status(&stdout))
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Parse the output of `sc query` to extract the service state.
pub fn parse_service_status(output: &str) -> ServiceStatus {
    for line in output.lines() {
        let line = line.trim();
        if line.starts_with("STATE") {
            if line.contains("RUNNING") {
                return ServiceStatus::Running;
            }
            if line.contains("STOPPED") {
                return ServiceStatus::Stopped;
            }
            if line.contains("START_PENDING") {
                return ServiceStatus::StartPending;
            }
            if line.contains("STOP_PENDING") {
                return ServiceStatus::StopPending;
            }
            return ServiceStatus::Other(line.to_string());
        }
    }
    ServiceStatus::Stopped
}

/// Convert a string to a null-terminated UTF-16 vector (for Windows API).
fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_service_status_running() {
        let output = "\
SERVICE_NAME: PuskachDaemon
        TYPE               : 10  WIN32_OWN_PROCESS
        STATE              : 4  RUNNING
        WIN32_EXIT_CODE    : 0  (0x0)
        SERVICE_EXIT_CODE  : 0  (0x0)
        CHECKPOINT         : 0x0
        WAIT_HINT          : 0x0";
        assert_eq!(parse_service_status(output), ServiceStatus::Running);
    }

    #[test]
    fn parse_service_status_stopped() {
        let output = "\
SERVICE_NAME: PuskachDaemon
        TYPE               : 10  WIN32_OWN_PROCESS
        STATE              : 1  STOPPED
        WIN32_EXIT_CODE    : 0  (0x0)
        SERVICE_EXIT_CODE  : 0  (0x0)";
        assert_eq!(parse_service_status(output), ServiceStatus::Stopped);
    }

    #[test]
    fn parse_service_status_start_pending() {
        let output = "\
SERVICE_NAME: PuskachDaemon
        TYPE               : 10  WIN32_OWN_PROCESS
        STATE              : 2  START_PENDING
        WIN32_EXIT_CODE    : 0  (0x0)";
        assert_eq!(parse_service_status(output), ServiceStatus::StartPending);
    }

    #[test]
    fn parse_service_status_stop_pending() {
        let output = "\
SERVICE_NAME: PuskachDaemon
        TYPE               : 10  WIN32_OWN_PROCESS
        STATE              : 3  STOP_PENDING
        WIN32_EXIT_CODE    : 0  (0x0)";
        assert_eq!(parse_service_status(output), ServiceStatus::StopPending);
    }

    #[test]
    fn parse_service_status_fallback() {
        assert_eq!(parse_service_status(""), ServiceStatus::Stopped);
        let output = "some random output without STATE";
        assert_eq!(parse_service_status(output), ServiceStatus::Stopped);
    }
}
