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

use example_api::{GreeterServiceV1, PluginApiV1, GREETER_SERVICE_NAME};
use rcpl_abi::{
    log_level, status, HostApi, PluginHandle, PluginHandlePtr, RcplError, RcplStatus, RcplStr,
};
use rcpl_sdk::{guard, guard_destroy, Host};

struct EchoPlugin {
    host: Host,
    started: bool,
    echo_count: u64,
}

fn use_greeter_service(host: &Host) {
    match host.acquire_service(GREETER_SERVICE_NAME) {
        Ok(service) => {
            let pointer = service.as_ptr();
            if pointer.is_null() {
                host.log(log_level::WARN, "greeter service returned a null pointer");
            } else {
                // SAFETY: the host returned this pointer for the greeter
                // service contract, and the HostService keeps it alive.
                let greeter = unsafe { &*pointer.cast::<GreeterServiceV1>() };
                if !greeter.is_compatible() {
                    host.log(log_level::WARN, "greeter service is incompatible");
                } else {
                    // SAFETY: the service table and context are live for the
                    // duration of the HostService. The host trusts its own
                    // service contract.
                    match unsafe { greeter.greet("RCPL") } {
                        Ok(()) => host.log(log_level::INFO, "greeter service call succeeded"),
                        Err(error) => host.log(log_level::WARN, &error.to_string()),
                    }
                }
            }
            // HostService releases the host-owned service here.
        }
        Err(error) => host.log(log_level::WARN, &error.to_string()),
    }
}

unsafe extern "C" fn echo_api(
    message: RcplStr,
    output: *mut u8,
    output_capacity: usize,
    written: *mut usize,
    error: *mut RcplError,
) -> RcplStatus {
    if error.is_null() {
        return status::INVALID_ARGUMENT;
    }
    // SAFETY: checked above.
    let error = unsafe { &mut *error };
    guard(error, |error| {
        if written.is_null() {
            error.set(status::INVALID_ARGUMENT, "written pointer is null");
            return status::INVALID_ARGUMENT;
        }
        // SAFETY: checked above.
        unsafe { *written = 0 };
        // SAFETY: the host supplies a valid string for the call duration.
        let message = match unsafe { message.as_str() } {
            Ok(message) => message,
            Err(string_error) => {
                error.set(status::INVALID_ARGUMENT, &string_error.to_string());
                return status::INVALID_ARGUMENT;
            }
        };
        if message.len() > output_capacity {
            error.set(status::INVALID_ARGUMENT, "host output buffer is too small");
            return status::INVALID_ARGUMENT;
        }
        if !message.is_empty() && output.is_null() {
            error.set(status::INVALID_ARGUMENT, "host output pointer is null");
            return status::INVALID_ARGUMENT;
        }
        if !message.is_empty() {
            // SAFETY: the host guarantees `output_capacity` writable bytes and
            // the source is a valid message slice.
            unsafe {
                std::ptr::copy_nonoverlapping(message.as_ptr(), output, message.len());
                *written = message.len();
            }
        }
        status::OK
    })
}

static PLUGIN_API: PluginApiV1 = PluginApiV1::new(echo_api);

/// Exported typed plugin API used by the example host through
/// `PluginManager::resolve_symbol`.
///
/// # Safety
///
/// The returned table is static and valid while the library is loaded.
#[no_mangle]
pub unsafe extern "C" fn rcpl_example_plugin_api_v1() -> *const PluginApiV1 {
    &PLUGIN_API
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
        use_greeter_service(&plugin.host);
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
