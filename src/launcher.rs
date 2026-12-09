//! Application launcher with cache-first resolution.
//!
//! The launcher implements a two-tier resolution strategy:
//!
//! 1. **Local cache** (if `cache_enabled` in config): checks for a
//!    `version.lock` marker in `%LOCALAPPDATA%\pusk\cache\<app>\<version>\`
//!    and runs the cached executable.
//! 2. **SMB fallback**: if the cache is disabled, not populated, or the
//!    cached exe cannot be spawned (e.g. blocked by AppLocker), the launcher
//!    falls back to running the exe directly from the SMB share.
//!
//! The fallback is automatic — if `Command::spawn` returns
//! `ErrorKind::PermissionDenied` from the cache path, the launcher retries
//! from the SMB path without user intervention.
//!
//! # Optional startup wait
//!
//! With `wait_for_start = true` (or `pusk launch <app> --wait`) the launcher
//! stays alive until the spawned application shows a visible window, printing
//! a spinner (console) or showing a splash (shortcut launches). The wait also
//! captures early process failures: if the application exits with a non-zero
//! code before its window appears, the user gets an error instead of silence.
//!
//! # On-launch prefetch
//!
//! With `prefetch_on_launch = true`, a version missing from the local cache is
//! copied to it before launching, with progress reporting. This avoids the
//! slow page-in directly from SMB on every first launch of a version.
//!
//! # Windows process flags
//!
//! The spawned process uses `CREATE_NEW_CONSOLE` (`0x00000010`) so console
//! applications get their own window and Ctrl+C in the launching terminal does
//! not reach the child.

use crate::cache::CacheManager;
use crate::config::{validate_path_segment, AppConfig, Config};
use crate::delivery;
use crate::error::{Result, UpdaterError};
use crate::startup::{self, LaunchUi, WaitOutcome};
use log::{debug, info, warn};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// Where the application was started from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchSource {
    Cache,
    Smb,
}

/// Launch an application from the local cache or, as a fallback, directly from
/// the SMB share.
///
/// Resolution order:
///   1. Local cache (if `cache_enabled` in config)
///      → if spawn fails with permission denied → 2
///   2. SMB share (always available as fallback when cache is used)
///
/// If `cache_enabled = false` in config, only SMB is tried.
///
/// `extra_args` are appended after the app's configured `args` for this run only.
/// `wait` overrides `general.wait_for_start` for this run (`None` = use config).
pub fn launch_app(
    app: &str,
    version: &str,
    config: &Config,
    extra_args: &[String],
    wait: Option<bool>,
) -> Result<()> {
    debug!("launch_app: app={app}, version={version}");
    let app_config = config.get_app(app)?;

    let mut args = app_config.args.clone();
    args.extend_from_slice(extra_args);

    validate_path_segment(version)?;

    let smb_dir = config.smb_version_dir(app, version);
    debug!("SMB dir: {}", smb_dir.display());
    if !smb_dir.exists() {
        return Err(UpdaterError::Launch(format!(
            "Version '{}' for '{}' not deployed: {} does not exist.\n\
             Deploy it with: pusk init {} --version {}",
            version,
            app,
            smb_dir.display(),
            app,
            version
        )));
    }

    delivery::ensure_local_icon(app, config);

    let wait = wait.unwrap_or(config.general.wait_for_start);
    let mut ui = LaunchUi::new(app, version);
    let outcome = launch_inner(app, version, config, app_config, &args, wait, &mut ui);
    // Always close the splash before the caller may show an error dialog.
    ui.close();
    outcome
}

/// Resolution, optional prefetch, spawn and (optionally) startup wait.
fn launch_inner(
    app: &str,
    version: &str,
    config: &Config,
    app_config: &AppConfig,
    args: &[String],
    wait: bool,
    ui: &mut LaunchUi,
) -> Result<()> {
    // 1. Optional on-launch prefetch (gives the user progress feedback and
    //    makes subsequent launches run from local disk).
    if config.general.cache_enabled && config.general.prefetch_on_launch {
        let cache = CacheManager::new(
            config.cache_app_dir(app),
            config.general.max_cached_versions,
        );
        if !cache.has_version(version) {
            info!(
                "Version {} of '{}' is not cached — prefetching on launch",
                version, app
            );
            if let Err(e) = ui.prefetch(config) {
                warn!("On-launch prefetch failed: {}", e);
                ui.prefetch_failed();
            }
        }
    }

    // 2. Choose the executable to run.
    let (cache_exe, smb_exe) = resolve_candidate_paths(app, version, config, app_config);
    let use_cache = config.general.cache_enabled && cache_exe.exists();
    debug!(
        "Cache exe: {} (exists={})",
        cache_exe.display(),
        cache_exe.exists()
    );
    debug!("SMB exe: {} (exists={})", smb_exe.display(), smb_exe.exists());
    debug!("use_cache: {use_cache}");

    let mut source = LaunchSource::Smb;
    let smb_dir = config.smb_version_dir(app, version);
    let cache_fresh = use_cache && !cache_is_stale(app, smb_dir.as_path(), &cache_exe);
    let (exe, mut child) = if cache_fresh {
        info!(
            "Launching {} version {} from cache: {}",
            app,
            version,
            cache_exe.display()
        );
        match try_spawn(&cache_exe, args) {
            Ok(child) => {
                source = LaunchSource::Cache;
                (cache_exe, child)
            }
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                warn!(
                    "Execution blocked from cache (PermissionDenied), falling back to SMB: {}",
                    smb_exe.display()
                );
                (smb_exe.clone(), spawn_from_smb(&smb_exe, args, app, version)?)
            }
            Err(e) => {
                return Err(UpdaterError::Launch(format!(
                    "Failed to spawn {}: {}",
                    cache_exe.display(),
                    e
                )));
            }
        }
    } else {
        if use_cache {
            warn!("{}", crate::localization::warn_cache_stale(app, version));
        }
        (smb_exe.clone(), spawn_from_smb(&smb_exe, args, app, version)?)
    };

    // 3. Optional wait until the application is actually up.
    if wait && is_gui_executable(&exe) {
        let timeout = Duration::from_secs(config.general.startup_timeout_seconds);
        let started = std::time::Instant::now();
        match ui.wait(&mut child, source, timeout) {
            WaitOutcome::Started => {
                startup::report_started(app, version, started.elapsed());
            }
            WaitOutcome::Dismissed => {
                debug!("Startup wait dismissed by user");
            }
            WaitOutcome::Timeout => {
                warn!(
                    "{}",
                    crate::localization::warn_start_timeout(
                        app,
                        config.general.startup_timeout_seconds
                    )
                );
            }
            WaitOutcome::Exited(code) => {
                return Err(UpdaterError::Launch(
                    crate::localization::err_app_exited(app, code),
                ));
            }
        }
    } else {
        // The child is intentionally not waited for: pusk exits immediately.
        drop(child);
    }

    Ok(())
}

/// Spawn the executable from the SMB share with a consistent error message.
fn spawn_from_smb(
    smb_exe: &PathBuf,
    args: &[String],
    app: &str,
    version: &str,
) -> Result<Child> {
    if !smb_exe.exists() {
        return Err(UpdaterError::Launch(format!(
            "Executable not found in version '{}' for '{}': {}",
            version,
            app,
            smb_exe.display()
        )));
    }
    info!(
        "Launching {} version {} from SMB: {}",
        app,
        version,
        smb_exe.display()
    );
    try_spawn(smb_exe, args).map_err(|e| {
        UpdaterError::Launch(format!(
            "Failed to spawn {} from SMB: {}",
            smb_exe.display(),
            e
        ))
    })
}

/// Resolve candidate exe paths: cache (if applicable) and SMB
fn resolve_candidate_paths(
    app: &str,
    version: &str,
    config: &Config,
    app_config: &AppConfig,
) -> (PathBuf, PathBuf) {
    let smb = config.smb_version_dir(app, version).join(&app_config.exe_name);
    let cache = config
        .cache_version_dir(app, version)
        .join(&app_config.exe_name);
    (cache, smb)
}

/// Attempt to spawn the given executable.
/// Returns `io::Error` on failure so callers can inspect the error kind.
fn try_spawn(exe: &PathBuf, args: &[String]) -> std::result::Result<Child, io::Error> {
    debug!("Spawning: {} {:?}", exe.display(), args);
    let mut cmd = Command::new(exe);
    cmd.args(args);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::null());
    cmd.stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x00000010);
    }

    let child = cmd.spawn()?;
    debug!("Spawned PID: {} from {}", child.id(), exe.display());
    Ok(child)
}

/// Whether the target executable is a GUI application (as opposed to a
/// console program, for which waiting for a window makes no sense).
///
/// Reads only the first 4 KiB of the PE image, so this stays cheap even for
/// executables served over SMB. Missing or unreadable files are treated as GUI.
fn is_gui_executable(path: &Path) -> bool {
    use std::io::Read;

    let mut header = Vec::with_capacity(4096);
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return true,
    };
    if file.take(4096).read_to_end(&mut header).is_err() {
        return true;
    }
    let bytes = &header[..];

    if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" {
        return true;
    }
    let e_lfanew = u32::from_le_bytes([bytes[0x3C], bytes[0x3D], bytes[0x3E], bytes[0x3F]]) as usize;
    // PE signature (4) + COFF header (20) + Subsystem offset (68).
    let subsystem_offset = e_lfanew + 4 + 20 + 68;
    if subsystem_offset + 2 > bytes.len() {
        return true;
    }
    let subsystem = u16::from_le_bytes([bytes[subsystem_offset], bytes[subsystem_offset + 1]]);
    // IMAGE_SUBSYSTEM_WINDOWS_CUI == 3; everything else is treated as GUI.
    subsystem != 3
}

/// Check whether the cached executable is stale (hash differs from SMB).
///
/// Reads `hash.txt` from both the local cache and the SMB share. If either
/// file is missing, the cache is assumed fresh and `false` is returned.
fn cache_is_stale(app: &str, smb_dir: &Path, cache_exe: &Path) -> bool {
    let cache_hash = cache_exe.with_file_name("hash.txt");
    let smb_hash = smb_dir.join("hash.txt");

    if !cache_hash.exists() || !smb_hash.exists() {
        return false;
    }

    let local = match std::fs::read_to_string(&cache_hash) {
        Ok(s) => s,
        Err(e) => {
            debug!("Failed to read local hash.txt for '{}': {}", app, e);
            return false;
        }
    };
    let remote = match std::fs::read_to_string(&smb_hash) {
        Ok(s) => s,
        Err(e) => {
            debug!("Failed to read SMB hash.txt for '{}': {}", app, e);
            return false;
        }
    };

    local.trim() != remote.trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system_exe(name: &str) -> Option<PathBuf> {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
        let path = Path::new(&root).join("System32").join(name);
        path.exists().then_some(path)
    }

    #[test]
    fn detects_console_subsystem() {
        // cmd.exe is a console application: waiting for its window is useless.
        if let Some(cmd) = system_exe("cmd.exe") {
            assert!(!is_gui_executable(&cmd));
        }
    }

    #[test]
    fn detects_gui_subsystem() {
        if let Some(notepad) = system_exe("notepad.exe") {
            assert!(is_gui_executable(&notepad));
        }
    }

    #[test]
    fn missing_file_is_treated_as_gui() {
        assert!(is_gui_executable(Path::new("definitely-not-here.exe")));
    }

    #[test]
    fn garbage_file_is_treated_as_gui() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("junk.exe");
        std::fs::write(&path, b"not a PE file").unwrap();
        assert!(is_gui_executable(&path));
    }
}
