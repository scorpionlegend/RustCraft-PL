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
//!
//! # Crate boundary
//!
//! This crate must stay free of application metadata formats and host
//! extensions. Manifest parsers, `serde`, TOML/JSON values, package-database
//! records, and host-specific typed metadata belong in `rcpl-metadata` or the
//! host application. A unit test enforces that `rcpl-abi` has no runtime
//! dependencies.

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

#[cfg(test)]
mod layout_tests;

/// The ABI version implemented by this crate.
pub const ABI_VERSION: AbiVersion = AbiVersion::new(1, 0, 0);

#[cfg(test)]
mod boundary_tests {
    #[test]
    fn abi_has_no_application_metadata_dependencies() {
        let manifest = include_str!("../Cargo.toml");
        let mut in_dependencies = false;
        let mut dependency_count = 0usize;
        let mut first_dependency = None;
        for line in manifest.lines() {
            let line = line.trim();
            if line.starts_with('[') && line.ends_with(']') {
                let table = line.trim_start_matches('[').trim_end_matches(']');
                in_dependencies = table == "dependencies" || table.ends_with(".dependencies");
                continue;
            }
            if in_dependencies && !line.is_empty() && !line.starts_with('#') {
                dependency_count += 1;
                if first_dependency.is_none() {
                    first_dependency = Some(line);
                }
            }
        }
        assert_eq!(
            dependency_count, 0,
            "rcpl-abi must not have runtime dependencies (metadata formats belong in rcpl-metadata); first was {:?}",
            first_dependency
        );
    }
}
