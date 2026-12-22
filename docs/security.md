# Security model

See the [native trust-boundary review](security-review.md) for the latest
source-level assessment of loading, policy ordering, callbacks, and unload
behavior.

## The short version

**RCPL is not a sandbox.** A native plugin is machine code loaded into the host process. It can call any system API available to the host, read or modify host memory, open files, use the network, and crash or compromise the process.

RCPL validates interfaces and manages lifetimes. It does not and cannot make an untrusted native library safe.

## Trust model

A plugin is trusted code unless the host places it in a separate, restricted process or uses operating-system isolation. The host decides what to install and what services to expose.

RCPL assumes:

- The host application is trusted.
- The host's policy is trusted.
- A plugin may be buggy or malicious; the host should only load code it trusts.
- The ABI is a compatibility contract, not a security boundary.

## What RCPL does provide

- Explicit ABI version checks before using a plugin.
- Descriptor magic, size, alignment, and metadata validation.
- Bounded string and list lengths while copying descriptor data.
- Missing-entry-point checks.
- Fixed-capacity, caller-owned error buffers instead of unbounded ABI allocations.
- Opaque handles and no host dereference of plugin state.
- Panic guards on the plugin side and panic containment in host callbacks.
- Host-controlled discovery paths and deterministic filename filtering.
- Host policy before a plugin instance is created. Discovery inspection already executes native descriptor code unless the host's artifact hooks reject it first.
- Host-owned checksum and signature hooks that run before the native library is opened. RCPL supplies no algorithms, keys, trust roots, or signature format.
- No unloading while a stop failure indicates plugin code may still run.
- RCPL resolves plugin symbols from a specific library handle; Unix libraries open with `RTLD_LOCAL`, and Windows loading avoids the current directory through search flags. These reduce accidental symbol and path collisions; they do not restrict what loaded code can do.
- Intentional resource leaks rather than use-after-unload when shutdown fails.

These reduce accidental breakage. They do not stop malicious code.

## What RCPL does not provide

RCPL does **not** provide:

- memory isolation or a process boundary,
- syscall filtering,
- filesystem or network restrictions,
- CPU or memory limits,
- capability enforcement,
- code signing, signature verification, or trust-on-first-use,
- protection from a malicious descriptor or entry point,
- protection from a plugin that corrupts the host heap,
- protection from a plugin that spawns threads and ignores the stop contract,
- protection from a plugin that never returns from a lifecycle call,
- protection from a plugin that aborts the process,
- safe recovery after a plugin's stop function fails,
- sandboxing of services the host chooses to expose.

When configured, the host's checksum and signature hooks run before a candidate is opened. ABI validation still happens *after* native code has been mapped and the descriptor getter called. Once opened, a malicious library can execute during loading through platform initializers or the descriptor getter.

The hooks verify a path and then the loader opens that path later. An attacker who can replace the file between those operations can defeat the check. Use filesystem permissions, trusted directories, and operating-system code-signing controls where that race matters.

## Checksum and signature hooks

`PluginPolicy::check_checksum` and `check_signature` are integration points, not
implementations. The host chooses the digest, signature scheme, key material,
trust roots, revocation policy, and failure behavior. RCPL passes an opaque
artifact path and runs the hooks before opening the library.

Passing these hooks means only that the host's code returned success. It is not
an RCPL trust decision, and RCPL does not claim a plugin is trustworthy.

## Native code cannot be validated structurally

RCPL can check that a descriptor claims the right magic, size, and version. It can check that pointers are non-null and lengths are plausible. It cannot prove that:

- a pointer refers to valid memory,
- a string is actually UTF-8 despite claiming a valid pointer,
- a function pointer has the claimed signature,
- a plugin will return,
- a plugin has not modified host memory.

A malicious native plugin can lie about all of these. That is inherent to in-process native loading.

## Host-defined services and permissions

RCPL exposes no application APIs by default. If a host provides services through `HostServices`, that host must define and enforce its own permissions.

Recommendations:

- Return the narrowest possible service object.
- Validate the plugin's identity and capabilities in `PluginPolicy` before loading.
- Do not hand out raw pointers to rich application objects.
- Use opaque, versioned service structs with explicit ownership.
- Revalidate on every privileged operation, not just plugin load.
- Prefer a separate process for untrusted plugins.

RCPL's `capabilities` metadata is just a set of host-defined names. It is not an enforced permission system.

## Unload hazards

Unloading a library while any of its code or data is still in use causes undefined behavior. RCPL:

- keeps the library loaded until the plugin instance is destroyed,
- refuses to unload after a failed stop,
- leaks the library and host context when a manager is dropped after a shutdown failure.

A plugin that returns success from stop while leaving a worker running violates the ABI. RCPL cannot detect that. Plugins must join their work.

Batch activation rollback is a resource-management aid, not a transaction. It can unload plugins activated by the batch, but it cannot undo files written, messages sent, or other plugin side effects. Recovery after a failed stop or unload is refused for the same unload-safety reason.

## Panics and aborts

Rust panics must not unwind through `extern "C"`. The SDK supplies guards for plugin entry points, and the runtime catches host callback panics. A plugin built with `panic = "abort"` still aborts the process on panic. A plugin can also call `std::process::abort` directly.

## Discovery risks

Discovery loads every candidate with a native library extension in configured directories to read its descriptor. This executes candidate code. Therefore:

- Only scan directories the user or host controls.
- Prefer a dedicated plugin directory over broad system or download folders.
- Treat filenames and metadata as untrusted input.
- Apply signatures or allowlists outside RCPL when the trust level warrants it.

RCPL canonicalizes paths, sorts entries, does not follow symbolic links during discovery, and uses platform-scoped loading. These are robustness measures, not isolation.

## Error handling and denial of service

A plugin can hang in `create`, `start`, `stop`, or `destroy`. RCPL makes synchronous calls and has no timeout. A host that loads untrusted native code should isolate it in a child process if it needs enforceable timeouts.

A plugin can also allocate unbounded memory. RCPL does not impose quotas.

## Recommendations by trust level

### Fully trusted first-party plugins

In-process loading is reasonable. Use ABI checks, tests, and a controlled plugin directory.

### Reviewed third-party plugins

In-process may be acceptable with signatures, allowlists, least-privilege OS accounts, and careful service design. Remember that review can miss malicious code.

### Untrusted plugins

Do not load them into the main process. Run a separate host process with OS sandboxing, communicate over a narrow IPC protocol, and treat plugin output as untrusted. RCPL's native ABI can still define the plugin interface inside that process, but RCPL itself does not provide the sandbox.

## Reporting security issues

Include the affected crate and version, a minimal reproduction, platform, and expected versus actual behavior. Do not include real secrets in a report.
