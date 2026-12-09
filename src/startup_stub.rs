//! Non-Windows stubs for the startup wait UI.
//!
//! `pusk` runs on Windows only. These stubs keep the crate compiling on other
//! platforms for checks, documentation and publishing; the binary exits with a
//! clear error before any command is executed.

use std::process::Child;
use std::time::Duration;

use log::info;

use crate::config::Config;
use crate::error::Result;
use crate::launcher::LaunchSource;

/// Result of waiting for the application window.
#[derive(Debug, PartialEq, Eq)]
pub enum WaitOutcome {
    Started,
    Dismissed,
    Timeout,
    Exited(i32),
}

/// User interface for one launch operation.
pub struct LaunchUi {
    app: String,
    version: String,
}

impl LaunchUi {
    pub fn new(app: &str, version: &str) -> Self {
        Self {
            app: app.to_string(),
            version: version.to_string(),
        }
    }

    /// Copy the current version into the local cache, reporting progress.
    pub fn prefetch(&mut self, config: &Config) -> Result<()> {
        crate::delivery::prefetch_version_ext(&self.app, &self.version, config, None)
    }

    /// Stop showing prefetch progress; used when prefetching failed.
    pub fn prefetch_failed(&mut self) {}

    /// Waiting for a window is a Windows feature; nothing to do here.
    pub fn wait(
        &mut self,
        _child: &mut Child,
        _source: LaunchSource,
        _timeout: Duration,
    ) -> WaitOutcome {
        WaitOutcome::Started
    }

    pub fn close(&mut self) {}

    pub fn dismissed(&self) -> bool {
        false
    }
}

/// Log the outcome of a successful wait.
pub fn report_started(app: &str, version: &str, elapsed: Duration) {
    info!(
        "Application '{}' version {} is up after {} ms",
        app,
        version,
        elapsed.as_millis()
    );
}
