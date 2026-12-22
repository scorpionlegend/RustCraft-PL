//! End-to-end tests that build real native plugin fixtures and load them
//! through the runtime.

use rcpl_runtime::{
    ActivationOptions, CorrelationId, DiscoveryPathResult, Error, FailureStage, HostServices,
    InspectionCacheConfig, LogLevel, MetadataOverlay, MetadataSource, MetadataSourceContext,
    MetadataSourceError, PluginAction, PluginArtifact, PluginCandidate, PluginEvent,
    PluginEventKind, PluginId, PluginManager, PluginPolicy, PluginState, PolicyError,
    RecoveryOutcome,
};
use std::ffi::CStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Default)]
struct CapturingHost {
    logs: Mutex<Vec<String>>,
    events: Mutex<Vec<(PluginEventKind, PluginId, Option<CorrelationId>)>>,
    plugin_events: Mutex<Vec<String>>,
}

impl HostServices for CapturingHost {
    fn log(&self, level: LogLevel, message: &str) {
        self.logs
            .lock()
            .unwrap()
            .push(format!("{level:?}:{message}"));
    }

    fn event(&self, event: &PluginEvent) {
        self.events.lock().unwrap().push((
            event.kind(),
            event.context().plugin_id().clone(),
            event.correlation_id(),
        ));
    }

    fn plugin_event(&self, event: &str, payload: &str) {
        self.plugin_events
            .lock()
            .unwrap()
            .push(format!("{event}:{payload}"));
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TestHostExtension {
    value: u32,
}

struct SidecarTestSource;

impl MetadataSource for SidecarTestSource {
    fn name(&self) -> &str {
        "test-sidecar"
    }

    fn load(
        &self,
        context: MetadataSourceContext<'_>,
    ) -> Result<Option<MetadataOverlay>, MetadataSourceError> {
        assert_eq!(context.descriptor_metadata.id, id("com.example.healthy"));
        assert!(context.library_path.is_file());
        let mut overlay = MetadataOverlay::default();
        overlay.capabilities.insert("test.sidecar".to_owned());
        overlay
            .extensions
            .insert("test.host", TestHostExtension { value: 42 });
        Ok(Some(overlay))
    }
}

struct RejectChecksumPolicy;

impl PluginPolicy for RejectChecksumPolicy {
    fn check(&self, _candidate: PluginCandidate<'_>) -> Result<(), PolicyError> {
        Ok(())
    }

    fn check_checksum(&self, artifact: &PluginArtifact<'_>) -> Result<(), PolicyError> {
        let bytes = artifact
            .read_bytes()
            .map_err(|error| PolicyError::new(error.to_string()))?;
        if bytes.is_empty() {
            return Err(PolicyError::new("artifact was empty"));
        }
        Err(PolicyError::new("checksum rejected by test policy"))
    }
}

struct RejectSignaturePolicy;

impl PluginPolicy for RejectSignaturePolicy {
    fn check(&self, _candidate: PluginCandidate<'_>) -> Result<(), PolicyError> {
        Ok(())
    }

    fn check_signature(&self, artifact: &PluginArtifact<'_>) -> Result<(), PolicyError> {
        let bytes = artifact
            .read_bytes()
            .map_err(|error| PolicyError::new(error.to_string()))?;
        if bytes.is_empty() {
            return Err(PolicyError::new("artifact was empty"));
        }
        Err(PolicyError::new("signature rejected by test policy"))
    }
}

struct RejectSignatureOnLoadPolicy {
    calls: AtomicUsize,
}

impl PluginPolicy for RejectSignatureOnLoadPolicy {
    fn check(&self, _candidate: PluginCandidate<'_>) -> Result<(), PolicyError> {
        Ok(())
    }

    fn check_signature(&self, _artifact: &PluginArtifact<'_>) -> Result<(), PolicyError> {
        if self.calls.fetch_add(1, Ordering::Relaxed) == 0 {
            Ok(())
        } else {
            Err(PolicyError::new("signature rejected on load"))
        }
    }
}

struct RejectAllPolicy;

impl PluginPolicy for RejectAllPolicy {
    fn check(&self, candidate: PluginCandidate<'_>) -> Result<(), PolicyError> {
        Err(PolicyError::new(format!(
            "rejecting {} at {}",
            candidate.metadata.id,
            candidate.path.display()
        )))
    }
}

struct Fixtures {
    directory: PathBuf,
    healthy: PathBuf,
    dependent: PathBuf,
    failing_init: PathBuf,
    failing_start: PathBuf,
    failing_stop: PathBuf,
    incompatible_abi: PathBuf,
    no_descriptor: PathBuf,
    abi_only: PathBuf,
    c_abi: PathBuf,
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

fn fixtures() -> &'static Fixtures {
    static FIXTURES: OnceLock<Fixtures> = OnceLock::new();
    FIXTURES.get_or_init(|| {
        let root = workspace_root();
        let target = root.join("target").join("test-plugin-fixtures");
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = Command::new(cargo)
            .current_dir(&root)
            .arg("build")
            .arg("--offline")
            .arg("--target-dir")
            .arg(&target)
            .args([
                "-p",
                "healthy-plugin",
                "-p",
                "dependent-plugin",
                "-p",
                "failing-init-plugin",
                "-p",
                "failing-start-plugin",
                "-p",
                "failing-stop-plugin",
                "-p",
                "incompatible-abi-plugin",
                "-p",
                "no-descriptor-plugin",
            ])
            .output()
            .expect("run cargo to build test plugins");
        assert!(
            output.status.success(),
            "building test plugin fixtures failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let c_abi_target = root.join("target").join("test-plugin-fixtures-c-abi");
        let c_abi_output =
            Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
                .current_dir(&root)
                .arg("build")
                .arg("--offline")
                .arg("--target-dir")
                .arg(&c_abi_target)
                .arg("-p")
                .arg("c-abi-plugin")
                .output()
                .expect("build C ABI test plugin");
        assert!(
            c_abi_output.status.success(),
            "building C ABI test plugin failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&c_abi_output.stdout),
            String::from_utf8_lossy(&c_abi_output.stderr)
        );
        let abi_target = root.join("target").join("test-plugin-fixtures-abi-only");
        let abi_output = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(&root)
            .arg("build")
            .arg("--offline")
            .arg("--target-dir")
            .arg(&abi_target)
            .arg("-p")
            .arg("abi-only-plugin")
            .output()
            .expect("build raw ABI test plugin");
        assert!(
            abi_output.status.success(),
            "building raw ABI test plugin failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&abi_output.stdout),
            String::from_utf8_lossy(&abi_output.stderr)
        );
        let directory = target.join("debug");
        let library = |name: &str| {
            let path = directory.join(rcpl_loader::library_file_name(name));
            assert!(path.is_file(), "missing fixture {}", path.display());
            path
        };
        // Remove this plugin's artifact from older fixture builds that shared
        // the directory before the raw ABI fixture was isolated.
        let _ = fs::remove_file(directory.join(rcpl_loader::library_file_name("abi_only_plugin")));
        // Keep the C-language fixture isolated from discovery tests as well.
        let _ = fs::remove_file(directory.join(rcpl_loader::library_file_name("c_abi_plugin")));
        let healthy = library("healthy_plugin");
        let dependent = library("dependent_plugin");
        let failing_init = library("failing_init_plugin");
        let failing_start = library("failing_start_plugin");
        let failing_stop = library("failing_stop_plugin");
        let incompatible_abi = library("incompatible_abi_plugin");
        let no_descriptor = library("no_descriptor_plugin");
        let abi_only = abi_target
            .join("debug")
            .join(rcpl_loader::library_file_name("abi_only_plugin"));
        assert!(abi_only.is_file(), "missing fixture {}", abi_only.display());
        let c_abi = c_abi_target
            .join("debug")
            .join(rcpl_loader::library_file_name("c_abi_plugin"));
        assert!(c_abi.is_file(), "missing C fixture {}", c_abi.display());
        Fixtures {
            directory,
            healthy,
            dependent,
            failing_init,
            failing_start,
            failing_stop,
            incompatible_abi,
            no_descriptor,
            abi_only,
            c_abi,
        }
    })
}

fn manager_with_host() -> (PluginManager, Arc<CapturingHost>) {
    let host = Arc::new(CapturingHost::default());
    let manager = PluginManager::builder()
        .search_path(fixtures().directory.clone())
        .host_services(host.clone())
        .build();
    (manager, host)
}

fn id(value: &str) -> PluginId {
    PluginId::new(value).unwrap()
}

#[cfg(target_os = "windows")]
fn native_library_is_loaded(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> *mut std::ffi::c_void;
    }

    let mut path: Vec<u16> = path.as_os_str().encode_wide().collect();
    path.push(0);
    // SAFETY: `path` is a valid, NUL-terminated UTF-16 path.
    !unsafe { GetModuleHandleW(path.as_ptr()) }.is_null()
}

#[cfg(target_os = "macos")]
fn native_library_is_loaded(path: &Path) -> bool {
    use std::ffi::CStr;

    extern "C" {
        fn _dyld_image_count() -> u32;
        fn _dyld_get_image_name(image_index: u32) -> *const std::ffi::c_char;
    }

    let expected_path = path.canonicalize().expect("plugin path should exist");
    for index in 0..unsafe { _dyld_image_count() } {
        // SAFETY: dyld returns a pointer to a NUL-terminated image path for a
        // valid index, or null if no path is available.
        let image_name = unsafe { _dyld_get_image_name(index) };
        if image_name.is_null() {
            continue;
        }
        // SAFETY: non-null dyld image names are NUL-terminated C strings.
        let image_name = unsafe { CStr::from_ptr(image_name) }.to_string_lossy();
        if Path::new(image_name.as_ref())
            .canonicalize()
            .is_ok_and(|image_path| image_path == expected_path)
        {
            return true;
        }
    }
    false
}

#[cfg(all(unix, not(target_os = "macos")))]
fn native_library_is_loaded(path: &Path) -> bool {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    const RTLD_NOLOAD: std::ffi::c_int = 0x4;
    const RTLD_NOW: std::ffi::c_int = 0x2;

    #[cfg_attr(
        any(target_os = "android", all(target_os = "linux", target_env = "gnu")),
        link(name = "dl")
    )]
    extern "C" {
        fn dlopen(
            filename: *const std::ffi::c_char,
            flags: std::ffi::c_int,
        ) -> *mut std::ffi::c_void;
        fn dlclose(handle: *mut std::ffi::c_void) -> std::ffi::c_int;
    }

    let path = CString::new(path.as_os_str().as_bytes()).expect("test path has no NUL");
    // SAFETY: `path` is NUL-terminated; RTLD_NOLOAD queries an existing image.
    let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW | RTLD_NOLOAD) };
    if handle.is_null() {
        false
    } else {
        // SAFETY: `handle` was returned by dlopen and is released exactly once.
        unsafe {
            dlclose(handle);
        }
        true
    }
}

fn temp_library_path(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rcpl-native-test-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    directory.join(rcpl_loader::library_file_name("invalid"))
}

#[cfg(feature = "manifest-toml")]
fn temp_manifest_path(label: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!(
        "rcpl-native-manifest-{label}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    directory.join("manifest.toml")
}

#[test]
fn healthy_plugin_runs_through_full_lifecycle() {
    let (mut manager, host) = manager_with_host();
    let plugin = manager.register_library(&fixtures().healthy).unwrap();
    assert_eq!(plugin, id("com.example.healthy"));
    assert_eq!(manager.state(&plugin), Some(&PluginState::Discovered));

    manager.load(&plugin).unwrap();
    assert_eq!(manager.state(&plugin), Some(&PluginState::Loaded));
    manager.start(&plugin).unwrap();
    assert_eq!(manager.state(&plugin), Some(&PluginState::Active));
    assert!(manager.is_active(&plugin));

    manager.stop(&plugin).unwrap();
    assert_eq!(manager.state(&plugin), Some(&PluginState::Stopped));
    manager.unload(&plugin).unwrap();
    assert_eq!(manager.state(&plugin), Some(&PluginState::Unloaded));

    let logs = host.logs.lock().unwrap().clone();
    assert!(
        logs.iter().any(|line| line.contains("healthy:create")),
        "{logs:?}"
    );
    assert!(
        logs.iter().any(|line| line.contains("healthy:start")),
        "{logs:?}"
    );
    assert!(
        logs.iter().any(|line| line.contains("healthy:stop")),
        "{logs:?}"
    );
    assert!(
        logs.iter().any(|line| line.contains("healthy:destroy")),
        "{logs:?}"
    );
    assert_eq!(
        host.plugin_events.lock().unwrap().as_slice(),
        ["healthy.started:integration test payload"]
    );

    let events = host.events.lock().unwrap().clone();
    let kinds: Vec<PluginEventKind> = events.iter().map(|(kind, _, _)| *kind).collect();
    assert_eq!(
        kinds,
        [
            PluginEventKind::Discovered,
            PluginEventKind::Loading,
            PluginEventKind::Loaded,
            PluginEventKind::Starting,
            PluginEventKind::Started,
            PluginEventKind::Stopping,
            PluginEventKind::Stopped,
            PluginEventKind::Unloading,
            PluginEventKind::Unloaded,
        ]
    );
    assert!(events.iter().all(|(_, event_id, _)| event_id == &plugin));

    let correlations: Vec<Option<CorrelationId>> = events
        .iter()
        .map(|(_, _, correlation)| *correlation)
        .collect();
    assert_eq!(correlations[0], None);
    for pair in [(1, 2), (3, 4), (5, 6), (7, 8)] {
        assert!(correlations[pair.0].is_some());
        assert_eq!(correlations[pair.0], correlations[pair.1]);
    }
    let groups = [
        correlations[1].unwrap(),
        correlations[3].unwrap(),
        correlations[5].unwrap(),
        correlations[7].unwrap(),
    ];
    for (index, group) in groups.iter().enumerate() {
        assert!(!groups[..index].contains(group));
    }
}

#[test]
fn unload_releases_native_library_according_to_platform_behavior() {
    let directory = std::env::temp_dir().join(format!("rcpl-unload-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join(rcpl_loader::library_file_name("unload_check"));
    fs::copy(&fixtures().healthy, &path).unwrap();

    let mut manager = PluginManager::default();
    let plugin = manager.register_library(&path).unwrap();
    #[cfg(not(target_os = "macos"))]
    assert!(
        !native_library_is_loaded(&path),
        "inspection should not retain the plugin library"
    );
    // Rust cdylibs use thread-local runtime state on macOS. dyld can retain
    // these images after the last dlclose, even though RCPL has dropped its
    // handle and the plugin lifecycle is unloaded.
    #[cfg(target_os = "macos")]
    assert!(
        native_library_is_loaded(&path),
        "dyld should report the Rust cdylib's retained image"
    );
    manager.load(&plugin).unwrap();
    assert!(
        native_library_is_loaded(&path),
        "load should map the plugin library"
    );
    manager.start(&plugin).unwrap();
    manager.unload(&plugin).unwrap();
    assert_eq!(manager.state(&plugin), Some(&PluginState::Unloaded));
    #[cfg(not(target_os = "macos"))]
    assert!(
        !native_library_is_loaded(&path),
        "unload should release the plugin library"
    );
    #[cfg(target_os = "macos")]
    assert!(
        native_library_is_loaded(&path),
        "dyld may keep a Rust cdylib mapped after RCPL unloads it"
    );

    // All platforms must still permit a fresh lifecycle after unload. On
    // macOS this reuses dyld's retained image; elsewhere it maps the image anew.
    manager.load(&plugin).unwrap();
    manager.unload(&plugin).unwrap();
    assert_eq!(manager.state(&plugin), Some(&PluginState::Unloaded));

    let _ = fs::remove_dir_all(directory);
}

#[test]
fn raw_abi_plugin_runs_without_rcpl_sdk() {
    let (mut manager, host) = manager_with_host();
    let plugin = manager.register_library(&fixtures().abi_only).unwrap();
    assert_eq!(plugin.as_str(), "com.example.abi-only");
    assert_eq!(
        manager.metadata(&plugin).unwrap().name,
        "Raw ABI test plugin"
    );

    manager.activate(&plugin).unwrap();
    manager.shutdown_all();

    let logs = host.logs.lock().unwrap();
    for expected in [
        "Info:abi-only:create",
        "Info:abi-only:start",
        "Info:abi-only:stop",
        "Info:abi-only:destroy",
    ] {
        assert!(
            logs.iter().any(|message| message == expected),
            "missing raw ABI callback {expected:?} in {logs:?}"
        );
    }
}

#[test]
fn c_abi_plugin_runs_without_rust_abi_crates() {
    let (mut manager, _host) = manager_with_host();
    let plugin = manager.register_library(&fixtures().c_abi).unwrap();
    assert_eq!(plugin.as_str(), "com.example.c-abi");
    assert_eq!(manager.metadata(&plugin).unwrap().name, "C ABI test plugin");

    manager.activate(&plugin).unwrap();
    let shutdown = manager.shutdown_all();
    assert_eq!(shutdown.unloaded, [plugin]);
    assert!(shutdown.failure.is_none());
}

#[test]
fn inspection_cache_reuses_successful_inspection() {
    let mut manager = PluginManager::builder()
        .inspection_cache(InspectionCacheConfig::new(8))
        .build();
    let first = manager.register_library(&fixtures().healthy).unwrap();
    let second = manager.register_library(&fixtures().healthy).unwrap();
    assert_eq!(first, second);

    let stats = manager.inspection_cache_stats().unwrap();
    assert_eq!(stats.hits, 1);
    assert_eq!(stats.misses, 1);
    assert_eq!(stats.entries, 1);
    assert_eq!(stats.capacity, 8);

    manager.clear_inspection_cache();
    let stats = manager.inspection_cache_stats().unwrap();
    assert_eq!(stats.entries, 0);
    assert_eq!(stats.hits, 1);
}

#[test]
fn inspection_cache_evicts_least_recently_used_entry() {
    let mut manager = PluginManager::builder()
        .inspection_cache(InspectionCacheConfig::new(1))
        .build();
    manager.register_library(&fixtures().healthy).unwrap();
    manager.register_library(&fixtures().dependent).unwrap();
    manager.register_library(&fixtures().healthy).unwrap();

    let stats = manager.inspection_cache_stats().unwrap();
    assert_eq!(stats.capacity, 1);
    assert_eq!(stats.entries, 1);
    assert_eq!(stats.misses, 3);
    assert_eq!(stats.hits, 0);
}

#[test]
fn inspection_cache_is_bypassed_with_metadata_sources() {
    let mut manager = PluginManager::builder()
        .inspection_cache(InspectionCacheConfig::new(8))
        .metadata_source(Arc::new(SidecarTestSource))
        .build();
    manager.register_library(&fixtures().healthy).unwrap();
    let stats = manager.inspection_cache_stats().unwrap();
    assert_eq!(stats.hits, 0);
    assert_eq!(stats.misses, 0);
    assert_eq!(stats.entries, 0);
}

#[test]
fn metadata_sources_augment_descriptor_metadata() {
    let mut manager = PluginManager::builder()
        .metadata_source(Arc::new(SidecarTestSource))
        .build();
    let plugin = manager.register_library(&fixtures().healthy).unwrap();
    let record = manager.plugin(&plugin).unwrap();
    assert!(record.metadata().has_capability("test.sidecar"));
    assert_eq!(record.metadata_sources(), ["test-sidecar"]);
    assert_eq!(
        record
            .extensions()
            .get::<TestHostExtension>("test.host")
            .map(|extension| extension.value),
        Some(42)
    );

    manager.load(&plugin).unwrap();
    manager.start(&plugin).unwrap();
    manager.unload(&plugin).unwrap();
}

#[test]
fn host_defined_plugin_api_symbol_can_be_resolved() {
    let (mut manager, _host) = manager_with_host();
    let plugin = manager.register_library(&fixtures().healthy).unwrap();
    manager.load(&plugin).unwrap();
    manager.start(&plugin).unwrap();

    {
        let symbol = manager.resolve_symbol(&plugin, "rcpl_test_add").unwrap();
        assert_eq!(symbol.plugin_id(), &plugin);
        assert_eq!(symbol.name(), "rcpl_test_add");
        // SAFETY: the test plugin exports this exact C signature, and the
        // symbol guard keeps the library loaded for the call.
        let add: extern "C" fn(u32, u32) -> u32 = unsafe { std::mem::transmute(symbol.as_ptr()) };
        assert_eq!(add(20, 22), 42);
    }

    let error = manager
        .resolve_symbol(&plugin, "missing_symbol")
        .unwrap_err();
    assert!(matches!(error, Error::Loader(_)), "{error}");
    let error = manager.resolve_symbol(&plugin, "bad\0name").unwrap_err();
    assert!(matches!(error, Error::InvalidSymbolName { .. }), "{error}");

    manager.unload(&plugin).unwrap();
}

#[test]
fn discovery_classifies_valid_and_invalid_fixtures() {
    let (mut manager, _host) = manager_with_host();
    let report = manager.discover();
    for expected in [
        "com.example.healthy",
        "com.example.dependent",
        "com.example.failing-init",
    ] {
        assert!(
            report.discovered.contains(&id(expected)),
            "missing {expected}: {report:?}"
        );
    }
    assert_eq!(report.failures.len(), 2, "{report:?}");
    assert!(report
        .failures
        .iter()
        .any(|failure| matches!(failure.error, Error::AbiIncompatible { .. })));
    assert!(report
        .failures
        .iter()
        .any(|failure| matches!(failure.error, Error::Loader(_))));
    assert_eq!(
        report.path_summaries.len(),
        report.discovered.len() + report.failures.len()
    );
    let healthy_summary = report
        .path_summaries
        .iter()
        .find(|summary| {
            summary
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains("healthy_plugin"))
        })
        .expect("healthy plugin summary");
    assert!(matches!(
        healthy_summary.result,
        DiscoveryPathResult::Registered { .. }
    ));
    let incompatible_summary = report
        .path_summaries
        .iter()
        .find(|summary| {
            summary
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains("incompatible_abi_plugin"))
        })
        .expect("incompatible plugin summary");
    assert!(matches!(
        incompatible_summary.result,
        DiscoveryPathResult::Rejected { .. }
    ));

    let second = manager.discover();
    let healthy_summary = second
        .path_summaries
        .iter()
        .find(|summary| {
            summary
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains("healthy_plugin"))
        })
        .expect("second healthy plugin summary");
    assert!(matches!(
        healthy_summary.result,
        DiscoveryPathResult::AlreadyRegistered { .. }
    ));
}

#[test]
fn activate_resolves_dependencies_in_order() {
    let (mut manager, _host) = manager_with_host();
    manager.register_library(&fixtures().healthy).unwrap();
    let dependent = manager.register_library(&fixtures().dependent).unwrap();

    let activated = manager.activate(&dependent).unwrap();
    assert_eq!(
        activated,
        [id("com.example.healthy"), id("com.example.dependent")]
    );
    assert!(manager.is_active(&dependent));

    let error = manager.stop(&id("com.example.healthy")).unwrap_err();
    assert!(matches!(error, Error::PluginInUse { .. }), "{error}");
    let error = manager.unload(&id("com.example.healthy")).unwrap_err();
    assert!(matches!(error, Error::PluginInUse { .. }), "{error}");
    assert!(manager.is_active(&dependent));

    let shutdown = manager.shutdown_all();
    assert!(shutdown.failure.is_none(), "{:?}", shutdown.failure);
    assert_eq!(
        shutdown.unloaded,
        [id("com.example.dependent"), id("com.example.healthy")]
    );
}

#[test]
fn disabled_dependency_blocks_activation() {
    let (mut manager, _host) = manager_with_host();
    let healthy = manager.register_library(&fixtures().healthy).unwrap();
    let dependent = manager.register_library(&fixtures().dependent).unwrap();
    manager.disable(&healthy).unwrap();

    let error = manager.activate(&dependent).unwrap_err();
    assert!(matches!(error, Error::Dependency(_)), "{error}");
    assert_eq!(manager.state(&dependent), Some(&PluginState::Discovered));
}

#[test]
fn activate_all_reports_one_failure_and_keeps_going() {
    let (mut manager, host) = manager_with_host();
    let discovery = manager.discover();
    assert!(discovery.failures.len() <= 2, "{discovery:?}");
    // The start/stop failure fixtures are exercised separately; keep this
    // batch test focused on one initialization failure.
    manager
        .disable(&id("com.example.failing-start"))
        .expect("disable start-failure fixture");
    manager
        .disable(&id("com.example.failing-stop"))
        .expect("disable stop-failure fixture");

    let activation = manager.activate_all().unwrap();
    assert_eq!(
        activation.activated,
        [id("com.example.healthy"), id("com.example.dependent")]
    );
    assert_eq!(activation.failures.len(), 1, "{activation:?}");
    assert_eq!(activation.failures[0].id, id("com.example.failing-init"));
    assert!(manager.is_active(&id("com.example.healthy")));
    assert!(manager.is_active(&id("com.example.dependent")));
    assert!(matches!(
        manager.state(&id("com.example.failing-init")),
        Some(PluginState::Failed {
            stage: FailureStage::Initialization,
            ..
        })
    ));

    let logs = host.logs.lock().unwrap().clone();
    let healthy_start = logs
        .iter()
        .position(|line| line.contains("healthy:start"))
        .expect("healthy start log");
    let dependent_start = logs
        .iter()
        .position(|line| line.contains("dependent:start"))
        .expect("dependent start log");
    assert!(healthy_start < dependent_start, "{logs:?}");

    let shutdown = manager.shutdown_all();
    assert!(shutdown.failure.is_none(), "{:?}", shutdown.failure);
    assert_eq!(
        shutdown.unloaded,
        [id("com.example.dependent"), id("com.example.healthy")]
    );
}

#[test]
fn batch_activation_can_roll_back_new_activations() {
    let (mut manager, _host) = manager_with_host();
    manager.discover();
    manager.disable(&id("com.example.failing-start")).unwrap();
    manager.disable(&id("com.example.failing-stop")).unwrap();

    let report = manager
        .activate_all_with(ActivationOptions {
            rollback_on_failure: true,
        })
        .unwrap();
    assert_eq!(report.failures.len(), 1, "{report:?}");
    assert_eq!(report.failures[0].id, id("com.example.failing-init"));
    assert_eq!(
        report.activated,
        [id("com.example.healthy"), id("com.example.dependent")]
    );
    assert_eq!(
        report.rolled_back,
        [id("com.example.dependent"), id("com.example.healthy")]
    );
    assert!(report.rollback_failures.is_empty(), "{report:?}");
    assert!(report.rollback_succeeded());
    assert!(!manager.is_loaded(&id("com.example.healthy")));
    assert!(!manager.is_loaded(&id("com.example.dependent")));
}

#[test]
fn failed_initialization_record_can_be_recovered() {
    let (mut manager, _host) = manager_with_host();
    let plugin = manager.register_library(&fixtures().failing_init).unwrap();
    manager.load(&plugin).unwrap_err();
    assert!(!manager.is_loaded(&plugin));
    assert!(matches!(
        manager.state(&plugin),
        Some(PluginState::Failed { .. })
    ));

    let outcome = manager.recover(&plugin).unwrap();
    assert_eq!(outcome, RecoveryOutcome::RecordReset);
    assert_eq!(manager.state(&plugin), Some(&PluginState::Unloaded));
}

#[test]
fn failed_start_instance_can_be_recovered_safely() {
    let (mut manager, host) = manager_with_host();
    let plugin = manager.register_library(&fixtures().failing_start).unwrap();
    manager.load(&plugin).unwrap();
    manager.start(&plugin).unwrap_err();
    assert!(manager.is_loaded(&plugin));

    let events = host.events.lock().unwrap().clone();
    let starting = events
        .iter()
        .find(|(kind, _, _)| *kind == PluginEventKind::Starting)
        .expect("starting event");
    let failed = events
        .iter()
        .find(|(kind, _, _)| *kind == PluginEventKind::Failed)
        .expect("failed event");
    assert!(starting.2.is_some());
    assert_eq!(starting.2, failed.2);
    assert!(matches!(
        manager.state(&plugin),
        Some(PluginState::Failed {
            stage: FailureStage::Start,
            ..
        })
    ));

    let outcome = manager.recover(&plugin).unwrap();
    assert_eq!(outcome, RecoveryOutcome::InstanceUnloaded);
    assert!(!manager.is_loaded(&plugin));
    assert_eq!(manager.state(&plugin), Some(&PluginState::Unloaded));
}

#[test]
fn initialization_failure_is_reported_without_loading() {
    let (mut manager, host) = manager_with_host();
    let failing = manager.register_library(&fixtures().failing_init).unwrap();
    let error = manager.load(&failing).unwrap_err();

    let events = host.events.lock().unwrap().clone();
    let loading = events
        .iter()
        .find(|(kind, _, _)| *kind == PluginEventKind::Loading)
        .expect("loading event");
    let failed = events
        .iter()
        .find(|(kind, _, _)| *kind == PluginEventKind::Failed)
        .expect("failed event");
    assert!(loading.2.is_some());
    assert_eq!(loading.2, failed.2);
    assert!(matches!(
        error,
        Error::PluginCall {
            stage: FailureStage::Initialization,
            ..
        }
    ));
    assert!(!manager.is_loaded(&failing));
    assert!(matches!(
        manager.state(&failing),
        Some(PluginState::Failed {
            stage: FailureStage::Initialization,
            ..
        })
    ));
}

#[test]
fn failed_stop_prevents_unload() {
    let (mut manager, host) = manager_with_host();
    let plugin = manager.register_library(&fixtures().failing_stop).unwrap();
    manager.load(&plugin).unwrap();
    manager.start(&plugin).unwrap();

    let error = manager.stop(&plugin).unwrap_err();
    assert!(matches!(
        error,
        Error::PluginCall {
            stage: FailureStage::Stop,
            ..
        }
    ));
    assert!(manager.is_loaded(&plugin));
    assert!(matches!(
        manager.state(&plugin),
        Some(PluginState::Failed {
            stage: FailureStage::Stop,
            ..
        })
    ));

    let error = manager.recover(&plugin).unwrap_err();
    assert!(matches!(
        error,
        Error::InvalidState {
            action: PluginAction::Recover,
            ..
        }
    ));
    assert!(manager.is_loaded(&plugin));

    let error = manager.unload(&plugin).unwrap_err();
    assert!(matches!(
        error,
        Error::PluginCall {
            stage: FailureStage::Unload,
            ..
        }
    ));
    assert!(manager.is_loaded(&plugin));
    assert!(
        !host
            .logs
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.contains("failing-stop:destroy")),
        "destroy must not run after a failed stop"
    );

    let shutdown = manager.shutdown_all();
    assert!(shutdown.failure.is_some());
    assert_eq!(shutdown.retained, [plugin]);
    // Dropping the manager now intentionally leaks this plugin's library and
    // host context rather than unloading code that may still execute.
}

#[test]
fn incompatible_abi_is_rejected() {
    let mut manager = PluginManager::default();
    let error = manager
        .register_library(&fixtures().incompatible_abi)
        .unwrap_err();
    assert!(matches!(error, Error::AbiIncompatible { .. }), "{error}");
}

#[test]
fn library_without_descriptor_is_rejected() {
    let mut manager = PluginManager::default();
    let error = manager
        .register_library(&fixtures().no_descriptor)
        .unwrap_err();
    match error {
        Error::Loader(loader) => {
            assert_eq!(loader.kind(), rcpl_loader::LoadErrorKind::Symbol);
        }
        other => panic!("expected symbol error, got {other}"),
    }
}

#[test]
fn loader_opens_library_from_non_ascii_path() {
    let directory = std::env::temp_dir()
        .join(format!("rcpl-loader-unicode-{}", std::process::id()))
        .join("插件-🦀");
    let _ = fs::remove_dir_all(directory.parent().unwrap());
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join(rcpl_loader::library_file_name("café"));
    fs::copy(&fixtures().healthy, &path).unwrap();

    let library = rcpl_loader::DynamicLibrary::open(&path)
        .unwrap_or_else(|error| panic!("failed to open library at '{}': {error}", path.display()));
    let symbol = CStr::from_bytes_with_nul(b"rcpl_plugin_descriptor_v1\0").unwrap();
    // SAFETY: only the address is checked; it is not called or retained.
    let address = unsafe { library.resolve(symbol) }.unwrap();
    assert!(!address.is_null());

    drop(library);
    let _ = fs::remove_dir_all(directory.parent().unwrap());
}

#[test]
fn loader_opens_library_from_long_path() {
    let root = std::env::temp_dir().join(format!("rcpl-loader-long-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let mut directory = root.clone();
    while directory.to_string_lossy().len() < 320 {
        directory.push("segment-012345678901234567890123456789012345678901234567890123456789");
    }
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join(rcpl_loader::library_file_name("long_path"));
    fs::copy(&fixtures().healthy, &path).unwrap();
    assert!(
        path.to_string_lossy().len() > 260,
        "test path should exceed the traditional Windows MAX_PATH"
    );

    let library = rcpl_loader::DynamicLibrary::open(&path)
        .unwrap_or_else(|error| panic!("failed to open long library path: {error}"));
    let symbol = CStr::from_bytes_with_nul(b"rcpl_plugin_descriptor_v1\0").unwrap();
    // SAFETY: only the address is checked; it is not called or retained.
    let address = unsafe { library.resolve(symbol) }.unwrap();
    assert!(!address.is_null());

    drop(library);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn loader_reports_missing_symbol() {
    let library = rcpl_loader::DynamicLibrary::open(&fixtures().healthy)
        .expect("healthy fixture should load");
    let symbol = CStr::from_bytes_with_nul(b"rcpl_symbol_that_does_not_exist\0").unwrap();
    // SAFETY: symbol lookup only; a missing symbol is expected.
    let error = unsafe { library.resolve(symbol) }.unwrap_err();
    assert_eq!(error.kind(), rcpl_loader::LoadErrorKind::Symbol);
    assert_eq!(error.symbol_name(), Some("rcpl_symbol_that_does_not_exist"));
}

#[test]
fn invalid_library_file_is_rejected() {
    let path = temp_library_path("invalid");
    fs::write(&path, b"this is not a native library").unwrap();
    let loader_error = rcpl_loader::DynamicLibrary::open(&path).unwrap_err();
    assert_eq!(loader_error.kind(), rcpl_loader::LoadErrorKind::Open);
    let mut manager = PluginManager::default();
    let error = manager.register_library(&path).unwrap_err();
    match error {
        Error::Loader(loader) => {
            assert_eq!(loader.kind(), rcpl_loader::LoadErrorKind::Open)
        }
        other => panic!("expected open error, got {other}"),
    }
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn checksum_hook_rejects_before_library_inspection() {
    let mut manager = PluginManager::builder()
        .policy(Arc::new(RejectChecksumPolicy))
        .build();
    let error = manager.register_library(&fixtures().healthy).unwrap_err();
    assert!(matches!(error, Error::ChecksumRejected { .. }), "{error}");
}

#[test]
fn signature_hook_rejects_before_library_inspection() {
    let mut manager = PluginManager::builder()
        .policy(Arc::new(RejectSignaturePolicy))
        .build();
    let error = manager.register_library(&fixtures().healthy).unwrap_err();
    assert!(matches!(error, Error::SignatureRejected { .. }), "{error}");
}

#[test]
fn artifact_hook_failure_at_load_sets_validation_state() {
    let mut manager = PluginManager::builder()
        .policy(Arc::new(RejectSignatureOnLoadPolicy {
            calls: AtomicUsize::new(0),
        }))
        .build();
    let plugin = manager.register_library(&fixtures().healthy).unwrap();
    let error = manager.load(&plugin).unwrap_err();
    assert!(matches!(error, Error::SignatureRejected { .. }), "{error}");
    assert!(!manager.is_loaded(&plugin));
    assert!(matches!(
        manager.state(&plugin),
        Some(PluginState::Failed {
            stage: FailureStage::Validation,
            ..
        })
    ));
}

#[cfg(feature = "manifest-toml")]
#[test]
fn malformed_manifest_metadata_is_rejected() {
    let path = temp_manifest_path("malformed");
    fs::write(&path, "id = [").unwrap();
    let mut manager = PluginManager::builder()
        .metadata_source(Arc::new(rcpl_runtime::ManifestMetadataSource::toml_at(
            path.clone(),
        )))
        .build();
    let error = manager.register_library(&fixtures().healthy).unwrap_err();
    match error {
        Error::InvalidMetadata { source, .. } => assert!(matches!(
            source.as_ref(),
            rcpl_runtime::MetadataError::MetadataSourceFailed { .. }
        )),
        other => panic!("expected malformed manifest error, got {other}"),
    }
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[cfg(all(feature = "manifest-toml", feature = "manifest-json"))]
#[test]
fn toml_and_json_manifests_feed_the_same_runtime() {
    let toml_path = temp_manifest_path("both-toml");
    let json_path = toml_path.with_file_name("manifest.json");
    fs::write(
        &toml_path,
        "capabilities = [\"test.toml\"]\nextensions = { \"test.toml\" = \"yes\" }\n",
    )
    .unwrap();
    fs::write(
        &json_path,
        r#"{"capabilities":["test.json"],"extensions":{"test.json":"yes"}}"#,
    )
    .unwrap();

    let mut manager = PluginManager::builder()
        .metadata_source(Arc::new(rcpl_runtime::ManifestMetadataSource::toml_at(
            toml_path.clone(),
        )))
        .metadata_source(Arc::new(rcpl_runtime::ManifestMetadataSource::json_at(
            json_path.clone(),
        )))
        .build();
    let plugin = manager.register_library(&fixtures().healthy).unwrap();
    let record = manager.plugin(&plugin).unwrap();
    assert!(record.metadata().has_capability("test.toml"));
    assert!(record.metadata().has_capability("test.json"));
    assert_eq!(
        record
            .extensions()
            .get::<String>("test.toml")
            .map(String::as_str),
        Some("yes")
    );
    assert_eq!(
        record
            .extensions()
            .get::<String>("test.json")
            .map(String::as_str),
        Some("yes")
    );
    assert!(record
        .metadata_sources()
        .iter()
        .any(|source| source == "toml-manifest"));
    assert!(record
        .metadata_sources()
        .iter()
        .any(|source| source == "json-manifest"));

    manager.load(&plugin).unwrap();
    manager.start(&plugin).unwrap();
    manager.unload(&plugin).unwrap();

    let _ = fs::remove_dir_all(toml_path.parent().unwrap());
}

#[cfg(feature = "manifest-toml")]
#[test]
fn conflicting_manifest_metadata_is_rejected() {
    let path = temp_manifest_path("conflicting");
    fs::write(&path, "id = \"com.example.other\"\n").unwrap();
    let mut manager = PluginManager::builder()
        .metadata_source(Arc::new(rcpl_runtime::ManifestMetadataSource::toml_at(
            path.clone(),
        )))
        .build();
    let error = manager.register_library(&fixtures().healthy).unwrap_err();
    match error {
        Error::InvalidMetadata { source, .. } => match source.as_ref() {
            rcpl_runtime::MetadataError::MetadataConflict { field, .. } => {
                assert_eq!(*field, "plugin_id");
            }
            other => panic!("expected metadata conflict, got {other:?}"),
        },
        other => panic!("expected conflicting manifest error, got {other}"),
    }
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[cfg(feature = "manifest-toml")]
#[test]
fn oversized_manifest_metadata_is_rejected() {
    let path = temp_manifest_path("oversized");
    fs::write(&path, format!("description = \"{}\"\n", "x".repeat(20_000))).unwrap();
    let mut manager = PluginManager::builder()
        .metadata_source(Arc::new(rcpl_runtime::ManifestMetadataSource::toml_at(
            path.clone(),
        )))
        .metadata_merge_policy(rcpl_runtime::MetadataMergePolicy::SourceAuthoritative)
        .build();
    let error = manager.register_library(&fixtures().healthy).unwrap_err();
    match error {
        Error::InvalidMetadata { source, .. } => assert!(matches!(
            source.as_ref(),
            rcpl_runtime::MetadataError::DescriptionTooLong { .. }
        )),
        other => panic!("expected oversized manifest error, got {other}"),
    }
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn host_policy_can_reject_a_plugin() {
    let host = Arc::new(CapturingHost::default());
    let mut manager = PluginManager::builder()
        .host_services(host)
        .policy(Arc::new(RejectAllPolicy))
        .build();
    let plugin = manager.register_library(&fixtures().healthy).unwrap();
    let error = manager.load(&plugin).unwrap_err();
    assert!(matches!(error, Error::PolicyRejected { .. }), "{error}");
    assert!(matches!(
        manager.state(&plugin),
        Some(PluginState::Failed {
            stage: FailureStage::Validation,
            ..
        })
    ));
    assert!(!manager.is_loaded(&plugin));
}
