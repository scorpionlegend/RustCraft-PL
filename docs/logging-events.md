# Log and event routing

RCPL exposes three distinct callbacks through `HostServices`:

- `log(level, message)` receives diagnostic messages written by plugins.
- `event(event)` receives structured manager lifecycle events such as
  `discovered`, `loading`, `started`, and `failed`.
- `plugin_event(name, payload)` receives application-defined events emitted by
  plugins. The name and payload are borrowed strings; define and validate your
  own payload format.

These callbacks may run on plugin threads. A `HostServices` implementation must
be `Send + Sync`, should return quickly, and must not retain borrowed strings
without copying them. Avoid doing GUI work, blocking I/O, or calling back into
manager operations directly from a callback. Prefer forwarding owned messages
to the host's normal event loop or logging pipeline.

Manager lifecycle events contain the plugin ID, canonical library path, ABI
version, event kind, optional failure stage/message, and optional correlation
ID. Correlation IDs group events from a lifecycle sequence within one manager
instance; they are not globally unique across processes. Plugin logs remain
unattributed, but `HostServices::plugin_event_from` receives the emitting
plugin's identity, canonical path, and ABI version. Its default implementation
forwards to `plugin_event`, preserving existing host behavior.

## GUI hosts

Send owned callback data to the GUI's main-thread dispatcher. Do not update UI
widgets from the callback thread. An unbounded standard channel is convenient
for a small example; production applications should choose an appropriate
bounded queue, backpressure, and drop/coalescing policy.

```rust
use rcpl_runtime::{HostServices, LogLevel, PluginEvent};
use std::sync::mpsc::Sender;

enum UiMessage {
    PluginLog { level: LogLevel, message: String },
    Lifecycle(PluginEvent),
    PluginEvent { name: String, payload: String },
}

struct GuiHost {
    ui_tx: Sender<UiMessage>,
}

impl HostServices for GuiHost {
    fn log(&self, level: LogLevel, message: &str) {
        let _ = self.ui_tx.send(UiMessage::PluginLog {
            level,
            message: message.to_owned(),
        });
    }

    fn event(&self, event: &PluginEvent) {
        let _ = self.ui_tx.send(UiMessage::Lifecycle(event.clone()));
    }

    fn plugin_event(&self, name: &str, payload: &str) {
        let _ = self.ui_tx.send(UiMessage::PluginEvent {
            name: name.to_owned(),
            payload: payload.to_owned(),
        });
    }
}
```

Drain the receiver on the UI thread and render messages there. If the UI only
needs the newest status for a plugin, coalesce lifecycle updates by plugin ID
instead of allowing an unbounded queue to grow.

## CLI hosts

Keep diagnostics on stderr so normal command output remains script-friendly.
Use the event kind's stable string form, include correlation IDs when present,
and print failure details explicitly.

```rust
use rcpl_runtime::{HostServices, LogLevel, PluginEvent};

struct CliHost;

impl HostServices for CliHost {
    fn log(&self, level: LogLevel, message: &str) {
        eprintln!("[plugin {level:?}] {message}");
    }

    fn event(&self, event: &PluginEvent) {
        let context = event.context();
        eprintln!(
            "[manager] kind={} plugin={} path={} abi={} correlation={:?}",
            event.kind(),
            context.plugin_id(),
            context.library_path().display(),
            context.abi_version(),
            event.correlation_id(),
        );
        if let Some(failure) = event.failure() {
            eprintln!(
                "[manager] failure stage={} message={}",
                failure.stage(),
                failure.message()
            );
        }
    }

    fn plugin_event(&self, name: &str, payload: &str) {
        eprintln!("[plugin event] {name}: {payload}");
    }

    fn plugin_event_from(
        &self,
        context: &rcpl_runtime::PluginContext,
        name: &str,
        payload: &str,
    ) {
        eprintln!(
            "[plugin event] plugin={} name={name}: {payload}",
            context.plugin_id()
        );
    }
}
```

For machine-readable output, serialize into a documented JSON-lines or other
structured format, escaping plugin-provided strings. Avoid mixing that output
with human-readable messages on stdout.

## Service and daemon hosts

Forward callback data to the service's structured logging and telemetry
pipeline. Include stable fields rather than only formatting a message:
event kind, plugin ID, library path, ABI version, correlation ID, failure
stage, and severity. Treat plugin event names and payloads as untrusted input:
apply size limits, validation, redaction, and cardinality controls before
indexing or exporting them.

Callbacks are synchronous from the caller's perspective. If a backend can block,
enqueue to a bounded worker queue and return promptly. Define what happens when
the queue is full (for example, drop low-severity logs, coalesce status events,
or count dropped messages); do not silently block plugin threads indefinitely.
Use a shutdown sequence that stops accepting callbacks, drains or abandons the
queue according to policy, and then joins workers.

Keep lifecycle events separate from plugin-defined events in telemetry. The
former describe manager state transitions; the latter are application-level
messages whose schema belongs to the plugin/host contract. Correlation IDs are
useful for grouping manager transitions, but should be combined with a
process/instance identifier for cross-process telemetry.

## Routing checklist

- Copy borrowed strings before retaining or queueing them.
- Handle `LogLevel::Unknown(_)` and future non-exhaustive event kinds safely.
- Keep callbacks thread-safe, fast, and non-panicking.
- Use `plugin_event_from` when emitted events need plugin attribution; logs
  currently do not include lifecycle context.
- Avoid recursive logging from the host callback into the same plugin/host path.
- Set queue limits, retention, and privacy rules appropriate to the host.
