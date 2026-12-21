use rcpl_loader::library_file_name;
use rcpl_runtime::{ActivationOptions, PluginManager};
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const SAMPLES: usize = 15;
const INSPECTIONS_PER_SAMPLE: usize = 100;

fn main() {
    let (healthy, dependent) = build_fixtures();
    bench_inspection(&healthy);
    bench_activation_ordering(&healthy, &dependent);
}

fn build_fixtures() -> (PathBuf, PathBuf) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root");
    let target = root.join("target").join("rcpl-bench-fixtures");
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .current_dir(&root)
        .arg("build")
        .arg("--target-dir")
        .arg(&target)
        .args(["-p", "healthy-plugin", "-p", "dependent-plugin"])
        .output()
        .expect("build benchmark plugin fixtures");
    assert!(
        output.status.success(),
        "building benchmark plugins failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let directory = target.join("debug");
    let library = |name: &str| {
        let path = directory.join(library_file_name(name));
        assert!(
            path.is_file(),
            "missing benchmark fixture {}",
            path.display()
        );
        path
    };
    (library("healthy_plugin"), library("dependent_plugin"))
}

fn bench_inspection(path: &Path) {
    let mut manager = PluginManager::builder().build();
    manager
        .register_library(path)
        .expect("register inspection fixture");

    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let start = Instant::now();
        for _ in 0..INSPECTIONS_PER_SAMPLE {
            black_box(
                manager
                    .register_library(black_box(path))
                    .expect("inspect plugin"),
            );
        }
        samples.push(start.elapsed() / INSPECTIONS_PER_SAMPLE as u32);
    }
    report("descriptor inspection (uncached)", samples);
}

fn bench_activation_ordering(healthy: &Path, dependent: &Path) {
    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let mut manager = PluginManager::builder().build();
        manager
            .register_library(healthy)
            .expect("register dependency fixture");
        manager
            .register_library(dependent)
            .expect("register dependent fixture");

        let start = Instant::now();
        let report = manager
            .activate_all_with(ActivationOptions::default())
            .expect("activate dependency graph");
        let elapsed = start.elapsed();
        assert_eq!(report.activated.len(), 2);
        samples.push(elapsed);
        manager.shutdown_all();
    }
    report(
        "activation ordering (2-plugin chain, includes lifecycle)",
        samples,
    );
}

fn report(name: &str, mut samples: Vec<Duration>) {
    samples.sort_unstable();
    let median = samples[samples.len() / 2];
    println!("{name}: median {median:?} over {} samples", samples.len());
}
