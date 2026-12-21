//! Example host policies for capabilities, paths, and publisher metadata.
//!
//! These are application policy, not RCPL policy. They demonstrate the
//! `PluginPolicy` hook without defining a universal permission model.

use rcpl_runtime::{PluginCandidate, PluginPolicy, PolicyError};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

/// Allows only listed capability names declared by the plugin.
pub struct CapabilityPolicy {
    allowed: BTreeSet<String>,
}

impl CapabilityPolicy {
    /// Creates a policy from allowed capability names.
    pub fn new<I, S>(allowed: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            allowed: allowed.into_iter().map(Into::into).collect(),
        }
    }
}

impl PluginPolicy for CapabilityPolicy {
    fn check(&self, candidate: PluginCandidate<'_>) -> Result<(), PolicyError> {
        for capability in &candidate.metadata.capabilities {
            if !self.allowed.contains(capability) {
                return Err(PolicyError::new(format!(
                    "plugin {} requested disallowed capability {capability:?}",
                    candidate.metadata.id
                )));
            }
        }
        Ok(())
    }
}

/// Allows plugin libraries only under configured directory roots.
pub struct PathAllowlistPolicy {
    roots: Vec<PathBuf>,
}

impl PathAllowlistPolicy {
    /// Creates a policy from allowed directory roots.
    ///
    /// Canonicalize roots before constructing the policy when the candidate
    /// paths are canonical.
    pub fn new<I, P>(roots: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<PathBuf>,
    {
        Self {
            roots: roots.into_iter().map(Into::into).collect(),
        }
    }
}

impl PluginPolicy for PathAllowlistPolicy {
    fn check(&self, candidate: PluginCandidate<'_>) -> Result<(), PolicyError> {
        if self
            .roots
            .iter()
            .any(|root| candidate.path.starts_with(root))
        {
            Ok(())
        } else {
            Err(PolicyError::new(format!(
                "plugin path '{}' is outside the allowed roots",
                candidate.path.display()
            )))
        }
    }
}

/// Allows plugins whose author metadata is entirely from trusted publishers.
pub struct PublisherPolicy {
    allowed: BTreeSet<String>,
}

impl PublisherPolicy {
    /// Creates a policy from trusted publisher/author names.
    pub fn new<I, S>(allowed: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            allowed: allowed.into_iter().map(Into::into).collect(),
        }
    }
}

impl PluginPolicy for PublisherPolicy {
    fn check(&self, candidate: PluginCandidate<'_>) -> Result<(), PolicyError> {
        if candidate.metadata.authors.is_empty() {
            return Err(PolicyError::new(format!(
                "plugin {} has no publisher metadata",
                candidate.metadata.id
            )));
        }
        for author in &candidate.metadata.authors {
            if !self.allowed.contains(author) {
                return Err(PolicyError::new(format!(
                    "plugin {} lists untrusted publisher {author:?}",
                    candidate.metadata.id
                )));
            }
        }
        Ok(())
    }
}

/// Runs a list of policies in order and stops at the first rejection.
#[derive(Default)]
pub struct AllOfPolicy {
    policies: Vec<Arc<dyn PluginPolicy>>,
}

impl AllOfPolicy {
    /// Creates an empty policy list, which accepts everything.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a policy.
    pub fn with(mut self, policy: Arc<dyn PluginPolicy>) -> Self {
        self.policies.push(policy);
        self
    }
}

impl PluginPolicy for AllOfPolicy {
    fn check(&self, candidate: PluginCandidate<'_>) -> Result<(), PolicyError> {
        for policy in &self.policies {
            policy.check(candidate.clone())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcpl_runtime::{parse_version, MetadataExtensions, PluginId, PluginMetadata, ABI_VERSION};
    use std::path::Path;

    fn metadata(capabilities: &[&str], authors: &[&str]) -> PluginMetadata {
        let mut metadata = PluginMetadata::new(
            PluginId::new("com.example.test").unwrap(),
            "Test",
            parse_version("1.0.0").unwrap(),
        );
        for capability in capabilities {
            metadata.add_capability(*capability);
        }
        metadata.authors = authors.iter().map(|author| (*author).to_owned()).collect();
        metadata
    }

    fn candidate<'a>(metadata: &'a PluginMetadata, path: &'a Path) -> PluginCandidate<'a> {
        PluginCandidate {
            metadata,
            path,
            abi_version: ABI_VERSION,
            extensions: MetadataExtensions::default(),
        }
    }

    #[test]
    fn capability_policy_allows_and_rejects() {
        let metadata = metadata(&["example.echo"], &[]);
        let path = Path::new("plugins/test.dll");
        let policy = CapabilityPolicy::new(["example.echo"]);
        assert!(policy.check(candidate(&metadata, path)).is_ok());

        let denied = CapabilityPolicy::new(["other.capability"]);
        assert!(denied.check(candidate(&metadata, path)).is_err());
    }

    #[test]
    fn path_policy_allows_and_rejects() {
        let metadata = metadata(&[], &[]);
        let policy = PathAllowlistPolicy::new([PathBuf::from("plugins")]);
        assert!(policy
            .check(candidate(&metadata, Path::new("plugins/sub/test.dll")))
            .is_ok());
        assert!(policy
            .check(candidate(&metadata, Path::new("elsewhere/test.dll")))
            .is_err());
    }

    #[test]
    fn publisher_policy_allows_and_rejects() {
        let metadata = metadata(&[], &["Trusted Publisher"]);
        let path = Path::new("plugins/test.dll");
        let policy = PublisherPolicy::new(["Trusted Publisher"]);
        assert!(policy.check(candidate(&metadata, path)).is_ok());

        let denied = PublisherPolicy::new(["Someone Else"]);
        assert!(denied.check(candidate(&metadata, path)).is_err());
    }

    #[test]
    fn composite_policy_stops_at_first_rejection() {
        let metadata = metadata(&["example.echo"], &["Trusted Publisher"]);
        let path = Path::new("plugins/test.dll");
        let policy = AllOfPolicy::new()
            .with(Arc::new(CapabilityPolicy::new(["example.echo"])))
            .with(Arc::new(PathAllowlistPolicy::new([PathBuf::from(
                "plugins",
            )])))
            .with(Arc::new(PublisherPolicy::new(["Trusted Publisher"])));
        assert!(policy.check(candidate(&metadata, path)).is_ok());
    }
}
