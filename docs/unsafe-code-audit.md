# Unsafe-code audit

**Review date:** 2026-12-21  
**Scope:** production Rust source under `crates/*/src`, plus the ABI layout
test's offset calculation. Native plugin code is outside the audited trusted
codebase and is governed by the C ABI contract.

## Summary

The unsafe code is concentrated at the native ABI and operating-system loader
boundaries. The review found no additional unsafe block whose stated
preconditions are not upheld by RCPL under its documented trusted-native-code
assumption. This is a source-level review, not proof that arbitrary native
plugins are safe.

All framework crates forbid implicit unsafe operations inside unsafe functions
with `#![forbid(unsafe_op_in_unsafe_fn)]`. Keep each unsafe operation in a
small explicit block and update this inventory whenever an unsafe boundary or
its ownership contract changes.

## Invariants by boundary

### `rcpl-abi`

- `RcplStr::as_str`: for non-empty values, the caller guarantees a readable,
  initialized allocation of `len` bytes that stays alive and immutable for the
  returned borrow. Null and over-limit lengths are rejected before forming a
  slice; UTF-8 is checked after the slice is formed.
- `RcplStrList::as_slice` and `PluginDependencyList::as_slice`: the caller
  guarantees `len` initialized elements in one allocation, alive for the
  returned borrow. The implementation rejects null non-empty pointers,
  misalignment, and excessive counts before calling `from_raw_parts`.
- `unsafe impl Sync` for the borrowed ABI string/list wrappers: safe operations
  only copy/inspect pointer metadata; dereferencing remains unsafe and requires
  the immutable-borrow contract above. These impls support static descriptors.
- Function-pointer aliases are `extern "C"` and marked unsafe where invocation
  requires ABI-owned pointer validity and plugin lifecycle preconditions.
- `layout_tests.rs::offset_of!`: `addr_of!` computes a field address without
  reading the uninitialized `MaybeUninit` value or forming a reference to it.

### `rcpl-loader`

- Platform loader handles are either valid handles returned by the matching OS
  open routine or null only on failed open. `Drop` closes each successful
  handle once.
- `unsafe impl Send for PlatformLibrary`: moving an OS module handle does not
  itself execute plugin code or invalidate it. Runtime lifecycle access remains
  serialized by the owning manager; the loader type does not expose `Sync`.
- `DynamicLibrary::resolve` requires a live library and a NUL-terminated symbol
  name. The returned address is only valid while that library stays loaded;
  the caller must know the true symbol signature before casting or calling it.
- Windows FFI buffers remain alive for the duration of each OS call. Unix
  `CString` paths and `CStr` symbols are NUL-terminated; `dlerror` pointers are
  copied before another loader call can invalidate them.

### `rcpl-runtime`

- Descriptor symbol conversion: the symbol comes from the open library's
  `rcpl_plugin_descriptor_v1`; the function/data pointer size check precedes
  conversion. The plugin must export a function with the documented ABI.
- Descriptor reads: the getter result must point to readable, aligned memory
  for the fixed header. After checking magic, size, and ABI, the plugin must
  provide a readable full v1 descriptor and valid borrowed strings/lists for
  the duration of validation. RCPL copies retained metadata. These are
  producer trust preconditions, not properties that pointer checks can prove.
- Host callback context: `host_context` is the `Arc<HostRuntime>` allocation
  kept alive by the loaded plugin record until `destroy` returns (or leaked if
  shutdown cannot prove safe release). The plugin must not call callbacks after
  that lifetime.
- Callback data and output pointers: plugin strings must be readable and
  immutable during callback execution; error and output slots must be writable
  for their declared types. Host callback panics are caught before crossing
  the C boundary. Invalid native pointers can still fault before Rust can
  return a validation error.
- Lifecycle function pointers and handles: pointers are copied from a
  validated descriptor while the library is held. Handles are plugin-owned and
  passed only to that plugin's entry points. Calls are serialized; successful
  `stop` must join plugin work before `destroy` and unload. A failed stop
  prevents unload, and drop intentionally leaks when necessary.
- `ResolvedSymbol`: the manager borrow prevents manager lifecycle operations
  while the guard is live. The host remains responsible for the symbol's exact
  type, ABI, synchronization, and not using a copied address after the guard
  ends.

### `rcpl-sdk`

- `Host::from_raw`: the unsafe caller guarantees a readable, aligned host
  table and a lifetime that covers plugin use. The SDK reads the fixed header
  first, checks the declared v1 size and ABI compatibility, then copies the
  table. This cannot validate a dishonest host pointer or size.
- `unsafe impl Send + Sync for Host`: the ABI requires host callbacks to be
  thread-safe and keeps the host context valid through plugin destruction;
  `Host` only forwards to those callbacks.
- Acquired service pointers are opaque. A `HostService` releases its pointer
  exactly once on drop; callers must obey the host-defined service contract and
  must not use the pointer after release.
- Exported plugin entry points must satisfy the C ABI, validate incoming host
  data through the SDK, and use `guard` to prevent Rust unwinding across the
  boundary. `panic = "abort"` remains process-fatal.

## Regression evidence

The repository tests exercise ABI size/alignment and descriptor offsets,
pointer and length rejection, ABI compatibility, callback panic containment,
host table validation, native C and Rust fixtures, guarded symbol lifetimes,
and refusal to unload after stop failure. Run:

```text
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

Passing these tests checks implementation invariants for valid fixture inputs;
it does not establish safety against a malicious in-process plugin. See the
[security model](security.md) and [native trust-boundary review](security-review.md).
