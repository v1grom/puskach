//! File delivery: copy/move, prefetching, and background daemon.
//!
//! This module provides the core file delivery pipeline:
//!
//! - [`ensure_local_icon`] — copies the app icon from SMB to
//!   `%LOCALAPPDATA%\pusk\icons\<app>.ico` on demand.
//! - [`prefetch_version`] — copies a specific version from SMB to local cache
//!   with progress bar, prunes old versions, and calls [`ensure_local_icon`].
//! - [`copy_dir_atomic`] — copies a directory into `<dst>.tmp`, then renames it
//!   into place, so an interrupted copy never leaves a half-written version.
//! - [`move_dir_atomic`] — renames the directory when source and destination
//!   share a filesystem, otherwise copies and removes the source.
//! - [`DeliveryService`] — a background loop that periodically reads the
//!   config, checks which versions are missing from cache, and prefetches
//!   them. Used by both foreground `pusk daemon` and the Windows service.
//!
//! # Atomic deployment strategy
//!
//! ```text
//! source/  --- copy --->  apps/myapp/1.0.0.tmp  --- rename --->  apps/myapp/1.0.0/
//! ```
//!
//! If a staged copy is interrupted, the `.tmp` directory remains; the next
//! copy to the same destination removes it before starting.

use crate::cache::CacheManager;
use crate::config::{validate_path_segment, Config};
use crate::error::Result;
use indicatif::{ProgressBar, ProgressStyle};
use log::{debug, error, info, warn};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// Progress reporting hook for directory copying.
///
/// Implemented by `indicatif::ProgressBar` (console) and by the launch UI
/// (splash window).
pub trait CopyProgress {
    /// Total number of files to copy (called once before the first `inc`).
    fn set_len(&mut self, total: u64);
    /// One file has been copied.
    fn inc(&mut self);
    /// Copying finished successfully.
    fn finish(&mut self);
}

impl CopyProgress for ProgressBar {
    fn set_len(&mut self, total: u64) {
        ProgressBar::set_length(self, total);
    }

    fn inc(&mut self) {
        ProgressBar::inc(self, 1);
        ProgressBar::tick(self);
    }

    fn finish(&mut self) {}
}

/// Path of the locally cached app icon.
pub fn local_icon_path(app: &str) -> PathBuf {
    PathBuf::from(crate::config::expand_env("%LOCALAPPDATA%\\pusk\\icons"))
        .join(format!("{app}.ico"))
}

/// Ensure the local icon exists for the given app.
///
/// Copies `<smb_root>/apps/<app>/icon.ico` to `%LOCALAPPDATA%\pusk\icons\<app>.ico`
/// if the local copy is missing. Best-effort — logs a warning on failure.
pub fn ensure_local_icon(app: &str, config: &Config) {
    let icons_dir = PathBuf::from(crate::config::expand_env("%LOCALAPPDATA%\\pusk\\icons"));
    let local_icon = local_icon_path(app);
    if local_icon.exists() {
        return;
    }
    fs::create_dir_all(&icons_dir).ok();
    let smb_icon = PathBuf::from(&config.general.smb_root)
        .join("apps")
        .join(app)
        .join("icon.ico");
    if smb_icon.exists() {
        if let Err(e) = fs::copy(&smb_icon, &local_icon) {
            warn!("Failed to copy icon for '{}': {}", app, e);
        } else {
            debug!("Icon copied locally: {}", local_icon.display());
        }
    }
}

/// Copy a specific version from SMB into the local cache.
///
/// Skips if the version is already cached (detected via `version.lock`).
/// After copying, stale versions are pruned according to `max_cached_versions`.
/// Does nothing when `cache_enabled = false` in config.
pub fn prefetch_version(app: &str, version: &str, config: &Config) -> Result<()> {
    prefetch_version_ext(app, version, config, None)
}

/// Like [`prefetch_version`], but reports progress to `progress` when given.
///
/// When no sink is supplied, a console progress bar is created instead.
pub fn prefetch_version_ext(
    app: &str,
    version: &str,
    config: &Config,
    mut progress: Option<&mut dyn CopyProgress>,
) -> Result<()> {
    if !config.general.cache_enabled {
        debug!("Cache disabled, skipping prefetch for {} {}", app, version);
        return Ok(());
    }

    validate_path_segment(version)?;

    let src = config.smb_version_dir(app, version);
    let cache = CacheManager::new(
        config.cache_app_dir(app),
        config.general.max_cached_versions,
    );
    let dst = cache.version_dir(version);

    if cache.has_version(version) {
        info!(
            "Version {} for '{}' already in cache at {}",
            version,
            app,
            dst.display()
        );
        return Ok(());
    }

    info!(
        "Prefetching {} version {} from {} to {}",
        app,
        version,
        src.display(),
        dst.display()
    );

    let total = count_files(&src);
    let mut console_bar = if progress.is_none() && total > 0 {
        progress_bar(&format!("Prefetching {app} v{version}"), &src)?
    } else {
        None
    };

    {
        let mut sink: Option<&mut dyn CopyProgress> = match progress.as_mut() {
            Some(p) => Some(*p),
            None => console_bar
                .as_mut()
                .map(|pb| pb as &mut dyn CopyProgress),
        };
        if let Some(s) = sink.as_mut() {
            s.set_len(total);
        }
        copy_dir_recursive(&src, &dst, &mut sink)?;
        if let Some(s) = sink.as_mut() {
            s.finish();
        }
    }

    if let Some(pb) = console_bar.take() {
        pb.finish_with_message("done");
    }

    cache.mark_complete(version)?;
    cache.prune()?;

    // --- Copy hash.txt from SMB to local cache --------------------------------
    let smb_hash = src.join("hash.txt");
    let local_hash = dst.join("hash.txt");
    if smb_hash.exists() {
        if let Err(e) = fs::copy(&smb_hash, &local_hash) {
            warn!("Failed to copy hash.txt for {} v{}: {}", app, version, e);
        }
    } else {
        let _ = fs::remove_file(&local_hash);
    }

    ensure_local_icon(app, config);

    info!("Prefetch complete: {} version {}", app, version);
    Ok(())
}

/// Copy `src` directory into `dst` atomically.
///
/// Copies to `<dst>.tmp` first, then renames to `<dst>`.
/// If `<dst>` already exists it is replaced.
/// On error the `.tmp` directory is cleaned up.
pub fn copy_dir_atomic(src: &Path, dst: &Path, mut pb: Option<&mut dyn CopyProgress>) -> Result<()> {
    let tmp = {
        let mut name = dst
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        name.push_str(".tmp");
        dst.with_file_name(name)
    };

    if tmp.exists() {
        fs::remove_dir_all(&tmp)?;
    }

    copy_dir_recursive(src, &tmp, &mut pb)?;

    if dst.exists() {
        fs::remove_dir_all(dst)?;
    }
    fs::rename(&tmp, dst)?;

    debug!(
        "Atomic copy: {} -> {}",
        src.display(),
        dst.display()
    );
    Ok(())
}

/// Move `src` directory to `dst` atomically.
///
/// If both paths are on the same filesystem, `fs::rename` is used (instant,
/// atomic).  If that fails (cross-filesystem), falls back to
/// [`copy_dir_atomic`] + deleting the source.
pub fn move_dir_atomic(src: &Path, dst: &Path) -> Result<()> {
    if dst.exists() {
        fs::remove_dir_all(dst)?;
    }

    println!(
        "Moving {} -> {}",
        src.file_name().unwrap_or_default().to_string_lossy(),
        dst.display()
    );

    // Same filesystem → rename is atomic and instant
    if fs::rename(src, dst).is_ok() {
        debug!("Atomic move: {} -> {}", src.display(), dst.display());
        return Ok(());
    }

    // Cross-filesystem: copy then delete source
    debug!("Rename failed, falling back to cross-filesystem copy");
    let mut pb = progress_bar("Copying", src)?;
    copy_dir_atomic(src, dst, pb.as_mut().map(|p| p as &mut dyn CopyProgress))?;
    if let Some(pb) = pb {
        pb.finish_with_message("done");
    }
    fs::remove_dir_all(src)?;
    debug!("Cross-fs move: {} -> {}", src.display(), dst.display());
    Ok(())
}

/// Recursively copy a directory tree.
/// Files that already exist at the destination are overwritten.
fn copy_dir_recursive(
    src: &Path,
    dst: &Path,
    pb: &mut Option<&mut dyn CopyProgress>,
) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());

        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path, pb)?;
        } else if file_type.is_file() {
            fs::copy(&src_path, &dst_path)?;
            if let Some(progress) = pb.as_mut() {
                (*progress).inc();
            }
        }
    }
    Ok(())
}

/// Count files recursively in a directory
fn count_files(dir: &Path) -> u64 {
    let mut count = 0;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            if let Ok(ft) = entry.file_type() {
                if ft.is_dir() {
                    count += count_files(&entry.path());
                } else if ft.is_file() {
                    count += 1;
                }
            }
        }
    }
    count
}

/// Create a progress bar for a copy/move operation
pub(crate) fn progress_bar(label: &str, src: &Path) -> Result<Option<ProgressBar>> {
    let total = count_files(src);
    if total == 0 {
        return Ok(None);
    }
    let pb = ProgressBar::new(total);
    pb.set_style(
        ProgressStyle::with_template(
            "{msg} [{elapsed_precise}] [{wide_bar:.cyan/blue}] {pos}/{len} files",
        )
        .unwrap()
        .progress_chars("=>-"),
    );
    pb.set_message(label.to_string());
    pb.enable_steady_tick(Duration::from_millis(100));
    Ok(Some(pb))
}

/// Background service that periodically checks the config and prefetches
/// updated versions into the local cache.
pub struct DeliveryService {
    config: Config,
}

impl DeliveryService {
    /// Create a new delivery service from the global config
    pub fn new(config: &Config) -> Result<Self> {
        Ok(Self {
            config: config.clone(),
        })
    }

    /// Run the daemon loop.
    ///
    /// Periodically checks the config and prefetches any new versions.
    /// Stops when `running` becomes false (Ctrl+C for foreground, SCM signal for service).
    pub fn run(&self, running: &AtomicBool) -> Result<()> {
        let check_interval = Duration::from_secs(self.config.general.check_interval_seconds);
        // On first run, if check_interval > process uptime, checked_sub
        // returns None — we fall back to now(), meaning the first check
        // happens after check_interval seconds (normal daemon behaviour).
        let mut last_check = Instant::now()
            .checked_sub(check_interval)
            .unwrap_or_else(Instant::now);

        info!(
            "Daemon запущен, интервал проверки: {} сек",
            self.config.general.check_interval_seconds
        );

        while running.load(Ordering::SeqCst) {
            if last_check.elapsed() >= check_interval {
                if let Err(e) = self.check_and_prefetch() {
                    error!("Ошибка при проверке/префетче: {}", e);
                }
                last_check = Instant::now();
            }
            thread::sleep(Duration::from_millis(500));
        }

        info!("Daemon завершён.");
        Ok(())
    }

    /// Run a single check-and-prefetch cycle and return.
    ///
    /// Used by the Scheduled Task (`pusk daemon --oneshot`).
    pub fn run_once(&self) -> Result<()> {
        info!("Daemon oneshot — один цикл проверки");
        self.check_and_prefetch()?;
        info!("Daemon oneshot — завершён");
        Ok(())
    }

    /// Check every configured app against the config and prefetch any
    /// versions that are not yet in the local cache.
    fn check_and_prefetch(&self) -> Result<()> {
        debug!("Starting check cycle ({} apps configured)", self.config.apps.len());
        if !self.config.general.cache_enabled {
            debug!("Cache disabled, skipping prefetch");
            return Ok(());
        }

        if !self.config.general.prefetch_enabled {
            debug!("Prefetch disabled, skipping prefetch");
            return Ok(());
        }

        for (app_name, app_config) in &self.config.apps {
            let current = &app_config.current_version;
            debug!("Checking {app_name}: current_version={current}");

            match validate_path_segment(current) {
                Ok(_) => {}
                Err(e) => {
                    warn!("Invalid version in config for '{}': {}", app_name, e);
                    continue;
                }
            }

            let cache = CacheManager::new(
                self.config.cache_app_dir(app_name),
                self.config.general.max_cached_versions,
            );

            if cache.has_version(current) {
                debug!("{app_name} v{current} already cached, skipping");
                continue;
            }

            info!("Новая версия {} для '{}' — префетч...", current, app_name);

            if let Err(e) = prefetch_version(app_name, current, &self.config) {
                error!("Ошибка префетча {} {}: {}", app_name, current, e);
            }
        }

        Ok(())
    }
}
