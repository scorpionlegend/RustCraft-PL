# Native trust-boundary review

**Review date:** 2026-12-21  
**Scope:** RCPL native loading and host/plugin boundary in `rcpl-loader`,
`rcpl-abi`, `rcpl-runtime`, and `rcpl-sdk`.

## Result

No new implementation defect was identified in the reviewed paths under RCPL's
documented assumption that in-process native plugins are trusted code. This is
not a claim that hostile native plugins are safe: once mapped, a plugin has the
host process's privileges and can bypass every in-process policy.

## Boundary checks

| Area | RCPL behavior | Security consequence |
| --- | --- | --- |
| Discovery and inspection | Scans configured roots, filters library filenames, canonicalizes paths, and checks configured artifact hooks before opening. Opening and calling the descriptor getter execute native code. | A directory entry is not inert data. Do not discover untrusted files in the host process. |
| Authorization | `PluginPolicy::check` receives inspected metadata before instance creation. Checksum and signature hooks are optional, host-defined, and run before opening. | Metadata policy cannot protect the descriptor inspection phase. Default policy and artifact hooks accept unless the host rejects. |
| Descriptor parsing | Checks a fixed header, magic, alignment, minimum/maximum size, ABI compatibility, bounded strings/lists, metadata, and required entry points; copies retained metadata. | These checks reduce accidental malformed input but cannot validate arbitrary pointers or dishonest native code. |
| Artifact integrity | Canonicalizes a path and invokes checksum/signature hooks, then opens the path separately. Load repeats these checks and verifies metadata consistency with registration. | A file-replacement race remains between verification and loading. Use protected install roots and OS code-signing controls where this matters. |
| Host callbacks and services | Callback panics are caught; strings and service pointers follow the ABI's borrowed/opaque ownership contract. | A plugin can still pass invalid pointers or misuse a service pointer. Host services must be narrow, thread-safe, and defensive. |
| Lifecycle and unload | Lifecycle calls are serialized; failed stop prevents unload, and failed shutdown can intentionally leak the library and host context. | Calls are synchronous and have no timeout. RCPL cannot detect a plugin that falsely reports successful stop while worker threads remain active. |
| Symbol resolution | Lookup is scoped to the plugin library; the returned symbol is guarded by a manager borrow. | The host still owns the symbol signature, invocation safety, and not using a copied address after the guard ends. |
| OS loading | Uses platform dynamic loaders; Unix uses `RTLD_NOW | RTLD_LOCAL`, and Windows avoids the current working directory in its search flags. | Loader flags reduce accidental collisions, not plugin authority or dependency-chain risk. |

## Required host posture

1. Treat plugin installation and discovery as code execution. Restrict roots to
   administrator- or user-controlled installation directories as appropriate.
2. Configure meaningful identity/capability policy. Do not treat metadata
   capability names as enforcement by themselves.
3. If integrity matters, implement checksum/signature verification with
   maintained algorithms, protected trust roots, revocation handling, and
   fail-closed behavior. Protect verified files against replacement.
4. Expose only narrow host services. Validate authorization on each privileged
   operation and make service acquire/release ownership explicit.
5. For plugins that are not trusted with host-process privileges, use a
   separately sandboxed process and IPC. In-process policy hooks cannot provide
   isolation, timeouts, or resource limits.

This review is a source-level boundary assessment, not a penetration test,
formal verification, or audit of a host application's policy implementation.
Revisit it when loader flags, descriptor parsing, policy ordering, callbacks,
or lifecycle/unload behavior change.
