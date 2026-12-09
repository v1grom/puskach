//! # Puskach — launcher and updater for SMB-deployed applications
//!
//! Puskach is a lightweight binary that manages deployment, versioning, and
//! launching of desktop applications distributed via SMB/CIFS network shares.
//! It targets corporate environments where end-users lack admin privileges and
//! applications are served from network shares or Group Policy.
//!
//! User documentation: [README](https://github.com/v1grom/puskach#readme).
//! Module documentation: <https://docs.rs/puskach>.
//!
//! ## Platform support
//!
//! `pusk` runs on Windows. The crate still compiles on other platforms so it
//! can be checked, documented and published; Windows-only modules provide
//! stubs there and the binary exits with a clear error.
//!
//! ## Architecture overview
//!
//! ```text
//! +----------+     +----------+     +----------+
//! | pusk CLI |---->|  init    |---->| delivery |----> SMB share
//! |          |     | (deploy) |     |  (copy)  |
//! |          |     +----------+     +----------+
//! |          |
//! |          |     +----------+     +----------+
//! |          |---->| launcher |---->|  cache   |----> local disk
//! |          |     |  (run)   |     | (pref.)  |
//! |          |     +----------+     +----------+
//! |          |
//! |          |     +----------+     +----------+
//! |          |---->|  daemon  |---->| service  |----> Windows SCM
//! +----------+     | (bg job) |     | (sc.exe) |
//!                  +----------+     +----------+
//! ```
//!
//! ## Module map
//!
//! | Module | Purpose |
//! |--------|---------|
//! | [`cli`] | CLI definition via the `clap` builder API |
//! | [`init`] | App deployment: version extraction, config merge, file copy, icon |
//! | [`config`] | `pusk.toml` management: load, save, merge, env var expansion, path validation |
//! | [`delivery`] | Atomic file copy/move with progress bars, prefetching, daemon loop |
//! | [`cache`] | Local cache management: `version.lock` markers, pruning, version listing |
//! | [`hash`] | SHA-256 hashing for cache staleness detection |
//! | [`launcher`] | Cache-first launch: SMB fallback, on-launch prefetch, startup wait |
//! | [`startup`] | Optional startup wait: window detection and progress UI |
//! | [`splash`] | Native dark-theme splash window for shortcut launches |
//! | [`ui`] | Console attachment and message boxes for silent mode |
//! | [`service`] | Windows service lifecycle via SCM (register, start, stop, status) |
//! | [`scheduler`] | Windows Scheduled Task lifecycle via `schtasks.exe` |
//! | [`setup`] | Environment configuration: add pusk.exe to user PATH |
//! | [`localization`] | Locale detection and localised user-facing messages |
//! | [`error`] | Unified error enum [`UpdaterError`] for all failure modes |
//! | [`logging`] | `flexi_logger` setup: colored console + rotating file output |
//!
//! ## Data flow
//!
//! 1. **`pusk init <app>`** → [`init::init_app`] — extracts PE version, merges
//!    `pusk.toml`, copies files to SMB, extracts the icon.
//! 2. **`pusk launch <app>`** → [`launcher::launch_app`] — reads config, prefers
//!    the local cache, falls back to SMB on permission denied, optionally
//!    prefetches a missing version and waits for the first window.
//! 3. **`pusk prefetch <app>`** → [`delivery::prefetch_version`] — copies
//!    a version from SMB into the local cache and marks it complete with
//!    `version.lock`.
//! 4. **`pusk daemon`** → [`delivery::DeliveryService`] — periodic background
//!    prefetch of new versions (also runs as Windows service via [`service`]).

pub mod cache;
pub mod cli;
pub mod config;
pub mod delivery;
pub mod error;
pub mod hash;
pub mod init;
pub mod launcher;
pub mod localization;
pub mod logging;
pub mod scheduler;
#[cfg(windows)]
pub mod service;
#[cfg(not(windows))]
#[path = "service_stub.rs"]
pub mod service;
#[cfg(windows)]
pub mod setup;
#[cfg(not(windows))]
#[path = "setup_stub.rs"]
pub mod setup;
#[cfg(windows)]
pub mod splash;
#[cfg(windows)]
pub mod startup;
#[cfg(not(windows))]
#[path = "startup_stub.rs"]
pub mod startup;
pub mod ui;

use error::{Result, UpdaterError};
use std::path::PathBuf;

/// Decode a byte slice from the system's OEM codepage into a UTF-8 `String`.
///
/// Used for output of `schtasks.exe`, `sc.exe` and other tools that emit
/// OEM-encoded text. On non-Windows platforms this falls back to
/// [`String::from_utf8_lossy`].
#[cfg(windows)]
pub(crate) fn decode_oem(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::*;
    // MultiByteToWideChar: OEM → UTF-16
    let len = unsafe {
        MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), bytes.len() as i32, std::ptr::null_mut(), 0)
    };
    if len == 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut wide = vec![0u16; len as usize];
    let written = unsafe {
        MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), bytes.len() as i32, wide.as_mut_ptr(), len)
    };
    if written == 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    // WideCharToMultiByte: UTF-16 → UTF-8
    let utf8_len = unsafe {
        WideCharToMultiByte(CP_UTF8, 0, wide.as_ptr(), written, std::ptr::null_mut(), 0, std::ptr::null(), std::ptr::null_mut())
    };
    if utf8_len == 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut utf8 = vec![0u8; utf8_len as usize];
    let utf8_written = unsafe {
        WideCharToMultiByte(CP_UTF8, 0, wide.as_ptr(), written, utf8.as_mut_ptr(), utf8_len, std::ptr::null(), std::ptr::null_mut())
    };
    if utf8_written == 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    unsafe { String::from_utf8_unchecked(utf8) }
}

#[cfg(not(windows))]
pub(crate) fn decode_oem(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Locate the directory containing the running `pusk.exe`.
///
/// Uses `dunce::canonicalize` to get a clean UNC path without `\\?\` prefix.
/// Falls back to the original path if canonicalization adds `\\?\UNC\` prefix.
pub(crate) fn pusk_directory() -> Result<PathBuf> {
    let exe = std::env::current_exe()
        .map_err(|_| UpdaterError::ExecutableNotFound)?;
    let canonical = dunce::canonicalize(&exe)
        .unwrap_or_else(|_| exe.clone());
    // dunce::canonicalize may add \\?\UNC\ prefix to UNC paths — use original if so
    let dir = if canonical.to_string_lossy().starts_with(r"\\?\") {
        exe.parent().unwrap_or(std::path::Path::new(".")).to_path_buf()
    } else {
        let mut d = canonical;
        d.pop();
        d
    };
    Ok(dir)
}

/// Locate the `pusk.toml` config file next to the running executable.
pub fn locate_config() -> Result<PathBuf> {
    Ok(pusk_directory()?.join("pusk.toml"))
}
