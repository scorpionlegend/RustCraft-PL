//! Host-defined service and plugin API contract for the RCPL examples.
//!
//! This crate is intentionally **outside** RCPL. It demonstrates how an
//! application defines its own opaque, versioned service exposed to plugins and
//! its own typed plugin API resolved by symbol.
//!
//! Native ABIs are trust boundaries. These types are C-layout and versioned,
//! but the host and plugin must still trust each other's machine code.

#![warn(missing_docs)]

use rcpl_abi::{status, RcplError, RcplStatus, RcplStr};
use std::ffi::c_void;
use std::fmt;

/// Name of the host greeter service.
pub const GREETER_SERVICE_NAME: &str = "example.greeter";

/// ABI version of [`GreeterServiceV1`].
pub const GREETER_SERVICE_ABI_VERSION: u32 = 1;

/// Export name of the typed plugin API getter.
pub const PLUGIN_API_SYMBOL: &str = "rcpl_example_plugin_api_v1";

/// ABI version of [`PluginApiV1`].
pub const PLUGIN_API_ABI_VERSION: u32 = 1;

/// Error returned by an example host-defined API call.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApiCallError {
    /// ABI status code.
    pub status: RcplStatus,
    /// Human-readable detail.
    pub message: String,
}

impl ApiCallError {
    /// Creates an error.
    pub fn new(status: RcplStatus, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

impl fmt::Display for ApiCallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "example API error ({}): {}", self.status, self.message)
    }
}

impl std::error::Error for ApiCallError {}

fn abi_str(value: &str) -> RcplStr {
    RcplStr {
        ptr: value.as_ptr(),
        len: value.len(),
    }
}

fn call_error(status: RcplStatus, error: &RcplError) -> ApiCallError {
    let message = if error.message().is_empty() {
        format!("ABI call returned status {status}")
    } else {
        error.message().to_owned()
    };
    ApiCallError::new(status, message)
}

/// Function pointer implemented by the host for the greeter service.
pub type GreetFn =
    unsafe extern "C" fn(context: *mut c_void, name: RcplStr, error: *mut RcplError) -> RcplStatus;

/// Opaque, versioned service the host exposes to plugins.
///
/// The host owns the value. A plugin receives a pointer through RCPL's generic
/// service lookup and must release it through the matching host callback.
#[repr(C)]
pub struct GreeterServiceV1 {
    abi_version: u32,
    struct_size: usize,
    context: *mut c_void,
    greet: Option<GreetFn>,
    reserved: [usize; 2],
}

impl GreeterServiceV1 {
    /// Creates a service table. Called by the host.
    pub fn new(context: *mut c_void, greet: GreetFn) -> Self {
        Self {
            abi_version: GREETER_SERVICE_ABI_VERSION,
            struct_size: std::mem::size_of::<Self>(),
            context,
            greet: Some(greet),
            reserved: [0; 2],
        }
    }

    /// Returns whether this plugin understands the host's service layout.
    pub fn is_compatible(&self) -> bool {
        self.abi_version == GREETER_SERVICE_ABI_VERSION
            && self.struct_size >= std::mem::size_of::<Self>()
            && self.greet.is_some()
    }

    /// Calls the host greeter.
    ///
    /// # Safety
    ///
    /// This value must point to a live service table supplied by the host, and
    /// `context` must remain valid for the call.
    pub unsafe fn greet(&self, name: &str) -> Result<(), ApiCallError> {
        if !self.is_compatible() {
            return Err(ApiCallError::new(
                status::INVALID_ARGUMENT,
                "greeter service version or layout is incompatible",
            ));
        }
        let greet = self.greet.expect("compatibility checked");
        let mut error = RcplError::new(status::INTERNAL);
        // SAFETY: the caller guarantees the table and context are live.
        let result = unsafe { greet(self.context, abi_str(name), &mut error) };
        if result == status::OK {
            Ok(())
        } else {
            Err(call_error(result, &error))
        }
    }
}

/// Function pointer implemented by the plugin for the host-defined API.
pub type EchoFn = unsafe extern "C" fn(
    message: RcplStr,
    output: *mut u8,
    output_capacity: usize,
    written: *mut usize,
    error: *mut RcplError,
) -> RcplStatus;

/// Typed API a plugin exposes to the host.
#[repr(C)]
pub struct PluginApiV1 {
    abi_version: u32,
    struct_size: usize,
    echo: Option<EchoFn>,
    reserved: [usize; 2],
}

impl PluginApiV1 {
    /// Creates the API table. Called by the plugin.
    pub const fn new(echo: EchoFn) -> Self {
        Self {
            abi_version: PLUGIN_API_ABI_VERSION,
            struct_size: std::mem::size_of::<Self>(),
            echo: Some(echo),
            reserved: [0; 2],
        }
    }

    /// Returns whether the host understands this plugin API layout.
    pub fn is_compatible(&self) -> bool {
        self.abi_version == PLUGIN_API_ABI_VERSION
            && self.struct_size >= std::mem::size_of::<Self>()
            && self.echo.is_some()
    }

    /// Calls the plugin's echo function into a host-owned buffer.
    ///
    /// # Safety
    ///
    /// This value must point to a live API table supplied by the plugin, and
    /// the plugin must remain loaded for the call.
    pub unsafe fn echo(&self, message: &str, output: &mut [u8]) -> Result<String, ApiCallError> {
        if !self.is_compatible() {
            return Err(ApiCallError::new(
                status::INVALID_ARGUMENT,
                "plugin API version or layout is incompatible",
            ));
        }
        let echo = self.echo.expect("compatibility checked");
        let mut written = 0usize;
        let mut error = RcplError::new(status::INTERNAL);
        // SAFETY: the caller guarantees the table is live. The buffer and out
        // pointer are valid for the call.
        let result = unsafe {
            echo(
                abi_str(message),
                output.as_mut_ptr(),
                output.len(),
                &mut written,
                &mut error,
            )
        };
        if result != status::OK {
            return Err(call_error(result, &error));
        }
        if written > output.len() {
            return Err(ApiCallError::new(
                status::INTERNAL,
                "plugin reported writing beyond the host buffer",
            ));
        }
        let echoed = std::str::from_utf8(&output[..written]).map_err(|error| {
            ApiCallError::new(
                status::INVALID_ARGUMENT,
                format!("plugin returned invalid UTF-8: {error}"),
            )
        })?;
        Ok(echoed.to_owned())
    }
}

/// Signature of the exported plugin API getter.
pub type PluginApiGetFn = unsafe extern "C" fn() -> *const PluginApiV1;
