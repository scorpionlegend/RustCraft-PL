//! Developer conveniences for RCPL plugin authors.
//!
//! The SDK stays thin: it provides a descriptor macro, panic guards for
//! exported functions, and a small typed wrapper around [`rcpl_abi::HostApi`].
//! Plugin state, behavior, and ownership remain entirely yours.

#![warn(missing_docs)]
#![forbid(unsafe_op_in_unsafe_fn)]

use std::any::Any;
use std::ffi::c_void;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};

pub use rcpl_abi;

use rcpl_abi::{
    check_abi_compatibility, status, AbiCompatibility, AbiVersion, HostApi, RcplError, RcplStatus,
    RcplStr, ABI_VERSION,
};

/// Executes plugin code and converts an unwinding panic into an ABI status.
///
/// Call this from inside an exported `extern "C"` function. The panic is caught
/// while still inside the plugin, so it never unwinds through the ABI boundary.
///
/// ```
/// use rcpl_abi::{status, RcplError};
///
/// let mut error = RcplError::new(status::OK);
/// let result = rcpl_sdk::guard(&mut error, |_error| status::OK);
/// assert_eq!(result, status::OK);
/// ```
pub fn guard<F>(error: &mut RcplError, body: F) -> RcplStatus
where
    F: FnOnce(&mut RcplError) -> RcplStatus,
{
    match catch_unwind(AssertUnwindSafe(|| body(error))) {
        Ok(status) => status,
        Err(payload) => {
            let message = panic_message(payload.as_ref());
            error.set(status::PANIC, &format!("plugin panicked: {message}"));
            status::PANIC
        }
    }
}

/// Executes a destructor-like function, swallowing any panic.
///
/// A destroy entry point returns no status. Plugins should still avoid
/// panicking, but this guard ensures a caught panic cannot cross the boundary.
pub fn guard_destroy<F>(body: F)
where
    F: FnOnce(),
{
    let _ = catch_unwind(AssertUnwindSafe(body));
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "<non-string panic payload>".to_owned()
    }
}

/// Returns dependency flags for a descriptor macro invocation.
///
/// This is public only because it is used by macro expansion.
#[doc(hidden)]
pub const fn dependency_flags(optional: bool) -> u32 {
    if optional {
        rcpl_abi::dependency_flags::OPTIONAL
    } else {
        0
    }
}

/// Declares and exports a v1 RCPL plugin descriptor.
///
/// Invoke once per plugin library at module scope. Lifecycle functions must
/// match [`rcpl_abi::PluginCreateFn`], [`rcpl_abi::PluginStartFn`],
/// [`rcpl_abi::PluginStopFn`], and [`rcpl_abi::PluginDestroyFn`].
///
/// ```
/// use rcpl_sdk::rcpl_abi::{RcplError, HostApi, PluginHandlePtr};
///
/// unsafe extern "C" fn create(
///     _host: *const HostApi,
///     out: *mut PluginHandlePtr,
///     _error: *mut RcplError,
/// ) -> i32 {
///     unsafe { *out = std::ptr::null_mut() };
///     0
/// }
/// unsafe extern "C" fn start(_handle: PluginHandlePtr, _error: *mut RcplError) -> i32 { 0 }
/// unsafe extern "C" fn stop(_handle: PluginHandlePtr, _error: *mut RcplError) -> i32 { 0 }
/// unsafe extern "C" fn destroy(_handle: PluginHandlePtr) {}
///
/// rcpl_sdk::declare_plugin! {
///     id: "com.example.documented",
///     name: "Documented plugin",
///     version: env!("CARGO_PKG_VERSION"),
///     description: "A documentation example.",
///     authors: ["RCPL contributors"],
///     license: "MIT",
///     homepage: "",
///     capabilities: [],
///     dependencies: [],
///     create: create,
///     start: start,
///     stop: stop,
///     destroy: destroy,
/// }
/// ```
#[macro_export]
macro_rules! declare_plugin {
    (
        id: $id:expr,
        name: $name:expr,
        version: $version:expr,
        description: $description:expr,
        authors: [ $($author:expr),* $(,)? ],
        license: $license:expr,
        homepage: $homepage:expr,
        capabilities: [ $($capability:expr),* $(,)? ],
        dependencies: [ $( { id: $dep_id:expr, requirement: $dep_requirement:expr, optional: $dep_optional:expr } ),* $(,)? ],
        create: $create:path,
        start: $start:path,
        stop: $stop:path,
        destroy: $destroy:path $(,)?
    ) => {
        #[doc(hidden)]
        static __RCPL_AUTHORS: &[$crate::rcpl_abi::RcplStr] = &[
            $($crate::rcpl_abi::RcplStr::from_static($author)),*
        ];
        #[doc(hidden)]
        static __RCPL_CAPABILITIES: &[$crate::rcpl_abi::RcplStr] = &[
            $($crate::rcpl_abi::RcplStr::from_static($capability)),*
        ];
        #[doc(hidden)]
        static __RCPL_DEPENDENCIES: &[$crate::rcpl_abi::PluginDependency] = &[
            $($crate::rcpl_abi::PluginDependency::new(
                $crate::rcpl_abi::RcplStr::from_static($dep_id),
                $crate::rcpl_abi::RcplStr::from_static($dep_requirement),
                $crate::dependency_flags($dep_optional),
            )),*
        ];
        #[doc(hidden)]
        static __RCPL_DESCRIPTOR: $crate::rcpl_abi::PluginDescriptor =
            $crate::rcpl_abi::PluginDescriptor::new(
                $crate::rcpl_abi::ABI_VERSION,
                $crate::rcpl_abi::RcplStr::from_static($id),
                $crate::rcpl_abi::RcplStr::from_static($name),
                $crate::rcpl_abi::RcplStr::from_static($version),
                $crate::rcpl_abi::RcplStr::from_static($description),
                $crate::rcpl_abi::RcplStrList::from_static(__RCPL_AUTHORS),
                $crate::rcpl_abi::RcplStr::from_static($license),
                $crate::rcpl_abi::RcplStr::from_static($homepage),
                $crate::rcpl_abi::PluginDependencyList::from_static(__RCPL_DEPENDENCIES),
                $crate::rcpl_abi::RcplStrList::from_static(__RCPL_CAPABILITIES),
                $create,
                $start,
                $stop,
                $destroy,
            );

        /// Exported RCPL v1 descriptor entry point.
        ///
        /// # Safety
        ///
        /// The returned descriptor is valid while the library remains loaded.
        #[no_mangle]
        pub unsafe extern "C" fn rcpl_plugin_descriptor_v1(
        ) -> *const $crate::rcpl_abi::PluginDescriptor {
            &__RCPL_DESCRIPTOR
        }
    };
}

/// Error validating the host API table passed to a plugin.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum HostApiError {
    /// The host supplied a null pointer.
    Null,
    /// The host table pointer is not aligned for `HostApi`.
    Misaligned,
    /// The host table is smaller than the v1 layout.
    TooSmall {
        /// Declared size.
        actual: usize,
        /// Required size.
        required: usize,
    },
    /// The host ABI cannot run this plugin.
    Incompatible(AbiCompatibility),
    /// Callbacks were present without a host context.
    MissingContext,
}

impl fmt::Display for HostApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("host API pointer is null"),
            Self::Misaligned => f.write_str("host API pointer is misaligned"),
            Self::TooSmall { actual, required } => {
                write!(
                    f,
                    "host API is {actual} bytes; at least {required} are required"
                )
            }
            Self::Incompatible(compatibility) => {
                write!(f, "incompatible host ABI: {compatibility}")
            }
            Self::MissingContext => f.write_str("host API callbacks are missing a host context"),
        }
    }
}

impl std::error::Error for HostApiError {}

/// Prefix read before trusting a host-provided `HostApi::struct_size`.
#[repr(C)]
#[derive(Clone, Copy)]
struct HostApiHeader {
    struct_size: usize,
    abi_version: AbiVersion,
}

/// A validated copy of the host API table.
///
/// The host context remains valid until the plugin's destroy function returns,
/// so this value may be stored in plugin state. Host callbacks are required by
/// the ABI contract to be thread-safe, so this wrapper can be shared with
/// plugin worker threads.
#[derive(Clone, Copy)]
pub struct Host {
    api: HostApi,
}

// SAFETY: the ABI requires host callbacks to be callable from plugin-created
// threads and the host context to outlive the plugin instance. The wrapper
// exposes no operation that mutates Rust-owned state; it only forwards to
// thread-safe host callbacks. A host that violates the callback contract
// violates the ABI, just as it would by returning an invalid pointer.
unsafe impl Send for Host {}
// SAFETY: as above; concurrent calls invoke only the host's thread-safe
// callbacks.
unsafe impl Sync for Host {}

impl Host {
    /// Validates a host API pointer supplied to a plugin.
    ///
    /// # Safety
    ///
    /// `api` must be null or point to a readable [`HostApi`] that remains valid
    /// for the plugin's lifetime.
    pub unsafe fn from_raw(api: *const HostApi) -> Result<Self, HostApiError> {
        if api.is_null() {
            return Err(HostApiError::Null);
        }
        if (api as usize) % core::mem::align_of::<HostApi>() != 0 {
            return Err(HostApiError::Misaligned);
        }
        // Read only the stable prefix before trusting the table's size. An
        // older host may have a smaller HostApi than this plugin knows about.
        // SAFETY: non-null and aligned; the host promises a readable table.
        let header = unsafe { api.cast::<HostApiHeader>().read() };
        if header.struct_size < HostApi::V1_SIZE {
            return Err(HostApiError::TooSmall {
                actual: header.struct_size,
                required: HostApi::V1_SIZE,
            });
        }
        let compatibility = check_abi_compatibility(ABI_VERSION, header.abi_version);
        if !compatibility.is_compatible() {
            return Err(HostApiError::Incompatible(compatibility));
        }
        // SAFETY: the host declared at least the v1 size and the pointer was
        // checked for null/alignment.
        let api = unsafe { *api };
        if !api.has_valid_context() {
            return Err(HostApiError::MissingContext);
        }
        Ok(Self { api })
    }

    /// Returns the host's ABI version.
    pub fn abi_version(&self) -> AbiVersion {
        self.api.abi_version
    }

    /// Writes a log message if the host provides a logger.
    pub fn log(&self, level: u32, message: &str) {
        if let Some(log) = self.api.log {
            log(self.api.host_context, level, abi_str(message));
        }
    }

    /// Emits an application-defined event if the host supports events.
    pub fn emit_event(&self, event: &str, payload: &str) {
        if let Some(emit) = self.api.emit_event {
            emit(self.api.host_context, abi_str(event), abi_str(payload));
        }
    }

    /// Acquires a host-defined service.
    ///
    /// The returned value releases the service when dropped.
    pub fn acquire_service(&self, name: &str) -> Result<HostService, ServiceError> {
        let acquire = self.api.acquire_service.ok_or_else(|| ServiceError {
            status: status::NOT_SUPPORTED,
            message: "host does not provide service lookup".into(),
        })?;
        if self.api.release_service.is_none() {
            return Err(ServiceError {
                status: status::INTERNAL,
                message: "host provides acquire_service without release_service".into(),
            });
        }
        let mut raw = std::ptr::null_mut();
        let mut error = RcplError::new(status::INTERNAL);
        let result = acquire(self.api.host_context, abi_str(name), &mut raw, &mut error);
        if result != status::OK {
            return Err(ServiceError {
                status: result,
                message: if error.message().is_empty() {
                    format!("host returned status {result}")
                } else {
                    error.message().to_owned()
                },
            });
        }
        if raw.is_null() {
            return Err(ServiceError {
                status: status::INTERNAL,
                message: "host returned a null service pointer".into(),
            });
        }
        Ok(HostService { api: self.api, raw })
    }
}

impl fmt::Debug for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Host")
            .field("abi_version", &self.api.abi_version)
            .finish_non_exhaustive()
    }
}

fn abi_str(value: &str) -> RcplStr {
    RcplStr {
        ptr: value.as_ptr(),
        len: value.len(),
    }
}

/// A host service acquired by a plugin.
///
/// Dropping it calls the host's release callback. The pointer is opaque and
/// must only be interpreted using the contract of the service that produced
/// it.
pub struct HostService {
    api: HostApi,
    raw: *mut c_void,
}

impl HostService {
    /// Returns the opaque host-owned pointer.
    pub fn as_ptr(&self) -> *mut c_void {
        self.raw
    }
}

impl fmt::Debug for HostService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostService")
            .field("ptr", &self.raw)
            .finish()
    }
}

impl Drop for HostService {
    fn drop(&mut self) {
        if let Some(release) = self.api.release_service {
            release(self.api.host_context, self.raw);
        }
    }
}

/// Failure to acquire a host service.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct ServiceError {
    /// ABI status code.
    pub status: RcplStatus,
    /// Human-readable detail.
    pub message: String,
}

impl ServiceError {
    /// Creates a service error.
    pub fn new(status: RcplStatus, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "failed to acquire host service ({}): {}",
            self.status, self.message
        )
    }
}

impl std::error::Error for ServiceError {}

#[cfg(test)]
mod tests {
    use super::*;
    use rcpl_abi::{HostEventFn, HostLogFn, PluginHandlePtr};

    unsafe extern "C" fn create(
        _host: *const HostApi,
        out: *mut PluginHandlePtr,
        _error: *mut RcplError,
    ) -> RcplStatus {
        // SAFETY: the host supplies a valid out pointer.
        unsafe { *out = std::ptr::null_mut() };
        status::OK
    }

    unsafe extern "C" fn start(_handle: PluginHandlePtr, _error: *mut RcplError) -> RcplStatus {
        status::OK
    }

    unsafe extern "C" fn stop(_handle: PluginHandlePtr, _error: *mut RcplError) -> RcplStatus {
        status::OK
    }

    unsafe extern "C" fn destroy(_handle: PluginHandlePtr) {}

    declare_plugin! {
        id: "com.example.sdk-test",
        name: "SDK test plugin",
        version: "1.2.3",
        description: "Descriptor macro test.",
        authors: ["A", "B"],
        license: "MIT",
        homepage: "",
        capabilities: ["test"],
        dependencies: [
            { id: "base", requirement: "^1", optional: false },
            { id: "extra", requirement: "^2", optional: true },
        ],
        create: create,
        start: start,
        stop: stop,
        destroy: destroy,
    }

    #[test]
    fn descriptor_macro_exports_expected_data() {
        // SAFETY: the descriptor is a static value owned by this test library.
        let descriptor = unsafe { &*rcpl_plugin_descriptor_v1() };
        assert_eq!(descriptor.magic, rcpl_abi::PLUGIN_DESCRIPTOR_MAGIC);
        // SAFETY: descriptor strings point at static literals.
        unsafe {
            assert_eq!(descriptor.id.as_str().unwrap(), "com.example.sdk-test");
            assert_eq!(descriptor.version.as_str().unwrap(), "1.2.3");
            assert_eq!(descriptor.authors.as_slice().unwrap().len(), 2);
            assert!(descriptor.dependencies.as_slice().unwrap()[1].is_optional());
        }
    }

    #[test]
    fn panic_guard_returns_panic_status_and_message() {
        let mut error = RcplError::new(status::OK);
        let result = guard(&mut error, |_error| panic!("intentional test panic"));
        assert_eq!(result, status::PANIC);
        assert!(error.message().contains("intentional test panic"));
    }

    #[test]
    fn host_api_header_is_a_layout_prefix() {
        let api = HostApi::new(
            ABI_VERSION,
            std::ptr::null_mut(),
            None::<HostLogFn>,
            None::<HostEventFn>,
            None,
            None,
        );
        // SAFETY: the header is intentionally a prefix of HostApi; this test
        // verifies that assumption on the current target.
        let header = unsafe { (&api as *const HostApi).cast::<HostApiHeader>().read() };
        assert_eq!(header.struct_size, api.struct_size);
        assert_eq!(header.abi_version, api.abi_version);
    }

    #[test]
    fn host_can_be_shared_with_worker_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Host>();
    }

    #[test]
    fn null_host_api_is_rejected() {
        // SAFETY: null is explicitly allowed by the contract.
        let error = unsafe { Host::from_raw(std::ptr::null()) }.unwrap_err();
        assert_eq!(error, HostApiError::Null);
    }

    #[test]
    fn misaligned_host_api_is_rejected_before_reading() {
        // SAFETY: alignment is checked before the pointer is read.
        let error = unsafe { Host::from_raw(1 as *const HostApi) }.unwrap_err();
        assert_eq!(error, HostApiError::Misaligned);
    }

    #[test]
    fn too_small_host_api_is_rejected() {
        let mut api = HostApi::new(
            ABI_VERSION,
            std::ptr::null_mut(),
            None::<HostLogFn>,
            None::<HostEventFn>,
            None,
            None,
        );
        api.struct_size = 0;
        // SAFETY: `api` is a valid local value for the duration of the call.
        let error = unsafe { Host::from_raw(&api) }.unwrap_err();
        assert!(matches!(error, HostApiError::TooSmall { .. }));
    }

    #[test]
    fn incompatible_host_abi_is_rejected() {
        let mut api = HostApi::new(
            rcpl_abi::AbiVersion::new(2, 0, 0),
            std::ptr::null_mut(),
            None::<HostLogFn>,
            None::<HostEventFn>,
            None,
            None,
        );
        api.struct_size = HostApi::V1_SIZE;
        // SAFETY: `api` is a valid local value for the duration of the call.
        let error = unsafe { Host::from_raw(&api) }.unwrap_err();
        assert!(matches!(error, HostApiError::Incompatible(_)));
    }
}
