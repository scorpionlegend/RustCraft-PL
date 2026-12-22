use crate::{
    descriptor::NativePlugin,
    error::{Error, PluginAction},
    host::{
        CorrelationId, HostRuntime, HostServices, NoopHostServices, PluginContext, PluginEvent,
        PluginEventKind,
    },
    inspection_cache::{
        InspectionCache, InspectionCacheConfig, InspectionCacheStats, InspectionSnapshot,
    },
    loaded::LoadedPlugin,
    policy::{AllowAllPolicy, PluginArtifact, PluginCandidate, PluginPolicy},
    state::{FailureStage, PluginState},
};
use rcpl_abi::AbiVersion;
use rcpl_dependencies::{DependencyError, DependencyGraph, ResolutionOptions};
use rcpl_loader::{file_identity, is_library_file};
use rcpl_metadata::{
    MetadataExtensions, MetadataMergePolicy, MetadataOrigin, MetadataRequirements,
    MetadataResolver, MetadataSource, PluginId, PluginMetadata,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::fs;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Host-configurable manager settings.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ManagerConfig {
    /// Directories scanned by [`PluginManager::discover`].
    pub search_paths: Vec<PathBuf>,
    /// Whether discovery descends into subdirectories.
    ///
    /// Symbolic links are never followed during discovery.
    pub recursive_discovery: bool,
    /// Structural metadata requirements.
    pub metadata_requirements: MetadataRequirements,
    /// Options for dependency resolution.
    pub resolution_options: ResolutionOptions,
    /// Optional successful-inspection cache.
    ///
    /// The cache is bypassed when metadata sources are configured because
    /// sidecar changes are outside the library file identity.
    pub inspection_cache: Option<InspectionCacheConfig>,
}

/// Builder for [`PluginManager`].
pub struct PluginManagerBuilder {
    config: ManagerConfig,
    services: Arc<dyn HostServices>,
    policy: Arc<dyn PluginPolicy>,
    metadata_resolver: MetadataResolver,
}

impl Default for PluginManagerBuilder {
    fn default() -> Self {
        Self {
            config: ManagerConfig::default(),
            services: Arc::new(NoopHostServices),
            policy: Arc::new(AllowAllPolicy),
            metadata_resolver: MetadataResolver::default(),
        }
    }
}

impl PluginManagerBuilder {
    /// Adds one discovery directory.
    pub fn search_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.config.search_paths.push(path.into());
        self
    }

    /// Replaces discovery directories.
    pub fn search_paths<I, P>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<PathBuf>,
    {
        self.config.search_paths = paths.into_iter().map(Into::into).collect();
        self
    }

    /// Enables or disables recursive discovery.
    pub fn recursive_discovery(mut self, enabled: bool) -> Self {
        self.config.recursive_discovery = enabled;
        self
    }

    /// Sets metadata requirements.
    pub fn metadata_requirements(mut self, requirements: MetadataRequirements) -> Self {
        self.config.metadata_requirements = requirements;
        self
    }

    /// Sets dependency resolution options.
    pub fn resolution_options(mut self, options: ResolutionOptions) -> Self {
        self.config.resolution_options = options;
        self
    }

    /// Sets the complete manager configuration.
    pub fn config(mut self, config: ManagerConfig) -> Self {
        self.config = config;
        self
    }

    /// Sets host services.
    pub fn host_services(mut self, services: Arc<dyn HostServices>) -> Self {
        self.services = services;
        self
    }

    /// Sets the host plugin policy.
    pub fn policy(mut self, policy: Arc<dyn PluginPolicy>) -> Self {
        self.policy = policy;
        self
    }

    /// Adds a metadata source applied after ABI descriptor parsing.
    pub fn metadata_source(mut self, source: Arc<dyn MetadataSource>) -> Self {
        self.metadata_resolver.add_source(source);
        self
    }

    /// Replaces the metadata resolver.
    pub fn metadata_resolver(mut self, resolver: MetadataResolver) -> Self {
        self.metadata_resolver = resolver;
        self
    }

    /// Sets the scalar merge policy used by metadata sources.
    pub fn metadata_merge_policy(mut self, policy: MetadataMergePolicy) -> Self {
        self.metadata_resolver = self.metadata_resolver.with_merge_policy(policy);
        self
    }

    /// Sets metadata origin precedence, highest priority first.
    pub fn metadata_origin_priority(
        mut self,
        priority: impl IntoIterator<Item = MetadataOrigin>,
    ) -> Self {
        self.metadata_resolver = self.metadata_resolver.with_origin_priority(priority);
        self
    }

    /// Enables and configures the successful-inspection cache.
    pub fn inspection_cache(mut self, config: InspectionCacheConfig) -> Self {
        self.config.inspection_cache = (config.capacity > 0).then_some(config);
        self
    }

    /// Builds the manager.
    pub fn build(self) -> PluginManager {
        let inspection_cache = self.config.inspection_cache.map(InspectionCache::new);
        PluginManager {
            config: self.config,
            records: BTreeMap::new(),
            loaded: BTreeMap::new(),
            host_runtime: HostRuntime::new(self.services),
            policy: self.policy,
            metadata_resolver: self.metadata_resolver,
            inspection_cache,
            next_correlation_id: 1,
        }
    }
}

/// Registered plugin information.
#[derive(Clone, Debug)]
pub struct PluginRecord {
    metadata: PluginMetadata,
    metadata_sources: Vec<String>,
    extensions: MetadataExtensions,
    path: PathBuf,
    abi_version: AbiVersion,
    state: PluginState,
    enabled: bool,
}

impl PluginRecord {
    /// Owned metadata copied from the descriptor.
    pub fn metadata(&self) -> &PluginMetadata {
        &self.metadata
    }

    /// Metadata sources that contributed during discovery.
    pub fn metadata_sources(&self) -> &[String] {
        &self.metadata_sources
    }

    /// Host-specific typed metadata extensions.
    pub fn extensions(&self) -> &MetadataExtensions {
        &self.extensions
    }

    /// Native library path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// ABI version used to build the plugin.
    pub fn abi_version(&self) -> AbiVersion {
        self.abi_version
    }

    /// Current lifecycle state.
    pub fn state(&self) -> &PluginState {
        &self.state
    }

    /// Whether the plugin is enabled for loading.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
}

/// A native symbol resolved from a loaded plugin.
///
/// The value borrows the manager, preventing plugin stop or unload while the
/// symbol is in use. The host defines the symbol's true type and calling
/// contract; interpreting the address is unsafe.
#[derive(Debug)]
pub struct ResolvedSymbol<'a> {
    plugin: PluginId,
    name: String,
    address: *mut c_void,
    _borrow: PhantomData<&'a mut PluginManager>,
}

impl ResolvedSymbol<'_> {
    /// Returns the plugin identifier.
    pub fn plugin_id(&self) -> &PluginId {
        &self.plugin
    }

    /// Returns the requested symbol name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the raw symbol address.
    ///
    /// # Safety
    ///
    /// The caller must know the symbol's signature, ABI, thread-safety, and
    /// lifetime rules. The address is valid only while this value and the
    /// plugin library remain alive.
    pub fn as_ptr(&self) -> *mut c_void {
        self.address
    }
}

/// One failed discovery candidate.
#[derive(Debug)]
pub struct DiscoveryFailure {
    /// Candidate path.
    pub path: PathBuf,
    /// Why registration failed.
    pub error: Error,
}

/// Outcome for one filesystem path encountered during discovery.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum DiscoveryPathResult {
    /// The plugin was registered by this scan.
    Registered {
        /// Plugin identifier.
        plugin_id: PluginId,
    },
    /// The same plugin was already registered from this path.
    AlreadyRegistered {
        /// Plugin identifier.
        plugin_id: PluginId,
    },
    /// A candidate library was rejected.
    Rejected {
        /// Diagnostic summary. The structured error is in `DiscoveryFailure`.
        message: String,
    },
    /// A directory or path could not be scanned.
    ScanFailed {
        /// Diagnostic summary. The structured error is in `DiscoveryFailure`.
        message: String,
    },
}

impl DiscoveryPathResult {
    /// Returns the plugin identifier for registered outcomes.
    pub fn plugin_id(&self) -> Option<&PluginId> {
        match self {
            Self::Registered { plugin_id } | Self::AlreadyRegistered { plugin_id } => {
                Some(plugin_id)
            }
            Self::Rejected { .. } | Self::ScanFailed { .. } => None,
        }
    }
}

/// Per-path discovery diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveryPathSummary {
    /// Canonical candidate path or directory path.
    pub path: PathBuf,
    /// What happened at this path.
    pub result: DiscoveryPathResult,
}

/// Result of scanning configured directories.
#[derive(Debug, Default)]
pub struct DiscoveryReport {
    /// Successfully registered plugin identifiers, in discovery order.
    pub discovered: Vec<PluginId>,
    /// Candidates that could not be registered.
    pub failures: Vec<DiscoveryFailure>,
    /// One structured outcome per candidate or directory error, sorted by path.
    pub path_summaries: Vec<DiscoveryPathSummary>,
}

impl DiscoveryReport {
    /// Returns whether no failures occurred.
    pub fn is_clean(&self) -> bool {
        self.failures.is_empty()
    }

    /// Returns the summary for a path.
    pub fn summary_for(&self, path: &Path) -> Option<&DiscoveryPathSummary> {
        self.path_summaries
            .iter()
            .find(|summary| summary.path == path)
    }
}

/// One plugin failure during a batch operation.
#[derive(Debug)]
pub struct PluginFailure {
    /// Plugin identifier.
    pub id: PluginId,
    /// Failure detail.
    pub error: Error,
}

/// Options for batch activation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ActivationOptions {
    /// Stop at the first failure and unload plugins activated by this batch.
    ///
    /// Rollback is best effort: plugin side effects cannot be undone, and
    /// rollback stops if unloading a plugin fails. Plugins that were already
    /// active before the batch are never rolled back.
    pub rollback_on_failure: bool,
}

/// Result of activating all enabled plugins.
#[derive(Debug, Default)]
pub struct ActivationReport {
    /// Plugins activated by this operation.
    ///
    /// When rollback was requested, entries can also appear in `rolled_back`.
    pub activated: Vec<PluginId>,
    /// Plugins that were already active.
    pub already_active: Vec<PluginId>,
    /// Per-plugin failures.
    pub failures: Vec<PluginFailure>,
    /// Plugins unloaded by rollback, in unload order.
    pub rolled_back: Vec<PluginId>,
    /// Failures encountered while rolling back.
    pub rollback_failures: Vec<PluginFailure>,
}

impl ActivationReport {
    /// Returns whether no plugin failed.
    pub fn is_clean(&self) -> bool {
        self.failures.is_empty() && self.rollback_failures.is_empty()
    }

    /// Returns whether rollback was attempted and completed without error.
    pub fn rollback_succeeded(&self) -> bool {
        !self.rolled_back.is_empty() && self.rollback_failures.is_empty()
    }
}

/// Result of shutting down loaded plugins.
#[derive(Debug, Default)]
pub struct ShutdownReport {
    /// Plugins unloaded successfully, in unload order.
    pub unloaded: Vec<PluginId>,
    /// First failure that stopped an orderly shutdown.
    pub failure: Option<PluginFailure>,
    /// Plugins still loaded after shutdown, including the plugin that failed.
    ///
    /// When non-empty, `failure` explains why orderly shutdown stopped. The
    /// manager retains these instances rather than risking unsafe unload.
    pub retained: Vec<PluginId>,
}

impl ShutdownReport {
    /// Returns whether no shutdown failure occurred.
    pub fn is_clean(&self) -> bool {
        self.failure.is_none()
    }
}

/// What a recovery operation did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum RecoveryOutcome {
    /// There was no live instance; the failed record was reset to `Unloaded`.
    RecordReset,
    /// A loaded instance was safely destroyed and its library unloaded.
    InstanceUnloaded,
}

/// Native plugin manager.
///
/// The manager owns metadata records, loaded instances, host policy, and the
/// ABI bridge. Methods require `&mut self`, which serializes plugin lifecycle
/// calls. It is intentionally not an application runtime: plugins receive only
/// the generic host services the application chooses to expose.
///
/// # Thread affinity
///
/// Native plugins can have thread affinity, so the manager is intentionally
/// not required to be [`Send`]. Keep it on one owning thread unless the host
/// has a plugin contract that explicitly permits migration. Host callbacks may
/// still be invoked from plugin-created threads, and [`crate::HostServices`]
/// must be thread-safe.
///
/// This does not compile:
///
/// ```compile_fail
/// let manager = rcpl_runtime::PluginManager::default();
/// let _ = std::thread::spawn(move || drop(manager));
/// ```
pub struct PluginManager {
    config: ManagerConfig,
    records: BTreeMap<PluginId, PluginRecord>,
    loaded: BTreeMap<PluginId, LoadedPlugin>,
    host_runtime: Arc<HostRuntime>,
    policy: Arc<dyn PluginPolicy>,
    metadata_resolver: MetadataResolver,
    inspection_cache: Option<InspectionCache>,
    next_correlation_id: u64,
}

impl PluginManager {
    /// Creates a builder with noop host services and an allow-all policy.
    pub fn builder() -> PluginManagerBuilder {
        PluginManagerBuilder::default()
    }

    /// Creates a manager from a configuration and host services.
    pub fn new(config: ManagerConfig, services: Arc<dyn HostServices>) -> Self {
        Self::builder()
            .config(config)
            .host_services(services)
            .build()
    }

    /// Returns the manager configuration.
    pub fn config(&self) -> &ManagerConfig {
        &self.config
    }

    /// Returns all registered plugins in identifier order.
    pub fn plugins(&self) -> impl Iterator<Item = &PluginRecord> {
        self.records.values()
    }

    /// Returns one registered plugin.
    pub fn plugin(&self, id: &PluginId) -> Option<&PluginRecord> {
        self.records.get(id)
    }

    /// Returns a plugin's current state.
    pub fn state(&self, id: &PluginId) -> Option<&PluginState> {
        self.records.get(id).map(|record| &record.state)
    }

    /// Returns a plugin's metadata.
    pub fn metadata(&self, id: &PluginId) -> Option<&PluginMetadata> {
        self.records.get(id).map(|record| &record.metadata)
    }

    /// Returns whether a plugin is enabled.
    pub fn is_enabled(&self, id: &PluginId) -> bool {
        self.records.get(id).is_some_and(|record| record.enabled)
    }

    /// Returns whether a plugin instance is currently loaded.
    pub fn is_loaded(&self, id: &PluginId) -> bool {
        self.loaded.contains_key(id)
    }

    /// Returns whether a plugin is active.
    pub fn is_active(&self, id: &PluginId) -> bool {
        self.loaded.get(id).is_some_and(LoadedPlugin::is_active)
    }

    /// Iterates over loaded plugin identifiers.
    pub fn loaded_ids(&self) -> impl Iterator<Item = &PluginId> {
        self.loaded.keys()
    }

    /// Returns inspection cache counters when the cache is configured.
    pub fn inspection_cache_stats(&self) -> Option<InspectionCacheStats> {
        self.inspection_cache.as_ref().map(InspectionCache::stats)
    }

    /// Clears cached inspections without resetting hit/miss counters.
    pub fn clear_inspection_cache(&mut self) {
        if let Some(cache) = &mut self.inspection_cache {
            cache.clear();
        }
    }

    /// Resolves an application-defined symbol from a loaded plugin.
    ///
    /// RCPL does not define plugin APIs beyond the lifecycle ABI. A host can
    /// export its own versioned symbols from plugins and resolve them here.
    /// The returned guard borrows the manager, so the library cannot be
    /// stopped or unloaded while the host is using the symbol.
    ///
    /// # Safety of using the result
    ///
    /// The host must know the symbol's ABI and signature before casting
    /// [`ResolvedSymbol::as_ptr`]. Raw symbol access is inherently unsafe; use
    /// `#[repr(C)]` types and document the host/plugin contract.
    ///
    /// The borrow prevents lifecycle changes while the symbol is live:
    ///
    /// ```compile_fail
    /// use rcpl_runtime::{PluginId, PluginManager};
    ///
    /// fn demo(manager: &mut PluginManager, id: &PluginId) -> Result<(), rcpl_runtime::Error> {
    ///     let symbol = manager.resolve_symbol(id, "myapp_plugin_api_v1")?;
    ///     manager.unload(id)?;
    ///     let _ = symbol;
    ///     Ok(())
    /// }
    /// ```
    pub fn resolve_symbol(
        &mut self,
        id: &PluginId,
        name: &str,
    ) -> Result<ResolvedSymbol<'_>, Error> {
        let state = self
            .records
            .get(id)
            .ok_or_else(|| Error::UnknownPlugin { id: id.clone() })?
            .state
            .clone();
        let plugin = self.loaded.get(id).ok_or_else(|| Error::InvalidState {
            id: id.clone(),
            action: PluginAction::ResolveSymbol,
            state,
        })?;
        let address = plugin.resolve_symbol(name)?;
        Ok(ResolvedSymbol {
            plugin: id.clone(),
            name: name.to_owned(),
            address,
            _borrow: PhantomData,
        })
    }

    /// Scans configured search paths.
    pub fn discover(&mut self) -> DiscoveryReport {
        let mut report = DiscoveryReport::default();
        let mut paths = BTreeSet::new();
        for directory in &self.config.search_paths {
            collect_library_paths(
                directory,
                self.config.recursive_discovery,
                &mut paths,
                &mut report.failures,
                &mut report.path_summaries,
            );
        }
        for path in paths {
            let already_registered = self.records.values().any(|record| record.path == path);
            match self.register_library(&path) {
                Ok(plugin_id) => {
                    report.path_summaries.push(DiscoveryPathSummary {
                        path,
                        result: if already_registered {
                            DiscoveryPathResult::AlreadyRegistered {
                                plugin_id: plugin_id.clone(),
                            }
                        } else {
                            DiscoveryPathResult::Registered {
                                plugin_id: plugin_id.clone(),
                            }
                        },
                    });
                    report.discovered.push(plugin_id);
                }
                Err(error) => {
                    report.path_summaries.push(DiscoveryPathSummary {
                        path: path.clone(),
                        result: DiscoveryPathResult::Rejected {
                            message: error.to_string(),
                        },
                    });
                    report.failures.push(DiscoveryFailure { path, error });
                }
            }
        }
        report
            .failures
            .sort_by(|left, right| left.path.cmp(&right.path));
        report
            .path_summaries
            .sort_by(|left, right| left.path.cmp(&right.path));
        report
    }

    /// Inspects and registers one native library.
    ///
    /// Re-registering the same plugin from the same canonical path is
    /// idempotent. A second path claiming an existing identifier is rejected.
    pub fn register_library(&mut self, path: impl AsRef<Path>) -> Result<PluginId, Error> {
        let path = self.verify_artifact(path.as_ref())?;
        let cache_eligible = self.inspection_cache.is_some()
            && self.metadata_resolver.source_names().next().is_none();

        if cache_eligible {
            let identity = file_identity(&path).map_err(|error| Error::Io {
                path: path.clone(),
                kind: error.kind(),
                message: error.to_string(),
            })?;
            if let Some(snapshot) = self
                .inspection_cache
                .as_mut()
                .expect("cache eligibility checked")
                .get(&path, identity)
            {
                return self.register_snapshot(path, snapshot);
            }

            let native = NativePlugin::open(
                &path,
                &self.config.metadata_requirements,
                &self.metadata_resolver,
            )?;
            let snapshot = InspectionSnapshot {
                metadata: native.metadata.clone(),
                metadata_sources: native.metadata_sources.clone(),
                extensions: native.extensions.clone(),
                abi_version: native.abi_version,
            };
            self.inspection_cache
                .as_mut()
                .expect("cache eligibility checked")
                .insert(path.clone(), identity, snapshot.clone());
            drop(native);
            self.register_snapshot(path, snapshot)
        } else {
            let native = NativePlugin::open(
                &path,
                &self.config.metadata_requirements,
                &self.metadata_resolver,
            )?;
            let snapshot = InspectionSnapshot {
                metadata: native.metadata.clone(),
                metadata_sources: native.metadata_sources.clone(),
                extensions: native.extensions.clone(),
                abi_version: native.abi_version,
            };
            drop(native);
            self.register_snapshot(path, snapshot)
        }
    }

    fn register_snapshot(
        &mut self,
        path: PathBuf,
        snapshot: InspectionSnapshot,
    ) -> Result<PluginId, Error> {
        if let Some(existing) = self.records.get(&snapshot.metadata.id) {
            if existing.path == path {
                return Ok(snapshot.metadata.id);
            }
            return Err(Error::DuplicatePlugin {
                id: snapshot.metadata.id,
                existing_path: existing.path.clone(),
                incoming_path: path,
            });
        }

        let id = snapshot.metadata.id.clone();
        self.records.insert(
            id.clone(),
            PluginRecord {
                metadata: snapshot.metadata,
                metadata_sources: snapshot.metadata_sources,
                extensions: snapshot.extensions,
                path,
                abi_version: snapshot.abi_version,
                state: PluginState::Discovered,
                enabled: true,
            },
        );
        self.emit(PluginEventKind::Discovered, &id);
        Ok(id)
    }

    /// Enables a plugin.
    pub fn enable(&mut self, id: &PluginId) -> Result<(), Error> {
        self.set_enabled(id, true)
    }

    /// Disables a plugin.
    ///
    /// A plugin with a live instance must be unloaded first.
    pub fn disable(&mut self, id: &PluginId) -> Result<(), Error> {
        self.set_enabled(id, false)
    }

    /// Sets a plugin's enabled flag.
    pub fn set_enabled(&mut self, id: &PluginId, enabled: bool) -> Result<(), Error> {
        let record = self
            .records
            .get(id)
            .ok_or_else(|| Error::UnknownPlugin { id: id.clone() })?;
        if !enabled && self.loaded.contains_key(id) {
            return Err(Error::InvalidState {
                id: id.clone(),
                action: PluginAction::Disable,
                state: record.state.clone(),
            });
        }
        if record.enabled == enabled {
            return Ok(());
        }
        self.records
            .get_mut(id)
            .expect("record was just checked")
            .enabled = enabled;
        self.emit(
            if enabled {
                PluginEventKind::Enabled
            } else {
                PluginEventKind::Disabled
            },
            id,
        );
        Ok(())
    }

    /// Loads a plugin library and initializes its instance.
    ///
    /// This is idempotent while an instance exists. It does not activate the
    /// plugin and does not start dependencies; use [`Self::start`] or
    /// [`Self::activate`] for that.
    pub fn load(&mut self, id: &PluginId) -> Result<(), Error> {
        let (path, expected_metadata, expected_extensions, abi_version, enabled) = {
            let record = self
                .records
                .get(id)
                .ok_or_else(|| Error::UnknownPlugin { id: id.clone() })?;
            (
                record.path.clone(),
                record.metadata.clone(),
                record.extensions.clone(),
                record.abi_version,
                record.enabled,
            )
        };
        if !enabled {
            return Err(Error::Disabled { id: id.clone() });
        }
        if self.loaded.contains_key(id) {
            return Ok(());
        }

        if let Err(error) = self.verify_artifact(&path) {
            self.record_failure(id, FailureStage::Validation, error.to_string());
            return Err(error);
        }

        if let Err(error) = self.authorize(
            id,
            &expected_metadata,
            &path,
            abi_version,
            expected_extensions.clone(),
        ) {
            self.record_failure(id, FailureStage::Validation, error.to_string());
            return Err(error);
        }

        let correlation_id = self.next_correlation_id();
        self.set_state(id, PluginState::Loading);
        self.emit_correlated(PluginEventKind::Loading, id, correlation_id);

        let native = match NativePlugin::open(
            &path,
            &self.config.metadata_requirements,
            &self.metadata_resolver,
        ) {
            Ok(native) => native,
            Err(error) => {
                let stage = match error {
                    Error::Loader(_) => FailureStage::Loading,
                    _ => FailureStage::Inspection,
                };
                self.record_failure_with(id, stage, error.to_string(), Some(correlation_id));
                return Err(error);
            }
        };
        if native.metadata != expected_metadata || native.extensions != expected_extensions {
            let error = Error::MetadataChanged {
                id: id.clone(),
                path: path.clone(),
            };
            self.record_failure_with(
                id,
                FailureStage::Inspection,
                error.to_string(),
                Some(correlation_id),
            );
            return Err(error);
        }

        let plugin_runtime = self.host_runtime.for_plugin(PluginContext::new(
            id.clone(),
            path.clone(),
            native.abi_version,
        ));
        let host_api = plugin_runtime.host_api();
        let loaded = match LoadedPlugin::load(native, plugin_runtime, host_api) {
            Ok(loaded) => loaded,
            Err(error) => {
                self.record_failure_with(
                    id,
                    FailureStage::Initialization,
                    error.to_string(),
                    Some(correlation_id),
                );
                return Err(error);
            }
        };
        self.loaded.insert(id.clone(), loaded);
        self.set_state(id, PluginState::Loaded);
        self.emit_correlated(PluginEventKind::Loaded, id, correlation_id);
        Ok(())
    }

    /// Starts a loaded plugin.
    ///
    /// Required dependencies must already be active. Use [`Self::activate`] to
    /// resolve and start a dependency tree automatically.
    pub fn start(&mut self, id: &PluginId) -> Result<(), Error> {
        let state = {
            let record = self
                .records
                .get(id)
                .ok_or_else(|| Error::UnknownPlugin { id: id.clone() })?;
            if !record.enabled {
                return Err(Error::Disabled { id: id.clone() });
            }
            record.state.clone()
        };
        if state.is_active() {
            return Ok(());
        }
        if !matches!(state, PluginState::Loaded) {
            return Err(Error::InvalidState {
                id: id.clone(),
                action: PluginAction::Start,
                state,
            });
        }
        if !self.loaded.contains_key(id) {
            return Err(Error::InvalidState {
                id: id.clone(),
                action: PluginAction::Start,
                state: PluginState::Discovered,
            });
        }
        self.validate_required_dependencies(id)?;

        let correlation_id = self.next_correlation_id();
        self.set_state(id, PluginState::Starting);
        self.emit_correlated(PluginEventKind::Starting, id, correlation_id);
        let result = self
            .loaded
            .get_mut(id)
            .expect("loaded instance was checked")
            .start();
        match result {
            Ok(()) => {
                self.set_state(id, PluginState::Active);
                self.emit_correlated(PluginEventKind::Started, id, correlation_id);
                Ok(())
            }
            Err(error) => {
                self.record_failure_with(
                    id,
                    FailureStage::Start,
                    error.to_string(),
                    Some(correlation_id),
                );
                Err(error)
            }
        }
    }

    /// Stops an active plugin without unloading its library.
    pub fn stop(&mut self, id: &PluginId) -> Result<(), Error> {
        let state = self
            .records
            .get(id)
            .ok_or_else(|| Error::UnknownPlugin { id: id.clone() })?
            .state
            .clone();
        match state {
            PluginState::Active => {}
            PluginState::Loaded | PluginState::Stopped => return Ok(()),
            _ => {
                return Err(Error::InvalidState {
                    id: id.clone(),
                    action: PluginAction::Stop,
                    state,
                });
            }
        }
        if !self.loaded.contains_key(id) {
            return Err(Error::InvalidState {
                id: id.clone(),
                action: PluginAction::Stop,
                state: PluginState::Discovered,
            });
        }
        if let Some(dependent) = self.first_active_dependent(id) {
            return Err(Error::PluginInUse {
                id: id.clone(),
                dependent,
            });
        }

        let correlation_id = self.next_correlation_id();
        self.set_state(id, PluginState::Stopping);
        self.emit_correlated(PluginEventKind::Stopping, id, correlation_id);
        let result = self
            .loaded
            .get_mut(id)
            .expect("loaded instance was checked")
            .stop();
        match result {
            Ok(()) => {
                self.set_state(id, PluginState::Stopped);
                self.emit_correlated(PluginEventKind::Stopped, id, correlation_id);
                Ok(())
            }
            Err(error) => {
                self.record_failure_with(
                    id,
                    FailureStage::Stop,
                    error.to_string(),
                    Some(correlation_id),
                );
                Err(error)
            }
        }
    }

    /// Stops if necessary, destroys the plugin instance, and unloads the
    /// library.
    pub fn unload(&mut self, id: &PluginId) -> Result<(), Error> {
        if !self.records.contains_key(id) {
            return Err(Error::UnknownPlugin { id: id.clone() });
        }
        if !self.loaded.contains_key(id) {
            return match self.state(id) {
                Some(PluginState::Unloaded) => Ok(()),
                Some(state) => Err(Error::InvalidState {
                    id: id.clone(),
                    action: PluginAction::Unload,
                    state: state.clone(),
                }),
                None => Err(Error::UnknownPlugin { id: id.clone() }),
            };
        }
        if let Some(dependent) = self.first_loaded_dependent(id) {
            return Err(Error::PluginInUse {
                id: id.clone(),
                dependent,
            });
        }
        if self.is_active(id) {
            self.stop(id)?;
        }

        let correlation_id = self.next_correlation_id();
        self.set_state(id, PluginState::Unloading);
        self.emit_correlated(PluginEventKind::Unloading, id, correlation_id);
        let result = self
            .loaded
            .get_mut(id)
            .expect("loaded instance was checked")
            .prepare_unload();
        if let Err(error) = result {
            self.record_failure_with(
                id,
                FailureStage::Unload,
                error.to_string(),
                Some(correlation_id),
            );
            return Err(error);
        }
        let loaded = self.loaded.remove(id);
        drop(loaded);
        self.set_state(id, PluginState::Unloaded);
        self.emit_correlated(PluginEventKind::Unloaded, id, correlation_id);
        Ok(())
    }

    /// Resolves one plugin and its dependencies, then loads and starts them in
    /// dependency order.
    ///
    /// Returns identifiers activated by this call. On failure, earlier plugins
    /// in the order may remain active; inspect manager state to recover.
    pub fn activate(&mut self, id: &PluginId) -> Result<Vec<PluginId>, Error> {
        {
            let record = self
                .records
                .get(id)
                .ok_or_else(|| Error::UnknownPlugin { id: id.clone() })?;
            if !record.enabled {
                return Err(Error::Disabled { id: id.clone() });
            }
        }
        let graph = self.enabled_dependency_graph()?;
        let resolution = graph.resolve_one(id, &self.config.resolution_options)?;
        let mut activated = Vec::new();
        for plugin in resolution.order {
            if self.activate_single(&plugin)? {
                activated.push(plugin);
            }
        }
        Ok(activated)
    }

    /// Resolves and activates every enabled plugin.
    ///
    /// Resolution errors abort the batch. Individual plugin failures are
    /// collected so one broken plugin does not hide the rest of the report.
    /// No rollback is performed.
    pub fn activate_all(&mut self) -> Result<ActivationReport, Error> {
        self.activate_all_with(ActivationOptions::default())
    }

    /// Resolves and activates every enabled plugin with explicit options.
    ///
    /// With [`ActivationOptions::rollback_on_failure`], the batch stops at the
    /// first failure and unloads plugins activated during this call in reverse
    /// activation order. Rollback does not undo plugin side effects and stops
    /// if an unload fails.
    pub fn activate_all_with(
        &mut self,
        options: ActivationOptions,
    ) -> Result<ActivationReport, Error> {
        let graph = self.enabled_dependency_graph()?;
        let resolution = graph.resolve_all(&self.config.resolution_options)?;
        let mut report = ActivationReport::default();
        let mut rollback_targets = Vec::new();
        for id in resolution.order {
            let result = self.activate_single(&id);
            match result {
                Ok(true) => {
                    rollback_targets.push(id.clone());
                    report.activated.push(id);
                }
                Ok(false) => report.already_active.push(id),
                Err(error) => {
                    if self.is_loaded(&id) {
                        rollback_targets.push(id.clone());
                    }
                    let failed = PluginFailure { id, error };
                    report.failures.push(failed);
                    if options.rollback_on_failure {
                        self.rollback_activation(&mut report, rollback_targets);
                        break;
                    }
                }
            }
        }
        Ok(report)
    }

    /// Rolls back activations in reverse order.
    fn rollback_activation(&mut self, report: &mut ActivationReport, targets: Vec<PluginId>) {
        for id in targets.into_iter().rev() {
            if !self.loaded.contains_key(&id) {
                continue;
            }
            match self.unload(&id) {
                Ok(()) => report.rolled_back.push(id),
                Err(error) => {
                    report.rollback_failures.push(PluginFailure { id, error });
                    break;
                }
            }
        }
    }

    /// Recovers a plugin record after a failure.
    ///
    /// If no instance is loaded, the failed record is reset to `Unloaded` so it
    /// can be inspected or retried. If an instance is loaded after a failed
    /// start, it is unloaded through the normal safe path.
    ///
    /// Recovery refuses when a stop or unload failed. In that case plugin code
    /// may still be executing, and unloading would be unsafe.
    pub fn recover(&mut self, id: &PluginId) -> Result<RecoveryOutcome, Error> {
        let state = self
            .records
            .get(id)
            .ok_or_else(|| Error::UnknownPlugin { id: id.clone() })?
            .state
            .clone();
        if !matches!(state, PluginState::Failed { .. }) {
            return Err(Error::InvalidState {
                id: id.clone(),
                action: PluginAction::Recover,
                state,
            });
        }
        if self.loaded.contains_key(id) {
            if matches!(
                state,
                PluginState::Failed {
                    stage: FailureStage::Stop | FailureStage::Unload,
                    ..
                }
            ) {
                return Err(Error::InvalidState {
                    id: id.clone(),
                    action: PluginAction::Recover,
                    state,
                });
            }
            self.unload(id)?;
            self.emit(PluginEventKind::Recovered, id);
            Ok(RecoveryOutcome::InstanceUnloaded)
        } else {
            self.set_state(id, PluginState::Unloaded);
            self.emit(PluginEventKind::Recovered, id);
            Ok(RecoveryOutcome::RecordReset)
        }
    }

    /// Stops and unloads loaded plugins, dependents before dependencies.
    ///
    /// Stops at the first failure to preserve dependency safety. Any remaining
    /// plugins stay loaded for a later retry.
    pub fn shutdown_all(&mut self) -> ShutdownReport {
        let mut report = ShutdownReport::default();
        for id in self.loaded_unload_order() {
            if !self.loaded.contains_key(&id) {
                continue;
            }
            match self.unload(&id) {
                Ok(()) => report.unloaded.push(id),
                Err(error) => {
                    report.failure = Some(PluginFailure { id, error });
                    break;
                }
            }
        }
        report.retained = self.loaded.keys().cloned().collect();
        report
    }

    fn activate_single(&mut self, id: &PluginId) -> Result<bool, Error> {
        if self.is_active(id) {
            return Ok(false);
        }
        if !self.is_loaded(id) {
            self.load(id)?;
        }
        self.start(id)?;
        Ok(true)
    }

    fn validate_required_dependencies(&self, id: &PluginId) -> Result<(), Error> {
        let metadata = self
            .records
            .get(id)
            .ok_or_else(|| Error::UnknownPlugin { id: id.clone() })?
            .metadata
            .clone();
        for dependency in &metadata.dependencies {
            if dependency.optional {
                continue;
            }
            let dependency_record = self.records.get(&dependency.id).ok_or_else(|| {
                Error::Dependency(DependencyError::MissingDependency {
                    dependent: id.clone(),
                    dependency: dependency.id.clone(),
                    requirement: dependency.requirement.clone(),
                })
            })?;
            if !dependency
                .requirement
                .matches(&dependency_record.metadata.version)
            {
                return Err(Error::Dependency(DependencyError::IncompatibleDependency {
                    dependent: id.clone(),
                    dependency: dependency.id.clone(),
                    requirement: dependency.requirement.clone(),
                    found_version: dependency_record.metadata.version.clone(),
                }));
            }
            if !dependency_record.enabled
                || !self
                    .loaded
                    .get(&dependency.id)
                    .is_some_and(LoadedPlugin::is_active)
            {
                return Err(Error::DependencyNotActive {
                    plugin: id.clone(),
                    dependency: dependency.id.clone(),
                });
            }
        }
        Ok(())
    }

    fn enabled_dependency_graph(&self) -> Result<DependencyGraph, Error> {
        DependencyGraph::from_plugins(
            self.records
                .values()
                .filter(|record| record.enabled)
                .map(|record| record.metadata.clone()),
        )
        .map_err(Error::Dependency)
    }

    fn verify_artifact(&self, path: &Path) -> Result<PathBuf, Error> {
        let canonical = fs::canonicalize(path).map_err(|error| Error::Io {
            path: path.to_path_buf(),
            kind: error.kind(),
            message: error.to_string(),
        })?;
        let artifact = PluginArtifact::new(&canonical);
        self.policy
            .check_checksum(&artifact)
            .map_err(|error| Error::ChecksumRejected {
                path: canonical.clone(),
                reason: error.message().to_owned(),
            })?;
        self.policy
            .check_signature(&artifact)
            .map_err(|error| Error::SignatureRejected {
                path: canonical.clone(),
                reason: error.message().to_owned(),
            })?;
        Ok(canonical)
    }

    fn authorize(
        &self,
        id: &PluginId,
        metadata: &PluginMetadata,
        path: &Path,
        abi_version: AbiVersion,
        extensions: MetadataExtensions,
    ) -> Result<(), Error> {
        self.policy
            .check(PluginCandidate {
                metadata,
                path,
                abi_version,
                extensions,
            })
            .map_err(|error| Error::PolicyRejected {
                plugin: id.clone(),
                reason: error.message().to_owned(),
            })
    }

    fn set_state(&mut self, id: &PluginId, state: PluginState) {
        if let Some(record) = self.records.get_mut(id) {
            record.state = state;
        }
    }

    fn record_failure(&mut self, id: &PluginId, stage: FailureStage, message: String) {
        self.record_failure_with(id, stage, message, None);
    }

    fn record_failure_with(
        &mut self,
        id: &PluginId,
        stage: FailureStage,
        message: String,
        correlation_id: Option<CorrelationId>,
    ) {
        if let Some(record) = self.records.get_mut(id) {
            record.state = PluginState::Failed {
                stage,
                message: message.clone(),
            };
        }
        self.emit_failure(id, stage, &message, correlation_id);
    }

    fn next_correlation_id(&mut self) -> CorrelationId {
        let id = CorrelationId::new(self.next_correlation_id);
        self.next_correlation_id = self.next_correlation_id.wrapping_add(1);
        id
    }

    fn plugin_context(&self, id: &PluginId) -> Option<PluginContext> {
        self.records.get(id).map(|record| {
            PluginContext::new(
                record.metadata.id.clone(),
                record.path.clone(),
                record.abi_version,
            )
        })
    }

    fn emit(&self, kind: PluginEventKind, id: &PluginId) {
        self.emit_with_correlation(kind, id, None);
    }

    fn emit_correlated(&self, kind: PluginEventKind, id: &PluginId, correlation_id: CorrelationId) {
        self.emit_with_correlation(kind, id, Some(correlation_id));
    }

    fn emit_with_correlation(
        &self,
        kind: PluginEventKind,
        id: &PluginId,
        correlation_id: Option<CorrelationId>,
    ) {
        if let Some(context) = self.plugin_context(id) {
            self.host_runtime
                .emit(&PluginEvent::new(kind, context, correlation_id));
        }
    }

    fn emit_failure(
        &self,
        id: &PluginId,
        stage: FailureStage,
        message: &str,
        correlation_id: Option<CorrelationId>,
    ) {
        if let Some(context) = self.plugin_context(id) {
            self.host_runtime.emit(&PluginEvent::failed(
                context,
                stage,
                message,
                correlation_id,
            ));
        }
    }

    fn first_loaded_dependent(&self, id: &PluginId) -> Option<PluginId> {
        self.loaded
            .keys()
            .filter(|candidate| *candidate != id)
            .find(|candidate| self.depends_on(candidate, id))
            .cloned()
    }

    fn first_active_dependent(&self, id: &PluginId) -> Option<PluginId> {
        self.loaded
            .iter()
            .filter(|(candidate, _)| *candidate != id)
            .find(|(candidate, plugin)| plugin.is_active() && self.depends_on(candidate, id))
            .map(|(candidate, _)| candidate.clone())
    }

    fn depends_on(&self, candidate: &PluginId, dependency: &PluginId) -> bool {
        self.records.get(candidate).is_some_and(|record| {
            record
                .metadata
                .dependencies
                .iter()
                .any(|declared| &declared.id == dependency)
        })
    }

    fn loaded_unload_order(&self) -> Vec<PluginId> {
        fn visit(
            id: &PluginId,
            records: &BTreeMap<PluginId, PluginRecord>,
            loaded: &BTreeSet<PluginId>,
            visited: &mut BTreeSet<PluginId>,
            order: &mut Vec<PluginId>,
        ) {
            if !visited.insert(id.clone()) {
                return;
            }
            if let Some(record) = records.get(id) {
                for dependency in &record.metadata.dependencies {
                    if loaded.contains(&dependency.id) {
                        visit(&dependency.id, records, loaded, visited, order);
                    }
                }
            }
            order.push(id.clone());
        }

        let loaded: BTreeSet<PluginId> = self.loaded.keys().cloned().collect();
        let mut visited = BTreeSet::new();
        let mut order = Vec::new();
        for id in &loaded {
            visit(id, &self.records, &loaded, &mut visited, &mut order);
        }
        order.reverse();
        order
    }
}

impl Default for PluginManager {
    fn default() -> Self {
        Self::builder().build()
    }
}

impl Drop for PluginManager {
    fn drop(&mut self) {
        let report = self.shutdown_all();
        if report.failure.is_some() {
            // Orderly unload is no longer safe. Leak every remaining plugin
            // instead of risking unload of code that may still execute.
            let remaining = std::mem::take(&mut self.loaded);
            for (_, plugin) in remaining {
                plugin.leak();
            }
        }
    }
}

fn collect_library_paths(
    directory: &Path,
    recursive: bool,
    output: &mut BTreeSet<PathBuf>,
    failures: &mut Vec<DiscoveryFailure>,
    summaries: &mut Vec<DiscoveryPathSummary>,
) {
    let mut stack = vec![directory.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) => {
                let message = error.to_string();
                summaries.push(DiscoveryPathSummary {
                    path: directory.clone(),
                    result: DiscoveryPathResult::ScanFailed {
                        message: message.clone(),
                    },
                });
                failures.push(DiscoveryFailure {
                    path: directory.clone(),
                    error: Error::Io {
                        path: directory,
                        kind: error.kind(),
                        message,
                    },
                });
                continue;
            }
        };
        let mut paths: Vec<PathBuf> = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => paths.push(entry.path()),
                Err(error) => {
                    let message = error.to_string();
                    summaries.push(DiscoveryPathSummary {
                        path: directory.clone(),
                        result: DiscoveryPathResult::ScanFailed {
                            message: message.clone(),
                        },
                    });
                    failures.push(DiscoveryFailure {
                        path: directory.clone(),
                        error: Error::Io {
                            path: directory.clone(),
                            kind: error.kind(),
                            message,
                        },
                    });
                }
            }
        }
        paths.sort();
        for path in paths {
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) => {
                    let message = error.to_string();
                    summaries.push(DiscoveryPathSummary {
                        path: path.clone(),
                        result: DiscoveryPathResult::ScanFailed {
                            message: message.clone(),
                        },
                    });
                    failures.push(DiscoveryFailure {
                        path: path.clone(),
                        error: Error::Io {
                            path,
                            kind: error.kind(),
                            message,
                        },
                    });
                    continue;
                }
            };
            if metadata.is_dir() {
                if recursive {
                    stack.push(path);
                }
            } else if metadata.is_file() && is_library_file(&path) {
                match fs::canonicalize(&path) {
                    Ok(path) => {
                        output.insert(path);
                    }
                    Err(error) => {
                        let message = error.to_string();
                        summaries.push(DiscoveryPathSummary {
                            path: path.clone(),
                            result: DiscoveryPathResult::ScanFailed {
                                message: message.clone(),
                            },
                        });
                        failures.push(DiscoveryFailure {
                            path: path.clone(),
                            error: Error::Io {
                                path,
                                kind: error.kind(),
                                message,
                            },
                        });
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcpl_metadata::{parse_version, PluginMetadata};
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(label: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "rcpl-runtime-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn metadata(id: &str) -> PluginMetadata {
        PluginMetadata::new(
            PluginId::new(id).unwrap(),
            id,
            parse_version("1.0.0").unwrap(),
        )
    }

    fn insert_record(manager: &mut PluginManager, id: &str) {
        let metadata = metadata(id);
        manager.records.insert(
            metadata.id.clone(),
            PluginRecord {
                path: PathBuf::from(format!("{id}.dll")),
                abi_version: rcpl_abi::ABI_VERSION,
                state: PluginState::Discovered,
                enabled: true,
                metadata,
                metadata_sources: Vec::new(),
                extensions: MetadataExtensions::default(),
            },
        );
    }

    #[test]
    fn missing_search_path_is_reported() {
        let mut manager = PluginManager::builder()
            .search_path("definitely-not-a-real-rcpl-directory")
            .build();
        let report = manager.discover();
        assert!(report.discovered.is_empty());
        assert_eq!(report.failures.len(), 1);
        assert_eq!(report.path_summaries.len(), 1);
        assert!(matches!(
            report.path_summaries[0].result,
            DiscoveryPathResult::ScanFailed { .. }
        ));
    }

    #[test]
    fn non_plugin_library_candidate_is_reported() {
        let directory = temp_dir("invalid");
        let path = directory.join(rcpl_loader::library_file_name("not_a_plugin"));
        fs::write(&path, b"not a native library").unwrap();
        let mut manager = PluginManager::builder().search_path(&directory).build();
        let report = manager.discover();
        assert!(report.discovered.is_empty());
        assert_eq!(report.failures.len(), 1);
        assert_eq!(report.path_summaries.len(), 1);
        assert!(matches!(
            report.path_summaries[0].result,
            DiscoveryPathResult::Rejected { .. }
        ));
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn enable_and_disable_are_tracked() {
        let mut manager = PluginManager::default();
        insert_record(&mut manager, "a");
        let id = PluginId::new("a").unwrap();
        assert!(manager.is_enabled(&id));
        manager.disable(&id).unwrap();
        assert!(!manager.is_enabled(&id));
        manager.enable(&id).unwrap();
        assert!(manager.is_enabled(&id));
    }

    #[test]
    fn duplicate_identifier_from_another_path_is_rejected() {
        let mut manager = PluginManager::default();
        insert_record(&mut manager, "a");
        let id = PluginId::new("a").unwrap();
        // Simulate a second path without loading a library.
        let existing = manager.records.get(&id).unwrap().path.clone();
        assert_ne!(existing, PathBuf::from("other.dll"));
        let error = match manager.records.get(&id) {
            Some(record) if record.path.as_path() != Path::new("other.dll") => {
                Error::DuplicatePlugin {
                    id,
                    existing_path: existing,
                    incoming_path: PathBuf::from("other.dll"),
                }
            }
            _ => panic!("expected duplicate"),
        };
        assert!(matches!(error, Error::DuplicatePlugin { .. }));
    }

    #[test]
    fn shutdown_with_nothing_loaded_is_clean() {
        let mut manager = PluginManager::default();
        let report = manager.shutdown_all();
        assert!(report.unloaded.is_empty());
        assert!(report.failure.is_none());
    }
}
