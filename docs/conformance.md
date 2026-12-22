# RCPL ABI conformance suite

The normative ABI contract is [Plugin ABI 1.0](plugin-abi.md). This page maps
that contract to the executable conformance tests in the repository. It is
intended for RCPL maintainers and for independent host/plugin authors checking
an implementation against ABI v1.

## Run the suite

From the repository root:

```text
cargo test --workspace --all-features
```

The C fixture requires a working native C compiler in addition to the Rust
toolchain. CI runs the suite on supported native platforms and also checks the
32-bit ABI layout on an i686 Linux target.

## Coverage map

| Contract area | Conformance evidence |
| --- | --- |
| C layout, size, alignment, field offsets | `crates/rcpl-abi/src/layout_tests.rs` (32-bit and 64-bit assertions) |
| ABI major/minor/patch compatibility direction | `crates/rcpl-abi/src/version.rs` tests |
| Descriptor magic, version, bounds, alignment, strings, lists, dependency flags, and required entry points | `crates/rcpl-runtime/src/descriptor.rs` tests |
| Real Rust plugin using only `rcpl-abi`, not the SDK | `tests/test-plugins/abi-only-plugin` and `raw_abi_plugin_runs_without_rcpl_sdk` |
| Independent C implementation of the v1 descriptor and lifecycle | `tests/test-plugins/c-abi-plugin` and `c_abi_plugin_runs_without_rust_abi_crates` |
| Missing symbol, incompatible ABI, malformed libraries, and native lifecycle | `crates/rcpl-runtime/tests/native_loading.rs` |
| Host table validation and service/callback helpers | `crates/rcpl-sdk/src/lib.rs` tests and runtime host callback tests |
| No application-specific dependency in the leaf ABI crate | `abi_has_no_application_metadata_dependencies` |

The C implementation is the language-neutral reference fixture: it declares
the ABI types locally and does not include or link the Rust ABI crate. Use it
alongside the tables and lifetime rules in [the ABI reference](plugin-abi.md);
do not infer ABI layout from Rust source alone.

## Minimum v1 interoperability checklist

An implementation claiming ABI v1 conformance must:

1. Export `rcpl_plugin_descriptor_v1` with the exact v1 getter signature.
2. Match the C layouts and offsets specified by the ABI reference for its
   target pointer width.
3. Report ABI version `1.x.y` and obey the directional compatibility rule:
   same major and plugin minor no greater than the host minor.
4. Provide a valid, static descriptor and all four required lifecycle
   entrypoints. Strings and lists remain readable and immutable for their
   required lifetime.
5. Honor the opaque handle, error-buffer, host-table size, optional callback,
   service-release, and lifecycle stop/join contracts.
6. Never allow a panic or exception to unwind through an `extern "C"` entry
   point or callback.

Run the suite on every supported target architecture. Passing RCPL's suite
proves behavior for its fixtures and tested paths; it is not a security
certification, a proof for arbitrary native code, or a substitute for
interoperability testing with an independently implemented host.

## Reference documents and fixtures

- [Normative ABI reference](plugin-abi.md)
- [Version and symbol evolution policy](plugin-abi.md#abi-versioning)
- [C fixture](../tests/test-plugins/c-abi-plugin/src/plugin.c)
- [Rust ABI-only fixture](../tests/test-plugins/abi-only-plugin/src/lib.rs)
- [Security model](security.md)
