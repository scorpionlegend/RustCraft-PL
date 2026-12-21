//! Integration-test plugin that fails during activation.

use rcpl_abi::{log_level, status, HostApi, PluginHandle, PluginHandlePtr, RcplError, RcplStatus};
use rcpl_sdk::{guard, guard_destroy, Host};

struct PluginState {
    host: Host,
}

unsafe extern "C" fn create(
    host: *const HostApi,
    out_handle: *mut PluginHandlePtr,
    error: *mut RcplError,
) -> RcplStatus {
    if out_handle.is_null() || error.is_null() {
        return status::INVALID_ARGUMENT;
    }
    // SAFETY: checked above.
    unsafe { *out_handle = std::ptr::null_mut() };
    // SAFETY: checked above.
    let error = unsafe { &mut *error };
    guard(error, |error| {
        // SAFETY: the host API pointer follows the ABI contract.
        let host = match unsafe { Host::from_raw(host) } {
            Ok(host) => host,
            Err(host_error) => {
                error.set(status::INVALID_ARGUMENT, &host_error.to_string());
                return status::INVALID_ARGUMENT;
            }
        };
        host.log(log_level::INFO, "failing-start:create");
        let state = Box::new(PluginState { host });
        // SAFETY: the host supplied a writable slot.
        unsafe { *out_handle = Box::into_raw(state).cast::<PluginHandle>() };
        status::OK
    })
}

unsafe extern "C" fn start(handle: PluginHandlePtr, error: *mut RcplError) -> RcplStatus {
    if error.is_null() {
        return status::INVALID_ARGUMENT;
    }
    // SAFETY: checked above.
    let error = unsafe { &mut *error };
    if handle.is_null() {
        error.set(status::INVALID_ARGUMENT, "null plugin handle");
        return status::INVALID_ARGUMENT;
    }
    guard(error, |error| {
        // SAFETY: the handle was created by this plugin and is live.
        let state = unsafe { &mut *handle.cast::<PluginState>() };
        state
            .host
            .log(log_level::INFO, "failing-start:intentional start failure");
        error.set(
            status::START_FAILED,
            "intentional start failure from test plugin",
        );
        status::START_FAILED
    })
}

unsafe extern "C" fn stop(_handle: PluginHandlePtr, _error: *mut RcplError) -> RcplStatus {
    status::OK
}

unsafe extern "C" fn destroy(handle: PluginHandlePtr) {
    guard_destroy(|| {
        if handle.is_null() {
            return;
        }
        // SAFETY: the handle came from Box::into_raw and is destroyed once.
        let state = unsafe { Box::from_raw(handle.cast::<PluginState>()) };
        state.host.log(log_level::INFO, "failing-start:destroy");
        drop(state);
    });
}

rcpl_sdk::declare_plugin! {
    id: "com.example.failing-start",
    name: "Failing start test plugin",
    version: env!("CARGO_PKG_VERSION"),
    description: "Fails during start() so tests can verify recovery.",
    authors: ["RCPL contributors"],
    license: "MIT",
    homepage: "",
    capabilities: ["test.failing-start"],
    dependencies: [],
    create: create,
    start: start,
    stop: stop,
    destroy: destroy,
}
