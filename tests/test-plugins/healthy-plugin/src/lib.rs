//! Integration-test plugin with a complete successful lifecycle.

use rcpl_abi::{log_level, status, HostApi, PluginHandle, PluginHandlePtr, RcplError, RcplStatus};
use rcpl_sdk::{guard, guard_destroy, Host};

struct PluginState {
    host: Host,
    started: bool,
    starts: u32,
}

/// Host-defined API symbol used by the runtime integration test.
#[no_mangle]
pub extern "C" fn rcpl_test_add(left: u32, right: u32) -> u32 {
    left.wrapping_add(right)
}

unsafe extern "C" fn create(
    host: *const HostApi,
    out_handle: *mut PluginHandlePtr,
    error: *mut RcplError,
) -> RcplStatus {
    if out_handle.is_null() || error.is_null() {
        return status::INVALID_ARGUMENT;
    }
    // SAFETY: the host guarantees writable out pointers.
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
        host.log(log_level::INFO, "healthy:create");
        let state = Box::new(PluginState {
            host,
            started: false,
            starts: 0,
        });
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
        if state.started {
            error.set(status::INVALID_STATE, "plugin is already started");
            return status::INVALID_STATE;
        }
        state.started = true;
        state.starts += 1;
        state.host.log(log_level::INFO, "healthy:start");
        state
            .host
            .emit_event("healthy.started", "integration test payload");
        status::OK
    })
}

unsafe extern "C" fn stop(handle: PluginHandlePtr, error: *mut RcplError) -> RcplStatus {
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
        if !state.started {
            error.set(status::INVALID_STATE, "plugin is not started");
            return status::INVALID_STATE;
        }
        state.started = false;
        state.host.log(log_level::INFO, "healthy:stop");
        status::OK
    })
}

unsafe extern "C" fn destroy(handle: PluginHandlePtr) {
    guard_destroy(|| {
        if handle.is_null() {
            return;
        }
        // SAFETY: the handle came from Box::into_raw in create and is
        // destroyed exactly once.
        let state = unsafe { Box::from_raw(handle.cast::<PluginState>()) };
        state.host.log(log_level::INFO, "healthy:destroy");
        drop(state);
    });
}

rcpl_sdk::declare_plugin! {
    id: "com.example.healthy",
    name: "Healthy test plugin",
    version: env!("CARGO_PKG_VERSION"),
    description: "Exercises the complete RCPL lifecycle in integration tests.",
    authors: ["RCPL contributors"],
    license: "MIT",
    homepage: "",
    capabilities: ["test.healthy"],
    dependencies: [],
    create: create,
    start: start,
    stop: stop,
    destroy: destroy,
}
