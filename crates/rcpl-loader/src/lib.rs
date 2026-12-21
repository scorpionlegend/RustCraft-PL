//! Native dynamic library loading for RCPL.
//!
//! The crate wraps the operating system's loader:
//!
//! * Windows: `LoadLibraryExW` / `GetProcAddress` / `FreeLibrary`
//! * Linux and other Unix systems: `dlopen` / `dlsym` / `dlclose`
//! * macOS: the same `dlopen` family (`.dylib`)
//!
//! It intentionally exposes only a small safe wrapper plus one unsafe symbol
//! lookup. Interpreting a resolved symbol is the ABI layer's responsibility.
//!
//! ```
//! use rcpl_loader::{is_library_file, library_file_name};
//! use std::path::Path;
//!
//! let name = library_file_name("example_plugin");
//! assert!(is_library_file(Path::new(&name)));
//! assert!(!is_library_file(Path::new("plugin.txt")));
//! ```

#![warn(missing_docs)]
#![forbid(unsafe_op_in_unsafe_fn)]

use std::ffi::{c_void, CStr};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

mod platform;

pub use platform::{is_library_file, library_extension, library_file_name, library_prefix};

/// Stable identity of a file on disk.
///
/// The identity combines the operating system's file identifier with file
/// length and modification time. Replacing or editing a file normally changes
/// it. It is intended for cache invalidation, not security decisions.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FileIdentity {
    platform: (u64, u64),
    len: u64,
    modified_nanos: Option<u128>,
}

impl FileIdentity {
    fn new(platform: (u64, u64), metadata: &fs::Metadata) -> Self {
        let modified_nanos = metadata
            .modified()
            .ok()
            .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos());
        Self {
            platform,
            len: metadata.len(),
            modified_nanos,
        }
    }
}

/// Returns a file identity for cache invalidation.
///
/// The path is read at call time. On Windows the identity uses the volume
/// serial number and file index from the file handle; on Unix it uses the
/// device and inode numbers.
pub fn file_identity(path: impl AsRef<Path>) -> std::io::Result<FileIdentity> {
    let path = path.as_ref();
    let metadata = fs::metadata(path)?;
    let platform = platform::platform_file_identity(path, &metadata)?;
    Ok(FileIdentity::new(platform, &metadata))
}

/// A loaded native library.
///
/// Dropping this value unloads the library. Callers must ensure no code from
/// the library is still executing and no function pointers into it remain in
/// use. RCPL's runtime enforces this around the plugin lifecycle.
pub struct DynamicLibrary {
    inner: platform::PlatformLibrary,
    path: PathBuf,
}

impl DynamicLibrary {
    /// Opens a native library from an absolute or relative filesystem path.
    ///
    /// The path is canonicalized first so the platform loader receives a
    /// stable absolute path. On Windows the plugin's own directory is included
    /// in the DLL search path.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, LoadError> {
        let path = path.as_ref();
        let canonical = fs::canonicalize(path)
            .map_err(|error| LoadError::open(path, format!("cannot access library: {error}")))?;
        if !canonical.is_file() {
            return Err(LoadError::open(
                &canonical,
                "library path is not a regular file",
            ));
        }
        let inner = platform::PlatformLibrary::open(&canonical)
            .map_err(|message| LoadError::open(&canonical, message))?;
        Ok(Self {
            inner,
            path: canonical,
        })
    }

    /// Canonical path of the loaded library.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Resolves an exported symbol.
    ///
    /// # Safety
    ///
    /// The caller must know the symbol's true signature and lifetime. The
    /// returned address is only valid while this library remains loaded.
    pub unsafe fn resolve(&self, symbol: &CStr) -> Result<*mut c_void, LoadError> {
        // SAFETY: platform lookup does not dereference the symbol pointer.
        unsafe { self.inner.resolve(symbol) }.map_err(|message| {
            LoadError::symbol_error(&self.path, symbol.to_string_lossy().into_owned(), message)
        })
    }
}

impl fmt::Debug for DynamicLibrary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DynamicLibrary")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// Category of a [`LoadError`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum LoadErrorKind {
    /// The library could not be opened.
    Open,
    /// The library was open but the symbol was not found.
    Symbol,
}

/// Failure to open a library or resolve a symbol.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoadError {
    kind: LoadErrorKind,
    path: PathBuf,
    symbol: Option<String>,
    message: String,
}

impl LoadError {
    fn open(path: &Path, message: impl Into<String>) -> Self {
        Self {
            kind: LoadErrorKind::Open,
            path: path.to_path_buf(),
            symbol: None,
            message: message.into(),
        }
    }

    fn symbol_error(path: &Path, symbol: String, message: impl Into<String>) -> Self {
        Self {
            kind: LoadErrorKind::Symbol,
            path: path.to_path_buf(),
            symbol: Some(symbol),
            message: message.into(),
        }
    }

    /// Returns the failure category.
    pub fn kind(&self) -> LoadErrorKind {
        self.kind
    }

    /// Returns the affected library path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the requested symbol, if resolution failed.
    pub fn symbol_name(&self) -> Option<&str> {
        self.symbol.as_deref()
    }

    /// Returns the operating-system error detail.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            LoadErrorKind::Open => {
                write!(
                    f,
                    "failed to load native library '{}': {}",
                    self.path.display(),
                    self.message
                )
            }
            LoadErrorKind::Symbol => write!(
                f,
                "failed to resolve symbol '{}' in '{}': {}",
                self.symbol.as_deref().unwrap_or("<unknown>"),
                self.path.display(),
                self.message
            ),
        }
    }
}

impl std::error::Error for LoadError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_names_are_well_formed() {
        let extension = library_extension();
        assert!(!extension.is_empty());
        assert!(!extension.starts_with('.'));
        let name = library_file_name("sample_plugin");
        assert!(name.ends_with(extension));
        assert!(name.starts_with(library_prefix()));
        assert!(is_library_file(Path::new(&name)));
    }

    #[test]
    fn unrelated_files_are_not_libraries() {
        assert!(!is_library_file(Path::new("README.md")));
        assert!(!is_library_file(Path::new("plugin.txt")));
    }

    #[test]
    fn file_identity_is_stable_and_changes_with_content() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = std::env::temp_dir().join(format!(
            "rcpl-loader-identity-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("artifact.bin");
        fs::write(&path, b"one").unwrap();
        let first = file_identity(&path).unwrap();
        let second = file_identity(&path).unwrap();
        assert_eq!(first, second);

        fs::write(&path, b"a different length").unwrap();
        let third = file_identity(&path).unwrap();
        assert_ne!(first, third);
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn missing_library_reports_open_error() {
        let error = DynamicLibrary::open("definitely-not-a-real-library-file")
            .expect_err("missing file must fail");
        assert_eq!(error.kind(), LoadErrorKind::Open);
    }
}
