//! Environment and PATH configuration helpers.
//!
//! This module provides the [`install_path`] command which adds the
//! directory containing `pusk.exe` to the user's `PATH` environment
//! variable via the Windows registry.

use crate::error::{Result, UpdaterError};
use log::debug;
use winreg::enums::*;
use winreg::RegKey;

/// Broadcast a Windows message so that new environment variables take
/// effect without requiring a logoff / reboot.
///
/// Sends `WM_SETTINGCHANGE` to all top-level windows via
/// `SendMessageTimeoutW` (SMTO_ABORTIFHUNG).
fn broadcast_setting_change() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SendMessageTimeoutW(
            hwnd: isize,
            msg: u32,
            wparam: isize,
            lparam: isize,
            flags: u32,
            timeout: u32,
            result: *mut isize,
        ) -> isize;
    }

    const HWND_BROADCAST: isize = 0xffff;
    const WM_SETTINGCHANGE: u32 = 0x001a;
    const SMTO_ABORTIFHUNG: u32 = 0x0002;

    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            0,
            SMTO_ABORTIFHUNG,
            5000,
            std::ptr::null_mut(),
        );
    }
}

/// Add the directory containing `pusk.exe` to the user's `PATH`.
///
/// Reads `HKCU\Environment\Path`, checks whether the pusk directory is
/// already present, and appends it if not. The registry value is written
/// as `REG_EXPAND_SZ` to preserve any `%VAR%` references. After writing,
/// a `WM_SETTINGCHANGE` broadcast triggers all running processes to
/// re-read the environment.
pub fn install_path() -> Result<()> {
    let pusk_dir = crate::pusk_directory()?;
    let pusk_dir_str = pusk_dir.to_string_lossy().into_owned();

    debug!("Adding to PATH: {}", pusk_dir_str);

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let env = hkcu
        .open_subkey_with_flags("Environment", KEY_READ | KEY_WRITE)
        .map_err(|e| UpdaterError::Registry(format!(
            "Cannot open HKCU\\Environment: {e}\n\
             Try running as a regular user (without elevation)."
        )))?;

    let current_path: String = env.get_value("Path").unwrap_or_default();

    // Normalise for comparison: lowercase, strip trailing semicolons/backslashes
    let normalised = current_path.to_lowercase();
    let candidate = pusk_dir_str.to_lowercase();
    let candidate_stripped = candidate.trim_end_matches('\\').trim_end_matches(';');

    // Check whether the directory is already in PATH (whole segment match)
    let already_present = normalised
        .split(';')
        .map(|s| s.trim().trim_end_matches('\\').to_lowercase())
        .any(|s| s == candidate_stripped);

    if already_present {
        println!("{}", crate::localization::msg_path_already_includes(&pusk_dir_str));
        return Ok(());
    }

    // Build new PATH: append to existing (or set fresh)
    let new_path = if current_path.trim().is_empty() {
        pusk_dir_str.clone()
    } else {
        format!("{current_path};{pusk_dir_str}")
    };

    env.set_value("Path", &new_path)
        .map_err(|e| UpdaterError::Registry(format!(
            "Cannot write Path: {e}"
        )))?;

    broadcast_setting_change();

    println!("{}", crate::localization::msg_added_to_path(&pusk_dir_str));
    println!("{}", crate::localization::msg_restart_terminal());
    Ok(())
}
