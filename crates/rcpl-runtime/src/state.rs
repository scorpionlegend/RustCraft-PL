use std::fmt;

/// Lifecycle state of a registered plugin.
///
/// A plugin can have a loaded native library while in a `Failed` state (for
/// example when `start` failed). The manager's loaded-plugin table is the
/// authoritative resource tracker; use [`crate::PluginManager::is_loaded`].
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PluginState {
    /// Metadata was inspected and the plugin was registered.
    Discovered,
    /// The native library is being opened and validated.
    Loading,
    /// The plugin instance was created and initialized.
    Loaded,
    /// The plugin's start entry point is running.
    Starting,
    /// The plugin is active.
    Active,
    /// The plugin's stop entry point is running.
    Stopping,
    /// The plugin stopped successfully but remains loaded.
    Stopped,
    /// The plugin instance is being destroyed and the library unloaded.
    Unloading,
    /// The library is no longer loaded. Metadata remains available.
    Unloaded,
    /// An operation failed. The message is diagnostic, not a machine code.
    Failed {
        /// Stage that failed.
        stage: FailureStage,
        /// Human-readable detail.
        message: String,
    },
}

impl PluginState {
    /// Returns whether the plugin is active.
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Active)
    }

    /// Returns whether the state normally implies a live plugin instance.
    ///
    /// A `Failed` state may also retain a live instance; consult the manager.
    pub fn is_lifecycle_loaded(&self) -> bool {
        matches!(
            self,
            Self::Loaded | Self::Starting | Self::Active | Self::Stopping | Self::Stopped
        )
    }
}

impl fmt::Display for PluginState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Discovered => f.write_str("discovered"),
            Self::Loading => f.write_str("loading"),
            Self::Loaded => f.write_str("loaded"),
            Self::Starting => f.write_str("starting"),
            Self::Active => f.write_str("active"),
            Self::Stopping => f.write_str("stopping"),
            Self::Stopped => f.write_str("stopped"),
            Self::Unloading => f.write_str("unloading"),
            Self::Unloaded => f.write_str("unloaded"),
            Self::Failed { stage, message } => write!(f, "failed during {stage}: {message}"),
        }
    }
}

/// Stage of plugin processing that can fail.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FailureStage {
    /// Library or descriptor inspection.
    Inspection,
    /// Host policy or ABI validation.
    Validation,
    /// Native library loading.
    Loading,
    /// Plugin instance initialization.
    Initialization,
    /// Plugin activation.
    Start,
    /// Plugin deactivation.
    Stop,
    /// Instance destruction or library unloading.
    Unload,
}

impl fmt::Display for FailureStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Inspection => "inspection",
            Self::Validation => "validation",
            Self::Loading => "loading",
            Self::Initialization => "initialization",
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Unload => "unload",
        })
    }
}
