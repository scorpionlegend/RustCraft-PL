//! Minimal Rust plugin implemented directly against `rcpl-abi`.

use rcpl_abi::{
    log_level, status, HostApi, PluginDescriptor, PluginHandle, PluginHandlePtr, RcplError,
    RcplStatus, RcplStr, RcplStrList, ABI_VERSION,
};

struct State {
    host: HostApi,
}

unsafe extern "C" fn create(
    host: *const HostApi,
    out_handle: *mut PluginHandlePtr,
    error: *mut RcplError,
) -> RcplStatus {
    if host.is_null() || out_handle.is_null() || error.is_null() {
        return status::INVALID_ARGUMENT;
    }
    // SAFETY: the host supplies valid writable output and error pointers.
    unsafe { *out_handle = core::ptr::null_mut() };
    // SAFETY: `host` is a valid host table for the duration of create.
    let host = unsafe { *host };
    if !host.is_size_compatible() {
        // SAFETY: checked above.
        unsafe { &mut *error }.set(status::INVALID_ARGUMENT, "host API table is too small");
        return status::INVALID_ARGUMENT;
    }
    log(&host, "abi-only:create");
    let state = Box::new(State { host });
    // SAFETY: the host provided a writable output slot; destroy reclaims it.
    unsafe { *out_handle = Box::into_raw(state).cast::<PluginHandle>() };
    status::OK
}

unsafe extern "C" fn start(handle: PluginHandlePtr, error: *mut RcplError) -> RcplStatus {
    if handle.is_null() || error.is_null() {
        return status::INVALID_ARGUMENT;
    }
    // SAFETY: the host calls start with the live handle created above.
    let state = unsafe { &*handle.cast::<State>() };
    log(&state.host, "abi-only:start");
    status::OK
}

unsafe extern "C" fn stop(handle: PluginHandlePtr, error: *mut RcplError) -> RcplStatus {
    if handle.is_null() || error.is_null() {
        return status::INVALID_ARGUMENT;
    }
    // SAFETY: the host calls stop with the live handle created above.
    let state = unsafe { &*handle.cast::<State>() };
    log(&state.host, "abi-only:stop");
    status::OK
}

unsafe extern "C" fn destroy(handle: PluginHandlePtr) {
    if handle.is_null() {
        return;
    }
    // SAFETY: the handle was allocated by create and is destroyed once.
    let state = unsafe { Box::from_raw(handle.cast::<State>()) };
    log(&state.host, "abi-only:destroy");
    drop(state);
}

fn log(host: &HostApi, message: &'static str) {
    if let Some(callback) = host.log {
        callback(
            host.host_context,
            log_level::INFO,
            RcplStr::from_static(message),
        );
    }
}

static DESCRIPTOR: PluginDescriptor = PluginDescriptor::new(
    ABI_VERSION,
    RcplStr::from_static("com.example.abi-only"),
    RcplStr::from_static("Raw ABI test plugin"),
    RcplStr::from_static(env!("CARGO_PKG_VERSION")),
    RcplStr::from_static("Uses rcpl-abi directly without rcpl-sdk."),
    RcplStrList::EMPTY,
    RcplStr::from_static("MIT"),
    RcplStr::EMPTY,
    rcpl_abi::PluginDependencyList::EMPTY,
    RcplStrList::EMPTY,
    create,
    start,
    stop,
    destroy,
);

/// Exports the ABI descriptor without using the RCPL SDK macro.
///
/// # Safety
///
/// The returned static descriptor is valid while this library remains loaded.
#[no_mangle]
pub unsafe extern "C" fn rcpl_plugin_descriptor_v1() -> *const PluginDescriptor {
    &DESCRIPTOR
}
