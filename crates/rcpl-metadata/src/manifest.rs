//! Optional TOML and JSON sidecar manifest adapters.
//!
//! The core metadata model stays independent from manifest formats. These
//! types are compiled only when the corresponding feature is enabled.

use crate::{
    parse_version, DependencySpec, MetadataError, MetadataOrigin, MetadataOverlay, MetadataSource,
    MetadataSourceContext, MetadataSourceError, PluginId,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// One dependency entry in a sidecar manifest.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize)]
pub struct ManifestDependency {
    /// Plugin identifier.
    pub id: String,
    /// Semantic-version requirement.
    pub requirement: String,
    /// Whether the dependency is optional.
    #[serde(default)]
    pub optional: bool,
}

/// Host-facing sidecar manifest.
///
/// All fields are optional. Unknown fields are ignored so a host can add
/// application-specific data without breaking the generic adapter. TOML uses
/// `[[dependencies]]` for dependency entries; JSON uses an array of objects.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct PluginManifest {
    /// Declared plugin identity. Must match the ABI descriptor when present.
    pub id: Option<String>,
    /// Declared plugin version. Must match the ABI descriptor when present.
    pub version: Option<String>,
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
    pub capabilities: Vec<String>,
    /// Additional dependencies.
    pub dependencies: Vec<ManifestDependency>,
    /// Host-specific string extensions.
    ///
    /// Use a namespaced key and parse the value with the host's own schema.
    pub extensions: BTreeMap<String, String>,
}

impl PluginManifest {
    /// Parses a TOML manifest.
    #[cfg(feature = "manifest-toml")]
    pub fn from_toml_str(input: &str) -> Result<Self, MetadataSourceError> {
        toml::from_str(input).map_err(|error| MetadataSourceError::new(error.to_string()))
    }

    /// Parses a JSON manifest.
    #[cfg(feature = "manifest-json")]
    pub fn from_json_str(input: &str) -> Result<Self, MetadataSourceError> {
        serde_json::from_str(input).map_err(|error| MetadataSourceError::new(error.to_string()))
    }

    /// Converts this manifest into an overlay for the metadata resolver.
    pub fn to_overlay(&self) -> Result<MetadataOverlay, MetadataError> {
        let mut overlay = MetadataOverlay {
            name: self.name.clone(),
            description: self.description.clone(),
            authors: self.authors.clone(),
            license: self.license.clone(),
            homepage: self.homepage.clone(),
            ..MetadataOverlay::default()
        };
        if let Some(id) = &self.id {
            overlay.plugin_id = Some(PluginId::new(id.clone())?);
        }
        if let Some(version) = &self.version {
            overlay.version = Some(parse_version(version)?);
        }
        overlay
            .capabilities
            .extend(self.capabilities.iter().cloned());
        for dependency in &self.dependencies {
            overlay.dependencies.push(DependencySpec::parse(
                &dependency.id,
                &dependency.requirement,
                dependency.optional,
            )?);
        }
        for (namespace, value) in &self.extensions {
            overlay.extensions.insert(namespace.clone(), value.clone());
        }
        Ok(overlay)
    }
}

/// Metadata source that reads a TOML or JSON sidecar manifest.
///
/// By default the sidecar is the plugin library path with its extension
/// replaced by `rcpl.toml` or `rcpl.json`. A manifest can also be pinned to an
/// exact path.
#[derive(Clone, Debug)]
pub struct ManifestMetadataSource {
    format: ManifestFormat,
    location: ManifestLocation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ManifestFormat {
    #[cfg(feature = "manifest-toml")]
    Toml,
    #[cfg(feature = "manifest-json")]
    Json,
}

#[derive(Clone, Debug)]
enum ManifestLocation {
    Sidecar,
    Exact(PathBuf),
}

impl ManifestMetadataSource {
    /// Reads `plugin.rcpl.toml` next to the native library.
    #[cfg(feature = "manifest-toml")]
    pub fn toml_sidecar() -> Self {
        Self {
            format: ManifestFormat::Toml,
            location: ManifestLocation::Sidecar,
        }
    }

    /// Reads a TOML manifest from an exact path.
    #[cfg(feature = "manifest-toml")]
    pub fn toml_at(path: impl Into<PathBuf>) -> Self {
        Self {
            format: ManifestFormat::Toml,
            location: ManifestLocation::Exact(path.into()),
        }
    }

    /// Reads `plugin.rcpl.json` next to the native library.
    #[cfg(feature = "manifest-json")]
    pub fn json_sidecar() -> Self {
        Self {
            format: ManifestFormat::Json,
            location: ManifestLocation::Sidecar,
        }
    }

    /// Reads a JSON manifest from an exact path.
    #[cfg(feature = "manifest-json")]
    pub fn json_at(path: impl Into<PathBuf>) -> Self {
        Self {
            format: ManifestFormat::Json,
            location: ManifestLocation::Exact(path.into()),
        }
    }

    fn path_for(&self, library_path: &Path) -> PathBuf {
        match &self.location {
            ManifestLocation::Sidecar => library_path.with_extension(self.format.extension()),
            ManifestLocation::Exact(path) => path.clone(),
        }
    }

    fn parse(&self, input: &str) -> Result<PluginManifest, MetadataSourceError> {
        match self.format {
            #[cfg(feature = "manifest-toml")]
            ManifestFormat::Toml => PluginManifest::from_toml_str(input),
            #[cfg(feature = "manifest-json")]
            ManifestFormat::Json => PluginManifest::from_json_str(input),
        }
    }
}

impl MetadataSource for ManifestMetadataSource {
    fn origin(&self) -> MetadataOrigin {
        MetadataOrigin::SidecarManifest
    }

    fn name(&self) -> &str {
        match self.format {
            #[cfg(feature = "manifest-toml")]
            ManifestFormat::Toml => "toml-manifest",
            #[cfg(feature = "manifest-json")]
            ManifestFormat::Json => "json-manifest",
        }
    }

    fn load(
        &self,
        context: MetadataSourceContext<'_>,
    ) -> Result<Option<MetadataOverlay>, MetadataSourceError> {
        let path = self.path_for(context.library_path);
        let input = match fs::read_to_string(&path) {
            Ok(input) => input,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(MetadataSourceError::new(format!(
                    "cannot read manifest '{}': {error}",
                    path.display()
                )));
            }
        };
        let manifest = self.parse(&input).map_err(|error| {
            MetadataSourceError::new(format!("invalid manifest '{}': {error}", path.display()))
        })?;
        let overlay = manifest.to_overlay().map_err(|error| {
            MetadataSourceError::new(format!("invalid manifest '{}': {error}", path.display()))
        })?;
        Ok(Some(overlay))
    }
}

impl ManifestFormat {
    fn extension(self) -> &'static str {
        match self {
            #[cfg(feature = "manifest-toml")]
            Self::Toml => "rcpl.toml",
            #[cfg(feature = "manifest-json")]
            Self::Json => "rcpl.json",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PluginMetadata;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_directory(label: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = std::env::temp_dir().join(format!(
            "rcpl-manifest-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    fn descriptor_metadata() -> PluginMetadata {
        PluginMetadata::new(
            PluginId::new("com.example.demo").unwrap(),
            "Demo",
            parse_version("1.2.3").unwrap(),
        )
    }

    #[test]
    fn manifest_converts_to_overlay() {
        let manifest = PluginManifest {
            id: Some("com.example.demo".into()),
            version: Some("1.2.3".into()),
            description: Some("from manifest".into()),
            capabilities: vec!["net".into()],
            dependencies: vec![ManifestDependency {
                id: "base".into(),
                requirement: "^1".into(),
                optional: true,
            }],
            ..PluginManifest::default()
        };
        let overlay = manifest.to_overlay().unwrap();
        assert_eq!(overlay.plugin_id.unwrap().as_str(), "com.example.demo");
        assert_eq!(overlay.version.unwrap().to_string(), "1.2.3");
        assert!(overlay.capabilities.contains("net"));
        assert!(overlay.dependencies[0].optional);
    }

    #[cfg(feature = "manifest-toml")]
    #[test]
    fn malformed_toml_manifest_is_rejected() {
        assert!(PluginManifest::from_toml_str("id = [").is_err());
    }

    #[cfg(feature = "manifest-json")]
    #[test]
    fn malformed_json_manifest_is_rejected() {
        assert!(PluginManifest::from_json_str("{").is_err());
    }

    #[cfg(feature = "manifest-toml")]
    #[test]
    fn toml_manifest_parses_and_reads_sidecar() {
        let input = r#"
id = "com.example.demo"
version = "1.2.3"
description = "from toml"
authors = ["A"]
capabilities = ["net"]
extensions = { "example.flag" = "yes" }

[[dependencies]]
id = "base"
requirement = "^1"
optional = true
"#;
        let manifest = PluginManifest::from_toml_str(input).unwrap();
        assert_eq!(manifest.dependencies.len(), 1);

        let directory = temp_directory("toml");
        let library = directory.join("plugin.dll");
        fs::write(directory.join("plugin.rcpl.toml"), input).unwrap();
        let descriptor = descriptor_metadata();
        let source = ManifestMetadataSource::toml_sidecar();
        let overlay = source
            .load(MetadataSourceContext {
                library_path: &library,
                descriptor_metadata: &descriptor,
            })
            .unwrap()
            .unwrap();
        assert!(overlay.capabilities.contains("net"));
        assert_eq!(
            overlay
                .extensions
                .get::<String>("example.flag")
                .map(String::as_str),
            Some("yes")
        );
        let _ = fs::remove_dir_all(directory);
    }

    #[cfg(feature = "manifest-json")]
    #[test]
    fn json_manifest_parses_and_reads_sidecar() {
        let input = r#"{
            "id": "com.example.demo",
            "version": "1.2.3",
            "description": "from json",
            "authors": ["A"],
            "capabilities": ["net"],
            "extensions": { "example.flag": "yes" },
            "dependencies": [
                { "id": "base", "requirement": "^1", "optional": true }
            ]
        }"#;
        let manifest = PluginManifest::from_json_str(input).unwrap();
        assert_eq!(manifest.dependencies.len(), 1);

        let directory = temp_directory("json");
        let library = directory.join("plugin.dll");
        fs::write(directory.join("plugin.rcpl.json"), input).unwrap();
        let descriptor = descriptor_metadata();
        let source = ManifestMetadataSource::json_sidecar();
        let overlay = source
            .load(MetadataSourceContext {
                library_path: &library,
                descriptor_metadata: &descriptor,
            })
            .unwrap()
            .unwrap();
        assert!(overlay.capabilities.contains("net"));
        assert_eq!(
            overlay
                .extensions
                .get::<String>("example.flag")
                .map(String::as_str),
            Some("yes")
        );
        let _ = fs::remove_dir_all(directory);
    }

    #[cfg(feature = "manifest-toml")]
    #[test]
    fn missing_sidecar_returns_none() {
        let directory = temp_directory("missing");
        let library = directory.join("plugin.dll");
        let descriptor = descriptor_metadata();
        let source = ManifestMetadataSource::toml_sidecar();
        let overlay = source
            .load(MetadataSourceContext {
                library_path: &library,
                descriptor_metadata: &descriptor,
            })
            .unwrap();
        assert!(overlay.is_none());
        let _ = fs::remove_dir_all(directory);
    }
}
