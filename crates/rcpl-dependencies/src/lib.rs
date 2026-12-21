//! Deterministic plugin dependency validation, cycle detection, and ordering.
//!
//! The graph only contains plugins the host considers available. Excluding a
//! disabled plugin from the graph therefore makes dependencies on it fail (or
//! become optional notes), which is the intended host-controlled behavior.
//!
//! ```
//! use rcpl_dependencies::{DependencyGraph, ResolutionOptions};
//! use rcpl_metadata::{parse_version, DependencySpec, PluginId, PluginMetadata};
//!
//! let base = PluginMetadata::new(
//!     PluginId::new("base")?,
//!     "Base",
//!     parse_version("1.2.0")?,
//! );
//! let mut app = PluginMetadata::new(
//!     PluginId::new("app")?,
//!     "App",
//!     parse_version("1.0.0")?,
//! );
//! app.add_dependency(DependencySpec::parse("base", "^1", false)?);
//!
//! let graph = DependencyGraph::from_plugins([app, base])?;
//! let resolution = graph.resolve_all(&ResolutionOptions::default())?;
//! let order: Vec<&str> = resolution.order.iter().map(PluginId::as_str).collect();
//! assert_eq!(order, ["base", "app"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![warn(missing_docs)]

use rcpl_metadata::{DependencySpec, PluginId, PluginMetadata};
use semver::{Version, VersionReq};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

/// Configuration for dependency resolution.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolutionOptions {
    /// Follow optional dependencies when the dependency is available.
    pub include_optional: bool,
    /// Treat an available but version-incompatible optional dependency as an
    /// error instead of an optional note.
    pub strict_optional_versions: bool,
}

impl Default for ResolutionOptions {
    fn default() -> Self {
        Self {
            include_optional: true,
            strict_optional_versions: false,
        }
    }
}

/// An optional dependency that was not included.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OptionalDependencyNote {
    /// Plugin declaring the dependency.
    pub dependent: PluginId,
    /// Optional dependency.
    pub dependency: PluginId,
    /// Required version range.
    pub requirement: VersionReq,
    /// Version found in the graph, if the plugin exists but was excluded or
    /// incompatible.
    pub found_version: Option<Version>,
}

/// Successful dependency resolution.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resolution {
    /// Dependencies before dependents. This is the plugin activation order.
    pub order: Vec<PluginId>,
    /// Optional dependencies that were not included.
    pub optional_unavailable: Vec<OptionalDependencyNote>,
}

impl Resolution {
    /// Returns whether nothing was resolved.
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}

/// A collection of available plugin metadata keyed by identifier.
#[derive(Clone, Debug, Default)]
pub struct DependencyGraph {
    plugins: BTreeMap<PluginId, PluginMetadata>,
}

impl DependencyGraph {
    /// Creates an empty graph.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a graph, rejecting duplicate identifiers.
    pub fn from_plugins<I>(plugins: I) -> Result<Self, DependencyError>
    where
        I: IntoIterator<Item = PluginMetadata>,
    {
        let mut graph = Self::new();
        for plugin in plugins {
            graph.insert(plugin)?;
        }
        Ok(graph)
    }

    /// Adds a plugin, rejecting a duplicate identifier.
    pub fn insert(&mut self, metadata: PluginMetadata) -> Result<(), DependencyError> {
        let id = metadata.id.clone();
        if self.plugins.contains_key(&id) {
            return Err(DependencyError::DuplicatePlugin { id });
        }
        self.plugins.insert(id, metadata);
        Ok(())
    }

    /// Removes a plugin.
    pub fn remove(&mut self, id: &PluginId) -> Option<PluginMetadata> {
        self.plugins.remove(id)
    }

    /// Returns metadata for an identifier.
    pub fn get(&self, id: &PluginId) -> Option<&PluginMetadata> {
        self.plugins.get(id)
    }

    /// Returns whether the graph contains an identifier.
    pub fn contains(&self, id: &PluginId) -> bool {
        self.plugins.contains_key(id)
    }

    /// Number of plugins in the graph.
    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    /// Returns whether the graph is empty.
    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// Iterates over plugins in deterministic identifier order.
    pub fn iter(&self) -> impl Iterator<Item = (&PluginId, &PluginMetadata)> {
        self.plugins.iter()
    }

    /// Resolves every plugin in the graph.
    pub fn resolve_all(&self, options: &ResolutionOptions) -> Result<Resolution, DependencyError> {
        let roots: Vec<PluginId> = self.plugins.keys().cloned().collect();
        self.resolve_from(&roots, options)
    }

    /// Resolves one plugin and its transitive dependencies.
    pub fn resolve_one(
        &self,
        root: &PluginId,
        options: &ResolutionOptions,
    ) -> Result<Resolution, DependencyError> {
        self.resolve_from(std::slice::from_ref(root), options)
    }

    /// Resolves the union of several roots and their transitive dependencies.
    ///
    /// Returned order is dependency-first and deterministic. Required
    /// dependencies must exist and satisfy their version ranges. Optional
    /// dependencies are included when available and permitted by `options`.
    pub fn resolve_from(
        &self,
        roots: &[PluginId],
        options: &ResolutionOptions,
    ) -> Result<Resolution, DependencyError> {
        for root in roots {
            if !self.contains(root) {
                return Err(DependencyError::UnknownRoot { id: root.clone() });
            }
        }

        let mut included = BTreeSet::new();
        let mut queue: VecDeque<PluginId> = roots.iter().cloned().collect();
        let mut optional_unavailable = Vec::new();

        while let Some(id) = queue.pop_front() {
            if !included.insert(id.clone()) {
                continue;
            }
            let metadata = self
                .plugins
                .get(&id)
                .expect("included nodes always come from the graph");
            for dependency in sorted_dependencies(&metadata.dependencies) {
                match self.plugins.get(&dependency.id) {
                    Some(dependency_metadata)
                        if dependency.requirement.matches(&dependency_metadata.version) =>
                    {
                        if dependency.optional && !options.include_optional {
                            optional_unavailable.push(OptionalDependencyNote {
                                dependent: id.clone(),
                                dependency: dependency.id.clone(),
                                requirement: dependency.requirement.clone(),
                                found_version: Some(dependency_metadata.version.clone()),
                            });
                        } else {
                            queue.push_back(dependency.id.clone());
                        }
                    }
                    Some(dependency_metadata) => {
                        if dependency.optional && !options.strict_optional_versions {
                            optional_unavailable.push(OptionalDependencyNote {
                                dependent: id.clone(),
                                dependency: dependency.id.clone(),
                                requirement: dependency.requirement.clone(),
                                found_version: Some(dependency_metadata.version.clone()),
                            });
                        } else {
                            return Err(DependencyError::IncompatibleDependency {
                                dependent: id,
                                dependency: dependency.id.clone(),
                                requirement: dependency.requirement.clone(),
                                found_version: dependency_metadata.version.clone(),
                            });
                        }
                    }
                    None => {
                        if dependency.optional {
                            optional_unavailable.push(OptionalDependencyNote {
                                dependent: id.clone(),
                                dependency: dependency.id.clone(),
                                requirement: dependency.requirement.clone(),
                                found_version: None,
                            });
                        } else {
                            return Err(DependencyError::MissingDependency {
                                dependent: id,
                                dependency: dependency.id.clone(),
                                requirement: dependency.requirement.clone(),
                            });
                        }
                    }
                }
            }
        }

        let order = self.topological_order(&included)?;
        Ok(Resolution {
            order,
            optional_unavailable,
        })
    }

    fn topological_order(
        &self,
        included: &BTreeSet<PluginId>,
    ) -> Result<Vec<PluginId>, DependencyError> {
        let mut indegree: BTreeMap<PluginId, usize> =
            included.iter().map(|id| (id.clone(), 0usize)).collect();
        let mut dependents: BTreeMap<PluginId, BTreeSet<PluginId>> = BTreeMap::new();

        for id in included {
            let metadata = &self.plugins[id];
            // Count each dependency edge once even if a malformed descriptor
            // declared the same dependency twice.
            let unique_dependencies: BTreeSet<&PluginId> = metadata
                .dependencies
                .iter()
                .map(|dependency| &dependency.id)
                .filter(|dependency| included.contains(*dependency))
                .collect();
            for dependency in unique_dependencies {
                *indegree.get_mut(id).expect("node is in indegree map") += 1;
                dependents
                    .entry(dependency.clone())
                    .or_default()
                    .insert(id.clone());
            }
        }

        let mut ready: BTreeSet<PluginId> = indegree
            .iter()
            .filter_map(|(id, degree)| (*degree == 0).then_some(id.clone()))
            .collect();
        let mut order = Vec::with_capacity(included.len());

        while let Some(id) = ready.pop_first() {
            order.push(id.clone());
            if let Some(children) = dependents.get(&id) {
                for child in children {
                    let degree = indegree
                        .get_mut(child)
                        .expect("dependent is in indegree map");
                    *degree -= 1;
                    if *degree == 0 {
                        ready.insert(child.clone());
                    }
                }
            }
        }

        if order.len() != included.len() {
            let cycle = self.find_cycle(included, &indegree);
            return Err(DependencyError::CircularDependency { cycle });
        }
        Ok(order)
    }

    fn find_cycle(
        &self,
        included: &BTreeSet<PluginId>,
        indegree: &BTreeMap<PluginId, usize>,
    ) -> Vec<PluginId> {
        // Every node still in the graph has at least one dependency also left
        // over. Walk dependencies until a node repeats; the repeated segment is
        // a real cycle.
        let Some(start) = indegree
            .iter()
            .find_map(|(id, degree)| (*degree > 0).then_some(id.clone()))
        else {
            return Vec::new();
        };
        let mut path = Vec::new();
        let mut positions: BTreeMap<PluginId, usize> = BTreeMap::new();
        let mut current = start;
        loop {
            if let Some(position) = positions.get(&current).copied() {
                return path[position..].to_vec();
            }
            positions.insert(current.clone(), path.len());
            path.push(current.clone());
            let metadata = &self.plugins[&current];
            let next = metadata
                .dependencies
                .iter()
                .map(|dependency| dependency.id.clone())
                .filter(|id| included.contains(id) && indegree.get(id).copied().unwrap_or(0) > 0)
                .min();
            match next {
                Some(next) => current = next,
                None => return path,
            }
        }
    }
}

/// Sorts dependencies by identifier so error reporting and traversal are
/// deterministic regardless of declaration order.
fn sorted_dependencies(dependencies: &[DependencySpec]) -> Vec<&DependencySpec> {
    let mut sorted: Vec<&DependencySpec> = dependencies.iter().collect();
    sorted.sort_by(|left, right| left.id.cmp(&right.id));
    sorted
}

/// Dependency graph or resolution failure.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum DependencyError {
    /// Two metadata entries used the same identifier.
    DuplicatePlugin {
        /// Duplicated identifier.
        id: PluginId,
    },
    /// A requested root was not present in the graph.
    UnknownRoot {
        /// Missing root.
        id: PluginId,
    },
    /// A required dependency was absent.
    MissingDependency {
        /// Plugin declaring the dependency.
        dependent: PluginId,
        /// Missing dependency.
        dependency: PluginId,
        /// Required range.
        requirement: VersionReq,
    },
    /// A dependency was present with an incompatible version.
    IncompatibleDependency {
        /// Plugin declaring the dependency.
        dependent: PluginId,
        /// Dependency identifier.
        dependency: PluginId,
        /// Required range.
        requirement: VersionReq,
        /// Version found in the graph.
        found_version: Version,
    },
    /// Dependencies formed a cycle.
    CircularDependency {
        /// One deterministic cycle, without a repeated closing node.
        cycle: Vec<PluginId>,
    },
}

impl fmt::Display for DependencyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicatePlugin { id } => write!(f, "plugin {id} appears more than once"),
            Self::UnknownRoot { id } => write!(f, "plugin {id} is not available"),
            Self::MissingDependency {
                dependent,
                dependency,
                requirement,
            } => write!(
                f,
                "plugin {dependent} requires {dependency} {requirement}, which is unavailable"
            ),
            Self::IncompatibleDependency {
                dependent,
                dependency,
                requirement,
                found_version,
            } => write!(
                f,
                "plugin {dependent} requires {dependency} {requirement}, but version {found_version} is available"
            ),
            Self::CircularDependency { cycle } => {
                f.write_str("circular plugin dependencies: ")?;
                for (index, id) in cycle.iter().enumerate() {
                    if index != 0 {
                        f.write_str(" -> ")?;
                    }
                    write!(f, "{id}")?;
                }
                if let Some(first) = cycle.first() {
                    write!(f, " -> {first}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for DependencyError {}

#[cfg(test)]
mod tests {
    use super::*;
    use rcpl_metadata::DependencySpec;

    fn plugin(id: &str, version: &str, dependencies: &[(&str, &str, bool)]) -> PluginMetadata {
        let mut metadata = PluginMetadata::new(
            PluginId::new(id).unwrap(),
            id,
            Version::parse(version).unwrap(),
        );
        for (dependency, requirement, optional) in dependencies {
            metadata
                .add_dependency(DependencySpec::parse(dependency, requirement, *optional).unwrap());
        }
        metadata
    }

    fn graph(plugins: Vec<PluginMetadata>) -> DependencyGraph {
        DependencyGraph::from_plugins(plugins).unwrap()
    }

    fn ids(resolution: &Resolution) -> Vec<&str> {
        resolution.order.iter().map(PluginId::as_str).collect()
    }

    #[test]
    fn dependencies_come_before_dependents() {
        let graph = graph(vec![
            plugin("app", "1.0.0", &[("library", "^1", false)]),
            plugin("library", "1.0.0", &[("base", "^1", false)]),
            plugin("base", "1.0.0", &[]),
        ]);
        let resolution = graph
            .resolve_one(
                &PluginId::new("app").unwrap(),
                &ResolutionOptions::default(),
            )
            .unwrap();
        assert_eq!(ids(&resolution), ["base", "library", "app"]);
    }

    #[test]
    fn optional_missing_dependency_is_reported_not_fatal() {
        let graph = graph(vec![plugin("app", "1.0.0", &[("extra", "^1", true)])]);
        let resolution = graph.resolve_all(&ResolutionOptions::default()).unwrap();
        assert_eq!(ids(&resolution), ["app"]);
        assert_eq!(resolution.optional_unavailable.len(), 1);
        assert_eq!(
            resolution.optional_unavailable[0].dependency.as_str(),
            "extra"
        );
    }

    #[test]
    fn optional_present_dependency_is_included() {
        let graph = graph(vec![
            plugin("app", "1.0.0", &[("extra", "^1", true)]),
            plugin("extra", "1.2.0", &[]),
        ]);
        let resolution = graph.resolve_all(&ResolutionOptions::default()).unwrap();
        assert_eq!(ids(&resolution), ["extra", "app"]);
    }

    #[test]
    fn missing_required_dependency_fails() {
        let graph = graph(vec![plugin("app", "1.0.0", &[("library", "^1", false)])]);
        let error = graph
            .resolve_all(&ResolutionOptions::default())
            .unwrap_err();
        assert!(matches!(error, DependencyError::MissingDependency { .. }));
    }

    #[test]
    fn incompatible_dependency_fails() {
        let graph = graph(vec![
            plugin("app", "1.0.0", &[("library", "^2", false)]),
            plugin("library", "1.5.0", &[]),
        ]);
        let error = graph
            .resolve_all(&ResolutionOptions::default())
            .unwrap_err();
        assert!(matches!(
            error,
            DependencyError::IncompatibleDependency { .. }
        ));
    }

    #[test]
    fn cycles_are_detected_with_a_path() {
        let graph = graph(vec![
            plugin("a", "1.0.0", &[("b", "^1", false)]),
            plugin("b", "1.0.0", &[("c", "^1", false)]),
            plugin("c", "1.0.0", &[("a", "^1", false)]),
        ]);
        let error = graph
            .resolve_all(&ResolutionOptions::default())
            .unwrap_err();
        match error {
            DependencyError::CircularDependency { cycle } => {
                assert!(!cycle.is_empty());
                let mut sorted: Vec<&str> = cycle.iter().map(PluginId::as_str).collect();
                sorted.sort_unstable();
                assert_eq!(sorted, ["a", "b", "c"]);
            }
            other => panic!("expected cycle, got {other:?}"),
        }
    }

    #[test]
    fn duplicate_plugins_are_rejected_without_replacing_the_first() {
        let mut graph = DependencyGraph::new();
        graph.insert(plugin("a", "1.0.0", &[])).unwrap();
        let error = graph.insert(plugin("a", "2.0.0", &[])).unwrap_err();
        assert!(matches!(error, DependencyError::DuplicatePlugin { .. }));
        assert_eq!(
            graph
                .get(&PluginId::new("a").unwrap())
                .unwrap()
                .version
                .to_string(),
            "1.0.0"
        );
    }

    #[test]
    fn duplicate_dependency_declarations_do_not_create_a_false_cycle() {
        let mut app = plugin("app", "1.0.0", &[("library", "^1", false)]);
        app.dependencies
            .push(DependencySpec::parse("library", "^1", false).unwrap());
        let graph = graph(vec![app, plugin("library", "1.0.0", &[])]);
        let resolution = graph.resolve_all(&ResolutionOptions::default()).unwrap();
        assert_eq!(ids(&resolution), ["library", "app"]);
    }

    #[test]
    fn resolving_a_subset_omits_unrelated_plugins() {
        let graph = graph(vec![
            plugin("app", "1.0.0", &[("library", "^1", false)]),
            plugin("library", "1.0.0", &[]),
            plugin("unrelated", "1.0.0", &[]),
        ]);
        let resolution = graph
            .resolve_one(
                &PluginId::new("app").unwrap(),
                &ResolutionOptions::default(),
            )
            .unwrap();
        assert_eq!(ids(&resolution), ["library", "app"]);
    }

    #[test]
    fn order_is_deterministic_for_independent_plugins() {
        let graph = graph(vec![
            plugin("z", "1.0.0", &[]),
            plugin("a", "1.0.0", &[]),
            plugin("m", "1.0.0", &[]),
        ]);
        let first = graph.resolve_all(&ResolutionOptions::default()).unwrap();
        let second = graph.resolve_all(&ResolutionOptions::default()).unwrap();
        assert_eq!(first.order, second.order);
        assert_eq!(ids(&first), ["a", "m", "z"]);
    }

    #[test]
    fn resolves_many_independent_plugins() {
        const PLUGINS: usize = 4_096;
        let plugins = (0..PLUGINS)
            .map(|index| plugin(&format!("stress.plugin.{index:04}"), "1.0.0", &[]))
            .collect();
        let graph = graph(plugins);

        let resolution = graph.resolve_all(&ResolutionOptions::default()).unwrap();

        assert_eq!(resolution.order.len(), PLUGINS);
        assert_eq!(
            resolution.order.first().unwrap().as_str(),
            "stress.plugin.0000"
        );
        assert_eq!(
            resolution.order.last().unwrap().as_str(),
            format!("stress.plugin.{:04}", PLUGINS - 1)
        );
    }

    #[test]
    fn resolves_deep_dependency_chain_without_recursive_traversal() {
        const DEPTH: usize = 4_096;
        let plugins = (0..DEPTH)
            .map(|index| {
                let mut metadata = PluginMetadata::new(
                    PluginId::new(format!("stress.chain.{index:04}")).unwrap(),
                    format!("Stress plugin {index}"),
                    Version::parse("1.0.0").unwrap(),
                );
                if index > 0 {
                    let dependency = format!("stress.chain.{:04}", index - 1);
                    metadata
                        .add_dependency(DependencySpec::parse(&dependency, "^1", false).unwrap());
                }
                metadata
            })
            .collect();
        let graph = graph(plugins);
        let root = PluginId::new(format!("stress.chain.{:04}", DEPTH - 1)).unwrap();

        let resolution = graph
            .resolve_one(&root, &ResolutionOptions::default())
            .unwrap();

        assert_eq!(resolution.order.len(), DEPTH);
        assert_eq!(
            resolution.order.first().unwrap().as_str(),
            "stress.chain.0000"
        );
        assert_eq!(resolution.order.last(), Some(&root));
    }

    #[test]
    fn resolution_is_deterministic_and_bounded_for_a_broad_graph() {
        const PLUGINS: usize = 2_048;

        let make_graph = |reverse_plugins: bool, reverse_dependencies: bool| {
            let mut indexes: Vec<usize> = (0..PLUGINS).collect();
            if reverse_plugins {
                indexes.reverse();
            }
            let plugins = indexes
                .into_iter()
                .map(|index| {
                    let mut metadata = PluginMetadata::new(
                        PluginId::new(format!("stress.broad.{index:04}")).unwrap(),
                        format!("Broad graph plugin {index}"),
                        Version::parse("1.0.0").unwrap(),
                    );
                    let mut dependencies: Vec<usize> = (index.saturating_sub(3)..index).collect();
                    if reverse_dependencies {
                        dependencies.reverse();
                    }
                    for dependency in dependencies {
                        let id = format!("stress.broad.{dependency:04}");
                        metadata.add_dependency(DependencySpec::parse(&id, "^1", false).unwrap());
                    }
                    metadata
                })
                .collect();
            graph(plugins)
        };

        let forward = make_graph(false, false);
        let permuted = make_graph(true, true);
        let first = forward.resolve_all(&ResolutionOptions::default()).unwrap();
        let second = permuted.resolve_all(&ResolutionOptions::default()).unwrap();

        assert_eq!(first.order, second.order);
        assert_eq!(first.order.len(), PLUGINS);
        assert!(first.optional_unavailable.is_empty());
        assert_eq!(first.order.first().unwrap().as_str(), "stress.broad.0000");
        assert_eq!(
            first.order.last().unwrap().as_str(),
            format!("stress.broad.{:04}", PLUGINS - 1)
        );
    }

    #[test]
    fn strict_optional_versions_can_turn_a_note_into_an_error() {
        let graph = graph(vec![
            plugin("app", "1.0.0", &[("extra", "^2", true)]),
            plugin("extra", "1.0.0", &[]),
        ]);
        let options = ResolutionOptions {
            strict_optional_versions: true,
            ..ResolutionOptions::default()
        };
        assert!(matches!(
            graph.resolve_all(&options),
            Err(DependencyError::IncompatibleDependency { .. })
        ));
    }
}
