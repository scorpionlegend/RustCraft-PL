use std::ffi::{c_void, CStr};
use std::fmt;
use std::io;
use std::path::Path;

/// Returns the native library extension without a leading dot.
pub const fn library_extension() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "dll"
    }
    #[cfg(target_os = "macos")]
    {
        "dylib"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "so"
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        compile_error!("RCPL native loading currently supports Windows and Unix-like targets");
    }
}

/// Returns the conventional native library filename prefix.
pub const fn library_prefix() -> &'static str {
    if cfg!(target_os = "windows") {
        ""
    } else {
        "lib"
    }
}

/// Builds a conventional library filename from a plugin base name.
pub fn library_file_name(base: &str) -> String {
    format!("{}{}.{}", library_prefix(), base, library_extension())
}

/// Returns whether the path has the platform's native library extension.
pub fn is_library_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(library_extension()))
}

/// Platform-owned module handle.
pub(crate) struct PlatformLibrary {
    handle: *mut c_void,
}

// An operating-system module handle may be moved between threads. Access to
// plugin code is separately constrained by the RCPL runtime.
unsafe impl Send for PlatformLibrary {}

impl PlatformLibrary {
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        imp::platform_open(path).map(|handle| Self { handle })
    }

    pub(crate) unsafe fn resolve(&self, symbol: &CStr) -> Result<*mut c_void, String> {
        // SAFETY: the caller upholds the symbol/lifetime contract.
        unsafe { imp::platform_resolve(self.handle, symbol) }
    }
}

impl fmt::Debug for PlatformLibrary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlatformLibrary")
            .field("handle", &self.handle)
            .finish()
    }
}

impl Drop for PlatformLibrary {
    fn drop(&mut self) {
        imp::platform_close(self.handle);
    }
}

pub(crate) fn platform_file_identity(
    path: &Path,
    metadata: &std::fs::Metadata,
) -> io::Result<(u64, u64)> {
    imp::platform_file_identity(path, metadata)
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    // Restrict dependency search to the plugin directory plus the standard
    // safe search locations instead of the current working directory.
    const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
    const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x0000_1000;

    #[link(name = "kernel32")]
    extern "system" {
        #[link_name = "LoadLibraryExW"]
        fn load_library_ex_w(file_name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        #[link_name = "GetProcAddress"]
        fn get_proc_address(module: *mut c_void, name: *const i8) -> *mut c_void;
        #[link_name = "FreeLibrary"]
        fn free_library(module: *mut c_void) -> i32;
        #[link_name = "GetFileInformationByHandle"]
        fn get_file_information_by_handle(
            file: *mut c_void,
            information: *mut ByHandleFileInformation,
        ) -> i32;
    }

    #[repr(C)]
    struct ByHandleFileInformation {
        _file_attributes: u32,
        _creation_time: [u32; 2],
        _last_access_time: [u32; 2],
        _last_write_time: [u32; 2],
        volume_serial_number: u32,
        _file_size_high: u32,
        _file_size_low: u32,
        _number_of_links: u32,
        file_index_high: u32,
        file_index_low: u32,
    }

    pub(crate) fn platform_file_identity(
        path: &Path,
        _metadata: &std::fs::Metadata,
    ) -> io::Result<(u64, u64)> {
        use std::os::windows::io::AsRawHandle;

        let file = std::fs::File::open(path)?;
        // SAFETY: the structure contains only integer fields and zero is valid.
        let mut information: ByHandleFileInformation = unsafe { std::mem::zeroed() };
        // SAFETY: the file handle is live and `information` is writable.
        let result =
            unsafe { get_file_information_by_handle(file.as_raw_handle(), &mut information) };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        let file_index =
            ((information.file_index_high as u64) << 32) | information.file_index_low as u64;
        Ok((information.volume_serial_number as u64, file_index))
    }

    pub(crate) fn platform_open(path: &Path) -> Result<*mut c_void, String> {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err("library path contains an embedded NUL".into());
        }
        wide.push(0);
        // SAFETY: the path is NUL-terminated UTF-16 and `file` is reserved/null.
        let handle = unsafe {
            load_library_ex_w(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            )
        };
        if handle.is_null() {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(handle)
        }
    }

    pub(crate) unsafe fn platform_resolve(
        handle: *mut c_void,
        symbol: &CStr,
    ) -> Result<*mut c_void, String> {
        // SAFETY: `handle` is a live module and `symbol` is NUL-terminated.
        let address = unsafe { get_proc_address(handle, symbol.as_ptr()) };
        if address.is_null() {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(0) {
                Err(format!(
                    "symbol '{}' was not found",
                    symbol.to_string_lossy()
                ))
            } else {
                Err(error.to_string())
            }
        } else {
            Ok(address)
        }
    }

    pub(crate) fn platform_close(handle: *mut c_void) {
        if !handle.is_null() {
            // SAFETY: this handle was returned by LoadLibraryExW and is closed once.
            unsafe {
                free_library(handle);
            }
        }
    }
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::ffi::{c_char, c_int, CString};
    use std::os::unix::ffi::OsStrExt;

    #[cfg(target_os = "macos")]
    const RTLD_LOCAL: c_int = 0x4;
    #[cfg(not(target_os = "macos"))]
    const RTLD_LOCAL: c_int = 0;
    const RTLD_NOW: c_int = 0x2;

    #[cfg_attr(
        any(target_os = "android", all(target_os = "linux", target_env = "gnu")),
        link(name = "dl")
    )]
    extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
        fn dlerror() -> *const c_char;
    }

    unsafe fn take_error() -> String {
        // SAFETY: dlerror returns either null or a NUL-terminated static message.
        let pointer = unsafe { dlerror() };
        if pointer.is_null() {
            "unknown dynamic loader error".into()
        } else {
            // SAFETY: non-null dlerror result is a valid C string.
            unsafe { CStr::from_ptr(pointer) }
                .to_string_lossy()
                .into_owned()
        }
    }

    pub(crate) fn platform_open(path: &Path) -> Result<*mut c_void, String> {
        let path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| "library path contains an embedded NUL".to_string())?;
        // Clear any stale loader error.
        // SAFETY: dlerror has no preconditions.
        unsafe {
            dlerror();
        }
        // SAFETY: `path` is NUL-terminated and the flags are valid constants.
        let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
        if handle.is_null() {
            // SAFETY: reading the loader's thread-local error is safe here.
            Err(unsafe { take_error() })
        } else {
            Ok(handle)
        }
    }

    pub(crate) unsafe fn platform_resolve(
        handle: *mut c_void,
        symbol: &CStr,
    ) -> Result<*mut c_void, String> {
        // Clear any stale loader error.
        // SAFETY: dlerror has no preconditions.
        unsafe {
            dlerror();
        }
        // SAFETY: `handle` is live and `symbol` is NUL-terminated.
        let address = unsafe { dlsym(handle, symbol.as_ptr()) };
        // dlsym can legitimately return null for a null-valued symbol, so
        // consult dlerror as well.
        // SAFETY: reading the loader's thread-local error is safe here.
        let error = unsafe { dlerror() };
        if !error.is_null() {
            // SAFETY: dlerror returned a valid C string.
            Err(unsafe { CStr::from_ptr(error) }
                .to_string_lossy()
                .into_owned())
        } else {
            Ok(address)
        }
    }

    pub(crate) fn platform_close(handle: *mut c_void) {
        if !handle.is_null() {
            // SAFETY: this handle came from dlopen and is closed exactly once.
            unsafe {
                dlclose(handle);
            }
        }
    }

    pub(crate) fn platform_file_identity(
        _path: &Path,
        metadata: &std::fs::Metadata,
    ) -> std::io::Result<(u64, u64)> {
        use std::os::unix::fs::MetadataExt;
        Ok((metadata.dev(), metadata.ino()))
    }
}
