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

use semver::{Version, VersionReq};
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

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

/// Metadata parsing or validation failure.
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
}

impl fmt::Display for MetadataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPluginId { value, reason } => {
                write!(f, "invalid plugin id {value:?}: {reason}")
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
                write!(f, "capability {capability:?} is not allowed by host policy")
            }
            Self::TooManyDependencies { count, max } => {
                write!(f, "plugin declares {count} dependencies; maximum is {max}")
            }
            Self::DuplicateDependency { id } => {
                write!(f, "dependency {id} is declared more than once")
            }
            Self::SelfDependency { id } => write!(f, "plugin {id} depends on itself"),
            Self::InvalidVersion { value, message } => {
                write!(f, "invalid semantic version {value:?}: {message}")
            }
            Self::InvalidVersionRequirement { value, message } => {
                write!(f, "invalid version requirement {value:?}: {message}")
            }
        }
    }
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
    fn empty_capability_is_rejected() {
        let mut metadata = metadata("a");
        metadata.add_capability("");
        let error = MetadataRequirements::default()
            .validate(&metadata)
            .unwrap_err();
        assert!(matches!(error, MetadataError::EmptyCapability));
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
