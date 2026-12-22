//! Host-side plugin runtime for RCPL.
//!
//! This crate combines native loading ([`rcpl_loader`]), ABI validation
//! ([`rcpl_abi`]), owned metadata ([`rcpl_metadata`]), and dependency
//! resolution ([`rcpl_dependencies`]) into a lifecycle manager.
//!
//! ```no_run
//! use rcpl_runtime::{PluginId, PluginManager};
//!
//! let mut manager = PluginManager::builder()
//!     .search_path("plugins")
//!     .build();
//! let report = manager.discover();
//! for failure in &report.failures {
//!     eprintln!("{}: {}", failure.path.display(), failure.error);
//! }
//! for id in &report.discovered {
//!     manager.activate(id)?;
//! }
//! manager.shutdown_all();
//! # Ok::<(), rcpl_runtime::Error>(())
//! ```
//!
//! # Threading
//!
//! The manager serializes lifecycle calls with `&mut self`. A plugin instance
//! is not assumed to be thread-safe, and the manager does not move plugin calls
//! between threads on its own. Keep a manager on one owning thread unless the
//! host has a plugin contract that explicitly permits migration; the manager is
//! intentionally not required to be `Send`.
//!
//! # API stability
//!
//! The host-facing Rust API is documented in this crate and the public
//! re-exports below. RCPL's 1.x compatibility promises are described in
//! `docs/semver-policy.md`; the native C ABI has a separate contract.
//!
//! # Security
//!
//! Native plugins run in the host process with the host's privileges. ABI
//! validation catches incompatible or malformed descriptors, not malicious
//! machine code. See the project's security documentation.

#![warn(missing_docs)]
#![forbid(unsafe_op_in_unsafe_fn)]

mod descriptor;
mod error;
mod host;
mod inspection_cache;
mod loaded;
mod manager;
mod policy;
mod state;

pub use error::{Error, PluginAction};
pub use host::{
    CorrelationId, HostServiceError, HostServices, LogLevel, NoopHostServices, PluginContext,
    PluginEvent, PluginEventFailure, PluginEventKind,
};
pub use inspection_cache::{InspectionCacheConfig, InspectionCacheStats};
pub use manager::{
    ActivationOptions, ActivationReport, DiscoveryFailure, DiscoveryPathResult,
    DiscoveryPathSummary, DiscoveryReport, ManagerConfig, PluginFailure, PluginManager,
    PluginManagerBuilder, PluginRecord, RecoveryOutcome, ResolvedSymbol, ShutdownReport,
};
pub use policy::{AllowAllPolicy, PluginArtifact, PluginCandidate, PluginPolicy, PolicyError};
pub use state::{FailureStage, PluginState};

// Re-export types that appear in the public API so hosts do not need to add
// every internal crate as a direct dependency.
pub use rcpl_abi::{AbiVersion, ABI_VERSION};
pub use rcpl_dependencies::{
    DependencyError, OptionalDependencyNote, Resolution, ResolutionOptions,
};
pub use rcpl_metadata::{
    parse_version, parse_version_requirement, DependencySpec, MetadataError, MetadataExtensions,
    MetadataMergePolicy, MetadataOrigin, MetadataOverlay, MetadataRequirements, MetadataResolver,
    MetadataSource, MetadataSourceContext, MetadataSourceError, PluginId, PluginMetadata,
    ResolvedMetadata,
};

#[cfg(any(feature = "manifest-toml", feature = "manifest-json"))]
pub use rcpl_metadata::{ManifestDependency, ManifestMetadataSource, PluginManifest};
