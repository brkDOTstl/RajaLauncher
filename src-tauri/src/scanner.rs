use crate::classfile::{
    class_has_utf8_exact, class_major_to_java_version, class_references_any, parse_ir_class,
    read_class_header,
};
use crate::models::{
    BatImportSuggestion, BuiltinIrInfo, CoreJarCapabilities, CoreJarInfo, GameScanResult,
    IrPluginInfo, ModAgentConfig, PlayerProfileSummary,
};
use crate::runtime::discover_runtimes;
use chrono::{DateTime, Local};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;
use zip::ZipArchive;

/// Parses `META-INF/MANIFEST.MF` from a JAR file into key-value pairs (handling continuation lines).
pub fn read_jar_manifest(path: &Path) -> Option<HashMap<String, String>> {
    let file = File::open(path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    let mut mf = archive.by_name("META-INF/MANIFEST.MF").ok()?;
    let mut content = String::new();
    mf.read_to_string(&mut content).ok()?;

    let mut map: HashMap<String, String> = HashMap::new();
    let mut current_key: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            current_key = None;
            continue;
        }
        if let Some(cont) = line.strip_prefix(' ') {
            if let Some(ref k) = current_key {
                if let Some(v) = map.get_mut(k) {
                    v.push_str(cont);
                }
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_string();
            let val = v.trim().to_string();
            // Keep first occurrence (main section) if duplicate exists in named sections
            map.entry(key.clone()).or_insert(val);
            current_key = Some(key);
        }
    }
    Some(map)
}

#[derive(Debug, Clone, Default)]
pub struct CoreLaunchTarget {
    pub has_desktop_launcher: bool,
    pub requires_javafx: bool,
    pub requires_javafx_web: bool,
    pub required_java_major: Option<u16>,
    pub builtin_ir_names: Vec<String>,
}

fn collect_builtin_irs_from_archive(archive: &mut ZipArchive<File>) -> Vec<BuiltinIrInfo> {
    let mut builtin_irs = Vec::new();
    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        let name = entry.name().to_string();
        let basename = name.rsplit('/').next().unwrap_or(&name);
        if name.starts_with("bms/player/beatoraja/ir/")
            && name.ends_with(".class")
            && !name.contains('$')
            && basename != "IRConnection.class"
            && basename != "IRConnectionManager.class"
        {
            let mut buf = Vec::new();
            if entry.read_to_end(&mut buf).is_ok() {
                if let Some(ir_meta) = parse_ir_class(&buf) {
                    if ir_meta.implements_ir {
                        if let Some(ir_name) = ir_meta.name {
                            builtin_irs.push(BuiltinIrInfo {
                                name: ir_name,
                                home_url: ir_meta.home.unwrap_or_default(),
                                class_name: ir_meta.class_name,
                            });
                        }
                    }
                }
            }
        }
    }
    builtin_irs
}

/// Inspects a core JAR's entry class (`DesktopLauncher` or `MainLoader`) and built-in IR classes.
pub fn inspect_core_launch_target(core_jar: &Path, mode: &str) -> CoreLaunchTarget {
    let Ok(file) = File::open(core_jar) else {
        return CoreLaunchTarget::default();
    };
    let Ok(mut archive) = ZipArchive::new(file) else {
        return CoreLaunchTarget::default();
    };

    let has_desktop_launcher = archive
        .by_name("bms/player/beatoraja/DesktopLauncher.class")
        .is_ok();
    let entry_name = if has_desktop_launcher && mode != "config" {
        "bms/player/beatoraja/DesktopLauncher.class"
    } else {
        "bms/player/beatoraja/MainLoader.class"
    };

    let uses_javafx_ui = !has_desktop_launcher || mode == "config";
    let mut required_java_major = None;
    let mut requires_javafx = false;
    if let Ok(mut entry) = archive.by_name(entry_name) {
        let mut buf = Vec::new();
        if entry.read_to_end(&mut buf).is_ok() {
            if let Some(hdr) = read_class_header(&buf) {
                required_java_major = Some(class_major_to_java_version(hdr.major));
                if uses_javafx_ui {
                    requires_javafx = hdr.super_class.as_deref()
                        == Some("javafx/application/Application")
                        || mode == "config";
                } else {
                    requires_javafx = false;
                }
            }
        }
    }

    let requires_javafx_web = if uses_javafx_ui {
        [
            "bms/player/beatoraja/launcher/PlayConfigurationView$1.class",
            "bms/player/beatoraja/launcher/PlayConfigurationView.class",
        ]
        .iter()
        .any(|cls_path| {
            archive
                .by_name(cls_path)
                .ok()
                .and_then(|mut entry| {
                    let mut buf = Vec::new();
                    entry.read_to_end(&mut buf).ok()?;
                    Some(class_references_any(
                        &buf,
                        &["javafx/scene/web/WebView", "javafx/scene/web/WebEngine"],
                    ))
                })
                .unwrap_or(false)
        })
    } else {
        false
    };

    let builtin_ir_names = collect_builtin_irs_from_archive(&mut archive)
        .into_iter()
        .map(|ir| ir.name)
        .collect();

    CoreLaunchTarget {
        has_desktop_launcher,
        requires_javafx,
        requires_javafx_web,
        required_java_major,
        builtin_ir_names,
    }
}

/// Returns true if the core JAR contains `bms/player/beatoraja/DesktopLauncher.class` (beatoraja 0.9.0+ / beatoraja-perf).
pub fn jar_has_desktop_launcher(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let Ok(mut archive) = ZipArchive::new(file) else {
        return false;
    };
    let present = archive
        .by_name("bms/player/beatoraja/DesktopLauncher.class")
        .is_ok();
    present
}

fn read_zip_entry_bytes(archive: &mut ZipArchive<File>, name: &str) -> Option<Vec<u8>> {
    let mut entry = archive.by_name(name).ok()?;
    let mut buf = Vec::with_capacity(entry.size().min(1024 * 1024) as usize);
    entry.read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn cached_zip_class_has_utf8(
    archive: &mut ZipArchive<File>,
    cache: &mut Option<Option<Vec<u8>>>,
    entry_name: &str,
    targets: &[&str],
) -> bool {
    cache
        .get_or_insert_with(|| read_zip_entry_bytes(archive, entry_name))
        .as_deref()
        .map(|b| class_has_utf8_exact(b, targets))
        .unwrap_or(false)
}

fn inspect_core_jar_capabilities_from_archive(archive: &mut ZipArchive<File>) -> CoreJarCapabilities {
    let mut caps = CoreJarCapabilities::default();
    let mut port_audio_bytes: Option<Option<Vec<u8>>> = None;
    let mut main_controller_bytes: Option<Option<Vec<u8>>> = None;

    caps.wasapi_mode = read_zip_entry_bytes(
        archive,
        "bms/player/beatoraja/audio/WasapiConfig.class",
    )
    .map(|b| class_has_utf8_exact(&b, &["beatoraja.wasapiMode"]))
    .unwrap_or(false)
        || cached_zip_class_has_utf8(
            archive,
            &mut port_audio_bytes,
            "bms/player/beatoraja/audio/PortAudioDriver.class",
            &["beatoraja.wasapiMode"],
        );

    caps.windows_raw_keyboard = read_zip_entry_bytes(
        archive,
        "bms/player/beatoraja/input/keyboard/WindowsRawKeyboard.class",
    )
    .map(|b| class_has_utf8_exact(&b, &["beatoraja.windowsRawKeyboard"]))
    .unwrap_or(false)
        || cached_zip_class_has_utf8(
            archive,
            &mut main_controller_bytes,
            "bms/player/beatoraja/MainController.class",
            &["beatoraja.windowsRawKeyboard"],
        )
        || read_zip_entry_bytes(archive, "bms/player/beatoraja/DesktopLauncher.class")
            .map(|b| class_has_utf8_exact(&b, &["beatoraja.windowsRawKeyboard"]))
            .unwrap_or(false);

    caps.audio_diagnostics = read_zip_entry_bytes(
        archive,
        "bms/player/beatoraja/audio/AudioDiagnostics.class",
    )
    .map(|b| class_has_utf8_exact(&b, &["beatoraja.audioDiagnostics"]))
    .unwrap_or(false)
        || cached_zip_class_has_utf8(
            archive,
            &mut port_audio_bytes,
            "bms/player/beatoraja/audio/PortAudioDriver.class",
            &["beatoraja.audioDiagnostics"],
        )
        || cached_zip_class_has_utf8(
            archive,
            &mut main_controller_bytes,
            "bms/player/beatoraja/MainController.class",
            &["beatoraja.audioDiagnostics"],
        );

    if let Some(player_cfg) =
        read_zip_entry_bytes(archive, "bms/player/beatoraja/PlayerConfig.class")
    {
        caps.lr2_mode = class_has_utf8_exact(&player_cfg, &["lr2Mode", "isLr2Mode"]);
        caps.sync_scoring = class_has_utf8_exact(&player_cfg, &["syncScoring", "isSyncScoring"]);
        caps.draw_long_note_end = class_has_utf8_exact(&player_cfg, &["drawLongNoteEnd"]);
    }

    if let Some(audio_cfg) =
        read_zip_entry_bytes(archive, "bms/player/beatoraja/AudioConfig.class")
    {
        caps.normalize_volume = class_has_utf8_exact(&audio_cfg, &["normalizeVolume"]);
    }

    if let Some(cfg) = read_zip_entry_bytes(archive, "bms/player/beatoraja/Config.class") {
        caps.skip_decide_screen = class_has_utf8_exact(&cfg, &["skipDecideScreen"]);
        caps.enable_http = class_has_utf8_exact(&cfg, &["enableHttp"]);
        caps.download_source = class_has_utf8_exact(&cfg, &["downloadSource"]);
        caps.default_download_url = class_has_utf8_exact(&cfg, &["defaultDownloadURL"]);
        caps.download_directory = class_has_utf8_exact(&cfg, &["downloadDirectory"]);
        caps.obs_ws = class_has_utf8_exact(&cfg, &["useObsWs"]);
        caps.discord_rpc = class_has_utf8_exact(&cfg, &["useDiscordRPC"]);
        caps.clipboard_screenshot = class_has_utf8_exact(&cfg, &["setClipboardScreenshot"]);
    }

    caps.host_mod_spi = archive
        .by_name("bms/player/beatoraja/mod/BeatorajaMod.class")
        .is_ok()
        && archive
            .by_name("bms/player/beatoraja/mod/ModRuntime.class")
            .is_ok();
    if let Some(ir_bytes) =
        read_zip_entry_bytes(archive, "bms/player/beatoraja/ir/IRConnection.class")
    {
        caps.ir_connection = true;
        caps.multi_rule_ir = class_has_utf8_exact(&ir_bytes, &["supportsMultiRulePlayData"]);
    }

    caps
}

/// Inspects a core JAR using O(1) entry lookups to detect variant-specific capabilities.
pub fn inspect_core_jar_capabilities(path: &Path) -> CoreJarCapabilities {
    let Ok(file) = File::open(path) else {
        return CoreJarCapabilities::default();
    };
    let Ok(mut archive) = ZipArchive::new(file) else {
        return CoreJarCapabilities::default();
    };
    inspect_core_jar_capabilities_from_archive(&mut archive)
}

/// Checks if a JAR contains `bms/player/beatoraja/MainLoader.class` and extracts built-in IRs.
fn inspect_core_jar(path: &Path, rel_path: &str) -> Option<CoreJarInfo> {
    let meta = fs::metadata(path).ok()?;
    let file = File::open(path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;

    let has_main_loader = archive
        .by_name("bms/player/beatoraja/MainLoader.class")
        .is_ok();
    if !has_main_loader {
        return None;
    }
    let has_desktop_launcher = archive
        .by_name("bms/player/beatoraja/DesktopLauncher.class")
        .is_ok();
    let rel_norm = rel_path.replace('\\', "/");
    let uses_lib_dir = rel_norm.starts_with("lib/");

    let manifest = read_jar_manifest(path).unwrap_or_default();
    let main_class = manifest.get("Main-Class").cloned();

    // Scan for built-in IRConnection classes inside the core jar
    let builtin_irs = collect_builtin_irs_from_archive(&mut archive);
    let capabilities = inspect_core_jar_capabilities_from_archive(&mut archive);

    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| rel_path.to_string());
    let lower = file_name.to_lowercase();

    let variant = if lower.contains("arena") {
        "arena"
    } else if lower.contains("endlessdream") || lower.contains("endless") {
        "endlessdream"
    } else if lower.contains("lr2oraja") {
        "lr2oraja"
    } else if lower == "beatoraja.jar" || lower.starts_with("beatoraja") {
        "beatoraja"
    } else {
        "custom"
    }
    .to_string();

    let display_name = prettify_core_name(&file_name, &variant);
    let modified_at = meta
        .modified()
        .ok()
        .map(|t| {
            let dt: DateTime<Local> = t.into();
            dt.format("%Y-%m-%d %H:%M").to_string()
        })
        .unwrap_or_default();

    Some(CoreJarInfo {
        file_name,
        rel_path: rel_norm,
        size_bytes: meta.len(),
        modified_at,
        variant,
        display_name,
        main_class,
        builtin_irs,
        has_desktop_launcher,
        uses_lib_dir,
        capabilities,
    })
}

fn prettify_core_name(file_name: &str, variant: &str) -> String {
    let stem = file_name.strip_suffix(".jar").unwrap_or(file_name);
    if stem.eq_ignore_ascii_case("beatoraja") {
        return "beatoraja (Stock)".to_string();
    }
    if variant == "endlessdream" {
        if let Some(pos) = stem.to_lowercase().find("endlessdream-") {
            let tail = &stem[pos + "endlessdream-".len()..];
            let tail = tail.strip_prefix("windows-").unwrap_or(tail);
            return format!("Endless Dream {}", tail);
        }
    }
    stem.to_string()
}

/// Scans an IR plugin jar (supports both `.jar` and disabled `.jarr` / `.disabled`).
pub fn inspect_ir_plugin(path: &Path, game_dir: &Path, source_dir: &str) -> Option<IrPluginInfo> {
    let meta = fs::metadata(path).ok()?;
    let file_name = path.file_name()?.to_string_lossy().to_string();
    let lower = file_name.to_lowercase();
    let is_jar = lower.ends_with(".jar");
    let is_renamed_disabled = lower.ends_with(".jarr")
        || lower.ends_with(".jar.disabled")
        || lower.ends_with(".jar.bak");

    if !is_jar && !is_renamed_disabled {
        return None;
    }

    let file = File::open(path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;

    let mut found_meta = None;
    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        let name = entry.name().to_string();
        if name.starts_with("bms/player/beatoraja/ir/")
            && name.ends_with(".class")
            && !name.contains('$')
        {
            let mut buf = Vec::new();
            if entry.read_to_end(&mut buf).is_ok() {
                if let Some(ir_meta) = parse_ir_class(&buf) {
                    if ir_meta.implements_ir {
                        found_meta = Some(ir_meta);
                        break;
                    }
                }
            }
        }
    }

    let ir_meta = found_meta?;
    let rel_path = path
        .strip_prefix(game_dir)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");

    let fallback_name = file_name
        .split('.')
        .next()
        .unwrap_or(&file_name)
        .to_string();

    Some(IrPluginInfo {
        file_name,
        rel_path,
        source_dir: source_dir.to_string(),
        is_renamed_disabled,
        ir_name: ir_meta.name.unwrap_or(fallback_name),
        home_url: ir_meta.home.unwrap_or_default(),
        class_name: ir_meta.class_name,
        size_bytes: meta.len(),
    })
}

/// Scans game directory for JavaAgent JARs by checking `Premain-Class` in `META-INF/MANIFEST.MF`.
pub fn discover_mod_agents(game_dir: &Path) -> Vec<ModAgentConfig> {
    let skip_dirs: HashSet<&str> = [
        "jre",
        "runtime",
        "cache",
        "player",
        "rival",
        "table",
        "screenshot",
        "bgm",
        "bgmbackup",
        "sound",
        "defaultsound",
        "http_download",
        "ipfs",
        "font",
        "manual",
        "favorite",
        "course",
        "folder",
        "practice",
        "random",
        "ir",
        "lib",
        "_old_bmsir_jars",
        "000_backupskin",
    ]
    .into_iter()
    .collect();

    let mut agents = Vec::new();
    let mut dir_jars: HashMap<PathBuf, Vec<(PathBuf, bool)>> = HashMap::new();

    for entry in WalkDir::new(game_dir)
        .max_depth(4)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            if e.file_type().is_dir() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if skip_dirs.contains(name.as_str()) {
                    return false;
                }
                // Don't recurse deeply into huge skin image folders except `skin/*/agent`
                if e.depth() >= 2 {
                    if let Some(parent) = e.path().parent().and_then(|p| p.file_name()) {
                        if parent.to_string_lossy().eq_ignore_ascii_case("skin") {
                            // allow depth 2 skin folders, filter at depth 3
                            return true;
                        }
                    }
                }
            }
            true
        })
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path.extension() else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("jar") {
            continue;
        }
        // Skip root-level core jars
        if entry.depth() == 1 {
            continue;
        }

        let manifest = read_jar_manifest(path);
        let is_agent = manifest
            .as_ref()
            .map(|m| m.contains_key("Premain-Class"))
            .unwrap_or(false);

        if let Some(parent) = path.parent() {
            dir_jars
                .entry(parent.to_path_buf())
                .or_default()
                .push((path.to_path_buf(), is_agent));
        }

        if let Some(mf) = manifest {
            if let Some(premain) = mf.get("Premain-Class") {
                let rel_path = path
                    .strip_prefix(game_dir)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let file_stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| rel_path.clone());
                let name = mf
                    .get("Implementation-Title")
                    .cloned()
                    .unwrap_or_else(|| file_stem.clone());
                let version = mf.get("Implementation-Version").cloned();

                agents.push(ModAgentConfig {
                    id: format!("auto:{}", rel_path.to_lowercase()),
                    name,
                    jar_path: rel_path,
                    enabled: false,
                    agent_args: String::new(),
                    extra_classpath: Vec::new(),
                    extra_jvm_args: Vec::new(),
                    pre_launch_cmd: String::new(),
                    kill_companion_on_exit: true,
                    premain_class: Some(premain.clone()),
                    version,
                    description: format!("Premain: {}", premain),
                    auto_discovered: true,
                    load_kind: "javaagent".to_string(),
                    source_feed_id: None,
                });
            }
        }
    }

    // Attach sibling non-agent helper JARs (e.g. lumi/byte-buddy.jar alongside lumi/lumi-agent.jar)
    for agent in &mut agents {
        let full = game_dir.join(&agent.jar_path);
        if let Some(parent) = full.parent() {
            if let Some(siblings) = dir_jars.get(parent) {
                for (sib_path, is_sib_agent) in siblings {
                    if !is_sib_agent {
                        let sib_rel = sib_path
                            .strip_prefix(game_dir)
                            .unwrap_or(sib_path)
                            .to_string_lossy()
                            .replace('\\', "/");
                        if !agent.extra_classpath.contains(&sib_rel) {
                            agent.extra_classpath.push(sib_rel);
                        }
                    }
                }
            }
        }
    }

    agents.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    agents
}

/// Scans `<player_root>/*` subdirectories for player profiles.
pub fn discover_players(game_dir: &Path) -> Vec<PlayerProfileSummary> {
    let Ok(player_dir) = crate::config::resolve_player_root(game_dir) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&player_dir) else {
        return Vec::new();
    };
    let mut players = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let cfg = path.join("config_player.json");
        if !cfg.is_file() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_string();
        if crate::config::validate_player_id(&id).is_err() {
            continue;
        }
        let mut display_name = id.clone();
        if let Ok(raw) = fs::read_to_string(&cfg) {
            if let Ok(val) = json5::from_str::<serde_json::Value>(&raw) {
                if let Some(n) = val.get("name").and_then(|v| v.as_str()) {
                    if !n.trim().is_empty() {
                        display_name = n.to_string();
                    }
                }
            }
        }
        let score_db = path.join("score.db");
        let (has_score_db, score_db_size) = match fs::metadata(&score_db) {
            Ok(m) => (true, m.len()),
            Err(_) => (false, 0),
        };
        players.push(PlayerProfileSummary {
            id,
            name: display_name,
            config_path: cfg.to_string_lossy().to_string(),
            has_score_db,
            score_db_size,
        });
    }
    players.sort_by(|a, b| a.id.to_lowercase().cmp(&b.id.to_lowercase()));
    players
}

/// Scans `.bat` scripts in the game root to help users migrate their old launch scripts in 1 click.
pub fn scan_bat_files(game_dir: &Path) -> Vec<BatImportSuggestion> {
    let Ok(entries) = fs::read_dir(game_dir) else {
        return Vec::new();
    };
    let re_agent = Regex::new(r#"-javaagent:(?:"([^"]+)"|([^\s]+))"#).unwrap();
    let re_xmx = Regex::new(r#"-Xmx(\d+)([GgMm])"#).unwrap();
    let re_cp = Regex::new(r#"-cp\s+(?:"([^"]+)"|([^\s]+))"#).unwrap();
    let re_companion = Regex::new(r#"(?im)^\s*start\s+"[^"]*"\s+(?:/min\s+)?cmd\s+/c\s+"([^"]+)""#).unwrap();

    let mut list = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension() else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("bat") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        if !raw.contains("MainLoader") && !raw.contains(".jar") {
            continue;
        }
        // Collapse batch line continuations (`^` at EOL)
        let joined = raw.replace("^\r\n", " ").replace("^\n", " ");

        let mut core_jar = None;
        let mut extra_cp = Vec::new();
        if let Some(caps) = re_cp.captures(&joined) {
            let cp_str = caps.get(1).or_else(|| caps.get(2)).map(|m| m.as_str()).unwrap_or("");
            for part in cp_str.split(';') {
                let p = part.trim().trim_matches('"');
                if p.is_empty() || p.contains('*') || p.contains('%') {
                    continue;
                }
                if core_jar.is_none()
                    && (p.to_lowercase().contains("beatoraja")
                        || p.to_lowercase().contains("lr2oraja"))
                {
                    core_jar = Some(p.replace('\\', "/"));
                } else {
                    extra_cp.push(p.replace('\\', "/"));
                }
            }
        }

        let mut agent_jars = Vec::new();
        for caps in re_agent.captures_iter(&joined) {
            let val = caps.get(1).or_else(|| caps.get(2)).map(|m| m.as_str()).unwrap_or("");
            let cleaned = val.split('=').next().unwrap_or(val).replace('\\', "/");
            if !cleaned.is_empty() {
                agent_jars.push(cleaned);
            }
        }

        let max_mem_mb = re_xmx.captures(&joined).and_then(|c| {
            let n: u32 = c.get(1)?.as_str().parse().ok()?;
            let unit = c.get(2)?.as_str().to_lowercase();
            Some(if unit == "g" { n * 1024 } else { n })
        });

        let companion_cmd = re_companion
            .captures(&raw)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string());

        let file_name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();

        list.push(BatImportSuggestion {
            file_name,
            core_jar,
            agent_jars,
            extra_cp,
            max_mem_mb,
            companion_cmd,
            raw_preview: raw.chars().take(600).collect(),
        });
    }
    list.sort_by(|a, b| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()));
    list
}

/// Performs a complete scan of a beatoraja/LR2oraja game directory.
pub fn scan_game_directory(
    game_dir: &Path,
    extra_ir_dirs: &[String],
    custom_java_path: Option<&str>,
) -> GameScanResult {
    let valid = game_dir.is_dir();
    if !valid {
        return GameScanResult {
            game_dir: game_dir.to_string_lossy().to_string(),
            valid: false,
            core_jars: Vec::new(),
            discovered_mods: Vec::new(),
            ir_plugins: Vec::new(),
            players: Vec::new(),
            bat_files: Vec::new(),
            runtimes: discover_runtimes(game_dir, custom_java_path),
            has_config_sys: false,
            has_config_backup: false,
        };
    }

    // 1. Scan root JARs for core game builds
    let mut core_jars = Vec::new();
    if let Ok(entries) = fs::read_dir(game_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(ext) = p.extension() {
                    if ext.eq_ignore_ascii_case("jar") {
                        let rel = entry.file_name().to_string_lossy().to_string();
                        if let Some(info) = inspect_core_jar(&p, &rel) {
                            core_jars.push(info);
                        }
                    }
                }
            }
        }
    }
    // 1b. Scan Gradle installDist / distZip `lib/beatoraja*.jar`
    let lib_dir = game_dir.join("lib");
    if lib_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&lib_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() {
                    let fname = entry.file_name().to_string_lossy().to_string();
                    let lower = fname.to_lowercase();
                    if lower.starts_with("beatoraja") && lower.ends_with(".jar") {
                        let rel = format!("lib/{}", fname);
                        if let Some(info) = inspect_core_jar(&p, &rel) {
                            core_jars.push(info);
                        }
                    }
                }
            }
        }
    }
    core_jars.sort_by(|a, b| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()));

    // 2. Scan IR plugins from `ir/` plus any extra IR directories
    let mut ir_dirs = vec!["ir".to_string()];
    for d in extra_ir_dirs {
        let trimmed = d.trim();
        if !trimmed.is_empty() && !ir_dirs.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
            ir_dirs.push(trimmed.to_string());
        }
    }
    let mut ir_plugins = Vec::new();
    for dir_name in &ir_dirs {
        let dir_path = if Path::new(dir_name).is_absolute() {
            PathBuf::from(dir_name)
        } else {
            game_dir.join(dir_name)
        };
        if let Ok(entries) = fs::read_dir(&dir_path) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() {
                    if let Some(info) = inspect_ir_plugin(&p, game_dir, dir_name) {
                        ir_plugins.push(info);
                    }
                }
            }
        }
    }
    ir_plugins.sort_by(|a, b| a.ir_name.to_lowercase().cmp(&b.ir_name.to_lowercase()));

    // 3. Scan JavaAgent Mods
    let discovered_mods = discover_mod_agents(game_dir);

    // 4. Scan players
    let players = discover_players(game_dir);

    // 5. Scan bat files
    let bat_files = scan_bat_files(game_dir);

    // 6. Runtimes
    let runtimes = discover_runtimes(game_dir, custom_java_path);

    GameScanResult {
        game_dir: game_dir.to_string_lossy().to_string(),
        valid: !core_jars.is_empty() || game_dir.join("config_sys.json").is_file(),
        core_jars,
        discovered_mods,
        ir_plugins,
        players,
        bat_files,
        runtimes,
        has_config_sys: game_dir.join("config_sys.json").is_file(),
        has_config_backup: game_dir.join("config_sys.json.bak").is_file(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn build_synthetic_ir_class(
        this_cls: &str,
        super_cls: &str,
        interfaces: &[&str],
        string_fields: &[(&str, &str)],
    ) -> Vec<u8> {
        let mut cp_bytes = Vec::new();
        let mut idx = 1u16;

        let push_utf8 = |buf: &mut Vec<u8>, s: &str, i: &mut u16| -> u16 {
            buf.push(1);
            buf.extend_from_slice(&(s.len() as u16).to_be_bytes());
            buf.extend_from_slice(s.as_bytes());
            let cur = *i;
            *i += 1;
            cur
        };
        let push_cls = |buf: &mut Vec<u8>, utf8_idx: u16, i: &mut u16| -> u16 {
            buf.push(7);
            buf.extend_from_slice(&utf8_idx.to_be_bytes());
            let cur = *i;
            *i += 1;
            cur
        };
        let push_str = |buf: &mut Vec<u8>, utf8_idx: u16, i: &mut u16| -> u16 {
            buf.push(8);
            buf.extend_from_slice(&utf8_idx.to_be_bytes());
            let cur = *i;
            *i += 1;
            cur
        };

        let u_this = push_utf8(&mut cp_bytes, this_cls, &mut idx);
        let c_this = push_cls(&mut cp_bytes, u_this, &mut idx);
        let u_super = push_utf8(&mut cp_bytes, super_cls, &mut idx);
        let c_super = push_cls(&mut cp_bytes, u_super, &mut idx);

        let mut iface_indices = Vec::with_capacity(interfaces.len());
        for iface in interfaces {
            let u_if = push_utf8(&mut cp_bytes, iface, &mut idx);
            iface_indices.push(push_cls(&mut cp_bytes, u_if, &mut idx));
        }

        let u_const_attr = push_utf8(&mut cp_bytes, "ConstantValue", &mut idx);
        let u_str_desc = push_utf8(&mut cp_bytes, "Ljava/lang/String;", &mut idx);

        let mut encoded_fields = Vec::with_capacity(string_fields.len());
        for (fname, fval) in string_fields {
            let u_fname = push_utf8(&mut cp_bytes, fname, &mut idx);
            let u_fval = push_utf8(&mut cp_bytes, fval, &mut idx);
            let s_fval = push_str(&mut cp_bytes, u_fval, &mut idx);
            encoded_fields.push((u_fname, s_fval));
        }

        let mut out = Vec::new();
        out.extend_from_slice(&0xCAFEBABEu32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes()); // minor
        out.extend_from_slice(&52u16.to_be_bytes()); // major (Java 8)
        out.extend_from_slice(&idx.to_be_bytes()); // constant_pool_count
        out.extend_from_slice(&cp_bytes);
        out.extend_from_slice(&0x0021u16.to_be_bytes()); // access_flags (public super)
        out.extend_from_slice(&c_this.to_be_bytes());
        out.extend_from_slice(&c_super.to_be_bytes());

        out.extend_from_slice(&(iface_indices.len() as u16).to_be_bytes());
        for c_if in iface_indices {
            out.extend_from_slice(&c_if.to_be_bytes());
        }

        out.extend_from_slice(&(encoded_fields.len() as u16).to_be_bytes());
        for (u_fname, s_fval) in encoded_fields {
            out.extend_from_slice(&0x0019u16.to_be_bytes()); // public static final
            out.extend_from_slice(&u_fname.to_be_bytes());
            out.extend_from_slice(&u_str_desc.to_be_bytes());
            out.extend_from_slice(&1u16.to_be_bytes()); // attributes_count
            out.extend_from_slice(&u_const_attr.to_be_bytes());
            out.extend_from_slice(&2u32.to_be_bytes()); // attribute_length
            out.extend_from_slice(&s_fval.to_be_bytes());
        }

        out.extend_from_slice(&0u16.to_be_bytes()); // methods_count
        out.extend_from_slice(&0u16.to_be_bytes()); // attributes_count
        out
    }

    #[test]
    fn collect_builtin_irs_includes_mocha_and_excludes_base_and_non_implementing_classes() {
        let tmp = std::env::temp_dir().join(format!("raja-scanner-ir-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let jar_path = tmp.join("beatoraja.jar");

        let main_loader =
            build_synthetic_ir_class("bms/player/beatoraja/MainLoader", "java/lang/Object", &[], &[]);
        let ir_interface = build_synthetic_ir_class(
            "bms/player/beatoraja/ir/IRConnection",
            "java/lang/Object",
            &[],
            &[],
        );
        let ir_manager = build_synthetic_ir_class(
            "bms/player/beatoraja/ir/IRConnectionManager",
            "java/lang/Object",
            &["bms/player/beatoraja/ir/IRConnection"],
            &[("NAME", "manager-should-be-excluded")],
        );
        let mocha_ir = build_synthetic_ir_class(
            "bms/player/beatoraja/ir/MochaIRConnection",
            "java/lang/Object",
            &["bms/player/beatoraja/ir/IRConnection"],
            &[("NAME", "mocha"), ("HOME", "https://mocha.example.invalid")],
        );
        let non_impl_ir = build_synthetic_ir_class(
            "bms/player/beatoraja/ir/NonImplementingIRConnection",
            "java/lang/Object",
            &[],
            &[("NAME", "non-implementing")],
        );

        {
            let file = File::create(&jar_path).unwrap();
            let mut zip = ZipWriter::new(file);
            let opts = SimpleFileOptions::default();

            for (entry_name, bytes) in [
                ("bms/player/beatoraja/MainLoader.class", &main_loader),
                ("bms/player/beatoraja/ir/IRConnection.class", &ir_interface),
                (
                    "bms/player/beatoraja/ir/IRConnectionManager.class",
                    &ir_manager,
                ),
                (
                    "bms/player/beatoraja/ir/MochaIRConnection.class",
                    &mocha_ir,
                ),
                (
                    "bms/player/beatoraja/ir/NonImplementingIRConnection.class",
                    &non_impl_ir,
                ),
            ] {
                zip.start_file(entry_name, opts).unwrap();
                zip.write_all(bytes).unwrap();
            }
            zip.finish().unwrap();
        }

        let target = inspect_core_launch_target(&jar_path, "play");
        assert_eq!(target.builtin_ir_names, vec!["mocha".to_string()]);

        let jar_info = inspect_core_jar(&jar_path, "beatoraja.jar").expect("core jar must parse");
        let jar_ir_names: Vec<&str> = jar_info
            .builtin_irs
            .iter()
            .map(|ir| ir.name.as_str())
            .collect();
        assert_eq!(jar_ir_names, vec!["mocha"]);

        let _ = fs::remove_dir_all(&tmp);
    }

    fn build_synthetic_utf8_class(this_cls: &str, utf8_entries: &[&str]) -> Vec<u8> {
        let mut cp_bytes = Vec::new();
        let mut idx = 1u16;
        let push_utf8 = |buf: &mut Vec<u8>, s: &str, i: &mut u16| -> u16 {
            buf.push(1);
            buf.extend_from_slice(&(s.len() as u16).to_be_bytes());
            buf.extend_from_slice(s.as_bytes());
            let cur = *i;
            *i += 1;
            cur
        };
        let push_cls = |buf: &mut Vec<u8>, u: u16, i: &mut u16| -> u16 {
            buf.push(7);
            buf.extend_from_slice(&u.to_be_bytes());
            let cur = *i;
            *i += 1;
            cur
        };

        let u_this = push_utf8(&mut cp_bytes, this_cls, &mut idx);
        let c_this = push_cls(&mut cp_bytes, u_this, &mut idx);
        let u_super = push_utf8(&mut cp_bytes, "java/lang/Object", &mut idx);
        let c_super = push_cls(&mut cp_bytes, u_super, &mut idx);
        for s in utf8_entries {
            let _ = push_utf8(&mut cp_bytes, s, &mut idx);
        }

        let mut out = Vec::new();
        out.extend_from_slice(&0xCAFEBABEu32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&61u16.to_be_bytes());
        out.extend_from_slice(&idx.to_be_bytes());
        out.extend_from_slice(&cp_bytes);
        out.extend_from_slice(&0x0021u16.to_be_bytes());
        out.extend_from_slice(&c_this.to_be_bytes());
        out.extend_from_slice(&c_super.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes()); // interfaces
        out.extend_from_slice(&0u16.to_be_bytes()); // fields
        out.extend_from_slice(&0u16.to_be_bytes()); // methods
        out.extend_from_slice(&0u16.to_be_bytes()); // attributes
        out
    }

    fn write_test_jar(path: &Path, entries: &[(&str, Vec<u8>)]) {
        let file = File::create(path).unwrap();
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        for (entry_name, bytes) in entries {
            zip.start_file(*entry_name, opts).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn inspect_capabilities_detects_enhanced_new_and_older_variants() {
        let tmp = std::env::temp_dir().join(format!("raja-caps-enh-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let main_loader = build_synthetic_utf8_class("bms/player/beatoraja/MainLoader", &[]);

        // New Enhanced build: dedicated config/driver classes + lr2Mode/syncScoring
        let new_jar = tmp.join("beatoraja-enhanced-new.jar");
        write_test_jar(
            &new_jar,
            &[
                ("bms/player/beatoraja/MainLoader.class", main_loader.clone()),
                (
                    "bms/player/beatoraja/audio/WasapiConfig.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/audio/WasapiConfig",
                        &["beatoraja.wasapiMode"],
                    ),
                ),
                (
                    "bms/player/beatoraja/input/keyboard/WindowsRawKeyboard.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/input/keyboard/WindowsRawKeyboard",
                        &["beatoraja.windowsRawKeyboard"],
                    ),
                ),
                (
                    "bms/player/beatoraja/audio/AudioDiagnostics.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/audio/AudioDiagnostics",
                        &["beatoraja.audioDiagnostics"],
                    ),
                ),
                (
                    "bms/player/beatoraja/PlayerConfig.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/PlayerConfig",
                        &["lr2Mode", "syncScoring", "drawLongNoteEnd"],
                    ),
                ),
                (
                    "bms/player/beatoraja/AudioConfig.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/AudioConfig",
                        &["normalizeVolume"],
                    ),
                ),
                (
                    "bms/player/beatoraja/Config.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/Config",
                        &["skipDecideScreen"],
                    ),
                ),
            ],
        );

        let new_caps = inspect_core_jar_capabilities(&new_jar);
        assert_eq!(
            new_caps,
            CoreJarCapabilities {
                wasapi_mode: true,
                windows_raw_keyboard: true,
                audio_diagnostics: true,
                lr2_mode: true,
                sync_scoring: true,
                draw_long_note_end: true,
                normalize_volume: true,
                skip_decide_screen: true,
                ..Default::default()
            }
        );
        let new_info = inspect_core_jar(&new_jar, "beatoraja-enhanced-new.jar").unwrap();
        assert_eq!(new_info.capabilities, new_caps);

        // Older Enhanced build: PortAudioDriver + DesktopLauncher fallback, without lr2Mode/syncScoring
        let older_jar = tmp.join("beatoraja-enhanced-old.jar");
        write_test_jar(
            &older_jar,
            &[
                ("bms/player/beatoraja/MainLoader.class", main_loader),
                (
                    "bms/player/beatoraja/audio/PortAudioDriver.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/audio/PortAudioDriver",
                        &["beatoraja.wasapiMode", "beatoraja.audioDiagnostics"],
                    ),
                ),
                (
                    "bms/player/beatoraja/DesktopLauncher.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/DesktopLauncher",
                        &["beatoraja.windowsRawKeyboard"],
                    ),
                ),
                (
                    "bms/player/beatoraja/PlayerConfig.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/PlayerConfig",
                        &["drawLongNoteEnd"],
                    ),
                ),
                (
                    "bms/player/beatoraja/AudioConfig.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/AudioConfig",
                        &["normalizeVolume"],
                    ),
                ),
                (
                    "bms/player/beatoraja/Config.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/Config",
                        &["skipDecideScreen"],
                    ),
                ),
            ],
        );

        let older_caps = inspect_core_jar_capabilities(&older_jar);
        assert_eq!(
            older_caps,
            CoreJarCapabilities {
                wasapi_mode: true,
                windows_raw_keyboard: true,
                audio_diagnostics: true,
                lr2_mode: false,
                sync_scoring: false,
                draw_long_note_end: true,
                normalize_volume: true,
                skip_decide_screen: true,
                ..Default::default()
            }
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn inspect_capabilities_distinguishes_stock_lr2oraja_and_endlessdream() {
        let tmp = std::env::temp_dir().join(format!("raja-caps-var-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let main_loader = build_synthetic_utf8_class("bms/player/beatoraja/MainLoader", &[]);

        // Stock 0.8.8: none of the extended capabilities
        let stock_jar = tmp.join("beatoraja.jar");
        write_test_jar(
            &stock_jar,
            &[
                ("bms/player/beatoraja/MainLoader.class", main_loader.clone()),
                (
                    "bms/player/beatoraja/PlayerConfig.class",
                    build_synthetic_utf8_class("bms/player/beatoraja/PlayerConfig", &["judgealgorithm"]),
                ),
                (
                    "bms/player/beatoraja/AudioConfig.class",
                    build_synthetic_utf8_class("bms/player/beatoraja/AudioConfig", &["driver"]),
                ),
                (
                    "bms/player/beatoraja/Config.class",
                    build_synthetic_utf8_class("bms/player/beatoraja/Config", &["playername"]),
                ),
            ],
        );
        assert_eq!(
            inspect_core_jar_capabilities(&stock_jar),
            CoreJarCapabilities::default()
        );
        assert_eq!(
            inspect_core_jar_capabilities(&tmp.join("missing.jar")),
            CoreJarCapabilities::default()
        );

        // LR2oraja: isLr2Mode / isSyncScoring + drawLongNoteEnd + skipDecideScreen
        let lr2_jar = tmp.join("lr2oraja.jar");
        write_test_jar(
            &lr2_jar,
            &[
                ("bms/player/beatoraja/MainLoader.class", main_loader.clone()),
                (
                    "bms/player/beatoraja/PlayerConfig.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/PlayerConfig",
                        &["isLr2Mode", "isSyncScoring", "drawLongNoteEnd"],
                    ),
                ),
                (
                    "bms/player/beatoraja/Config.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/Config",
                        &["skipDecideScreen"],
                    ),
                ),
            ],
        );
        assert_eq!(
            inspect_core_jar_capabilities(&lr2_jar),
            CoreJarCapabilities {
                lr2_mode: true,
                sync_scoring: true,
                draw_long_note_end: true,
                skip_decide_screen: true,
                ..Default::default()
            }
        );

        // EndlessDream 0.4.0 (without setClipboardScreenshot)
        let ed_040_jar = tmp.join("endlessdream-0.4.0.jar");
        write_test_jar(
            &ed_040_jar,
            &[
                ("bms/player/beatoraja/MainLoader.class", main_loader.clone()),
                (
                    "bms/player/beatoraja/Config.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/Config",
                        &[
                            "enableHttp",
                            "downloadSource",
                            "defaultDownloadURL",
                            "downloadDirectory",
                            "useObsWs",
                            "useDiscordRPC",
                        ],
                    ),
                ),
            ],
        );
        assert_eq!(
            inspect_core_jar_capabilities(&ed_040_jar),
            CoreJarCapabilities {
                enable_http: true,
                download_source: true,
                default_download_url: true,
                download_directory: true,
                obs_ws: true,
                discord_rpc: true,
                clipboard_screenshot: false,
                ..Default::default()
            }
        );

        // EndlessDream 0.4.1 (adds setClipboardScreenshot)
        let ed_041_jar = tmp.join("endlessdream-0.4.1.jar");
        write_test_jar(
            &ed_041_jar,
            &[
                ("bms/player/beatoraja/MainLoader.class", main_loader),
                (
                    "bms/player/beatoraja/Config.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/Config",
                        &[
                            "enableHttp",
                            "downloadSource",
                            "defaultDownloadURL",
                            "downloadDirectory",
                            "useObsWs",
                            "useDiscordRPC",
                            "setClipboardScreenshot",
                        ],
                    ),
                ),
            ],
        );
        assert_eq!(
            inspect_core_jar_capabilities(&ed_041_jar),
            CoreJarCapabilities {
                enable_http: true,
                download_source: true,
                default_download_url: true,
                download_directory: true,
                obs_ws: true,
                discord_rpc: true,
                clipboard_screenshot: true,
                ..Default::default()
            }
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn inspect_capabilities_detects_host_mod_spi_and_multi_rule_ir() {
        let tmp = std::env::temp_dir().join(format!("raja-caps-spi-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let main_loader = build_synthetic_utf8_class("bms/player/beatoraja/MainLoader", &[]);

        // Stock core: IRConnection without supportsMultiRulePlayData, no Host Mod SPI
        let stock_jar = tmp.join("beatoraja-stock.jar");
        write_test_jar(
            &stock_jar,
            &[
                ("bms/player/beatoraja/MainLoader.class", main_loader.clone()),
                (
                    "bms/player/beatoraja/ir/IRConnection.class",
                    build_synthetic_utf8_class("bms/player/beatoraja/ir/IRConnection", &["getPlayData"]),
                ),
            ],
        );
        let stock_caps = inspect_core_jar_capabilities(&stock_jar);
        assert!(!stock_caps.host_mod_spi);
        assert!(stock_caps.ir_connection);
        assert!(!stock_caps.multi_rule_ir);

        // Partial SPI (only BeatorajaMod without ModRuntime) must NOT report host_mod_spi=true
        let partial_jar = tmp.join("beatoraja-partial-spi.jar");
        write_test_jar(
            &partial_jar,
            &[
                ("bms/player/beatoraja/MainLoader.class", main_loader.clone()),
                (
                    "bms/player/beatoraja/mod/BeatorajaMod.class",
                    build_synthetic_utf8_class("bms/player/beatoraja/mod/BeatorajaMod", &[]),
                ),
            ],
        );
        let partial_caps = inspect_core_jar_capabilities(&partial_jar);
        assert!(!partial_caps.host_mod_spi);
        assert!(!partial_caps.ir_connection);
        assert!(!partial_caps.multi_rule_ir);

        // Full beatoraja-e: BeatorajaMod + ModRuntime + IRConnection.supportsMultiRulePlayData
        let enhanced_jar = tmp.join("beatoraja-e.jar");
        write_test_jar(
            &enhanced_jar,
            &[
                ("bms/player/beatoraja/MainLoader.class", main_loader),
                (
                    "bms/player/beatoraja/mod/BeatorajaMod.class",
                    build_synthetic_utf8_class("bms/player/beatoraja/mod/BeatorajaMod", &[]),
                ),
                (
                    "bms/player/beatoraja/mod/ModRuntime.class",
                    build_synthetic_utf8_class("bms/player/beatoraja/mod/ModRuntime", &[]),
                ),
                (
                    "bms/player/beatoraja/ir/IRConnection.class",
                    build_synthetic_utf8_class(
                        "bms/player/beatoraja/ir/IRConnection",
                        &["supportsMultiRulePlayData"],
                    ),
                ),
            ],
        );
        let enhanced_caps = inspect_core_jar_capabilities(&enhanced_jar);
        assert!(enhanced_caps.host_mod_spi);
        assert!(enhanced_caps.ir_connection);
        assert!(enhanced_caps.multi_rule_ir);

        let _ = fs::remove_dir_all(&tmp);
    }
}
