# Integrating RCPL into a host application

RCPL is designed to be embedded. A host supplies its own plugin policy,
services, metadata requirements, discovery paths, and user experience.

For a minimal step-by-step host, start with [the tutorial](tutorial.md).
For host-specific logging and event routing patterns, see
[Log and event routing](logging-events.md).

## Tested complete host

The complete, compiled host is
[`examples/example-host/src/main.rs`](../examples/example-host/src/main.rs).
It implements `HostServices`, configures the manager and host policy, provides
an opaque service, and resolves a plugin-defined symbol. The workspace builds
it and runs its policy tests. The matching
[example plugin](../examples/example-plugin/src/lib.rs) is compiled and loaded
by the complete example-host run.

The minimal `PluginManager` and `HostServices` examples in the API docs are
rustdoc-tested. Check both those snippets and the complete host with:

```text
cargo test --doc -p rcpl-runtime
cargo test -p example-host --all-features
cargo build -p example-plugin
cargo run -p example-host --bin example-host
```

## 1. Add the dependency

```toml
[dependencies]
rcpl-runtime = { path = "../RustCraft PL/crates/rcpl-runtime" }
```

If the host only needs ABI types or metadata, depend on `rcpl-abi` or
`rcpl-metadata` directly.

## 2. Implement host services

`HostServices` is the bridge from plugins back into the application. Every
method has a default, so implement only what the host supports.

```rust
use rcpl_runtime::{HostServices, LogLevel, PluginEvent};
use std::ffi::c_void;

struct MyHost;

impl HostServices for MyHost {
    fn log(&self, level: LogLevel, message: &str) {
        eprintln!("[plugin {level:?}] {message}");
    }

    fn event(&self, event: &PluginEvent) {
        // Manager lifecycle: discovered, loaded, started, stopped, failed...
        println!("[plugin manager] {event:?}");
    }

    fn plugin_event(&self, event: &str, payload: &str) {
        println!("[plugin event] {event}: {payload}");
    }

    fn acquire_service(&self, name: &str) -> Result<*mut c_void, rcpl_runtime::HostServiceError> {
        // Return opaque pointers to your own service objects. You define the
        // contract and must keep the pointer valid until release_service.
        Err(rcpl_runtime::HostServiceError::not_supported())
    }

    fn release_service(&self, service: *mut c_void) {
        // Reclaim the allocation if you handed one out.
        let _ = service;
    }
}
```

Host services are called from plugin threads while a plugin is active, so
implementations must be thread-safe.

## 3. Configure the manager

```rust
use rcpl_runtime::{
    InspectionCacheConfig, ManagerConfig, MetadataRequirements, PluginManager,
    ResolutionOptions,
};
use std::sync::Arc;

let requirements = MetadataRequirements {
    require_description: true,
    require_license: true,
    require_authors: true,
    ..MetadataRequirements::default()
};

let mut manager = PluginManager::builder()
    .search_path("plugins")
    .search_path("shared-plugins")
    .recursive_discovery(true)
    .metadata_requirements(requirements)
    .resolution_options(ResolutionOptions::default())
    .inspection_cache(InspectionCacheConfig::new(128))
    .host_services(Arc::new(MyHost))
    .build();
```

`ManagerConfig` can also be constructed directly and passed to
`PluginManager::new`.

### Optional inspection cache

`inspection_cache` enables a bounded LRU cache of successful descriptor
inspections. Entries are keyed by the canonical library path plus a file
identity containing the operating system's file identifier, file length, and
modification time. Replaced or edited libraries are therefore re-inspected.

The cache is intentionally limited:

- Only successful inspections are cached.
- It does not cache entry-point function pointers; loading always reopens and
  revalidates the library.
- It is bypassed when metadata sources are configured, because sidecar files
  are outside the library file identity and could change without invalidating
  the entry.
- It is an optimization, not a trust or integrity boundary. Checksum and
  signature hooks still run before cache lookup.

```rust
if let Some(stats) = manager.inspection_cache_stats() {
    println!("cache: {} hits, {} misses, {}/{} entries", stats.hits, stats.misses, stats.entries, stats.capacity);
}
manager.clear_inspection_cache();
```

## 4. Add metadata sources

The ABI descriptor is the identity and version source. A host can layer sidecar
metadata on top through `MetadataSource`:

```rust
use rcpl_runtime::{
    MetadataOverlay, MetadataSource, MetadataSourceContext, MetadataSourceError,
};
use std::path::PathBuf;

struct SidecarMetadata {
    suffix: &'static str,
}

impl MetadataSource for SidecarMetadata {
    fn name(&self) -> &str {
        "sidecar-metadata"
    }

    fn load(
        &self,
        context: MetadataSourceContext<'_>,
    ) -> Result<Option<MetadataOverlay>, MetadataSourceError> {
        let path = context.library_path.with_extension(self.suffix);
        if !path.exists() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|error| MetadataSourceError::new(error.to_string()))?;

        // Parse your own manifest format here. RCPL deliberately does not
        // standardize an application package format.
        let mut overlay = MetadataOverlay::default();
        overlay.description = Some(text);
        Ok(Some(overlay))
    }
}

let mut manager = PluginManager::builder()
    .search_path("plugins")
    .metadata_source(Arc::new(SidecarMetadata { suffix: "rcpl-meta" }))
    .metadata_merge_policy(rcpl_runtime::MetadataMergePolicy::RequireConsistent)
    .host_services(Arc::new(MyHost))
    .build();
```

Sources receive the canonical library path and descriptor metadata. They can
contribute display fields, authors, capabilities, and dependencies. Identity and
version declarations must match the descriptor. Authors, capabilities, and
dependencies are merged; scalar conflicts follow the configured merge policy.
Applied source names are recorded on each `PluginRecord` for diagnostics.

### Origin precedence and conflict rules

Every source declares a `MetadataOrigin`. The default priority, highest first, is:

| Origin | Default rank |
| --- | --- |
| `Descriptor` | 1 |
| `InstalledPackageDatabase` | 2 |
| `SidecarManifest` | 3 |
| `Host` | 4 |

Configure it through `MetadataResolver::with_origin_priority` or:

```rust
use rcpl_runtime::MetadataOrigin;

let mut manager = PluginManager::builder()
    .metadata_origin_priority([
        MetadataOrigin::Descriptor,
        MetadataOrigin::InstalledPackageDatabase,
        MetadataOrigin::SidecarManifest,
        MetadataOrigin::Host,
    ])
    .metadata_merge_policy(rcpl_runtime::MetadataMergePolicy::RequireConsistent)
    .host_services(Arc::new(MyHost))
    .build();
```

Conflict rules:

1. Plugin identity and version must agree across the descriptor and every source. Precedence never overrides a mismatch.
2. Scalar fields follow `MetadataMergePolicy`. `AbiAuthoritative` keeps a non-empty descriptor value; otherwise the highest-priority source wins. `SourceAuthoritative` lets the highest-priority source win. `RequireConsistent` reports any disagreement.
3. Authors and capabilities merge additively.
4. Dependencies merge by plugin id. The same id must use the same version requirement and optional flag.
5. Host extensions merge by namespace. Equal values merge silently; disagreements follow the merge policy.
6. Ties preserve source insertion order.
7. An origin omitted from the priority list ranks below listed origins.

An installed package database is just another source:

```rust
use rcpl_runtime::{MetadataOrigin, MetadataSource, MetadataSourceContext, MetadataSourceError};
use rcpl_runtime::MetadataOverlay;

struct InstalledDatabaseSource {
    // Host database handle, path, or query object.
}

impl MetadataSource for InstalledDatabaseSource {
    fn name(&self) -> &str {
        "host-installed-database"
    }

    fn origin(&self) -> MetadataOrigin {
        MetadataOrigin::InstalledPackageDatabase
    }

    fn load(
        &self,
        context: MetadataSourceContext<'_>,
    ) -> Result<Option<MetadataOverlay>, MetadataSourceError> {
        // Look up context.descriptor_metadata.id in the host database and
        // return an overlay, or None when the plugin is not installed.
        Ok(None)
    }
}
```

`ManifestMetadataSource` reports `MetadataOrigin::SidecarManifest`. Conflicts include the contributing source name and origin.

### Optional TOML and JSON manifest adapters

`rcpl-metadata` includes sidecar manifest adapters behind optional features. The
core metadata crate remains dependency-free when they are disabled, and
`rcpl-abi` never gains manifest-format dependencies. All of this integration is
host-side.

```toml
# Enable one format...
rcpl-runtime = { path = "../RustCraft PL/crates/rcpl-runtime", features = ["manifest-toml"] }
# ...or both.
# rcpl-runtime = { path = "...", features = ["manifests"] }
```

```rust
use rcpl_runtime::ManifestMetadataSource;

let mut manager = PluginManager::builder()
    .search_path("plugins")
    .metadata_source(Arc::new(ManifestMetadataSource::toml_sidecar()))
    .host_services(Arc::new(MyHost))
    .build();
```

The sidecar path replaces the library extension:

- `example_plugin.dll` → `example_plugin.rcpl.toml`
- `libexample_plugin.so` → `libexample_plugin.rcpl.toml`
- `libexample_plugin.dylib` → `libexample_plugin.rcpl.json` when JSON is selected

Use `toml_at(path)` or `json_at(path)` to read an exact file instead.

TOML manifest:

```toml
id = "com.example.echo"
version = "1.0.0"
description = "Additional metadata from a sidecar manifest."
authors = ["Example Publisher"]
license = "MIT"
capabilities = ["example.manifest"]

[extensions]
"com.example.priority" = "high"

[[dependencies]]
id = "com.example.base"
requirement = "^1.0"
optional = true
```

JSON manifest:

```json
{
  "id": "com.example.echo",
  "version": "1.0.0",
  "description": "Additional metadata from a sidecar manifest.",
  "authors": ["Example Publisher"],
  "license": "MIT",
  "capabilities": ["example.manifest"],
  "extensions": { "com.example.priority": "high" },
  "dependencies": [
    { "id": "com.example.base", "requirement": "^1.0", "optional": true }
  ]
}
```

All fields are optional. Unknown fields are ignored so a host can extend the
sidecar without breaking the generic adapter. Identity and version values, when
present, must agree with the ABI descriptor. The `id` field is optional; a
manifest that only adds capabilities or authors can omit it.

### Host-specific typed extensions

Host-specific data lives in `MetadataExtensions`, not in `PluginMetadata` or
`rcpl-abi`. Define your own type in the host:

```rust
#[derive(Clone, Debug, PartialEq)]
struct HostPriority(u8);

// In a MetadataSource:
let mut overlay = MetadataOverlay::default();
overlay
    .extensions
    .insert("com.example.priority", HostPriority(10));

// In host policy or application code:
if let Some(priority) = candidate
    .extensions
    .get::<HostPriority>("com.example.priority")
{
    println!("plugin priority: {}", priority.0);
}
```

`MetadataExtension` is implemented automatically for types that are
`Any + Send + Sync + Debug + PartialEq`. Namespaces are host-defined;
reverse-DNS names are recommended. The same namespace from multiple sources is
merged using the configured `MetadataMergePolicy`.

Registered plugins expose extensions through `PluginRecord::extensions()`.
Policy checks receive them in `PluginCandidate::extensions`.

Manifest adapters expose a string extension map:

```toml
[extensions]
"com.example.priority" = "high"
```

```json
{ "extensions": { "com.example.priority": "high" } }
```

Parse string values with your own schema. Unknown top-level manifest fields are
still ignored, which keeps the adapter forward-compatible.

## 5. Apply an application policy

RCPL does not define permissions or capabilities. The host does.

```rust
use rcpl_runtime::{PluginCandidate, PluginPolicy, PolicyError};

struct AllowListedCapabilities;

impl PluginPolicy for AllowListedCapabilities {
    fn check(&self, candidate: PluginCandidate<'_>) -> Result<(), PolicyError> {
        if candidate.metadata.has_capability("myapp.network") {
            // Check user consent, signatures, settings, etc. here.
        }
        Ok(())
    }
}
```

Then add `.policy(Arc::new(AllowListedCapabilities))`.

The policy runs before a library is loaded for use. It receives owned metadata,
the canonical path, the ABI version, and host-specific metadata extensions.

### Checksum and signature hooks

`PluginPolicy` also has two default hooks:

```rust
use rcpl_runtime::{PluginArtifact, PluginPolicy, PolicyError};

struct IntegrityPolicy {
    // Host keys, expected digests, trust roots, caches, etc.
}

impl PluginPolicy for IntegrityPolicy {
    fn check(&self, _candidate: rcpl_runtime::PluginCandidate<'_>) -> Result<(), PolicyError> {
        Ok(())
    }

    fn check_checksum(&self, artifact: &PluginArtifact<'_>) -> Result<(), PolicyError> {
        let bytes = artifact
            .read_bytes()
            .map_err(|error| PolicyError::new(error.to_string()))?;
        // Compute your chosen digest (SHA-256, BLAKE3, ...) and compare it
        // with a host-owned expected value.
        let _digest = bytes;
        Ok(())
    }

    fn check_signature(&self, artifact: &PluginArtifact<'_>) -> Result<(), PolicyError> {
        // Read the host's detached signature format, verify it with the
        // host's chosen algorithm, and check the signer against a trust root.
        let _path = artifact.path();
        Ok(())
    }
}
```

These hooks run before RCPL opens the library during registration/discovery and
again before an instance is loaded. Check failures become
`Error::ChecksumRejected` or `Error::SignatureRejected`. Hooks should be
idempotent and may cache expensive verification results.

RCPL provides no hash algorithm, key material, signature format, trust root, or
network revocation service. It only provides the pre-load hook and reports the
host's decision. A passing hook is not an RCPL trust statement.

`examples/example-host/src/policies.rs` contains runnable examples for:

- capability allowlists,
- path allowlists,
- publisher/author allowlists,
- and a composite policy.

Policies are host policy. RCPL only provides the hook and passes structured
metadata.

## 6. Discover or register plugins

Scan configured directories:

```rust
let report = manager.discover();
for id in &report.discovered {
    println!("found {id}");
}
for failure in &report.failures {
    eprintln!("rejected {}: {}", failure.path.display(), failure.error);
}
for summary in &report.path_summaries {
    match &summary.result {
        rcpl_runtime::DiscoveryPathResult::Registered { plugin_id } => {
            println!("registered {plugin_id} from {}", summary.path.display());
        }
        rcpl_runtime::DiscoveryPathResult::AlreadyRegistered { plugin_id } => {
            println!("already registered {plugin_id} from {}", summary.path.display());
        }
        rcpl_runtime::DiscoveryPathResult::Rejected { message } => {
            eprintln!("rejected {}: {message}", summary.path.display());
        }
        rcpl_runtime::DiscoveryPathResult::ScanFailed { message } => {
            eprintln!("scan failed at {}: {message}", summary.path.display());
        }
        _ => {}
    }
}
```

`path_summaries` is sorted by path and has one entry per candidate library or
directory error. `AlreadyRegistered` appears when the same canonical path is
scanned again or is idempotently registered.

Or register an exact library:

```rust
let id = manager.register_library("plugins/my_plugin.dll")?;
```

Discovery does not enable any special trust: every candidate is inspected and
validated, and must still pass policy before an instance is created. Inspection
itself executes the native descriptor getter, so only scan directories whose
code you are willing to map into the process.

See [recommended installation layouts](installation.md) for platform-specific
code, data, configuration, permission, and upgrade guidance.

## 7. Control the lifecycle

Low-level, explicit control:

```rust
manager.load(&id)?;   // create/init the instance
manager.start(&id)?;  // activate; required dependencies must be active
manager.stop(&id)?;   // deactivate, keep the library loaded
manager.unload(&id)?; // stop if needed, destroy, unload
```

Direct stop or unload is refused while a loaded dependent still declares a
dependency on the plugin. Use `shutdown_all` for dependency-ordered teardown.

Dependency-aware activation:

```rust
// Load and start this plugin and its transitive dependencies in order.
let activated = manager.activate(&id)?;

// Activate every enabled plugin and collect per-plugin failures.
let report = manager.activate_all()?;
for failure in report.failures {
    eprintln!("{} failed: {}", failure.id, failure.error);
}
```

`activate` does not roll back plugins that were already activated if a later
one fails. Inspect manager state or call `shutdown_all` to recover.

Batch activation can opt into rollback:

```rust
use rcpl_runtime::ActivationOptions;

let report = manager.activate_all_with(ActivationOptions {
    rollback_on_failure: true,
})?;
println!("rolled back: {:?}", report.rolled_back);
for failure in report.rollback_failures {
    eprintln!("rollback failed for {}: {}", failure.id, failure.error);
}
```

Rollback is best effort. It unloads plugins activated by this batch in reverse
order, cannot undo plugin side effects, and stops if an unload fails.

## 8. Inspect state and metadata

```rust
if let Some(record) = manager.plugin(&id) {
    println!("{} {} at {}", record.metadata().name, record.metadata().version, record.path().display());
    println!("state: {}", record.state());
    println!("enabled: {}", record.is_enabled());
}
println!("loaded: {}", manager.is_loaded(&id));
println!("active: {}", manager.is_active(&id));
```

Plugin identifiers are deterministic `BTreeMap` keys, so iteration order is
stable.

For a complete state dump, run the diagnostics example:

```text
cargo run -p example-host --bin rcpl-diagnostics
cargo run -p example-host --bin rcpl-diagnostics -- --dir path/to/plugins
```

It prints manager configuration, per-plugin records, loaded and active state, metadata provenance, extension namespaces, dependency declarations, inspection-cache counters, discovery path summaries, activation results, and shutdown results.

## Explaining plugin outcomes

Use structured errors and reports as the operator-facing source of truth:

- Discovery failures pair the candidate path with an `Error` explaining
  rejection (for example, an incompatible ABI, invalid descriptor, or policy
  rejection). `DiscoveryPathSummary` also gives a concise per-path result.
- Activation failures include the plugin ID and the original error. A failed
  plugin record retains its `FailureStage` and diagnostic message in
  `PluginState::Failed`; check `manager.is_loaded(id)` separately because a
  failed stop can leave the native instance loaded.
- `ShutdownReport::failure` explains the first error that stopped orderly
  shutdown. `ShutdownReport::retained` explicitly lists every plugin still
  loaded afterward. Those instances are kept loaded to preserve lifecycle and
  dependency safety; retry shutdown after resolving the reported problem.

The diagnostics example prints discovery and activation errors and reports both
unloaded and still-loaded plugin IDs at shutdown.

## 9. Enable and disable

```rust
manager.disable(&id)?;
manager.enable(&id)?;
```

A plugin with a live instance must be unloaded before it can be disabled. This
prevents a disabled-but-running state.

## 10. Recover from failures

`recover` resets a failed record when no instance is loaded, or safely unloads
an instance after a failed start:

```rust
match manager.recover(&id)? {
    rcpl_runtime::RecoveryOutcome::RecordReset => println!("ready to retry"),
    rcpl_runtime::RecoveryOutcome::InstanceUnloaded => println!("instance cleaned up"),
}
```

Recovery refuses after a failed stop or unload. In that case plugin code may
still be executing, and RCPL preserves unload safety instead of forcing the
library out.

## 11. Shut down

```rust
let report = manager.shutdown_all();
println!("unloaded {:?}", report.unloaded);
if let Some(failure) = report.failure {
    eprintln!("shutdown stopped at {}: {}", failure.id, failure.error);
}
```

Dependents unload before dependencies. If a plugin's stop function fails, RCPL
stops shutting down, leaves the library loaded, and reports the failure. Do not
force-unload it. At process exit the manager intentionally leaks such plugins
rather than risking execution of unmapped code.

## Error handling

All host operations return `rcpl_runtime::Error`, which distinguishes:

- native loader failures,
- ABI incompatibility,
- malformed descriptors and metadata,
- dependency failures,
- host policy rejection,
- duplicate or unknown plugins,
- invalid lifecycle state,
- plugin entry-point failures with ABI status and message.

Discovery and batch activation return reports instead of throwing away all
context at the first failure.

Match on structured variants and fields, not `Display` text. Public error enums
are non-exhaustive so new variants can be added in later minor releases; always
include a wildcard arm. Useful fields include `FailureStage`, `PluginAction`,
ABI status codes, plugin ids, paths, required versions, and found versions.

## Defining your own plugin API

RCPL's ABI intentionally contains only the lifecycle and generic host
services. A host application defines its own plugin API as additional native
exports and resolves them through the manager:

```rust
#[repr(C)]
pub struct MyApiV1 {
    pub abi_version: u32,
    pub open_document: Option<unsafe extern "C" fn(*const std::ffi::c_char) -> i32>,
}

manager.load(&id)?;
manager.start(&id)?;

let symbol = manager.resolve_symbol(&id, "myapp_plugin_api_v1")?;
// SAFETY: this host defines and versions the symbol's exact type. The
// ResolvedSymbol guard keeps the plugin library loaded for this borrow.
let api = unsafe { &*(symbol.as_ptr() as *const MyApiV1) };
assert_eq!(api.abi_version, 1);

drop(symbol); // release the manager borrow before stopping/unloading
manager.unload(&id)?;
```

`resolve_symbol` returns a guard tied to `&mut PluginManager`. The borrow
prevents lifecycle changes while the host uses the symbol. Interpreting the raw
address is unsafe and entirely the host's contract: use `#[repr(C)]` types,
version the API, document ownership, and never retain the pointer past the
guard or the plugin's lifetime.

## Host services

RCPL deliberately provides only generic service plumbing. A host that wants to
expose, for example, a document API to plugins should:

1. Define its own `#[repr(C)]` service interface and version it.
2. Return a pointer to it from `acquire_service`.
3. Keep it valid until `release_service`.
4. Document ownership and thread-safety.
5. Enforce permissions in the host, not in RCPL.

A plugin receives an opaque `*mut c_void`. Only plugins that know the host's
service contract should cast it.

`examples/example-api` defines a versioned greeter service shared by the example
host and plugin. `examples/example-host` supplies the service through
`acquire_service`/`release_service`; `examples/example-plugin` acquires it during
`start`, validates its version and size, calls it, and releases it. The example
plugin also exports a typed API table that the host resolves with
`resolve_symbol`.

## Logging and events

- `HostServices::log` receives plugin logs.
- `HostServices::event` receives manager lifecycle events.
- `HostServices::plugin_event` receives arbitrary events emitted by plugins.

Lifecycle events are structured:

```rust
fn event(&self, event: &rcpl_runtime::PluginEvent) {
    match event.kind() {
        rcpl_runtime::PluginEventKind::Started => {
            let context = event.context();
            println!(
                "{} started from {}",
                context.plugin_id(),
                context.library_path().display()
            );
        }
        rcpl_runtime::PluginEventKind::Failed => {
            if let Some(failure) = event.failure() {
                eprintln!("{}: {}", failure.stage(), failure.message());
            }
        }
        _ => {}
    }
}
```

`PluginEventKind` has stable string names and numeric codes. `PluginContext`
carries the plugin id, canonical library path, and ABI version. Failure events
carry a `PluginEventFailure` with the stage and diagnostic message. Match on
these values rather than debug output.

Lifecycle sequences also carry an optional `CorrelationId`:

- load: `Loading` and `Loaded` or `Failed`
- start: `Starting` and `Started` or `Failed`
- stop: `Stopping` and `Stopped` or `Failed`
- unload: `Unloading` and `Unloaded` or `Failed`

One-shot events such as `Discovered` have no correlation id. IDs are unique
within a manager's lifetime, not globally across processes or restarts.

```rust
if let Some(correlation) = event.correlation_id() {
    println!("sequence {correlation}");
}
```

The three channels are separate so a host can route them differently.

## Threading

Keep manager calls serialized. RCPL requires `&mut PluginManager` for lifecycle
operations and does not introduce concurrent calls to one plugin instance. A
plugin may call host callbacks from its own threads while active; host services
must handle that.

`PluginManager` is intentionally not required to be `Send`: some native plugins
have thread affinity. Keep it on one owning thread unless your plugin contract
explicitly permits migration.

## Example

`examples/example-host` is a complete binary host. `examples/example-plugin` is
a complete native plugin. Run:

```text
cargo build -p example-plugin
cargo run -p example-host
```

Or scan a directory containing the plugins you want to manage:

```text
cargo run -p example-host -- --dir path/to/plugins
```
