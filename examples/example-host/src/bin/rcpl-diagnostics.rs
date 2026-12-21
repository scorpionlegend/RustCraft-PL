//! Diagnostic example: print a complete RCPL manager state report.
//!
//! Usage:
//!
//! ```text
//! cargo run -p example-host --bin rcpl-diagnostics
//! cargo run -p example-host --bin rcpl-diagnostics -- --dir path/to/plugins
//! ```

use rcpl_runtime::{
    ActivationOptions, ActivationReport, DiscoveryReport, HostServices, LogLevel, PluginEvent,
    PluginId, PluginManager, ABI_VERSION,
};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

struct DiagnosticsHost;

impl HostServices for DiagnosticsHost {
    fn log(&self, level: LogLevel, message: &str) {
        eprintln!("[plugin {level:?}] {message}");
    }

    fn event(&self, event: &PluginEvent) {
        eprintln!(
            "[event {}] plugin={:?} correlation={:?}",
            event.kind(),
            event.context().plugin_id(),
            event.correlation_id()
        );
        if let Some(failure) = event.failure() {
            eprintln!(
                "[event failure] stage={} message={}",
                failure.stage(),
                failure.message()
            );
        }
    }

    fn plugin_event(&self, event: &str, payload: &str) {
        eprintln!("[plugin event] {event}: {payload}");
    }
}

#[derive(Default)]
struct DirectOutcome {
    registered: Option<PluginId>,
    activated: Vec<PluginId>,
    registration_error: Option<String>,
    activation_error: Option<String>,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("diagnostics failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut directory = None;
    let mut args = env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--dir" => {
                directory = Some(PathBuf::from(args.next().ok_or("--dir requires a path")?));
            }
            "--help" | "-h" => {
                println!("usage: rcpl-diagnostics [--dir <plugin-directory>]");
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    let mut builder = PluginManager::builder()
        .inspection_cache(rcpl_runtime::InspectionCacheConfig::new(64))
        .host_services(Arc::new(DiagnosticsHost));
    if let Some(directory) = &directory {
        builder = builder.search_path(directory.clone());
    }
    let mut manager = builder.build();

    let mut discovery_report = None;
    let mut activation_report = None;
    let mut resolution_error = None;
    let mut direct = DirectOutcome::default();

    if directory.is_some() {
        discovery_report = Some(manager.discover());
        match manager.activate_all_with(ActivationOptions::default()) {
            Ok(report) => activation_report = Some(report),
            Err(error) => resolution_error = Some(error.to_string()),
        }
    } else {
        let path = default_plugin_path();
        match manager.register_library(&path) {
            Ok(id) => {
                direct.registered = Some(id.clone());
                match manager.activate(&id) {
                    Ok(activated) => direct.activated = activated,
                    Err(error) => direct.activation_error = Some(error.to_string()),
                }
            }
            Err(error) => {
                direct.registration_error = Some(format!(
                    "could not register {}: {error}; build with `cargo build -p example-plugin` or pass --dir",
                    path.display()
                ));
            }
        }
    }

    print_report(
        &manager,
        discovery_report.as_ref(),
        activation_report.as_ref(),
        resolution_error.as_deref(),
        &direct,
    );

    let shutdown = manager.shutdown_all();
    println!("\n=== Shutdown ===");
    println!("unloaded: {:?}", shutdown.unloaded);
    println!("still loaded: {:?}", shutdown.retained);
    if let Some(failure) = shutdown.failure {
        return Err(format!(
            "shutdown failed for {}: {}",
            failure.id, failure.error
        ));
    }
    if let Some(error) = direct.registration_error.or(direct.activation_error) {
        return Err(error);
    }
    if let Some(error) = resolution_error {
        return Err(error);
    }
    Ok(())
}

fn print_report(
    manager: &PluginManager,
    discovery: Option<&DiscoveryReport>,
    activation: Option<&ActivationReport>,
    resolution_error: Option<&str>,
    direct: &DirectOutcome,
) {
    println!("=== RCPL manager diagnostics ===");
    println!("platform: {} / {}", env::consts::OS, env::consts::ARCH);
    println!(
        "native library naming: {}*{}",
        env::consts::DLL_PREFIX,
        env::consts::DLL_SUFFIX
    );
    println!("host ABI: {ABI_VERSION}");

    println!("\n--- Configuration ---");
    println!("{:#?}", manager.config());

    let records: Vec<_> = manager.plugins().collect();
    let loaded: Vec<_> = manager.loaded_ids().cloned().collect();
    let enabled = records.iter().filter(|record| record.is_enabled()).count();
    let active = records
        .iter()
        .filter(|record| manager.is_active(&record.metadata().id))
        .count();
    let failed = records
        .iter()
        .filter(|record| matches!(record.state(), rcpl_runtime::PluginState::Failed { .. }))
        .count();

    println!("\n--- Summary ---");
    println!("registered plugins: {}", records.len());
    println!("enabled plugins: {enabled}");
    println!("loaded instances: {}", loaded.len());
    println!("active plugins: {active}");
    println!("failed records: {failed}");
    println!("loaded ids: {loaded:?}");

    println!("\n--- Plugin records ---");
    if records.is_empty() {
        println!("(none)");
    }
    for record in records {
        let metadata = record.metadata();
        let id = &metadata.id;
        println!("\n[{id}]");
        println!("  name: {}", metadata.name);
        println!("  version: {}", metadata.version);
        println!("  path: {}", record.path().display());
        println!("  abi version: {}", record.abi_version());
        println!("  state: {}", record.state());
        println!("  enabled: {}", record.is_enabled());
        println!("  loaded: {}", manager.is_loaded(id));
        println!("  active: {}", manager.is_active(id));
        println!("  metadata sources: {:?}", record.metadata_sources());
        println!(
            "  extension namespaces: {:?}",
            record.extensions().namespaces().collect::<Vec<_>>()
        );
        println!("  capabilities: {:?}", metadata.capabilities);
        println!("  authors: {:?}", metadata.authors);
        println!("  license: {:?}", metadata.license);
        println!("  homepage: {:?}", metadata.homepage);
        println!("  description: {:?}", metadata.description);
        println!("  dependencies:");
        if metadata.dependencies.is_empty() {
            println!("    (none)");
        }
        for dependency in &metadata.dependencies {
            println!(
                "    - {} {} ({})",
                dependency.id,
                dependency.requirement,
                if dependency.optional {
                    "optional"
                } else {
                    "required"
                }
            );
        }
    }

    println!("\n--- Inspection cache ---");
    match manager.inspection_cache_stats() {
        Some(stats) => println!(
            "hits={} misses={} entries={}/{}",
            stats.hits, stats.misses, stats.entries, stats.capacity
        ),
        None => println!("disabled"),
    }

    println!("\n--- Discovery ---");
    if let Some(report) = discovery {
        println!("discovered ids: {:?}", report.discovered);
        for summary in &report.path_summaries {
            println!("  {} => {:?}", summary.path.display(), summary.result);
        }
        for failure in &report.failures {
            println!("  failure {}: {}", failure.path.display(), failure.error);
        }
    } else if let Some(id) = &direct.registered {
        println!("direct registration: {id}");
    } else if let Some(error) = &direct.registration_error {
        println!("direct registration failed: {error}");
    } else {
        println!("not run");
    }

    println!("\n--- Activation ---");
    if let Some(report) = activation {
        println!("activated: {:?}", report.activated);
        println!("already active: {:?}", report.already_active);
        println!("rolled back: {:?}", report.rolled_back);
        for failure in &report.failures {
            println!("  failed {}: {}", failure.id, failure.error);
        }
        for failure in &report.rollback_failures {
            println!("  rollback failed {}: {}", failure.id, failure.error);
        }
    } else if let Some(error) = resolution_error {
        println!("resolution error: {error}");
    } else if let Some(error) = &direct.activation_error {
        println!("direct activation failed: {error}");
    } else if !direct.activated.is_empty() {
        println!("direct activated: {:?}", direct.activated);
    } else {
        println!("not run");
    }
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
