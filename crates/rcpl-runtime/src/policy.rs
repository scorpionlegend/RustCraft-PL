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

/// Native artifact presented to checksum and signature hooks.
///
/// The path is canonicalized by the manager before the hook runs. RCPL does not
/// choose a checksum algorithm or signature scheme.
#[derive(Clone, Copy, Debug)]
pub struct PluginArtifact<'a> {
    path: &'a Path,
}

impl<'a> PluginArtifact<'a> {
    /// Creates an artifact view for a path.
    pub fn new(path: &'a Path) -> Self {
        Self { path }
    }

    /// Returns the artifact path.
    pub fn path(&self) -> &'a Path {
        self.path
    }

    /// Returns the final filename component, if any.
    pub fn file_name(&self) -> Option<&'a std::ffi::OsStr> {
        self.path.file_name()
    }

    /// Opens the artifact for streaming reads.
    pub fn open(&self) -> std::io::Result<std::fs::File> {
        std::fs::File::open(self.path)
    }

    /// Reads the complete artifact into memory.
    ///
    /// Prefer [`Self::open`] for large libraries or streaming hash/signature
    /// implementations.
    pub fn read_bytes(&self) -> std::io::Result<Vec<u8>> {
        std::fs::read(self.path)
    }
}

/// Host-controlled authorization hooks.
///
/// RCPL does not define permissions, capabilities, checksum algorithms, or
/// signature schemes. An application uses these hooks to enforce its own
/// allowlists, integrity policy, signing policy, capability model, or user
/// consent flow.
///
/// Checksum and signature hooks run before a library is opened for discovery
/// or loading. A successful hook means the host accepted the artifact; it does
/// not mean RCPL established trust.
pub trait PluginPolicy: Send + Sync {
    /// Returns an error to reject the candidate metadata.
    fn check(&self, candidate: PluginCandidate<'_>) -> Result<(), PolicyError>;

    /// Verifies the artifact's checksum using the host's algorithm and policy.
    fn check_checksum(&self, artifact: &PluginArtifact<'_>) -> Result<(), PolicyError> {
        let _ = artifact;
        Ok(())
    }

    /// Verifies the artifact's signature using the host's trust policy.
    fn check_signature(&self, artifact: &PluginArtifact<'_>) -> Result<(), PolicyError> {
        let _ = artifact;
        Ok(())
    }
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
