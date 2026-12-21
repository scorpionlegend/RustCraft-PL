//! Optional successful-inspection cache.

use rcpl_abi::AbiVersion;
use rcpl_loader::FileIdentity;
use rcpl_metadata::{MetadataExtensions, PluginMetadata};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Configuration for the optional plugin inspection cache.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InspectionCacheConfig {
    /// Maximum cached inspections. Zero disables the cache.
    pub capacity: usize,
}

impl InspectionCacheConfig {
    /// Creates a cache configuration.
    pub const fn new(capacity: usize) -> Self {
        Self { capacity }
    }
}

impl Default for InspectionCacheConfig {
    fn default() -> Self {
        Self { capacity: 128 }
    }
}

/// Current inspection cache counters.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InspectionCacheStats {
    /// Cache lookups that found an entry.
    pub hits: u64,
    /// Cache lookups that missed.
    pub misses: u64,
    /// Current number of entries.
    pub entries: usize,
    /// Maximum entries.
    pub capacity: usize,
}

/// Owned metadata from one successful inspection.
#[derive(Clone, Debug)]
pub(crate) struct InspectionSnapshot {
    pub(crate) metadata: PluginMetadata,
    pub(crate) metadata_sources: Vec<String>,
    pub(crate) extensions: MetadataExtensions,
    pub(crate) abi_version: AbiVersion,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct CacheKey {
    path: PathBuf,
    identity: FileIdentity,
}

#[derive(Clone, Debug)]
struct CacheEntry {
    snapshot: InspectionSnapshot,
    last_used: u64,
}

/// Bounded least-recently-used cache of successful inspections.
pub(crate) struct InspectionCache {
    capacity: usize,
    entries: BTreeMap<CacheKey, CacheEntry>,
    tick: u64,
    hits: u64,
    misses: u64,
}

impl InspectionCache {
    pub(crate) fn new(config: InspectionCacheConfig) -> Self {
        Self {
            capacity: config.capacity,
            entries: BTreeMap::new(),
            tick: 0,
            hits: 0,
            misses: 0,
        }
    }

    pub(crate) fn get(
        &mut self,
        path: &Path,
        identity: FileIdentity,
    ) -> Option<InspectionSnapshot> {
        let key = CacheKey {
            path: path.to_path_buf(),
            identity,
        };
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        match self.entries.get_mut(&key) {
            Some(entry) => {
                entry.last_used = tick;
                self.hits += 1;
                Some(entry.snapshot.clone())
            }
            None => {
                self.misses += 1;
                None
            }
        }
    }

    pub(crate) fn insert(
        &mut self,
        path: PathBuf,
        identity: FileIdentity,
        snapshot: InspectionSnapshot,
    ) {
        if self.capacity == 0 {
            return;
        }
        let key = CacheKey { path, identity };
        self.tick = self.tick.wrapping_add(1);
        if !self.entries.contains_key(&key) && self.entries.len() >= self.capacity {
            if let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            {
                self.entries.remove(&oldest);
            }
        }
        self.entries.insert(
            key,
            CacheEntry {
                snapshot,
                last_used: self.tick,
            },
        );
    }

    pub(crate) fn stats(&self) -> InspectionCacheStats {
        InspectionCacheStats {
            hits: self.hits,
            misses: self.misses,
            entries: self.entries.len(),
            capacity: self.capacity,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}
