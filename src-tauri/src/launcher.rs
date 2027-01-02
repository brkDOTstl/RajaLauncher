use crate::classfile::{parse_download_source_meta_name, parse_http_download_source_classes};
use crate::config::{
    capture_disabled_ir_snapshot, parse_tolerant_json, restore_disabled_ir_accounts,
    restore_extended_keys, write_json_atomic, DisabledIrGuardSnapshot,
};
use crate::models::{
    CoreJarCapabilities, GameInstance, GameStateEvent, LaunchRequest, LogLineEvent,
};
use crate::runtime::resolve_compatible_java_exe;
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use tauri::{AppHandle, Emitter};
use zip::ZipArchive;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;
#[cfg(target_os = "windows")]
const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x00008000;
#[cfg(target_os = "windows")]
const HIGH_PRIORITY_CLASS: u32 = 0x00000080;

pub struct RunningProcessState {
    pub pid: Option<u32>,
    pub core_jar: Option<String>,
    pub mode: Option<String>,
    pub companion_pids: Vec<u32>,
}

impl Default for RunningProcessState {
    fn default() -> Self {
        Self {
            pid: None,
            core_jar: None,
            mode: None,
            companion_pids: Vec::new(),
        }
    }
}

pub type SharedProcessState = Arc<Mutex<RunningProcessState>>;

fn emit_log(app: &AppHandle, level: &str, text: impl Into<String>) {
    let evt = LogLineEvent {
        timestamp: Local::now().format("%H:%M:%S").to_string(),
        level: level.to_string(),
        text: text.into(),
    };
    let _ = app.emit("game-log", evt);
}

fn emit_state(app: &AppHandle, state: GameStateEvent) {
    let _ = app.emit("game-state", state);
}

/// Splits shell-style arguments while respecting double quotes.
fn split_args(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in raw.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn resolve_path(game_dir: &Path, p: &str) -> PathBuf {
    let pb = PathBuf::from(p);
    if pb.is_absolute() {
        pb
    } else {
        game_dir.join(pb)
    }
}

#[cfg(target_os = "windows")]
fn kill_pid_tree(pid: u32) {
    let mut cmd = Command::new("taskkill");
    cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _ = cmd.status();
}

#[cfg(not(target_os = "windows"))]
fn kill_pid_tree(pid: u32) {
    let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
}

const HTTP_DOWNLOAD_PROCESSOR_CLASS: &str = "bms/tool/mdprocessor/HttpDownloadProcessor.class";
const DOWNLOAD_SOURCE_RESTORE_FILE: &str = ".raja-download-source-restore.json";
const DOWNLOAD_SOURCE_FALLBACK_PRIORITY: &[&str] = &["konmai", "ginger", "wriggle", "custom"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadSourceRestoreGuard {
    pub original_source: String,
    pub temp_fallback: String,
    #[serde(default)]
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadSourceRestoreOutcome {
    Restored { original: String },
    KeptUserChoice { current: String, original: String },
    AlreadyOriginal { original: String },
    SkippedMissingConfig,
}

fn known_download_source_name_from_class(internal_class: &str) -> Option<&'static str> {
    let trimmed = internal_class.trim_end_matches(".class");
    match trimmed {
        "bms/tool/mdprocessor/WriggleDownloadSource" => Some("wriggle"),
        "bms/tool/mdprocessor/KonmaiDownloadSource" => Some("konmai"),
        "bms/tool/mdprocessor/GingerDownloadSource" => Some("ginger"),
        "bms/tool/mdprocessor/CustomDownloadSource" => Some("Custom"),
        _ => None,
    }
}

/// Inspects a core JAR for Endless Dream's `HttpDownloadProcessor` and returns
/// the exact `META.getName()` strings supported by its `*DownloadSource` classes.
///
/// Returns `Ok(None)` when the JAR does not contain `HttpDownloadProcessor.class`
/// (e.g. stock `beatoraja.jar` or classic `LR2oraja`).
pub fn detect_jar_download_sources(jar_path: &Path) -> Result<Option<Vec<String>>, String> {
    let file = File::open(jar_path)
        .map_err(|e| format!("Failed to open core JAR {}: {}", jar_path.display(), e))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("Failed to read core JAR {}: {}", jar_path.display(), e))?;

    let proc_bytes = match archive.by_name(HTTP_DOWNLOAD_PROCESSOR_CLASS) {
        Ok(mut entry) => {
            let mut buf = Vec::new();
            let _ = entry.read_to_end(&mut buf);
            buf
        }
        Err(_) => return Ok(None),
    };

    // 1. Prefer the exact classes referenced by `HttpDownloadProcessor.class` bytecode.
    let mut candidate_classes = parse_http_download_source_classes(&proc_bytes).unwrap_or_default();

    // 2. Fallback for stub/synthetic JARs or refactored loaders: scan top-level
    // `bms/tool/mdprocessor/*DownloadSource.class` entries directly from the archive.
    if candidate_classes.is_empty() {
        for idx in 0..archive.len() {
            let Ok(entry) = archive.by_index(idx) else {
                continue;
            };
            let name = entry.name();
            if name.starts_with("bms/tool/mdprocessor/")
                && name.ends_with("DownloadSource.class")
                && !name.contains('$')
                && name != "bms/tool/mdprocessor/HttpDownloadSource.class"
            {
                let internal = name.trim_end_matches(".class").to_string();
                if !candidate_classes.iter().any(|c| c == &internal) {
                    candidate_classes.push(internal);
                }
            }
        }
        candidate_classes.sort();
    }

    let mut supported = Vec::new();
    for cls in candidate_classes {
        let entry_name = format!("{}.class", cls);
        let parsed_name = archive.by_name(&entry_name).ok().and_then(|mut entry| {
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf).ok()?;
            parse_download_source_meta_name(&buf)
        });
        let source_name = parsed_name
            .or_else(|| known_download_source_name_from_class(&cls).map(|s| s.to_string()));
        if let Some(name) = source_name {
            if !name.is_empty() && !supported.iter().any(|existing| existing == &name) {
                supported.push(name);
            }
        }
    }

    Ok(Some(supported))
}

fn choose_fallback_download_source(supported: &[String]) -> Option<String> {
    for &preferred in DOWNLOAD_SOURCE_FALLBACK_PRIORITY {
        if let Some(exact) = supported.iter().find(|s| s.eq_ignore_ascii_case(preferred)) {
            return Some(exact.clone());
        }
    }
    supported.first().cloned()
}

fn save_download_source_restore_file(
    game_dir: &Path,
    guard: &DownloadSourceRestoreGuard,
) -> Result<(), String> {
    let path = game_dir.join(DOWNLOAD_SOURCE_RESTORE_FILE);
    let val = serde_json::to_value(guard)
        .map_err(|e| format!("Failed to serialize restore guard: {}", e))?;
    write_json_atomic(&path, &val)
}

fn remove_download_source_restore_file(game_dir: &Path) {
    let path = game_dir.join(DOWNLOAD_SOURCE_RESTORE_FILE);
    let _ = fs::remove_file(path);
}

#[cfg(target_os = "windows")]
fn is_java_pid_running(pid: u32) -> bool {
    let mut cmd = Command::new("tasklist");
    cmd.args(["/FI", &format!("PID eq {}", pid), "/NH", "/FO", "CSV"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let Ok(out) = cmd.output() else {
        return false;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let pid_needle = format!(",\"{}\",", pid);
    text.lines().any(|line| {
        let lower = line.to_ascii_lowercase();
        line.contains(&pid_needle) && (lower.contains("java.exe") || lower.contains("javaw.exe"))
    })
}

#[cfg(not(target_os = "windows"))]
fn is_java_pid_running(pid: u32) -> bool {
    let Ok(out) = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output()
    else {
        return false;
    };
    let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
    out.status.success() && text.contains("java")
}

/// Checks whether `config_sys.json`'s `downloadSource` is supported by the target core JAR.
/// If `enableHttp` is `true` and `downloadSource` is a non-empty value missing from the JAR's
/// `HttpDownloadProcessor.DOWNLOAD_SOURCES`, atomically patches ONLY `downloadSource` to a
/// supported fallback and returns a guard that restores the original value on exit.
pub fn prepare_download_source_compat(
    game_dir: &Path,
    core_jar_path: &Path,
) -> Result<Option<DownloadSourceRestoreGuard>, String> {
    let Some(supported) = detect_jar_download_sources(core_jar_path)? else {
        return Ok(None);
    };
    if supported.is_empty() {
        return Ok(None);
    }

    let sys_path = game_dir.join("config_sys.json");
    if !sys_path.is_file() {
        return Ok(None);
    }
    let mut config_val = parse_tolerant_json(&sys_path)?;
    let Some(obj) = config_val.as_object_mut() else {
        return Ok(None);
    };

    let enable_http = obj
        .get("enableHttp")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !enable_http {
        return Ok(None);
    }

    let Some(current_source) = obj
        .get("downloadSource")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
    else {
        return Ok(None);
    };
    if current_source.is_empty() || supported.iter().any(|s| s == &current_source) {
        return Ok(None);
    }

    let Some(fallback) = choose_fallback_download_source(&supported) else {
        return Ok(None);
    };

    obj.insert(
        "downloadSource".to_string(),
        Value::String(fallback.clone()),
    );
    write_json_atomic(&sys_path, &config_val)?;

    let guard = DownloadSourceRestoreGuard {
        original_source: current_source,
        temp_fallback: fallback,
        pid: None,
    };
    let _ = save_download_source_restore_file(game_dir, &guard);
    Ok(Some(guard))
}

/// Restores `downloadSource` back to `guard.original_source` after the game exits,
/// provided `config_sys.json` still contains `guard.temp_fallback` (respecting any explicit
/// user change made in-game). Always removes the pending restore guard file on completion.
pub fn restore_download_source_on_exit(
    game_dir: &Path,
    guard: &DownloadSourceRestoreGuard,
) -> Result<DownloadSourceRestoreOutcome, String> {
    let sys_path = game_dir.join("config_sys.json");
    if !sys_path.is_file() {
        remove_download_source_restore_file(game_dir);
        return Ok(DownloadSourceRestoreOutcome::SkippedMissingConfig);
    }

    let mut config_val = parse_tolerant_json(&sys_path)?;
    let Some(obj) = config_val.as_object_mut() else {
        remove_download_source_restore_file(game_dir);
        return Ok(DownloadSourceRestoreOutcome::SkippedMissingConfig);
    };

    let current = obj
        .get("downloadSource")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let outcome = match current {
        Some(ref cur) if cur == &guard.temp_fallback => {
            obj.insert(
                "downloadSource".to_string(),
                Value::String(guard.original_source.clone()),
            );
            write_json_atomic(&sys_path, &config_val)?;
            DownloadSourceRestoreOutcome::Restored {
                original: guard.original_source.clone(),
            }
        }
        Some(ref cur) if cur == &guard.original_source => {
            DownloadSourceRestoreOutcome::AlreadyOriginal {
                original: guard.original_source.clone(),
            }
        }
        Some(cur) => DownloadSourceRestoreOutcome::KeptUserChoice {
            current: cur,
            original: guard.original_source.clone(),
        },
        None => DownloadSourceRestoreOutcome::KeptUserChoice {
            current: String::new(),
            original: guard.original_source.clone(),
        },
    };

    remove_download_source_restore_file(game_dir);
    Ok(outcome)
}

/// Recovers any pending `downloadSource` restore left behind if RajaLauncher exited
/// unexpectedly while a guarded game session was active.
pub fn recover_stale_download_source_restore(
    game_dir: &Path,
) -> Result<Option<DownloadSourceRestoreOutcome>, String> {
    let guard_path = game_dir.join(DOWNLOAD_SOURCE_RESTORE_FILE);
    if !guard_path.is_file() {
        return Ok(None);
    }

    let raw = match fs::read_to_string(&guard_path) {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    let guard: DownloadSourceRestoreGuard = match serde_json::from_str(&raw) {
        Ok(g) => g,
        Err(_) => {
            remove_download_source_restore_file(game_dir);
            return Ok(None);
        }
    };

    if let Some(pid) = guard.pid {
        if is_java_pid_running(pid) {
            return Ok(None);
        }
    }

    restore_download_source_on_exit(game_dir, &guard).map(Some)
}

fn build_command_preview_with_probe<F>(
    instance: &GameInstance,
    mode: &str,
    bms_file: Option<&str>,
    zgc_probe: F,
) -> Result<String, String>
where
    F: FnMut(&Path) -> bool,
{
    let game_dir = Path::new(&instance.game_dir);
    let core_jar = instance
        .selected_core_jar
        .as_deref()
        .ok_or("No core JAR selected")?;
    let core_jar_full = resolve_path(game_dir, core_jar);
    let target = crate::scanner::inspect_core_launch_target(&core_jar_full, mode);
    let rt = resolve_compatible_java_exe(
        game_dir,
        &instance.runtime_mode,
        instance.custom_java_path.as_deref(),
        &target,
    )?
    .runtime;

    let args = build_java_args_for_runtime(
        instance,
        game_dir,
        core_jar,
        mode,
        bms_file,
        Path::new(&rt.java_exe),
        &rt.version,
        zgc_probe,
    )?;
    let mut parts = vec![format!("\"{}\"", rt.java_exe)];
    for a in args {
        if a.contains(' ') {
            parts.push(format!("\"{}\"", a));
        } else {
            parts.push(a);
        }
    }
    Ok(parts.join(" "))
}

/// Builds a preview of the launch command (for UI inspection / debugging).
pub fn build_command_preview(
    instance: &GameInstance,
    mode: &str,
    bms_file: Option<&str>,
) -> Result<String, String> {
    build_command_preview_with_probe(instance, mode, bms_file, crate::runtime::probe_zgc_support)
}

fn is_paired_jvm_flag(flag: &str) -> bool {
    matches!(
        flag,
        "--add-opens"
            | "--add-exports"
            | "--add-reads"
            | "--add-modules"
            | "--limit-modules"
            | "--patch-module"
            | "--module-path"
            | "-p"
            | "--upgrade-module-path"
            | "--enable-native-access"
            | "--source"
            | "-cp"
            | "-classpath"
            | "--class-path"
    )
}

/// Appends JVM argument tokens without mangling paired flags (e.g. multiple `--add-opens <pkg>=ALL-UNNAMED`)
/// or conflicting `-Dkey=value` overrides.
fn append_jvm_tokens(args: &mut Vec<String>, tokens: &[String]) {
    let mut i = 0;
    while i < tokens.len() {
        let tok = &tokens[i];
        let is_pair = i + 1 < tokens.len()
            && (is_paired_jvm_flag(tok)
                || (tok.starts_with('-')
                    && !tok.contains('=')
                    && !tok.contains(':')
                    && !tokens[i + 1].starts_with('-')));

        if is_pair {
            let val = &tokens[i + 1];
            let dup = args.windows(2).any(|w| w[0] == *tok && w[1] == *val);
            if !dup {
                args.push(tok.clone());
                args.push(val.clone());
            }
            i += 2;
        } else {
            if let Some((prop_key, _)) = tok.strip_prefix("-D").and_then(|s| s.split_once('=')) {
                let prefix = format!("-D{}=", prop_key);
                if let Some(pos) = args.iter().rposition(|a| a.starts_with(&prefix)) {
                    if args[pos] != *tok {
                        args[pos] = tok.clone();
                    }
                } else {
                    args.push(tok.clone());
                }
            } else if !args.contains(tok) {
                args.push(tok.clone());
            }
            i += 1;
        }
    }
}

fn push_default_prop_if_absent(args: &mut Vec<String>, prop: &str) {
    if let Some((prop_key, _)) = prop.strip_prefix("-D").and_then(|s| s.split_once('=')) {
        let prefix = format!("-D{}=", prop_key);
        let bare = format!("-D{}", prop_key);
        if args.iter().any(|a| a.starts_with(&prefix) || a == &bare) {
            return;
        }
    }
    args.push(prop.to_string());
}

fn is_gc_collector_flag(tok: &str) -> bool {
    matches!(
        tok,
        "-XX:+UseG1GC"
            | "-XX:-UseG1GC"
            | "-XX:+UseZGC"
            | "-XX:-UseZGC"
            | "-XX:+UseSerialGC"
            | "-XX:-UseSerialGC"
            | "-XX:+UseParallelGC"
            | "-XX:-UseParallelGC"
            | "-XX:+UseParallelOldGC"
            | "-XX:-UseParallelOldGC"
            | "-XX:+UseConcMarkSweepGC"
            | "-XX:-UseConcMarkSweepGC"
            | "-XX:+UseShenandoahGC"
            | "-XX:-UseShenandoahGC"
            | "-XX:+UseEpsilonGC"
            | "-XX:-UseEpsilonGC"
            | "-Xincgc"
    )
}

fn apply_gc_preset_flags<F>(
    args: &mut Vec<String>,
    instance: &GameInstance,
    mode: &str,
    java_exe: &Path,
    runtime_version: &str,
    mut zgc_probe: F,
) -> Result<Option<String>, String>
where
    F: FnMut(&Path) -> bool,
{
    if mode == "config" {
        return Ok(None);
    }
    match instance.gc_preset.trim() {
        "" | "default" => Ok(None),
        "auto-zgc" => {
            if args.iter().any(|t| is_gc_collector_flag(t)) {
                return Ok(None);
            }
            if zgc_probe(java_exe) {
                args.push("-XX:+UseZGC".to_string());
                Ok(None)
            } else {
                Ok(Some(format!(
                    "Auto-ZGC fallback: Java runtime ({}) does not support -XX:+UseZGC; using runtime default GC.",
                    runtime_version
                )))
            }
        }
        "zgc" => {
            if !zgc_probe(java_exe) {
                return Err(format!(
                    "Selected Java runtime ({}) does not support -XX:+UseZGC. Choose Java 15+ or another GC preset.",
                    runtime_version
                ));
            }
            args.retain(|t| !is_gc_collector_flag(t));
            args.push("-XX:+UseZGC".to_string());
            Ok(None)
        }
        "g1-lowpause" => {
            args.retain(|t| !is_gc_collector_flag(t));
            args.push("-XX:+UseG1GC".to_string());
            if !args.iter().any(|t| {
                matches!(
                    t.as_str(),
                    "-XX:+ExplicitGCInvokesConcurrent"
                        | "-XX:-ExplicitGCInvokesConcurrent"
                        | "-XX:+DisableExplicitGC"
                )
            }) {
                args.push("-XX:+ExplicitGCInvokesConcurrent".to_string());
            }
            if !args.iter().any(|t| t.starts_with("-XX:MaxGCPauseMillis=")) {
                args.push("-XX:MaxGCPauseMillis=10".to_string());
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

fn append_perf_jvm_flags(
    args: &mut Vec<String>,
    instance: &GameInstance,
    mode: &str,
    caps: &CoreJarCapabilities,
) {
    if mode == "config" {
        return;
    }
    if caps.wasapi_mode {
        match instance.wasapi_mode.trim() {
            "shared-lowlatency" => {
                push_default_prop_if_absent(args, "-Dbeatoraja.wasapiMode=shared-lowlatency");
            }
            "exclusive" => {
                push_default_prop_if_absent(args, "-Dbeatoraja.wasapiMode=exclusive");
            }
            _ => {}
        }
    }
    if caps.windows_raw_keyboard && instance.windows_raw_keyboard {
        push_default_prop_if_absent(args, "-Dbeatoraja.windowsRawKeyboard=true");
    }
    if caps.audio_diagnostics && instance.audio_diagnostics {
        push_default_prop_if_absent(args, "-Dbeatoraja.audioDiagnostics=true");
    }
}

/// Prepends `<game_dir>/natives` to child `PATH` so dependent DLLs (e.g. `portaudio_x64.dll` next to `jportaudio_x64.dll`) resolve on Windows.
fn configure_natives_path_env(cmd: &mut Command, game_dir: &Path) {
    let natives_dir = game_dir.join("natives");
    if !natives_dir.is_dir() {
        return;
    }
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let mut entries: Vec<PathBuf> = vec![natives_dir.clone()];
    for p in std::env::split_paths(&existing) {
        if !p
            .to_string_lossy()
            .eq_ignore_ascii_case(&natives_dir.to_string_lossy())
        {
            entries.push(p);
        }
    }
    if let Ok(joined) = std::env::join_paths(entries) {
        cmd.env("PATH", joined);
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else {
                    out.push(comp);
                }
            }
            _ => out.push(comp),
        }
    }
    if out.as_os_str().is_empty() {
        path.to_path_buf()
    } else {
        out
    }
}

pub(crate) fn resolve_cp_path(game_dir: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        normalize_path(path)
    } else {
        normalize_path(&game_dir.join(path))
    }
}

pub(crate) fn classpath_separator() -> &'static str {
    if cfg!(windows) {
        ";"
    } else {
        ":"
    }
}

pub(crate) fn push_unique_cp_entry(entries: &mut Vec<String>, entry: String) {
    #[cfg(windows)]
    let exists = entries.iter().any(|e| e.eq_ignore_ascii_case(&entry));
    #[cfg(not(windows))]
    let exists = entries.iter().any(|e| e == &entry);
    if !exists {
        entries.push(entry);
    }
}

/// Collects resolved, deduplicated classpath entries for a core JAR and any sibling `lib/*.jar`
/// when the core JAR resides in `lib/` (Gradle `installDist` layout).
pub(crate) fn collect_core_jar_entries(game_dir: &Path, core_jar: &Path) -> Vec<String> {
    let core_jar_full = resolve_cp_path(game_dir, core_jar);
    let mut cp_entries = Vec::new();
    push_unique_cp_entry(&mut cp_entries, core_jar_full.to_string_lossy().to_string());
    for lib_jar in collect_lib_dir_jars(game_dir, &core_jar_full) {
        let norm_lib = normalize_path(Path::new(&lib_jar));
        push_unique_cp_entry(&mut cp_entries, norm_lib.to_string_lossy().to_string());
    }
    cp_entries
}

/// Builds a normalized, deduplicated `-cp` string containing `helpers_jar`, `core_jar`,
/// and all sibling `lib/*.jar` files when `core_jar` is inside `lib/`.
pub(crate) fn build_core_and_helper_classpath(
    game_dir: &Path,
    core_jar: &Path,
    helpers_jar: &Path,
) -> String {
    let mut cp_entries = Vec::new();
    let norm_helpers = normalize_path(helpers_jar);
    push_unique_cp_entry(&mut cp_entries, norm_helpers.to_string_lossy().to_string());
    for entry in collect_core_jar_entries(game_dir, core_jar) {
        push_unique_cp_entry(&mut cp_entries, entry);
    }
    cp_entries.join(classpath_separator())
}

fn is_other_core_jar_in_lib(path: &Path) -> bool {
    let lower = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if lower.starts_with("beatoraja") || lower.starts_with("lr2oraja") {
        return true;
    }
    fs::File::open(path)
        .ok()
        .and_then(|f| zip::ZipArchive::new(f).ok())
        .map(|mut arc| {
            arc.by_name("bms/player/beatoraja/MainLoader.class").is_ok()
                || arc.by_name("bms/player/beatoraja/DesktopLauncher.class").is_ok()
        })
        .unwrap_or(false)
}

fn collect_lib_dir_jars(game_dir: &Path, core_jar_full: &Path) -> Vec<String> {
    let lib_dir = normalize_path(&game_dir.join("lib"));
    let in_lib_dir = core_jar_full
        .parent()
        .map(|p| {
            let norm_parent = normalize_path(p);
            #[cfg(windows)]
            {
                norm_parent
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&lib_dir.to_string_lossy())
            }
            #[cfg(not(windows))]
            {
                norm_parent == lib_dir
            }
        })
        .unwrap_or(false);
    if !in_lib_dir || !lib_dir.is_dir() {
        return Vec::new();
    }

    let core_name = core_jar_full
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase());
    let mut jars: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir(&lib_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(ext) = p.extension() {
                    if ext.eq_ignore_ascii_case("jar") {
                        let same_as_core = p
                            .file_name()
                            .map(|n| Some(n.to_string_lossy().to_lowercase()) == core_name)
                            .unwrap_or(false);
                        if !same_as_core && !is_other_core_jar_in_lib(&p) {
                            jars.push(p.to_string_lossy().to_string());
                        }
                    }
                }
            }
        }
    }
    jars.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    jars
}

#[cfg(test)]
fn build_java_args(
    instance: &GameInstance,
    game_dir: &Path,
    core_jar: &str,
    mode: &str,
    bms_file: Option<&str>,
) -> Vec<String> {
    build_java_args_for_runtime(
        instance,
        game_dir,
        core_jar,
        mode,
        bms_file,
        Path::new("java.exe"),
        "17",
        |_| true,
    )
    .expect("build_java_args test wrapper failed")
}

fn build_java_args_for_runtime<F>(
    instance: &GameInstance,
    game_dir: &Path,
    core_jar: &str,
    mode: &str,
    bms_file: Option<&str>,
    java_exe: &Path,
    runtime_version: &str,
    zgc_probe: F,
) -> Result<Vec<String>, String>
where
    F: FnMut(&Path) -> bool,
{
    let (args, _) = build_java_args_for_runtime_with_notice(
        instance,
        game_dir,
        core_jar,
        mode,
        bms_file,
        java_exe,
        runtime_version,
        zgc_probe,
    )?;
    Ok(args)
}

fn build_java_args_for_runtime_with_notice<F>(
    instance: &GameInstance,
    game_dir: &Path,
    core_jar: &str,
    mode: &str,
    bms_file: Option<&str>,
    java_exe: &Path,
    runtime_version: &str,
    zgc_probe: F,
) -> Result<(Vec<String>, Option<String>), String>
where
    F: FnMut(&Path) -> bool,
{
    let mut args: Vec<String> = Vec::new();
    let core_jar_full = resolve_path(game_dir, core_jar);
    let has_desktop_launcher = crate::scanner::jar_has_desktop_launcher(&core_jar_full);
    let core_caps = crate::scanner::inspect_core_jar_capabilities(&core_jar_full);

    // 1. Enabled Mods / JavaAgents (decoupled from core JAR!)
    //    `host-mod-spi` JARs load via Host Mod SPI (`mods/*.jar`), NEVER `-javaagent:`.
    let mut extra_cp: Vec<String> = Vec::new();
    for m in &instance.mods {
        if !m.enabled || m.load_kind == "host-mod-spi" || m.load_kind == "ir-plugin" {
            continue;
        }
        let jar_full = resolve_path(game_dir, &m.jar_path);
        if !jar_full.is_file() {
            continue;
        }
        let agent_spec = if m.agent_args.trim().is_empty() {
            format!("-javaagent:{}", jar_full.to_string_lossy())
        } else {
            format!("-javaagent:{}={}", jar_full.to_string_lossy(), m.agent_args.trim())
        };
        args.push(agent_spec);

        for cp_item in &m.extra_classpath {
            let trimmed = cp_item.trim();
            if !trimmed.is_empty() {
                let p = resolve_path(game_dir, trimmed);
                if p.exists() {
                    let s = p.to_string_lossy().to_string();
                    if !extra_cp.contains(&s) {
                        extra_cp.push(s);
                    }
                }
            }
        }
        let mod_tokens: Vec<String> = m
            .extra_jvm_args
            .iter()
            .flat_map(|jvm_arg| split_args(jvm_arg))
            .collect();
        append_jvm_tokens(&mut args, &mod_tokens);
    }

    // Resolve active IR plugin JAR paths
    let mut ir_cp_entries = Vec::new();
    for ir_rel in &instance.enabled_ir_paths {
        let ir_full = resolve_path(game_dir, ir_rel);
        if ir_full.is_file() {
            let s = ir_full.to_string_lossy().to_string();
            if !ir_cp_entries.contains(&s) {
                ir_cp_entries.push(s);
            }
        }
    }

    // 2. Heap & standard beatoraja JVM properties
    if instance.jvm_max_mem_mb >= 512 {
        args.push(format!("-Xmx{}M", instance.jvm_max_mem_mb));
    }
    push_default_prop_if_absent(&mut args, "-Dfile.encoding=UTF-8");
    push_default_prop_if_absent(&mut args, "-Dstdout.encoding=UTF-8");
    push_default_prop_if_absent(&mut args, "-Dstderr.encoding=UTF-8");
    push_default_prop_if_absent(&mut args, "-Dsun.java2d.opengl=false");
    push_default_prop_if_absent(&mut args, "-Dawt.useSystemAAFontSettings=on");
    push_default_prop_if_absent(&mut args, "-Dswing.aatext=true");
    push_default_prop_if_absent(&mut args, "-Djava.library.path=.;natives");
    if has_desktop_launcher && mode != "config" {
        push_default_prop_if_absent(&mut args, "-Dbeatoraja.gameProcess=true");
    }

    let extra_tokens = split_args(&instance.jvm_extra_args);
    append_jvm_tokens(&mut args, &extra_tokens);
    if crate::runtime::parse_java_major_version(runtime_version).is_some_and(|m| m >= 24)
        && !args
            .iter()
            .any(|a| a == "--enable-native-access" || a.starts_with("--enable-native-access="))
    {
        args.push("--enable-native-access=ALL-UNNAMED".to_string());
    }
    if has_desktop_launcher {
        args.retain(|a| {
            a != "-Dbeatoraja.ir.classpath"
                && !a.starts_with("-Dbeatoraja.ir.classpath=")
                && a != "-Dbeatoraja.ir.classpath.explicit"
                && !a.starts_with("-Dbeatoraja.ir.classpath.explicit=")
        });
        args.push("-Dbeatoraja.ir.classpath.explicit=true".to_string());
        args.push(format!("-Dbeatoraja.ir.classpath={}", ir_cp_entries.join(";")));
    }
    let gc_notice =
        apply_gc_preset_flags(&mut args, instance, mode, java_exe, runtime_version, zgc_probe)?;
    append_perf_jvm_flags(&mut args, instance, mode, &core_caps);

    // 3. Classpath: Core JAR (+ Gradle lib/*.jar siblings) + [IR JARs only for MainLoader] + Mod extra classpath
    let mut cp_entries = collect_core_jar_entries(game_dir, &core_jar_full);

    if !has_desktop_launcher {
        for ir_entry in ir_cp_entries {
            push_unique_cp_entry(&mut cp_entries, ir_entry);
        }
    }
    for ec in extra_cp {
        push_unique_cp_entry(&mut cp_entries, ec);
    }

    args.push("-cp".to_string());
    args.push(cp_entries.join(classpath_separator()));

    // 4. Main class: DesktopLauncher (0.9.0 / beatoraja-perf direct game-process mode) or MainLoader (0.8.x / ED / LR2oraja)
    if has_desktop_launcher {
        args.push("bms.player.beatoraja.DesktopLauncher".to_string());
    } else {
        args.push("bms.player.beatoraja.MainLoader".to_string());
    }

    // 5. Launch mode flags
    if has_desktop_launcher && mode != "config" {
        args.push("--game".to_string());
    }
    match mode {
        "play" => {
            args.push("-s".to_string());
        }
        "config" => {
            // No -s -> opens native beatoraja JavaFX configuration UI
        }
        "autoplay" => {
            args.push("-a".to_string());
            if let Some(bms) = bms_file {
                args.push(bms.to_string());
            }
        }
        "practice" => {
            args.push("-p".to_string());
            if let Some(bms) = bms_file {
                args.push(bms.to_string());
            }
        }
        "replay1" => {
            args.push("-r1".to_string());
            if let Some(bms) = bms_file {
                args.push(bms.to_string());
            }
        }
        "replay2" => {
            args.push("-r2".to_string());
            if let Some(bms) = bms_file {
                args.push(bms.to_string());
            }
        }
        "replay3" => {
            args.push("-r3".to_string());
            if let Some(bms) = bms_file {
                args.push(bms.to_string());
            }
        }
        "replay4" => {
            args.push("-r4".to_string());
            if let Some(bms) = bms_file {
                args.push(bms.to_string());
            }
        }
        "bms" => {
            if let Some(bms) = bms_file {
                args.push(bms.to_string());
            } else {
                args.push("-s".to_string());
            }
        }
        _ => {
            args.push("-s".to_string());
        }
    }

    Ok((args, gc_notice))
}

fn collect_enabled_ir_names(
    game_dir: &Path,
    enabled_ir_paths: &[String],
    target: &crate::scanner::CoreLaunchTarget,
) -> HashSet<String> {
    let mut names = HashSet::new();
    for ir_rel in enabled_ir_paths {
        let ir_full = resolve_path(game_dir, ir_rel);
        if !ir_full.is_file() {
            continue;
        }
        let source_dir = Path::new(ir_rel)
            .parent()
            .and_then(|p| p.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("ir");
        if let Some(info) = crate::scanner::inspect_ir_plugin(&ir_full, game_dir, source_dir) {
            if !info.ir_name.is_empty() {
                names.insert(info.ir_name);
            }
        }
    }
    if !target.has_desktop_launcher {
        for name in &target.builtin_ir_names {
            if !name.is_empty() {
                names.insert(name.clone());
            }
        }
    }
    names
}

pub fn launch_game(
    app: AppHandle,
    proc_state: SharedProcessState,
    instance: GameInstance,
    req: LaunchRequest,
) -> Result<u32, String> {
    {
        let guard = proc_state.lock().map_err(|_| "Process state lock poisoned")?;
        if let Some(pid) = guard.pid {
            return Err(format!("Game is already running (PID {})", pid));
        }
    }

    let game_dir = PathBuf::from(&instance.game_dir);
    if !game_dir.is_dir() {
        return Err(format!("Game directory not found: {}", game_dir.display()));
    }

    let core_jar = instance
        .selected_core_jar
        .clone()
        .ok_or("No core JAR selected for this instance")?;
    let core_jar_full = resolve_path(&game_dir, &core_jar);
    if !core_jar_full.is_file() {
        return Err(format!("Core JAR not found: {}", core_jar));
    }

    let target = crate::scanner::inspect_core_launch_target(&core_jar_full, &req.mode);
    let resolved = resolve_compatible_java_exe(
        &game_dir,
        &instance.runtime_mode,
        instance.custom_java_path.as_deref(),
        &target,
    )?;
    if let Some(ref notice) = resolved.fallback_notice {
        emit_log(&app, "warn", notice.clone());
    }
    let rt = resolved.runtime;

    emit_log(
        &app,
        "info",
        format!(
            "Using Java {} ({}) [JavaFX: {}]",
            rt.version,
            rt.source,
            if rt.has_javafx { "OK" } else { "MISSING" }
        ),
    );
    if !rt.has_javafx {
        let msg = if req.mode == "config" {
            "Selected Java runtime does not report JavaFX modules; native JavaFX config window requires JavaFX."
        } else {
            "Selected Java runtime does not report JavaFX modules (required if core MainLoader extends javafx.application.Application)."
        };
        emit_log(&app, "warn", msg);
    }

    let (args, gc_notice) = build_java_args_for_runtime_with_notice(
        &instance,
        &game_dir,
        &core_jar,
        &req.mode,
        req.bms_file.as_deref(),
        Path::new(&rt.java_exe),
        &rt.version,
        crate::runtime::probe_zgc_support,
    )?;
    if let Some(notice) = gc_notice {
        emit_log(&app, "info", notice);
    }

    // Recover any stale downloadSource restore left behind by a previously killed launcher
    if let Ok(Some(DownloadSourceRestoreOutcome::Restored { original })) =
        recover_stale_download_source_restore(&game_dir)
    {
        emit_log(
            &app,
            "info",
            format!(
                "[RajaLauncher] Recovered previous session's downloadSource=\"{}\" in config_sys.json.",
                original
            ),
        );
    }

    // Config Guard: snapshot `config_sys.json` BEFORE any temporary compatibility patch
    // so stock beatoraja can't strip ED keys and the snapshot retains the original `downloadSource`.
    let config_snapshot: Option<Value> = if instance.protect_config {
        let sys_path = game_dir.join("config_sys.json");
        if sys_path.is_file() {
            match parse_tolerant_json(&sys_path) {
                Ok(v) => {
                    emit_log(&app, "info", "Config Guard: snapshot captured for config_sys.json");
                    Some(v)
                }
                Err(e) => {
                    emit_log(&app, "warn", format!("Config Guard snapshot skipped: {}", e));
                    None
                }
            }
        } else {
            None
        }
    } else {
        None
    };

    let disabled_ir_snapshot: Option<DisabledIrGuardSnapshot> = if instance.protect_config {
        let enabled_ir_names =
            collect_enabled_ir_names(&game_dir, &instance.enabled_ir_paths, &target);
        match capture_disabled_ir_snapshot(&game_dir, enabled_ir_names) {
            Ok(Some(snap)) => {
                emit_log(
                    &app,
                    "info",
                    format!(
                        "Config Guard: captured IR snapshot for player '{}' ({} disabled / {} total IR entries)",
                        snap.player_id,
                        snap.disabled_entries.len(),
                        snap.ordered_ir_names.len()
                    ),
                );
                Some(snap)
            }
            Ok(None) => None,
            Err(e) => {
                emit_log(&app, "warn", format!("Config Guard IR snapshot skipped: {}", e));
                None
            }
        }
    } else {
        None
    };

    // Endless Dream downloadSource compatibility guard (JAR-driven, bidirectional)
    let mut download_source_guard: Option<DownloadSourceRestoreGuard> =
        match prepare_download_source_compat(&game_dir, &core_jar_full) {
            Ok(Some(guard)) => {
                emit_log(
                    &app,
                    "warn",
                    format!(
                        "[RajaLauncher] Core JAR does not support downloadSource=\"{}\"; temporarily switching to \"{}\" for this session (will restore on exit).",
                        guard.original_source, guard.temp_fallback
                    ),
                );
                Some(guard)
            }
            Ok(None) => None,
            Err(e) => {
                emit_log(
                    &app,
                    "warn",
                    format!(
                        "[RajaLauncher] downloadSource compatibility check skipped: {}",
                        e
                    ),
                );
                None
            }
        };

    // Start companion pre-launch commands for enabled mods
    let mut companion_pids: Vec<u32> = Vec::new();
    for m in &instance.mods {
        if m.enabled && !m.pre_launch_cmd.trim().is_empty() {
            let cmd_str = m.pre_launch_cmd.trim();
            emit_log(
                &app,
                "info",
                format!("[Mod: {}] Starting companion: {}", m.name, cmd_str),
            );
            let mut c = Command::new("cmd");
            c.args(["/C", cmd_str])
                .current_dir(&game_dir)
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            #[cfg(target_os = "windows")]
            c.creation_flags(CREATE_NO_WINDOW);

            match c.spawn() {
                Ok(child) => {
                    if m.kill_companion_on_exit {
                        companion_pids.push(child.id());
                    }
                }
                Err(e) => {
                    emit_log(
                        &app,
                        "warn",
                        format!("[Mod: {}] Companion failed to start: {}", m.name, e),
                    );
                }
            }
        }
    }

    emit_log(
        &app,
        "info",
        format!("Launching {} (mode: {})", core_jar, req.mode),
    );
    emit_log(&app, "info", format!("CMD: \"{}\" {}", rt.java_exe, args.join(" ")));

    let mut cmd = Command::new(&rt.java_exe);
    configure_natives_path_env(&mut cmd, &game_dir);
    cmd.current_dir(&game_dir)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    {
        let mut flags = CREATE_NO_WINDOW;
        match instance.process_priority.as_str() {
            "above_normal" => flags |= ABOVE_NORMAL_PRIORITY_CLASS,
            "high" => flags |= HIGH_PRIORITY_CLASS,
            _ => {}
        }
        cmd.creation_flags(flags);
    }

    let mut child: Child = cmd.spawn().map_err(|e| {
        for cpid in &companion_pids {
            kill_pid_tree(*cpid);
        }
        if let Some(ref ds_guard) = download_source_guard {
            let _ = restore_download_source_on_exit(&game_dir, ds_guard);
        }
        format!("Failed to start Java process: {}", e)
    })?;

    let pid = child.id();
    if let Some(ref mut ds_guard) = download_source_guard {
        ds_guard.pid = Some(pid);
        let _ = save_download_source_restore_file(&game_dir, ds_guard);
    }
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    {
        let mut guard = proc_state.lock().map_err(|_| "Process state lock poisoned")?;
        guard.pid = Some(pid);
        guard.core_jar = Some(core_jar.clone());
        guard.mode = Some(req.mode.clone());
        guard.companion_pids = companion_pids.clone();
    }

    emit_state(
        &app,
        GameStateEvent {
            running: true,
            pid: Some(pid),
            core_jar: Some(core_jar.clone()),
            mode: Some(req.mode.clone()),
            message: Some("Running".to_string()),
        },
    );

    // Stream stdout
    if let Some(out) = stdout {
        let app_out = app.clone();
        thread::spawn(move || {
            let reader = BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                emit_log(&app_out, "stdout", line);
            }
        });
    }

    // Stream stderr
    if let Some(err) = stderr {
        let app_err = app.clone();
        thread::spawn(move || {
            let reader = BufReader::new(err);
            for line in reader.lines().map_while(Result::ok) {
                let lvl = if line.contains("Exception") || line.contains("ERROR") || line.contains("SEVERE") {
                    "error"
                } else {
                    "stderr"
                };
                emit_log(&app_err, lvl, line);
            }
        });
    }

    // Waiter thread for exit cleanup + Config Guard restore
    let app_wait = app.clone();
    let state_wait = proc_state.clone();
    thread::spawn(move || {
        let exit_msg = match child.wait() {
            Ok(status) => format!("Process exited with {}", status),
            Err(e) => format!("Process wait error: {}", e),
        };
        emit_log(&app_wait, "info", &exit_msg);

        // Clean up companion processes
        let tracked_companions = {
            if let Ok(mut guard) = state_wait.lock() {
                guard.pid = None;
                guard.core_jar = None;
                guard.mode = None;
                std::mem::take(&mut guard.companion_pids)
            } else {
                Vec::new()
            }
        };
        for cpid in tracked_companions {
            kill_pid_tree(cpid);
        }

        // Config Guard post-exit restore
        if let Some(snap) = config_snapshot {
            match restore_extended_keys(&game_dir, &snap) {
                Ok(restored) if restored > 0 => {
                    emit_log(
                        &app_wait,
                        "info",
                        format!(
                            "Config Guard: restored {} extended key(s) in config_sys.json",
                            restored
                        ),
                    );
                }
                Ok(_) => {}
                Err(e) => {
                    emit_log(
                        &app_wait,
                        "warn",
                        format!("Config Guard restore warning: {}", e),
                    );
                }
            }
        }

        // Config Guard post-exit restore (disabled IR accounts in config_player.json)
        if let Some(ir_snap) = disabled_ir_snapshot {
            match restore_disabled_ir_accounts(&game_dir, &ir_snap) {
                Ok(restored) if restored > 0 => {
                    emit_log(
                        &app_wait,
                        "info",
                        format!(
                            "Config Guard: restored {} disabled IR account(s) in config_player.json",
                            restored
                        ),
                    );
                }
                Ok(_) => {}
                Err(e) => {
                    emit_log(
                        &app_wait,
                        "warn",
                        format!("Config Guard IR restore warning: {}", e),
                    );
                }
            }
        }

        // Endless Dream downloadSource post-exit restore (runs after Config Guard)
        if let Some(ds_guard) = download_source_guard {
            match restore_download_source_on_exit(&game_dir, &ds_guard) {
                Ok(DownloadSourceRestoreOutcome::Restored { original }) => {
                    emit_log(
                        &app_wait,
                        "info",
                        format!(
                            "[RajaLauncher] Restored downloadSource=\"{}\" in config_sys.json.",
                            original
                        ),
                    );
                }
                Ok(DownloadSourceRestoreOutcome::KeptUserChoice { current, original }) => {
                    if !current.is_empty() {
                        emit_log(
                            &app_wait,
                            "info",
                            format!(
                                "[RajaLauncher] Kept updated downloadSource=\"{}\" in config_sys.json (skipped automatic restore of \"{}\").",
                                current, original
                            ),
                        );
                    }
                }
                Ok(
                    DownloadSourceRestoreOutcome::AlreadyOriginal { .. }
                    | DownloadSourceRestoreOutcome::SkippedMissingConfig,
                ) => {}
                Err(e) => {
                    emit_log(
                        &app_wait,
                        "warn",
                        format!(
                            "[RajaLauncher] Failed to restore downloadSource=\"{}\": {}",
                            ds_guard.original_source, e
                        ),
                    );
                }
            }
        }

        emit_state(
            &app_wait,
            GameStateEvent {
                running: false,
                pid: None,
                core_jar: None,
                mode: None,
                message: Some(exit_msg),
            },
        );
    });

    Ok(pid)
}

pub fn stop_game(app: &AppHandle, proc_state: &SharedProcessState) -> Result<(), String> {
    let (pid_opt, companions) = {
        let mut guard = proc_state.lock().map_err(|_| "Process state lock poisoned")?;
        (guard.pid, std::mem::take(&mut guard.companion_pids))
    };

    if let Some(pid) = pid_opt {
        emit_log(app, "warn", format!("Terminating game process (PID {})...", pid));
        kill_pid_tree(pid);
    }
    for cpid in companions {
        kill_pid_tree(cpid);
    }
    Ok(())
}

/// Synchronous direct launch used by CLI passthrough (bypasses Tauri/WebView2 GUI completely).
pub fn run_cli_direct_launch(
    instance: &GameInstance,
    mode: &str,
    bms_file: Option<&str>,
    extra_flags: &[String],
) -> Result<i32, String> {
    let game_dir = PathBuf::from(&instance.game_dir);
    if !game_dir.is_dir() {
        return Err(format!("Game directory not found: {}", game_dir.display()));
    }

    let core_jar = instance
        .selected_core_jar
        .clone()
        .filter(|rel| resolve_path(&game_dir, rel).is_file())
        .or_else(|| {
            crate::scanner::scan_game_directory(&game_dir, &[], None)
                .core_jars
                .into_iter()
                .next()
                .map(|j| j.rel_path)
        })
        .ok_or_else(|| format!("No core JAR found in {}", game_dir.display()))?;
    let core_jar_full = resolve_path(&game_dir, &core_jar);

    let target = crate::scanner::inspect_core_launch_target(&core_jar_full, mode);
    let resolved = resolve_compatible_java_exe(
        &game_dir,
        &instance.runtime_mode,
        instance.custom_java_path.as_deref(),
        &target,
    )?;
    if let Some(ref notice) = resolved.fallback_notice {
        eprintln!("[RajaLauncher] {}", notice);
    }
    let rt = resolved.runtime;

    let (mut args, gc_notice) = build_java_args_for_runtime_with_notice(
        instance,
        &game_dir,
        &core_jar,
        mode,
        bms_file,
        Path::new(&rt.java_exe),
        &rt.version,
        crate::runtime::probe_zgc_support,
    )?;
    if let Some(notice) = gc_notice {
        eprintln!("[RajaLauncher] {}", notice);
    }

    let _ = recover_stale_download_source_restore(&game_dir);

    let config_snapshot: Option<Value> = if instance.protect_config {
        let sys_path = game_dir.join("config_sys.json");
        if sys_path.is_file() {
            parse_tolerant_json(&sys_path).ok()
        } else {
            None
        }
    } else {
        None
    };

    let disabled_ir_snapshot: Option<DisabledIrGuardSnapshot> = if instance.protect_config {
        let enabled_ir_names =
            collect_enabled_ir_names(&game_dir, &instance.enabled_ir_paths, &target);
        capture_disabled_ir_snapshot(&game_dir, enabled_ir_names)
            .ok()
            .flatten()
    } else {
        None
    };

    let mut download_source_guard = prepare_download_source_compat(&game_dir, &core_jar_full)
        .ok()
        .flatten();
    if !extra_flags.is_empty() {
        if bms_file.is_some() && args.last().is_some() {
            let last_bms = args.pop().unwrap();
            args.extend(extra_flags.iter().cloned());
            args.push(last_bms);
        } else {
            args.extend(extra_flags.iter().cloned());
        }
    }

    let mut cmd = Command::new(&rt.java_exe);
    configure_natives_path_env(&mut cmd, &game_dir);
    cmd.current_dir(&game_dir).args(&args);
    #[cfg(target_os = "windows")]
    {
        let mut flags = CREATE_NO_WINDOW;
        match instance.process_priority.as_str() {
            "above_normal" => flags |= ABOVE_NORMAL_PRIORITY_CLASS,
            "high" => flags |= HIGH_PRIORITY_CLASS,
            _ => {}
        }
        cmd.creation_flags(flags);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            if let Some(ref ds_guard) = download_source_guard {
                let _ = restore_download_source_on_exit(&game_dir, ds_guard);
            }
            return Err(format!("Failed to start Java process: {}", e));
        }
    };

    if let Some(ref mut ds_guard) = download_source_guard {
        ds_guard.pid = Some(child.id());
        let _ = save_download_source_restore_file(&game_dir, ds_guard);
    }

    let code = match child.wait() {
        Ok(status) => status.code().unwrap_or(1),
        Err(_) => 1,
    };

    if let Some(snap) = config_snapshot {
        let _ = restore_extended_keys(&game_dir, &snap);
    }
    if let Some(ir_snap) = disabled_ir_snapshot {
        let _ = restore_disabled_ir_accounts(&game_dir, &ir_snap);
    }
    if let Some(ds_guard) = download_source_guard {
        let _ = restore_download_source_on_exit(&game_dir, &ds_guard);
    }

    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ModAgentConfig;
    use std::fs;

    fn sample_instance(game_dir: &Path, jvm_extra_args: &str, mods: Vec<ModAgentConfig>) -> GameInstance {
        GameInstance {
            id: "inst-1".to_string(),
            name: "beatoraja".to_string(),
            game_dir: game_dir.to_string_lossy().to_string(),
            selected_core_jar: Some("beatoraja.jar".to_string()),
            runtime_mode: "bundled".to_string(),
            custom_java_path: None,
            jvm_max_mem_mb: 2048,
            jvm_extra_args: jvm_extra_args.to_string(),
            process_priority: "normal".to_string(),
            protect_config: true,
            wasapi_mode: "off".to_string(),
            windows_raw_keyboard: false,
            audio_diagnostics: false,
            gc_preset: "default".to_string(),
            update_channel: "auto".to_string(),
            mods,
            enabled_ir_paths: vec![],
            extra_ir_dirs: vec![],
            presets: vec![],
            active_preset_id: None,
        }
    }

    #[test]
    fn preserves_multiple_add_opens_and_paired_jvm_flags() {
        let tmp = std::env::temp_dir().join(format!("raja-jvm-args-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("mod")).unwrap();
        fs::write(tmp.join("mod").join("agent.jar"), b"dummy").unwrap();

        let mod_cfg = ModAgentConfig {
            id: "auto:mod/agent.jar".to_string(),
            name: "agent".to_string(),
            jar_path: "mod/agent.jar".to_string(),
            enabled: true,
            agent_args: String::new(),
            extra_classpath: vec![],
            extra_jvm_args: vec![
                "--add-opens java.base/java.lang=ALL-UNNAMED".to_string(),
                "--add-opens java.desktop/sun.awt=ALL-UNNAMED".to_string(),
            ],
            pre_launch_cmd: String::new(),
            kill_companion_on_exit: true,
            premain_class: Some("example.Agent".to_string()),
            version: None,
            description: String::new(),
            auto_discovered: true,
            load_kind: "javaagent".to_string(),
            source_feed_id: None,
        };

        let inst = sample_instance(
            &tmp,
            "--add-opens java.base/java.lang=ALL-UNNAMED --add-opens java.base/java.util=ALL-UNNAMED --add-exports java.desktop/sun.java2d=ALL-UNNAMED -Dsun.java2d.opengl=true -Dcustom.a=1 -Dcustom.b=2",
            vec![mod_cfg],
        );

        let args = build_java_args(&inst, &tmp, "beatoraja.jar", "play", None);
        let _ = fs::remove_dir_all(&tmp);

        let add_opens_pairs: Vec<&str> = args
            .windows(2)
            .filter(|w| w[0] == "--add-opens")
            .map(|w| w[1].as_str())
            .collect();
        assert_eq!(
            add_opens_pairs,
            vec![
                "java.base/java.lang=ALL-UNNAMED",
                "java.desktop/sun.awt=ALL-UNNAMED",
                "java.base/java.util=ALL-UNNAMED",
            ],
            "All distinct --add-opens pairs must remain intact while deduplicating identical pairs; args={:?}",
            args
        );

        let add_exports_pairs: Vec<&str> = args
            .windows(2)
            .filter(|w| w[0] == "--add-exports")
            .map(|w| w[1].as_str())
            .collect();
        assert_eq!(add_exports_pairs, vec!["java.desktop/sun.java2d=ALL-UNNAMED"]);

        // User -D override replaces default cleanly without leaving conflicting duplicate
        assert!(args.contains(&"-Dsun.java2d.opengl=true".to_string()));
        assert!(!args.contains(&"-Dsun.java2d.opengl=false".to_string()));
        assert!(args.contains(&"-Dcustom.a=1".to_string()));
        assert!(args.contains(&"-Dcustom.b=2".to_string()));
    }

    fn write_synthetic_jar(path: &Path, entries: &[(&str, &[u8])]) {
        use std::io::Write;
        use zip::write::SimpleFileOptions;
        use zip::ZipWriter;

        let file = File::create(path).unwrap();
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        for (name, bytes) in entries {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    fn push_cp_utf8(cp: &mut Vec<u8>, s: &str) {
        cp.push(1);
        cp.extend_from_slice(&(s.len() as u16).to_be_bytes());
        cp.extend_from_slice(s.as_bytes());
    }

    fn push_cp_class(cp: &mut Vec<u8>, utf8_idx: u16) {
        cp.push(7);
        cp.extend_from_slice(&utf8_idx.to_be_bytes());
    }

    fn push_cp_string(cp: &mut Vec<u8>, utf8_idx: u16) {
        cp.push(8);
        cp.extend_from_slice(&utf8_idx.to_be_bytes());
    }

    fn push_cp_fieldref(cp: &mut Vec<u8>, class_idx: u16, nat_idx: u16) {
        cp.push(9);
        cp.extend_from_slice(&class_idx.to_be_bytes());
        cp.extend_from_slice(&nat_idx.to_be_bytes());
    }

    fn push_cp_nat(cp: &mut Vec<u8>, name_idx: u16, desc_idx: u16) {
        cp.push(12);
        cp.extend_from_slice(&name_idx.to_be_bytes());
        cp.extend_from_slice(&desc_idx.to_be_bytes());
    }

    /// Builds a valid minimal JVM `.class` for `HttpDownloadProcessor` referencing
    /// `<cls>.META:Lbms/tool/mdprocessor/HttpDownloadSourceMeta;` for each class in `source_classes`.
    fn build_minimal_http_processor_class(source_classes: &[&str]) -> Vec<u8> {
        let mut cp_bytes = Vec::new();
        // #1: this class utf8, #2: this class
        push_cp_utf8(&mut cp_bytes, "bms/tool/mdprocessor/HttpDownloadProcessor");
        push_cp_class(&mut cp_bytes, 1);
        // #3: java/lang/Object utf8, #4: super class
        push_cp_utf8(&mut cp_bytes, "java/lang/Object");
        push_cp_class(&mut cp_bytes, 3);
        // #5: "META", #6: META desc, #7: NameAndType(#5, #6)
        push_cp_utf8(&mut cp_bytes, "META");
        push_cp_utf8(&mut cp_bytes, "Lbms/tool/mdprocessor/HttpDownloadSourceMeta;");
        push_cp_nat(&mut cp_bytes, 5, 6);

        let mut next_idx: u16 = 8;
        for cls in source_classes {
            let u = next_idx;
            push_cp_utf8(&mut cp_bytes, cls);
            let c = next_idx + 1;
            push_cp_class(&mut cp_bytes, u);
            push_cp_fieldref(&mut cp_bytes, c, 7);
            next_idx += 3;
        }

        let mut out = Vec::new();
        out.extend_from_slice(&0xCAFEBABEu32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes()); // minor
        out.extend_from_slice(&61u16.to_be_bytes()); // major (Java 17)
        out.extend_from_slice(&next_idx.to_be_bytes()); // cp_count
        out.extend_from_slice(&cp_bytes);
        out.extend_from_slice(&0x0021u16.to_be_bytes()); // access_flags
        out.extend_from_slice(&2u16.to_be_bytes()); // this_class
        out.extend_from_slice(&4u16.to_be_bytes()); // super_class
        out.extend_from_slice(&0u16.to_be_bytes()); // interfaces_count
        out.extend_from_slice(&0u16.to_be_bytes()); // fields_count
        out.extend_from_slice(&0u16.to_be_bytes()); // methods_count
        out.extend_from_slice(&0u16.to_be_bytes()); // attrs_count
        out
    }

    /// Builds a valid minimal JVM `.class` for a `*DownloadSource` whose `<clinit>` runs
    /// `new HttpDownloadSourceMeta; dup; ldc "<meta_name>"; return`.
    fn build_minimal_download_source_class(class_internal: &str, meta_name: &str) -> Vec<u8> {
        let mut cp_bytes = Vec::new();
        // #1: this utf8, #2: this class
        push_cp_utf8(&mut cp_bytes, class_internal);
        push_cp_class(&mut cp_bytes, 1);
        // #3: Object utf8, #4: Object class
        push_cp_utf8(&mut cp_bytes, "java/lang/Object");
        push_cp_class(&mut cp_bytes, 3);
        // #5: HttpDownloadSourceMeta utf8, #6: HttpDownloadSourceMeta class
        push_cp_utf8(&mut cp_bytes, "bms/tool/mdprocessor/HttpDownloadSourceMeta");
        push_cp_class(&mut cp_bytes, 5);
        // #7: meta_name utf8, #8: String(#7)
        push_cp_utf8(&mut cp_bytes, meta_name);
        push_cp_string(&mut cp_bytes, 7);
        // #9: "<clinit>", #10: "()V", #11: "Code"
        push_cp_utf8(&mut cp_bytes, "<clinit>");
        push_cp_utf8(&mut cp_bytes, "()V");
        push_cp_utf8(&mut cp_bytes, "Code");

        // Bytecode: new #6; dup; ldc #8; return
        let code: [u8; 7] = [0xBB, 0x00, 0x06, 0x59, 0x12, 0x08, 0xB1];
        let mut code_attr = Vec::new();
        code_attr.extend_from_slice(&4u16.to_be_bytes()); // max_stack
        code_attr.extend_from_slice(&0u16.to_be_bytes()); // max_locals
        code_attr.extend_from_slice(&(code.len() as u32).to_be_bytes());
        code_attr.extend_from_slice(&code);
        code_attr.extend_from_slice(&0u16.to_be_bytes()); // exception_table_length
        code_attr.extend_from_slice(&0u16.to_be_bytes()); // attributes_count

        let mut out = Vec::new();
        out.extend_from_slice(&0xCAFEBABEu32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&61u16.to_be_bytes());
        out.extend_from_slice(&12u16.to_be_bytes()); // cp_count (1..=11)
        out.extend_from_slice(&cp_bytes);
        out.extend_from_slice(&0x0021u16.to_be_bytes()); // access_flags
        out.extend_from_slice(&2u16.to_be_bytes()); // this_class
        out.extend_from_slice(&4u16.to_be_bytes()); // super_class
        out.extend_from_slice(&0u16.to_be_bytes()); // interfaces_count
        out.extend_from_slice(&0u16.to_be_bytes()); // fields_count
        out.extend_from_slice(&1u16.to_be_bytes()); // methods_count
        // Method: static <clinit>()V
        out.extend_from_slice(&0x0008u16.to_be_bytes()); // ACC_STATIC
        out.extend_from_slice(&9u16.to_be_bytes()); // "<clinit>"
        out.extend_from_slice(&10u16.to_be_bytes()); // "()V"
        out.extend_from_slice(&1u16.to_be_bytes()); // attrs_count
        out.extend_from_slice(&11u16.to_be_bytes()); // "Code"
        out.extend_from_slice(&(code_attr.len() as u32).to_be_bytes());
        out.extend_from_slice(&code_attr);
        out.extend_from_slice(&0u16.to_be_bytes()); // class attrs_count
        out
    }

    #[test]
    fn compat_040_ginger_switches_to_konmai_and_restores_on_exit() {
        let tmp = std::env::temp_dir().join(format!("raja-ds-040-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let jar_path = tmp.join("core-a.jar");
        write_synthetic_jar(
            &jar_path,
            &[
                ("bms/tool/mdprocessor/HttpDownloadProcessor.class", b"stub"),
                ("bms/tool/mdprocessor/WriggleDownloadSource.class", b"stub"),
                ("bms/tool/mdprocessor/KonmaiDownloadSource.class", b"stub"),
            ],
        );

        let sys_path = tmp.join("config_sys.json");
        fs::write(
            &sys_path,
            r#"{
                "windowWidth": 1920,
                "enableHttp": true,
                "downloadSource": "ginger",
                "defaultDownloadURL": "https://example.invalid/download/%s",
                "obsScenes": { "play": "Scene1", },
            }"#,
        )
        .unwrap();

        let guard = prepare_download_source_compat(&tmp, &jar_path)
            .unwrap()
            .expect("Expected incompatibility guard for ginger on 0.4.0 JAR");
        assert_eq!(guard.original_source, "ginger");
        assert_eq!(guard.temp_fallback, "konmai");
        assert!(tmp.join(DOWNLOAD_SOURCE_RESTORE_FILE).is_file());

        let patched = parse_tolerant_json(&sys_path).unwrap();
        assert_eq!(patched["downloadSource"], "konmai");
        assert_eq!(patched["windowWidth"], 1920);
        assert_eq!(patched["defaultDownloadURL"], "https://example.invalid/download/%s");
        assert_eq!(patched["obsScenes"]["play"], "Scene1");

        let outcome = restore_download_source_on_exit(&tmp, &guard).unwrap();
        assert_eq!(
            outcome,
            DownloadSourceRestoreOutcome::Restored {
                original: "ginger".to_string()
            }
        );
        let restored = parse_tolerant_json(&sys_path).unwrap();
        assert_eq!(restored["downloadSource"], "ginger");
        assert_eq!(restored["windowWidth"], 1920);
        assert!(!tmp.join(DOWNLOAD_SOURCE_RESTORE_FILE).exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn compat_050_wriggle_switches_to_konmai_and_restores_on_exit() {
        let tmp = std::env::temp_dir().join(format!("raja-ds-050-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let jar_path = tmp.join("core-b.jar");
        write_synthetic_jar(
            &jar_path,
            &[
                ("bms/tool/mdprocessor/HttpDownloadProcessor.class", b"stub"),
                ("bms/tool/mdprocessor/GingerDownloadSource.class", b"stub"),
                ("bms/tool/mdprocessor/CustomDownloadSource.class", b"stub"),
                ("bms/tool/mdprocessor/KonmaiDownloadSource.class", b"stub"),
            ],
        );

        let sys_path = tmp.join("config_sys.json");
        fs::write(
            &sys_path,
            r#"{"enableHttp": true, "downloadSource": "wriggle"}"#,
        )
        .unwrap();

        let guard = prepare_download_source_compat(&tmp, &jar_path)
            .unwrap()
            .expect("Expected incompatibility guard for wriggle on 0.5.0 JAR");
        assert_eq!(guard.original_source, "wriggle");
        assert_eq!(guard.temp_fallback, "konmai");

        let patched = parse_tolerant_json(&sys_path).unwrap();
        assert_eq!(patched["downloadSource"], "konmai");

        let outcome = restore_download_source_on_exit(&tmp, &guard).unwrap();
        assert_eq!(
            outcome,
            DownloadSourceRestoreOutcome::Restored {
                original: "wriggle".to_string()
            }
        );
        let restored = parse_tolerant_json(&sys_path).unwrap();
        assert_eq!(restored["downloadSource"], "wriggle");
        assert!(!tmp.join(DOWNLOAD_SOURCE_RESTORE_FILE).exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn compat_respects_user_in_game_change_on_exit() {
        let tmp = std::env::temp_dir().join(format!("raja-ds-user-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let jar_path = tmp.join("core-040.jar");
        write_synthetic_jar(
            &jar_path,
            &[
                ("bms/tool/mdprocessor/HttpDownloadProcessor.class", b"stub"),
                ("bms/tool/mdprocessor/WriggleDownloadSource.class", b"stub"),
                ("bms/tool/mdprocessor/KonmaiDownloadSource.class", b"stub"),
            ],
        );

        let sys_path = tmp.join("config_sys.json");
        fs::write(
            &sys_path,
            r#"{"enableHttp": true, "downloadSource": "ginger"}"#,
        )
        .unwrap();

        let guard = prepare_download_source_compat(&tmp, &jar_path)
            .unwrap()
            .unwrap();
        assert_eq!(guard.temp_fallback, "konmai");

        // User explicitly switches to "wriggle" while the game is running
        fs::write(
            &sys_path,
            r#"{"enableHttp": true, "downloadSource": "wriggle"}"#,
        )
        .unwrap();

        let outcome = restore_download_source_on_exit(&tmp, &guard).unwrap();
        assert_eq!(
            outcome,
            DownloadSourceRestoreOutcome::KeptUserChoice {
                current: "wriggle".to_string(),
                original: "ginger".to_string(),
            }
        );
        let after = parse_tolerant_json(&sys_path).unwrap();
        assert_eq!(after["downloadSource"], "wriggle");
        assert!(!tmp.join(DOWNLOAD_SOURCE_RESTORE_FILE).exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn compat_stock_jar_and_disabled_http_are_noops() {
        let tmp = std::env::temp_dir().join(format!("raja-ds-noop-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let stock_jar = tmp.join("beatoraja.jar");
        write_synthetic_jar(
            &stock_jar,
            &[("bms/player/beatoraja/MainLoader.class", b"stub")],
        );

        let ed_jar = tmp.join("ed-040.jar");
        write_synthetic_jar(
            &ed_jar,
            &[
                ("bms/tool/mdprocessor/HttpDownloadProcessor.class", b"stub"),
                ("bms/tool/mdprocessor/WriggleDownloadSource.class", b"stub"),
                ("bms/tool/mdprocessor/KonmaiDownloadSource.class", b"stub"),
            ],
        );

        // 1. Stock JAR without HttpDownloadProcessor -> no-op
        let sys_path = tmp.join("config_sys.json");
        let original_enabled = r#"{"enableHttp": true, "downloadSource": "ginger"}"#;
        fs::write(&sys_path, original_enabled).unwrap();
        assert_eq!(prepare_download_source_compat(&tmp, &stock_jar).unwrap(), None);
        assert_eq!(fs::read_to_string(&sys_path).unwrap(), original_enabled);

        // 2. enableHttp: false -> no-op
        let original_disabled = r#"{"enableHttp": false, "downloadSource": "ginger"}"#;
        fs::write(&sys_path, original_disabled).unwrap();
        assert_eq!(prepare_download_source_compat(&tmp, &ed_jar).unwrap(), None);
        assert_eq!(fs::read_to_string(&sys_path).unwrap(), original_disabled);

        // 3. Empty downloadSource -> no-op
        let original_empty = r#"{"enableHttp": true, "downloadSource": ""}"#;
        fs::write(&sys_path, original_empty).unwrap();
        assert_eq!(prepare_download_source_compat(&tmp, &ed_jar).unwrap(), None);
        assert_eq!(fs::read_to_string(&sys_path).unwrap(), original_empty);

        // 4. Already supported source -> no-op
        let original_ok = r#"{"enableHttp": true, "downloadSource": "wriggle"}"#;
        fs::write(&sys_path, original_ok).unwrap();
        assert_eq!(prepare_download_source_compat(&tmp, &ed_jar).unwrap(), None);
        assert_eq!(fs::read_to_string(&sys_path).unwrap(), original_ok);
        assert!(!tmp.join(DOWNLOAD_SOURCE_RESTORE_FILE).exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn compat_fallback_priority_and_custom_exact_casing() {
        assert_eq!(
            choose_fallback_download_source(&[
                "Custom".to_string(),
                "ginger".to_string(),
                "konmai".to_string(),
            ]),
            Some("konmai".to_string())
        );
        assert_eq!(
            choose_fallback_download_source(&["Custom".to_string(), "ginger".to_string()]),
            Some("ginger".to_string())
        );
        assert_eq!(
            choose_fallback_download_source(&["Custom".to_string(), "wriggle".to_string()]),
            Some("wriggle".to_string())
        );
        assert_eq!(
            choose_fallback_download_source(&["Custom".to_string()]),
            Some("Custom".to_string())
        );

        let tmp = std::env::temp_dir().join(format!("raja-ds-custom-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let jar_path = tmp.join("custom-only.jar");
        write_synthetic_jar(
            &jar_path,
            &[
                ("bms/tool/mdprocessor/HttpDownloadProcessor.class", b"stub"),
                ("bms/tool/mdprocessor/CustomDownloadSource.class", b"stub"),
            ],
        );
        let sys_path = tmp.join("config_sys.json");
        fs::write(
            &sys_path,
            r#"{"enableHttp": true, "downloadSource": "ginger"}"#,
        )
        .unwrap();

        let guard = prepare_download_source_compat(&tmp, &jar_path)
            .unwrap()
            .unwrap();
        assert_eq!(guard.temp_fallback, "Custom");
        assert_eq!(parse_tolerant_json(&sys_path).unwrap()["downloadSource"], "Custom");

        let _ = restore_download_source_on_exit(&tmp, &guard).unwrap();
        assert_eq!(parse_tolerant_json(&sys_path).unwrap()["downloadSource"], "ginger");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn compat_interoperates_with_config_guard_and_crash_recovery() {
        let tmp = std::env::temp_dir().join(format!("raja-ds-guard-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let jar_path = tmp.join("ed-040.jar");
        write_synthetic_jar(
            &jar_path,
            &[
                ("bms/tool/mdprocessor/HttpDownloadProcessor.class", b"stub"),
                ("bms/tool/mdprocessor/WriggleDownloadSource.class", b"stub"),
                ("bms/tool/mdprocessor/KonmaiDownloadSource.class", b"stub"),
            ],
        );
        let sys_path = tmp.join("config_sys.json");
        fs::write(
            &sys_path,
            r#"{"enableHttp": true, "downloadSource": "ginger", "obsScenes": {"play": "Main"}}"#,
        )
        .unwrap();

        // Capture Config Guard snapshot BEFORE temporary patch (matches launch_game order)
        let config_snapshot = parse_tolerant_json(&sys_path).unwrap();
        let mut guard = prepare_download_source_compat(&tmp, &jar_path)
            .unwrap()
            .unwrap();
        assert_eq!(parse_tolerant_json(&sys_path).unwrap()["downloadSource"], "konmai");

        // Simulate older JAR stripping `obsScenes` while writing back `downloadSource: "konmai"`
        fs::write(
            &sys_path,
            r#"{"enableHttp": true, "downloadSource": "konmai"}"#,
        )
        .unwrap();

        // Post-exit step 1: Config Guard restores stripped keys without overwriting downloadSource
        let restored_keys = restore_extended_keys(&tmp, &config_snapshot).unwrap();
        assert_eq!(restored_keys, 1);
        let mid = parse_tolerant_json(&sys_path).unwrap();
        assert_eq!(mid["obsScenes"]["play"], "Main");
        assert_eq!(mid["downloadSource"], "konmai");

        // Post-exit step 2: crash recovery path (simulating launcher restart with dead PID)
        guard.pid = Some(999_999_999);
        save_download_source_restore_file(&tmp, &guard).unwrap();
        let recovered = recover_stale_download_source_restore(&tmp).unwrap();
        assert_eq!(
            recovered,
            Some(DownloadSourceRestoreOutcome::Restored {
                original: "ginger".to_string()
            })
        );
        let final_cfg = parse_tolerant_json(&sys_path).unwrap();
        assert_eq!(final_cfg["downloadSource"], "ginger");
        assert_eq!(final_cfg["obsScenes"]["play"], "Main");
        assert!(!tmp.join(DOWNLOAD_SOURCE_RESTORE_FILE).exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn compat_extracts_dynamic_source_name_from_jvm_bytecode() {
        let tmp = std::env::temp_dir().join(format!("raja-ds-bc-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let jar_path = tmp.join("future-ed.jar");

        let proc_class =
            build_minimal_http_processor_class(&["bms/tool/mdprocessor/NovaDownloadSource"]);
        let src_class = build_minimal_download_source_class(
            "bms/tool/mdprocessor/NovaDownloadSource",
            "nova-mirror",
        );

        write_synthetic_jar(
            &jar_path,
            &[
                ("bms/tool/mdprocessor/HttpDownloadProcessor.class", &proc_class),
                ("bms/tool/mdprocessor/NovaDownloadSource.class", &src_class),
            ],
        );

        let detected = detect_jar_download_sources(&jar_path).unwrap();
        assert_eq!(detected, Some(vec!["nova-mirror".to_string()]));

        let sys_path = tmp.join("config_sys.json");
        fs::write(
            &sys_path,
            r#"{"enableHttp": true, "downloadSource": "ginger"}"#,
        )
        .unwrap();

        let guard = prepare_download_source_compat(&tmp, &jar_path)
            .unwrap()
            .unwrap();
        assert_eq!(guard.temp_fallback, "nova-mirror");
        assert_eq!(
            parse_tolerant_json(&sys_path).unwrap()["downloadSource"],
            "nova-mirror"
        );

        let outcome = restore_download_source_on_exit(&tmp, &guard).unwrap();
        assert_eq!(
            outcome,
            DownloadSourceRestoreOutcome::Restored {
                original: "ginger".to_string()
            }
        );
        assert_eq!(
            parse_tolerant_json(&sys_path).unwrap()["downloadSource"],
            "ginger"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn desktop_launcher_and_lib_layout_build_direct_game_args_and_preserve_mods() {
        let tmp = std::env::temp_dir().join(format!("raja-perf-layout-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();
        fs::create_dir_all(tmp.join("mod")).unwrap();
        fs::create_dir_all(tmp.join("ir")).unwrap();

        // Synthetic beatoraja-0.9.0 JAR with DesktopLauncher.class + lib sibling dep + IR JAR + JavaAgent mod
        let perf_jar = tmp.join("lib").join("beatoraja-0.9.0.jar");
        write_synthetic_jar(
            &perf_jar,
            &[
                ("bms/player/beatoraja/MainLoader.class", b"stub"),
                ("bms/player/beatoraja/DesktopLauncher.class", b"stub"),
            ],
        );
        let dep_jar = tmp.join("lib").join("gdx-backend.jar");
        write_synthetic_jar(&dep_jar, &[("dummy/Dep.class", b"stub")]);
        let ir_jar = tmp.join("ir").join("test-ir.jar");
        write_synthetic_jar(&ir_jar, &[("dummy/TestIR.class", b"stub")]);
        let mod_jar = tmp.join("mod").join("songrequest.jar");
        write_synthetic_jar(
            &mod_jar,
            &[(
                "META-INF/MANIFEST.MF",
                b"Manifest-Version: 1.0\r\nPremain-Class: dev.req.Agent\r\n\r\n",
            )],
        );

        // scanner finds lib/beatoraja-0.9.0.jar as CoreJarInfo and does NOT treat lib/*.jar as mods
        let scan = crate::scanner::scan_game_directory(&tmp, &[], None);
        assert_eq!(scan.core_jars.len(), 1);
        assert_eq!(scan.core_jars[0].rel_path, "lib/beatoraja-0.9.0.jar");
        assert!(scan.core_jars[0].has_desktop_launcher);
        assert!(scan.core_jars[0].uses_lib_dir);
        assert_eq!(scan.discovered_mods.len(), 1);
        assert_eq!(scan.discovered_mods[0].jar_path, "mod/songrequest.jar");

        let mod_cfg = ModAgentConfig {
            id: "auto:mod/songrequest.jar".to_string(),
            name: "songrequest".to_string(),
            jar_path: "mod/songrequest.jar".to_string(),
            enabled: true,
            agent_args: String::new(),
            extra_classpath: vec![],
            extra_jvm_args: vec![],
            pre_launch_cmd: String::new(),
            kill_companion_on_exit: true,
            premain_class: Some("dev.req.Agent".to_string()),
            version: None,
            description: String::new(),
            auto_discovered: true,
            load_kind: "javaagent".to_string(),
            source_feed_id: None,
        };
        let mut inst = sample_instance(&tmp, "-XX:+UseG1GC", vec![mod_cfg]);
        inst.selected_core_jar = Some("lib/beatoraja-0.9.0.jar".to_string());
        inst.enabled_ir_paths = vec!["ir/test-ir.jar".to_string()];

        let play_args = build_java_args(&inst, &tmp, "lib/beatoraja-0.9.0.jar", "play", None);
        assert!(play_args.iter().any(|a| a.starts_with("-javaagent:")));
        assert!(play_args.contains(&"-Dfile.encoding=UTF-8".to_string()));
        assert!(play_args.contains(&"-Dstdout.encoding=UTF-8".to_string()));
        assert!(play_args.contains(&"-Dstderr.encoding=UTF-8".to_string()));
        assert!(!play_args.contains(&"--enable-native-access=ALL-UNNAMED".to_string()));
        assert!(play_args.contains(&"-Dbeatoraja.gameProcess=true".to_string()));
        let ir_prop = play_args
            .iter()
            .find(|a| a.starts_with("-Dbeatoraja.ir.classpath="))
            .expect("DesktopLauncher must receive enabled_ir_paths via -Dbeatoraja.ir.classpath");
        assert!(ir_prop.contains("test-ir.jar"));
        let cp_idx = play_args.iter().position(|a| a == "-cp").unwrap();
        let cp_val = &play_args[cp_idx + 1];
        assert!(cp_val.contains("beatoraja-0.9.0.jar"));
        assert!(cp_val.contains("gdx-backend.jar"));
        assert!(
            !cp_val.contains("test-ir.jar"),
            "DesktopLauncher -cp must NOT include IR plugin JARs; cp={}",
            cp_val
        );
        let main_idx = cp_idx + 2;
        assert_eq!(play_args[main_idx], "bms.player.beatoraja.DesktopLauncher");
        assert_eq!(play_args[main_idx + 1], "--game");
        assert_eq!(play_args[main_idx + 2], "-s");

        // replay2..4 without chart emits -r2 without -s
        let r2_args = build_java_args(&inst, &tmp, "lib/beatoraja-0.9.0.jar", "replay2", None);
        assert_eq!(r2_args[main_idx + 1], "--game");
        assert_eq!(r2_args[main_idx + 2], "-r2");
        assert!(!r2_args.contains(&"-s".to_string()));

        // Config mode uses DesktopLauncher without --game or -Dbeatoraja.gameProcess=true
        let cfg_args = build_java_args(&inst, &tmp, "lib/beatoraja-0.9.0.jar", "config", None);
        assert!(!cfg_args.contains(&"-Dbeatoraja.gameProcess=true".to_string()));
        assert!(!cfg_args.contains(&"--game".to_string()));
        assert!(cfg_args.contains(&"bms.player.beatoraja.DesktopLauncher".to_string()));

        // Legacy JAR without DesktopLauncher preserves MainLoader + puts IR JAR in -cp without --game
        let legacy_jar = tmp.join("beatoraja-legacy.jar");
        write_synthetic_jar(
            &legacy_jar,
            &[("bms/player/beatoraja/MainLoader.class", b"stub")],
        );
        let legacy_args = build_java_args(&inst, &tmp, "beatoraja-legacy.jar", "play", None);
        assert!(!legacy_args.contains(&"-Dbeatoraja.gameProcess=true".to_string()));
        assert!(!legacy_args.iter().any(|a| a.starts_with("-Dbeatoraja.ir.classpath=")));
        assert!(!legacy_args.contains(&"--game".to_string()));
        assert!(legacy_args.contains(&"bms.player.beatoraja.MainLoader".to_string()));
        let leg_cp_idx = legacy_args.iter().position(|a| a == "-cp").unwrap();
        assert!(legacy_args[leg_cp_idx + 1].contains("test-ir.jar"));
        assert!(legacy_args.contains(&"-s".to_string()));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn real_jvm_cli_direct_launch_preserves_agent_ir_prop_and_natives_path() {
        let candidate_homes = [
            std::env::var("BEATORAJA_JAVA17_HOME").ok(),
            Some(r"C:\Tools\liberica-jdk-17-full".to_string()),
            std::env::var("JAVA_HOME").ok(),
        ];
        let jdk_home = candidate_homes.into_iter().flatten().find(|h| {
            let p = Path::new(h);
            p.join("bin").join("javac.exe").is_file()
                && p.join("bin").join("jar.exe").is_file()
                && p.join("bin").join("java.exe").is_file()
        });
        let Some(jdk_home) = jdk_home else {
            println!("Skipping real_jvm_cli_direct_launch test: no JDK with javac/jar/java found.");
            return;
        };

        let jdk_path = PathBuf::from(&jdk_home);
        let javac_exe = jdk_path.join("bin").join("javac.exe");
        let jar_exe = jdk_path.join("bin").join("jar.exe");
        let java_exe = jdk_path.join("bin").join("java.exe");

        let tmp = std::env::temp_dir().join(format!("raja-real-jvm-{}", uuid::Uuid::new_v4()));
        let src_dir = tmp.join("src");
        let cls_dir = tmp.join("cls");
        fs::create_dir_all(src_dir.join("bms/player/beatoraja")).unwrap();
        fs::create_dir_all(&cls_dir).unwrap();
        fs::create_dir_all(tmp.join("lib")).unwrap();
        fs::create_dir_all(tmp.join("mod")).unwrap();
        fs::create_dir_all(tmp.join("ir")).unwrap();
        fs::create_dir_all(tmp.join("natives")).unwrap();

        let agent_src = src_dir.join("TestAgent.java");
        fs::write(
            &agent_src,
            r#"import java.io.*;
import java.lang.instrument.Instrumentation;
public class TestAgent {
    public static void premain(String args, Instrumentation inst) throws Exception {
        String out = System.getProperty("raja.test.out");
        try (PrintWriter pw = new PrintWriter(new FileWriter(out, true))) {
            pw.println("AGENT_PID=" + ProcessHandle.current().pid());
        }
    }
}
"#,
        )
        .unwrap();

        let dl_src = src_dir.join("bms/player/beatoraja/DesktopLauncher.java");
        fs::write(
            &dl_src,
            r#"package bms.player.beatoraja;
import java.io.*;
public class DesktopLauncher {
    public static void main(String[] args) throws Exception {
        String out = System.getProperty("raja.test.out");
        String pathEnv = System.getenv("PATH");
        String pathHead = pathEnv == null ? "" : pathEnv.split(java.util.regex.Pattern.quote(File.pathSeparator))[0];
        try (PrintWriter pw = new PrintWriter(new FileWriter(out, true))) {
            pw.println("MAIN_PID=" + ProcessHandle.current().pid());
            pw.println("GAME_PROCESS=" + System.getProperty("beatoraja.gameProcess", ""));
            pw.println("ENCODING=" + System.getProperty("file.encoding", ""));
            pw.println("IR_CP=" + System.getProperty("beatoraja.ir.classpath", ""));
            pw.println("CP=" + System.getProperty("java.class.path", ""));
            pw.println("PATH_HEAD=" + pathHead);
            pw.println("ARGS=" + String.join(" ", args));
        }
    }
}
"#,
        )
        .unwrap();

        let ml_src = src_dir.join("bms/player/beatoraja/MainLoader.java");
        fs::write(
            &ml_src,
            "package bms.player.beatoraja;\npublic class MainLoader {}\n",
        )
        .unwrap();

        let status = Command::new(&javac_exe)
            .args([
                "-d",
                cls_dir.to_str().unwrap(),
                agent_src.to_str().unwrap(),
                dl_src.to_str().unwrap(),
                ml_src.to_str().unwrap(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "javac compilation failed");

        let agent_mf = tmp.join("agent.mf");
        fs::write(&agent_mf, "Manifest-Version: 1.0\r\nPremain-Class: TestAgent\r\n\r\n").unwrap();
        let status = Command::new(&jar_exe)
            .args([
                "cmf",
                agent_mf.to_str().unwrap(),
                tmp.join("mod/test-agent.jar").to_str().unwrap(),
                "-C",
                cls_dir.to_str().unwrap(),
                "TestAgent.class",
            ])
            .status()
            .unwrap();
        assert!(status.success(), "agent jar creation failed");

        let status = Command::new(&jar_exe)
            .args([
                "cf",
                tmp.join("lib/beatoraja-0.9.0.jar").to_str().unwrap(),
                "-C",
                cls_dir.to_str().unwrap(),
                "bms",
            ])
            .status()
            .unwrap();
        assert!(status.success(), "core jar creation failed");

        write_synthetic_jar(&tmp.join("lib/dep-a.jar"), &[("dummy/DepA.class", b"stub")]);
        write_synthetic_jar(&tmp.join("ir/test-ir.jar"), &[("dummy/IR.class", b"stub")]);

        let out_file = tmp.join("jvm-probe.txt");
        let mut inst = sample_instance(
            &tmp,
            &format!("-XX:+UseG1GC -Draja.test.out={}", out_file.to_string_lossy()),
            vec![ModAgentConfig {
                id: "auto:mod/test-agent.jar".to_string(),
                name: "test-agent".to_string(),
                jar_path: "mod/test-agent.jar".to_string(),
                enabled: true,
                agent_args: String::new(),
                extra_classpath: vec![],
                extra_jvm_args: vec![],
                pre_launch_cmd: String::new(),
                kill_companion_on_exit: true,
                premain_class: Some("TestAgent".to_string()),
                version: None,
                description: String::new(),
                auto_discovered: true,
                load_kind: "javaagent".to_string(),
                source_feed_id: None,
            }],
        );
        inst.selected_core_jar = Some("lib/beatoraja-0.9.0.jar".to_string());
        inst.runtime_mode = "custom".to_string();
        inst.custom_java_path = Some(java_exe.to_string_lossy().to_string());
        inst.enabled_ir_paths = vec!["ir/test-ir.jar".to_string()];

        let exit_code = run_cli_direct_launch(&inst, "play", None, &[]).unwrap();
        assert_eq!(exit_code, 0);
        let report = fs::read_to_string(&out_file).unwrap();
        let agent_pid = report
            .lines()
            .find_map(|l| l.strip_prefix("AGENT_PID="))
            .expect("missing AGENT_PID");
        let main_pid = report
            .lines()
            .find_map(|l| l.strip_prefix("MAIN_PID="))
            .expect("missing MAIN_PID");
        assert_eq!(agent_pid, main_pid, "agent and main must share single JVM PID: {}", report);
        assert!(report.contains("GAME_PROCESS=true\n") || report.contains("GAME_PROCESS=true\r\n"));
        assert!(report.contains("ENCODING=UTF-8"));
        let ir_cp = report.lines().find_map(|l| l.strip_prefix("IR_CP=")).unwrap();
        assert!(ir_cp.contains("test-ir.jar"), "IR_CP={}", ir_cp);
        let cp = report.lines().find_map(|l| l.strip_prefix("CP=")).unwrap();
        assert!(cp.contains("beatoraja-0.9.0.jar") && cp.contains("dep-a.jar"));
        assert!(!cp.contains("test-ir.jar"), "CP must not include test-ir.jar: {}", cp);
        let path_head = report.lines().find_map(|l| l.strip_prefix("PATH_HEAD=")).unwrap();
        assert!(
            path_head.eq_ignore_ascii_case(&tmp.join("natives").to_string_lossy()),
            "PATH_HEAD={} expected natives dir",
            path_head
        );
        assert!(report.lines().any(|l| l == "ARGS=--game -s"), "report={}", report);

        // Verify -r2 replay2 mode on real JVM does not inject -s
        fs::remove_file(&out_file).unwrap();
        let exit_r2 = run_cli_direct_launch(&inst, "replay2", None, &[]).unwrap();
        assert_eq!(exit_r2, 0);
        let report_r2 = fs::read_to_string(&out_file).unwrap();
        assert!(report_r2.lines().any(|l| l == "ARGS=--game -r2"), "report_r2={}", report_r2);

        let _ = fs::remove_dir_all(&tmp);
    }

    fn build_minimal_utf8_class(this_cls: &str, extra_utf8s: &[&str]) -> Vec<u8> {
        let mut cp_bytes = Vec::new();
        push_cp_utf8(&mut cp_bytes, this_cls);
        push_cp_class(&mut cp_bytes, 1);
        push_cp_utf8(&mut cp_bytes, "java/lang/Object");
        push_cp_class(&mut cp_bytes, 3);
        let mut cp_count = 5u16;
        for s in extra_utf8s {
            push_cp_utf8(&mut cp_bytes, s);
            cp_count += 1;
        }
        let mut out = Vec::new();
        out.extend_from_slice(&0xCAFEBABEu32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&61u16.to_be_bytes());
        out.extend_from_slice(&cp_count.to_be_bytes());
        out.extend_from_slice(&cp_bytes);
        out.extend_from_slice(&0x0021u16.to_be_bytes());
        out.extend_from_slice(&2u16.to_be_bytes());
        out.extend_from_slice(&4u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out
    }

    fn write_perf_capable_core_jar(path: &Path) {
        let main_loader = build_minimal_utf8_class("bms/player/beatoraja/MainLoader", &[]);
        let wasapi_cfg = build_minimal_utf8_class(
            "bms/player/beatoraja/audio/WasapiConfig",
            &["beatoraja.wasapiMode"],
        );
        let raw_kb = build_minimal_utf8_class(
            "bms/player/beatoraja/input/keyboard/WindowsRawKeyboard",
            &["beatoraja.windowsRawKeyboard"],
        );
        let audio_diag = build_minimal_utf8_class(
            "bms/player/beatoraja/audio/AudioDiagnostics",
            &["beatoraja.audioDiagnostics"],
        );
        write_synthetic_jar(
            path,
            &[
                ("bms/player/beatoraja/MainLoader.class", &main_loader),
                ("bms/player/beatoraja/audio/WasapiConfig.class", &wasapi_cfg),
                (
                    "bms/player/beatoraja/input/keyboard/WindowsRawKeyboard.class",
                    &raw_kb,
                ),
                (
                    "bms/player/beatoraja/audio/AudioDiagnostics.class",
                    &audio_diag,
                ),
            ],
        );
    }

    #[test]
    fn perf_jvm_flags_inject_for_enabled_modes_and_toggles() {
        let tmp = std::env::temp_dir().join(format!("raja-perf-flags-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        write_perf_capable_core_jar(&tmp.join("beatoraja.jar"));

        let mut inst = sample_instance(&tmp, "-XX:+UseG1GC", vec![]);
        inst.wasapi_mode = "shared-lowlatency".to_string();
        inst.windows_raw_keyboard = true;
        inst.audio_diagnostics = true;

        let play_args = build_java_args(&inst, &tmp, "beatoraja.jar", "play", None);
        assert!(play_args.contains(&"-Dbeatoraja.wasapiMode=shared-lowlatency".to_string()));
        assert!(play_args.contains(&"-Dbeatoraja.windowsRawKeyboard=true".to_string()));
        assert!(play_args.contains(&"-Dbeatoraja.audioDiagnostics=true".to_string()));

        // Exclusive mode on CLI autoplay (-a) mode
        inst.wasapi_mode = "exclusive".to_string();
        inst.windows_raw_keyboard = false;
        inst.audio_diagnostics = false;
        let autoplay_args = build_java_args(&inst, &tmp, "beatoraja.jar", "autoplay", Some("chart.bms"));
        assert!(autoplay_args.contains(&"-Dbeatoraja.wasapiMode=exclusive".to_string()));
        assert!(!autoplay_args.iter().any(|a| a.starts_with("-Dbeatoraja.windowsRawKeyboard")));
        assert!(!autoplay_args.iter().any(|a| a.starts_with("-Dbeatoraja.audioDiagnostics")));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn perf_jvm_flags_omit_when_off_unknown_or_config_mode() {
        let tmp = std::env::temp_dir().join(format!("raja-perf-omit-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        write_perf_capable_core_jar(&tmp.join("beatoraja.jar"));

        // Off / false omits all three flags
        let mut inst = sample_instance(&tmp, "", vec![]);
        let off_args = build_java_args(&inst, &tmp, "beatoraja.jar", "play", None);
        assert!(!off_args.iter().any(|a| a.starts_with("-Dbeatoraja.wasapiMode")));
        assert!(!off_args.iter().any(|a| a.starts_with("-Dbeatoraja.windowsRawKeyboard")));
        assert!(!off_args.iter().any(|a| a.starts_with("-Dbeatoraja.audioDiagnostics")));

        // Unknown wasapi_mode also omits -Dbeatoraja.wasapiMode
        inst.wasapi_mode = "bogus-mode".to_string();
        let bogus_args = build_java_args(&inst, &tmp, "beatoraja.jar", "play", None);
        assert!(!bogus_args.iter().any(|a| a.starts_with("-Dbeatoraja.wasapiMode")));

        // Config mode omits all three even when enabled
        inst.wasapi_mode = "exclusive".to_string();
        inst.windows_raw_keyboard = true;
        inst.audio_diagnostics = true;
        let cfg_args = build_java_args(&inst, &tmp, "beatoraja.jar", "config", None);
        assert!(!cfg_args.iter().any(|a| a.starts_with("-Dbeatoraja.wasapiMode")));
        assert!(!cfg_args.iter().any(|a| a.starts_with("-Dbeatoraja.windowsRawKeyboard")));
        assert!(!cfg_args.iter().any(|a| a.starts_with("-Dbeatoraja.audioDiagnostics")));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn perf_jvm_flags_respect_explicit_user_and_mod_overrides_without_duplicates() {
        let tmp = std::env::temp_dir().join(format!("raja-perf-ovr-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("mod")).unwrap();
        fs::write(tmp.join("mod").join("agent.jar"), b"dummy").unwrap();
        write_perf_capable_core_jar(&tmp.join("beatoraja.jar"));

        let mod_cfg = ModAgentConfig {
            id: "auto:mod/agent.jar".to_string(),
            name: "agent".to_string(),
            jar_path: "mod/agent.jar".to_string(),
            enabled: true,
            agent_args: String::new(),
            extra_classpath: vec![],
            extra_jvm_args: vec![
                "-Dbeatoraja.windowsRawKeyboard=false".to_string(),
                "-Dbeatoraja.audioDiagnostics=false".to_string(),
            ],
            pre_launch_cmd: String::new(),
            kill_companion_on_exit: true,
            premain_class: Some("example.Agent".to_string()),
            version: None,
            description: String::new(),
            auto_discovered: true,
            load_kind: "javaagent".to_string(),
            source_feed_id: None,
        };

        let mut inst = sample_instance(
            &tmp,
            "-XX:+UseG1GC -Dbeatoraja.wasapiMode=shared-lowlatency",
            vec![mod_cfg],
        );
        inst.wasapi_mode = "exclusive".to_string();
        inst.windows_raw_keyboard = true;
        inst.audio_diagnostics = true;

        let args = build_java_args(&inst, &tmp, "beatoraja.jar", "play", None);

        let wasapi_flags: Vec<&String> = args
            .iter()
            .filter(|a| a.starts_with("-Dbeatoraja.wasapiMode="))
            .collect();
        assert_eq!(wasapi_flags, vec!["-Dbeatoraja.wasapiMode=shared-lowlatency"]);

        let raw_kb_flags: Vec<&String> = args
            .iter()
            .filter(|a| a.starts_with("-Dbeatoraja.windowsRawKeyboard="))
            .collect();
        assert_eq!(raw_kb_flags, vec!["-Dbeatoraja.windowsRawKeyboard=false"]);

        let diag_flags: Vec<&String> = args
            .iter()
            .filter(|a| a.starts_with("-Dbeatoraja.audioDiagnostics="))
            .collect();
        assert_eq!(diag_flags, vec!["-Dbeatoraja.audioDiagnostics=false"]);

        // Also ensure jvm_extra_args setting -Dbeatoraja.wasapiMode=off is preserved without duplication
        inst.jvm_extra_args = "-Dbeatoraja.wasapiMode=off".to_string();
        let args_off_ovr = build_java_args(&inst, &tmp, "beatoraja.jar", "play", None);
        let wasapi_off_flags: Vec<&String> = args_off_ovr
            .iter()
            .filter(|a| a.starts_with("-Dbeatoraja.wasapiMode="))
            .collect();
        assert_eq!(wasapi_off_flags, vec!["-Dbeatoraja.wasapiMode=off"]);

        // Bare -D<key> (without '=') in jvm_extra_args also suppresses duplicate injection
        inst.mods.clear();
        inst.jvm_extra_args = "-Dbeatoraja.windowsRawKeyboard -Dbeatoraja.audioDiagnostics.intervalMillis=5000".to_string();
        let args_bare = build_java_args(&inst, &tmp, "beatoraja.jar", "play", None);
        assert!(args_bare.contains(&"-Dbeatoraja.windowsRawKeyboard".to_string()));
        assert!(!args_bare.contains(&"-Dbeatoraja.windowsRawKeyboard=true".to_string()));
        // Distinct prefix .intervalMillis=5000 must NOT suppress -Dbeatoraja.audioDiagnostics=true
        assert!(args_bare.contains(&"-Dbeatoraja.audioDiagnostics.intervalMillis=5000".to_string()));
        assert!(args_bare.contains(&"-Dbeatoraja.audioDiagnostics=true".to_string()));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn perf_jvm_flags_shared_across_gui_preview_and_cli_modes() {
        let tmp = std::env::temp_dir().join(format!("raja-perf-cli-gui-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        write_perf_capable_core_jar(&tmp.join("beatoraja.jar"));

        let mut inst = sample_instance(&tmp, "-XX:+UseG1GC", vec![]);
        inst.wasapi_mode = "shared-lowlatency".to_string();
        inst.windows_raw_keyboard = true;
        inst.audio_diagnostics = true;
        inst.runtime_mode = "system".to_string();

        // CLI plan -> build_java_args (autoplay vs config)
        let cli_play = crate::cli::parse_cli_launch_args(vec![
            "RajaLauncher.exe".to_string(),
            "-a".to_string(),
            "song.bms".to_string(),
        ])
        .unwrap();
        let cli_args = build_java_args(&inst, &tmp, "beatoraja.jar", &cli_play.mode, cli_play.bms_file.as_deref());
        let gui_args = build_java_args(&inst, &tmp, "beatoraja.jar", "autoplay", Some("song.bms"));
        assert_eq!(cli_args, gui_args);
        assert!(cli_args.contains(&"-Dbeatoraja.wasapiMode=shared-lowlatency".to_string()));
        assert!(cli_args.contains(&"-Dbeatoraja.windowsRawKeyboard=true".to_string()));
        assert!(cli_args.contains(&"-Dbeatoraja.audioDiagnostics=true".to_string()));

        let cli_cfg = crate::cli::parse_cli_launch_args(vec![
            "RajaLauncher.exe".to_string(),
            "--config".to_string(),
        ])
        .unwrap();
        let cfg_args = build_java_args(&inst, &tmp, "beatoraja.jar", &cli_cfg.mode, cli_cfg.bms_file.as_deref());
        assert!(!cfg_args.iter().any(|a| a.starts_with("-Dbeatoraja.wasapiMode")));
        assert!(!cfg_args.iter().any(|a| a.starts_with("-Dbeatoraja.windowsRawKeyboard")));
        assert!(!cfg_args.iter().any(|a| a.starts_with("-Dbeatoraja.audioDiagnostics")));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn perf_jvm_flags_omit_when_core_jar_lacks_capabilities() {
        let tmp = std::env::temp_dir().join(format!("raja-perf-nocap-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let main_loader = build_minimal_utf8_class("bms/player/beatoraja/MainLoader", &[]);
        write_synthetic_jar(
            &tmp.join("beatoraja.jar"),
            &[("bms/player/beatoraja/MainLoader.class", &main_loader)],
        );

        let mut inst = sample_instance(&tmp, "-Duser.custom=1", vec![]);
        inst.wasapi_mode = "exclusive".to_string();
        inst.windows_raw_keyboard = true;
        inst.audio_diagnostics = true;

        let args = build_java_args(&inst, &tmp, "beatoraja.jar", "play", None);
        assert!(!args.iter().any(|a| a.starts_with("-Dbeatoraja.wasapiMode")));
        assert!(!args.iter().any(|a| a.starts_with("-Dbeatoraja.windowsRawKeyboard")));
        assert!(!args.iter().any(|a| a.starts_with("-Dbeatoraja.audioDiagnostics")));
        assert!(args.contains(&"-Duser.custom=1".to_string()));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn build_core_and_helper_classpath_includes_lib_siblings_and_deduplicates() {
        let tmp = std::env::temp_dir().join(format!("raja-helper-cp-lib-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();
        let helpers_jar = tmp.join("probe").join("raja-helpers-v6.jar");
        fs::create_dir_all(helpers_jar.parent().unwrap()).unwrap();
        write_synthetic_jar(&helpers_jar, &[("SkinInspector.class", b"stub")]);

        let core_jar = tmp.join("lib").join("beatoraja-0.9.0.jar");
        let gdx_jar = tmp.join("lib").join("gdx-1.14.2.jar");
        write_synthetic_jar(&core_jar, &[("bms/player/beatoraja/MainLoader.class", b"stub")]);
        write_synthetic_jar(&gdx_jar, &[("com/badlogic/gdx/utils/ObjectMap.class", b"stub")]);

        let sep = classpath_separator();
        let cp_from_rel = build_core_and_helper_classpath(
            &tmp,
            Path::new("lib/beatoraja-0.9.0.jar"),
            &helpers_jar,
        );
        let cp_from_abs = build_core_and_helper_classpath(&tmp, &core_jar, &helpers_jar);
        assert_eq!(cp_from_rel, cp_from_abs);

        let parts: Vec<&str> = cp_from_rel.split(sep).collect();
        assert_eq!(parts.len(), 3, "expected 3 unique entries, got: {:?}", parts);
        assert_eq!(PathBuf::from(parts[0]), helpers_jar);
        assert_eq!(PathBuf::from(parts[1]), core_jar);
        assert_eq!(PathBuf::from(parts[2]), gdx_jar);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn collect_core_jar_entries_excludes_coexisting_other_core_jars_in_lib() {
        let tmp = std::env::temp_dir().join(format!("raja-coexist-lib-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();
        let enh_jar = tmp.join("lib").join("beatoraja-e-0.9.0.jar");
        let stock_jar = tmp.join("lib").join("beatoraja-0.9.0.jar");
        let renamed_core = tmp.join("lib").join("custom-fork.jar");
        let gdx_jar = tmp.join("lib").join("gdx-1.14.2.jar");
        write_synthetic_jar(&enh_jar, &[("bms/player/beatoraja/MainLoader.class", b"enh")]);
        write_synthetic_jar(&stock_jar, &[("bms/player/beatoraja/MainLoader.class", b"stock")]);
        write_synthetic_jar(&renamed_core, &[("bms/player/beatoraja/DesktopLauncher.class", b"fork")]);
        write_synthetic_jar(&gdx_jar, &[("com/badlogic/gdx/utils/ObjectMap.class", b"gdx")]);

        let enh_cp = collect_core_jar_entries(&tmp, Path::new("lib/beatoraja-e-0.9.0.jar"));
        assert_eq!(enh_cp.len(), 2, "expected only enhanced core + gdx, got: {:?}", enh_cp);
        assert_eq!(PathBuf::from(&enh_cp[0]), enh_jar);
        assert_eq!(PathBuf::from(&enh_cp[1]), gdx_jar);

        let stock_cp = collect_core_jar_entries(&tmp, Path::new("lib/beatoraja-0.9.0.jar"));
        assert_eq!(stock_cp.len(), 2, "expected only stock core + gdx, got: {:?}", stock_cp);
        assert_eq!(PathBuf::from(&stock_cp[0]), stock_jar);
        assert_eq!(PathBuf::from(&stock_cp[1]), gdx_jar);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn build_core_and_helper_classpath_fat_root_jar_only_adds_helper_and_core() {
        let tmp = std::env::temp_dir().join(format!("raja-helper-cp-fat-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();
        let helpers_jar = tmp.join("probe").join("raja-helpers-v6.jar");
        fs::create_dir_all(helpers_jar.parent().unwrap()).unwrap();
        write_synthetic_jar(&helpers_jar, &[("SkinInspector.class", b"stub")]);

        let fat_jar = tmp.join("beatoraja.jar");
        let unrelated_lib_jar = tmp.join("lib").join("gdx-1.14.2.jar");
        write_synthetic_jar(&fat_jar, &[("bms/player/beatoraja/MainLoader.class", b"stub")]);
        write_synthetic_jar(&unrelated_lib_jar, &[("com/badlogic/gdx/utils/ObjectMap.class", b"stub")]);

        let sep = classpath_separator();
        let cp = build_core_and_helper_classpath(&tmp, Path::new("beatoraja.jar"), &helpers_jar);
        let parts: Vec<&str> = cp.split(sep).collect();
        assert_eq!(parts.len(), 2, "expected only helpers + fat core jar, got: {:?}", parts);
        assert_eq!(PathBuf::from(parts[0]), helpers_jar);
        assert_eq!(PathBuf::from(parts[1]), fat_jar);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn collect_lib_dir_jars_ignores_fat_jar_under_outer_lib_folder_but_matches_game_lib() {
        let tmp = std::env::temp_dir().join(format!("raja-outer-lib-{}", uuid::Uuid::new_v4()));
        // Case 1: game_dir is inside an outer folder named `lib` (`...\lib\Game`)
        let game_in_outer_lib = tmp.join("lib").join("Game");
        fs::create_dir_all(game_in_outer_lib.join("lib")).unwrap();
        let helpers_jar = tmp.join("probe").join("raja-helpers-v6.jar");
        fs::create_dir_all(helpers_jar.parent().unwrap()).unwrap();
        write_synthetic_jar(&helpers_jar, &[("SkinInspector.class", b"stub")]);

        let root_fat_jar = game_in_outer_lib.join("beatoraja.jar");
        let sibling_lib_jar = game_in_outer_lib.join("lib").join("gdx-1.14.2.jar");
        let gradle_core_jar = game_in_outer_lib.join("lib").join("beatoraja-0.9.0.jar");
        write_synthetic_jar(&root_fat_jar, &[("bms/player/beatoraja/MainLoader.class", b"stub")]);
        write_synthetic_jar(&sibling_lib_jar, &[("com/badlogic/gdx/utils/ObjectMap.class", b"stub")]);
        write_synthetic_jar(&gradle_core_jar, &[("bms/player/beatoraja/MainLoader.class", b"stub")]);

        let sep = classpath_separator();
        let cp_fat = build_core_and_helper_classpath(&game_in_outer_lib, &root_fat_jar, &helpers_jar);
        let parts_fat: Vec<&str> = cp_fat.split(sep).collect();
        assert_eq!(
            parts_fat.len(),
            2,
            "root fat JAR under ...\\lib\\Game\\beatoraja.jar must NOT collect lib/*.jar: {:?}",
            parts_fat
        );

        // Case 2: game_dir itself is named `lib` (`...\lib\beatoraja.jar` + `...\lib\lib\gdx-1.14.2.jar`)
        let game_named_lib = tmp.join("lib");
        fs::create_dir_all(game_named_lib.join("lib")).unwrap();
        let fat_in_lib_named_game = game_named_lib.join("beatoraja.jar");
        write_synthetic_jar(&fat_in_lib_named_game, &[("bms/player/beatoraja/MainLoader.class", b"stub")]);
        let fake_lib_jar = game_named_lib.join("lib").join("other.jar");
        write_synthetic_jar(&fake_lib_jar, &[("com/example/Other.class", b"stub")]);
        let cp_named_lib =
            build_core_and_helper_classpath(&game_named_lib, &fat_in_lib_named_game, &helpers_jar);
        let parts_named_lib: Vec<&str> = cp_named_lib.split(sep).collect();
        assert_eq!(
            parts_named_lib.len(),
            2,
            "root fat JAR in folder named `lib` must NOT trigger lib/*.jar collection: {:?}",
            parts_named_lib
        );

        // Case 3: actual <game_dir>/lib/beatoraja-0.9.0.jar DOES collect <game_dir>/lib/*.jar
        let cp_gradle =
            build_core_and_helper_classpath(&game_in_outer_lib, &gradle_core_jar, &helpers_jar);
        let parts_gradle: Vec<&str> = cp_gradle.split(sep).collect();
        assert_eq!(
            parts_gradle.len(),
            3,
            "expected helpers + core + sibling lib jar: {:?}",
            parts_gradle
        );
        assert_eq!(PathBuf::from(parts_gradle[0]), helpers_jar);
        assert_eq!(PathBuf::from(parts_gradle[1]), gradle_core_jar);
        assert_eq!(PathBuf::from(parts_gradle[2]), sibling_lib_jar);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn gc_preset_default_preserves_args_byte_for_byte_with_zero_probes() {
        use std::cell::{Cell, RefCell};

        let tmp = std::env::temp_dir().join(format!("raja-gc-default-{}", uuid::Uuid::new_v4()));
        let rt_bin = tmp.join("runtime").join("bin");
        fs::create_dir_all(&rt_bin).unwrap();
        fs::write(rt_bin.join("java.exe"), b"stub").unwrap();
        let jar = tmp.join("beatoraja.jar");
        write_synthetic_jar(&jar, &[("bms/player/beatoraja/MainLoader.class", b"stub")]);

        let mut inst_default = sample_instance(
            &tmp,
            "-XX:+UseG1GC -XX:MaxDirectMemorySize=1G -Duser.flag=yes",
            vec![],
        );
        inst_default.gc_preset = "default".to_string();

        let mut inst_empty = inst_default.clone();
        inst_empty.gc_preset = "".to_string();

        let probe_calls = Cell::new(0usize);
        let probed_paths = RefCell::new(Vec::<PathBuf>::new());
        let mut fake_probe = |p: &Path| {
            probe_calls.set(probe_calls.get() + 1);
            probed_paths.borrow_mut().push(p.to_path_buf());
            true
        };

        let args_default = build_java_args_for_runtime(
            &inst_default,
            &tmp,
            "beatoraja.jar",
            "play",
            None,
            &rt_bin.join("java.exe"),
            "17",
            &mut fake_probe,
        )
        .unwrap();
        let args_empty = build_java_args_for_runtime(
            &inst_empty,
            &tmp,
            "beatoraja.jar",
            "play",
            None,
            &rt_bin.join("java.exe"),
            "8",
            &mut fake_probe,
        )
        .unwrap();
        let preview_default =
            build_command_preview_with_probe(&inst_default, "play", None, &mut fake_probe).unwrap();

        assert_eq!(probe_calls.get(), 0);
        assert!(probed_paths.borrow().is_empty());
        assert_eq!(args_default, args_empty);
        assert!(args_default.contains(&"-XX:+UseG1GC".to_string()));
        assert!(preview_default.contains("-XX:+UseG1GC"));
        assert!(!args_default.iter().any(|a| a.contains("IgnoreUnrecognizedVMOptions")));
        assert!(!preview_default.contains("IgnoreUnrecognizedVMOptions"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn gc_preset_zgc_play_probes_only_active_runtime_and_handles_success_or_error() {
        use std::cell::{Cell, RefCell};

        let tmp = std::env::temp_dir().join(format!("raja-gc-zgc-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("mod")).unwrap();
        fs::write(tmp.join("mod").join("agent.jar"), b"dummy").unwrap();
        let runtime_bin = tmp.join("runtime").join("bin");
        let jre_bin = tmp.join("jre").join("bin");
        fs::create_dir_all(&runtime_bin).unwrap();
        fs::create_dir_all(&jre_bin).unwrap();
        let runtime_java = runtime_bin.join("java.exe");
        let jre_java = jre_bin.join("java.exe");
        fs::write(&runtime_java, b"stub-runtime").unwrap();
        fs::write(&jre_java, b"stub-jre").unwrap();
        fs::write(tmp.join("jre").join("release"), b"JAVA_VERSION=\"21.0.2\"\n").unwrap();
        fs::write(tmp.join("runtime").join("release"), b"JAVA_VERSION=\"1.8.0_402\"\n").unwrap();

        let jar = tmp.join("beatoraja.jar");
        write_synthetic_jar(&jar, &[("bms/player/beatoraja/MainLoader.class", b"stub")]);

        let mod_cfg = ModAgentConfig {
            id: "auto:mod/agent.jar".to_string(),
            name: "agent".to_string(),
            jar_path: "mod/agent.jar".to_string(),
            enabled: true,
            agent_args: String::new(),
            extra_classpath: vec![],
            extra_jvm_args: vec![
                "-XX:+UseG1GC".to_string(),
                "--add-opens java.base/java.lang=ALL-UNNAMED".to_string(),
                "-Dmod.prop=1".to_string(),
            ],
            pre_launch_cmd: String::new(),
            kill_companion_on_exit: true,
            premain_class: None,
            version: None,
            description: String::new(),
            auto_discovered: true,
            load_kind: "javaagent".to_string(),
            source_feed_id: None,
        };

        let mut inst = sample_instance(
            &tmp,
            "-XX:+UseG1GC -XX:MaxDirectMemorySize=1G -Duser.prop=abc",
            vec![mod_cfg],
        );
        inst.runtime_mode = "game_jre".to_string();
        inst.gc_preset = "zgc".to_string();

        let probe_calls = Cell::new(0usize);
        let probed_paths = RefCell::new(Vec::<PathBuf>::new());
        let args = build_java_args_for_runtime(
            &inst,
            &tmp,
            "beatoraja.jar",
            "play",
            None,
            &jre_java,
            "21.0.2",
            |p| {
                probe_calls.set(probe_calls.get() + 1);
                probed_paths.borrow_mut().push(p.to_path_buf());
                true
            },
        )
        .unwrap();

        assert_eq!(probe_calls.get(), 1);
        assert_eq!(probed_paths.borrow().as_slice(), &[jre_java.clone()]);
        assert!(!args.contains(&"-XX:+UseG1GC".to_string()));
        assert!(args.contains(&"-XX:+UseZGC".to_string()));
        assert!(args.contains(&"-XX:MaxDirectMemorySize=1G".to_string()));
        assert!(args.contains(&"-Duser.prop=abc".to_string()));
        assert!(args.contains(&"-Dmod.prop=1".to_string()));
        assert!(args.windows(2).any(|w| w == ["--add-opens", "java.base/java.lang=ALL-UNNAMED"]));
        assert!(!args.iter().any(|a| a.contains("IgnoreUnrecognizedVMOptions")));

        let cp_pos = args.iter().position(|a| a == "-cp").unwrap();
        let zgc_pos = args.iter().position(|a| a == "-XX:+UseZGC").unwrap();
        assert!(zgc_pos < cp_pos, "-XX:+UseZGC must appear before -cp");

        // Preview with BOTH runtime/bin/java.exe and jre/bin/java.exe present must probe ONLY active jre/bin/java.exe.
        let preview_calls = Cell::new(0usize);
        let preview_paths = RefCell::new(Vec::<PathBuf>::new());
        let preview = build_command_preview_with_probe(&inst, "play", None, |p| {
            preview_calls.set(preview_calls.get() + 1);
            preview_paths.borrow_mut().push(p.to_path_buf());
            true
        })
        .unwrap();
        assert_eq!(preview_calls.get(), 1);
        assert_eq!(preview_paths.borrow().as_slice(), &[jre_java.clone()]);
        assert!(preview.contains("-XX:+UseZGC"));
        assert!(!preview.contains("IgnoreUnrecognizedVMOptions"));

        // Unsupported runtime fails closed with clean error and probes ONLY active runtime.
        let err_calls = Cell::new(0usize);
        let err_paths = RefCell::new(Vec::<PathBuf>::new());
        let err = build_command_preview_with_probe(&inst, "play", None, |p| {
            err_calls.set(err_calls.get() + 1);
            err_paths.borrow_mut().push(p.to_path_buf());
            false
        })
        .unwrap_err();
        assert_eq!(err_calls.get(), 1);
        assert_eq!(err_paths.borrow().as_slice(), &[jre_java]);
        assert!(err.contains("21.0.2"));
        assert!(err.contains("-XX:+UseZGC"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn gc_preset_g1_lowpause_strips_conflicting_collectors_and_respects_user_overrides_with_zero_probes() {
        use std::cell::Cell;

        let tmp = std::env::temp_dir().join(format!("raja-gc-g1lp-{}", uuid::Uuid::new_v4()));
        let rt_bin = tmp.join("runtime").join("bin");
        fs::create_dir_all(&rt_bin).unwrap();
        let rt_java = rt_bin.join("java.exe");
        fs::write(&rt_java, b"stub").unwrap();
        let jar = tmp.join("beatoraja.jar");
        write_synthetic_jar(&jar, &[("bms/player/beatoraja/MainLoader.class", b"stub")]);

        let mut inst = sample_instance(
            &tmp,
            "-XX:+UseZGC -XX:+UseParallelGC -XX:MaxDirectMemorySize=1G",
            vec![],
        );
        inst.gc_preset = "g1-lowpause".to_string();

        let probe_calls = Cell::new(0usize);
        let mut fake_probe = |_: &Path| {
            probe_calls.set(probe_calls.get() + 1);
            true
        };

        let args = build_java_args_for_runtime(
            &inst,
            &tmp,
            "beatoraja.jar",
            "play",
            None,
            &rt_java,
            "17",
            &mut fake_probe,
        )
        .unwrap();
        assert!(!args.contains(&"-XX:+UseZGC".to_string()));
        assert!(!args.contains(&"-XX:+UseParallelGC".to_string()));
        assert!(args.contains(&"-XX:+UseG1GC".to_string()));
        assert!(args.contains(&"-XX:+ExplicitGCInvokesConcurrent".to_string()));
        assert!(args.contains(&"-XX:MaxGCPauseMillis=10".to_string()));
        assert!(args.contains(&"-XX:MaxDirectMemorySize=1G".to_string()));
        assert!(!args.iter().any(|a| a.contains("IgnoreUnrecognizedVMOptions")));

        let preview =
            build_command_preview_with_probe(&inst, "play", None, &mut fake_probe).unwrap();
        assert!(preview.contains("-XX:+UseG1GC"));
        assert!(preview.contains("-XX:MaxGCPauseMillis=10"));
        assert!(!preview.contains("IgnoreUnrecognizedVMOptions"));

        // User overrides for MaxGCPauseMillis and DisableExplicitGC must be respected.
        let mut inst_override = sample_instance(
            &tmp,
            "-XX:+UseZGC -XX:MaxGCPauseMillis=5 -XX:+DisableExplicitGC",
            vec![],
        );
        inst_override.gc_preset = "g1-lowpause".to_string();
        let args_ovr = build_java_args_for_runtime(
            &inst_override,
            &tmp,
            "beatoraja.jar",
            "play",
            None,
            &rt_java,
            "17",
            &mut fake_probe,
        )
        .unwrap();
        assert!(args_ovr.contains(&"-XX:+UseG1GC".to_string()));
        assert!(args_ovr.contains(&"-XX:MaxGCPauseMillis=5".to_string()));
        assert!(!args_ovr.contains(&"-XX:MaxGCPauseMillis=10".to_string()));
        assert!(args_ovr.contains(&"-XX:+DisableExplicitGC".to_string()));
        assert!(!args_ovr.contains(&"-XX:+ExplicitGCInvokesConcurrent".to_string()));

        assert_eq!(probe_calls.get(), 0);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn gc_preset_is_skipped_in_config_mode_with_zero_probes() {
        use std::cell::Cell;

        let tmp = std::env::temp_dir().join(format!("raja-gc-cfg-{}", uuid::Uuid::new_v4()));
        let rt_bin = tmp.join("runtime").join("bin");
        fs::create_dir_all(&rt_bin).unwrap();
        let rt_java = rt_bin.join("java.exe");
        fs::write(&rt_java, b"stub").unwrap();
        let jar = tmp.join("beatoraja.jar");
        write_synthetic_jar(&jar, &[("bms/player/beatoraja/MainLoader.class", b"stub")]);

        let probe_calls = Cell::new(0usize);
        let mut fake_probe = |_: &Path| {
            probe_calls.set(probe_calls.get() + 1);
            false
        };

        let mut inst_zgc = sample_instance(&tmp, "-XX:+UseG1GC", vec![]);
        inst_zgc.gc_preset = "zgc".to_string();
        let cfg_zgc = build_java_args_for_runtime(
            &inst_zgc,
            &tmp,
            "beatoraja.jar",
            "config",
            None,
            &rt_java,
            "8",
            &mut fake_probe,
        )
        .unwrap();
        assert!(cfg_zgc.contains(&"-XX:+UseG1GC".to_string()));
        assert!(!cfg_zgc.contains(&"-XX:+UseZGC".to_string()));
        let preview_zgc_cfg =
            build_command_preview_with_probe(&inst_zgc, "config", None, &mut fake_probe).unwrap();
        assert!(!preview_zgc_cfg.contains("-XX:+UseZGC"));

        let mut inst_lp = sample_instance(&tmp, "", vec![]);
        inst_lp.gc_preset = "g1-lowpause".to_string();
        let cfg_lp = build_java_args_for_runtime(
            &inst_lp,
            &tmp,
            "beatoraja.jar",
            "config",
            None,
            &rt_java,
            "17",
            &mut fake_probe,
        )
        .unwrap();
        assert!(!cfg_lp.contains(&"-XX:+UseG1GC".to_string()));
        assert!(!cfg_lp.contains(&"-XX:+ExplicitGCInvokesConcurrent".to_string()));
        assert!(!cfg_lp.contains(&"-XX:MaxGCPauseMillis=10".to_string()));
        assert_eq!(probe_calls.get(), 0);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn gc_preset_auto_zgc_play_probes_active_runtime_and_injects_or_falls_back_with_notice() {
        use std::cell::{Cell, RefCell};

        let tmp = std::env::temp_dir().join(format!("raja-gc-autozgc-{}", uuid::Uuid::new_v4()));
        let runtime_bin = tmp.join("runtime").join("bin");
        let jre_bin = tmp.join("jre").join("bin");
        fs::create_dir_all(&runtime_bin).unwrap();
        fs::create_dir_all(&jre_bin).unwrap();
        let runtime_java = runtime_bin.join("java.exe");
        let jre_java = jre_bin.join("java.exe");
        fs::write(&runtime_java, b"stub-runtime").unwrap();
        fs::write(&jre_java, b"stub-jre").unwrap();
        fs::write(tmp.join("jre").join("release"), b"JAVA_VERSION=\"21.0.2\"\n").unwrap();
        fs::write(tmp.join("runtime").join("release"), b"JAVA_VERSION=\"1.8.0_402\"\n").unwrap();

        let jar = tmp.join("beatoraja.jar");
        write_synthetic_jar(&jar, &[("bms/player/beatoraja/MainLoader.class", b"stub")]);

        let mut inst = sample_instance(&tmp, "-XX:MaxDirectMemorySize=1G", vec![]);
        inst.runtime_mode = "game_jre".to_string();
        inst.gc_preset = "auto-zgc".to_string();

        // probe=true -> injects -XX:+UseZGC, notice.is_none(), probes==1, no IgnoreUnrecognizedVMOptions
        let ok_calls = Cell::new(0usize);
        let ok_paths = RefCell::new(Vec::<PathBuf>::new());
        let (args_ok, notice_ok) = build_java_args_for_runtime_with_notice(
            &inst,
            &tmp,
            "beatoraja.jar",
            "play",
            None,
            &jre_java,
            "21.0.2",
            |p| {
                ok_calls.set(ok_calls.get() + 1);
                ok_paths.borrow_mut().push(p.to_path_buf());
                true
            },
        )
        .unwrap();
        assert_eq!(ok_calls.get(), 1);
        assert_eq!(ok_paths.borrow().as_slice(), &[jre_java.clone()]);
        assert!(notice_ok.is_none());
        assert!(args_ok.contains(&"-XX:+UseZGC".to_string()));
        assert!(args_ok.contains(&"-XX:MaxDirectMemorySize=1G".to_string()));
        assert!(!args_ok.iter().any(|a| a.contains("IgnoreUnrecognizedVMOptions")));
        let cp_pos = args_ok.iter().position(|a| a == "-cp").unwrap();
        let zgc_pos = args_ok.iter().position(|a| a == "-XX:+UseZGC").unwrap();
        assert!(zgc_pos < cp_pos, "-XX:+UseZGC must appear before -cp");

        // probe=false -> Ok, omits -XX:+UseZGC, notice.is_some(), probes==1, no IgnoreUnrecognizedVMOptions
        let fb_calls = Cell::new(0usize);
        let fb_paths = RefCell::new(Vec::<PathBuf>::new());
        let (args_fb, notice_fb) = build_java_args_for_runtime_with_notice(
            &inst,
            &tmp,
            "beatoraja.jar",
            "play",
            None,
            &jre_java,
            "1.8.0_402",
            |p| {
                fb_calls.set(fb_calls.get() + 1);
                fb_paths.borrow_mut().push(p.to_path_buf());
                false
            },
        )
        .unwrap();
        assert_eq!(fb_calls.get(), 1);
        assert_eq!(fb_paths.borrow().as_slice(), &[jre_java]);
        assert!(!args_fb.contains(&"-XX:+UseZGC".to_string()));
        assert!(!args_fb.iter().any(|a| a.contains("IgnoreUnrecognizedVMOptions")));
        let notice = notice_fb.expect("fallback notice should be returned when probe fails");
        assert!(notice.contains("1.8.0_402"));
        assert!(notice.contains("-XX:+UseZGC"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn gc_preset_auto_zgc_respects_explicit_user_or_mod_gc_flag_with_zero_probes() {
        use std::cell::Cell;

        let tmp = std::env::temp_dir().join(format!("raja-gc-autozgc-ovr-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("mod")).unwrap();
        fs::write(tmp.join("mod").join("agent.jar"), b"dummy").unwrap();
        let rt_bin = tmp.join("runtime").join("bin");
        fs::create_dir_all(&rt_bin).unwrap();
        let rt_java = rt_bin.join("java.exe");
        fs::write(&rt_java, b"stub").unwrap();
        let jar = tmp.join("beatoraja.jar");
        write_synthetic_jar(&jar, &[("bms/player/beatoraja/MainLoader.class", b"stub")]);

        let probe_calls = Cell::new(0usize);
        let mut fake_probe = |_: &Path| {
            probe_calls.set(probe_calls.get() + 1);
            true
        };

        // User explicit -XX:+UseG1GC
        let mut inst_user = sample_instance(&tmp, "-XX:+UseG1GC -XX:MaxDirectMemorySize=1G", vec![]);
        inst_user.gc_preset = "auto-zgc".to_string();
        let (args_user, notice_user) = build_java_args_for_runtime_with_notice(
            &inst_user,
            &tmp,
            "beatoraja.jar",
            "play",
            None,
            &rt_java,
            "21",
            &mut fake_probe,
        )
        .unwrap();
        assert!(notice_user.is_none());
        assert!(args_user.contains(&"-XX:+UseG1GC".to_string()));
        assert!(!args_user.contains(&"-XX:+UseZGC".to_string()));

        // Enabled mod explicit -XX:+UseParallelGC
        let mod_cfg = ModAgentConfig {
            id: "auto:mod/agent.jar".to_string(),
            name: "agent".to_string(),
            jar_path: "mod/agent.jar".to_string(),
            enabled: true,
            agent_args: String::new(),
            extra_classpath: vec![],
            extra_jvm_args: vec!["-XX:+UseParallelGC".to_string()],
            pre_launch_cmd: String::new(),
            kill_companion_on_exit: true,
            premain_class: None,
            version: None,
            description: String::new(),
            auto_discovered: true,
            load_kind: "javaagent".to_string(),
            source_feed_id: None,
        };
        let mut inst_mod = sample_instance(&tmp, "", vec![mod_cfg]);
        inst_mod.gc_preset = "auto-zgc".to_string();
        let (args_mod, notice_mod) = build_java_args_for_runtime_with_notice(
            &inst_mod,
            &tmp,
            "beatoraja.jar",
            "play",
            None,
            &rt_java,
            "21",
            &mut fake_probe,
        )
        .unwrap();
        assert!(notice_mod.is_none());
        assert!(args_mod.contains(&"-XX:+UseParallelGC".to_string()));
        assert!(!args_mod.contains(&"-XX:+UseZGC".to_string()));

        assert_eq!(probe_calls.get(), 0);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn gc_preset_auto_zgc_is_skipped_in_config_mode_with_zero_probes() {
        use std::cell::Cell;

        let tmp = std::env::temp_dir().join(format!("raja-gc-autozgc-cfg-{}", uuid::Uuid::new_v4()));
        let rt_bin = tmp.join("runtime").join("bin");
        fs::create_dir_all(&rt_bin).unwrap();
        let rt_java = rt_bin.join("java.exe");
        fs::write(&rt_java, b"stub").unwrap();
        let jar = tmp.join("beatoraja.jar");
        write_synthetic_jar(&jar, &[("bms/player/beatoraja/MainLoader.class", b"stub")]);

        let probe_calls = Cell::new(0usize);
        let mut fake_probe = |_: &Path| {
            probe_calls.set(probe_calls.get() + 1);
            true
        };

        let mut inst = sample_instance(&tmp, "", vec![]);
        inst.gc_preset = "auto-zgc".to_string();
        let (cfg_args, cfg_notice) = build_java_args_for_runtime_with_notice(
            &inst,
            &tmp,
            "beatoraja.jar",
            "config",
            None,
            &rt_java,
            "21",
            &mut fake_probe,
        )
        .unwrap();
        assert!(cfg_notice.is_none());
        assert!(!cfg_args.contains(&"-XX:+UseZGC".to_string()));
        let preview_cfg =
            build_command_preview_with_probe(&inst, "config", None, &mut fake_probe).unwrap();
        assert!(!preview_cfg.contains("-XX:+UseZGC"));
        assert_eq!(probe_calls.get(), 0);

        let _ = fs::remove_dir_all(&tmp);
    }

    fn build_synthetic_classfile(
        major: u16,
        this_class: &str,
        super_class: &str,
        extra_class_refs: &[&str],
    ) -> Vec<u8> {
        let mut cp_bytes = Vec::new();
        let mut next_idx = 1u16;

        fn add_utf8(cp_bytes: &mut Vec<u8>, next_idx: &mut u16, s: &str) -> u16 {
            push_cp_utf8(cp_bytes, s);
            let i = *next_idx;
            *next_idx += 1;
            i
        }
        fn add_class(cp_bytes: &mut Vec<u8>, next_idx: &mut u16, u_idx: u16) -> u16 {
            push_cp_class(cp_bytes, u_idx);
            let i = *next_idx;
            *next_idx += 1;
            i
        }

        let u_this = add_utf8(&mut cp_bytes, &mut next_idx, this_class);
        let c_this = add_class(&mut cp_bytes, &mut next_idx, u_this);
        let u_super = add_utf8(&mut cp_bytes, &mut next_idx, super_class);
        let c_super = add_class(&mut cp_bytes, &mut next_idx, u_super);
        for extra in extra_class_refs {
            let u_ext = add_utf8(&mut cp_bytes, &mut next_idx, extra);
            let _ = add_class(&mut cp_bytes, &mut next_idx, u_ext);
        }

        let mut out = Vec::new();
        out.extend_from_slice(&0xCAFEBABEu32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&major.to_be_bytes());
        out.extend_from_slice(&next_idx.to_be_bytes());
        out.extend_from_slice(&cp_bytes);
        out.extend_from_slice(&0x0021u16.to_be_bytes());
        out.extend_from_slice(&c_this.to_be_bytes());
        out.extend_from_slice(&c_super.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out
    }

    fn write_fake_jre(home: &Path, version: &str, modules: &str) {
        fs::create_dir_all(home.join("bin")).unwrap();
        fs::write(home.join("bin").join("java.exe"), b"stub-java-exe").unwrap();
        fs::write(
            home.join("release"),
            format!("JAVA_VERSION=\"{}\"\nMODULES=\"{}\"\n", version, modules),
        )
        .unwrap();
    }

    #[test]
    fn runtime_compatibility_routing_and_javafx_web_gate_across_preview_and_cli() {
        let tmp = std::env::temp_dir().join(format!("raja-t244-rt-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();

        let runtime_home = tmp.join("runtime");
        let jre_home = tmp.join("jre");

        // Core JARs:
        // 1) ED (major 61 MainLoader extends javafx/application/Application + PlayConfigurationView$1 referencing WebView)
        let ed_main = build_synthetic_classfile(
            61,
            "bms/player/beatoraja/MainLoader",
            "javafx/application/Application",
            &[],
        );
        let ed_view = build_synthetic_classfile(
            61,
            "bms/player/beatoraja/launcher/PlayConfigurationView$1",
            "java/lang/Object",
            &["javafx/scene/web/WebView"],
        );
        let ed_jar = tmp.join("ed.jar");
        write_synthetic_jar(
            &ed_jar,
            &[
                ("bms/player/beatoraja/MainLoader.class", &ed_main),
                ("bms/player/beatoraja/launcher/PlayConfigurationView$1.class", &ed_view),
            ],
        );

        // 2) IIDX / Java 21 core (major 65 MainLoader extends javafx/application/Application)
        let iidx_main = build_synthetic_classfile(
            65,
            "bms/player/beatoraja/MainLoader",
            "javafx/application/Application",
            &[],
        );
        let iidx_jar = tmp.join("iidx21.jar");
        write_synthetic_jar(&iidx_jar, &[("bms/player/beatoraja/MainLoader.class", &iidx_main)]);

        // 3) 0.9.0 DesktopLauncher (major 61 DesktopLauncher extends Object + major 61 FX MainLoader)
        let dl_cls = build_synthetic_classfile(
            61,
            "bms/player/beatoraja/DesktopLauncher",
            "java/lang/Object",
            &[],
        );
        let dl_jar = tmp.join("lib").join("beatoraja-0.9.0.jar");
        write_synthetic_jar(
            &dl_jar,
            &[
                ("bms/player/beatoraja/DesktopLauncher.class", &dl_cls),
                ("bms/player/beatoraja/MainLoader.class", &ed_main),
            ],
        );

        // Scenario A: bundled = 17 (no FX), game_jre = 21 (+FX +Web)
        write_fake_jre(&runtime_home, "17.0.10", "java.base");
        write_fake_jre(
            &jre_home,
            "21.0.3",
            "java.base javafx.controls javafx.graphics javafx.web",
        );

        let mut inst = sample_instance(&tmp, "", vec![]);
        inst.runtime_mode = "bundled".to_string();
        inst.selected_core_jar = Some("ed.jar".to_string());

        // ED falls back to game_jre in preview & resolve_compatible_java_exe
        let ed_target = crate::scanner::inspect_core_launch_target(&ed_jar, "play");
        assert!(ed_target.requires_javafx);
        assert!(ed_target.requires_javafx_web);
        assert_eq!(ed_target.required_java_major, Some(17));
        let ed_res = crate::runtime::resolve_compatible_java_exe(&tmp, "bundled", None, &ed_target).unwrap();
        assert_eq!(ed_res.runtime.source, "game_jre");
        assert!(ed_res.fallback_notice.is_some());
        let ed_preview = build_command_preview_with_probe(&inst, "play", None, |_| true).unwrap();
        assert!(ed_preview.contains(&jre_home.join("bin").join("java.exe").to_string_lossy().to_string()));

        // 0.9.0 DesktopLauncher: play uses bundled (no FX required), config falls back to game_jre (FX required)
        inst.selected_core_jar = Some("lib/beatoraja-0.9.0.jar".to_string());
        let dl_play_preview = build_command_preview_with_probe(&inst, "play", None, |_| true).unwrap();
        assert!(dl_play_preview.contains(&runtime_home.join("bin").join("java.exe").to_string_lossy().to_string()));
        let dl_cfg_preview = build_command_preview_with_probe(&inst, "config", None, |_| true).unwrap();
        assert!(dl_cfg_preview.contains(&jre_home.join("bin").join("java.exe").to_string_lossy().to_string()));

        // Scenario B: bundled = 17 (+FX controls/graphics, NO javafx.web), game_jre = 21 (+FX +Web)
        write_fake_jre(
            &runtime_home,
            "17.0.10",
            "java.base javafx.controls javafx.graphics",
        );
        inst.selected_core_jar = Some("ed.jar".to_string());
        let ed_web_fallback = build_command_preview_with_probe(&inst, "play", None, |_| true).unwrap();
        assert!(ed_web_fallback.contains(&jre_home.join("bin").join("java.exe").to_string_lossy().to_string()));

        // Scenario B2: bundled = 17 (+FX +Web) + IIDX (65+FX) -> falls back to game_jre (21+FX)
        write_fake_jre(
            &runtime_home,
            "17.0.10",
            "java.base javafx.controls javafx.graphics javafx.web",
        );
        inst.selected_core_jar = Some("iidx21.jar".to_string());
        let iidx_preview = build_command_preview_with_probe(&inst, "play", None, |_| true).unwrap();
        assert!(iidx_preview.contains(&jre_home.join("bin").join("java.exe").to_string_lossy().to_string()));

        // Scenario C: custom (17, no FX) + ED -> Err across preview AND CLI (never silently overrides)
        write_fake_jre(&runtime_home, "17.0.10", "java.base");
        inst.runtime_mode = "custom".to_string();
        inst.custom_java_path = Some(runtime_home.join("bin").join("java.exe").to_string_lossy().to_string());
        inst.selected_core_jar = Some("ed.jar".to_string());
        let custom_preview_err = build_command_preview_with_probe(&inst, "play", None, |_| true).unwrap_err();
        assert!(custom_preview_err.contains("JavaFX"), "err={}", custom_preview_err);
        let custom_cli_err = run_cli_direct_launch(&inst, "play", None, &[]).unwrap_err();
        assert!(custom_cli_err.contains("JavaFX"), "err={}", custom_cli_err);

        // Scenario D: custom (17 +FX, NO javafx.web) + ED (WebView) -> Err naming javafx.web
        write_fake_jre(
            &runtime_home,
            "17.0.10",
            "java.base javafx.controls javafx.graphics",
        );
        let custom_web_err = build_command_preview_with_probe(&inst, "play", None, |_| true).unwrap_err();
        assert!(custom_web_err.contains("javafx.web"), "err={}", custom_web_err);
        let custom_web_cli_err = run_cli_direct_launch(&inst, "play", None, &[]).unwrap_err();
        assert!(custom_web_cli_err.contains("javafx.web"), "err={}", custom_web_cli_err);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn desktop_launcher_emits_explicit_ir_classpath_and_strips_stale_tokens() {
        let tmp = std::env::temp_dir().join(format!("raja-t244-ir-cp-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();
        fs::create_dir_all(tmp.join("mod")).unwrap();
        fs::create_dir_all(tmp.join("ir")).unwrap();

        let dl_jar = tmp.join("lib").join("beatoraja-0.9.0.jar");
        write_synthetic_jar(
            &dl_jar,
            &[
                ("bms/player/beatoraja/MainLoader.class", b"stub"),
                ("bms/player/beatoraja/DesktopLauncher.class", b"stub"),
            ],
        );
        let mod_jar = tmp.join("mod").join("agent.jar");
        write_synthetic_jar(&mod_jar, &[("dummy/Agent.class", b"stub")]);
        let ir_a = tmp.join("ir").join("ir-a.jar");
        let ir_b = tmp.join("ir").join("ir-b.jar");
        write_synthetic_jar(&ir_a, &[("dummy/A.class", b"stub")]);
        write_synthetic_jar(&ir_b, &[("dummy/B.class", b"stub")]);

        let mod_cfg = ModAgentConfig {
            id: "auto:mod/agent.jar".to_string(),
            name: "agent".to_string(),
            jar_path: "mod/agent.jar".to_string(),
            enabled: true,
            agent_args: String::new(),
            extra_classpath: vec![],
            extra_jvm_args: vec![
                "-Dbeatoraja.ir.classpath=stale/mod-ir.jar".to_string(),
                "-Dbeatoraja.ir.classpath.explicit=false".to_string(),
                "-Dmod.keep=1".to_string(),
            ],
            pre_launch_cmd: String::new(),
            kill_companion_on_exit: true,
            premain_class: None,
            version: None,
            description: String::new(),
            auto_discovered: true,
            load_kind: "javaagent".to_string(),
            source_feed_id: None,
        };

        // 1. Empty enabled_ir_paths + stale tokens in both mod and instance jvm_extra_args
        let mut inst = sample_instance(
            &tmp,
            "-Dbeatoraja.ir.classpath -Dbeatoraja.ir.classpath=stale/user-ir.jar -Dbeatoraja.ir.classpath.explicit -Dbeatoraja.ir.classpath.explicit=false -Duser.keep=2",
            vec![mod_cfg],
        );
        inst.selected_core_jar = Some("lib/beatoraja-0.9.0.jar".to_string());
        inst.enabled_ir_paths = vec![];

        let empty_args = build_java_args(&inst, &tmp, "lib/beatoraja-0.9.0.jar", "play", None);
        assert_eq!(
            empty_args
                .iter()
                .filter(|a| *a == "-Dbeatoraja.ir.classpath" || a.starts_with("-Dbeatoraja.ir.classpath="))
                .cloned()
                .collect::<Vec<_>>(),
            vec!["-Dbeatoraja.ir.classpath=".to_string()]
        );
        assert_eq!(
            empty_args
                .iter()
                .filter(|a| *a == "-Dbeatoraja.ir.classpath.explicit"
                    || a.starts_with("-Dbeatoraja.ir.classpath.explicit="))
                .cloned()
                .collect::<Vec<_>>(),
            vec!["-Dbeatoraja.ir.classpath.explicit=true".to_string()]
        );
        assert!(empty_args.contains(&"-Dmod.keep=1".to_string()));
        assert!(empty_args.contains(&"-Duser.keep=2".to_string()));

        // 2. Non-empty enabled_ir_paths -> semicolon-joined paths + explicit=true + stale stripped
        inst.enabled_ir_paths = vec!["ir/ir-a.jar".to_string(), "ir/ir-b.jar".to_string()];
        let non_empty_args = build_java_args(&inst, &tmp, "lib/beatoraja-0.9.0.jar", "play", None);
        let expected_ir_prop = format!(
            "-Dbeatoraja.ir.classpath={};{}",
            resolve_path(&tmp, "ir/ir-a.jar").to_string_lossy(),
            resolve_path(&tmp, "ir/ir-b.jar").to_string_lossy()
        );
        assert_eq!(
            non_empty_args
                .iter()
                .filter(|a| *a == "-Dbeatoraja.ir.classpath" || a.starts_with("-Dbeatoraja.ir.classpath="))
                .cloned()
                .collect::<Vec<_>>(),
            vec![expected_ir_prop]
        );
        assert_eq!(
            non_empty_args
                .iter()
                .filter(|a| *a == "-Dbeatoraja.ir.classpath.explicit"
                    || a.starts_with("-Dbeatoraja.ir.classpath.explicit="))
                .cloned()
                .collect::<Vec<_>>(),
            vec!["-Dbeatoraja.ir.classpath.explicit=true".to_string()]
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn build_java_args_skips_javaagent_for_host_mod_spi_and_ir_plugin() {
        let tmp = std::env::temp_dir().join(format!("raja-skip-non-agent-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();
        fs::create_dir_all(tmp.join("mods")).unwrap();
        fs::create_dir_all(tmp.join("mod")).unwrap();
        fs::create_dir_all(tmp.join("ir")).unwrap();
        fs::write(tmp.join("lib/beatoraja-0.9.0.jar"), b"").unwrap();
        fs::write(tmp.join("mods/arena.jar"), b"").unwrap();
        fs::write(tmp.join("mod/songreq.jar"), b"").unwrap();
        fs::write(tmp.join("ir/rice-ir.jar"), b"").unwrap();

        let mk_mod = |id: &str, path: &str, load_kind: &str| ModAgentConfig {
            id: id.to_string(),
            name: id.to_string(),
            jar_path: path.to_string(),
            enabled: true,
            agent_args: String::new(),
            extra_classpath: vec![],
            extra_jvm_args: vec![],
            pre_launch_cmd: String::new(),
            kill_companion_on_exit: false,
            premain_class: None,
            version: Some("1.0.0".to_string()),
            description: String::new(),
            auto_discovered: false,
            load_kind: load_kind.to_string(),
            source_feed_id: Some("official.beatoraja-mods".to_string()),
        };

        let mut inst = sample_instance(
            &tmp,
            "",
            vec![
                mk_mod("beatoraja.arena", "mods/arena.jar", "host-mod-spi"),
                mk_mod("rice.ir", "ir/rice-ir.jar", "ir-plugin"),
                mk_mod("raja.songreq", "mod/songreq.jar", "javaagent"),
            ],
        );
        inst.selected_core_jar = Some("lib/beatoraja-0.9.0.jar".to_string());

        let args = build_java_args(&inst, &tmp, "lib/beatoraja-0.9.0.jar", "play", None);
        let agents: Vec<&str> = args
            .iter()
            .filter(|a| a.starts_with("-javaagent:"))
            .map(|s| s.as_str())
            .collect();

        assert_eq!(agents.len(), 1, "only javaagent mod should emit -javaagent:, got {:?}", agents);
        assert!(agents[0].contains("songreq.jar"), "expected songreq.jar in {:?}", agents);
        assert!(!agents[0].contains("arena.jar"));
        assert!(!agents[0].contains("rice-ir.jar"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn jdk25_runtime_adds_native_access_and_utf8_flags_without_duplicating_overrides() {
        use std::io::Write;
        let tmp = std::env::temp_dir().join(format!("raja-jdk25-flags-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();
        let jar = tmp.join("lib").join("beatoraja-0.9.0.jar");
        let file = fs::File::create(&jar).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file(
            "bms/player/beatoraja/DesktopLauncher.class",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(b"stub").unwrap();
        zip.finish().unwrap();

        let inst = sample_instance(&tmp, "", vec![]);

        let args17 = build_java_args_for_runtime(
            &inst,
            &tmp,
            "lib/beatoraja-0.9.0.jar",
            "play",
            None,
            Path::new("java.exe"),
            "17.0.21.1",
            |_| true,
        )
        .unwrap();
        assert!(args17.contains(&"-Dstdout.encoding=UTF-8".to_string()));
        assert!(args17.contains(&"-Dstderr.encoding=UTF-8".to_string()));
        assert!(!args17.iter().any(|a| a.starts_with("--enable-native-access")));

        let args25 = build_java_args_for_runtime(
            &inst,
            &tmp,
            "lib/beatoraja-0.9.0.jar",
            "play",
            None,
            Path::new("java.exe"),
            "25.0.5.1",
            |_| true,
        )
        .unwrap();
        assert!(args25.contains(&"--enable-native-access=ALL-UNNAMED".to_string()));
        assert!(args25.contains(&"-Dstdout.encoding=UTF-8".to_string()));
        assert!(args25.contains(&"-Dstderr.encoding=UTF-8".to_string()));

        let custom_eq = sample_instance(&tmp, "--enable-native-access=java.base", vec![]);
        let args25_eq = build_java_args_for_runtime(
            &custom_eq,
            &tmp,
            "lib/beatoraja-0.9.0.jar",
            "play",
            None,
            Path::new("java.exe"),
            "25.0.5.1",
            |_| true,
        )
        .unwrap();
        assert_eq!(
            args25_eq
                .iter()
                .filter(|a| a.starts_with("--enable-native-access"))
                .count(),
            1
        );
        assert!(args25_eq.contains(&"--enable-native-access=java.base".to_string()));

        let custom_pair = sample_instance(&tmp, "--enable-native-access ALL-UNNAMED", vec![]);
        let args25_pair = build_java_args_for_runtime(
            &custom_pair,
            &tmp,
            "lib/beatoraja-0.9.0.jar",
            "play",
            None,
            Path::new("java.exe"),
            "25.0.5.1",
            |_| true,
        )
        .unwrap();
        assert_eq!(
            args25_pair
                .iter()
                .filter(|a| *a == "--enable-native-access" || a.starts_with("--enable-native-access="))
                .count(),
            1
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
