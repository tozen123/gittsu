//! Native operating system directory resolution, folder picker dialogs, and
//! persistence of recent repositories and user settings, and secret storage for gittsu.

mod credentials;

pub use credentials::{CredentialError, SecretStore};

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use thiserror::Error;

/// Application folder name used under operating-system standard directories.
const APP_DIR_NAME: &str = "gittsu";

/// File name used to persist recently opened repository paths under `data_dir`.
const RECENT_REPOS_FILE_NAME: &str = "recent_repositories.txt";

/// File name used to persist user settings under `data_dir`.
const SETTINGS_FILE_NAME: &str = "settings.txt";

/// Maximum number of recent repositories persisted on disk.
const MAX_RECENT_REPOSITORIES: usize = 20;

/// Errors returned by operating-system platform services.
#[derive(Debug, Error)]
pub enum PlatformError {
    /// The operating system did not expose a required standard user directory.
    #[error("unable to resolve operating system {kind} directory")]
    MissingStandardDirectory {
        /// Human-readable label of the missing directory category.
        kind: &'static str,
    },
    /// Creating, reading, or writing a platform file or directory failed.
    #[error("failed to access `{path}`: {source}")]
    Io {
        /// Filesystem path involved in the failure.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
}

/// Standard operating-system directories used by gittsu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    data: PathBuf,
    cache: PathBuf,
    logs: PathBuf,
}

impl AppPaths {
    /// Resolves platform-standard application data, cache, and log directories.
    ///
    /// Does not create directories on disk until [`Self::ensure_exists`] is called.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::MissingStandardDirectory`] when the host environment
    /// does not provide a local data or cache directory.
    pub fn resolve() -> Result<Self, PlatformError> {
        let base_data = dirs::data_local_dir()
            .ok_or(PlatformError::MissingStandardDirectory { kind: "local data" })?;
        let base_cache =
            dirs::cache_dir().ok_or(PlatformError::MissingStandardDirectory { kind: "cache" })?;

        Ok(Self::from_roots(&base_data, &base_cache))
    }

    /// Builds [`AppPaths`] from explicit base roots, useful for isolated tests.
    #[must_use]
    pub fn from_roots(data_root: &Path, cache_root: &Path) -> Self {
        let data = data_root.join(APP_DIR_NAME);
        let cache = cache_root.join(APP_DIR_NAME);
        let logs = data.join("logs");

        Self { data, cache, logs }
    }

    /// Returns the application data directory.
    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    /// Returns the application cache directory.
    #[must_use]
    pub fn cache_dir(&self) -> &Path {
        &self.cache
    }

    /// Returns the application log directory.
    #[must_use]
    pub fn log_dir(&self) -> &Path {
        &self.logs
    }

    /// Creates the data, cache, and log directories if they do not already exist.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::Io`] if creating any directory fails.
    pub fn ensure_exists(&self) -> Result<(), PlatformError> {
        for dir in [&self.data, &self.cache, &self.logs] {
            std::fs::create_dir_all(dir).map_err(|source| PlatformError::Io {
                path: dir.clone(),
                source,
            })?;
        }
        Ok(())
    }
}

fn io_error(path: &Path, source: io::Error) -> PlatformError {
    PlatformError::Io {
        path: path.to_owned(),
        source,
    }
}

fn read_store(path: &Path) -> Result<String, PlatformError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(io_error(path, err)),
    }
}

fn store_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

// A stable sibling keeps the lock valid across replacement of the data file.
fn lock_store(path: &Path) -> Result<std::fs::File, PlatformError> {
    let lock = || -> io::Result<_> {
        std::fs::create_dir_all(store_parent(path))?;
        let file = std::fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_added_extension("lock"))?;
        file.lock()?;
        Ok(file)
    };
    lock().map_err(|e| io_error(path, e))
}

fn replace_store(path: &Path, text: &str) -> Result<(), PlatformError> {
    let replace = || -> io::Result<()> {
        let mut temp = tempfile::NamedTempFile::new_in(store_parent(path))?;
        temp.write_all(text.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    };
    replace().map_err(|e| io_error(path, e))
}

// Keep normal absolute paths readable and compatible with earlier releases.
const ESCAPE: &str = "!path-bytes:";

fn encode_recent(path: &Path) -> io::Result<String> {
    if let Some(text) = path.to_str()
        && !text.contains(['\r', '\n'])
        && !text.starts_with(ESCAPE)
        && text.trim() == text
    {
        return Ok(text.to_owned());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "Path cannot be represented in recent repositories",
    ))
}

fn decode_recent(line: &str) -> io::Result<PathBuf> {
    let Some(encoded) = line.strip_prefix(ESCAPE) else {
        return Ok(normalize_display_path(Path::new(line)));
    };
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        format!("Invalid encoded path ({} bytes)", encoded.len()),
    ))
}

/// Persistent store for recently opened local Git repository paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentRepositoriesStore {
    file_path: PathBuf,
}

impl RecentRepositoriesStore {
    /// Creates a store backed by an explicit file path.
    #[must_use]
    pub const fn new(file_path: PathBuf) -> Self {
        Self { file_path }
    }

    /// Creates a store located inside [`AppPaths::data_dir`].
    #[must_use]
    pub fn from_app_paths(paths: &AppPaths) -> Self {
        Self::new(paths.data_dir().join(RECENT_REPOS_FILE_NAME))
    }

    /// Loads persisted repository paths ordered from most recent to oldest.
    ///
    /// Returns an empty list if no history file exists yet.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::Io`] if reading an existing file fails.
    pub fn load(&self) -> Result<Vec<PathBuf>, PlatformError> {
        let raw = read_store(&self.file_path)?;
        let mut seen = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let path = decode_recent(trimmed).map_err(|e| io_error(&self.file_path, e))?;
            if !seen.contains(&path) {
                seen.push(path);
            }
            if seen.len() >= MAX_RECENT_REPOSITORIES {
                break;
            }
        }

        Ok(seen)
    }

    /// Records `repo_path` as the most recently opened repository and persists the list.
    ///
    /// Deduplicates existing entries and caps the stored history at 20 repositories.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::Io`] if creating the parent directory or writing the file fails.
    pub fn record(&self, repo_path: &Path) -> Result<Vec<PathBuf>, PlatformError> {
        let normalized = normalize_display_path(repo_path);
        let _lock = lock_store(&self.file_path)?;
        let mut entries = self.load()?;
        entries.retain(|existing| existing != &normalized);
        entries.insert(0, normalized);
        entries.truncate(MAX_RECENT_REPOSITORIES);

        let mut serialized = String::new();
        for path in &entries {
            serialized.push_str(&encode_recent(path).map_err(|e| io_error(&self.file_path, e))?);
            serialized.push('\n');
        }

        replace_store(&self.file_path, &serialized)?;
        Ok(entries)
    }
}

/// Small persistent `key = value` store for user settings such as the theme preference.
///
/// Values are opaque strings: callers own their meaning and must tolerate unknown or
/// missing values (for example after a downgrade). Unknown keys are preserved on write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsStore {
    file_path: PathBuf,
}

impl SettingsStore {
    /// Creates a store backed by an explicit file path.
    #[must_use]
    pub const fn new(file_path: PathBuf) -> Self {
        Self { file_path }
    }

    /// Creates a store located inside [`AppPaths::data_dir`].
    #[must_use]
    pub fn from_app_paths(paths: &AppPaths) -> Self {
        Self::new(paths.data_dir().join(SETTINGS_FILE_NAME))
    }

    /// Returns the stored value for `key`, or `None` when it was never saved.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::Io`] if reading an existing settings file fails.
    pub fn get(&self, key: &str) -> Result<Option<String>, PlatformError> {
        Ok(self
            .load_entries()?
            .into_iter()
            .find_map(|(existing, value)| (existing == key).then_some(value)))
    }

    /// Stores `value` under `key`, keeping every other setting.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::Io`] if creating the parent directory or writing fails.
    pub fn set(&self, key: &str, value: &str) -> Result<(), PlatformError> {
        let key = key.trim();
        let value = value.trim();
        if key.is_empty() || key.contains(['=', '\n', '\r']) || value.contains(['\n', '\r']) {
            return Err(io_error(
                &self.file_path,
                io::Error::new(io::ErrorKind::InvalidInput, "Invalid setting"),
            ));
        }
        let _lock = lock_store(&self.file_path)?;
        let mut entries = self.load_entries()?;
        match entries.iter_mut().find(|(existing, _)| existing == key) {
            Some(entry) => value.clone_into(&mut entry.1),
            None => entries.push((key.to_owned(), value.to_owned())),
        }

        let serialized = entries.iter().fold(String::new(), |mut out, (key, value)| {
            out.push_str(key);
            out.push_str(" = ");
            out.push_str(value);
            out.push('\n');
            out
        });
        replace_store(&self.file_path, &serialized)
    }

    fn load_entries(&self) -> Result<Vec<(String, String)>, PlatformError> {
        let raw = read_store(&self.file_path)?;
        Ok(raw
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
            .filter(|(key, _)| !key.is_empty())
            .collect())
    }
}

/// Default parent folder for new clones: `Documents/gittsu`, falling back to the home
/// directory. The folder is not created here; `git clone` creates the destination.
#[must_use]
pub fn default_clone_directory() -> Option<PathBuf> {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .map(|base| base.join(APP_DIR_NAME))
}

/// Opens the native operating-system folder picker so the user can choose a local Git repository.
///
/// Blocking call: invoke from a background worker thread, never on the GPUI UI thread.
#[must_use]
pub fn pick_repository_folder(initial_dir: Option<&Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title("Open Git Repository");
    if let Some(dir) = initial_dir
        && dir.is_dir()
    {
        dialog = dialog.set_directory(dir);
    }
    dialog
        .pick_folder()
        .map(|path| normalize_display_path(&path))
}

/// Normalizes a user-supplied filesystem path without performing lossy Unicode conversion.
///
/// On Windows, strips an extended verbatim prefix (`\\?\`) for cleaner display when
/// the resulting path remains equivalent.
#[must_use]
pub fn normalize_display_path(path: &Path) -> PathBuf {
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::{OsStrExt, OsStringExt};

        let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        let verbatim_prefix: [u16; 4] = [
            u16::from(b'\\'),
            u16::from(b'\\'),
            u16::from(b'?'),
            u16::from(b'\\'),
        ];
        if wide.starts_with(&verbatim_prefix) && wide.len() > 6 && wide[5] == u16::from(b':') {
            let trimmed = std::ffi::OsString::from_wide(&wide[4..]);
            return PathBuf::from(OsStr::new(&trimmed));
        }
        path.to_path_buf()
    }
}

/// Resolve an existing shell target on a worker. Missing files fall back to the
/// closest existing folder within the checkout. The flag indicates file selection.
#[must_use]
pub fn shell_target(root: &Path, relative: &Path) -> Option<(PathBuf, bool)> {
    if !root.is_absolute()
        || relative
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return None;
    }
    let mut target = root.join(relative);
    if !relative.as_os_str().is_empty() && target.is_file() {
        return Some((shell_path(&target), true));
    }
    loop {
        if target.is_dir() {
            return Some((shell_path(&target), false));
        }
        if target == root || !target.pop() || !target.starts_with(root) {
            return None;
        }
    }
}

fn shell_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if let Some(Component::Prefix(prefix)) = path.components().next()
            && let Prefix::VerbatimUNC(server, share) = prefix.kind()
        {
            let mut native = std::ffi::OsString::from(r"\\");
            native.push(server);
            native.push(r"\");
            native.push(share);
            let mut result = PathBuf::from(native);
            result.extend(path.components().skip(2));
            return result;
        }
        normalize_display_path(path)
    }
    #[cfg(not(windows))]
    path.to_path_buf()
}

/// Read the Windows accessibility setting. Prefer static controls if the API fails.
#[must_use]
pub fn reduced_motion() -> bool {
    windows::UI::ViewManagement::UISettings::new()
        .and_then(|settings| settings.AnimationsEnabled())
        .map_or(true, |enabled| !enabled)
}

/// Prompt for a trusted installed editor. Invoke only on a background worker.
#[must_use]
pub fn pick_conflict_editor() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Choose an installed IDE or text editor")
        .add_filter("Editor executable", &["exe"])
        .pick_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_store_is_never_replaced() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let file = root.path().join("broken");
        std::fs::write(&file, [255, 254])?;
        assert!(
            SettingsStore::new(file.clone())
                .set("theme", "dark")
                .is_err()
        );
        assert!(
            RecentRepositoriesStore::new(file.clone())
                .record(root.path())
                .is_err()
        );
        assert_eq!(std::fs::read(file)?, [255, 254]);
        Ok(())
    }

    #[test]
    fn concurrent_settings_updates_keep_both_keys() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let store = SettingsStore::new(root.path().join("settings"));
        let other = store.clone();
        let thread = std::thread::spawn(move || other.set("other", "value"));
        store.set("theme", "dark")?;
        thread.join().map_err(|_| "writer failed")??;
        assert_eq!(store.get("theme")?.as_deref(), Some("dark"));
        assert_eq!(store.get("other")?.as_deref(), Some("value"));
        Ok(())
    }

    #[test]
    fn from_roots_builds_expected_subdirectories() {
        let data = Path::new("data_root");
        let cache = Path::new("cache_root");
        let paths = AppPaths::from_roots(data, cache);

        assert_eq!(paths.data_dir(), data.join("gittsu"));
        assert_eq!(paths.cache_dir(), cache.join("gittsu"));
        assert_eq!(paths.log_dir(), data.join("gittsu").join("logs"));
    }

    #[test]
    fn ensure_exists_creates_directories() -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let paths = AppPaths::from_roots(&temp.path().join("data"), &temp.path().join("cache"));

        paths.ensure_exists()?;

        assert!(paths.data_dir().is_dir());
        assert!(paths.cache_dir().is_dir());
        assert!(paths.log_dir().is_dir());
        Ok(())
    }

    #[test]
    fn shell_targets_select_files_and_fall_back_inside_checkout() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let dir = root.join("folder with spaces");
        std::fs::create_dir(&dir)?;
        let file = dir.join("file.txt");
        std::fs::write(&file, "data")?;
        let relative = Path::new("folder with spaces/file.txt");
        assert_eq!(
            shell_target(&root, relative),
            Some((shell_path(&file), true))
        );
        std::fs::remove_file(&file)?;
        assert_eq!(
            shell_target(&root, relative),
            Some((shell_path(&dir), false))
        );
        std::fs::remove_dir(&dir)?;
        assert_eq!(
            shell_target(&root, relative),
            Some((shell_path(&root), false))
        );
        // A historical directory may now be an ordinary file. Never open it instead.
        std::fs::write(&dir, "replacement")?;
        assert_eq!(
            shell_target(&root, relative),
            Some((shell_path(&root), false))
        );
        assert!(shell_target(&root, Path::new("../escape")).is_none());
        assert!(shell_target(&root, &file).is_none());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn shell_uses_native_drive_and_network_paths() {
        assert_eq!(
            shell_path(Path::new(r"\\?\C:\repo\a.txt")),
            Path::new(r"C:\repo\a.txt")
        );
        assert_eq!(
            shell_path(Path::new(r"\\?\UNC\host\share\repo\a.txt")),
            Path::new(r"\\host\share\repo\a.txt")
        );
    }

    #[test]
    fn resolve_returns_non_empty_paths() -> Result<(), PlatformError> {
        let paths = AppPaths::resolve()?;
        assert!(paths.data_dir().ends_with("gittsu"));
        assert!(paths.cache_dir().ends_with("gittsu"));
        assert!(paths.log_dir().ends_with("logs"));
        Ok(())
    }

    #[test]
    fn recent_repositories_store_deduplicates_orders_and_persists()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let paths = AppPaths::from_roots(&temp.path().join("data"), &temp.path().join("cache"));
        let store = RecentRepositoriesStore::from_app_paths(&paths);

        assert_eq!(store.load()?, Vec::<PathBuf>::new());

        let repo_a = temp.path().join("repo-a");
        let repo_b = temp.path().join("repo-b");

        store.record(&repo_a)?;
        store.record(&repo_b)?;
        let reordered = store.record(&repo_a)?;

        assert_eq!(reordered, vec![repo_a.clone(), repo_b.clone()]);
        assert_eq!(store.load()?, vec![repo_a, repo_b]);
        Ok(())
    }

    #[test]
    fn settings_store_round_trips_and_preserves_other_keys()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let paths = AppPaths::from_roots(&temp.path().join("data"), &temp.path().join("cache"));
        let store = SettingsStore::from_app_paths(&paths);

        assert_eq!(store.get("theme")?, None);
        store.set("theme", "dark")?;
        store.set("future", "kept")?;
        store.set("theme", "system")?;

        assert_eq!(store.get("theme")?.as_deref(), Some("system"));
        assert_eq!(store.get("future")?.as_deref(), Some("kept"));
        assert_eq!(
            std::fs::read_to_string(paths.data_dir().join(SETTINGS_FILE_NAME))?,
            "theme = system\nfuture = kept\n"
        );
        Ok(())
    }

    #[test]
    fn settings_store_ignores_malformed_lines() -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let file = temp.path().join("settings.txt");
        std::fs::write(&file, "garbage\n = orphan\n theme =  light \n")?;
        let store = SettingsStore::new(file);
        assert_eq!(store.get("theme")?.as_deref(), Some("light"));
        assert_eq!(store.get("garbage")?, None);
        Ok(())
    }

    #[test]
    fn default_clone_directory_lives_under_a_gittsu_folder() {
        if let Some(dir) = default_clone_directory() {
            assert!(dir.ends_with("gittsu"));
        }
    }
}
