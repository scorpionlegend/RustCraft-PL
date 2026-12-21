# RCPL architecture

## Purpose

RCPL is a plugin-loading framework, not an application framework. It owns the
mechanisms required to find, inspect, load, initialize, track, shut down, and
unload native plugins. It does not define an application's plugin API,
permission model, package format, UI, or configuration format.

RustCraft is an intended consumer. No crate in this workspace depends on
RustCraft.

## Design goals

- A small, versioned, C-compatible ABI that both Rust and future SDKs can use.
- Safe Rust host APIs around isolated operating-system calls.
- Deterministic discovery, dependency ordering, and error reporting.
- Explicit lifecycle and ownership.
- Host-controlled policy, metadata requirements, services, and paths.
- Conservative behavior when shutdown cannot be proven safe.

## Non-goals

- Sandboxing or restricting native code.
- Hot-reloading a library while its code may still execute.
- Defining a universal plugin API or permission system.
- Providing a scripting runtime.
- Guaranteeing that a plugin is correct or trustworthy.

## Crate graph

```text
rcpl-abi                 (no dependencies, no_std)
   ^
   |-- rcpl-sdk          (plugin author helpers)
   |-- rcpl-loader       (operating-system dynamic loading)
   |-- rcpl-metadata     (identity + metadata policy)
   |       ^
   |       |
   |-- rcpl-dependencies (graph + semver resolution)
   |
rcpl-runtime  depends on: abi, loader, metadata, dependencies
```

`rcpl-runtime` is the only crate that combines loading with ABI inspection and
lifecycle management. A host that needs only naming or metadata can use the
lower-level crates independently.

`rcpl-abi` is deliberately a leaf crate with no runtime dependencies. Manifest
formats, `serde`, TOML/JSON values, installed-package records, and typed host
extensions belong in `rcpl-metadata` or the host. A unit test in `rcpl-abi`
fails if a runtime dependency is added.

Application independence is also a workspace invariant: `tests/workspace-tests`
scans every core crate's manifest and source for RustCraft-specific references.
Host-specific metadata belongs in the host application and is carried through
the generic extension store.

## Native loading pipeline

### 1. Discovery

`PluginManager::discover` walks the directories the host configured.

- Only files with the platform native-library extension are candidates.
- Directory entries are sorted; canonical paths are deduplicated.
- Symbolic links are not followed, avoiding directory loops and surprising
  path escapes.
- Host checksum and signature hooks run before a candidate is opened. A
  rejection becomes a `DiscoveryFailure` without mapping the library.
- Every accepted candidate is inspected. A non-plugin native library,
  incompatible ABI, malformed descriptor, or duplicate identifier becomes a
  `DiscoveryFailure`; one bad file does not abort the scan.
- `DiscoveryReport::path_summaries` records a structured outcome for every
  candidate and directory error: registered, already registered, rejected, or
  scan failed. Summaries are sorted by path for deterministic diagnostics.
- An optional bounded inspection cache can reuse successful descriptor results,
  keyed by canonical path and file identity. It is bypassed when metadata sources
  are configured and never caches entry-point pointers.
- Registration records owned metadata and unloads the inspection copy of the
  library. Loading happens later.

The host can bypass discovery and call `register_library` for an exact path.

### 2. Inspection and validation

`NativePlugin::open` performs:

1. Open the native library through `rcpl-loader`.
2. Resolve `rcpl_plugin_descriptor_v1`.
3. Verify the function pointer representation is usable on the platform.
4. Read a fixed descriptor header (`magic`, `struct_size`, `abi_version`)
   before trusting the rest of the descriptor.
5. Reject bad magic, undersized or implausible sizes, misalignment, and
   incompatible ABI versions.
6. Validate every borrowed UTF-8 string and list with bounded lengths.
7. Parse plugin id, semantic version, dependency requirements, capabilities,
   authors, and optional metadata.
8. Apply host-configured metadata sources over the descriptor metadata.
9. Merge host-specific typed extensions into a separate extension store.
10. Apply host metadata requirements to the merged result.
11. Require all v1 lifecycle entry points.
12. Copy all retained data into owned Rust values.

The library can then be unloaded without leaving host references into it.

Inspection is not a sandbox. Resolving a symbol and calling the descriptor
getter executes native plugin code.

### 3. Registration

A `PluginRecord` stores owned metadata, canonical path, ABI version, enabled
flag, and lifecycle state. Records are keyed by `PluginId` in a `BTreeMap`, so
enumeration and error output are deterministic.

Re-registering the same path is idempotent. A second path claiming an existing
identifier is rejected.

### 4. Loading and initialization

`PluginManager::load`:

1. Requires the record to be enabled.
2. Runs the host `PluginPolicy`.
3. Reopens and revalidates the library.
4. Rejects the load if metadata differs from discovery.
5. Builds a `HostApi` table and calls the plugin's `create` entry point.
6. Stores the instance only after `create` succeeds with a non-null handle.

The `HostApi` table is heap-allocated so its address remains stable for the
plugin's lifetime: a plugin may retain the pointer until `destroy` returns.
The host context is an `Arc<HostRuntime>` whose allocation is also stable.

### 5. Activation

`PluginManager::start` requires the instance to be loaded and every required
dependency to be active. It calls `start` and records `Active` only on success.

`PluginManager::activate` builds a `DependencyGraph` from enabled records,
resolves the root and its transitive dependencies, and loads/starts them in
dependency-first order. `activate_all` does the same for all enabled plugins
and returns a per-plugin report instead of hiding one failure.

`activate_all_with(ActivationOptions { rollback_on_failure: true })` stops at
the first failure and unloads the plugins activated by that batch in reverse
order. Rollback is best effort: it cannot undo plugin side effects and stops if
an unload fails. Plugins active before the batch are never rolled back.

### 6. Shutdown and unload

`stop` calls the plugin's stop entry point. `unload` stops if needed, calls
`destroy`, removes the instance, and only then lets the native library drop.
Dependents are unloaded before dependencies. Direct `stop` or `unload` of a
plugin that a loaded dependent still uses is refused with `PluginInUse`; use
`shutdown_all` for dependency-ordered teardown.

`PluginManager::recover` provides a safe recovery path for failed records. It
resets a failed record when no instance is loaded, and unloads an instance
after a failed start. It refuses after a failed stop or unload.

If `stop` fails, RCPL treats the plugin as potentially still executing:

- The library is not unloaded.
- The instance is not destroyed.
- `unload` returns an error.
- If the manager is dropped in this condition, the remaining plugin libraries,
  host API tables, and host contexts are intentionally leaked. This trades
  resources for memory safety. The process can exit normally.

## Lifecycle state machine

```text
Discovered
    |
    v
 Loading --error--> Failed(Inspection/Loading)
    |
    v
 Loaded
    |
    v
 Starting --error--> Failed(Start)
    |
    v
 Active
    |
    v
 Stopping --error--> Failed(Stop)
    |
    v
 Stopped
    |
    v
 Unloading --error--> Failed(Unload)
    |
    v
 Unloaded
```

`Failed` is diagnostic state. The loaded-plugin table, not the state string,
is authoritative for whether native resources remain. A plugin can retry
`load` after an initialization failure. A failed stop is intentionally not
retryable through the same instance.

## Host integration boundary

`rcpl-runtime` provides generic interfaces only:

- `HostServices`: logs, manager events, plugin-defined events, opaque service
  lookup/release. Manager events have stable kinds, numeric codes, a plugin
  context containing id, canonical path, and ABI version, and optional
  correlation IDs grouping load/start/stop/unload sequences.
- `PluginPolicy`: host authorization before loading.
- `MetadataRequirements`: structural metadata policy.
- `ManagerConfig`: discovery paths and dependency options.

RCPL never gives a plugin direct access to host application types. A host that
exposes services does so through its own ABI contract behind an opaque pointer,
with its own permissions and validation.

The ABI callbacks bridge into `HostServices` through `HostRuntime`. All host
callbacks catch panics before returning through `extern "C"`.

Metadata origins (`Descriptor`, `InstalledPackageDatabase`, `SidecarManifest`,
and `Host`) are a host-layer concept, not ABI values. The resolver applies a
configurable precedence, always enforces descriptor identity/version agreement,
and reports conflicts with the contributing origin. The default precedence puts
the descriptor first, then the installed database, sidecar manifest, and other
host sources.

## Dependency management

The graph contains only metadata the host has made available (normally
enabled, registered plugins).

- Required missing or incompatible dependencies are errors.
- Optional missing dependencies are notes.
- Optional present dependencies are included by default.
- Cycles are detected and reported with a concrete cycle path.
- Kahn topological sorting with a sorted ready set gives deterministic order.

Hosts configure policy through `ResolutionOptions` and choose what enters the
graph.

## Concurrency model

- All manager lifecycle operations require `&mut PluginManager`, serializing
  calls made through one manager.
- A plugin instance is not assumed to be thread-safe.
- `HostServices` implementations must be `Send + Sync`; plugins may call host
  callbacks from their own threads while active. The runtime's callback bridge
  is exercised from multiple threads in tests.
- ABI contracts require a plugin's stop function to stop and join its work
  before returning success.
- RCPL does not migrate a plugin instance between threads on its own.
- `PluginManager` is intentionally not required to be `Send`; hosts keep it on
  one owning thread unless their plugin contract permits migration. A
  compile-fail documentation test records this contract.
- `ResolvedSymbol` borrows the manager so host-defined API calls cannot race
  with stop or unload.
- The plugin SDK's `Host` wrapper is `Send + Sync` because host callbacks are
  required to be thread-safe.

## Failure philosophy

- Discovery: collect failures and continue.
- Individual load/start: return an error and record state; do not destabilize
  the process.
- Batch activation: report per-plugin failures and continue deterministically.
- Shutdown: stop at the first failure because dependent code may still rely on
  the plugin that failed to stop.
- Drop: leak rather than unload code that may still execute.

Native code remains trusted. These rules improve robustness against bugs and
misdeclared plugins; they do not contain a malicious plugin.
