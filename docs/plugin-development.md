# Plugin development guide

This guide describes a native RCPL plugin in Rust. The same ABI can be implemented from other languages with C-compatible tooling.

## Tested complete example

The complete, compiled plugin example is
[`examples/example-plugin/src/lib.rs`](../examples/example-plugin/src/lib.rs).
It demonstrates the SDK host wrapper, guarded lifecycle entry points, descriptor
macro, host services, and a host-defined plugin API. The workspace compiles this
`cdylib`; the example host loads and exercises it end to end. Run:

```text
cargo build -p example-plugin
cargo run -p example-host --bin example-host
```

Both commands have been exercised on the workspace's native target. The
`declare_plugin!` and panic-guard examples in the SDK API reference are
rustdoc-tested (`cargo test --doc -p rcpl-sdk`). The guide sections below
explain the same pieces in order; use the compiled example as the end-to-end
reference.

## Crate setup

A plugin is a native dynamic library, not a Rust `rlib`:

```toml
[package]
name = "my-plugin"
version = "1.0.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[dependencies]
rcpl-abi = "1.0"
rcpl-sdk = "1.0"
```

On Windows this produces `my_plugin.dll`, on Linux `libmy_plugin.so`, and on macOS `libmy_plugin.dylib`.

## 1. Define opaque state

```rust
use rcpl_sdk::Host;

struct MyPlugin {
    host: Host,
    started: bool,
}
```

`Host` is a validated copy of the host API table. It is cheap to copy and valid until `destroy` returns. Do not keep any other pointer into the host after that.

Never expose `MyPlugin` across the ABI. The host only sees `PluginHandlePtr`.

## 2. Implement the four entry points

```rust
use rcpl_abi::{
    status, HostApi, PluginHandle, PluginHandlePtr, RcplError, RcplStatus,
};
use rcpl_sdk::{guard, guard_destroy, Host};

unsafe extern "C" fn create(
    host: *const HostApi,
    out_handle: *mut PluginHandlePtr,
    error: *mut RcplError,
) -> RcplStatus {
    if out_handle.is_null() || error.is_null() {
        return status::INVALID_ARGUMENT;
    }
    unsafe { *out_handle = std::ptr::null_mut() };
    let error = unsafe { &mut *error };

    guard(error, |error| {
        let host = match unsafe { Host::from_raw(host) } {
            Ok(host) => host,
            Err(host_error) => {
                error.set(status::INVALID_ARGUMENT, &host_error.to_string());
                return status::INVALID_ARGUMENT;
            }
        };
        let plugin = Box::new(MyPlugin { host, started: false });
        unsafe { *out_handle = Box::into_raw(plugin).cast::<PluginHandle>() };
        status::OK
    })
}

unsafe extern "C" fn start(
    handle: PluginHandlePtr,
    error: *mut RcplError,
) -> RcplStatus {
    if handle.is_null() || error.is_null() {
        return status::INVALID_ARGUMENT;
    }
    let error = unsafe { &mut *error };
    guard(error, |error| {
        let plugin = unsafe { &mut *handle.cast::<MyPlugin>() };
        if plugin.started {
            error.set(status::INVALID_STATE, "already started");
            return status::INVALID_STATE;
        }
        plugin.started = true;
        plugin.host.log(rcpl_abi::log_level::INFO, "my plugin started");
        status::OK
    })
}

unsafe extern "C" fn stop(
    handle: PluginHandlePtr,
    error: *mut RcplError,
) -> RcplStatus {
    if handle.is_null() || error.is_null() {
        return status::INVALID_ARGUMENT;
    }
    let error = unsafe { &mut *error };
    guard(error, |_error| {
        let plugin = unsafe { &mut *handle.cast::<MyPlugin>() };
        plugin.started = false;
        plugin.host.log(rcpl_abi::log_level::INFO, "my plugin stopped");
        status::OK
    })
}

unsafe extern "C" fn destroy(handle: PluginHandlePtr) {
    guard_destroy(|| {
        if handle.is_null() {
            return;
        }
        let plugin = unsafe { Box::from_raw(handle.cast::<MyPlugin>()) };
        drop(plugin);
    });
}
```

Key rules:

- Set `*out_handle` to null before doing work.
- Return a non-null handle only on success.
- Free the handle exactly once in `destroy`.
- Stop and join all threads in `stop`.
- Do not let a panic cross the boundary; use the SDK guards.
- Do not call host callbacks after `destroy` returns.

## 3. Declare the descriptor

```rust
rcpl_sdk::declare_plugin! {
    id: "com.example.my-plugin",
    name: "My Plugin",
    version: env!("CARGO_PKG_VERSION"),
    description: "An example RCPL plugin.",
    authors: ["Example Author"],
    license: "MIT",
    homepage: "",
    capabilities: ["example.feature"],
    dependencies: [
        { id: "com.example.base", requirement: "^1.0", optional: false },
    ],
    create: create,
    start: start,
    stop: stop,
    destroy: destroy,
}
```

Invoke the macro once per plugin library. It exports `rcpl_plugin_descriptor_v1`.

Plugin identifiers are host-independent and must be stable after release. Use a reverse-domain style such as `com.example.my-plugin`. Never reuse an id for a different plugin.

## 4. Work with the host API

```rust
plugin.host.log(rcpl_abi::log_level::INFO, "hello");
plugin.host.emit_event("my-plugin.event", "payload");

match plugin.host.acquire_service("myapp.document") {
    Ok(service) => {
        let raw = service.as_ptr();
        // Only use `raw` according to the host's documented service ABI.
        drop(service); // releases through the host callback
    }
    Err(error) => {
        plugin.host.log(rcpl_abi::log_level::WARN, &error.to_string());
    }
}
```

Services are application-defined and opaque. RCPL does not define a permission model for them; the host and plugin must agree on the interface.

### Host-defined plugin API exports

If the host wants to call into the plugin beyond the lifecycle, it can define additional versioned native exports:

```rust
#[repr(C)]
pub struct MyApiV1 {
    pub abi_version: u32,
    pub do_work: Option<unsafe extern "C" fn(u32) -> u32>,
}

static MY_API: MyApiV1 = MyApiV1 {
    abi_version: 1,
    do_work: Some(do_work),
};

unsafe extern "C" fn do_work(value: u32) -> u32 {
    value + 1
}

#[no_mangle]
pub unsafe extern "C" fn myapp_plugin_api_v1() -> *const MyApiV1 {
    &MY_API
}
```

The host resolves `myapp_plugin_api_v1` through `PluginManager::resolve_symbol`. This API is outside RCPL's ABI: the host and plugin must version it, agree on layouts, and document ownership and thread-safety. Prefer returning a `#[repr(C)]` table of function pointers over exposing Rust types.

## 5. Versioning

- Keep the plugin id stable.
- Use semantic versions for the plugin.
- Declare dependency requirements against the dependency's plugin version.
- Build against an ABI major the host supports.
- Do not rely on fields added in a newer ABI minor unless you check the host ABI.
- Never expose Rust-specific types in a service or plugin ABI.

## 6. Lifecycle guidance

### `create`

- Validate the host table.
- Allocate state.
- Initialize resources that must exist before start.
- On failure, clean up and leave the handle null.

### `start`

- Make the plugin operational.
- Register listeners or spawn workers here, not in `create`, if they depend on activation.
- On failure, leave nothing running that `destroy` cannot stop.

### `stop`

- Signal workers to stop.
- Join them.
- Release active resources.
- Return success only when no code from the plugin can still run asynchronously.

### `destroy`

- Free state.
- Do not return an error; the signature has none.
- Tolerate null.

## 7. Panics and abort builds

`extern "C"` does not permit unwinding. The SDK's `guard` catches a panic while it is still inside the plugin and converts it into `status::PANIC`. `guard_destroy` does the same for void destructors.

If the plugin is compiled with `panic = "abort"`, a panic aborts the process. RCPL cannot prevent that.

## 8. Testing a plugin

- Unit-test plugin logic without the loader.
- Build the `cdylib` and load it through `PluginManager` in an integration test.
- Test successful create/start/stop/destroy.
- Test create failure and start failure.
- Test that stop joins all workers.
- Test the plugin with the host's real `HostServices`, or a mock.
- Test descriptor metadata and dependencies.

The workspace's `tests/test-plugins` contains working fixtures for successful lifecycle, dependency, incompatible ABI, missing descriptor, and initialization failure.

For a language-independent ABI reference, see the
[C conformance fixture](../tests/test-plugins/c-abi-plugin/src/plugin.c) and
[ABI conformance suite](conformance.md).

## 9. Distribution

RCPL does not define a package format. A host decides how plugins are distributed, signed, installed, and updated. At minimum, document:

- platform and architecture,
- required ABI version,
- plugin version and dependencies,
- checksums or signatures,
- installation directory (see [installation layouts](installation.md)),
- security expectations.

Native plugins have the same privileges as the host. Users should install only plugins they trust.
