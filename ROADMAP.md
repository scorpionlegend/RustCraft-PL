# RCPL Roadmap

RCPL (**RustCraft PL**) is a reusable, application-independent native plugin framework for Rust. The long-term goal is a production-grade framework with a stable ABI, first-class host integration, and RustCraft as its first major consumer rather than its defining dependency.

This roadmap is directional. ABI changes are only accepted with explicit versioning, compatibility tests, and documentation.

## Guiding principles

- Native loading first: no WebAssembly runtime is required.
- The ABI is a compatibility contract. Freeze what consumers depend on; version anything that changes.
- Hosts own application policy, permissions, services, metadata rules, and UI.
- RCPL must not grow RustCraft-specific APIs, package formats, or permissions.
- Native plugins are trusted code. RCPL improves robustness but does not claim sandboxing.
- Every milestone must keep the example host and example plugin working independently.
- Features need tests, documentation, and a failure story.

## Status snapshot

| Milestone | Theme | Status |
| --- | --- | --- |
| 0.1 | ABI foundation, loader, runtime, examples, docs, native tests | ✅<br>Complete |
| 0.2 | Host integration hardening | ✅<br>Complete |
| 0.3 | Metadata, manifests, and packaging hooks | Planned |
| 0.4 | Operations and observability | Planned |
| 0.5 | Cross-platform conformance | Planned |
| 0.6 | RustCraft integration pilot | Planned |
| 1.0 | Stable framework release | Planned |

✅ **Complete** milestones have all listed work checked. **Planned** milestones use unchecked task boxes.

The current ABI is **1.0.0**. ABI 1.x is the frozen foundation for the 1.0 framework release.

## 0.1 - Foundation

Completed:

- Cargo workspace with `rcpl-abi`, `rcpl-loader`, `rcpl-metadata`, `rcpl-dependencies`, `rcpl-runtime`, and `rcpl-sdk`.
- C-layout, versioned plugin ABI with opaque handles, borrowed strings, fixed-capacity errors, host callbacks, and explicit lifecycle entry points.
- Native `.dll`, `.so`, and `.dylib` loading through operating-system APIs.
- Plugin discovery, descriptor validation, registration, enable/disable, lifecycle state tracking, host policy, and lifecycle events.
- Dependency validation, optional dependencies, deterministic ordering, and cycle detection.
- Guarded host-defined plugin API symbol resolution.
- Conservative unload behavior after shutdown failure.
- Example host, example native plugin, and native integration fixtures.
- Architecture, ABI, integration, plugin development, and security documentation.

## 0.2 - Host integration hardening

Goal: make embedding RCPL pleasant and predictable for a real application.

- [x] Add a service-registry example where a host exposes an opaque, versioned service to a plugin.
- [x] Add a typed host-defined plugin API example using `resolve_symbol`.
- [x] Add batch activation rollback as an explicit option.
- [x] Improve recovery APIs for failed loads while preserving unload safety.
- [x] Define and test manager thread-affinity guidance and concurrency contracts.
- [x] Add policy examples for capabilities, path allowlists, and publisher metadata.
- [x] Add a small "integrating RCPL" tutorial that starts from an empty binary crate.
- [x] Review every public error for actionable context and stable matching.
- [x] Add API documentation tests for the main host and plugin workflows.

Delivered in the repository:
- `examples/example-api` defines a versioned host service and typed plugin API.
- `examples/example-host` provides the service, resolves the plugin API, and applies capability, path, and publisher policies.
- `examples/example-plugin` uses the service and exports the typed API.
- `ActivationOptions` supports opt-in batch rollback; `RecoveryOutcome` and `PluginManager::recover` cover safe failure recovery.
- Thread-affinity contracts are documented and covered by compile-fail and multi-threaded callback tests.
- `docs/tutorial.md` walks from an empty binary crate to a working host.

Exit criteria:

- [x] A new host can discover, authorize, activate, use, and shut down a plugin using only the public docs and examples.
- [x] A plugin can call at least one host service without depending on RustCraft.
- [x] Failure paths are demonstrated, not just described.

## 0.3 - Metadata, manifests, and packaging hooks

Goal: support richer metadata without standardizing an application package format.

- [ ] Define a metadata source abstraction so hosts can combine ABI descriptors with sidecar manifests.
- [ ] Provide optional TOML and JSON manifest adapters in a host-facing crate or feature.
- [ ] Support host-specific metadata extensions without putting them in the core ABI.
- [ ] Add metadata conflict rules: descriptor versus manifest versus installed package database.
- [ ] Define checksum and signature hooks for host policy; do not claim RCPL verifies trust by itself.
- [ ] Document recommended installation layouts for Windows, Linux, and macOS.
- [ ] Add tests for malformed, conflicting, and oversized metadata.
- [ ] Keep `rcpl-abi` free of application metadata formats.

Exit criteria:

- [ ] At least two metadata formats can feed the same runtime without ABI changes.
- [ ] RustCraft-specific metadata remains outside RCPL.

## 0.4 - Operations and observability

Goal: make plugin systems diagnosable in production.

- [ ] Expand structured lifecycle events with stable event kinds and plugin context.
- [ ] Add optional event correlation identifiers for load/start/stop sequences.
- [ ] Improve discovery diagnostics with per-path summaries.
- [ ] Add optional plugin inspection caching keyed by canonical path and file identity.
- [ ] Add a diagnostics example that prints a complete manager state report.
- [ ] Document log/event routing patterns for GUI, CLI, and service hosts.
- [ ] Add benchmarks for descriptor inspection, dependency resolution, and activation ordering.
- [ ] Add stress tests for many plugins and deep dependency graphs.
- [ ] Audit error messages for secrets or unbounded plugin-controlled text.

Exit criteria:

- [ ] A host operator can explain why a plugin was rejected, failed, or left loaded.
- [ ] Resolution remains deterministic and bounded under stress.

## 0.5 - Cross-platform conformance

Goal: verify the native loader and ABI on every supported platform, not just compile them.

- [ ] Run the full native integration suite on Windows, Linux, and macOS CI runners.
- [ ] Add architecture coverage where runners are available (x86_64 and ARM64).
- [ ] Add a C or C++ plugin fixture that speaks the ABI without `rcpl-sdk`.
- [ ] Add layout conformance checks for ABI structs on supported pointer widths.
- [ ] Run sanitizers where practical and Miri over safe Rust portions.
- [ ] Add loader tests for non-ASCII paths, long paths, missing symbols, and invalid images.
- [ ] Document platform-specific library search behavior.
- [ ] Verify unload behavior across all three platform loaders.

Exit criteria:

- [ ] The native suite passes on real Windows, Linux, and macOS runners.
- [ ] At least one non-Rust plugin proves the ABI is language-neutral in practice.

## 0.6 - RustCraft integration pilot

Goal: validate RCPL as an independent framework consumed by RustCraft.

- [ ] Integrate RCPL into RustCraft behind a host adapter.
- [ ] Define RustCraft's own permissions, services, metadata, and plugin API outside RCPL.
- [ ] Migrate one real RustCraft plugin end to end.
- [ ] Keep the standalone RCPL example host working without RustCraft.
- [ ] Collect friction points and feed them back into generic RCPL APIs.
- [ ] Remove or generalize anything that only makes sense for RustCraft.
- [ ] Document the split between framework responsibilities and host responsibilities.

Exit criteria:

- [ ] RustCraft is a consumer, not a dependency of RCPL.
- [ ] A second hypothetical host could integrate without adopting RustCraft concepts.

## 1.0 - Stable framework release

Goal: a production-ready release with explicit compatibility promises.

- [ ] Freeze the 1.0 host-facing Rust API and document semver policy.
- [ ] Confirm ABI 1.x compatibility policy and descriptor symbol strategy.
- [ ] Complete a security review focused on native trust boundaries.
- [ ] Complete an unsafe-code audit with documented invariants.
- [ ] Publish a conformance suite and ABI reference.
- [ ] Publish a plugin-author guide and a host-integration guide with tested snippets.
- [ ] Verify release builds and plugin artifacts on all supported platforms.
- [ ] Provide a migration guide from pre-1.0 versions.
- [ ] Tag the 1.0 release and publish crate documentation.

Exit criteria:

- [ ] No known ABI-breaking changes are pending in 1.x.
- [ ] All documented guarantees have tests.
- [ ] All non-guarantees, especially sandboxing, are stated plainly.

## Backlog and future compatibility

These are ideas, not commitments:

- Multiple plugin SDKs for the same ABI.
- Plugin-provided service registration with host-controlled handles.
- Capability negotiation beyond simple metadata names.
- A descriptor v2 symbol if the v1 layout ever needs a breaking change.
- Optional signed metadata/publisher identity hooks.
- Explicit, opt-in hot reload only after a plugin is fully unloaded.
- Additional native platforms with a clearly isolated platform backend.
- A separate optional scripting backend, if ever desired, without changing the native core.

## Non-goals

- Sandboxing native plugins in-process.
- A universal permission model.
- A universal plugin package format.
- RustCraft-specific APIs or UI inside RCPL.
- Loading untrusted native code into the host process and calling it safe.

## Definition of done for roadmap items

A roadmap item is complete when it has:

1. A documented contract and failure modes.
2. Unit or integration coverage.
3. An example or documentation update where user-visible.
4. No regression in the independent example host/plugin.
5. A versioning decision if it touches the ABI or public Rust API.
