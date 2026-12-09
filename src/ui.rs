//! Console handling and native dialogs.
//!
//! On Windows `pusk` is a regular console application so that output,
//! multi-line logs, encoding and input behave exactly like any other CLI tool
//! in `cmd`, PowerShell or Windows Terminal.
//!
//! When the process is started from Explorer or a shortcut, Windows creates a
//! console window for it. [`init`] detects this case (the console has exactly
//! one attached process, this one), hides the window and switches to **silent
//! mode**: console output is not useful there, errors are shown with a message
//! box via [`show_error`], and the launch splash is used instead.
//!
//! Silent mode also drives the launch splash screen — see [`crate::splash`].
//!
//! On other platforms the crate still compiles: [`init`] does nothing,
//! [`is_silent`] is always `false`, and [`show_error`] writes to stderr.

use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(windows)]
use windows_sys::Win32::System::Console::{GetConsoleProcessList, GetConsoleWindow};
#[cfg(windows)]
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, ShowWindow, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, SW_HIDE,
};

static SILENT: AtomicBool = AtomicBool::new(false);

/// Prepare DPI awareness and detect shortcut launches.
///
/// Must be called once, before the first logging call and before any window is
/// created. Returns `true` when the process runs in silent mode.
pub fn init() -> bool {
    #[cfg(windows)]
    {
        let silent = unsafe {
            // DPI awareness has to be set before the first window; the splash
            // is measured in physical pixels.
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            hide_own_console()
        };
        SILENT.store(silent, Ordering::Relaxed);
        silent
    }

    #[cfg(not(windows))]
    {
        false
    }
}

/// `true` when the process has no usable console (started from Explorer or a
/// shortcut).
pub fn is_silent() -> bool {
    SILENT.load(Ordering::Relaxed)
}

/// Show a modal error dialog.
///
/// Used instead of stderr output in silent mode, where the console output
/// would otherwise be lost. On other platforms the message goes to stderr.
pub fn show_error(message: &str) {
    #[cfg(windows)]
    {
        let mut text = message.to_string();
        if let Ok(dir) = crate::pusk_directory() {
            text.push_str(&format!(
                "\n\n{}",
                crate::localization::ui_log_hint(&dir.join("logs").display().to_string())
            ));
        }
        let text = wide(&text);
        let title = wide(crate::localization::ui_error_title());

        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_ICONERROR | MB_OK | MB_SETFOREGROUND | MB_TOPMOST,
            );
        }
    }

    #[cfg(not(windows))]
    {
        eprintln!("{message}");
    }
}

/// Convert a Rust string to a NUL-terminated UTF-16 buffer.
#[cfg(windows)]
pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Hide the console when it was created for this process only.
///
/// A console shared with `cmd`/PowerShell has more than one attached process;
/// in that case output is left untouched. `true` means silent mode.
#[cfg(windows)]
fn hide_own_console() -> bool {
    let window = unsafe { GetConsoleWindow() };
    if window.is_null() {
        return true;
    }

    let mut pids = [0u32; 16];
    let count = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) };
    if count != 1 {
        return false;
    }

    unsafe { ShowWindow(window, SW_HIDE) };
    true
}
