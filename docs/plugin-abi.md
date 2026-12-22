# RCPL plugin ABI 1.0

This document is the contract between an RCPL host and a native plugin. The
Rust definitions live in `rcpl-abi`.

The current ABI version is **1.0.0**.

The ABI crate has layout conformance tests for both 32-bit and 64-bit pointer
widths. CI executes the 64-bit tests on its native platform matrix and runs the
32-bit ABI tests on an i686 Linux target.

## Principles

- The ABI carries only the plugin contract. Application metadata formats,
  manifest parsers, package databases, and host-specific extensions stay in
  host-layer crates.
- Every structure crossing the boundary is `#[repr(C)]`.
- Every exported entry point is `extern "C"`.
- No Rust trait object, collection, `String`, `Result`, enum with a Rust
  layout, or generic allocation crosses the boundary.
- Plugin state is an opaque pointer owned by the plugin.
- Strings are borrowed pointer/length pairs.
- Errors are written into caller-owned fixed buffers.
- No allocation crosses the ownership boundary.
- Panics must never unwind across an entry point.
- Native code is trusted. ABI validation is not a sandbox.

## ABI versioning

`AbiVersion` is a C-layout triple of `u32` values: major, minor, patch.

Compatibility rules:

| Host major | Plugin major | Host minor | Plugin minor | Result |
| --- | --- | --- | --- | --- |
| 1 | 1 | 4 | 2 | compatible |
| 1 | 1 | 4 | 5 | rejected: plugin needs newer minor |
| 1 | 2 | any | any | rejected: major mismatch |
| 2 | 1 | any | any | rejected: major mismatch |

Compatibility is directional: a plugin may run on a host with the same major
and an equal or greater minor version. A host does not promise to run a plugin
that requires a newer minor revision. Patch is informational and is ignored by
the compatibility check.

For ABI 1.x, minor revisions are additive only. They may define new status
codes or append optional callbacks to the size-prefixed `HostApi`; they must
not change existing field layouts, offsets, meanings, or required behavior.
Existing plugins must treat optional callbacks as absent when the host table is
too short or the callback pointer is null. An ABI major change signals an
incompatible contract.

## Descriptor export

A v1 plugin exports exactly this symbol:

```text
rcpl_plugin_descriptor_v1
```

Its Rust type is:

```rust
type PluginDescriptorFn = unsafe extern "C" fn() -> *const PluginDescriptor;
```

The symbol is resolved with the platform loader. It must return a pointer to a
valid descriptor that remains alive while the library is loaded. Returning null
is an error.

A future incompatible descriptor layout uses a new symbol rather than changing
this one in place. `rcpl_plugin_descriptor_v1` is permanently reserved for the
v1 descriptor layout and must not be repurposed.

The workspace includes a Rust `cdylib` fixture at
`tests/test-plugins/abi-only-plugin` that declares the descriptor and lifecycle
functions directly through `rcpl-abi`, without depending on `rcpl-sdk`. The
`raw_abi_plugin_runs_without_rcpl_sdk` integration test loads and activates it
through the normal native loader.

It also includes `tests/test-plugins/c-abi-plugin`, whose descriptor and full
lifecycle implementation are written in C and do not depend on either Rust ABI
crate. `c_abi_plugin_runs_without_rust_abi_crates` loads, activates, and unloads
that library through the normal runtime, demonstrating that the ABI can be
implemented by a non-Rust plugin.

The full executable coverage map and run instructions are in the
[ABI conformance suite](conformance.md).

## `PluginDescriptor`

Field order (all fields are C-layout):

| Field | Type | Meaning |
| --- | --- | --- |
| `magic` | `u64` | Must be `0x5243504C504C5547` ("RCPLPLUG") |
| `struct_size` | `usize` | Size of the descriptor compiled by the plugin |
| `abi_version` | `AbiVersion` | ABI used to build the plugin |
| `id` | `RcplStr` | Stable plugin identifier |
| `name` | `RcplStr` | Human-readable name |
| `version` | `RcplStr` | Semantic version of the plugin |
| `description` | `RcplStr` | Optional description |
| `authors` | `RcplStrList` | Author names |
| `license` | `RcplStr` | Optional license expression |
| `homepage` | `RcplStr` | Optional URL |
| `dependencies` | `PluginDependencyList` | Declared dependencies |
| `capabilities` | `RcplStrList` | Application-defined capability names |
| `create` | nullable `PluginCreateFn` | Required initialization entry point |
| `start` | nullable `PluginStartFn` | Required activation entry point |
| `stop` | nullable `PluginStopFn` | Required deactivation entry point |
| `destroy` | nullable `PluginDestroyFn` | Required destruction entry point |
| reserved | four `usize` | Must be zero; reserved for additive ABI growth |

Validation rules:

- `magic` must match.
- `struct_size` must be at least the host's v1 descriptor size and at most a
  sane host limit.
- The pointer must be aligned.
- ABI compatibility must pass.
- All strings must be valid UTF-8 within bounded lengths.
- All lists must be bounded and have valid pointers.
- Dependency flags must be known.
- Plugin id must be 1-128 ASCII bytes from `A-Z`, `a-z`, `0-9`, `.`, `_`,
  or `-`. Identifiers are case-sensitive.
- Plugin version and dependency requirements must parse as semantic versions
  and semantic-version requirements.
- Host metadata requirements must pass.
- All four entry points must be present in v1.

Capability names are opaque UTF-8 strings interpreted by host policy. Author
names and other descriptive strings are UTF-8.

`struct_size` lets a producer publish a larger descriptor while a v1 host
ignores trailing bytes. The v1 field layout is frozen for ABI major 1: the
`rcpl-abi` descriptor type does not gain fields within 1.x. New descriptor
fields require a new descriptor symbol and ABI major version. A plugin built
against an older minor has the complete v1 layout and remains readable.

## Dependency declaration

```text
PluginDependency {
    id: RcplStr,
    version_requirement: RcplStr, // semver requirement, e.g. "^1.2"
    flags: u32,
    reserved: u32,               // must be zero
}
```

Known flags:

- bit 0 (`OPTIONAL`): the plugin can operate without this dependency.

The host parses the requirement with the `semver` crate and checks it against
the dependency's declared plugin version. The dependency graph detects missing
dependencies, incompatible versions, and cycles.

## Strings and lists

```text
RcplStr { ptr: *const u8, len: usize }
RcplStrList { ptr: *const RcplStr, len: usize }
PluginDependencyList { ptr: *const PluginDependency, len: usize }
```

Rules:

- Strings are UTF-8 and are **not** NUL-terminated. `len` is the byte length.
- An empty string may have a null pointer.
- A non-empty string must have a readable pointer for `len` bytes.
- An empty list may have a null pointer.
- A non-empty list pointer must be aligned for its element type.
- Lists are contiguous arrays of the declared element type.
- `RcplStr` values in a list have the same lifetime as the list.
- Producers must not mutate or free the data while the receiver may use it.
- Receivers must copy data they retain beyond the documented lifetime.
- RCPL's current validation bounds a string to 1 MiB and a list to 4096
  elements. These are sanity limits, not proof that a pointer is valid.

Descriptor strings and lists are plugin-owned and must remain valid while the
library is loaded.

## Host API table

The host passes a pointer to this table to `create`:

| Field | Type | Meaning |
| --- | --- | --- |
| `struct_size` | `usize` | Size known by the host |
| `abi_version` | `AbiVersion` | Host ABI version |
| `host_context` | `*mut c_void` | Opaque host-owned context |
| `log` | nullable `HostLogFn` | Log message callback |
| `emit_event` | nullable `HostEventFn` | Application event callback |
| `acquire_service` | nullable `HostAcquireServiceFn` | Opaque service lookup |
| `release_service` | nullable `HostReleaseServiceFn` | Opaque service release |
| reserved | four `usize` | Must be zero |

The plugin must:

- Check `struct_size` before reading v1 fields.
- Check that the host ABI is compatible with the plugin ABI.
- Treat callbacks as optional.
- Not call a callback if its function pointer is null.
- Release every acquired service exactly once through `release_service`.
- Not retain a service after `destroy` returns.

The table and `host_context` remain valid until `destroy` returns. The runtime
therefore keeps the table at a stable heap address and keeps the host context
alive.

Callback types:

```rust
type HostLogFn = extern "C" fn(
    host: *mut c_void,
    level: u32,
    message: RcplStr,
);

type HostEventFn = extern "C" fn(
    host: *mut c_void,
    event: RcplStr,
    payload: RcplStr,
);

type HostAcquireServiceFn = extern "C" fn(
    host: *mut c_void,
    name: RcplStr,
    out_service: *mut *mut c_void,
    error: *mut RcplError,
) -> RcplStatus;

type HostReleaseServiceFn = extern "C" fn(
    host: *mut c_void,
    service: *mut c_void,
);
```

Log levels: `0` trace, `1` debug, `2` info, `3` warn, `4` error. Unknown levels
must be forwarded or ignored, never treated as memory-unsafe input.

Host callbacks must not unwind. The RCPL runtime catches host-side panics.

## Opaque handles

```text
PluginHandle: an opaque, zero-sized marker type
PluginHandlePtr = *mut PluginHandle
```

The host never dereferences the pointer. A plugin casts it to its own state type
internally. The allocation belongs to the plugin and is freed by `destroy`.

One handle represents one plugin instance. Plugins should not use a single
global mutable state in place of per-instance state unless they synchronize it:
the same library may be loaded by multiple managers or processes.

## Lifecycle entry points

```rust
type PluginCreateFn = unsafe extern "C" fn(
    host: *const HostApi,
    out_handle: *mut PluginHandlePtr,
    error: *mut RcplError,
) -> RcplStatus;

type PluginStartFn = unsafe extern "C" fn(
    handle: PluginHandlePtr,
    error: *mut RcplError,
) -> RcplStatus;

type PluginStopFn = unsafe extern "C" fn(
    handle: PluginHandlePtr,
    error: *mut RcplError,
) -> RcplStatus;

type PluginDestroyFn = unsafe extern "C" fn(handle: PluginHandlePtr);
```

### `create`

- Validate the host table.
- Set `*out_handle = null` before doing work.
- On success, write a non-null handle and return `OK`.
- On failure, return a non-zero status, write an error if possible, and leave
  the handle null. RCPL defensively destroys a non-null handle returned with an
  error.
- Do not store the host table pointer beyond the plugin lifetime.

### `start`

- Called only after a successful `create`.
- Activate resources and begin work.
- On failure, leave the instance destroyable with no background work that
  could outlive `destroy`. RCPL records the failure and does not retry start for
  that instance.
- A successful `start` transitions the instance to active.

### `stop`

- Called only for an active instance.
- Stop and join all work that could use the library or host context.
- On failure, the host assumes code may still be executing and refuses to
  unload the library.
- A successful `stop` means `destroy` is safe.

### `destroy`

- Release all state reachable from the handle.
- Tolerate a null handle by doing nothing.
- Return nothing and never unwind.
- Must not call host services after returning.

RCPL calls `create`, `start`, `stop`, and `destroy` sequentially from the
manager's thread, but does not promise thread affinity. A plugin should not
assume it always runs on the thread that created it unless the host documents
that. Plugin-created threads may call host callbacks while active.

## Error reporting

```text
RcplError {
    code: i32,
    message_len: u32,
    message: [u8; 256],
}
```

The caller owns the buffer. The plugin writes through the provided pointer. The
message is UTF-8, may be truncated at a character boundary, and is only valid
inside that buffer. RCPL copies text into owned errors before returning.

The return status is authoritative. The error code should agree with it.

Defined status values:

| Code | Name | Meaning |
| --- | --- | --- |
| 0 | `OK` | success |
| -1 | `INVALID_ARGUMENT` | malformed or null argument |
| -2 | `ABI_INCOMPATIBLE` | ABI mismatch |
| -3 | `MISSING_ENTRY_POINT` | symbol or descriptor entry missing |
| -4 | `INVALID_DESCRIPTOR` | malformed descriptor |
| -5 | `DUPLICATE_PLUGIN` | duplicate identifier |
| -6 | `DEPENDENCY_MISSING` | required dependency unavailable |
| -7 | `DEPENDENCY_INCOMPATIBLE` | dependency version mismatch |
| -8 | `DEPENDENCY_CYCLE` | circular dependencies |
| -9 | `INIT_FAILED` | `create` failed |
| -10 | `START_FAILED` | `start` failed |
| -11 | `STOP_FAILED` | `stop` failed |
| -12 | `PANIC` | panic caught at a boundary |
| -13 | `INVALID_STATE` | operation invalid for current state |
| -14 | `NOT_FOUND` | requested item absent |
| -15 | `IO_ERROR` | filesystem or OS error |
| -16 | `HOST_REJECTED` | host declined the operation |
| -17 | `NOT_SUPPORTED` | feature unavailable |
| -18 | `INTERNAL` | unexpected framework error |

Future minor revisions may add negative codes. Plugins and hosts must treat
unknown codes as errors rather than misinterpreting them.

## Panics and unwinding

Rust's `extern "C"` boundary does not permit unwinding. A panic that crosses it
aborts the process (or triggers the compiler's non-unwinding path). Catching it
on the other side is too late.

Plugin obligations:

- Catch panics inside every exported function.
- `rcpl-sdk::guard` converts a panic into `PANIC` plus an error message.
- `rcpl-sdk::guard_destroy` contains panics in a void destructor.
- A `panic = "abort"` plugin build aborts immediately; no guard can prevent it.

Host obligations:

- Catch panics in host callbacks before they return through `extern "C"`.
- Never call a plugin entry point while holding a lock that a host callback
  could re-enter.

## Memory and ownership summary

| Object | Owner | Released by |
| --- | --- | --- |
| native library | RCPL `LoadedPlugin` | unload after `destroy` |
| plugin instance handle | plugin | plugin in `destroy` |
| host API table + context | host runtime | after `destroy` / plugin drop |
| descriptor strings/lists | plugin static data | library unload |
| host service pointer | host | plugin calls `release_service` |
| `RcplError` buffer | host caller | host stack/temporary |
| metadata copies | host | host Rust values |

No `String`, `Vec`, `Box`, or other Rust allocation is transferred across the
boundary. Producers free what they allocate.

## Threading

- Calls to one instance are serialized by the manager.
- Host callbacks may be invoked from plugin-created threads while the plugin is
  active.
- Host services must be thread-safe.
- A plugin must stop and join its threads before returning success from `stop`.
- Plugin global state must be synchronized; multiple instances can exist.

## Extension strategy

Within ABI 1.x:

- Keep the v1 `PluginDescriptor` layout frozen.
- Add optional host callbacks at the end of `HostApi`; plugins must check
  `struct_size` before reading fields they were not compiled with.
- Add status codes without reinterpreting old ones.
- Keep the descriptor symbol and all existing field offsets stable.

For an incompatible descriptor change:

- Introduce a new, major-qualified descriptor symbol (for example,
  `rcpl_plugin_descriptor_v2`) and a new ABI major.
- Do not change the v1 symbol's return type, layout, or meaning.
- A future host may probe supported descriptor symbols explicitly to retain
  legacy-plugin support; a v1 host only knows the v1 symbol and will not load a
  plugin that exports only a future symbol.

Rust `PluginDescriptor` fields are never silently appended within a major
version, because an old plugin's structure would be smaller than the new host
type.

Never expose a Rust type whose layout is not guaranteed by `#[repr(C)]`.
