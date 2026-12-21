//! A small host application integrating RCPL.
//!
//! By default it loads the example plugin from `target/debug`. Pass
//! `--dir <directory>` to scan a directory instead.

use rcpl_runtime::{
    HostServices, LogLevel, MetadataRequirements, PluginEvent, PluginId, PluginManager,
};
use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

struct ExampleHost;

impl HostServices for ExampleHost {
    fn log(&self, level: LogLevel, message: &str) {
        println!("[plugin {level:?}] {message}");
    }

    fn event(&self, event: &PluginEvent) {
        println!("[manager] {event:?}");
    }

    fn plugin_event(&self, event: &str, payload: &str) {
        println!("[plugin event] {event}: {payload}");
    }
}

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let mut directory = None;
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--dir" => match args.next() {
                Some(path) => directory = Some(PathBuf::from(path)),
                None => {
                    eprintln!("--dir requires a path");
                    return ExitCode::FAILURE;
                }
            },
            "--help" | "-h" => {
                println!("usage: example-host [--dir <plugin-directory>]");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument: {other}");
                return ExitCode::FAILURE;
            }
        }
    }

    let requirements = MetadataRequirements {
        require_description: true,
        require_license: true,
        require_authors: true,
        ..MetadataRequirements::default()
    };
    let mut manager = PluginManager::builder()
        .metadata_requirements(requirements)
        .host_services(Arc::new(ExampleHost))
        .build();

    if let Some(directory) = directory {
        if let Err(error) = run_directory(&mut manager, &directory) {
            eprintln!("example host failed: {error}");
            return ExitCode::FAILURE;
        }
    } else {
        let path = default_plugin_path();
        println!("loading example plugin from {}", path.display());
        let id = match manager.register_library(&path) {
            Ok(id) => id,
            Err(error) => {
                eprintln!("could not register example plugin: {error}");
                eprintln!(
                    "build it first with `cargo build -p example-plugin`, or pass `--dir <directory>`."
                );
                return ExitCode::FAILURE;
            }
        };
        if let Err(error) = manager.activate(&id) {
            eprintln!("could not activate {}: {error}", id);
            return ExitCode::FAILURE;
        }
        print_state(&manager, &id);
    }

    let shutdown = manager.shutdown_all();
    println!("unloaded: {:?}", shutdown.unloaded);
    if let Some(failure) = shutdown.failure {
        eprintln!("shutdown failed for {}: {}", failure.id, failure.error);
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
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
    for id in manager.plugins().map(|record| record.metadata().id.clone()) {
        print_state(manager, &id);
    }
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
