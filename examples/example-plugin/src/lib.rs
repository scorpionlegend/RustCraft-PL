//! A complete, deliberately small RCPL native plugin.
//!
//! It demonstrates the whole lifecycle:
//!
//! * `create` validates the host table and allocates opaque plugin state.
//! * `start` performs activation and emits an event.
//! * `stop` performs deactivation.
//! * `destroy` frees the state.
//!
//! Every exported function catches panics with the SDK guard so unwinding can
//! never cross the C ABI boundary.

use rcpl_abi::{log_level, status, HostApi, PluginHandle, PluginHandlePtr, RcplError, RcplStatus};
use rcpl_sdk::{guard, guard_destroy, Host};

struct EchoPlugin {
    host: Host,
    started: bool,
    echo_count: u64,
}

unsafe fn state<'a>(handle: PluginHandlePtr) -> Option<&'a mut EchoPlugin> {
    if handle.is_null() {
        None
    } else {
        // SAFETY: the caller guarantees the handle came from this plugin and
        // is live for the returned lifetime.
        Some(unsafe { &mut *handle.cast::<EchoPlugin>() })
    }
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
        // SAFETY: the pointer is supplied by the host under the ABI contract.
        let host = match unsafe { Host::from_raw(host) } {
            Ok(host) => host,
            Err(host_error) => {
                error.set(status::INVALID_ARGUMENT, &host_error.to_string());
                return status::INVALID_ARGUMENT;
            }
        };
        host.log(log_level::INFO, "example echo plugin: create");
        let plugin = Box::new(EchoPlugin {
            host,
            started: false,
            echo_count: 0,
        });
        // SAFETY: the host supplied a writable slot.
        unsafe { *out_handle = Box::into_raw(plugin).cast::<PluginHandle>() };
        status::OK
    })
}

unsafe extern "C" fn start(handle: PluginHandlePtr, error: *mut RcplError) -> RcplStatus {
    if error.is_null() {
        return status::INVALID_ARGUMENT;
    }
    // SAFETY: checked above.
    let error = unsafe { &mut *error };
    guard(error, |error| {
        // SAFETY: handle is checked by state() and was created by this plugin.
        let Some(plugin) = (unsafe { state(handle) }) else {
            error.set(status::INVALID_ARGUMENT, "null plugin handle");
            return status::INVALID_ARGUMENT;
        };
        if plugin.started {
            error.set(status::INVALID_STATE, "plugin is already started");
            return status::INVALID_STATE;
        }
        plugin.started = true;
        plugin.echo_count += 1;
        plugin
            .host
            .log(log_level::INFO, "example echo plugin: start");
        plugin
            .host
            .emit_event("example.echo.started", "hello from the example plugin");
        status::OK
    })
}

unsafe extern "C" fn stop(handle: PluginHandlePtr, error: *mut RcplError) -> RcplStatus {
    if error.is_null() {
        return status::INVALID_ARGUMENT;
    }
    // SAFETY: checked above.
    let error = unsafe { &mut *error };
    guard(error, |error| {
        // SAFETY: see start.
        let Some(plugin) = (unsafe { state(handle) }) else {
            error.set(status::INVALID_ARGUMENT, "null plugin handle");
            return status::INVALID_ARGUMENT;
        };
        if !plugin.started {
            error.set(status::INVALID_STATE, "plugin is not started");
            return status::INVALID_STATE;
        }
        plugin.started = false;
        plugin
            .host
            .log(log_level::INFO, "example echo plugin: stop");
        status::OK
    })
}

unsafe extern "C" fn destroy(handle: PluginHandlePtr) {
    guard_destroy(|| {
        if handle.is_null() {
            return;
        }
        // SAFETY: create returned this handle through Box::into_raw and it is
        // destroyed exactly once.
        let plugin = unsafe { Box::from_raw(handle.cast::<EchoPlugin>()) };
        plugin
            .host
            .log(log_level::INFO, "example echo plugin: destroy");
        drop(plugin);
    });
}

rcpl_sdk::declare_plugin! {
    id: "com.example.echo",
    name: "Example Echo Plugin",
    version: env!("CARGO_PKG_VERSION"),
    description: "Demonstrates the complete RCPL native plugin lifecycle.",
    authors: ["RCPL contributors"],
    license: "MIT",
    homepage: "",
    capabilities: ["example.echo"],
    dependencies: [],
    create: create,
    start: start,
    stop: stop,
    destroy: destroy,
}
