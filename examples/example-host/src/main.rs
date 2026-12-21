//! A small host application integrating RCPL.
//!
//! By default it loads the example plugin from `target/debug`. Pass
//! `--dir <directory>` to scan a directory instead.
//!
//! The example also demonstrates:
//! * a host-defined opaque service exposed through RCPL,
//! * a typed plugin API resolved through `PluginManager::resolve_symbol`,
//! * capability, path, and publisher policies.

mod policies;

use example_api::{GreeterServiceV1, PluginApiGetFn, GREETER_SERVICE_NAME, PLUGIN_API_SYMBOL};
use policies::{AllOfPolicy, CapabilityPolicy, PathAllowlistPolicy, PublisherPolicy};
use rcpl_abi::{status, RcplError, RcplStatus, RcplStr};
use rcpl_runtime::{
    HostServiceError, HostServices, LogLevel, MetadataRequirements, PluginEvent, PluginId,
    PluginManager,
};
use std::env;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const EXAMPLE_PLUGIN_ID: &str = "com.example.echo";

#[derive(Default)]
struct ExampleHost {
    greeter_calls: AtomicUsize,
}

unsafe fn set_error(error: *mut RcplError, code: RcplStatus, message: &str) {
    if !error.is_null() {
        // SAFETY: the caller supplies a valid error buffer by ABI contract.
        unsafe { (&mut *error).set(code, message) };
    }
}

unsafe extern "C" fn greet_service(
    context: *mut c_void,
    name: RcplStr,
    error: *mut RcplError,
) -> RcplStatus {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        if context.is_null() {
            // SAFETY: the error pointer follows the ABI contract or is null.
            unsafe { set_error(error, status::INVALID_ARGUMENT, "null host context") };
            return status::INVALID_ARGUMENT;
        }
        // SAFETY: the host sets context to its live ExampleHost.
        let host = unsafe { &*context.cast::<ExampleHost>() };
        // SAFETY: the plugin supplies a valid string for the call duration.
        let name = match unsafe { name.as_str() } {
            Ok(name) => name,
            Err(string_error) => {
                // SAFETY: the error pointer follows the ABI contract or is null.
                unsafe { set_error(error, status::INVALID_ARGUMENT, &string_error.to_string()) };
                return status::INVALID_ARGUMENT;
            }
        };
        host.greeter_calls.fetch_add(1, Ordering::Relaxed);
        println!("[host service] Hello, {name}!");
        status::OK
    }));
    match outcome {
        Ok(result) => result,
        Err(_) => {
            // SAFETY: the error pointer follows the ABI contract or is null.
            unsafe { set_error(error, status::PANIC, "host greeter service panicked") };
            status::PANIC
        }
    }
}

impl HostServices for ExampleHost {
    fn log(&self, level: LogLevel, message: &str) {
        println!("[plugin {level:?}] {message}");
    }

    fn event(&self, event: &PluginEvent) {
        println!(
            "[manager] {} {:?}",
            event.kind(),
            event.context().plugin_id()
        );
        if let Some(failure) = event.failure() {
            println!(
                "[manager failure] {}: {}",
                failure.stage(),
                failure.message()
            );
        }
    }

    fn plugin_event(&self, event: &str, payload: &str) {
        println!("[plugin event] {event}: {payload}");
    }

    fn acquire_service(&self, name: &str) -> Result<*mut c_void, HostServiceError> {
        if name != GREETER_SERVICE_NAME {
            return Err(HostServiceError::new(
                status::NOT_FOUND,
                format!("unknown host service {name:?}"),
            ));
        }
        let service = GreeterServiceV1::new(self as *const Self as *mut c_void, greet_service);
        Ok(Box::into_raw(Box::new(service)).cast::<c_void>())
    }

    fn release_service(&self, service: *mut c_void) {
        if !service.is_null() {
            // SAFETY: acquire_service returned this Box<GreeterServiceV1> and
            // the plugin releases it exactly once.
            unsafe { drop(Box::from_raw(service.cast::<GreeterServiceV1>())) };
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("example host failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let mut directory = None;
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--dir" => match args.next() {
                Some(path) => directory = Some(PathBuf::from(path)),
                None => return Err("--dir requires a path".into()),
            },
            "--help" | "-h" => {
                println!("usage: example-host [--dir <plugin-directory>]");
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    let requirements = MetadataRequirements {
        require_description: true,
        require_license: true,
        require_authors: true,
        ..MetadataRequirements::default()
    };
    let current_directory = env::current_dir()
        .map_err(|error| format!("cannot read current directory: {error}"))?
        .canonicalize()
        .map_err(|error| format!("cannot canonicalize current directory: {error}"))?;
    let mut path_roots = vec![current_directory];
    if let Some(directory) = &directory {
        if let Ok(canonical) = directory.canonicalize() {
            path_roots.push(canonical);
        }
    }
    let policy = AllOfPolicy::new()
        .with(Arc::new(CapabilityPolicy::new(["example.echo"])))
        .with(Arc::new(PathAllowlistPolicy::new(path_roots)))
        .with(Arc::new(PublisherPolicy::new(["RCPL contributors"])));

    let host = Arc::new(ExampleHost::default());
    let mut builder = PluginManager::builder()
        .metadata_requirements(requirements)
        .host_services(host.clone())
        .policy(Arc::new(policy));
    if let Some(directory) = &directory {
        builder = builder.search_path(directory.clone());
    }
    let mut manager = builder.build();

    if let Some(directory) = directory {
        run_directory(&mut manager, &directory)?;
    } else {
        let path = default_plugin_path();
        println!("loading example plugin from {}", path.display());
        let id = manager.register_library(&path).map_err(|error| {
            format!(
                "could not register example plugin: {error}\n\
                 build it first with `cargo build -p example-plugin`, or pass `--dir <directory>`."
            )
        })?;
        manager
            .activate(&id)
            .map_err(|error| format!("could not activate {id}: {error}"))?;
        print_state(&manager, &id);
        if let Err(error) = exercise_plugin_api(&mut manager, &id) {
            eprintln!("plugin API demo failed: {error}");
        }
    }

    println!(
        "[host] greeter service calls: {}",
        host.greeter_calls.load(Ordering::Relaxed)
    );
    let shutdown = manager.shutdown_all();
    println!("unloaded: {:?}", shutdown.unloaded);
    if let Some(failure) = shutdown.failure {
        return Err(format!(
            "shutdown failed for {}: {}",
            failure.id, failure.error
        ));
    }
    Ok(())
}

fn run_directory(manager: &mut PluginManager, directory: &Path) -> Result<(), String> {
    let discovery = manager.discover();
    println!("discovered: {:?}", discovery.discovered);
    for failure in discovery.failures {
        eprintln!(
            "discovery failure at {}: {}",
            failure.path.display(),
            failure.error
        );
    }
    if discovery.discovered.is_empty() {
        return Err(format!("no plugins found in {}", directory.display()));
    }
    let activation = manager
        .activate_all()
        .map_err(|error| format!("could not resolve dependencies: {error}"))?;
    println!("activated: {:?}", activation.activated);
    println!("already active: {:?}", activation.already_active);
    for failure in activation.failures {
        eprintln!("activation failed for {}: {}", failure.id, failure.error);
    }

    let example_id = PluginId::new(EXAMPLE_PLUGIN_ID).expect("constant plugin id is valid");
    if manager.is_active(&example_id) {
        if let Err(error) = exercise_plugin_api(manager, &example_id) {
            eprintln!("plugin API demo failed: {error}");
        }
    }
    let ids: Vec<PluginId> = manager
        .plugins()
        .map(|record| record.metadata().id.clone())
        .collect();
    for id in ids {
        print_state(manager, &id);
    }
    Ok(())
}

fn exercise_plugin_api(manager: &mut PluginManager, id: &PluginId) -> Result<(), String> {
    let symbol = manager
        .resolve_symbol(id, PLUGIN_API_SYMBOL)
        .map_err(|error| format!("could not resolve {PLUGIN_API_SYMBOL}: {error}"))?;
    // SAFETY: example-api defines this exported getter and the symbol guard
    // keeps the plugin loaded while it is called.
    let getter: PluginApiGetFn = unsafe { std::mem::transmute(symbol.as_ptr()) };
    // SAFETY: the getter is the plugin's exported API entry point.
    let api_pointer = unsafe { getter() };
    if api_pointer.is_null() {
        return Err("plugin returned a null API pointer".into());
    }
    // SAFETY: the plugin guarantees the static table lives while loaded, and
    // the symbol guard prevents unloading.
    let api = unsafe { &*api_pointer };
    if !api.is_compatible() {
        return Err("plugin API version or layout is incompatible".into());
    }
    let mut output = [0u8; 128];
    // SAFETY: the API table is live and the output buffer is valid.
    let echoed = unsafe { api.echo("hello from the host", &mut output) }
        .map_err(|error| error.to_string())?;
    println!("[host plugin API] {echoed}");
    Ok(())
}

fn print_state(manager: &PluginManager, id: &PluginId) {
    println!(
        "plugin {} state: {}",
        id,
        manager
            .state(id)
            .map(ToString::to_string)
            .unwrap_or_else(|| "<not registered>".into())
    );
}

fn default_plugin_path() -> PathBuf {
    let name = format!(
        "{}example_plugin{}",
        env::consts::DLL_PREFIX,
        env::consts::DLL_SUFFIX
    );
    env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("target")
        .join("debug")
        .join(name)
}
