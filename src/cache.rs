//! Local version cache management.
//!
//! The cache stores downloaded application versions under
//! `%LOCALAPPDATA%\pusk\cache\<app>\<version>\`. Each version directory
//! contains a `version.lock` marker file whose presence indicates a
//! complete and valid cache entry.
//!
//! # Cache layout
//!
//! ```text
//! %LOCALAPPDATA%\pusk\cache\
//! └── myapp\
//!     ├── 1.0.0\
//!     │   ├── myapp.exe
//!     │   └── version.lock       ← marker (presence = valid)
//!     └── 2.0.0\
//!         ├── myapp.exe
//!         └── version.lock
//! ```
//!
//! # Pruning
//!
//! When the number of cached versions exceeds `max_cached_versions`,
//! the oldest versions (by semver ordering) are removed. Pruning runs
//! automatically after a successful prefetch.
//!
//! [`CacheManager`] provides the interface for listing, checking, marking
//! complete, and pruning cached versions.

use crate::error::Result;
use log::{debug, info, warn};
use std::cmp::Ordering;
use std::fs;
use std::path::PathBuf;

/// Manages the local version cache under `%LOCALAPPDATA%\pusk\\cache\<app>`.
///
/// Each cached version is stored in `<version>/` under `root` and marked with a
/// `version.lock` file once fully downloaded.
pub struct CacheManager {
    /// Root directory (already scoped to a specific app)
    pub root: PathBuf,
    /// Maximum number of old versions to keep
    pub max_versions: u32,
}

impl CacheManager {
    /// Create a new cache manager rooted at `root`
    pub fn new(root: PathBuf, max_versions: u32) -> Self {
        Self { root, max_versions }
    }

    /// Получить путь к кэшированной версии приложения
    pub fn version_dir(&self, version: &str) -> PathBuf {
        self.root.join(version)
    }

    /// Проверить, существует ли версия в кэше
    pub fn has_version(&self, version: &str) -> bool {
        self.root.join(version).join("version.lock").exists()
    }

    /// Отметить версию как полностью загруженную (создать lock-файл)
    pub fn mark_complete(&self, version: &str) -> Result<()> {
        let dir = self.version_dir(version);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("version.lock"), version)?;
        info!("Marked v{} as complete in {}", version, dir.display());
        Ok(())
    }

    /// Получить версию из lock-файла (для верификации)
    #[allow(dead_code)]
    pub fn read_version_lock(&self, version: &str) -> Option<String> {
        let lock = self.version_dir(version).join("version.lock");
        fs::read_to_string(&lock).ok()
    }

    /// Compare two version strings by semantic precedence.
    ///
    /// Tries [`semver::Version::parse`]; falls back to digit-based comparison
    /// for non-standard version strings (e.g. `1.0.0.1234`, raw `v` prefixes).
    pub(crate) fn compare_versions(a: &str, b: &str) -> Ordering {
        let a_clean = a.strip_prefix('v').unwrap_or(a);
        let b_clean = b.strip_prefix('v').unwrap_or(b);
        if let (Ok(av), Ok(bv)) = (
            semver::Version::parse(a_clean),
            semver::Version::parse(b_clean),
        ) {
            return av.cmp(&bv);
        }
        let a_parts: Vec<u64> = a_clean
            .split('.')
            .filter_map(|s| {
                s.chars()
                    .filter(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse()
                    .ok()
            })
            .collect();
        let b_parts: Vec<u64> = b_clean
            .split('.')
            .filter_map(|s| {
                s.chars()
                    .filter(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse()
                    .ok()
            })
            .collect();

        for (av, bv) in a_parts.iter().zip(b_parts.iter()) {
            match av.cmp(bv) {
                Ordering::Equal => continue,
                non_eq => return non_eq,
            }
        }
        a_parts.len().cmp(&b_parts.len())
    }

    /// Очистить старые версии, оставив max_versions последних.
    /// Individual directory-removal failures are logged, not propagated.
    pub fn prune(&self) -> Result<()> {
        if !self.root.exists() {
            return Ok(());
        }

        let mut entries: Vec<_> = fs::read_dir(&self.root)?
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .collect();

        entries.sort_by(|a, b| {
            let a_os = a.file_name();
            let b_os = b.file_name();
            let a_name = a_os.to_string_lossy();
            let b_name = b_os.to_string_lossy();
            Self::compare_versions(&b_name, &a_name)
        });

        debug!(
            "Prune: {} versions found, max={}",
            entries.len(),
            self.max_versions
        );

        if entries.len() <= self.max_versions as usize {
            debug!(
                "No prune needed ({} <= {})",
                entries.len(),
                self.max_versions
            );
            return Ok(());
        }

        let to_remove = entries.len() - self.max_versions as usize;
        debug!("Will remove {to_remove} old version(s)");
        for entry in entries.iter().skip(self.max_versions as usize) {
            let path = entry.path();
            let name = entry.file_name();
            if let Ok(lock) = fs::read_to_string(path.join("version.lock")) {
                warn!("Removing cached version: {}", lock);
            }
            if let Err(e) = fs::remove_dir_all(&path) {
                warn!("Failed to prune cached version {:?}: {}", name, e);
            } else {
                info!("Pruned cached version: {:?}", name);
            }
        }

        Ok(())
    }

    /// Получить список кэшированных версий для приложения (sorted semantically)
    #[allow(dead_code)]
    pub fn cached_versions(&self) -> Result<Vec<String>> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }

        let mut versions: Vec<String> = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            if entry.file_type()?.is_dir()
                && let Some(name) = entry.file_name().to_str()
            {
                versions.push(name.to_string());
            }
        }
        versions.sort_by(|a, b| Self::compare_versions(a, b));
        Ok(versions)
    }

    /// Clear the entire local cache for all apps.
    pub fn clear_all() -> Result<()> {
        let cache_root = PathBuf::from(crate::config::expand_env("%LOCALAPPDATA%\\pusk\\cache"));
        if cache_root.exists() {
            info!("Clearing all cache at {}", cache_root.display());
            fs::remove_dir_all(&cache_root)?;
        }
        Ok(())
    }

    /// Clear the local cache for a specific app.
    pub fn clear_app(app: &str) -> Result<()> {
        crate::config::validate_path_segment(app)?;
        let app_dir =
            PathBuf::from(crate::config::expand_env("%LOCALAPPDATA%\\pusk\\cache")).join(app);
        if app_dir.exists() {
            info!("Clearing cache for '{}' at {}", app, app_dir.display());
            fs::remove_dir_all(&app_dir)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn make_cache(tmp: &std::path::Path) -> CacheManager {
        CacheManager::new(tmp.to_path_buf(), 3)
    }

    // --- compare_versions ---

    #[test]
    fn compare_versions_semver() {
        assert_eq!(
            CacheManager::compare_versions("1.2.3", "1.2.4"),
            Ordering::Less
        );
        assert_eq!(
            CacheManager::compare_versions("2.0.0", "1.9.9"),
            Ordering::Greater
        );
    }

    #[test]
    fn compare_versions_with_v_prefix() {
        assert_eq!(
            CacheManager::compare_versions("v1.0.0", "v2.0.0"),
            Ordering::Less
        );
    }

    #[test]
    fn compare_versions_non_standard() {
        assert_eq!(
            CacheManager::compare_versions("1.0.0.1234", "1.0.0.5678"),
            Ordering::Less
        );
    }

    // --- has_version ---

    #[test]
    fn has_version_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = make_cache(tmp.path());
        assert!(!cache.has_version("1.0.0"));
    }

    // --- mark_complete ---

    #[test]
    fn mark_complete_creates_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = make_cache(tmp.path());
        cache.mark_complete("2.0.0").unwrap();

        let lock = tmp.path().join("2.0.0").join("version.lock");
        assert!(lock.exists());
        assert_eq!(fs::read_to_string(&lock).unwrap(), "2.0.0");
    }

    // --- read_version_lock ---

    #[test]
    fn read_version_lock_returns_content() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = make_cache(tmp.path());
        cache.mark_complete("3.0.0").unwrap();
        assert_eq!(cache.read_version_lock("3.0.0").unwrap(), "3.0.0");
        assert!(cache.read_version_lock("9.0.0").is_none());
    }

    // --- prune ---

    #[test]
    fn prune_removes_oldest() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = CacheManager::new(tmp.path().to_path_buf(), 2);

        for v in &["1.0.0", "2.0.0", "3.0.0"] {
            cache.mark_complete(v).unwrap();
        }
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 3);

        cache.prune().unwrap();

        let remaining: Vec<String> = fs::read_dir(tmp.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(remaining.len(), 2);
        assert!(remaining.contains(&"3.0.0".to_string()));
        assert!(remaining.contains(&"2.0.0".to_string()));
        assert!(!remaining.contains(&"1.0.0".to_string()));
    }

    #[test]
    fn prune_no_op_when_under_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = CacheManager::new(tmp.path().to_path_buf(), 5);
        cache.mark_complete("1.0.0").unwrap();
        cache.mark_complete("2.0.0").unwrap();

        cache.prune().unwrap();
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 2);
    }

    // --- cached_versions ---

    #[test]
    fn cached_versions_sorted() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = make_cache(tmp.path());
        for v in &["3.0.0", "1.0.0", "2.0.0"] {
            cache.mark_complete(v).unwrap();
        }

        let versions = cache.cached_versions().unwrap();
        assert_eq!(versions, vec!["1.0.0", "2.0.0", "3.0.0"]);
    }

    #[test]
    fn cached_versions_empty_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = make_cache(tmp.path());
        assert!(cache.cached_versions().unwrap().is_empty());
    }
}
