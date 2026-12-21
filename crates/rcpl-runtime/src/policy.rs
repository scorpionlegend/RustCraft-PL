use rcpl_abi::AbiVersion;
use rcpl_metadata::{MetadataExtensions, PluginMetadata};
use std::fmt;
use std::path::Path;

/// Metadata presented to a host policy before a plugin is loaded.
///
/// Borrowed values are valid only for the duration of the policy call; copy
/// anything the host retains. Host-specific extensions are cloned into the
/// candidate and can be inspected by namespace and type.
#[derive(Clone, Debug)]
pub struct PluginCandidate<'a> {
    /// Owned metadata copied from the plugin descriptor and metadata sources.
    pub metadata: &'a PluginMetadata,
    /// Native library path.
    pub path: &'a Path,
    /// ABI version the plugin was built against.
    pub abi_version: AbiVersion,
    /// Host-specific metadata extensions.
    pub extensions: MetadataExtensions,
}

/// Host-controlled authorization hook.
///
/// RCPL does not define permissions or capabilities. An application can use
/// this hook to enforce its own allowlists, signing policy, capability model,
/// or user consent flow.
pub trait PluginPolicy: Send + Sync {
    /// Returns an error to reject the candidate.
    fn check(&self, candidate: PluginCandidate<'_>) -> Result<(), PolicyError>;
}

/// Policy that accepts every plugin.
#[derive(Clone, Copy, Debug, Default)]
pub struct AllowAllPolicy;

impl PluginPolicy for AllowAllPolicy {
    fn check(&self, _candidate: PluginCandidate<'_>) -> Result<(), PolicyError> {
        Ok(())
    }
}

/// Reason a host policy rejected a plugin.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicyError {
    message: String,
}

impl PolicyError {
    /// Creates a rejection with a human-readable reason.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Returns the rejection reason.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PolicyError {}
