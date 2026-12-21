use core::fmt;

/// The version of the RCPL plugin ABI.
///
/// Versioning follows these rules:
///
/// * A different `major` version is always incompatible.
/// * Within the same major version, a plugin built against an older or equal
///   `minor` version can run on a newer host.
/// * A plugin that requires a newer `minor` version than the host provides is
///   rejected.
/// * `patch` is informational and never used for compatibility decisions.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct AbiVersion {
    /// Breaking ABI generation.
    pub major: u32,
    /// Backwards-compatible additions.
    pub minor: u32,
    /// Informational fixes.
    pub patch: u32,
}

impl AbiVersion {
    /// Creates a version value.
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Returns whether this version can be used by a host at `host`.
    pub const fn is_compatible_with(self, host: Self) -> bool {
        self.major == host.major && self.minor <= host.minor
    }
}

impl fmt::Display for AbiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Result of comparing a plugin ABI version with a host ABI version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum AbiCompatibility {
    /// The plugin can run on the host.
    Compatible,
    /// The major ABI generations differ.
    MajorMismatch {
        /// ABI major supported by the host.
        host_major: u32,
        /// ABI major required by the plugin.
        plugin_major: u32,
    },
    /// The plugin needs a newer backwards-compatible ABI revision.
    PluginRequiresNewerMinor {
        /// ABI minor supported by the host.
        host_minor: u32,
        /// ABI minor required by the plugin.
        plugin_minor: u32,
    },
}

impl AbiCompatibility {
    /// Returns `true` only for [`AbiCompatibility::Compatible`].
    pub const fn is_compatible(self) -> bool {
        matches!(self, Self::Compatible)
    }
}

/// Compares a plugin's ABI version with the host's ABI version.
pub const fn check_abi_compatibility(plugin: AbiVersion, host: AbiVersion) -> AbiCompatibility {
    if plugin.major != host.major {
        return AbiCompatibility::MajorMismatch {
            host_major: host.major,
            plugin_major: plugin.major,
        };
    }
    if plugin.minor > host.minor {
        return AbiCompatibility::PluginRequiresNewerMinor {
            host_minor: host.minor,
            plugin_minor: plugin.minor,
        };
    }
    AbiCompatibility::Compatible
}

impl fmt::Display for AbiCompatibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compatible => f.write_str("compatible"),
            Self::MajorMismatch {
                host_major,
                plugin_major,
            } => write!(
                f,
                "ABI major mismatch: plugin requires {plugin_major}, host provides {host_major}"
            ),
            Self::PluginRequiresNewerMinor {
                host_minor,
                plugin_minor,
            } => write!(
                f,
                "plugin requires ABI minor {plugin_minor}, host provides {host_minor}"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatible_versions() {
        let host = AbiVersion::new(1, 4, 0);
        assert_eq!(
            check_abi_compatibility(AbiVersion::new(1, 2, 9), host),
            AbiCompatibility::Compatible
        );
        assert_eq!(
            check_abi_compatibility(AbiVersion::new(1, 4, 0), host),
            AbiCompatibility::Compatible
        );
    }

    #[test]
    fn newer_minor_is_rejected() {
        assert_eq!(
            check_abi_compatibility(AbiVersion::new(1, 5, 0), AbiVersion::new(1, 4, 0)),
            AbiCompatibility::PluginRequiresNewerMinor {
                host_minor: 4,
                plugin_minor: 5
            }
        );
    }

    #[test]
    fn major_mismatch_is_rejected() {
        assert!(matches!(
            check_abi_compatibility(AbiVersion::new(2, 0, 0), AbiVersion::new(1, 9, 0)),
            AbiCompatibility::MajorMismatch { .. }
        ));
    }
}
