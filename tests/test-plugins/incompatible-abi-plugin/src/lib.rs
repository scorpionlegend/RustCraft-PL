//! Integration-test plugin that advertises a future major ABI version.

use rcpl_abi::{
    AbiVersion, HostApi, PluginDependencyList, PluginDescriptor, PluginHandlePtr, RcplError,
    RcplStatus, RcplStr, RcplStrList,
};

unsafe extern "C" fn create(
    _host: *const HostApi,
    out: *mut PluginHandlePtr,
    _error: *mut RcplError,
) -> RcplStatus {
    if out.is_null() {
        return rcpl_abi::status::INVALID_ARGUMENT;
    }
    // SAFETY: checked above.
    unsafe { *out = std::ptr::null_mut() };
    rcpl_abi::status::OK
}

unsafe extern "C" fn start(_handle: PluginHandlePtr, _error: *mut RcplError) -> RcplStatus {
    rcpl_abi::status::OK
}

unsafe extern "C" fn stop(_handle: PluginHandlePtr, _error: *mut RcplError) -> RcplStatus {
    rcpl_abi::status::OK
}

unsafe extern "C" fn destroy(_handle: PluginHandlePtr) {}

static DESCRIPTOR: PluginDescriptor = PluginDescriptor::new(
    AbiVersion::new(2, 0, 0),
    RcplStr::from_static("com.example.incompatible-abi"),
    RcplStr::from_static("Incompatible ABI test plugin"),
    RcplStr::from_static("1.0.0"),
    RcplStr::from_static("Advertises ABI 2.x so a 1.x host must reject it."),
    RcplStrList::EMPTY,
    RcplStr::from_static("MIT"),
    RcplStr::EMPTY,
    PluginDependencyList::EMPTY,
    RcplStrList::EMPTY,
    create,
    start,
    stop,
    destroy,
);

/// Exported RCPL v1 descriptor entry point with an incompatible version.
///
/// # Safety
///
/// The descriptor is static and remains valid while the library is loaded.
#[no_mangle]
pub unsafe extern "C" fn rcpl_plugin_descriptor_v1() -> *const PluginDescriptor {
    &DESCRIPTOR
}
