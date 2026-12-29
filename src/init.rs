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
//! # Remembered source
//!
//! An explicit `--dir` or `--file` source is saved as `source_dir` in the app's
//! config after a successful deployment. Later `deploy`/`init` calls without a
//! path flag use the saved directory (and configured `exe_name`) before falling
//! back to the legacy `<pusk_dir>/<app>` location. Missing saved sources produce
//! an error instead of silently falling back.
//!
//! # Path safety
//!
//! Application names and version strings are validated by
//! `validate_path_segment` to prevent path traversal attacks.

use crate::config::{validate_path_segment, AppConfig, Config};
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
    validate_path_segment(&opts.app)?;
    let pusk_dir = crate::pusk_directory()?;
    debug!("pusk directory: {}", pusk_dir.display());

    let output_path = opts
        .output
        .clone()
        .unwrap_or_else(|| pusk_dir.join("pusk.toml"));

    let existing = load_existing_app(&output_path, &opts.app);
    if existing.is_some() && !opts.force {
        return Err(UpdaterError::AppAlreadyRegistered(opts.app.clone()));
    }

    // --- 1. Resolve source -------------------------------------------------
    let default_dir = pusk_dir.join(&opts.app);
    let source = resolve_source(&SourceRequest {
        app: &opts.app,
        dir: opts.dir.as_deref(),
        file: opts.file.as_deref(),
        manual_version: opts.version.is_some(),
        stored_dir: existing.as_ref().and_then(|a| a.source_dir.as_deref()),
        configured_exe: existing.as_ref().map(|a| a.exe_name.as_str()),
        default_dir: &default_dir,
    })?;
    debug!("Source dir: {}", source.dir.display());
    debug!("Exe path: {}", source.exe.display());

    // --- 2. Extract or use version -----------------------------------------
    let version = match &opts.version {
        Some(v) => {
            let v = normalize_version(v);
            debug!("Using manual version override: {v}");
            v
        }
        None => {
            let v = extract_pe_version(&source.exe)?;
            debug!("Extracted version from PE: {v}");
            v
        }
    };
    validate_path_segment(&version)?;

    // --- 3. Determine paths ------------------------------------------------
    let smb_root = opts
        .smb_root
        .clone()
        .unwrap_or_else(|| pusk_dir.to_string_lossy().into_owned());

    // --- 4. Merge / create pusk.toml ---------------------------------------
    let exe_name = source.exe_name.clone();
    let config = upsert_config(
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
        let mut pb = progress_bar("Copying", &source.dir)?;
        copy_dir_atomic(
            &source.dir,
            &target_dir,
            pb.as_mut().map(|p| p as &mut dyn crate::delivery::CopyProgress),
        )?;
        if let Some(pb) = pb {
            pb.finish_with_message("done");
        }
    } else {
        move_dir_atomic(&source.dir, &target_dir)?;
    }

    // --- 6. Write hash file ------------------------------------------------
    let exe_in_target = target_dir.join(&exe_name);
    if let Ok(hash) = crate::hash::file_hash(&exe_in_target)
        && let Err(e) = std::fs::write(target_dir.join("hash.txt"), &hash)
    {
        warn!("Failed to write hash.txt for '{}': {}", opts.app, e);
    }

    // --- 7. Update config ---------------------------------------------------
    save_deploy_result(
        &output_path,
        &opts.app,
        &version,
        &exe_name,
        opts.args.as_deref(),
        source.explicit_source(),
    )?;
    info!("Updated config: {} -> v{}", opts.app, version);

    // --- 8. Extract icon -----------------------------------------------------
    let app_smb_dir = PathBuf::from(&config.general.smb_root).join("apps").join(&opts.app);
    fs::create_dir_all(&app_smb_dir).ok();
    let icon_path = app_smb_dir.join("icon.ico");
    if let Err(e) = extract_icon(&target_dir.join(&exe_name), &icon_path) {
        warn!("Failed to extract icon for '{}': {}", opts.app, e);
    } else if icon_path.exists() {
        debug!("Icon extracted: {}", icon_path.display());
    }

    // --- 9. Report ----------------------------------------------------------
    println!("{}", crate::localization::msg_app_initialized(&opts.app));
    println!("  Config : {}", output_path.display());
    println!("  Source : {}", source.dir.display());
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
    validate_path_segment(&opts.app)?;
    let pusk_dir = crate::pusk_directory()?;
    debug!("pusk directory: {}", pusk_dir.display());

    // --- 1. Load config ----------------------------------------------------
    let output_path = pusk_dir.join("pusk.toml");
    let config = Config::load(&output_path)?;
    let app_config = config
        .apps
        .get(&opts.app)
        .ok_or_else(|| UpdaterError::AppNotRegistered(opts.app.clone()))?
        .clone();

    // --- 2. Resolve source -------------------------------------------------
    let default_dir = pusk_dir.join(&opts.app);
    let source = resolve_source(&SourceRequest {
        app: &opts.app,
        dir: opts.dir.as_deref(),
        file: opts.file.as_deref(),
        manual_version: opts.version.is_some(),
        stored_dir: app_config.source_dir.as_deref(),
        configured_exe: Some(&app_config.exe_name),
        default_dir: &default_dir,
    })?;
    debug!("Source dir: {}", source.dir.display());
    debug!("Exe path: {}", source.exe.display());

    // --- 3. Extract or use version -----------------------------------------
    let version = match &opts.version {
        Some(v) => {
            let v = normalize_version(v);
            debug!("Using manual version override: {v}");
            v
        }
        None => {
            let v = extract_pe_version(&source.exe)?;
            debug!("Extracted version from PE: {v}");
            v
        }
    };
    validate_path_segment(&version)?;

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
        let mut pb = progress_bar("Copying", &source.dir)?;
        copy_dir_atomic(
            &source.dir,
            &target_dir,
            pb.as_mut().map(|p| p as &mut dyn crate::delivery::CopyProgress),
        )?;
        if let Some(pb) = pb {
            pb.finish_with_message("done");
        }
    } else {
        move_dir_atomic(&source.dir, &target_dir)?;
    }

    // --- 5. Write hash file ------------------------------------------------
    let exe_in_target = target_dir.join(&source.exe_name);
    if let Ok(hash) = crate::hash::file_hash(&exe_in_target)
        && let Err(e) = std::fs::write(target_dir.join("hash.txt"), &hash)
    {
        warn!("Failed to write hash.txt for '{}': {}", opts.app, e);
    }

    // --- 6. Update config ---------------------------------------------------
    save_deploy_result(
        &output_path,
        &opts.app,
        &version,
        &source.exe_name,
        opts.args.as_deref(),
        source.explicit_source(),
    )?;
    info!("Updated config: {} -> v{}", opts.app, version);

    // --- 7. Extract icon -----------------------------------------------------
    let app_smb_dir = PathBuf::from(&config.general.smb_root).join("apps").join(&opts.app);
    fs::create_dir_all(&app_smb_dir).ok();
    let icon_path = app_smb_dir.join("icon.ico");
    if let Err(e) = extract_icon(&target_dir.join(&source.exe_name), &icon_path) {
        warn!("Failed to extract icon for '{}': {}", opts.app, e);
    } else if icon_path.exists() {
        debug!("Icon extracted: {}", icon_path.display());
    }

    // --- 8. Report ----------------------------------------------------------
    println!("{}", crate::localization::msg_deploy_version(&opts.app, &version));
    println!("  Source : {}", source.dir.display());
    println!("  Version: {}", version);
    println!("  SMB    : {}", target_dir.display());
    println!("  Run    : pusk launch {}", opts.app);

    Ok(())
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceOrigin {
    Explicit,
    Stored,
    Default,
}

#[derive(Debug)]
struct ResolvedSource {
    dir: PathBuf,
    exe: PathBuf,
    exe_name: String,
    origin: SourceOrigin,
}

impl ResolvedSource {
    /// Only explicitly supplied sources are written back to `pusk.toml`.
    fn explicit_source(&self) -> Option<&Path> {
        (self.origin == SourceOrigin::Explicit).then_some(self.dir.as_path())
    }
}

struct SourceRequest<'a> {
    app: &'a str,
    dir: Option<&'a Path>,
    file: Option<&'a Path>,
    manual_version: bool,
    stored_dir: Option<&'a str>,
    configured_exe: Option<&'a str>,
    default_dir: &'a Path,
}

fn load_existing_app(path: &Path, app: &str) -> Option<AppConfig> {
    let data = fs::read_to_string(path).ok()?;
    let config: Config = toml::from_str(&data).ok()?;
    config.apps.get(app).cloned()
}

/// Resolve the deployment source: explicit --dir/--file, then saved
/// `source_dir`, then the legacy `<pusk_dir>/<app>` location.
fn resolve_source(req: &SourceRequest<'_>) -> Result<ResolvedSource> {
    if let Some(dir) = req.dir {
        let source_dir = resolve_path(dir);
        if !source_dir.is_dir() {
            return Err(UpdaterError::FileNotFound(source_dir));
        }
        let mut exe_name = req
            .configured_exe
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{}.exe", req.app));
        let mut exe = source_dir.join(&exe_name);
        if !exe.exists() {
            let fallback_name = format!("{}.exe", req.app);
            let fallback_exe = source_dir.join(&fallback_name);
            if fallback_name != exe_name && fallback_exe.exists() {
                exe = fallback_exe;
                exe_name = fallback_name;
            } else if !req.manual_version {
                return Err(UpdaterError::FileNotFound(exe));
            }
        }
        return Ok(ResolvedSource {
            dir: source_dir,
            exe,
            exe_name,
            origin: SourceOrigin::Explicit,
        });
    }

    if let Some(file) = req.file {
        let exe = resolve_path(file);
        if !exe.exists() {
            return Err(UpdaterError::FileNotFound(exe));
        }
        let dir = exe.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        let exe_name = exe
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        return Ok(ResolvedSource {
            dir,
            exe,
            exe_name,
            origin: SourceOrigin::Explicit,
        });
    }

    if let Some(stored) = req.stored_dir {
        let expanded = crate::config::expand_env(stored);
        let source_dir = resolve_path(Path::new(&expanded));
        if !source_dir.is_dir() {
            return Err(UpdaterError::StoredSourceUnavailable {
                app: req.app.to_string(),
                path: source_dir,
            });
        }
        let exe_name = req
            .configured_exe
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{}.exe", req.app));
        let exe = source_dir.join(&exe_name);
        if !exe.exists() && !req.manual_version {
            return Err(UpdaterError::StoredSourceUnavailable {
                app: req.app.to_string(),
                path: exe,
            });
        }
        return Ok(ResolvedSource {
            dir: source_dir,
            exe,
            exe_name,
            origin: SourceOrigin::Stored,
        });
    }

    let source_dir = req.default_dir.to_path_buf();
    if !source_dir.exists() {
        return Err(UpdaterError::FileNotFound(source_dir));
    }
    let exe_name = req
        .configured_exe
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{}.exe", req.app));
    let exe = source_dir.join(&exe_name);
    if !exe.exists() {
        return Err(UpdaterError::FileNotFound(exe));
    }
    Ok(ResolvedSource {
        dir: source_dir,
        exe,
        exe_name,
        origin: SourceOrigin::Default,
    })
}

/// Resolve a path relative to CWD and normalise existing paths.
fn resolve_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    match dunce::canonicalize(&absolute) {
        Ok(canonical) if !canonical.to_string_lossy().starts_with(r"\\?\") => canonical,
        _ => absolute,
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

/// Persist the result of a successful init/deploy while preserving the
/// rest of the TOML document (comments and formatting).
fn save_deploy_result(
    path: &Path,
    app: &str,
    version: &str,
    exe_name: &str,
    args: Option<&[String]>,
    source_dir: Option<&Path>,
) -> Result<()> {
    let mut doc = load_toml_edit(path)?;
    doc["apps"][app]["exe_name"] = toml_edit::value(exe_name);
    doc["apps"][app]["current_version"] = toml_edit::value(version);
    if let Some(args) = args {
        let arr: toml_edit::Array = args.iter().cloned().collect();
        doc["apps"][app]["args"] = toml_edit::value(arr);
    }
    if let Some(source_dir) = source_dir {
        let source = source_dir.to_string_lossy().into_owned();
        doc["apps"][app]["source_dir"] = toml_edit::value(source);
    }
    save_toml_edit(path, &doc)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn dir_with_exe(root: &Path, name: &str, exe_name: &str) -> PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(exe_name), b"exe").unwrap();
        dir
    }

    #[test]
    fn explicit_dir_overrides_stored_and_is_remembered() {
        let tmp = tempfile::tempdir().unwrap();
        let stored = dir_with_exe(tmp.path(), "stored", "myapp.exe");
        let explicit = dir_with_exe(tmp.path(), "explicit", "myapp.exe");
        let default_dir = dir_with_exe(tmp.path(), "default", "myapp.exe");

        let resolved = resolve_source(&SourceRequest {
            app: "myapp",
            dir: Some(&explicit),
            file: None,
            manual_version: false,
            stored_dir: stored.to_str(),
            configured_exe: Some("myapp.exe"),
            default_dir: &default_dir,
        })
        .unwrap();

        assert_eq!(resolved.origin, SourceOrigin::Explicit);
        assert_eq!(resolved.dir, resolve_path(&explicit));
        assert_eq!(resolved.exe, resolve_path(&explicit).join("myapp.exe"));
        assert_eq!(resolved.explicit_source(), Some(resolve_path(&explicit).as_path()));
    }

    #[test]
    fn stored_source_is_used_without_flags() {
        let tmp = tempfile::tempdir().unwrap();
        let stored = dir_with_exe(tmp.path(), "stored", "MyApp.exe");
        let default_dir = dir_with_exe(tmp.path(), "default", "myapp.exe");

        let resolved = resolve_source(&SourceRequest {
            app: "myapp",
            dir: None,
            file: None,
            manual_version: false,
            stored_dir: stored.to_str(),
            configured_exe: Some("MyApp.exe"),
            default_dir: &default_dir,
        })
        .unwrap();

        assert_eq!(resolved.origin, SourceOrigin::Stored);
        assert_eq!(resolved.dir, resolve_path(&stored));
        assert_eq!(resolved.exe_name, "MyApp.exe");
        assert!(resolved.explicit_source().is_none());
    }

    #[test]
    fn missing_stored_source_does_not_fall_back_to_default() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("missing");
        let default_dir = dir_with_exe(tmp.path(), "default", "myapp.exe");

        let err = resolve_source(&SourceRequest {
            app: "myapp",
            dir: None,
            file: None,
            manual_version: false,
            stored_dir: missing.to_str(),
            configured_exe: Some("myapp.exe"),
            default_dir: &default_dir,
        })
        .unwrap_err();

        assert!(matches!(err, UpdaterError::StoredSourceUnavailable { .. }));
    }

    #[test]
    fn missing_stored_exe_does_not_fall_back_to_default() {
        let tmp = tempfile::tempdir().unwrap();
        let stored = tmp.path().join("stored");
        fs::create_dir_all(&stored).unwrap();
        let default_dir = dir_with_exe(tmp.path(), "default", "myapp.exe");

        let err = resolve_source(&SourceRequest {
            app: "myapp",
            dir: None,
            file: None,
            manual_version: false,
            stored_dir: stored.to_str(),
            configured_exe: Some("myapp.exe"),
            default_dir: &default_dir,
        })
        .unwrap_err();

        assert!(matches!(err, UpdaterError::StoredSourceUnavailable { .. }));
    }

    #[test]
    fn explicit_file_remembers_parent_dir_and_exe_name() {
        let tmp = tempfile::tempdir().unwrap();
        let out = dir_with_exe(tmp.path(), "out", "Custom.exe");
        let file = out.join("Custom.exe");
        let default_dir = dir_with_exe(tmp.path(), "default", "myapp.exe");

        let resolved = resolve_source(&SourceRequest {
            app: "myapp",
            dir: None,
            file: Some(&file),
            manual_version: false,
            stored_dir: None,
            configured_exe: Some("myapp.exe"),
            default_dir: &default_dir,
        })
        .unwrap();

        assert_eq!(resolved.origin, SourceOrigin::Explicit);
        assert_eq!(resolved.dir, resolve_path(&out));
        assert_eq!(resolved.exe, resolve_path(&file));
        assert_eq!(resolved.exe_name, "Custom.exe");
        assert_eq!(resolved.explicit_source(), Some(resolve_path(&out).as_path()));
    }

    #[test]
    fn explicit_dir_falls_back_to_app_exe_when_configured_name_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let explicit = dir_with_exe(tmp.path(), "explicit", "myapp.exe");
        let default_dir = dir_with_exe(tmp.path(), "default", "myapp.exe");

        let resolved = resolve_source(&SourceRequest {
            app: "myapp",
            dir: Some(&explicit),
            file: None,
            manual_version: false,
            stored_dir: None,
            configured_exe: Some("OldName.exe"),
            default_dir: &default_dir,
        })
        .unwrap();

        assert_eq!(resolved.exe_name, "myapp.exe");
        assert_eq!(resolved.exe, resolve_path(&explicit).join("myapp.exe"));
    }

    #[test]
    fn default_source_is_used_without_stored_or_explicit() {
        let tmp = tempfile::tempdir().unwrap();
        let default_dir = dir_with_exe(tmp.path(), "default", "myapp.exe");

        let resolved = resolve_source(&SourceRequest {
            app: "myapp",
            dir: None,
            file: None,
            manual_version: false,
            stored_dir: None,
            configured_exe: Some("myapp.exe"),
            default_dir: &default_dir,
        })
        .unwrap();

        assert_eq!(resolved.origin, SourceOrigin::Default);
        assert_eq!(resolved.dir, default_dir);
        assert!(resolved.explicit_source().is_none());
    }

    #[test]
    fn save_deploy_result_persists_source_and_preserves_comments() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("pusk.toml");
        fs::write(
            &path,
            r#"# keep this comment
[general]
smb_root = "C:\\share"
cache_root = "%LOCALAPPDATA%\\pusk\\cache"
check_interval_seconds = 300

[apps.myapp]
exe_name = "myapp.exe"
current_version = "1.0.0"
args = ["--old"]
source_dir = "C:\\old"
"#,
        )
        .unwrap();

        let new_source = tmp.path().join("builds").join("myapp");
        let args = vec!["--new".to_string()];
        save_deploy_result(
            &path,
            "myapp",
            "2.0.0",
            "NewApp.exe",
            Some(&args),
            Some(&new_source),
        )
        .unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# keep this comment"));
        let cfg = Config::load(&path).unwrap();
        let app = cfg.get_app("myapp").unwrap();
        assert_eq!(app.current_version, "2.0.0");
        assert_eq!(app.exe_name, "NewApp.exe");
        assert_eq!(app.args, args);
        assert_eq!(
            app.source_dir.as_deref(),
            Some(new_source.to_string_lossy().as_ref())
        );

        // A later deploy without an explicit source keeps the saved path.
        save_deploy_result(&path, "myapp", "2.1.0", "NewApp.exe", None, None).unwrap();
        let cfg = Config::load(&path).unwrap();
        let app = cfg.get_app("myapp").unwrap();
        assert_eq!(app.current_version, "2.1.0");
        assert_eq!(app.args, args);
        assert_eq!(
            app.source_dir.as_deref(),
            Some(new_source.to_string_lossy().as_ref())
        );
    }
}
