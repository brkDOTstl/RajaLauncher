use crate::config::{parse_tolerant_json, restore_extended_keys};
use crate::models::{GameInstance, GameStateEvent, LaunchRequest, LogLineEvent};
use crate::runtime::resolve_java_exe;
use chrono::Local;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use tauri::{AppHandle, Emitter};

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

/// Builds a preview of the launch command (for UI inspection / debugging).
pub fn build_command_preview(
    instance: &GameInstance,
    mode: &str,
    bms_file: Option<&str>,
) -> Result<String, String> {
    let game_dir = Path::new(&instance.game_dir);
    let rt = resolve_java_exe(
        game_dir,
        &instance.runtime_mode,
        instance.custom_java_path.as_deref(),
    )?;
    let core_jar = instance
        .selected_core_jar
        .as_deref()
        .ok_or("No core JAR selected")?;

    let args = build_java_args(instance, game_dir, core_jar, mode, bms_file);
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
        if args.iter().any(|a| a.starts_with(&prefix)) {
            return;
        }
    }
    args.push(prop.to_string());
}

fn build_java_args(
    instance: &GameInstance,
    game_dir: &Path,
    core_jar: &str,
    mode: &str,
    bms_file: Option<&str>,
) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();

    // 1. Enabled Mods / JavaAgents (decoupled from core JAR!)
    let mut extra_cp: Vec<String> = Vec::new();
    for m in &instance.mods {
        if !m.enabled {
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

    // 2. Heap & standard beatoraja JVM properties
    if instance.jvm_max_mem_mb >= 512 {
        args.push(format!("-Xmx{}M", instance.jvm_max_mem_mb));
    }
    push_default_prop_if_absent(&mut args, "-Dsun.java2d.opengl=false");
    push_default_prop_if_absent(&mut args, "-Dawt.useSystemAAFontSettings=on");
    push_default_prop_if_absent(&mut args, "-Dswing.aatext=true");
    push_default_prop_if_absent(&mut args, "-Djava.library.path=.;natives");

    let extra_tokens = split_args(&instance.jvm_extra_args);
    append_jvm_tokens(&mut args, &extra_tokens);

    // 3. Classpath: Core JAR + explicitly enabled IR plugin JARs + Mod extra classpath
    let mut cp_entries = Vec::new();
    cp_entries.push(resolve_path(game_dir, core_jar).to_string_lossy().to_string());

    for ir_rel in &instance.enabled_ir_paths {
        let ir_full = resolve_path(game_dir, ir_rel);
        if ir_full.is_file() {
            let s = ir_full.to_string_lossy().to_string();
            if !cp_entries.contains(&s) {
                cp_entries.push(s);
            }
        }
    }
    for ec in extra_cp {
        if !cp_entries.contains(&ec) {
            cp_entries.push(ec);
        }
    }

    args.push("-cp".to_string());
    args.push(cp_entries.join(";"));

    // 4. Main class
    args.push("bms.player.beatoraja.MainLoader".to_string());

    // 5. Launch mode flags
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

    args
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
    if !resolve_path(&game_dir, &core_jar).is_file() {
        return Err(format!("Core JAR not found: {}", core_jar));
    }

    let rt = resolve_java_exe(
        &game_dir,
        &instance.runtime_mode,
        instance.custom_java_path.as_deref(),
    )?;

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
        emit_log(
            &app,
            "warn",
            "Selected Java runtime does not report JavaFX modules; MainLoader may fail to start.",
        );
    }

    // Config Guard: snapshot `config_sys.json` before launch so stock beatoraja can't strip ED keys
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

    let args = build_java_args(&instance, &game_dir, &core_jar, &req.mode, req.bms_file.as_deref());
    emit_log(
        &app,
        "info",
        format!("Launching {} (mode: {})", core_jar, req.mode),
    );
    emit_log(&app, "info", format!("CMD: \"{}\" {}", rt.java_exe, args.join(" ")));

    let mut cmd = Command::new(&rt.java_exe);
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
        format!("Failed to start Java process: {}", e)
    })?;

    let pid = child.id();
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
}
