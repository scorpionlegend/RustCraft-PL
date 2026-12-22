use crate::state::FailureStage;
use rcpl_abi::{
    log_level, status, AbiVersion, HostApi, HostEventFn, HostLogFn, RcplError, RcplStatus, RcplStr,
    ABI_VERSION,
};
use rcpl_metadata::PluginId;
use std::ffi::c_void;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::Arc;

/// Log level passed from a plugin to the host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum LogLevel {
    /// Fine-grained tracing.
    Trace,
    /// Developer diagnostics.
    Debug,
    /// Normal information.
    Info,
    /// Recoverable problem.
    Warn,
    /// Serious failure.
    Error,
    /// A level added by a newer ABI revision.
    Unknown(u32),
}

impl LogLevel {
    /// Converts a raw ABI level.
    pub const fn from_raw(raw: u32) -> Self {
        match raw {
            log_level::TRACE => Self::Trace,
            log_level::DEBUG => Self::Debug,
            log_level::INFO => Self::Info,
            log_level::WARN => Self::Warn,
            log_level::ERROR => Self::Error,
            other => Self::Unknown(other),
        }
    }
}

/// Stable category of a lifecycle event.
///
/// Numeric codes and string names are part of the host API contract. New kinds
/// use new values; existing values are never reinterpreted.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum PluginEventKind {
    /// A library was inspected and registered.
    Discovered = 1,
    /// A plugin was enabled.
    Enabled = 2,
    /// A plugin was disabled.
    Disabled = 3,
    /// Library loading began.
    Loading = 4,
    /// Initialization succeeded.
    Loaded = 5,
    /// Activation began.
    Starting = 6,
    /// The plugin is active.
    Started = 7,
    /// Deactivation began.
    Stopping = 8,
    /// The plugin stopped successfully.
    Stopped = 9,
    /// Unloading began.
    Unloading = 10,
    /// The plugin instance and library were released.
    Unloaded = 11,
    /// A failed plugin record was recovered for another attempt.
    Recovered = 12,
    /// An operation failed.
    Failed = 13,
}

impl PluginEventKind {
    /// Returns the stable numeric event code.
    pub const fn code(self) -> u32 {
        self as u32
    }

    /// Returns the stable string identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
            Self::Loading => "loading",
            Self::Loaded => "loaded",
            Self::Starting => "starting",
            Self::Started => "started",
            Self::Stopping => "stopping",
            Self::Stopped => "stopped",
            Self::Unloading => "unloading",
            Self::Unloaded => "unloaded",
            Self::Recovered => "recovered",
            Self::Failed => "failed",
        }
    }
}

impl fmt::Display for PluginEventKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Identity and native artifact context for a lifecycle event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginContext {
    plugin_id: PluginId,
    library_path: PathBuf,
    abi_version: AbiVersion,
}

impl PluginContext {
    pub(crate) fn new(plugin_id: PluginId, library_path: PathBuf, abi_version: AbiVersion) -> Self {
        Self {
            plugin_id,
            library_path,
            abi_version,
        }
    }

    /// Returns the plugin identifier.
    pub fn plugin_id(&self) -> &PluginId {
        &self.plugin_id
    }

    /// Returns the canonical native library path.
    pub fn library_path(&self) -> &std::path::Path {
        &self.library_path
    }

    /// Returns the ABI version declared by the plugin.
    pub fn abi_version(&self) -> AbiVersion {
        self.abi_version
    }
}

/// Failure detail attached to a `Failed` lifecycle event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginEventFailure {
    stage: FailureStage,
    message: String,
}

impl PluginEventFailure {
    /// Returns the failing lifecycle stage.
    pub fn stage(&self) -> FailureStage {
        self.stage
    }

    /// Returns the diagnostic message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Opaque identifier grouping events from one lifecycle sequence.
///
/// IDs are unique within a manager's lifetime and are not globally unique
/// across processes or restarts.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CorrelationId(u64);

impl CorrelationId {
    pub(crate) const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw identifier for logging.
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for CorrelationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Structured event emitted by the plugin manager.
///
/// Hosts receive these through [`HostServices::event`]. They are separate from
/// arbitrary plugin-emitted events, which arrive through
/// [`HostServices::plugin_event`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginEvent {
    kind: PluginEventKind,
    context: PluginContext,
    failure: Option<PluginEventFailure>,
    correlation_id: Option<CorrelationId>,
}

impl PluginEvent {
    pub(crate) fn new(
        kind: PluginEventKind,
        context: PluginContext,
        correlation_id: Option<CorrelationId>,
    ) -> Self {
        Self {
            kind,
            context,
            failure: None,
            correlation_id,
        }
    }

    pub(crate) fn failed(
        context: PluginContext,
        stage: FailureStage,
        message: impl Into<String>,
        correlation_id: Option<CorrelationId>,
    ) -> Self {
        Self {
            kind: PluginEventKind::Failed,
            context,
            failure: Some(PluginEventFailure {
                stage,
                message: message.into(),
            }),
            correlation_id,
        }
    }

    /// Returns the stable event kind.
    pub fn kind(&self) -> PluginEventKind {
        self.kind
    }

    /// Returns the plugin context.
    pub fn context(&self) -> &PluginContext {
        &self.context
    }

    /// Returns failure detail for a `Failed` event.
    pub fn failure(&self) -> Option<&PluginEventFailure> {
        self.failure.as_ref()
    }

    /// Returns the optional lifecycle-sequence correlation ID.
    pub fn correlation_id(&self) -> Option<CorrelationId> {
        self.correlation_id
    }
}

/// Failure to acquire a host-defined service.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct HostServiceError {
    /// ABI status code.
    pub status: RcplStatus,
    /// Human-readable detail.
    pub message: String,
}

impl HostServiceError {
    /// Creates an error.
    pub fn new(status: RcplStatus, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    /// Creates a "not supported" error.
    pub fn not_supported() -> Self {
        Self::new(
            status::NOT_SUPPORTED,
            "host does not provide service lookup",
        )
    }
}

impl fmt::Display for HostServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "host service error ({}): {}", self.status, self.message)
    }
}

impl std::error::Error for HostServiceError {}

/// Host-side integration points used by RCPL.
///
/// Every method has a safe default, so a host can implement only what it
/// needs. Callbacks may be invoked from plugin threads; implementations must be
/// thread-safe. String arguments are borrowed for the call, so copy anything
/// retained. Panics are caught at the ABI bridge, but implementations should
/// not rely on that and should not panic.
///
/// ```
/// use rcpl_runtime::{HostServices, LogLevel, PluginEvent};
/// use std::sync::Arc;
///
/// struct MyHost;
///
/// impl HostServices for MyHost {
///     fn log(&self, level: LogLevel, message: &str) {
///         eprintln!("[{level:?}] {message}");
///     }
///
///     fn event(&self, event: &PluginEvent) {
///         println!("[{}] {:?}", event.kind(), event.context().plugin_id());
///         if let Some(failure) = event.failure() {
///             eprintln!("{}: {}", failure.stage(), failure.message());
///         }
///     }
/// }
///
/// let host: Arc<dyn HostServices> = Arc::new(MyHost);
/// host.log(LogLevel::Info, "host is ready");
/// ```
pub trait HostServices: Send + Sync + 'static {
    /// Receives plugin log messages.
    fn log(&self, level: LogLevel, message: &str) {
        let _ = (level, message);
    }

    /// Receives plugin manager lifecycle events.
    fn event(&self, event: &PluginEvent) {
        let _ = event;
    }

    /// Receives application-defined events emitted by a plugin.
    fn plugin_event(&self, event: &str, payload: &str) {
        let _ = (event, payload);
    }

    /// Receives an application-defined event with the emitting plugin's
    /// identity and library context.
    ///
    /// The default preserves compatibility with hosts that only implement
    /// [`HostServices::plugin_event`].
    fn plugin_event_from(&self, context: &PluginContext, event: &str, payload: &str) {
        let _ = context;
        self.plugin_event(event, payload);
    }

    /// Looks up a host-defined service by name.
    ///
    /// The returned pointer is opaque, remains owned by the host, and is passed
    /// back to [`HostServices::release_service`].
    fn acquire_service(&self, name: &str) -> Result<*mut c_void, HostServiceError> {
        let _ = name;
        Err(HostServiceError::not_supported())
    }

    /// Releases a service previously returned by `acquire_service`.
    fn release_service(&self, service: *mut c_void) {
        let _ = service;
    }
}

/// Host services that ignore all events and provide no services.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopHostServices;

impl HostServices for NoopHostServices {}

/// Internal bridge between the C ABI callbacks and host services.
pub(crate) struct HostRuntime {
    services: Arc<dyn HostServices>,
    plugin_context: Option<PluginContext>,
}

impl HostRuntime {
    pub(crate) fn new(services: Arc<dyn HostServices>) -> Arc<Self> {
        Arc::new(Self {
            services,
            plugin_context: None,
        })
    }

    pub(crate) fn for_plugin(&self, context: PluginContext) -> Arc<Self> {
        Arc::new(Self {
            services: self.services.clone(),
            plugin_context: Some(context),
        })
    }

    pub(crate) fn emit(&self, event: &PluginEvent) {
        let _ = catch_unwind(AssertUnwindSafe(|| self.services.event(event)));
    }

    /// Builds the ABI table. The caller must keep this `Arc` alive for as long
    /// as the table can be used by a plugin.
    pub(crate) fn host_api(self: &Arc<Self>) -> HostApi {
        HostApi::new(
            ABI_VERSION,
            Arc::as_ptr(self).cast_mut().cast::<c_void>(),
            Some(host_log as HostLogFn),
            Some(host_emit_event as HostEventFn),
            Some(host_acquire_service),
            Some(host_release_service),
        )
    }
}

unsafe fn write_error(error: *mut RcplError, code: RcplStatus, message: &str) {
    if !error.is_null() {
        // SAFETY: the caller supplied a writable error slot by ABI contract.
        unsafe { *error = RcplError::new(code) };
        // SAFETY: same as above.
        unsafe { (&mut *error).set(code, message) };
    }
}

extern "C" fn host_log(host: *mut c_void, level: u32, message: RcplStr) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if host.is_null() {
            return;
        }
        // SAFETY: non-null host context is an Arc<HostRuntime> pointer supplied
        // by host_api and kept alive while the plugin is loaded.
        let runtime = unsafe { &*(host as *const HostRuntime) };
        // SAFETY: the plugin must supply a valid string for the call duration.
        let message = unsafe { message.as_str() }.unwrap_or("<invalid UTF-8 plugin log message>");
        runtime.services.log(LogLevel::from_raw(level), message);
    }));
}

extern "C" fn host_emit_event(host: *mut c_void, event: RcplStr, payload: RcplStr) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if host.is_null() {
            return;
        }
        // SAFETY: see host_log.
        let runtime = unsafe { &*(host as *const HostRuntime) };
        // SAFETY: the plugin must supply valid strings for the call duration.
        let event = unsafe { event.as_str() }.unwrap_or("<invalid event name>");
        // SAFETY: same as above.
        let payload = unsafe { payload.as_str() }.unwrap_or("<invalid event payload>");
        if let Some(context) = &runtime.plugin_context {
            runtime.services.plugin_event_from(context, event, payload);
        } else {
            runtime.services.plugin_event(event, payload);
        }
    }));
}

extern "C" fn host_acquire_service(
    host: *mut c_void,
    name: RcplStr,
    out_service: *mut *mut c_void,
    error: *mut RcplError,
) -> RcplStatus {
    catch_unwind(AssertUnwindSafe(|| {
        if out_service.is_null() {
            // SAFETY: null is allowed; write_error checks the error pointer.
            unsafe { write_error(error, status::INVALID_ARGUMENT, "out_service is null") };
            return status::INVALID_ARGUMENT;
        }
        // SAFETY: the host guarantees a writable out pointer.
        unsafe { *out_service = std::ptr::null_mut() };
        if host.is_null() {
            // SAFETY: write_error checks null.
            unsafe { write_error(error, status::INVALID_ARGUMENT, "host context is null") };
            return status::INVALID_ARGUMENT;
        }
        // SAFETY: see host_log.
        let runtime = unsafe { &*(host as *const HostRuntime) };
        // SAFETY: the plugin must supply a valid string for the call duration.
        let Ok(name) = (unsafe { name.as_str() }) else {
            // SAFETY: write_error checks null.
            unsafe { write_error(error, status::INVALID_ARGUMENT, "service name is invalid") };
            return status::INVALID_ARGUMENT;
        };
        match runtime.services.acquire_service(name) {
            Ok(service) if service.is_null() => {
                // SAFETY: write_error checks null.
                unsafe {
                    write_error(
                        error,
                        status::INTERNAL,
                        "host returned a null service pointer",
                    )
                };
                status::INTERNAL
            }
            Ok(service) => {
                // SAFETY: the host guarantees a writable out pointer.
                unsafe { *out_service = service };
                status::OK
            }
            Err(service_error) => {
                let code = if service_error.status == status::OK {
                    status::INTERNAL
                } else {
                    service_error.status
                };
                // SAFETY: write_error checks null.
                unsafe { write_error(error, code, &service_error.message) };
                code
            }
        }
    }))
    .unwrap_or_else(|_| {
        // SAFETY: write_error checks null. A panic in host services is caught
        // before it can unwind through the extern "C" boundary.
        unsafe { write_error(error, status::PANIC, "host service callback panicked") };
        status::PANIC
    })
}

extern "C" fn host_release_service(host: *mut c_void, service: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if host.is_null() {
            return;
        }
        // SAFETY: see host_log.
        let runtime = unsafe { &*(host as *const HostRuntime) };
        runtime.services.release_service(service);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct TestServices {
        logs: Mutex<Vec<String>>,
        events: Mutex<Vec<String>>,
        contextual_events: Mutex<Vec<String>>,
    }

    impl HostServices for TestServices {
        fn log(&self, _level: LogLevel, message: &str) {
            self.logs.lock().unwrap().push(message.to_owned());
        }

        fn plugin_event(&self, event: &str, payload: &str) {
            self.events
                .lock()
                .unwrap()
                .push(format!("{event}:{payload}"));
        }

        fn plugin_event_from(&self, context: &PluginContext, event: &str, payload: &str) {
            self.contextual_events
                .lock()
                .unwrap()
                .push(format!("{}:{event}:{payload}", context.plugin_id()));
        }
    }

    #[test]
    fn abi_callbacks_reach_host_services() {
        let services = Arc::new(TestServices::default());
        let runtime = HostRuntime::new(services.clone());
        let api = runtime.host_api();
        let log = api.log.unwrap();
        log(
            api.host_context,
            log_level::INFO,
            RcplStr::from_static("hello"),
        );
        let emit = api.emit_event.unwrap();
        emit(
            api.host_context,
            RcplStr::from_static("demo"),
            RcplStr::from_static("payload"),
        );
        assert_eq!(services.logs.lock().unwrap().as_slice(), ["hello"]);
        assert_eq!(services.events.lock().unwrap().as_slice(), ["demo:payload"]);
    }

    #[test]
    fn abi_plugin_events_include_emitter_context_for_contextual_hosts() {
        let services = Arc::new(TestServices::default());
        let base = HostRuntime::new(services.clone());
        let context = PluginContext::new(
            PluginId::new("com.example.contextual").unwrap(),
            PathBuf::from("plugin.dll"),
            ABI_VERSION,
        );
        let runtime = base.for_plugin(context);
        let api = runtime.host_api();
        api.emit_event.unwrap()(
            api.host_context,
            RcplStr::from_static("ready"),
            RcplStr::from_static("yes"),
        );
        assert_eq!(
            services.contextual_events.lock().unwrap().as_slice(),
            ["com.example.contextual:ready:yes"]
        );
        assert!(services.events.lock().unwrap().is_empty());
    }

    #[test]
    fn event_kind_codes_and_names_are_stable() {
        assert_eq!(PluginEventKind::Discovered.code(), 1);
        assert_eq!(PluginEventKind::Discovered.as_str(), "discovered");
        assert_eq!(PluginEventKind::Unloaded.code(), 11);
        assert_eq!(PluginEventKind::Recovered.code(), 12);
        assert_eq!(PluginEventKind::Failed.code(), 13);
        assert_eq!(PluginEventKind::Failed.as_str(), "failed");
    }

    #[test]
    fn host_services_trait_object_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Arc<dyn HostServices>>();
    }

    #[test]
    fn host_callbacks_are_safe_from_multiple_threads() {
        let services = Arc::new(TestServices::default());
        let runtime = HostRuntime::new(services.clone());
        let api = runtime.host_api();
        let context = api.host_context as usize;
        let log = api.log.unwrap();
        let mut threads = Vec::new();
        for _ in 0..4 {
            threads.push(std::thread::spawn(move || {
                for _ in 0..100 {
                    log(
                        context as *mut c_void,
                        log_level::INFO,
                        RcplStr::from_static("threaded"),
                    );
                }
            }));
        }
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(services.logs.lock().unwrap().len(), 400);
    }

    #[test]
    fn panicking_host_callback_is_contained() {
        struct PanicServices;
        impl HostServices for PanicServices {
            fn log(&self, _level: LogLevel, _message: &str) {
                panic!("host logger panic");
            }
        }
        let runtime = HostRuntime::new(Arc::new(PanicServices));
        let api = runtime.host_api();
        let log = api.log.unwrap();
        // If the bridge failed to catch the panic, this test process would
        // abort rather than fail.
        log(
            api.host_context,
            log_level::INFO,
            RcplStr::from_static("hello"),
        );
    }
}
