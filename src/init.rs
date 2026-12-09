//! Application initialization and deployment.
//!
//! This module implements the `pusk init <APP>` command (first-time setup)
//! and the `pusk deploy <APP>` command (subsequent version updates).
//!
//! # `pusk init`
//!
//! 1. Resolves the source directory (local path or `--file` argument).
//! 2. Extracts the version from PE metadata via `pelite` (or uses `--version`).
//! 3. Creates or merges `pusk.toml` using `toml_edit` (preserves comments).
//! 4. Copies/moves the source directory to `smb_root/apps/<app>/<version>/`.
//! 5. Extracts the application icon from PE resources and saves it as
//!    `apps/<app>/icon.ico`.
//!
//! # `pusk deploy`
//!
//! 1. Resolves the source directory.
//! 2. Extracts the version.
//! 3. Verifies the app is registered in `pusk.toml`.
//! 4. Copies/moves to SMB and updates `current_version`.
//! 5. Re-extracts the icon.
//!
//! Also provides [`remove_app`] and [`remove_all`] for tearing down deployments.
//!
//! # Path safety
//!
//! Application names and version strings are validated by
//! `validate_path_segment` to prevent path traversal attacks.

use crate::config::{validate_path_segment, Config};
use crate::delivery::{copy_dir_atomic, move_dir_atomic, progress_bar};
use crate::error::{Result, UpdaterError};
use log::{debug, info, warn};
use std::fs;
use std::path::{Path, PathBuf};

/// Options controlling the init + deploy operation.
pub struct InitOptions {
    /// Application name (key in `[apps.X]`)
    pub app: String,
    /// Optional path to the exe file.
    /// When set, the deploy source is the parent directory of this file.
    /// When not set, defaults to `<pusk_dir>/<app>/<app>.exe`.
    pub file: Option<PathBuf>,
    /// Optional path to a directory to deploy directly (mutually exclusive with `file`).
    pub dir: Option<PathBuf>,
    /// Override smb_root (default: pusk.exe parent dir)
    pub smb_root: Option<String>,
    /// Path to `pusk.toml` (default: `<pusk_dir>/pusk.toml`)
    pub output: Option<PathBuf>,
    /// Manual version override
    pub version: Option<String>,
    /// Force overwrite of existing app config + redeploy same version
    pub force: bool,
    /// Copy instead of move (keep source directory)
    pub copy: bool,
    /// Launch args to persist in `[apps.X].args` (`None` = leave untouched)
    pub args: Option<Vec<String>>,
}

/// Main entry point for `pusk init <APP>`.
///
/// 1. Locates the source directory containing the application.
/// 2. Extracts version from PE metadata (or uses `--version`).
/// 3. Merges/creates `pusk.toml` (preserves comments via `toml_edit`).
/// 4. Moves the source directory to `smb_root/apps/<app>/<ver>/`.
pub fn init_app(opts: InitOptions) -> Result<()> {
    info!("Initializing '{}' (copy={}, force={})", opts.app, opts.copy, opts.force);
    let pusk_dir = crate::pusk_directory()?;
    debug!("pusk directory: {}", pusk_dir.display());

    // --- 1. Resolve source -------------------------------------------------
    let (source_dir, exe_path) = resolve_source(&opts, &pusk_dir)?;
    debug!("Source dir: {}", source_dir.display());
    debug!("Exe path: {}", exe_path.display());

    // --- 2. Extract or use version -----------------------------------------
    let version = match &opts.version {
        Some(v) => {
            let v = normalize_version(v);
            debug!("Using manual version override: {v}");
            v
        }
        None => {
            let v = extract_pe_version(&exe_path)?;
            debug!("Extracted version from PE: {v}");
            v
        }
    };

    validate_path_segment(&opts.app)?;
    validate_path_segment(&version)?;

    // --- 3. Determine paths ------------------------------------------------
    let output_path = opts
        .output
        .clone()
        .unwrap_or_else(|| pusk_dir.join("pusk.toml"));

    let smb_root = opts
        .smb_root
        .clone()
        .unwrap_or_else(|| pusk_dir.to_string_lossy().into_owned());

    // --- 4. Merge / create pusk.toml ---------------------------------------
    let exe_name = exe_path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();

    let mut config = upsert_config(
        &output_path,
        &opts.app,
        &exe_name,
        &smb_root,
        opts.args.as_deref(),
        opts.force,
    )?;

    // --- 5. Deploy to SMB ---------------------------------------------------
    let target_dir = config.smb_version_dir(&opts.app, &version);
    if target_dir.exists() {
        if !opts.force {
            return Err(UpdaterError::VersionAlreadyDeployed(
                opts.app.clone(),
                version,
            ));
        }
        info!("Force-redeploying {} v{}...", opts.app, version);
        fs::remove_dir_all(&target_dir)?;
    }

    info!("Deploying {} v{} -> {}", opts.app, version, target_dir.display());
    if opts.copy {
        let mut pb = progress_bar("Copying", &source_dir)?;
        copy_dir_atomic(
            &source_dir,
            &target_dir,
            pb.as_mut().map(|p| p as &mut dyn crate::delivery::CopyProgress),
        )?;
        if let Some(pb) = pb {
            pb.finish_with_message("done");
        }
    } else {
        move_dir_atomic(&source_dir, &target_dir)?;
    }

    // --- 6. Write hash file ------------------------------------------------
    let exe_in_target = target_dir.join(&exe_name);
    if let Ok(hash) = crate::hash::file_hash(&exe_in_target)
        && let Err(e) = std::fs::write(target_dir.join("hash.txt"), &hash)
    {
        warn!("Failed to write hash.txt for '{}': {}", opts.app, e);
    }

    // --- 7. Update current_version in config --------------------------------
    config.set_current(&opts.app, &version);
    config.save(&output_path)?;
    info!("Updated config: {} -> v{}", opts.app, version);

    // --- 7. Extract icon -----------------------------------------------------
    let app_smb_dir = PathBuf::from(&config.general.smb_root).join("apps").join(&opts.app);
    fs::create_dir_all(&app_smb_dir).ok();
    let icon_path = app_smb_dir.join("icon.ico");
    if let Err(e) = extract_icon(&target_dir.join(&exe_name), &icon_path) {
        warn!("Failed to extract icon for '{}': {}", opts.app, e);
    } else if icon_path.exists() {
        debug!("Icon extracted: {}", icon_path.display());
    }

    // --- 8. Report ----------------------------------------------------------
    println!("{}", crate::localization::msg_app_initialized(&opts.app));
    println!("  Config : {}", output_path.display());
    println!("  Version: {}", version);
    println!("  SMB    : {}", target_dir.display());
    println!("  Run    : pusk launch {}", opts.app);

    Ok(())
}

/// Options for deploying a new version of an already-registered app.
pub struct DeployOptions {
    /// Application name (must exist in pusk.toml)
    pub app: String,
    /// Optional path to the new exe file
    pub file: Option<PathBuf>,
    /// Optional path to a directory to deploy directly (mutually exclusive with `file`).
    pub dir: Option<PathBuf>,
    /// Manual version override
    pub version: Option<String>,
    /// Copy instead of move
    pub copy: bool,
    /// Force redeploy even if version already exists on SMB
    pub force: bool,
    /// Launch args to persist in `[apps.X].args` (`None` = leave untouched)
    pub args: Option<Vec<String>>,
}

/// Deploy a new version of an already-registered application.
///
/// Unlike [`init_app`], this does not create config entries — it only
/// copies/moves files to the SMB share and updates `current_version`.
pub fn deploy_version(opts: DeployOptions) -> Result<()> {
    info!("Deploying new version of '{}' (copy={})", opts.app, opts.copy);
    let pusk_dir = crate::pusk_directory()?;
    debug!("pusk directory: {}", pusk_dir.display());

    // --- 1. Resolve source -------------------------------------------------
    let (source_dir, exe_path) = resolve_deploy_source(&opts, &pusk_dir)?;
    debug!("Source dir: {}", source_dir.display());
    debug!("Exe path: {}", exe_path.display());

    // --- 2. Extract or use version -----------------------------------------
    let version = match &opts.version {
        Some(v) => {
            let v = normalize_version(v);
            debug!("Using manual version override: {v}");
            v
        }
        None => {
            let v = extract_pe_version(&exe_path)?;
            debug!("Extracted version from PE: {v}");
            v
        }
    };

    validate_path_segment(&opts.app)?;
    validate_path_segment(&version)?;

    // --- 3. Load config ----------------------------------------------------
    let output_path = pusk_dir.join("pusk.toml");
    let config = Config::load(&output_path)?;

    if !config.apps.contains_key(&opts.app) {
        return Err(UpdaterError::AppNotRegistered(opts.app.clone()));
    }

    // --- 4. Deploy to SMB ---------------------------------------------------
    let target_dir = config.smb_version_dir(&opts.app, &version);
    if target_dir.exists() {
        if !opts.force {
            return Err(UpdaterError::VersionAlreadyDeployed(
                opts.app.clone(),
                version,
            ));
        }
        info!("Force-redeploying {} v{}...", opts.app, version);
        fs::remove_dir_all(&target_dir)?;
    }

    info!("Deploying {} v{} -> {}", opts.app, version, target_dir.display());
    if opts.copy {
        let mut pb = progress_bar("Copying", &source_dir)?;
        copy_dir_atomic(
            &source_dir,
            &target_dir,
            pb.as_mut().map(|p| p as &mut dyn crate::delivery::CopyProgress),
        )?;
        if let Some(pb) = pb {
            pb.finish_with_message("done");
        }
    } else {
        move_dir_atomic(&source_dir, &target_dir)?;
    }

    // --- 5. Write hash file ------------------------------------------------
    let exe_file_name = exe_path.file_name().unwrap_or_default();
    let exe_in_target = target_dir.join(exe_file_name);
    if let Ok(hash) = crate::hash::file_hash(&exe_in_target)
        && let Err(e) = std::fs::write(target_dir.join("hash.txt"), &hash)
    {
        warn!("Failed to write hash.txt for '{}': {}", opts.app, e);
    }

    // --- 6. Update current_version in config --------------------------------
    let mut config = config;
    config.set_current(&opts.app, &version);
    if let Some(args) = &opts.args
        && let Some(app_config) = config.apps.get_mut(&opts.app)
    {
        app_config.args = args.clone();
    }
    config.save(&output_path)?;
    info!("Updated config: {} -> v{}", opts.app, version);

    // --- 6. Extract icon -----------------------------------------------------
    let app_smb_dir = PathBuf::from(&config.general.smb_root).join("apps").join(&opts.app);
    fs::create_dir_all(&app_smb_dir).ok();
    let icon_path = app_smb_dir.join("icon.ico");
    if let Err(e) = extract_icon(&target_dir.join(exe_path.file_name().unwrap_or_default()), &icon_path) {
        warn!("Failed to extract icon for '{}': {}", opts.app, e);
    } else if icon_path.exists() {
        debug!("Icon extracted: {}", icon_path.display());
    }

    // --- 7. Report ----------------------------------------------------------
    println!("{}", crate::localization::msg_deploy_version(&opts.app, &version));
    println!("  Version: {}", version);
    println!("  SMB    : {}", target_dir.display());
    println!("  Run    : pusk launch {}", opts.app);

    Ok(())
}

/// Resolve the source directory and exe path for deploy.
fn resolve_deploy_source(opts: &DeployOptions, pusk_dir: &Path) -> Result<(PathBuf, PathBuf)> {
    if let Some(ref dir) = opts.dir {
        let source_dir = resolve_path(dir);
        if !source_dir.exists() || !source_dir.is_dir() {
            return Err(UpdaterError::FileNotFound(source_dir.clone()));
        }
        let exe = source_dir.join(format!("{}.exe", opts.app));
        if !exe.exists() {
            if opts.version.is_some() {
                let fake_exe = source_dir.join(format!("{}.exe", opts.app));
                return Ok((source_dir, fake_exe));
            }
            return Err(UpdaterError::FileNotFound(exe));
        }
        return Ok((source_dir, exe));
    }

    if let Some(ref file) = opts.file {
        let exe = resolve_path(file);
        if !exe.exists() {
            return Err(UpdaterError::FileNotFound(exe));
        }
        let dir = exe.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        return Ok((dir, exe));
    }

    let source_dir = pusk_dir.join(&opts.app);
    let exe = source_dir.join(format!("{}.exe", opts.app));

    if !source_dir.exists() {
        return Err(UpdaterError::FileNotFound(source_dir.clone()));
    }

    if !exe.exists() {
        return Err(UpdaterError::FileNotFound(exe.clone()));
    }

    Ok((source_dir, exe))
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Extract icon from a PE executable and save it as ICO.
///
/// Uses `pelite` to read the RT_GROUP_ICON resource directly from the
/// PE file, then reassembles it as a standard ICO file via
/// [`GroupResource::write`]. On failure, logs a warning and returns
/// `Ok(())` — icon extraction is best-effort.
fn extract_icon(exe_path: &Path, icon_path: &Path) -> Result<()> {
    debug!("Extracting icon from PE: {} -> {}", exe_path.display(), icon_path.display());

    use pelite::pe64::{Pe, PeFile};

    let map = pelite::FileMap::open(exe_path).map_err(|e| {
        warn!("Failed to open PE file for icon extraction: {}", e);
        UpdaterError::FileAccess(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("Cannot open {}: {e}", exe_path.display()),
        ))
    })?;

    let pe = PeFile::from_bytes(&map).map_err(|e| {
        warn!("Failed to parse PE file for icon extraction: {}", e);
        UpdaterError::Config(format!("Invalid PE file: {e}"))
    })?;

    let res = pe.resources().map_err(|e| {
        warn!("Failed to read PE resources: {}", e);
        UpdaterError::Config(format!("Cannot read PE resources: {e}"))
    })?;

    // Iterate over group icons — take the first one
    let (_name, group) = res.icons()
        .filter_map(|r| r.ok())
        .next()
        .ok_or_else(|| {
            warn!("No group icon resource found in PE");
            UpdaterError::Config("No icon resource found".into())
        })?;

    let entries = group.entries();
    if entries.is_empty() {
        warn!("Icon group has no entries");
        return Ok(());
    }

    // Use pelite's built-in write method to reassemble the ICO file
    let mut ico_buf = Vec::new();
    group.write(&mut ico_buf).map_err(|e| {
        warn!("Failed to reassemble ICO data: {}", e);
        UpdaterError::Config(format!("Failed to write ICO: {e}"))
    })?;

    fs::write(icon_path, &ico_buf).map_err(|e| {
        warn!("Failed to write ICO file: {}", e);
        UpdaterError::FileAccess(e)
    })?;

    debug!("Icon extracted: {} ({} entries)", icon_path.display(), entries.len());
    Ok(())
}

/// Resolve the source directory and exe path.
fn resolve_source(opts: &InitOptions, pusk_dir: &Path) -> Result<(PathBuf, PathBuf)> {
    if let Some(ref dir) = opts.dir {
        let source_dir = resolve_path(dir);
        if !source_dir.exists() || !source_dir.is_dir() {
            return Err(UpdaterError::FileNotFound(source_dir.clone()));
        }
        let exe = source_dir.join(format!("{}.exe", opts.app));
        if !exe.exists() {
            if opts.version.is_some() {
                // --version specified, use dir as source, no exe needed
                let fake_exe = source_dir.join(format!("{}.exe", opts.app));
                return Ok((source_dir, fake_exe));
            }
            return Err(UpdaterError::FileNotFound(exe));
        }
        return Ok((source_dir, exe));
    }

    if let Some(ref file) = opts.file {
        let exe = resolve_path(file);
        if !exe.exists() {
            return Err(UpdaterError::FileNotFound(exe));
        }
        let dir = exe.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        return Ok((dir, exe));
    }

    let source_dir = pusk_dir.join(&opts.app);
    let exe = source_dir.join(format!("{}.exe", opts.app));

    if !source_dir.exists() {
        return Err(UpdaterError::FileNotFound(source_dir.clone()));
    }

    if !exe.exists() {
        return Err(UpdaterError::FileNotFound(exe));
    }

    Ok((source_dir, exe))
}

/// Resolve a path relative to CWD (for `--file`).
fn resolve_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    }
}

/// Extract version from PE metadata via `pelite`.
fn extract_pe_version(path: &Path) -> Result<String> {
    use pelite::pe64::{Pe, PeFile};

    let map = pelite::FileMap::open(path)
        .map_err(|_| UpdaterError::VersionInfoMissing(path.to_path_buf()))?;
    let pe = PeFile::from_bytes(&map)
        .map_err(|_| UpdaterError::VersionInfoMissing(path.to_path_buf()))?;
    let res = pe
        .resources()
        .map_err(|_| UpdaterError::VersionInfoMissing(path.to_path_buf()))?;
    let vi = res
        .version_info()
        .map_err(|_| UpdaterError::VersionInfoMissing(path.to_path_buf()))?;
    let fixed = vi
        .fixed()
        .ok_or_else(|| UpdaterError::VersionInfoMissing(path.to_path_buf()))?;

    let ver = fixed.dwProductVersion;
    let major = ver.Major;
    let minor = ver.Minor;
    let patch = ver.Patch;
    let build = ver.Build;

    let ver = if build > 0 {
        format!("{major}.{minor}.{patch}.{build}")
    } else {
        format!("{major}.{minor}.{patch}")
    };

    Ok(ver)
}

/// Strip leading `v`, convert `,` separators to `.`, trim whitespace.
fn normalize_version(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('v')
        .trim_start_matches('V')
        .replace(',', ".")
        .trim()
        .to_string()
}

/// Insert or update an `[apps.<app>]` section in `pusk.toml`.
///
/// When the config file exists it is parsed via `toml_edit` (comments
/// preserved).  If the file does not exist a fresh document is created.
///
/// Returns the merged `Config` struct so callers can compute derived paths.
fn upsert_config(
    path: &Path,
    app: &str,
    exe_name: &str,
    smb_root: &str,
    args: Option<&[String]>,
    force: bool,
) -> Result<Config> {
    if !path.exists() {
        debug!("Creating new config file: {}", path.display());
        let mut doc = toml_edit::DocumentMut::new();
        doc["general"]["smb_root"] = toml_edit::value(smb_root);
        doc["general"]["cache_root"] = toml_edit::value("%LOCALAPPDATA%\\pusk\\cache");
        doc["general"]["check_interval_seconds"] = toml_edit::value(300);
        doc["general"]["prefetch_enabled"] = toml_edit::value(true);
        doc["general"]["cache_enabled"] = toml_edit::value(true);
        doc["general"]["max_cached_versions"] = toml_edit::value(3);
        doc["general"]["log_level"] = toml_edit::value("info");
        doc["general"]["wait_for_start"] = toml_edit::value(false);
        doc["general"]["startup_timeout_seconds"] = toml_edit::value(60);
        doc["general"]["prefetch_on_launch"] = toml_edit::value(false);
        doc["apps"][app]["exe_name"] = toml_edit::value(exe_name);
        doc["apps"][app]["current_version"] = toml_edit::value("");
        if let Some(args) = args {
            let arr: toml_edit::Array = args.iter().cloned().collect();
            doc["apps"][app]["args"] = toml_edit::value(arr);
        }

        fs::write(path, doc.to_string())?;
        info!("Created new config: {}", path.display());
    } else {
        debug!("Updating existing config: {}", path.display());
        let data = fs::read_to_string(path)?;
        let mut doc: toml_edit::DocumentMut = data
            .parse()
            .map_err(|e| UpdaterError::Config(format!("Failed to parse TOML: {e}")))?;

        // Check if app already exists
        if doc.contains_key("apps")
            && doc["apps"].as_table().is_some_and(|t| t.contains_key(app))
            && !force
        {
            return Err(UpdaterError::AppAlreadyRegistered(app.to_string()));
        }

        // Ensure general section
        if !doc.contains_key("general") {
            doc["general"]["smb_root"] = toml_edit::value(smb_root);
            doc["general"]["cache_root"] = toml_edit::value("%LOCALAPPDATA%\\pusk\\cache");
            doc["general"]["check_interval_seconds"] = toml_edit::value(300);
            doc["general"]["prefetch_enabled"] = toml_edit::value(true);
            doc["general"]["cache_enabled"] = toml_edit::value(true);
            doc["general"]["max_cached_versions"] = toml_edit::value(3);
            doc["general"]["log_level"] = toml_edit::value("info");
            doc["general"]["wait_for_start"] = toml_edit::value(false);
            doc["general"]["startup_timeout_seconds"] = toml_edit::value(60);
            doc["general"]["prefetch_on_launch"] = toml_edit::value(false);
        } else {
            // Update smb_root to current pusk_dir (may have been wrong in old config)
            let old_smb = doc["general"]["smb_root"]
                .as_str()
                .unwrap_or("")
                .to_string();
            if old_smb != smb_root {
                debug!("Updating smb_root: {} -> {}", old_smb, smb_root);
                doc["general"]["smb_root"] = toml_edit::value(smb_root);
            }
        }

        doc["apps"][app]["exe_name"] = toml_edit::value(exe_name);
        doc["apps"][app]["current_version"] = toml_edit::value("");
        if let Some(args) = args {
            let arr: toml_edit::Array = args.iter().cloned().collect();
            doc["apps"][app]["args"] = toml_edit::value(arr);
        }

        fs::write(path, doc.to_string())?;
        info!("Updated config: {} -> {}", path.display(), app);
    }

    // Reload the config to return a validated struct
    Config::load(path)
}

/// Remove a single application: SMB files, cache, config entry.
pub fn remove_app(config: &Config, app: &str, config_path: &Path) -> Result<()> {
    info!("Removing application '{app}'...");

    // 1. Delete SMB app directory
    let smb_app_dir = PathBuf::from(&config.general.smb_root).join("apps").join(app);
    if smb_app_dir.exists() {
        fs::remove_dir_all(&smb_app_dir)?;
        info!("Removed SMB: {}", smb_app_dir.display());
    } else {
        debug!("SMB dir not found, skipping: {}", smb_app_dir.display());
    }

    // 1b. Delete local icon
    let local_icon = PathBuf::from(
        crate::config::expand_env("%LOCALAPPDATA%\\pusk\\icons")
    ).join(format!("{app}.ico"));
    if local_icon.exists() {
        fs::remove_file(&local_icon)?;
        debug!("Removed local icon: {}", local_icon.display());
    }

    // 2. Delete cache
    let cache_app_dir = config.cache_app_dir(app);
    if cache_app_dir.exists() {
        fs::remove_dir_all(&cache_app_dir)?;
        info!("Removed cache: {}", cache_app_dir.display());
    } else {
        debug!("Cache dir not found, skipping: {}", cache_app_dir.display());
    }

    // 3. Remove from config
    let mut doc = load_toml_edit(config_path)?;
    if let Some(apps) = doc.get_mut("apps").and_then(|v| v.as_table_mut()) {
        apps.remove(app);
    }
    save_toml_edit(config_path, &doc)?;
    info!("Removed '{app}' from config");

    Ok(())
}

/// Remove all applications: SMB files, cache, config entries.
pub fn remove_all(config: &Config, config_path: &Path) -> Result<()> {
    info!("Removing all applications...");

    let apps: Vec<String> = config.apps.keys().cloned().collect();
    for app in &apps {
        remove_app(config, app, config_path)?;
    }

    // Clean up empty apps section and delete config if empty
    let mut doc = load_toml_edit(config_path)?;
    if let Some(apps_table) = doc.get_mut("apps").and_then(|v| v.as_table_mut()) {
        apps_table.clear();
    }

    // If no apps left, delete the config file
    if doc.get("apps").and_then(|v| v.as_table()).is_none_or(|t| t.is_empty()) {
        fs::remove_file(config_path)?;
        info!("Deleted config (no applications left): {}", config_path.display());
    } else {
        save_toml_edit(config_path, &doc)?;
    }

    Ok(())
}

/// Load a TOML file as an editable document
fn load_toml_edit(path: &Path) -> Result<toml_edit::DocumentMut> {
    let data = fs::read_to_string(path)?;
    let doc: toml_edit::DocumentMut = data
        .parse()
        .map_err(|e| UpdaterError::Config(format!("Failed to parse TOML: {e}")))?;
    Ok(doc)
}

/// Save an editable TOML document to file
fn save_toml_edit(path: &Path, doc: &toml_edit::DocumentMut) -> Result<()> {
    fs::write(path, doc.to_string())?;
    Ok(())
}
