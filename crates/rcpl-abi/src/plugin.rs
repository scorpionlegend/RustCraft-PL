use core::fmt;
use core::slice;

use crate::error::{RcplError, RcplStatus};
use crate::host::HostApi;
use crate::string::{AbiListError, RcplStr, RcplStrList, MAX_ABI_LIST_LEN};
use crate::version::AbiVersion;

/// Magic value at the start of every v1 plugin descriptor.
pub const PLUGIN_DESCRIPTOR_MAGIC: u64 = 0x5243_504C_504C_5547; // "RCPLPLUG"

/// Exported symbol a host resolves to obtain a v1 plugin descriptor.
///
/// The trailing NUL byte is included.
pub const PLUGIN_DESCRIPTOR_SYMBOL: &[u8] = b"rcpl_plugin_descriptor_v1\0";

/// An opaque pointer to plugin-owned state.
///
/// The host never dereferences it. The plugin owns the allocation behind it
/// and releases it in its destroy function.
#[repr(C)]
pub struct PluginHandle {
    _private: [u8; 0],
}

/// Pointer-sized opaque plugin instance handle.
pub type PluginHandlePtr = *mut PluginHandle;

/// Bit flags in [`PluginDependency::flags`].
pub mod dependency_flags {
    /// The dependency is optional; the plugin may run without it.
    pub const OPTIONAL: u32 = 1 << 0;
    /// All currently defined flags.
    pub const KNOWN: u32 = OPTIONAL;
}

/// A dependency declared by a plugin.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PluginDependency {
    /// Plugin identifier.
    pub id: RcplStr,
    /// Semantic-version requirement, for example `^1.2` or `>=2, <3`.
    pub version_requirement: RcplStr,
    /// Flags from [`dependency_flags`].
    pub flags: u32,
    reserved: u32,
}

impl PluginDependency {
    /// Creates a dependency declaration. `reserved` is always zero.
    pub const fn new(id: RcplStr, version_requirement: RcplStr, flags: u32) -> Self {
        Self {
            id,
            version_requirement,
            flags,
            reserved: 0,
        }
    }

    /// Returns whether the dependency is optional.
    pub const fn is_optional(&self) -> bool {
        self.flags & dependency_flags::OPTIONAL != 0
    }
}

impl fmt::Debug for PluginDependency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PluginDependency")
            .field("id", &self.id)
            .field("version_requirement", &self.version_requirement)
            .field("flags", &self.flags)
            .finish()
    }
}

/// A borrowed list of dependency declarations.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PluginDependencyList {
    /// Pointer to the first dependency.
    pub ptr: *const PluginDependency,
    /// Number of dependencies.
    pub len: usize,
}

impl PluginDependencyList {
    /// An empty dependency list.
    pub const EMPTY: Self = Self {
        ptr: core::ptr::null(),
        len: 0,
    };

    /// Builds a dependency list from a static slice.
    pub const fn from_static(values: &'static [PluginDependency]) -> Self {
        Self {
            ptr: values.as_ptr(),
            len: values.len(),
        }
    }

    /// Reads the dependency list.
    ///
    /// # Safety
    ///
    /// If non-empty, `ptr` must point to `len` valid dependencies that outlive
    /// the returned slice.
    pub unsafe fn as_slice(&self) -> Result<&[PluginDependency], AbiListError> {
        if self.len == 0 {
            return Ok(&[]);
        }
        if self.ptr.is_null() {
            return Err(AbiListError::NullPointer);
        }
        if (self.ptr as usize) % core::mem::align_of::<PluginDependency>() != 0 {
            return Err(AbiListError::Misaligned);
        }
        if self.len > MAX_ABI_LIST_LEN {
            return Err(AbiListError::TooLong);
        }
        // SAFETY: upheld by the caller.
        Ok(unsafe { slice::from_raw_parts(self.ptr, self.len) })
    }
}

// SAFETY: the list is an immutable borrowed slice by contract; only `as_slice`
// (unsafe) dereferences it, and safe operations merely copy or inspect length.
unsafe impl Sync for PluginDependencyList {}

impl fmt::Debug for PluginDependencyList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PluginDependencyList")
            .field("ptr", &self.ptr)
            .field("len", &self.len)
            .finish()
    }
}

/// Plugin initialization entry point.
///
/// On success the plugin writes an opaque handle to `out_handle`. On failure
/// it returns a non-zero status, populates `error` if possible, and leaves
/// `out_handle` null. The host API remains valid until destroy returns.
pub type PluginCreateFn = unsafe extern "C" fn(
    host: *const HostApi,
    out_handle: *mut PluginHandlePtr,
    error: *mut RcplError,
) -> RcplStatus;

/// Plugin activation entry point. Runs after successful initialization.
pub type PluginStartFn =
    unsafe extern "C" fn(handle: PluginHandlePtr, error: *mut RcplError) -> RcplStatus;

/// Plugin deactivation entry point.
pub type PluginStopFn =
    unsafe extern "C" fn(handle: PluginHandlePtr, error: *mut RcplError) -> RcplStatus;

/// Plugin destruction entry point.
///
/// The plugin must release all state reachable from `handle`. It must not
/// unwind and must tolerate a null handle by doing nothing.
pub type PluginDestroyFn = unsafe extern "C" fn(handle: PluginHandlePtr);

/// The versioned descriptor exported by every RCPL v1 plugin.
///
/// All strings and lists are borrowed from plugin-owned static memory and
/// remain valid while the library is loaded. The host copies any values it
/// needs to keep.
#[repr(C)]
pub struct PluginDescriptor {
    /// Must equal [`PLUGIN_DESCRIPTOR_MAGIC`].
    pub magic: u64,
    /// Size of this structure as compiled by the plugin.
    pub struct_size: usize,
    /// ABI version used to build the plugin.
    pub abi_version: AbiVersion,
    /// Stable, host-independent plugin identifier.
    pub id: RcplStr,
    /// Human-readable plugin name.
    pub name: RcplStr,
    /// Plugin version as a semantic-version string.
    pub version: RcplStr,
    /// Optional description.
    pub description: RcplStr,
    /// Optional author names.
    pub authors: RcplStrList,
    /// Optional SPDX license expression.
    pub license: RcplStr,
    /// Optional project URL.
    pub homepage: RcplStr,
    /// Declared plugin dependencies.
    pub dependencies: PluginDependencyList,
    /// Application-defined capability names understood by host policy.
    pub capabilities: RcplStrList,
    /// Initialization entry point. Required.
    pub create: Option<PluginCreateFn>,
    /// Activation entry point. Required.
    pub start: Option<PluginStartFn>,
    /// Deactivation entry point. Required.
    pub stop: Option<PluginStopFn>,
    /// Destruction entry point. Required.
    pub destroy: Option<PluginDestroyFn>,
    reserved: [usize; 4],
}

impl PluginDescriptor {
    /// The required size of the v1 descriptor.
    pub const V1_SIZE: usize = core::mem::size_of::<Self>();

    /// Creates a v1 descriptor with the current magic, size, and zeroed
    /// reserved fields.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        abi_version: AbiVersion,
        id: RcplStr,
        name: RcplStr,
        version: RcplStr,
        description: RcplStr,
        authors: RcplStrList,
        license: RcplStr,
        homepage: RcplStr,
        dependencies: PluginDependencyList,
        capabilities: RcplStrList,
        create: PluginCreateFn,
        start: PluginStartFn,
        stop: PluginStopFn,
        destroy: PluginDestroyFn,
    ) -> Self {
        Self {
            magic: PLUGIN_DESCRIPTOR_MAGIC,
            struct_size: Self::V1_SIZE,
            abi_version,
            id,
            name,
            version,
            description,
            authors,
            license,
            homepage,
            dependencies,
            capabilities,
            create: Some(create),
            start: Some(start),
            stop: Some(stop),
            destroy: Some(destroy),
            reserved: [0; 4],
        }
    }

    /// Returns whether the descriptor claims to contain all v1 fields.
    pub const fn is_size_compatible(&self) -> bool {
        self.struct_size >= Self::V1_SIZE
    }
}

impl fmt::Debug for PluginDescriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PluginDescriptor")
            .field("magic", &self.magic)
            .field("struct_size", &self.struct_size)
            .field("abi_version", &self.abi_version)
            .field("id", &self.id)
            .field("name", &self.name)
            .field("version", &self.version)
            .field("description", &self.description)
            .field("authors", &self.authors)
            .field("license", &self.license)
            .field("homepage", &self.homepage)
            .field("dependencies", &self.dependencies)
            .field("capabilities", &self.capabilities)
            .field("has_create", &self.create.is_some())
            .field("has_start", &self.start.is_some())
            .field("has_stop", &self.stop.is_some())
            .field("has_destroy", &self.destroy.is_some())
            .finish()
    }
}

/// Type of the exported descriptor function.
pub type PluginDescriptorFn = unsafe extern "C" fn() -> *const PluginDescriptor;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_constants_are_stable() {
        assert_eq!(PLUGIN_DESCRIPTOR_MAGIC, 0x5243_504C_504C_5547);
        assert_eq!(PLUGIN_DESCRIPTOR_SYMBOL.last(), Some(&0));
    }

    #[test]
    fn misaligned_dependency_list_is_rejected_before_reading() {
        let list = PluginDependencyList {
            ptr: 1 as *const PluginDependency,
            len: 1,
        };
        // SAFETY: alignment is checked before the pointer is read.
        assert!(matches!(
            unsafe { list.as_slice() },
            Err(AbiListError::Misaligned)
        ));
    }

    #[test]
    fn oversized_dependency_list_is_rejected_before_reading() {
        let list = PluginDependencyList {
            ptr: core::ptr::NonNull::<PluginDependency>::dangling().as_ptr(),
            len: MAX_ABI_LIST_LEN + 1,
        };
        // SAFETY: the length check happens before the pointer is read.
        assert!(matches!(
            unsafe { list.as_slice() },
            Err(AbiListError::TooLong)
        ));
    }

    #[test]
    fn dependency_flag_helpers() {
        let dep = PluginDependency::new(
            RcplStr::from_static("a"),
            RcplStr::from_static("^1"),
            dependency_flags::OPTIONAL,
        );
        assert!(dep.is_optional());
    }
}
