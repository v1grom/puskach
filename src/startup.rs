//! Launch progress UI and startup detection.
//!
//! When `wait_for_start` is enabled (or `--wait` is passed), the launcher
//! keeps running until the spawned application shows a visible top-level
//! window. The wait also ends when the process exits, the timeout elapses, or
//! the user hides the progress UI. Two presentation modes are used:
//!
//! - **Console mode** (terminal attached): a spinner on stderr;
//! - **Silent mode** (started from a shortcut): the [`crate::splash`] window.
//!
//! The same UI is reused for the optional on-launch prefetch, so the user
//! sees downloading progress before the "starting" phase.

#![allow(unsafe_op_in_unsafe_fn)]

use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use indicatif::{ProgressBar, ProgressStyle};
use log::{debug, info};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindow, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
};

use crate::config::Config;
use crate::delivery::{self, CopyProgress};
use crate::error::Result;
use crate::launcher::LaunchSource;
use crate::localization;
use crate::splash::Splash;

/// Result of waiting for the application window.
#[derive(Debug, PartialEq, Eq)]
pub enum WaitOutcome {
    /// The process either showed a window or exited successfully.
    Started,
    /// The user closed the splash; the application keeps loading.
    Dismissed,
    /// The startup timeout elapsed; the application keeps loading.
    Timeout,
    /// The process exited with a non-zero code before showing a window.
    Exited(i32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Prefetch,
    Waiting,
}

/// User interface for one launch operation.
pub struct LaunchUi {
    app: String,
    version: String,
    silent: bool,
    splash: Option<Splash>,
    console: Option<ProgressBar>,
    phase: Phase,
    started: Instant,
    last_status: Instant,
    copied: u64,
    total: u64,
}

impl LaunchUi {
    pub fn new(app: &str, version: &str) -> Self {
        Self {
            app: app.to_string(),
            version: version.to_string(),
            silent: crate::ui::is_silent(),
            splash: None,
            console: None,
            phase: Phase::Idle,
            started: Instant::now(),
            last_status: Instant::now(),
            copied: 0,
            total: 0,
        }
    }

    /// Copy the current version into the local cache, reporting progress.
    pub fn prefetch(&mut self, config: &Config) -> Result<()> {
        let app = self.app.clone();
        let version = self.version.clone();
        delivery::prefetch_version_ext(&app, &version, config, Some(self))
    }

    /// Stop showing prefetch progress; used when prefetching failed.
    pub fn prefetch_failed(&mut self) {
        if let Some(pb) = self.console.take() {
            pb.finish_and_clear();
        }
        if let Some(splash) = &self.splash {
            splash.set_indeterminate();
        }
        self.phase = Phase::Idle;
    }

    /// Wait until the process shows a visible window, exits or times out.
    ///
    /// `timeout` of zero waits indefinitely (until the process exits or the
    /// user dismisses the splash).
    pub fn wait(
        &mut self,
        child: &mut Child,
        source: LaunchSource,
        timeout: Duration,
    ) -> WaitOutcome {
        debug!(
            "Startup wait started (source: {:?}, timeout: {:?})",
            source, timeout
        );
        self.started = Instant::now();
        self.last_status = Instant::now();
        self.phase = Phase::Waiting;
        self.begin_wait();

        let pid = child.id();
        let deadline = if timeout.is_zero() {
            None
        } else {
            Some(Instant::now() + timeout)
        };

        loop {
            if let Ok(Some(status)) = child.try_wait() {
                let code = status.code().unwrap_or(-1);
                return if code == 0 {
                    WaitOutcome::Started
                } else {
                    WaitOutcome::Exited(code)
                };
            }

            if window_is_visible(pid) {
                return WaitOutcome::Started;
            }

            if self.dismissed() {
                return WaitOutcome::Dismissed;
            }

            if let Some(deadline) = deadline
                && Instant::now() >= deadline
            {
                return WaitOutcome::Timeout;
            }

            self.tick(100);
        }
    }

    /// Close the splash / clear the spinner.
    pub fn close(&mut self) {
        if let Some(pb) = self.console.take() {
            pb.finish_and_clear();
        }
        self.splash = None;
    }

    /// `true` when the user dismissed the splash window.
    pub fn dismissed(&self) -> bool {
        self.splash
            .as_ref()
            .map(Splash::dismissed)
            .unwrap_or(false)
    }

    fn begin_wait(&mut self) {
        if self.silent {
            self.ensure_splash(localization::msg_starting());
            if let Some(splash) = &self.splash {
                splash.set_indeterminate();
                splash
                    .set_status(&localization::msg_starting_elapsed(0));
                splash.pump(0);
            }
        } else if let Some(pb) = self.console.take() {
            pb.finish_and_clear();
        } else {
            let pb = ProgressBar::new_spinner();
            pb.set_style(
                ProgressStyle::with_template("{spinner} {msg} [{elapsed_precise}]")
                    .expect("valid spinner template"),
            );
            pb.set_message(localization::msg_starting());
            pb.enable_steady_tick(Duration::from_millis(100));
            self.console = Some(pb);
        }
    }

    fn ensure_splash(&mut self, status: &str) {
        if self.splash.is_some() {
            return;
        }
        let icon_path = delivery::local_icon_path(&self.app);
        let icon = if icon_path.exists() {
            Some(icon_path.as_path())
        } else {
            None
        };
        self.splash = Splash::new(&self.app, &self.version, status, icon);
        debug!(
            "Splash created: {}",
            if self.splash.is_some() { "yes" } else { "no" }
        );
    }

    /// Pump messages (or sleep) and refresh the elapsed time once a second.
    fn tick(&mut self, ms: u32) {
        match &self.splash {
            Some(splash) => {
                if self.phase == Phase::Waiting
                    && self.last_status.elapsed() >= Duration::from_secs(1)
                {
                    self.last_status = Instant::now();
                    let secs = self.started.elapsed().as_secs();
                    splash.set_status(&localization::msg_starting_elapsed(secs));
                }
                splash.pump(ms);
            }
            None => thread::sleep(Duration::from_millis(ms as u64)),
        }
    }
}

impl CopyProgress for LaunchUi {
    fn set_len(&mut self, total: u64) {
        self.total = total;
        self.copied = 0;
        self.phase = Phase::Prefetch;

        if self.silent {
            self.ensure_splash(&localization::msg_preparing(&self.app, &self.version));
            if let Some(splash) = &self.splash {
                splash.set_progress(0, total);
                splash.pump(0);
            }
        } else {
            let pb = ProgressBar::new(total);
            pb.set_style(
                ProgressStyle::with_template(
                    "{msg} [{elapsed_precise}] [{wide_bar:.cyan/blue}] {pos}/{len}",
                )
                .expect("valid progress template"),
            );
            pb.set_message(localization::msg_preparing(&self.app, &self.version));
            pb.enable_steady_tick(Duration::from_millis(100));
            self.console = Some(pb);
        }
    }

    fn inc(&mut self) {
        self.copied += 1;
        if let Some(pb) = &self.console {
            pb.inc(1);
            pb.tick();
        }
        if let Some(splash) = &self.splash {
            splash.set_progress(self.copied, self.total);
            splash.pump(0);
        }
    }

    fn finish(&mut self) {
        if let Some(pb) = self.console.take() {
            pb.finish_and_clear();
        }
        if let Some(splash) = &self.splash {
            splash.set_indeterminate();
        }
        self.phase = Phase::Idle;
    }
}

/// `true` if the process owns a visible, non-owned top-level window with a
/// non-empty rectangle.
fn window_is_visible(pid: u32) -> bool {
    let mut ctx = WindowSearch { pid, found: false };
    unsafe {
        EnumWindows(Some(find_window), &mut ctx as *mut WindowSearch as LPARAM);
    }
    ctx.found
}

struct WindowSearch {
    pid: u32,
    found: bool,
}

unsafe extern "system" fn find_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam as *mut WindowSearch);
    if ctx.found {
        return 0;
    }

    let mut window_pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut window_pid);
    if window_pid != ctx.pid {
        return 1;
    }
    if IsWindowVisible(hwnd) == 0 {
        return 1;
    }
    if !GetWindow(hwnd, GW_OWNER).is_null() {
        return 1;
    }

    let mut rect: RECT = std::mem::zeroed();
    if GetWindowRect(hwnd, &mut rect) != 0
        && rect.right > rect.left
        && rect.bottom > rect.top
    {
        ctx.found = true;
        return 0;
    }
    1
}

/// Log the outcome of a successful wait (the caller raises errors itself).
pub fn report_started(app: &str, version: &str, elapsed: Duration) {
    info!(
        "Application '{}' version {} is up after {} ms",
        app,
        version,
        elapsed.as_millis()
    );
}
