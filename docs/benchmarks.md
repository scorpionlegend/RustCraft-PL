# Benchmarks

The workspace includes dependency-resolution and runtime benchmarks without
third-party benchmark dependencies. They report the median of repeated
measurements and are intended for comparing changes on the same machine and
build configuration, not as portable performance guarantees.

Run the benchmarks with:

```text
cargo bench -p rcpl-dependencies --bench resolution
cargo bench -p rcpl-runtime --bench inspection_and_activation
```

The dependency benchmark resolves a synthetic 1,000-plugin dependency chain;
its result is the planner's dependency-first activation order. The runtime
benchmark builds the `healthy-plugin` and `dependent-plugin` fixtures, measures
repeated uncached registration/descriptor inspection, and measures activation
of the two-plugin dependency chain. The activation measurement includes
resolution, native loading, and plugin lifecycle callbacks, so it represents
the manager's complete activation path rather than only the ordering algorithm.

The runtime benchmark invokes Cargo once to build its native fixtures under
`target/rcpl-bench-fixtures`. Run it outside another Cargo build and use the
same target architecture/profile when comparing results. Plugin code and
machine load affect the numbers; use multiple runs and compare relative changes.
