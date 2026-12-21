use crate::state::{FailureStage, PluginState};
use rcpl_abi::{AbiCompatibility, AbiVersion, RcplError, RcplStatus};
use rcpl_dependencies::DependencyError;
use rcpl_loader::LoadError;
use rcpl_metadata::{MetadataError, PluginId};
use std::fmt;
use std::io::ErrorKind;
use std::path::PathBuf;

/// Manager operation that can be invalid for a plugin's current state.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum PluginAction {
    /// Load a plugin instance.
    Load,
    /// Activate a plugin instance.
    Start,
    /// Deactivate a plugin instance.
    Stop,
    /// Destroy an instance and unload its library.
    Unload,
    /// Disable a plugin.
    Disable,
    /// Enable a plugin.
    Enable,
    /// Resolve a host-defined symbol from a plugin.
    ResolveSymbol,
    /// Recover a plugin after a recorded failure.
    Recover,
}

impl fmt::Display for PluginAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Load => "load",
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Unload => "unload",
            Self::Disable => "disable",
            Self::Enable => "enable",
            Self::ResolveSymbol => "resolve a symbol from",
            Self::Recover => "recover",
        })
    }
}

/// Error returned by RCPL runtime operations.
///
/// Variants are structured for matching. Match on variants and their typed
/// fields; [`Display`](std::fmt::Display) text is diagnostic and may change.
/// Adding variants is a semver consideration; the enum is non-exhaustive so
/// newer minor versions can add them without breaking downstream matches.
/// Display bounds and escapes externally supplied reason text. The derived
/// `Debug` output preserves raw fields and paths; do not treat it as sanitized
/// output for logs that may be exposed to users or external systems.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The native library could not be opened or a symbol was missing.
    Loader(LoadError),
    /// The plugin requires an ABI the host cannot provide.
    AbiIncompatible {
        /// Library path.
        path: PathBuf,
        /// ABI version required by the plugin.
        plugin: AbiVersion,
        /// ABI version provided by the host.
        host: AbiVersion,
        /// Detailed comparison result.
        detail: AbiCompatibility,
    },
    /// The exported descriptor was malformed.
    InvalidDescriptor {
        /// Library path.
        path: PathBuf,
        /// Why it was rejected.
        reason: String,
    },
    /// A required lifecycle entry point was absent.
    MissingEntryPoint {
        /// Library path.
        path: PathBuf,
        /// Entry point field name.
        entry: &'static str,
    },
    /// Metadata in the descriptor or a host metadata source was invalid.
    InvalidMetadata {
        /// Library path.
        path: PathBuf,
        /// Metadata failure.
        source: Box<MetadataError>,
    },
    /// Dependency resolution or validation failed.
    Dependency(DependencyError),
    /// A required dependency exists but is not active.
    DependencyNotActive {
        /// Plugin being started.
        plugin: PluginId,
        /// Dependency that must be active.
        dependency: PluginId,
    },
    /// The host policy rejected a plugin.
    PolicyRejected {
        /// Plugin identifier.
        plugin: PluginId,
        /// Policy reason.
        reason: String,
    },
    /// The host checksum hook rejected an artifact.
    ChecksumRejected {
        /// Artifact path.
        path: PathBuf,
        /// Host-provided reason.
        reason: String,
    },
    /// The host signature hook rejected an artifact.
    SignatureRejected {
        /// Artifact path.
        path: PathBuf,
        /// Host-provided reason.
        reason: String,
    },
    /// A different library already uses the same identifier.
    DuplicatePlugin {
        /// Duplicated identifier.
        id: PluginId,
        /// Path already registered.
        existing_path: PathBuf,
        /// New conflicting path.
        incoming_path: PathBuf,
    },
    /// No plugin with this identifier is registered.
    UnknownPlugin {
        /// Requested identifier.
        id: PluginId,
    },
    /// The plugin is disabled.
    Disabled {
        /// Plugin identifier.
        id: PluginId,
    },
    /// A loaded plugin still depends on the plugin being unloaded.
    PluginInUse {
        /// Plugin being unloaded.
        id: PluginId,
        /// Loaded plugin that declares the dependency.
        dependent: PluginId,
    },
    /// The operation is invalid in the current state.
    InvalidState {
        /// Plugin identifier.
        id: PluginId,
        /// Requested action.
        action: PluginAction,
        /// Current state.
        state: PluginState,
    },
    /// A plugin entry point returned an error.
    PluginCall {
        /// Plugin identifier.
        id: PluginId,
        /// Lifecycle stage.
        stage: FailureStage,
        /// ABI status returned by the plugin.
        code: RcplStatus,
        /// Plugin-provided or synthesized detail.
        message: String,
    },
    /// The library at a registered path changed since discovery.
    MetadataChanged {
        /// Plugin identifier.
        id: PluginId,
        /// Library path.
        path: PathBuf,
    },
    /// The platform cannot represent the resolved symbol as a function pointer.
    Unsupported {
        /// Human-readable detail.
        message: String,
    },
    /// A symbol name contained an embedded NUL byte.
    InvalidSymbolName {
        /// Requested name.
        name: String,
    },
    /// A filesystem operation failed during discovery.
    Io {
        /// Affected path.
        path: PathBuf,
        /// Structured operating-system category.
        kind: ErrorKind,
        /// Operating-system detail.
        message: String,
    },
}

impl Error {
    pub(crate) fn plugin_call(
        id: PluginId,
        stage: FailureStage,
        code: RcplStatus,
        error: &RcplError,
    ) -> Self {
        let message = if error.message().is_empty() {
            format!("plugin returned status {code}")
        } else {
            error.message().to_owned()
        };
        Self::PluginCall {
            id,
            stage,
            code,
            message,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Loader(error) => error.fmt(f),
            Self::AbiIncompatible {
                path,
                plugin,
                host,
                detail,
            } => write!(
                f,
                "plugin '{}' uses incompatible ABI ({detail}; plugin {plugin}, host {host})",
                path.display()
            ),
            Self::InvalidDescriptor { path, reason } => {
                write!(f, "invalid plugin descriptor in '{}': ", path.display())?;
                write_diagnostic_text(f, reason, 512)
            }
            Self::MissingEntryPoint { path, entry } => write!(
                f,
                "plugin '{}' does not export entry point '{}'",
                path.display(),
                entry
            ),
            Self::InvalidMetadata { path, source } => {
                write!(
                    f,
                    "invalid plugin metadata in '{}': {source}",
                    path.display()
                )
            }
            Self::Dependency(error) => error.fmt(f),
            Self::DependencyNotActive { plugin, dependency } => write!(
                f,
                "plugin {plugin} requires {dependency} to be active first"
            ),
            Self::PolicyRejected { plugin, reason } => {
                write!(f, "host policy rejected plugin {plugin}: ")?;
                write_diagnostic_text(f, reason, 512)
            }
            Self::ChecksumRejected { path, reason } => {
                write!(
                    f,
                    "host checksum hook rejected artifact '{}': ",
                    path.display()
                )?;
                write_diagnostic_text(f, reason, 512)
            }
            Self::SignatureRejected { path, reason } => {
                write!(
                    f,
                    "host signature hook rejected artifact '{}': ",
                    path.display()
                )?;
                write_diagnostic_text(f, reason, 512)
            }
            Self::DuplicatePlugin {
                id,
                existing_path,
                incoming_path,
            } => write!(
                f,
                "plugin id {id} is already registered from '{}' (also found at '{}')",
                existing_path.display(),
                incoming_path.display()
            ),
            Self::UnknownPlugin { id } => write!(f, "plugin {id} is not registered"),
            Self::Disabled { id } => write!(f, "plugin {id} is disabled"),
            Self::PluginInUse { id, dependent } => write!(
                f,
                "cannot unload plugin {id}: loaded plugin {dependent} depends on it"
            ),
            Self::InvalidState { id, action, state } => {
                write!(f, "cannot {action} plugin {id} while it is {state}")
            }
            Self::PluginCall {
                id,
                stage,
                code,
                message,
            } => {
                write!(f, "plugin {id} failed during {stage} (status {code}): ")?;
                write_diagnostic_text(f, message, 512)
            }
            Self::MetadataChanged { id, path } => write!(
                f,
                "plugin {id} at '{}' changed since discovery; rescan before loading",
                path.display()
            ),
            Self::Unsupported { message } => write_diagnostic_text(f, message, 512),
            Self::InvalidSymbolName { name } => {
                f.write_str("symbol name ")?;
                write_diagnostic_text(f, name, 256)?;
                f.write_str(" contains an embedded NUL")
            }
            Self::Io {
                path,
                kind,
                message,
            } => {
                write!(f, "filesystem error at '{}' ({kind:?}): ", path.display())?;
                write_diagnostic_text(f, message, 512)
            }
        }
    }
}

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

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Loader(error) => Some(error),
            Self::Dependency(error) => Some(error),
            Self::InvalidMetadata { source, .. } => Some(source.as_ref()),
            _ => None,
        }
    }
}

impl From<LoadError> for Error {
    fn from(error: LoadError) -> Self {
        Self::Loader(error)
    }
}

impl From<DependencyError> for Error {
    fn from(error: DependencyError) -> Self {
        Self::Dependency(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_bounds_and_escapes_policy_reason() {
        let error = Error::PolicyRejected {
            plugin: PluginId::new("com.example.test").unwrap(),
            reason: format!("{}\ncredential-like-detail", "x".repeat(10_000)),
        };
        let display = error.to_string();

        assert!(display.len() < 600);
        assert!(display.ends_with('…'));
        assert!(!display.contains('\n'));
        assert!(!display.contains("credential-like-detail"));
    }
}
