//! Plugin identity, metadata, and host-configurable metadata validation.
//!
//! This crate is deliberately independent of the dynamic loader and the
//! runtime. A host can use these types to describe plugins from an ABI
//! descriptor, a sidecar manifest, a package database, or any other source.
//!
//! ```
//! use rcpl_metadata::{
//!     parse_version, DependencySpec, MetadataRequirements, PluginId, PluginMetadata,
//! };
//!
//! let mut metadata = PluginMetadata::new(
//!     PluginId::new("com.example.demo")?,
//!     "Demo plugin",
//!     parse_version("1.2.3")?,
//! );
//! metadata.add_capability("demo.echo");
//! metadata.add_dependency(DependencySpec::parse("com.example.base", "^0.1", false)?);
//!
//! let requirements = MetadataRequirements::default();
//! requirements.validate(&metadata)?;
//! # Ok::<(), rcpl_metadata::MetadataError>(())
//! ```

#![warn(missing_docs)]

#[cfg(any(feature = "manifest-toml", feature = "manifest-json"))]
mod manifest;

#[cfg(any(feature = "manifest-toml", feature = "manifest-json"))]
pub use manifest::{ManifestDependency, ManifestMetadataSource, PluginManifest};

use semver::{Version, VersionReq};
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;

/// Maximum length of a plugin identifier.
pub const MAX_PLUGIN_ID_LEN: usize = 128;

/// Stable identifier of a plugin, independent of any host application.
///
/// Identifiers are 1-128 ASCII bytes from `A-Z`, `a-z`, `0-9`, `.`, `_`, and
/// `-`. They are case-sensitive.
#[derive(Clone, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PluginId(String);

impl PluginId {
    /// Creates a validated plugin identifier.
    pub fn new(value: impl Into<String>) -> Result<Self, MetadataError> {
        let value = value.into();
        if value.is_empty() {
            return Err(MetadataError::InvalidPluginId {
                value,
                reason: "must not be empty".into(),
            });
        }
        if value.len() > MAX_PLUGIN_ID_LEN {
            return Err(MetadataError::InvalidPluginId {
                value,
                reason: format!("must be at most {MAX_PLUGIN_ID_LEN} bytes"),
            });
        }
        if let Some(character) = value.chars().find(
            |character| !matches!(character, 'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '_' | '-'),
        ) {
            return Err(MetadataError::InvalidPluginId {
                value,
                reason: format!("contains unsupported character {character:?}"),
            });
        }
        Ok(Self(value))
    }

    /// Returns the identifier as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PluginId({:?})", self.0)
    }
}

impl FromStr for PluginId {
    type Err = MetadataError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

/// A declared dependency on another plugin.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencySpec {
    /// Identifier of the dependency.
    pub id: PluginId,
    /// Accepted semantic-version range.
    pub requirement: VersionReq,
    /// Whether the dependent plugin can operate without it.
    pub optional: bool,
}

impl DependencySpec {
    /// Creates a dependency with a parsed requirement.
    pub fn new(id: PluginId, requirement: VersionReq, optional: bool) -> Self {
        Self {
            id,
            requirement,
            optional,
        }
    }

    /// Parses a dependency declaration.
    pub fn parse(id: &str, requirement: &str, optional: bool) -> Result<Self, MetadataError> {
        Ok(Self {
            id: PluginId::new(id)?,
            requirement: parse_version_requirement(requirement)?,
            optional,
        })
    }
}

/// Fully owned metadata for one plugin.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginMetadata {
    /// Stable identifier.
    pub id: PluginId,
    /// Human-readable name.
    pub name: String,
    /// Plugin version.
    pub version: Version,
    /// Optional description.
    pub description: String,
    /// Author names.
    pub authors: Vec<String>,
    /// Optional license expression.
    pub license: Option<String>,
    /// Optional project URL.
    pub homepage: Option<String>,
    /// Host-defined capability names.
    pub capabilities: BTreeSet<String>,
    /// Declared dependencies.
    pub dependencies: Vec<DependencySpec>,
}

impl PluginMetadata {
    /// Creates metadata with required fields and empty optional data.
    pub fn new(id: PluginId, name: impl Into<String>, version: Version) -> Self {
        Self {
            id,
            name: name.into(),
            version,
            description: String::new(),
            authors: Vec::new(),
            license: None,
            homepage: None,
            capabilities: BTreeSet::new(),
            dependencies: Vec::new(),
        }
    }

    /// Adds a capability if not already present.
    pub fn add_capability(&mut self, capability: impl Into<String>) {
        self.capabilities.insert(capability.into());
    }

    /// Adds a dependency declaration.
    pub fn add_dependency(&mut self, dependency: DependencySpec) {
        self.dependencies.push(dependency);
    }

    /// Returns whether the plugin declares a capability.
    pub fn has_capability(&self, capability: &str) -> bool {
        self.capabilities.contains(capability)
    }
}

/// Parses a semantic version.
pub fn parse_version(value: &str) -> Result<Version, MetadataError> {
    Version::parse(value).map_err(|error| MetadataError::InvalidVersion {
        value: value.to_owned(),
        message: error.to_string(),
    })
}

/// Parses a semantic-version requirement.
pub fn parse_version_requirement(value: &str) -> Result<VersionReq, MetadataError> {
    VersionReq::parse(value).map_err(|error| MetadataError::InvalidVersionRequirement {
        value: value.to_owned(),
        message: error.to_string(),
    })
}

/// Host-configurable metadata requirements.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MetadataRequirements {
    /// Require a non-empty description.
    pub require_description: bool,
    /// Require a license expression.
    pub require_license: bool,
    /// Require at least one author.
    pub require_authors: bool,
    /// Maximum plugin name length.
    pub max_name_len: usize,
    /// Maximum description length.
    pub max_description_len: usize,
    /// Maximum number of authors.
    pub max_authors: usize,
    /// Maximum number of capabilities.
    pub max_capabilities: usize,
    /// Maximum number of dependencies.
    pub max_dependencies: usize,
    /// If set, only these capability names are accepted.
    pub allowed_capabilities: Option<BTreeSet<String>>,
}

impl Default for MetadataRequirements {
    fn default() -> Self {
        Self {
            require_description: false,
            require_license: false,
            require_authors: false,
            max_name_len: 128,
            max_description_len: 16 * 1024,
            max_authors: 64,
            max_capabilities: 128,
            max_dependencies: 256,
            allowed_capabilities: None,
        }
    }
}

impl MetadataRequirements {
    /// Validates metadata against these requirements.
    pub fn validate(&self, metadata: &PluginMetadata) -> Result<(), MetadataError> {
        if metadata.name.trim().is_empty() {
            return Err(MetadataError::EmptyName);
        }
        if metadata.name.len() > self.max_name_len {
            return Err(MetadataError::NameTooLong {
                len: metadata.name.len(),
                max: self.max_name_len,
            });
        }
        if self.require_description && metadata.description.trim().is_empty() {
            return Err(MetadataError::MissingDescription);
        }
        if metadata.description.len() > self.max_description_len {
            return Err(MetadataError::DescriptionTooLong {
                len: metadata.description.len(),
                max: self.max_description_len,
            });
        }
        if self.require_license && metadata.license.as_deref().unwrap_or("").trim().is_empty() {
            return Err(MetadataError::MissingLicense);
        }
        if self.require_authors && metadata.authors.is_empty() {
            return Err(MetadataError::MissingAuthors);
        }
        if metadata.authors.len() > self.max_authors {
            return Err(MetadataError::TooManyAuthors {
                count: metadata.authors.len(),
                max: self.max_authors,
            });
        }
        if metadata
            .authors
            .iter()
            .any(|author| author.trim().is_empty())
        {
            return Err(MetadataError::EmptyAuthor);
        }
        if metadata.capabilities.len() > self.max_capabilities {
            return Err(MetadataError::TooManyCapabilities {
                count: metadata.capabilities.len(),
                max: self.max_capabilities,
            });
        }
        if metadata
            .capabilities
            .iter()
            .any(|capability| capability.trim().is_empty())
        {
            return Err(MetadataError::EmptyCapability);
        }
        if let Some(allowed) = &self.allowed_capabilities {
            if let Some(capability) = metadata
                .capabilities
                .iter()
                .find(|capability| !allowed.contains(*capability))
            {
                return Err(MetadataError::CapabilityNotAllowed {
                    capability: capability.clone(),
                });
            }
        }
        if metadata.dependencies.len() > self.max_dependencies {
            return Err(MetadataError::TooManyDependencies {
                count: metadata.dependencies.len(),
                max: self.max_dependencies,
            });
        }
        let mut seen = BTreeSet::new();
        for dependency in &metadata.dependencies {
            if !seen.insert(dependency.id.clone()) {
                return Err(MetadataError::DuplicateDependency {
                    id: dependency.id.clone(),
                });
            }
            if dependency.id == metadata.id {
                return Err(MetadataError::SelfDependency {
                    id: metadata.id.clone(),
                });
            }
        }
        Ok(())
    }
}

/// Origin of a metadata value.
///
/// Origins are host-facing labels, not ABI values. The plugin descriptor is
/// always the identity and version baseline.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[non_exhaustive]
pub enum MetadataOrigin {
    /// Metadata embedded in the native plugin ABI descriptor.
    Descriptor,
    /// Metadata from the host's installed-package database.
    InstalledPackageDatabase,
    /// Metadata from a sidecar manifest shipped with the plugin.
    SidecarManifest,
    /// Metadata from another host-defined source.
    Host,
}

impl MetadataOrigin {
    /// Default precedence, highest priority first.
    pub const DEFAULT_PRIORITY: [Self; 4] = [
        Self::Descriptor,
        Self::InstalledPackageDatabase,
        Self::SidecarManifest,
        Self::Host,
    ];
}

impl fmt::Display for MetadataOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Descriptor => "descriptor",
            Self::InstalledPackageDatabase => "installed-package-database",
            Self::SidecarManifest => "sidecar-manifest",
            Self::Host => "host",
        })
    }
}

/// Context passed to a metadata source.
#[derive(Clone, Copy, Debug)]
pub struct MetadataSourceContext<'a> {
    /// Canonical native library path.
    pub library_path: &'a Path,
    /// Metadata parsed from the plugin's ABI descriptor before source merging.
    pub descriptor_metadata: &'a PluginMetadata,
}

/// A typed, host-specific metadata value.
///
/// This is implemented automatically for types that are `Any + Send + Sync +
/// Debug + PartialEq`. Hosts normally define a plain struct and let the blanket
/// implementation apply.
pub trait MetadataExtension: Any + Send + Sync + fmt::Debug {
    /// Returns this value as `Any` for typed downcasting.
    fn as_any(&self) -> &dyn Any;

    /// Compares this value with another type-erased extension.
    fn equals_extension(&self, other: &dyn Any) -> bool;
}

impl<T> MetadataExtension for T
where
    T: Any + Send + Sync + fmt::Debug + PartialEq,
{
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn equals_extension(&self, other: &dyn Any) -> bool {
        other.downcast_ref::<T>() == Some(self)
    }
}

/// Namespaced, typed metadata contributed by host-specific sources.
///
/// RCPL never interprets extension values. A host defines the namespace and
/// value type, then reads it from a `PluginRecord` or policy candidate.
#[derive(Clone, Default)]
pub struct MetadataExtensions {
    values: BTreeMap<String, Arc<dyn MetadataExtension>>,
}

impl MetadataExtensions {
    /// Creates an empty extension set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts an extension, returning whether it replaced an existing one.
    ///
    /// Namespaces are host-defined; reverse-DNS names such as
    /// `com.example.priority` are recommended.
    pub fn insert<T>(&mut self, namespace: impl Into<String>, value: T) -> bool
    where
        T: MetadataExtension,
    {
        self.values
            .insert(namespace.into(), Arc::new(value))
            .is_some()
    }

    /// Gets a typed extension.
    pub fn get<T>(&self, namespace: &str) -> Option<&T>
    where
        T: Any,
    {
        self.values.get(namespace)?.as_any().downcast_ref::<T>()
    }

    /// Returns whether a namespace exists.
    pub fn contains(&self, namespace: &str) -> bool {
        self.values.contains_key(namespace)
    }

    /// Removes a namespace, returning whether it existed.
    pub fn remove(&mut self, namespace: &str) -> bool {
        self.values.remove(namespace).is_some()
    }

    /// Number of extension values.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Returns whether no extensions are present.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Iterates over namespaces in deterministic order.
    pub fn namespaces(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(String::as_str)
    }

    fn merge_from(
        &mut self,
        other: Self,
        policy: MetadataMergePolicy,
        origin: MetadataOrigin,
        source: &str,
    ) -> Result<(), MetadataError> {
        for (namespace, incoming) in other.values {
            match self.values.get(&namespace) {
                None => {
                    self.values.insert(namespace, incoming);
                }
                Some(existing) if existing.equals_extension(incoming.as_any()) => {}
                Some(existing) => match policy {
                    MetadataMergePolicy::AbiAuthoritative => {}
                    MetadataMergePolicy::SourceAuthoritative => {
                        self.values.insert(namespace, incoming);
                    }
                    MetadataMergePolicy::RequireConsistent => {
                        return Err(MetadataError::MetadataConflict {
                            source: source.to_owned(),
                            origin,
                            field: "extension",
                            existing_value: format!("{namespace}={existing:?}"),
                            source_value: format!("{namespace}={incoming:?}"),
                        });
                    }
                },
            }
        }
        Ok(())
    }
}

impl fmt::Debug for MetadataExtensions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.values.iter()).finish()
    }
}

impl PartialEq for MetadataExtensions {
    fn eq(&self, other: &Self) -> bool {
        self.values.len() == other.values.len()
            && self.values.iter().all(|(namespace, value)| {
                other
                    .values
                    .get(namespace)
                    .is_some_and(|other_value| value.equals_extension(other_value.as_any()))
            })
    }
}

/// Partial metadata contributed by a sidecar source.
///
/// Identity and version fields are consistency declarations, not overrides.
/// Authors, capabilities, and dependencies are additive. Scalar fields follow
/// the resolver's [`MetadataMergePolicy`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetadataOverlay {
    /// Declared plugin identity. Must match the descriptor when present.
    pub plugin_id: Option<PluginId>,
    /// Declared plugin version. Must match the descriptor when present.
    pub version: Option<Version>,
    /// Optional display name contribution.
    pub name: Option<String>,
    /// Optional description contribution.
    pub description: Option<String>,
    /// Additional author names.
    pub authors: Vec<String>,
    /// Optional license contribution.
    pub license: Option<String>,
    /// Optional homepage contribution.
    pub homepage: Option<String>,
    /// Additional capability names.
    pub capabilities: BTreeSet<String>,
    /// Additional dependencies.
    pub dependencies: Vec<DependencySpec>,
    /// Host-specific typed extensions.
    pub extensions: MetadataExtensions,
}

impl MetadataOverlay {
    /// Returns whether the overlay contributes no values.
    pub fn is_empty(&self) -> bool {
        self.plugin_id.is_none()
            && self.version.is_none()
            && self.name.is_none()
            && self.description.is_none()
            && self.authors.is_empty()
            && self.license.is_none()
            && self.homepage.is_none()
            && self.capabilities.is_empty()
            && self.dependencies.is_empty()
            && self.extensions.is_empty()
    }
}

/// Policy for conflicting scalar metadata from descriptors and sidecar sources.
///
/// Identity and version mismatches are always errors. Authors, capabilities,
/// and dependencies are always merged.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum MetadataMergePolicy {
    /// Keep the ABI descriptor value; a source only fills missing fields.
    #[default]
    AbiAuthoritative,
    /// Let a source replace scalar fields when it supplies a value.
    SourceAuthoritative,
    /// Reject a source value that differs from a non-empty descriptor value.
    RequireConsistent,
}

/// Failure reported by one metadata source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MetadataSourceError {
    message: String,
}

impl MetadataSourceError {
    /// Creates a source error.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Returns the human-readable detail.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for MetadataSourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MetadataSourceError {}

/// A host-provided source of supplementary plugin metadata.
///
/// Implementations commonly read a sidecar manifest next to the library,
/// consult an installed-package database, or combine cached metadata. Source
/// names should be stable because they appear in provenance and errors.
pub trait MetadataSource: Send + Sync {
    /// Stable, human-readable source name.
    fn name(&self) -> &str;

    /// Origin used for precedence and conflict diagnostics.
    ///
    /// The default is [`MetadataOrigin::Host`]. Manifest adapters report
    /// [`MetadataOrigin::SidecarManifest`]; installed package databases should
    /// report [`MetadataOrigin::InstalledPackageDatabase`].
    fn origin(&self) -> MetadataOrigin {
        MetadataOrigin::Host
    }

    /// Loads an optional overlay for one plugin.
    fn load(
        &self,
        context: MetadataSourceContext<'_>,
    ) -> Result<Option<MetadataOverlay>, MetadataSourceError>;
}

/// Final metadata plus the sources that contributed to it.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedMetadata {
    /// Merged metadata.
    pub metadata: PluginMetadata,
    /// Host-specific typed extensions.
    pub extensions: MetadataExtensions,
    /// Names of sources that returned an overlay, in application order.
    pub applied_sources: Vec<String>,
}

/// Ordered collection of metadata sources, a merge policy, and origin
/// precedence.
#[derive(Clone)]
pub struct MetadataResolver {
    sources: Vec<Arc<dyn MetadataSource>>,
    merge_policy: MetadataMergePolicy,
    origin_priority: Vec<MetadataOrigin>,
}

impl Default for MetadataResolver {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            merge_policy: MetadataMergePolicy::default(),
            origin_priority: MetadataOrigin::DEFAULT_PRIORITY.to_vec(),
        }
    }
}

impl MetadataResolver {
    /// Creates an empty resolver with the default merge policy.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a source and returns the resolver.
    pub fn with_source(mut self, source: Arc<dyn MetadataSource>) -> Self {
        self.sources.push(source);
        self
    }

    /// Adds a source.
    pub fn add_source(&mut self, source: Arc<dyn MetadataSource>) {
        self.sources.push(source);
    }

    /// Sets the scalar merge policy.
    pub fn with_merge_policy(mut self, policy: MetadataMergePolicy) -> Self {
        self.merge_policy = policy;
        self
    }

    /// Returns the scalar merge policy.
    pub fn merge_policy(&self) -> MetadataMergePolicy {
        self.merge_policy
    }

    /// Replaces origin precedence. Earlier origins have higher priority.
    pub fn with_origin_priority(
        mut self,
        priority: impl IntoIterator<Item = MetadataOrigin>,
    ) -> Self {
        self.origin_priority = priority.into_iter().collect();
        self
    }

    /// Returns origin precedence, highest priority first.
    pub fn origin_priority(&self) -> &[MetadataOrigin] {
        &self.origin_priority
    }

    fn origin_rank(&self, origin: MetadataOrigin) -> usize {
        self.origin_priority
            .iter()
            .position(|candidate| *candidate == origin)
            .unwrap_or(usize::MAX)
    }

    fn ordered_sources(&self) -> Vec<usize> {
        let mut ordered: Vec<(usize, usize)> = self
            .sources
            .iter()
            .enumerate()
            .map(|(index, source)| (self.origin_rank(source.origin()), index))
            .collect();
        match self.merge_policy {
            // Prefer the first value: apply highest priority first.
            MetadataMergePolicy::AbiAuthoritative | MetadataMergePolicy::RequireConsistent => {
                ordered.sort_by_key(|(rank, index)| (*rank, *index));
            }
            // Prefer the last value: apply lowest priority first.
            MetadataMergePolicy::SourceAuthoritative => {
                ordered.sort_by_key(|(rank, index)| (std::cmp::Reverse(*rank), *index));
            }
        }
        ordered.into_iter().map(|(_, index)| index).collect()
    }

    /// Returns source names in application order.
    pub fn source_names(&self) -> impl Iterator<Item = &str> {
        self.sources.iter().map(|source| source.name())
    }

    /// Applies all sources to descriptor metadata.
    ///
    /// Identity and version declarations must agree with the descriptor.
    /// Sources are ordered by [`MetadataOrigin`] precedence. For
    /// `AbiAuthoritative` and `RequireConsistent`, highest priority applies
    /// first. For `SourceAuthoritative`, lowest priority applies first so the
    /// highest priority value wins last. Ties preserve insertion order.
    pub fn resolve(
        &self,
        library_path: &Path,
        descriptor_metadata: &PluginMetadata,
    ) -> Result<ResolvedMetadata, MetadataError> {
        let mut metadata = descriptor_metadata.clone();
        let mut extensions = MetadataExtensions::default();
        let mut applied_sources = Vec::new();
        for index in self.ordered_sources() {
            let source = &self.sources[index];
            let origin = source.origin();
            let source_name = source.name().to_owned();
            let overlay = source
                .load(MetadataSourceContext {
                    library_path,
                    descriptor_metadata,
                })
                .map_err(|error| MetadataError::MetadataSourceFailed {
                    source: source_name.clone(),
                    message: error.message().to_owned(),
                })?;
            if let Some(overlay) = overlay {
                merge_overlay(
                    &mut metadata,
                    &mut extensions,
                    overlay,
                    self.merge_policy,
                    origin,
                    &source_name,
                )?;
                applied_sources.push(source_name);
            }
        }
        Ok(ResolvedMetadata {
            metadata,
            extensions,
            applied_sources,
        })
    }
}

fn merge_overlay(
    metadata: &mut PluginMetadata,
    extensions: &mut MetadataExtensions,
    overlay: MetadataOverlay,
    policy: MetadataMergePolicy,
    origin: MetadataOrigin,
    source: &str,
) -> Result<(), MetadataError> {
    if let Some(id) = overlay.plugin_id {
        if id != metadata.id {
            return Err(metadata_conflict(
                source,
                origin,
                "plugin_id",
                metadata.id.to_string(),
                id.to_string(),
            ));
        }
    }
    if let Some(version) = overlay.version {
        if version != metadata.version {
            return Err(metadata_conflict(
                source,
                origin,
                "version",
                metadata.version.to_string(),
                version.to_string(),
            ));
        }
    }
    if let Some(name) = overlay.name {
        merge_scalar_string(&mut metadata.name, &name, policy, source, origin, "name")?;
    }
    if let Some(description) = overlay.description {
        merge_scalar_string(
            &mut metadata.description,
            &description,
            policy,
            source,
            origin,
            "description",
        )?;
    }
    if let Some(license) = overlay.license {
        merge_scalar_option(
            &mut metadata.license,
            &license,
            policy,
            source,
            origin,
            "license",
        )?;
    }
    if let Some(homepage) = overlay.homepage {
        merge_scalar_option(
            &mut metadata.homepage,
            &homepage,
            policy,
            source,
            origin,
            "homepage",
        )?;
    }
    for author in overlay.authors {
        if !metadata.authors.contains(&author) {
            metadata.authors.push(author);
        }
    }
    metadata.capabilities.extend(overlay.capabilities);
    for dependency in overlay.dependencies {
        if let Some(existing) = metadata
            .dependencies
            .iter()
            .find(|existing| existing.id == dependency.id)
        {
            if existing.requirement != dependency.requirement
                || existing.optional != dependency.optional
            {
                return Err(metadata_conflict(
                    source,
                    origin,
                    "dependency",
                    format!("{} {}", existing.id, existing.requirement),
                    format!("{} {}", dependency.id, dependency.requirement),
                ));
            }
        } else {
            metadata.dependencies.push(dependency);
        }
    }
    extensions.merge_from(overlay.extensions, policy, origin, source)?;
    Ok(())
}

fn merge_scalar_string(
    current: &mut String,
    incoming: &str,
    policy: MetadataMergePolicy,
    source: &str,
    origin: MetadataOrigin,
    field: &'static str,
) -> Result<(), MetadataError> {
    if current.is_empty() {
        *current = incoming.to_owned();
        return Ok(());
    }
    if current == incoming {
        return Ok(());
    }
    match policy {
        MetadataMergePolicy::AbiAuthoritative => Ok(()),
        MetadataMergePolicy::SourceAuthoritative => {
            *current = incoming.to_owned();
            Ok(())
        }
        MetadataMergePolicy::RequireConsistent => Err(metadata_conflict(
            source,
            origin,
            field,
            current.clone(),
            incoming.to_owned(),
        )),
    }
}

fn merge_scalar_option(
    current: &mut Option<String>,
    incoming: &str,
    policy: MetadataMergePolicy,
    source: &str,
    origin: MetadataOrigin,
    field: &'static str,
) -> Result<(), MetadataError> {
    match current {
        None => {
            *current = Some(incoming.to_owned());
            Ok(())
        }
        Some(value) if value == incoming => Ok(()),
        Some(value) => match policy {
            MetadataMergePolicy::AbiAuthoritative => Ok(()),
            MetadataMergePolicy::SourceAuthoritative => {
                *current = Some(incoming.to_owned());
                Ok(())
            }
            MetadataMergePolicy::RequireConsistent => Err(metadata_conflict(
                source,
                origin,
                field,
                value.clone(),
                incoming.to_owned(),
            )),
        },
    }
}

fn metadata_conflict(
    source: &str,
    origin: MetadataOrigin,
    field: &'static str,
    existing_value: String,
    source_value: String,
) -> MetadataError {
    MetadataError::MetadataConflict {
        source: source.to_owned(),
        origin,
        field,
        existing_value,
        source_value,
    }
}

/// Metadata parsing or validation failure.
///
/// Display bounds and escapes externally supplied text. Derived `Debug` output
/// retains raw values and should not be treated as sanitized log output.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum MetadataError {
    /// Plugin identifier was malformed.
    InvalidPluginId {
        /// Rejected value.
        value: String,
        /// Why it was rejected.
        reason: String,
    },
    /// Plugin name was empty or whitespace.
    EmptyName,
    /// Plugin name exceeded the configured limit.
    NameTooLong {
        /// Actual length.
        len: usize,
        /// Configured maximum.
        max: usize,
    },
    /// A description was required but absent.
    MissingDescription,
    /// Description exceeded the configured limit.
    DescriptionTooLong {
        /// Actual length.
        len: usize,
        /// Configured maximum.
        max: usize,
    },
    /// A license was required but absent.
    MissingLicense,
    /// Authors were required but absent.
    MissingAuthors,
    /// An author entry was empty.
    EmptyAuthor,
    /// Too many authors were supplied.
    TooManyAuthors {
        /// Actual count.
        count: usize,
        /// Configured maximum.
        max: usize,
    },
    /// Too many capabilities were supplied.
    TooManyCapabilities {
        /// Actual count.
        count: usize,
        /// Configured maximum.
        max: usize,
    },
    /// A capability name was empty.
    EmptyCapability,
    /// A capability was not accepted by host policy.
    CapabilityNotAllowed {
        /// Rejected capability.
        capability: String,
    },
    /// Too many dependencies were supplied.
    TooManyDependencies {
        /// Actual count.
        count: usize,
        /// Configured maximum.
        max: usize,
    },
    /// The same dependency was declared more than once.
    DuplicateDependency {
        /// Duplicated identifier.
        id: PluginId,
    },
    /// A plugin declared a dependency on itself.
    SelfDependency {
        /// Plugin identifier.
        id: PluginId,
    },
    /// A semantic version was invalid.
    InvalidVersion {
        /// Rejected value.
        value: String,
        /// Parser detail.
        message: String,
    },
    /// A semantic-version requirement was invalid.
    InvalidVersionRequirement {
        /// Rejected value.
        value: String,
        /// Parser detail.
        message: String,
    },
    /// A metadata source returned an error.
    MetadataSourceFailed {
        /// Source name.
        source: String,
        /// Source-provided detail.
        message: String,
    },
    /// A metadata source disagreed with the descriptor or another source.
    MetadataConflict {
        /// Source that contributed the conflicting value.
        source: String,
        /// Origin of the contributing source.
        origin: MetadataOrigin,
        /// Stable field label such as `plugin_id`, `version`, `license`, or `dependency`.
        field: &'static str,
        /// Value already present (from the descriptor or an earlier source).
        existing_value: String,
        /// Value contributed by the source.
        source_value: String,
    },
}

impl fmt::Display for MetadataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPluginId { value, reason } => {
                f.write_str("invalid plugin id ")?;
                write_diagnostic_text(f, value, 128)?;
                f.write_str(": ")?;
                write_diagnostic_text(f, reason, 128)
            }
            Self::EmptyName => f.write_str("plugin name must not be empty"),
            Self::NameTooLong { len, max } => {
                write!(f, "plugin name is {len} bytes; maximum is {max}")
            }
            Self::MissingDescription => f.write_str("plugin description is required"),
            Self::DescriptionTooLong { len, max } => {
                write!(f, "plugin description is {len} bytes; maximum is {max}")
            }
            Self::MissingLicense => f.write_str("plugin license is required"),
            Self::MissingAuthors => f.write_str("at least one plugin author is required"),
            Self::EmptyAuthor => f.write_str("plugin author entries must not be empty"),
            Self::TooManyAuthors { count, max } => {
                write!(f, "plugin declares {count} authors; maximum is {max}")
            }
            Self::TooManyCapabilities { count, max } => {
                write!(f, "plugin declares {count} capabilities; maximum is {max}")
            }
            Self::EmptyCapability => f.write_str("capability names must not be empty"),
            Self::CapabilityNotAllowed { capability } => {
                f.write_str("capability ")?;
                write_diagnostic_text(f, capability, 128)?;
                f.write_str(" is not allowed by host policy")
            }
            Self::TooManyDependencies { count, max } => {
                write!(f, "plugin declares {count} dependencies; maximum is {max}")
            }
            Self::DuplicateDependency { id } => {
                write!(f, "dependency {id} is declared more than once")
            }
            Self::SelfDependency { id } => write!(f, "plugin {id} depends on itself"),
            Self::InvalidVersion { value, message } => {
                f.write_str("invalid semantic version ")?;
                write_diagnostic_text(f, value, 128)?;
                f.write_str(": ")?;
                write_diagnostic_text(f, message, 256)
            }
            Self::InvalidVersionRequirement { value, message } => {
                f.write_str("invalid version requirement ")?;
                write_diagnostic_text(f, value, 128)?;
                f.write_str(": ")?;
                write_diagnostic_text(f, message, 256)
            }
            Self::MetadataSourceFailed { source, message } => {
                f.write_str("metadata source ")?;
                write_diagnostic_text(f, source, 128)?;
                f.write_str(" failed: ")?;
                write_diagnostic_text(f, message, 512)
            }
            Self::MetadataConflict {
                source,
                origin,
                field,
                existing_value,
                source_value,
            } => {
                f.write_str("metadata source ")?;
                write_diagnostic_text(f, source, 128)?;
                write!(f, " ({origin}) conflicts on {field}: existing ")?;
                write_diagnostic_text(f, existing_value, 256)?;
                f.write_str(", contributed ")?;
                write_diagnostic_text(f, source_value, 256)
            }
        }
    }
}

/// Writes untrusted diagnostic text with control characters escaped and a
/// character-count limit. Keep structured error fields intact for callers;
/// only the human-readable rendering is shortened.
fn write_diagnostic_text(f: &mut fmt::Formatter<'_>, value: &str, max_chars: usize) -> fmt::Result {
    use fmt::Write;

    let mut chars = value.chars();
    for character in chars.by_ref().take(max_chars) {
        for escaped in character.escape_debug() {
            f.write_char(escaped)?;
        }
    }
    if chars.next().is_some() {
        f.write_str("…")?;
    }
    Ok(())
}

impl std::error::Error for MetadataError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(id: &str) -> PluginMetadata {
        PluginMetadata::new(
            PluginId::new(id).unwrap(),
            "Test",
            Version::parse("1.2.3").unwrap(),
        )
    }

    #[test]
    fn error_display_bounds_and_escapes_untrusted_text() {
        let error = MetadataError::MetadataSourceFailed {
            source: "s".repeat(10_000),
            message: format!("{}\nsecret-like-detail", "x".repeat(10_000)),
        };
        let display = error.to_string();

        assert!(display.len() < 700);
        assert!(display.ends_with('…'));
        assert!(!display.contains('\n'));
        assert!(!display.contains("secret-like-detail"));
    }

    #[test]
    fn plugin_ids_are_validated() {
        assert!(PluginId::new("com.example.plugin").is_ok());
        assert!(PluginId::new("").is_err());
        assert!(PluginId::new("has space").is_err());
        assert!(PluginId::new("x".repeat(MAX_PLUGIN_ID_LEN + 1)).is_err());
    }

    #[test]
    fn requirements_reject_duplicate_dependencies() {
        let mut metadata = metadata("a");
        metadata
            .dependencies
            .push(DependencySpec::parse("b", "^1", false).unwrap());
        metadata
            .dependencies
            .push(DependencySpec::parse("b", "^1", false).unwrap());
        let error = MetadataRequirements::default()
            .validate(&metadata)
            .unwrap_err();
        assert!(matches!(error, MetadataError::DuplicateDependency { .. }));
    }

    #[test]
    fn requirements_reject_self_dependency() {
        let mut metadata = metadata("a");
        metadata
            .dependencies
            .push(DependencySpec::parse("a", "^1", false).unwrap());
        let error = MetadataRequirements::default()
            .validate(&metadata)
            .unwrap_err();
        assert!(matches!(error, MetadataError::SelfDependency { .. }));
    }

    #[test]
    fn capability_allowlist_is_enforced() {
        let mut metadata = metadata("a");
        metadata.add_capability("net");
        let requirements = MetadataRequirements {
            allowed_capabilities: Some(BTreeSet::from(["filesystem".to_owned()])),
            ..MetadataRequirements::default()
        };
        let error = requirements.validate(&metadata).unwrap_err();
        assert!(matches!(error, MetadataError::CapabilityNotAllowed { .. }));
    }

    #[test]
    fn requirements_reject_oversized_metadata() {
        let requirements = MetadataRequirements {
            max_name_len: 3,
            max_description_len: 3,
            max_authors: 1,
            max_capabilities: 1,
            max_dependencies: 1,
            ..MetadataRequirements::default()
        };

        let mut oversized_name = metadata("a");
        oversized_name.name = "long".into();
        assert!(matches!(
            requirements.validate(&oversized_name),
            Err(MetadataError::NameTooLong { .. })
        ));

        let mut oversized_description = metadata("a");
        oversized_description.name = "A".into();
        oversized_description.description = "long".into();
        assert!(matches!(
            requirements.validate(&oversized_description),
            Err(MetadataError::DescriptionTooLong { .. })
        ));

        let mut too_many_authors = metadata("a");
        too_many_authors.name = "A".into();
        too_many_authors.authors = vec!["a".into(), "b".into()];
        assert!(matches!(
            requirements.validate(&too_many_authors),
            Err(MetadataError::TooManyAuthors { .. })
        ));

        let mut too_many_capabilities = metadata("a");
        too_many_capabilities.name = "A".into();
        too_many_capabilities.add_capability("one");
        too_many_capabilities.add_capability("two");
        assert!(matches!(
            requirements.validate(&too_many_capabilities),
            Err(MetadataError::TooManyCapabilities { .. })
        ));

        let mut too_many_dependencies = metadata("a");
        too_many_dependencies.name = "A".into();
        too_many_dependencies
            .dependencies
            .push(DependencySpec::parse("b", "^1", false).unwrap());
        too_many_dependencies
            .dependencies
            .push(DependencySpec::parse("c", "^1", false).unwrap());
        assert!(matches!(
            requirements.validate(&too_many_dependencies),
            Err(MetadataError::TooManyDependencies { .. })
        ));
    }

    #[test]
    fn empty_capability_is_rejected() {
        let mut metadata = metadata("a");
        metadata.add_capability("");
        let error = MetadataRequirements::default()
            .validate(&metadata)
            .unwrap_err();
        assert!(matches!(error, MetadataError::EmptyCapability));
    }

    struct StaticSource {
        name: &'static str,
        origin: MetadataOrigin,
        overlay: Option<MetadataOverlay>,
        error: Option<MetadataSourceError>,
    }

    impl MetadataSource for StaticSource {
        fn name(&self) -> &str {
            self.name
        }

        fn origin(&self) -> MetadataOrigin {
            self.origin
        }

        fn load(
            &self,
            _context: MetadataSourceContext<'_>,
        ) -> Result<Option<MetadataOverlay>, MetadataSourceError> {
            if let Some(error) = &self.error {
                Err(error.clone())
            } else {
                Ok(self.overlay.clone())
            }
        }
    }

    fn source(name: &'static str, overlay: MetadataOverlay) -> Arc<dyn MetadataSource> {
        source_with_origin(name, MetadataOrigin::Host, overlay)
    }

    fn source_with_origin(
        name: &'static str,
        origin: MetadataOrigin,
        overlay: MetadataOverlay,
    ) -> Arc<dyn MetadataSource> {
        Arc::new(StaticSource {
            name,
            origin,
            overlay: Some(overlay),
            error: None,
        })
    }

    fn description_overlay(value: &str) -> MetadataOverlay {
        MetadataOverlay {
            description: Some(value.to_owned()),
            ..MetadataOverlay::default()
        }
    }

    #[test]
    fn resolver_combines_sidecar_metadata() {
        let base = metadata("a");
        let overlay = MetadataOverlay {
            description: Some("from sidecar".into()),
            license: Some("MIT".into()),
            capabilities: BTreeSet::from(["net".to_owned()]),
            dependencies: vec![DependencySpec::parse("base", "^1", false).unwrap()],
            ..MetadataOverlay::default()
        };
        let resolver = MetadataResolver::new().with_source(source("sidecar", overlay));
        let resolved = resolver.resolve(Path::new("plugin.dll"), &base).unwrap();
        assert_eq!(resolved.metadata.description, "from sidecar");
        assert_eq!(resolved.metadata.license.as_deref(), Some("MIT"));
        assert!(resolved.metadata.has_capability("net"));
        assert_eq!(resolved.metadata.dependencies.len(), 1);
        assert_eq!(resolved.applied_sources, ["sidecar"]);
    }

    #[test]
    fn abi_is_authoritative_by_default() {
        let mut base = metadata("a");
        base.description = "from ABI".into();
        let overlay = MetadataOverlay {
            description: Some("from sidecar".into()),
            ..MetadataOverlay::default()
        };
        let resolver = MetadataResolver::new().with_source(source("sidecar", overlay));
        let resolved = resolver.resolve(Path::new("plugin.dll"), &base).unwrap();
        assert_eq!(resolved.metadata.description, "from ABI");
    }

    #[test]
    fn source_can_be_authoritative() {
        let mut base = metadata("a");
        base.description = "from ABI".into();
        let overlay = MetadataOverlay {
            description: Some("from sidecar".into()),
            ..MetadataOverlay::default()
        };
        let resolver = MetadataResolver::new()
            .with_merge_policy(MetadataMergePolicy::SourceAuthoritative)
            .with_source(source("sidecar", overlay));
        let resolved = resolver.resolve(Path::new("plugin.dll"), &base).unwrap();
        assert_eq!(resolved.metadata.description, "from sidecar");
    }

    #[test]
    fn require_consistent_reports_conflicts() {
        let mut base = metadata("a");
        base.description = "from ABI".into();
        let overlay = MetadataOverlay {
            description: Some("from sidecar".into()),
            ..MetadataOverlay::default()
        };
        let resolver = MetadataResolver::new()
            .with_merge_policy(MetadataMergePolicy::RequireConsistent)
            .with_source(source("sidecar", overlay));
        let error = resolver
            .resolve(Path::new("plugin.dll"), &base)
            .unwrap_err();
        match error {
            MetadataError::MetadataConflict { source, field, .. } => {
                assert_eq!(source, "sidecar");
                assert_eq!(field, "description");
            }
            other => panic!("expected conflict, got {other:?}"),
        }
    }

    #[test]
    fn identity_and_version_mismatches_always_fail() {
        let base = metadata("a");
        let wrong_id = MetadataOverlay {
            plugin_id: Some(PluginId::new("b").unwrap()),
            ..MetadataOverlay::default()
        };
        let resolver = MetadataResolver::new().with_source(source("sidecar", wrong_id));
        assert!(matches!(
            resolver.resolve(Path::new("plugin.dll"), &base),
            Err(MetadataError::MetadataConflict {
                field: "plugin_id",
                ..
            })
        ));

        let wrong_version = MetadataOverlay {
            version: Some(Version::parse("9.9.9").unwrap()),
            ..MetadataOverlay::default()
        };
        let resolver = MetadataResolver::new().with_source(source("sidecar", wrong_version));
        assert!(matches!(
            resolver.resolve(Path::new("plugin.dll"), &base),
            Err(MetadataError::MetadataConflict {
                field: "version",
                ..
            })
        ));
    }

    #[test]
    fn source_errors_are_wrapped_with_provenance() {
        let base = metadata("a");
        let resolver = MetadataResolver::new().with_source(Arc::new(StaticSource {
            name: "broken",
            origin: MetadataOrigin::Host,
            overlay: None,
            error: Some(MetadataSourceError::new("cannot read manifest")),
        }));
        match resolver.resolve(Path::new("plugin.dll"), &base) {
            Err(MetadataError::MetadataSourceFailed { source, message }) => {
                assert_eq!(source, "broken");
                assert!(message.contains("cannot read manifest"));
            }
            other => panic!("expected source error, got {other:?}"),
        }
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct HostExtension(&'static str);

    fn extension_overlay(value: &'static str) -> MetadataOverlay {
        let mut overlay = MetadataOverlay::default();
        overlay.extensions.insert("host.test", HostExtension(value));
        overlay
    }

    #[test]
    fn extensions_are_typed_and_namespaced() {
        let mut extensions = MetadataExtensions::default();
        assert!(!extensions.insert("host.test", HostExtension("one")));
        assert_eq!(
            extensions.get::<HostExtension>("host.test"),
            Some(&HostExtension("one"))
        );
        assert!(extensions.contains("host.test"));
        assert_eq!(extensions.namespaces().collect::<Vec<_>>(), ["host.test"]);
        assert!(extensions.remove("host.test"));
        assert!(extensions.is_empty());
    }

    #[test]
    fn extension_conflicts_follow_merge_policy() {
        let base = metadata("a");
        let resolver = MetadataResolver::new()
            .with_source(source("first", extension_overlay("one")))
            .with_source(source("second", extension_overlay("two")));
        let resolved = resolver.resolve(Path::new("plugin.dll"), &base).unwrap();
        assert_eq!(
            resolved.extensions.get::<HostExtension>("host.test"),
            Some(&HostExtension("one"))
        );

        let resolver = MetadataResolver::new()
            .with_merge_policy(MetadataMergePolicy::SourceAuthoritative)
            .with_source(source("first", extension_overlay("one")))
            .with_source(source("second", extension_overlay("two")));
        let resolved = resolver.resolve(Path::new("plugin.dll"), &base).unwrap();
        assert_eq!(
            resolved.extensions.get::<HostExtension>("host.test"),
            Some(&HostExtension("two"))
        );

        let resolver = MetadataResolver::new()
            .with_merge_policy(MetadataMergePolicy::RequireConsistent)
            .with_source(source("first", extension_overlay("one")))
            .with_source(source("second", extension_overlay("two")));
        assert!(matches!(
            resolver.resolve(Path::new("plugin.dll"), &base),
            Err(MetadataError::MetadataConflict {
                field: "extension",
                ..
            })
        ));
    }

    #[test]
    fn origin_priority_orders_manifest_and_database_sources() {
        let base = metadata("a");
        let manifest = source_with_origin(
            "manifest",
            MetadataOrigin::SidecarManifest,
            description_overlay("manifest"),
        );
        let database = source_with_origin(
            "database",
            MetadataOrigin::InstalledPackageDatabase,
            description_overlay("database"),
        );

        for policy in [
            MetadataMergePolicy::AbiAuthoritative,
            MetadataMergePolicy::SourceAuthoritative,
        ] {
            let resolver = MetadataResolver::new()
                .with_merge_policy(policy)
                .with_source(manifest.clone())
                .with_source(database.clone());
            let resolved = resolver.resolve(Path::new("plugin.dll"), &base).unwrap();
            assert_eq!(resolved.metadata.description, "database", "{policy:?}");
        }

        let resolver = MetadataResolver::new()
            .with_merge_policy(MetadataMergePolicy::RequireConsistent)
            .with_source(manifest)
            .with_source(database);
        match resolver.resolve(Path::new("plugin.dll"), &base) {
            Err(MetadataError::MetadataConflict {
                source,
                origin,
                field,
                existing_value,
                source_value,
            }) => {
                assert_eq!(source, "manifest");
                assert_eq!(origin, MetadataOrigin::SidecarManifest);
                assert_eq!(field, "description");
                assert_eq!(existing_value, "database");
                assert_eq!(source_value, "manifest");
            }
            other => panic!("expected origin conflict, got {other:?}"),
        }
    }

    #[test]
    fn descriptor_conflicts_follow_policy_and_report_origin() {
        let mut base = metadata("a");
        base.description = "descriptor".into();
        let manifest = source_with_origin(
            "manifest",
            MetadataOrigin::SidecarManifest,
            description_overlay("manifest"),
        );
        let database = source_with_origin(
            "database",
            MetadataOrigin::InstalledPackageDatabase,
            description_overlay("database"),
        );

        let resolver = MetadataResolver::new()
            .with_source(manifest.clone())
            .with_source(database.clone());
        assert_eq!(
            resolver
                .resolve(Path::new("plugin.dll"), &base)
                .unwrap()
                .metadata
                .description,
            "descriptor"
        );

        let resolver = MetadataResolver::new()
            .with_merge_policy(MetadataMergePolicy::SourceAuthoritative)
            .with_source(manifest)
            .with_source(database);
        assert_eq!(
            resolver
                .resolve(Path::new("plugin.dll"), &base)
                .unwrap()
                .metadata
                .description,
            "database"
        );
    }

    #[test]
    fn origin_priority_applies_to_extension_conflicts() {
        let base = metadata("a");
        let mut manifest_overlay = MetadataOverlay::default();
        manifest_overlay
            .extensions
            .insert("host.test", HostExtension("manifest"));
        let mut database_overlay = MetadataOverlay::default();
        database_overlay
            .extensions
            .insert("host.test", HostExtension("database"));
        let manifest = source_with_origin(
            "manifest",
            MetadataOrigin::SidecarManifest,
            manifest_overlay,
        );
        let database = source_with_origin(
            "database",
            MetadataOrigin::InstalledPackageDatabase,
            database_overlay,
        );

        for policy in [
            MetadataMergePolicy::AbiAuthoritative,
            MetadataMergePolicy::SourceAuthoritative,
        ] {
            let resolver = MetadataResolver::new()
                .with_merge_policy(policy)
                .with_source(manifest.clone())
                .with_source(database.clone());
            let resolved = resolver.resolve(Path::new("plugin.dll"), &base).unwrap();
            assert_eq!(
                resolved.extensions.get::<HostExtension>("host.test"),
                Some(&HostExtension("database")),
                "{policy:?}"
            );
        }
    }

    #[test]
    fn dependency_conflicts_are_detected() {
        let mut base = metadata("a");
        base.dependencies
            .push(DependencySpec::parse("base", "^1", false).unwrap());
        let overlay = MetadataOverlay {
            dependencies: vec![DependencySpec::parse("base", "^2", false).unwrap()],
            ..MetadataOverlay::default()
        };
        let resolver = MetadataResolver::new().with_source(source("sidecar", overlay));
        assert!(matches!(
            resolver.resolve(Path::new("plugin.dll"), &base),
            Err(MetadataError::MetadataConflict {
                field: "dependency",
                ..
            })
        ));
    }

    #[test]
    fn version_errors_are_structured() {
        assert!(matches!(
            parse_version("not-a-version"),
            Err(MetadataError::InvalidVersion { .. })
        ));
        assert!(matches!(
            parse_version_requirement("not a requirement"),
            Err(MetadataError::InvalidVersionRequirement { .. })
        ));
    }
}
