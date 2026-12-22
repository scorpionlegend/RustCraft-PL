# RustCraft PL (RCPL)

RCPL is a reusable, application-independent native plugin framework for Rust.
It defines a stable C ABI, loads native dynamic libraries on Windows, Linux,
and macOS, manages plugin lifecycles and dependencies, and leaves application
policy, permissions, APIs, and UI entirely to the host.

RustCraft is intended to be the first major integration, but RCPL contains no
RustCraft-specific APIs, package formats, permissions, configuration, or UI
code. Any Rust application can embed it.

> **Security notice:** native plugins run in the host process with the host's
> privileges. RCPL performs ABI, descriptor, metadata, and lifecycle checks, but
> it is not a sandbox and cannot make malicious native code safe. See
> [docs/security.md](docs/security.md).

## Capabilities

- Native `.dll`, `.so`, and `.dylib` loading through operating-system APIs.
- Versioned `#[repr(C)]` plugin ABI with `extern "C"` entry points.
- Opaque plugin handles and owned, explicit state.
- Fixed-capacity ABI errors; no allocator ownership crosses the boundary.
- Host API table for logging, application events, and generic host services.
- Discovery, metadata inspection, registration, enable/disable, load, start,
  stop, unload, state tracking, and structured lifecycle events with stable
  kinds, plugin context, and optional sequence correlation IDs.
- Per-path discovery diagnostics for registered, already-registered, rejected,
  and scan-failed paths.
- Optional bounded inspection caching keyed by canonical path and file identity.
- Dependency validation, semantic-version checks, optional dependencies,
  deterministic ordering, and cycle detection.
- Batch activation with optional best-effort rollback and safe failure recovery.
- Host-defined plugin APIs through guarded native symbol resolution.
- Host-defined opaque services with explicit acquire/release ownership.
- Composable metadata sources that layer sidecar data over ABI descriptors.
- Optional TOML and JSON sidecar-manifest adapters behind Cargo features.
- Typed, namespaced host metadata extensions kept outside the core ABI.
- Origin-aware metadata conflict rules for descriptors, manifests, and installed-package databases.
- Host-owned checksum and signature verification hooks that run before native loading.
- Host-configurable metadata requirements, plugin policy, services, and
  discovery locations.
- Defensive unload behavior: a plugin whose shutdown fails is never unloaded
  underneath potentially executing code.
- Example host and example native plugin, plus integration tests that build and
  load real native plugin fixtures.

## Workspace

| Crate | Responsibility |
| --- | --- |
| `rcpl-abi` | Stable C ABI, versions, descriptor, host table, errors, strings, opaque handle |
| `rcpl-loader` | Thin cross-platform native library loading and symbol lookup |
| `rcpl-metadata` | Plugin identity, owned metadata, requirements, and policies |
| `rcpl-dependencies` | Dependency graph validation, version checks, ordering, cycles |
| `rcpl-runtime` | Discovery, descriptor validation, lifecycle, manager, host bridge |
| `rcpl-sdk` | Plugin-author conveniences: descriptor macro, panic guards, host wrapper |

The examples live in `examples/example-host`, `examples/example-plugin`, and
the shared host-defined contract crate `examples/example-api`. Native test
fixtures live in `tests/test-plugins/`.

## Quick start

Add the runtime to a host application:

```toml
[dependencies]
rcpl-runtime = "1.0"
```

```rust
use rcpl_runtime::PluginManager;

fn load_plugins() -> Result<(), rcpl_runtime::Error> {
    let mut manager = PluginManager::builder()
        .search_path("plugins")
        .build();

    let discovery = manager.discover();
    for failure in &discovery.failures {
        eprintln!("{}: {}", failure.path.display(), failure.error);
    }

    for id in &discovery.discovered {
        manager.activate(id)?;
    }
    manager.shutdown_all();
    Ok(())
}
```

A plugin is a `cdylib` that exports `rcpl_plugin_descriptor_v1` and provides
`create`, `start`, `stop`, and `destroy` entry points. The SDK reduces the
boilerplate:

```rust
rcpl_sdk::declare_plugin! {
    id: "com.example.echo",
    name: "Example Echo Plugin",
    version: env!("CARGO_PKG_VERSION"),
    description: "A small example plugin.",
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
```

See the [example plugin](examples/example-plugin/src/lib.rs) for entry points,
state management, host logging, events, and panic guards.

## Build and test

```text
cargo build --workspace
cargo test --workspace
cargo run -p example-host
cargo run -p example-host --bin rcpl-diagnostics
```

See [Log and event routing](docs/logging-events.md) for GUI, CLI, and service
host callback patterns.
See [Benchmarks](docs/benchmarks.md) for performance benchmark commands and
scope.
See the [API stability and semantic versioning policy](docs/semver-policy.md)
for the 1.0 host-facing Rust API contract.

The runtime integration tests build real `cdylib` fixtures and exercise
successful loading, multiple plugins, dependency order, initialization failure,
ABI mismatch, missing descriptor symbols, invalid libraries, host policy,
state tracking, and shutdown. The tests use Rust's native toolchain and do not
require a WebAssembly runtime.

## Platform support

| Platform | Library format | Loader API |
| --- | --- | --- |
| Windows | `.dll` | `LoadLibraryExW`, `GetProcAddress`, `FreeLibrary` |
| Linux | `.so` | `dlopen`, `dlsym`, `dlclose` |
| macOS | `.dylib` | `dlopen`, `dlsym`, `dlclose` |

Other Unix-like targets can use the Unix implementation; platform naming is
centralized in `rcpl-loader`.

## Documentation

- [Tutorial: empty binary crate to host](docs/tutorial.md)
- [Installation layouts](docs/installation.md)
- [Architecture](docs/architecture.md)
- [Plugin ABI](docs/plugin-abi.md)
- [ABI conformance suite](docs/conformance.md)
- [Host integration](docs/integration.md)
- [Plugin development](docs/plugin-development.md)
- [Security model](docs/security.md)
- [Unsafe-code audit](docs/unsafe-code-audit.md)
- [Migrating to 1.0](docs/migration-1.0.md)


## ABI stability

The current ABI is **1.0.0**. A plugin is compatible when its ABI major matches
the host and its minor is no newer than the host's minor. Patch versions are
informational. Structures crossing the boundary are C-layout, versioned, and
size-checked; Rust traits, collections, and enums are not exposed.

The ABI is deliberately small. Additive changes use reserved fields or a new
descriptor symbol, and breaking changes require a new major version. See
[docs/plugin-abi.md](docs/plugin-abi.md) for the complete contract.

## License

MIT. See [LICENSE](LICENSE).
