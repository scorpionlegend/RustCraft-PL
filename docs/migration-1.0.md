# Migrating from pre-1.0 RCPL

This guide covers hosts and plugins moving from RCPL `0.x` development
releases to the first `1.0.0` release. It does not promise source compatibility
between `0.x` releases: pre-1.0 public APIs and behavior may change, and a
dependency update can require code changes.

## What carries across the 1.0 boundary

The planned `1.0.0` release keeps the RCPL crate family (`rcpl-runtime`,
`rcpl-abi`, `rcpl-sdk`, `rcpl-loader`, `rcpl-metadata`, and
`rcpl-dependencies`) and the ABI v1 descriptor contract. In particular:

- An ABI v1 plugin continues to export `rcpl_plugin_descriptor_v1`.
- ABI compatibility remains directional: same major, with the plugin minor no
  greater than the host minor. Patch is informational.
- ABI v1 descriptor layout and field meanings remain frozen.
- The C ABI does not promise Rust source or Rust-library compatibility across
  compiler versions. Plugins and hosts communicate through the C ABI.

Therefore, a plugin already conforming to ABI `1.x` does not need an ABI-major
migration just because its host moves from a pre-1.0 RCPL crate release to
RCPL `1.0.0`. It may still need rebuilding for platform, toolchain, packaging,
or host-defined API reasons.

## Host migration checklist

1. **Update crate versions explicitly.** Cargo's `0.x` caret requirements do
   not select `1.0.0`. Change each published RCPL dependency used by the host:

   ```toml
   [dependencies]
   rcpl-runtime = "1.0"
   ```

   If the host directly uses other published RCPL crates, update those
   requirements too. Keep the chosen versions aligned across the RCPL crate
   family.
2. **Compile and resolve API changes.** Recheck imports and public API use in
   `PluginManager`, `HostServices`, `PluginPolicy`, metadata sources, reports,
   and feature-gated manifest support. Do not rely on undocumented or
   `#[doc(hidden)]` items.
3. **Recheck host policy.** RCPL does not authorize plugins by default:
   capabilities are host-defined metadata, and checksum/signature hooks are
   host implementations. Confirm that the 1.0 host still applies its intended
   allowlists, integrity checks, and service permissions.
4. **Recheck lifecycle ownership.** Stop and join plugin work before successful
   stop; unload only after destroy. Review any use of `ResolvedSymbol` and do
   not call a copied raw address after its guard ends.
5. **Run the release checks:**

   ```text
   cargo test --workspace --all-features
   cargo clippy --workspace --all-targets --all-features -- -D warnings
   ```

   Also run the native host/plugin smoke test on each platform and architecture
   the host ships.

## Plugin migration checklist

1. Set `rcpl-abi` and `rcpl-sdk` dependency requirements to the published 1.x
   releases you intend to support. The exact package names remain the names
   declared in each crate's `Cargo.toml`.
2. Keep the v1 descriptor symbol, C-compatible layouts, and lifecycle
   signatures unchanged. Do not expose Rust trait objects, `String`, `Vec`,
   or Rust-layout enums through the ABI.
3. Check the host ABI version and optional callback/table sizes before using
   newer ABI additions. Treat unknown status codes as errors.
4. Keep descriptor strings/lists valid and immutable for their documented
   lifetime. Release host services exactly once and join all workers in `stop`.
5. Rebuild and test the native artifact for each target platform/architecture.
   A host-specific plugin API is a separate contract and may require its own
   migration even when the RCPL ABI is unchanged.

The [plugin-author guide](plugin-development.md), [ABI reference](plugin-abi.md),
and [conformance suite](conformance.md) provide the current implementation
examples and validation commands.

## Earlier development snapshots

There is no blanket migration recipe for every pre-1.0 commit or unpublished
snapshot. Compare the exact source revision you used with the 1.0 release,
review its release notes, then apply the host and plugin checklists above.
Do not infer the changes from version numbers alone; the 0.x compatibility
policy allowed breaking changes.

For the compatibility promise after migration, see the
[semantic-versioning policy](semver-policy.md).
