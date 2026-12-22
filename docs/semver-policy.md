# API stability and semantic versioning

This policy applies beginning with the first `1.0.0` release of RCPL crates.
Before `1.0.0`, public APIs may change between `0.y` releases; release notes
must call out source and behavior changes.

For upgrade steps from development releases, see the
[pre-1.0 migration guide](migration-1.0.md).

## Host-facing Rust API

The supported host-facing Rust API is the documented public API of the RCPL
crates, especially:

- `rcpl-runtime`: `PluginManager` and its builder, configuration and reports,
  lifecycle and state types, `HostServices`, policy and metadata extension
  points, and the types re-exported from `rcpl-abi`, `rcpl-metadata`, and
  `rcpl-dependencies`;
- public APIs of `rcpl-abi`, `rcpl-loader`, `rcpl-metadata`,
  `rcpl-dependencies`, and `rcpl-sdk` when used directly; and
- Cargo features and documented feature-dependent APIs.

The host-facing surface does not include private or `pub(crate)` items,
examples' host-defined APIs, undocumented implementation details, or
RustCraft-specific APIs (which belong in RustCraft). `#[doc(hidden)]` items are
not supported for application use.

The C plugin ABI is a separate compatibility contract. Its layout, entry-point
names, status values, and version negotiation are governed by
[the plugin ABI document](plugin-abi.md), not by Rust source compatibility
alone.

## Compatibility rules for 1.x

Within a major version:

- **Patch (`1.0.z`)** releases may fix bugs, security issues, and documentation
  without intentionally breaking the documented API or changing established
  behavior.
- **Minor (`1.y.0`)** releases may add API, features, and behavior in a
  backward-compatible way. New enum variants and struct fields must be
  compatible with existing exhaustive matches and construction patterns;
  prefer `#[non_exhaustive]`, builders, and accessors for extensible types.
- **Major (`2.0.0`)** releases may remove or change public items, alter
  signatures or trait contracts incompatibly, change feature behavior
  incompatibly, or revise the C ABI incompatibly.

An API change is breaking if it can require a host to edit source, change
documented behavior in a way existing hosts rely on, or invalidate an artifact
that the applicable ABI contract promises to support. Adding a required trait
method, changing a public field's type or visibility, removing a re-export, or
changing a feature's meaning is breaking. Adding a method with a default
implementation is intended to be additive, but still needs review for method
name collisions and behavioral implications.

RCPL does not promise that native plugins built with one Rust compiler or
dependency graph can be linked as Rust libraries into another host. Plugins
communicate through the documented C ABI; Rust types, allocators, and trait
objects must not cross that boundary unless a separate host-defined contract
explicitly says otherwise.

## Release checks

Before publishing a release:

1. Review public API changes in every crate, including re-exports and
   feature-gated APIs.
2. Confirm the version bump matches this policy and document user-visible
   changes and migrations.
3. Run workspace tests, doctests, Clippy, and the C ABI compatibility tests.
4. Keep `docs/plugin-abi.md` and the crate documentation consistent with the
   released contract.

This policy describes compatibility intent; it does not guarantee that native
plugins are safe. See [the security model](security.md).
