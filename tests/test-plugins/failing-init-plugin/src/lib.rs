//! Integration-test plugin that fails during initialization.

use rcpl_abi::{log_level, status, HostApi, PluginHandlePtr, RcplError, RcplStatus};
use rcpl_sdk::{guard, guard_destroy, Host};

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
        match unsafe { Host::from_raw(host) } {
            Ok(host) => host.log(log_level::INFO, "failing-init:create"),
            Err(host_error) => {
                error.set(status::INVALID_ARGUMENT, &host_error.to_string());
                return status::INVALID_ARGUMENT;
            }
        }
        error.set(
            status::INIT_FAILED,
            "intentional initialization failure from test plugin",
        );
        status::INIT_FAILED
    })
}

unsafe extern "C" fn start(_handle: PluginHandlePtr, _error: *mut RcplError) -> RcplStatus {
    status::INVALID_STATE
}

unsafe extern "C" fn stop(_handle: PluginHandlePtr, _error: *mut RcplError) -> RcplStatus {
    status::INVALID_STATE
}

unsafe extern "C" fn destroy(_handle: PluginHandlePtr) {
    guard_destroy(|| {});
}

rcpl_sdk::declare_plugin! {
    id: "com.example.failing-init",
    name: "Failing initialization test plugin",
    version: env!("CARGO_PKG_VERSION"),
    description: "Always fails during create() to exercise host error handling.",
    authors: ["RCPL contributors"],
    license: "MIT",
    homepage: "",
    capabilities: ["test.failing-init"],
    dependencies: [
        { id: "com.example.healthy", requirement: "^0.1", optional: false },
    ],
    create: create,
    start: start,
    stop: stop,
    destroy: destroy,
}
