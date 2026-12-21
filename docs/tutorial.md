# Integrating RCPL: empty binary crate to working host

This tutorial builds a tiny host application from scratch. It uses only
`rcpl-runtime`; no RustCraft code is involved.

## 1. Create the crate

```text
cargo new rcpl-demo --bin
cd rcpl-demo
```

Add RCPL to `Cargo.toml`. Adjust the path to your checkout:

```toml
[dependencies]
rcpl-runtime = { path = "../RustCraft PL/crates/rcpl-runtime" }
```

## 2. Write the host

Replace `src/main.rs` with:

```rust
use rcpl_runtime::{HostServices, LogLevel, PluginEvent, PluginManager};
use std::env;
use std::process::ExitCode;
use std::sync::Arc;

struct ConsoleHost;

impl HostServices for ConsoleHost {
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
    let directory = env::args().nth(1).unwrap_or_else(|| "plugins".to_owned());
    let mut manager = PluginManager::builder()
        .search_path(directory)
        .host_services(Arc::new(ConsoleHost))
        .build();

    let discovery = manager.discover();
    println!("discovered: {:?}", discovery.discovered);
    for failure in discovery.failures {
        eprintln!(
            "discovery failure at {}: {}",
            failure.path.display(),
            failure.error
        );
    }

    let activation = match manager.activate_all() {
        Ok(report) => report,
        Err(error) => {
            eprintln!("dependency resolution failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    println!("activated: {:?}", activation.activated);
    for failure in activation.failures {
        eprintln!("activation failed for {}: {}", failure.id, failure.error);
    }

    let shutdown = manager.shutdown_all();
    println!("unloaded: {:?}", shutdown.unloaded);
    if let Some(failure) = shutdown.failure {
        eprintln!("shutdown failed for {}: {}", failure.id, failure.error);
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
```

## 3. Add a plugin

From the RCPL workspace, build the example plugin:

```text
cargo build -p example-plugin
```

Create a `plugins` directory next to the tutorial crate and copy the native
library into it:

| Platform | File |
| --- | --- |
| Windows | `target/debug/example_plugin.dll` |
| Linux | `target/debug/libexample_plugin.so` |
| macOS | `target/debug/libexample_plugin.dylib` |

The tutorial should now look like:

```text
rcpl-demo/
├── Cargo.toml
├── plugins/
│   └── example_plugin.dll
└── src/
    └── main.rs
```

## 4. Run it

```text
cargo run
```

Expected flow:

1. Discovery opens the library, validates the descriptor, copies metadata, and
   unloads the inspection copy.
2. Activation revalidates the library, calls `create`, then `start`.
3. The plugin logs through `HostServices` and emits an application event.
4. Shutdown calls `stop`, destroys the instance, and unloads the library.

A clean run ends with the plugin state `Unloaded` and no shutdown failure.

## 5. Add a policy

The default policy accepts everything. A real host should decide what it
trusts. For example:

```rust
use rcpl_runtime::{PluginCandidate, PluginPolicy, PolicyError};

struct RequireDemoCapability;

impl PluginPolicy for RequireDemoCapability {
    fn check(&self, candidate: PluginCandidate<'_>) -> Result<(), PolicyError> {
        if candidate.metadata.has_capability("example.echo") {
            Ok(())
        } else {
            Err(PolicyError::new("plugin does not declare example.echo"))
        }
    }
}
```

Then add `.policy(Arc::new(RequireDemoCapability))` to the builder.

Policy runs after discovery inspection but before a plugin instance is created.
Discovery already executes native descriptor code, so only scan directories you
trust.

## 6. Where to go next

- [Host integration](integration.md) for services, metadata requirements, and
  host-defined plugin APIs.
- [Plugin ABI](plugin-abi.md) for the native contract.
- [Security model](security.md) before loading third-party native code.
- `examples/example-host` for a complete host with services and policies.
- `examples/example-plugin` for a complete native plugin.
