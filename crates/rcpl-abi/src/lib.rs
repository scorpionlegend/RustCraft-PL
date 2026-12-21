//! The stable, versioned ABI shared by RCPL hosts and native plugins.
//!
//! `rcpl-abi` deliberately contains no host application logic, no loader, and
//! no allocator. It defines only the data and function-pointer types that cross
//! a native library boundary. Both sides of the boundary must agree on this
//! crate's ABI version.
//!
//! # Core rules
//!
//! * Structures crossing the boundary are `#[repr(C)]`.
//! * Exported entry points are `extern "C"`.
//! * Strings are borrowed pointer/length pairs owned by the producer.
//! * Errors are written into fixed-capacity host-owned buffers.
//! * Plugin state is an opaque handle owned by the plugin.
//! * No Rust collection or trait object crosses the boundary.
//! * A panic must never unwind through an exported function.
//!
//! Native plugins are trusted code. This ABI makes interfaces explicit and
//! versioned; it does not sandbox a plugin or make malicious native code safe.

#![no_std]
#![forbid(unsafe_op_in_unsafe_fn)]
#![warn(missing_docs)]

mod error;
mod host;
mod plugin;
mod string;
mod version;

pub use error::{status, RcplError, RcplStatus, ERROR_MESSAGE_CAPACITY};
pub use host::{
    log_level, HostAcquireServiceFn, HostApi, HostEventFn, HostLogFn, HostReleaseServiceFn,
};
pub use plugin::{
    dependency_flags, PluginCreateFn, PluginDependency, PluginDependencyList, PluginDescriptor,
    PluginDescriptorFn, PluginDestroyFn, PluginHandle, PluginHandlePtr, PluginStartFn,
    PluginStopFn, PLUGIN_DESCRIPTOR_MAGIC, PLUGIN_DESCRIPTOR_SYMBOL,
};
pub use string::{
    AbiListError, AbiStringError, RcplStr, RcplStrList, MAX_ABI_LIST_LEN, MAX_ABI_STRING_LEN,
};
pub use version::{check_abi_compatibility, AbiCompatibility, AbiVersion};

/// The ABI version implemented by this crate.
pub const ABI_VERSION: AbiVersion = AbiVersion::new(1, 0, 0);
