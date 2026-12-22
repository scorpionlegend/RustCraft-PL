# Recommended plugin installation layouts

RCPL does not impose an installation layout: the host chooses discovery
directories. These recommendations favor least privilege, clear ownership,
predictable upgrades, and safe multi-user behavior.

A layout is not a trust boundary. Native plugins are trusted code, and the host
must still apply path, checksum, signature, and capability policy.

## General rules

1. **Install code in read-only roots.** Never put plugins in a directory the
   plugin itself can rewrite.
2. **Keep writable data elsewhere.** Plugin databases, caches, logs, and
   settings belong in per-user or per-machine data directories, not beside the
   library.
3. **Use one directory per plugin.** Keep the library, its sidecar manifest,
   signatures, and private resources together.
4. **Avoid multiple discoverable versions of one plugin id.** RCPL rejects
   duplicate ids during registration. If versions are kept on disk, only one
   may be visible to discovery at a time.
5. **Keep dependencies resolvable.** Windows search is restricted to the plugin
   directory and standard locations. Linux and macOS plugins should use their
   platform's loader path mechanisms or bundle dependencies.
6. **Do not scan broad directories.** Configure narrow plugin roots and reject
   paths outside them with `PluginPolicy`.
7. **Use canonical paths.** RCPL canonicalizes paths and does not follow
   symlinks during discovery.
8. **Separate per-user and machine-wide roots.** A privileged process should
   not silently load plugins from user-writable directories.
9. **Verify what you install.** Use the host's checksum and signature hooks
   where appropriate. RCPL provides hooks, not trust; the host chooses
   algorithms, keys, and trust roots.
10. **Never install in the current working directory.** The Windows loader path
    in RCPL deliberately avoids the current directory.

## Native loader search behavior

RCPL canonicalizes the plugin path and opens that exact library. The operating
system loader then resolves the plugin's dependent libraries according to the
platform rules below. This is separate from RCPL's plugin discovery paths:
adding a directory as a plugin search root does not configure native dependency
search.

| Platform | How RCPL opens the plugin | How dependent libraries are found |
| --- | --- | --- |
| Windows | `LoadLibraryExW` with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR` and `LOAD_LIBRARY_SEARCH_DEFAULT_DIRS`. | The plugin's directory plus the Windows default locations (application directory, `System32`, and process-added user directories). The current working directory is not added. |
| Linux | `dlopen` on the canonical path with `RTLD_NOW \| RTLD_LOCAL`. | ELF dynamic-loader rules, including the object's `RPATH`/`RUNPATH`, `LD_LIBRARY_PATH`, the loader cache, and standard library directories. The plugin directory is not automatically added as a general search directory. |
| macOS | `dlopen` on the canonical path with `RTLD_NOW \| RTLD_LOCAL`. | `dyld` install names and run-path rules, including `@loader_path`, `@rpath`, and applicable environment configuration. The plugin directory is not automatically added as a general search directory. |

`RTLD_NOW` requests immediate resolution of the plugin's undefined symbols;
`RTLD_LOCAL` keeps its symbols local rather than making them available for
unrelated later loads. A successful open therefore means required symbols were
resolved, not that the plugin's optional runtime operations will succeed.

For portable packaging, keep Windows dependent DLLs beside the plugin (or in a
trusted default location). On Linux, give private dependencies an appropriate
`$ORIGIN`-relative `RUNPATH`. On macOS, use suitable install names such as
`@loader_path` and `@rpath`. Environment-based search paths are process-wide or
subject to operating-system restrictions; do not rely on them as an isolation or
trust boundary.

## Common plugin directory shape

A host-private layout that works on all three platforms:

```text
plugins/
└── com.example.echo/
    ├── example_plugin.dll          # or libexample_plugin.so / .dylib
    ├── example_plugin.rcpl.toml    # optional sidecar manifest
    ├── example_plugin.rcpl.sig     # host-defined signature file
    ├── example_plugin.sha256      # host-defined checksum file
    └── resources/
        └── ...
```

Set the manager's discovery root to `plugins/` and enable recursive discovery
if plugins live in subdirectories, or register each library path directly.

The `.rcpl.toml`, `.rcpl.json`, `.sig`, and `.sha256` names are host conventions.
RCPL natively understands the sidecar manifest naming only when
`ManifestMetadataSource::toml_sidecar()` or `json_sidecar()` is used.

## Windows

### Per-user installation

```text
%LOCALAPPDATA%\
└── Programs\
    └── ExampleVendor\
        └── ExampleApp\
            └── plugins\
                └── com.example.echo\
                    ├── example_plugin.dll
                    ├── example_plugin.rcpl.toml
                    └── resources\
```

- Code and architecture-specific binaries: `%LOCALAPPDATA%\Programs\<Vendor>\<App>\plugins`
- Writable plugin data: `%LOCALAPPDATA%\<Vendor>\<App>\plugin-data\<plugin-id>`
- Roaming configuration: `%APPDATA%\<Vendor>\<App>`
- Cache/logs: `%LOCALAPPDATA%\<Vendor>\<App>\cache` and `logs`

### Machine-wide installation

```text
%ProgramFiles%\
└── ExampleVendor\
    └── ExampleApp\
        └── plugins\
            └── com.example.echo\
                └── example_plugin.dll
```

Machine-wide installation normally requires administrator rights. Do not place
loadable code in a user-writable `%ProgramData%` subtree for a privileged host.

### Windows-specific guidance

- Keep dependent DLLs next to the plugin or in a trusted system location.
  RCPL loads with the plugin directory in the DLL search path.
- Do not add plugin directories to `PATH` or rely on the current directory.
- Restrict ACLs so only the installing user or administrators can modify the
  plugin directory. A user-writable directory in a privileged host is a DLL
  hijacking risk.
- Use Authenticode/code-signing policy and the host checksum/signature hooks
  where appropriate.
- Long paths should stay under a managed root; RCPL passes canonical paths to
  the loader.
- Uninstall should unload the plugin first. Windows normally keeps a loaded DLL
  mapped until all references are released.

## Linux

### System installation

For distribution packages:

```text
/usr/lib/<app>/
└── plugins/
    └── com.example.echo/
        ├── libexample_plugin.so
        └── resources/
```

Alternatively, a self-contained third-party installation can use:

```text
/opt/<vendor>/<app>/
└── plugins/
    └── com.example.echo/
        └── libexample_plugin.so
```

Host-owned configuration and data should not be written under `/usr`:

- Machine config: `/etc/<app>/`
- Shared read-only app data: `/usr/share/<app>/`
- Per-user config: `$XDG_CONFIG_HOME/<app>` (default `~/.config/<app>`)
- Per-user data: `$XDG_DATA_HOME/<app>` (default `~/.local/share/<app>`)
- Per-user cache: `$XDG_CACHE_HOME/<app>` (default `~/.cache/<app>`)

### Per-user installation

```text
~/.local/
├── lib/<app>/plugins/com.example.echo/libexample_plugin.so
└── share/<app>/plugin-data/com.example.echo/
```

Package managers own `/usr`; user plugins belong under the user's XDG or
`~/.local` roots.

### Linux-specific guidance

- Directories and libraries should be owned by root (system) or the user
  (per-user), never world-writable.
- Avoid `LD_LIBRARY_PATH` and `LD_PRELOAD` for plugin discovery.
- If the plugin ships private dependencies, set a suitable `$ORIGIN`-relative
  `RUNPATH` or place them in the plugin's private directory.
- On multiarch distributions, include an architecture component if needed:
  `/usr/lib/x86_64-linux-gnu/<app>/plugins`.
- Distro sandboxes and bundles (Flatpak, Snap, AppImage) use their own private
  prefixes. Keep the layout inside the bundle and use the host's normal
  discovery configuration.
- A sidecar manifest may live beside the library, or in
  `/usr/share/<app>/plugins/` if the host uses `ManifestMetadataSource::toml_at`
  with an exact path.
- Uninstall should stop and unload the plugin before removing files. On Unix,
  unlinking a loaded library does not necessarily unmap it immediately.

## macOS

### App bundle

```text
ExampleApp.app/
└── Contents/
    ├── MacOS/
    │   └── ExampleApp
    ├── Frameworks/
    ├── PlugIns/
    │   └── com.example.echo/
    │       ├── libexample_plugin.dylib
    │       ├── example_plugin.rcpl.toml
    │       └── resources/
    └── Resources/
```

- Put third-party plugin code under `Contents/PlugIns` or another app-private
  code directory.
- Put shared host frameworks under `Contents/Frameworks`.
- Put read-only resources under `Contents/Resources`.

### Per-user and machine-wide locations

```text
~/Library/Application Support/<App>/Plugins/<plugin-id>/
/Library/Application Support/<App>/Plugins/<plugin-id>/
```

- Per-user data: `~/Library/Application Support/<App>/PluginData/<plugin-id>`
- Caches: `~/Library/Caches/<App>`
- Preferences: `~/Library/Preferences/<bundle-id>.plist` or the app's own config
- Sandboxed apps should use their container:
  `~/Library/Containers/<bundle-id>/Data/Library/Application Support/...`

### macOS-specific guidance

- Use `.dylib` for plain shared libraries. RCPL does not require a `.bundle` or
  framework wrapper.
- Sign nested code from the inside out. Sign plugins with the appropriate
  Developer ID and hardened-runtime settings. Do not rely on `codesign --deep`
  as a signing strategy.
- If library validation is enabled, a plugin signed by a different team may be
  rejected by the OS unless the host has an explicit entitlement. Relaxing
  library validation weakens a protection and should be a deliberate decision.
- Notarization and quarantine are host/OS concerns; RCPL does not bypass them.
- Ship universal binaries or separate `arm64`/`x86_64` directories if the host
  supports multiple architectures.
- Uninstall should stop and unload the plugin before removing its dylib.
- On macOS, `dlclose` releases RCPL's loader handle but may not immediately
  unmap a Rust-built plugin: dyld can retain images that use thread-local
  runtime state. `PluginState::Unloaded` means the plugin lifecycle ended and
  RCPL released its handle; do not rely on the image being unmapped or its
  process-global state being reset.

## Discovery order and precedence

A host should define a short, explicit list of roots. For example:

| Platform | Typical user root | Typical system root |
| --- | --- | --- |
| Windows | `%LOCALAPPDATA%\...\plugins` | `%ProgramFiles%\...\plugins` |
| Linux | `~/.local/lib/<app>/plugins` | `/usr/lib/<app>/plugins` |
| macOS | `~/Library/Application Support/<App>/Plugins` | `/Library/Application Support/<App>/Plugins` |

Because duplicate plugin ids are rejected, do not scan overlapping roots that
contain the same plugin. Either use disjoint roots, or select one root per
plugin before registration.

Search order should be documented in the host and combined with policy. For a
privileged process, machine-wide signed plugins may be preferred. For a normal
desktop app, per-user plugins may be enabled explicitly by the user.

## Configuration and plugin data

Keep these separate from installed code:

```text
<config-root>/<app>/
├── plugins.toml          # enable/disable list, search roots, policy settings
└── plugin-settings/<plugin-id>.toml

<data-root>/<app>/
└── plugin-data/<plugin-id>/
    ├── database.sqlite
    └── assets/
```

The host owns the enable list. Do not disable a plugin by making its library
unreadable while it is loaded; unload it through `PluginManager` first.

## Upgrades and uninstalls

- Stage the new plugin directory, verify it, then atomically rename it into
  place.
- Do not replace a loaded library. Stop and unload the plugin first.
- Stop accepting new work, call `stop`, confirm success, destroy the instance,
  then unload.
- If shutdown fails, keep the plugin loaded and report the failure. Do not
  force-delete its files underneath executing code.
- Preserve user data and configuration across upgrades unless the user asks to
  remove it.
- Remove signatures, manifests, and resources with the plugin.
- Package-manager uninstalls should coordinate with a running host through the
  host's plugin manager, not delete files underneath it.

## Development builds

Use workspace `target/debug` or `target/release` directly only during
development, as the examples do. Do not treat a build directory as an installed
plugin root: it has no stable permissions, signatures, or ownership model.
