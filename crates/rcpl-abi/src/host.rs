use core::ffi::c_void;
use core::fmt;

use crate::error::{RcplError, RcplStatus};
use crate::string::RcplStr;
use crate::version::AbiVersion;

/// Stable log levels passed to the host log callback.
pub mod log_level {
    /// Fine-grained tracing.
    pub const TRACE: u32 = 0;
    /// Developer diagnostics.
    pub const DEBUG: u32 = 1;
    /// Normal informational messages.
    pub const INFO: u32 = 2;
    /// Recoverable problems.
    pub const WARN: u32 = 3;
    /// Serious failures.
    pub const ERROR: u32 = 4;
}

/// Function pointer used by a plugin to write a log message.
///
/// The callback must not unwind. The string is valid only for the duration of
/// the call.
pub type HostLogFn = extern "C" fn(host: *mut c_void, level: u32, message: RcplStr);

/// Function pointer used by a plugin to emit an application-defined event.
///
/// The callback must not unwind. Strings are valid only for the duration of
/// the call.
pub type HostEventFn = extern "C" fn(host: *mut c_void, event: RcplStr, payload: RcplStr);

/// Function pointer used to acquire a host-defined service.
///
/// On success, `out_service` receives an opaque pointer owned by the host. The
/// plugin must return it through [`HostReleaseServiceFn`]. On failure, a
/// non-zero status is returned and `error` may be populated.
pub type HostAcquireServiceFn = extern "C" fn(
    host: *mut c_void,
    name: RcplStr,
    out_service: *mut *mut c_void,
    error: *mut RcplError,
) -> RcplStatus;

/// Function pointer used to release a service acquired from the host.
pub type HostReleaseServiceFn = extern "C" fn(host: *mut c_void, service: *mut c_void);

/// Host-provided function table passed to a plugin during initialization.
///
/// The host owns this table and the `host_context`. Both remain valid until
/// the plugin's destroy function returns. Optional callbacks are represented
/// by null function pointers.
///
/// Fields are only appended in future minor ABI revisions; consumers must
/// check [`HostApi::is_size_compatible`] before using v1 fields.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostApi {
    /// Size of this structure in bytes, as known by the host.
    pub struct_size: usize,
    /// Host ABI version.
    pub abi_version: AbiVersion,
    /// Opaque host-owned context passed back to every callback.
    pub host_context: *mut c_void,
    /// Optional logging callback.
    pub log: Option<HostLogFn>,
    /// Optional application event callback.
    pub emit_event: Option<HostEventFn>,
    /// Optional service lookup callback.
    pub acquire_service: Option<HostAcquireServiceFn>,
    /// Optional service release callback.
    pub release_service: Option<HostReleaseServiceFn>,
    reserved: [usize; 4],
}

impl HostApi {
    /// Size of the v1 host API structure.
    pub const V1_SIZE: usize = core::mem::size_of::<Self>();

    /// Creates a host API table.
    ///
    /// `reserved` exists for ABI layout stability and must be zero.
    pub const fn new(
        abi_version: AbiVersion,
        host_context: *mut c_void,
        log: Option<HostLogFn>,
        emit_event: Option<HostEventFn>,
        acquire_service: Option<HostAcquireServiceFn>,
        release_service: Option<HostReleaseServiceFn>,
    ) -> Self {
        Self {
            struct_size: Self::V1_SIZE,
            abi_version,
            host_context,
            log,
            emit_event,
            acquire_service,
            release_service,
            reserved: [0; 4],
        }
    }

    /// Returns whether the table is large enough to contain all v1 fields.
    pub const fn is_size_compatible(&self) -> bool {
        self.struct_size >= Self::V1_SIZE
    }

    /// Returns whether callbacks requiring a context have a usable context.
    pub fn has_valid_context(&self) -> bool {
        let has_callbacks = self.log.is_some()
            || self.emit_event.is_some()
            || self.acquire_service.is_some()
            || self.release_service.is_some();
        !has_callbacks || !self.host_context.is_null()
    }
}

impl fmt::Debug for HostApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostApi")
            .field("struct_size", &self.struct_size)
            .field("abi_version", &self.abi_version)
            .field("host_context", &self.host_context)
            .field("has_log", &self.log.is_some())
            .field("has_emit_event", &self.emit_event.is_some())
            .field("has_acquire_service", &self.acquire_service.is_some())
            .field("has_release_service", &self.release_service.is_some())
            .finish()
    }
}
