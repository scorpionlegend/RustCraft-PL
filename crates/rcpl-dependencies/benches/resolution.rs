use rcpl_dependencies::{DependencyGraph, ResolutionOptions};
use rcpl_metadata::{parse_version, DependencySpec, PluginId, PluginMetadata};
use std::hint::black_box;
use std::time::Instant;

const PLUGINS: usize = 1_000;
const SAMPLES: usize = 25;
const ITERATIONS_PER_SAMPLE: usize = 100;

fn main() {
    let graph = chain(PLUGINS);
    let options = ResolutionOptions::default();
    let mut samples = Vec::with_capacity(SAMPLES);

    for _ in 0..SAMPLES {
        let start = Instant::now();
        for _ in 0..ITERATIONS_PER_SAMPLE {
            let resolution = graph
                .resolve_all(black_box(&options))
                .expect("resolve benchmark graph");
            black_box(resolution);
        }
        samples.push(start.elapsed() / ITERATIONS_PER_SAMPLE as u32);
    }

    samples.sort_unstable();
    println!(
        "dependency resolution / activation-order planning ({}-plugin chain): median {:?} over {} samples",
        PLUGINS,
        samples[samples.len() / 2],
        samples.len()
    );
}

fn chain(size: usize) -> DependencyGraph {
    let version = parse_version("1.0.0").expect("valid benchmark version");
    let mut plugins = Vec::with_capacity(size);
    for index in 0..size {
        let id =
            PluginId::new(format!("bench.plugin.{index:04}")).expect("valid benchmark plugin id");
        let mut metadata =
            PluginMetadata::new(id, format!("Benchmark plugin {index}"), version.clone());
        if index > 0 {
            let dependency_id = format!("bench.plugin.{:04}", index - 1);
            metadata.add_dependency(
                DependencySpec::parse(&dependency_id, "^1", false)
                    .expect("valid benchmark dependency"),
            );
        }
        plugins.push(metadata);
    }
    DependencyGraph::from_plugins(plugins).expect("valid benchmark graph")
}
