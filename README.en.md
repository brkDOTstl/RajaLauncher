# RajaLauncher

[日本語](./README.md) | **English**

A modern cross-variant Windows desktop launcher and management suite for **beatoraja / LR2oraja / Endless Dream**, built with **Rust + Tauri v2 + React + TypeScript + Tailwind CSS v4**. It brings multi-core version switching, fast difficulty table & song library updates, live-preview skin customization, decoupled JavaAgent MOD & IR management, and a dynamic JAR-based Plugin UI Extension Host into a single lightweight desktop app.

Full **日本語 / English / 简体中文** UI localization is built in (automatic OS locale detection with instant manual switching), along with **Light / Dark** theme support.

---

## Download & Quick Start

### 1. Choose a Release Package

[GitHub Releases](../../releases) provides two distribution options:

| Package | Contents | Best For |
| --- | --- | --- |
| **`RajaLauncher-v1.1.0-win64-with-runtime.zip`** *(Recommended)* | `RajaLauncher.exe` + bundled **Java Full JRE with JavaFX** (`runtime/`) + **headless Everything engine** (`runtime/everything/`) | **Zero separate Java setup** — extract next to your beatoraja folder or anywhere on disk and launch immediately |
| **`RajaLauncher.exe`** *(Standalone)* | Launcher executable only | Users who already have a JavaFX-capable JRE in `<game>/jre` or on their system, or for updating an existing setup |

```text
RajaLauncher/
├── RajaLauncher.exe
└── runtime/
    ├── bin/java.exe          # Bundled Java Full JRE (with JavaFX)
    ├── release
    └── everything/
        └── Everything.exe    # Headless Everything engine for fast song DB indexing
```

### 2. Launch & Portable Mode

1. Extract `RajaLauncher-v1.1.0-win64-with-runtime.zip` and run `RajaLauncher.exe`.
2. Click **Add Instance** in the sidebar and select your beatoraja / LR2oraja / Endless Dream directory (if you place `RajaLauncher.exe` directly inside a beatoraja folder, that directory is auto-registered on first launch).
3. Core JARs, Java runtimes, IR plugins, and JavaAgent mods are detected automatically — click **Play** to launch.

#### Configuration Storage (`launcher_data.json`) & Portable Mode

- **Portable Mode**: If any of the following exist next to `RajaLauncher.exe`, RajaLauncher stores `launcher_data.json` alongside the executable:
  - `portable.flag` (an empty file is sufficient)
  - `beatoraja.jar` or `config_sys.json` (when placed directly inside a beatoraja directory)
  - An existing `launcher_data.json`
- **Standard Mode**: Otherwise, settings are stored at `%APPDATA%\RajaLauncher\launcher_data.json`.

---

## Key Features

### Multi-Instance & Core Version Manager (Play)
- **Auto-Detection Across Variants**: Detects **Stock beatoraja**, **LR2oraja**, **Endless Dream**, and **Arena** builds (scanning JARs for `bms.player.beatoraja.MainLoader` and built-in IR classes) within the same directory and lets you switch instantly.
- **Direct Launch & Configurator**: Launch straight into the game (`-s`, skipping the legacy JavaFX configurator) or open the native configurator, with a live copyable launch command preview.
- **Quick Presets**: Save and switch between combinations of core JAR, enabled mods, and enabled IR plugins in one click.
- **One-Click `.bat` Script Importer**: Inspects legacy `.bat` launch scripts to import core JAR, JVM flags, and `-javaagent` mod entries automatically.
- **Single-Chart Quick Launch**: Launch individual `.bms` / `.bme` / `.bml` / `.pms` / `.bmson` charts directly in Play, Autoplay (`-a`), Practice (`-p`), or Replay (`-r1`) mode.

### Difficulty Table & Song Library Manager (Library)
- **Fast Pure-Rust Concurrent Difficulty Table Fetcher & Updater**:
  - Windows system proxy aware (respects Windows Internet Settings proxy and standard proxy environment variables).
  - Follows HTTP `308` and cross-protocol (`http` ↔ `https`) redirects.
  - Writes atomic beatoraja-compatible `.bmt` files (GZIP-compressed LibGDX JSON, `sha256(url).bmt`) with content-hash change detection and clear upstream error reporting.
  - Includes a curated catalog of popular BMS difficulty tables, search & status filters (All / Missing / Updates), and concurrent batch check/update with live progress.
- **Fast Incremental `songdata.db` Refresh**:
  - Powered by optional headless **Everything** integration (`runtime/everything/Everything.exe` — zero-admin, zero-tray folder indexing scoped strictly to your `bmsroot` chart files, or an existing system Everything IPC instance) for rapid incremental scans.
  - Automatically falls back to a multi-threaded Rust (Rayon) parallel scanner when Everything is unavailable.
  - Displays live `songdata.db` statistics (total songs, folders, and per-`bmsroot` counts).
- **`.zip` BMS Pack Importer**: Extract `.zip` BMS packs directly into your chosen `bmsroot` directory.

### Skin Customizer & Live Part Preview (Skins)
- Scans `.luaskin`, `.json`, and `.lr2skin` files under `skin/` per player profile.
- Edit skin slots, custom options, offsets (`X` / `Y` / `W` / `H` / `R` / `A`), and custom part assets (notes, bomb, judge font, lane cover, gauge, etc.).
- Built-in real-time **Canvas playfield / sprite-sheet preview** with instant cached asset switching so you can inspect visual changes before launching the game.

### JavaAgent Mod & IR Manager (Mods / IR)
- **Decoupled JavaAgent Mod Manager**: Automatically discovers mods by inspecting `Premain-Class` in `META-INF/MANIFEST.MF` across the game folder, and supports adding external agent JARs. Toggle any mod independently of the core JAR, configure agent arguments, extra classpath entries, extra JVM arguments, and per-mod pre-launch companion commands (automatically terminated on game exit).
- **Non-Invasive IR Plugin Toggling**: Toggles both `.jar` and disabled `.jarr` / `.disabled` plugins in `ir/` (and optional extra IR directories) via explicit `-cp` selection without renaming files on disk.
- **IR Credential Editor & Login Tester**: Edits AES-encrypted `cuserid` / `cpassword` fields compatible with beatoraja's `CipherUtils`, cleans up duplicate entries, provides direct IR site shortcuts, and runs live `IRConnection.login()` connectivity tests.

### Dynamic Plugin UI Extension Host
- **Decoupled Plugin UI Architecture**: RajaLauncher avoids hardcoding mod-specific UIs in the launcher core. When any enabled JavaAgent mod JAR bundles `META-INF/rajalauncher-plugin.json`, RajaLauncher automatically discovers it, serves its assets inside a sandboxed `iframe` via the custom `rajaplugin://` protocol + permission-guarded `window.RajaLauncher` bridge, and mounts its localized tab in the sidebar—then cleanly unmounts it when the mod is disabled or removed.
- Plugin developers can ship custom launcher panels inside their own `.jar` following [`PLUGIN_UI_SPEC.md`](./PLUGIN_UI_SPEC.md).
- [**Beatoraja-Song-Request**](https://github.com/brkDOTstl/Beatoraja-Song-Request) (`v1.1.0+` / `songrequest.jar`) serves as the reference plugin shipping its full Song Request management UI (QR codes, queue, difficulty tables, rules, and OBS overlay settings) directly inside the mod JAR.

### Runtime, Settings & Config Guard (Settings / Runtime / Logs)
- **Java Runtime Manager**: Auto-discovers and checks JavaFX availability across Bundled (`./runtime`), Game JRE (`<game>/jre`), Custom `java.exe`, and System (`JAVA_HOME` / `PATH`) runtimes. Configure JVM max heap (`-Xmx`), extra JVM flags, and Windows process priority (`normal` / `above_normal` / `high`).
- **Non-Destructive Settings & Config Guard**: Safely parses LibGDX trailing-comma JSON (via JSON5), enumerates real Windows audio devices, and manages Display, Audio, Player, and Endless Dream extended settings. **Config Guard** automatically backs up and restores Endless Dream extended fields in `config_sys.json` when switching to stock `beatoraja.jar`, preventing settings loss.
- **Maintenance Toolbox & Live Console**: One-click timestamped backups of `player/<id>/score.db` (plus `scoredatalog.db`, `scorelog.db`, and `config_player.json`), stale `*.lck` lock file cleanup, real-time `stdout` / `stderr` console streaming, and a built-in log file viewer (`beatoraja_log.xml`, `endlessdream.log`, etc.).

---

## Building from Source

### Prerequisites

- **Windows 10 / 11 (64-bit)** with **Microsoft Edge WebView2 Runtime** (pre-installed on Windows 11 and up-to-date Windows 10)
- **Node.js 20+**
- **Rust (stable)** + **Visual Studio C++ Build Tools (MSVC)**

> **Bundled Helper Resource**: `src-tauri/resources/raja-helpers.jar` is bundled in the repository so `cargo build` works out of the box without building Java helpers separately. See [**Beatoraja-Song-Request**](https://github.com/brkDOTstl/Beatoraja-Song-Request) (`v1.1.0+`) for a live example of a mod bundling its own RajaLauncher Plugin UI.

### Development, Testing & Standalone Build

```powershell
# Install frontend dependencies
npm install

# Run in development mode (Vite + Tauri)
npm run tauri dev

# Type-check and build frontend
npm run build

# Run Rust backend tests
cargo test --manifest-path src-tauri/Cargo.toml

# Build standalone executable (src-tauri/target/release/raja-launcher.exe)
npx tauri build --no-bundle
```

### Portable Release Build (with Bundled `runtime/`)

Run `scripts/build-portable.ps1` pointing to a **JavaFX-enabled Full JRE** (such as BellSoft Liberica JRE 21 Full) to assemble `release-dist\RajaLauncher\` with `RajaLauncher.exe` and `runtime/` (Java Full JRE + headless Everything):

```powershell
.\scripts\build-portable.ps1 -RuntimeSource "C:\path\to\liberica-jre-21-full"
```

Available flags:

| Flag | Description |
| --- | --- |
| `-RuntimeSource <path>` | Path to a JavaFX-capable JRE/JDK (e.g. BellSoft Liberica JRE 21 Full) to bundle into `runtime/` |
| `-EverythingSource <path>` | Path to `Everything.exe` to bundle (auto-detects standard install paths if omitted) |
| `-DownloadEverything` | Downloads portable Everything automatically into `runtime/everything/` |
| `-UseJlink` | Builds a trimmed JavaFX-enabled JRE via `jlink` when `-RuntimeSource` points to a Full JDK |
| `-PortableFlag` | Writes `portable.flag` into the output folder to enable Portable Mode by default |

---

## Repository Layout

```text
RajaLauncher/
├── src/                         # React + TypeScript + Tailwind CSS v4 frontend
│   ├── views/                   # Play / Mods / IR / Skins / Settings / Library / PluginHost / Runtime / Logs
│   ├── components/              # Shared UI, SkinPartPreview (Canvas)
│   ├── data/                    # Popular difficulty table & resolution presets
│   └── i18n/                    # 日本語 / English / 简体中文 translations
├── src-tauri/                   # Rust + Tauri v2 backend
│   ├── src/                     # Launcher, Plugin UI Host (plugins.rs), table updater, songdata.db / Everything, skin inspector, config guard
│   ├── java-helpers/            # Java helper sources (SkinInspector, IrLoginProbe, etc.)
│   └── resources/               # Bundled raja-helpers.jar
├── PLUGIN_UI_SPEC.md            # JAR-bundled Plugin UI extension specification
└── scripts/
    └── build-portable.ps1       # Portable release packager with bundled runtime/
```

---

## Related Projects

- [**Beatoraja-Song-Request**](https://github.com/brkDOTstl/Beatoraja-Song-Request) — Standalone stream song request MOD (`songrequest.jar`) and Cloudflare Worker relay for beatoraja / LR2oraja / Endless Dream

---

## License

[MIT License](./LICENSE)
