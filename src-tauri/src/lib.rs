mod audio;
mod classfile;
mod cli;
mod config;
mod crypto;
mod everything;
mod ir_tester;
mod java_helpers;
mod launcher;
mod mod_feeds;
mod models;
mod plugins;
mod runtime;
mod scanner;
mod skins;
mod songdb;
mod storage;
mod tables;
mod toolbox;
mod updater;

use launcher::{RunningProcessState, SharedProcessState};
use models::{
    CoreJarCapabilities, EverythingStatus, GameInstance, GameScanResult, GameStateEvent,
    IrAccountEntry, IrLoginTestResult, JavaRuntimeInfo, LaunchRequest, LauncherData,
    ModAgentConfig, PlayerConfigPayload, SkinDetailPayload, SkinListItem, SkinPropertyValues,
    SkinSlotConfig, SongDbStats, SongScanSummary, SysConfigPayload, TableEntryInfo,
    TableUpdateBatchResult, TableUpdateCheckResult, ToolboxActionResult, ZgcProbeResult,
};
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

struct AppState {
    data: Mutex<LauncherData>,
    proc_state: SharedProcessState,
    updater_cancel: updater::SharedCancelToken,
    updater_busy: Arc<Mutex<bool>>,
    mod_install_busy: Arc<Mutex<std::collections::HashSet<String>>>,
}

struct ModInstallLockGuard {
    busy: Arc<Mutex<std::collections::HashSet<String>>>,
    instance_id: String,
}

impl Drop for ModInstallLockGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = self.busy.lock() {
            set.remove(&self.instance_id);
        }
    }
}

struct UpdaterLockGuard {
    flag: Arc<Mutex<bool>>,
}

impl Drop for UpdaterLockGuard {
    fn drop(&mut self) {
        if let Ok(mut busy) = self.flag.lock() {
            *busy = false;
        }
    }
}

fn acquire_updater_lock(
    busy_flag: &Arc<Mutex<bool>>,
    proc_state: &SharedProcessState,
) -> Result<UpdaterLockGuard, String> {
    let guard = {
        let mut busy = busy_flag
            .lock()
            .map_err(|_| "Updater lock error".to_string())?;
        if *busy {
            return Err(
                "Another update, rollback, or recovery operation is already in progress."
                    .to_string(),
            );
        }
        *busy = true;
        UpdaterLockGuard {
            flag: Arc::clone(busy_flag),
        }
    };

    let game_running = proc_state
        .lock()
        .map_err(|_| "Process state lock error".to_string())?
        .pid
        .is_some();
    if game_running {
        drop(guard);
        return Err("Cannot modify game files while game is running. Stop the game first.".to_string());
    }

    Ok(guard)
}

#[tauri::command]
fn get_system_locale() -> String {
    sys_locale::get_locale().unwrap_or_else(|| "en-US".to_string())
}

#[tauri::command]
fn get_launcher_data(state: State<AppState>) -> Result<LauncherData, String> {
    let guard = state.data.lock().map_err(|_| "State lock error")?;
    Ok(guard.clone())
}

#[tauri::command]
fn save_launcher_data_cmd(
    state: State<AppState>,
    data: LauncherData,
) -> Result<LauncherData, String> {
    storage::save_launcher_data(&data)?;
    let mut guard = state.data.lock().map_err(|_| "State lock error")?;
    *guard = data.clone();
    Ok(data)
}

#[tauri::command]
fn add_game_instance(
    state: State<AppState>,
    game_dir: String,
    name: Option<String>,
) -> Result<LauncherData, String> {
    let p = Path::new(&game_dir);
    if !p.is_dir() {
        return Err(format!("Directory does not exist: {}", game_dir));
    }
    let mut guard = state.data.lock().map_err(|_| "State lock error")?;
    if let Some(existing) = guard
        .instances
        .iter()
        .find(|i| i.game_dir.eq_ignore_ascii_case(&game_dir))
    {
        guard.active_instance_id = Some(existing.id.clone());
        storage::save_launcher_data(&guard)?;
        return Ok(guard.clone());
    }
    let inst = storage::build_instance_from_dir(p, name);
    guard.active_instance_id = Some(inst.id.clone());
    guard.instances.push(inst);
    storage::save_launcher_data(&guard)?;
    Ok(guard.clone())
}

#[tauri::command]
fn remove_game_instance(
    state: State<AppState>,
    instance_id: String,
) -> Result<LauncherData, String> {
    let mut guard = state.data.lock().map_err(|_| "State lock error")?;
    guard.instances.retain(|i| i.id != instance_id);
    if guard.active_instance_id.as_deref() == Some(instance_id.as_str()) {
        guard.active_instance_id = guard.instances.first().map(|i| i.id.clone());
    }
    storage::save_launcher_data(&guard)?;
    Ok(guard.clone())
}

#[tauri::command]
fn update_game_instance(
    state: State<AppState>,
    instance: GameInstance,
) -> Result<LauncherData, String> {
    let mut guard = state.data.lock().map_err(|_| "State lock error")?;
    if let Some(slot) = guard.instances.iter_mut().find(|i| i.id == instance.id) {
        *slot = instance;
    } else {
        guard.instances.push(instance);
    }
    storage::save_launcher_data(&guard)?;
    Ok(guard.clone())
}

#[tauri::command]
fn scan_instance(state: State<AppState>, instance_id: String) -> Result<GameScanResult, String> {
    let mut guard = state.data.lock().map_err(|_| "State lock error")?;
    let global_custom = guard.global_custom_java_path.clone();
    let inst = guard
        .instances
        .iter_mut()
        .find(|i| i.id == instance_id)
        .ok_or("Instance not found")?;

    storage::merge_discovered_mods(inst);
    let custom_java = inst
        .custom_java_path
        .as_deref()
        .or(global_custom.as_deref());
    let scan = scanner::scan_game_directory(
        Path::new(&inst.game_dir),
        &inst.extra_ir_dirs,
        custom_java,
    );
    let _ = storage::save_launcher_data(&guard);
    Ok(scan)
}

#[tauri::command]
fn inspect_mod_jar(jar_path: String, game_dir: String) -> Result<ModAgentConfig, String> {
    let p = Path::new(&jar_path);
    if !p.is_file() {
        return Err(format!("JAR file not found: {}", jar_path));
    }
    let manifest = scanner::read_jar_manifest(p).unwrap_or_default();
    let premain = manifest.get("Premain-Class").cloned();
    let name = manifest
        .get("Implementation-Title")
        .cloned()
        .unwrap_or_else(|| {
            p.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Custom Mod".to_string())
        });
    let version = manifest.get("Implementation-Version").cloned();

    let gd = Path::new(&game_dir);
    let stored_path = p
        .strip_prefix(gd)
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| jar_path.replace('\\', "/"));

    Ok(ModAgentConfig {
        id: format!("custom:{}", uuid::Uuid::new_v4()),
        name,
        jar_path: stored_path,
        enabled: true,
        agent_args: String::new(),
        extra_classpath: Vec::new(),
        extra_jvm_args: Vec::new(),
        pre_launch_cmd: String::new(),
        kill_companion_on_exit: true,
        premain_class: premain.clone(),
        version,
        description: premain
            .map(|c| format!("Premain: {}", c))
            .unwrap_or_else(|| "Custom JavaAgent JAR".to_string()),
        auto_discovered: false,
        load_kind: "javaagent".to_string(),
        source_feed_id: None,
    })
}

#[tauri::command]
fn inspect_java_path(path: String) -> JavaRuntimeInfo {
    runtime::inspect_custom_java(&path)
}

#[tauri::command]
fn inspect_core_capabilities_cmd(
    game_dir: String,
    selected_core_jar: String,
) -> CoreJarCapabilities {
    let trimmed = selected_core_jar.trim();
    if trimmed.is_empty() {
        return CoreJarCapabilities::default();
    }
    let core_path = Path::new(trimmed);
    let full = if core_path.is_absolute() {
        core_path.to_path_buf()
    } else {
        let gd = game_dir.trim();
        if gd.is_empty() {
            return CoreJarCapabilities::default();
        }
        Path::new(gd).join(core_path)
    };
    if !full.is_file() {
        return CoreJarCapabilities::default();
    }
    scanner::inspect_core_jar_capabilities(&full)
}

#[tauri::command]
async fn probe_instance_zgc_support(
    game_dir: String,
    runtime_mode: String,
    custom_java_path: Option<String>,
    selected_core_jar: Option<String>,
) -> Result<ZgcProbeResult, String> {
    tokio::task::spawn_blocking(move || {
        let gd = Path::new(&game_dir);
        let rt = if let Some(core_rel) = selected_core_jar
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let core_path = Path::new(core_rel);
            let core_full = if core_path.is_absolute() {
                core_path.to_path_buf()
            } else {
                gd.join(core_path)
            };
            let target = scanner::inspect_core_launch_target(&core_full, "play");
            runtime::resolve_compatible_java_exe(
                gd,
                &runtime_mode,
                custom_java_path.as_deref(),
                &target,
            )?
            .runtime
        } else {
            runtime::resolve_java_exe(gd, &runtime_mode, custom_java_path.as_deref())?
        };
        let supported = runtime::probe_zgc_support(Path::new(&rt.java_exe));
        let reason = if supported {
            None
        } else {
            Some(format!(
                "Selected Java runtime ({}) does not support -XX:+UseZGC. Choose Java 15+ or another GC preset.",
                rt.version
            ))
        };
        Ok(ZgcProbeResult {
            supported,
            java_exe: rt.java_exe,
            version: rt.version,
            reason,
        })
    })
    .await
    .map_err(|e| format!("ZGC probe task failed: {}", e))?
}

#[tauri::command]
fn read_sys_config_cmd(game_dir: String) -> Result<SysConfigPayload, String> {
    config::read_sys_config(Path::new(&game_dir))
}

#[tauri::command]
fn save_sys_config_cmd(game_dir: String, patch: Value) -> Result<SysConfigPayload, String> {
    config::save_sys_config(Path::new(&game_dir), patch)
}

#[tauri::command]
fn restore_sys_config_bak(game_dir: String) -> Result<usize, String> {
    config::restore_from_bak(Path::new(&game_dir))
}

#[tauri::command]
fn read_player_config_cmd(
    game_dir: String,
    player_id: String,
) -> Result<PlayerConfigPayload, String> {
    config::read_player_config(Path::new(&game_dir), &player_id)
}

#[tauri::command]
fn save_player_config_cmd(
    game_dir: String,
    player_id: String,
    patch: Value,
) -> Result<PlayerConfigPayload, String> {
    config::save_player_config_patch(Path::new(&game_dir), &player_id, patch)
}

#[tauri::command]
fn save_ir_accounts_cmd(
    game_dir: String,
    player_id: String,
    accounts: Vec<IrAccountEntry>,
) -> Result<PlayerConfigPayload, String> {
    config::save_ir_accounts(Path::new(&game_dir), &player_id, accounts)
}

#[tauri::command]
fn list_audio_devices_cmd() -> Vec<String> {
    audio::list_audio_output_devices()
}

#[tauri::command]
async fn get_command_preview(
    state: State<'_, AppState>,
    instance_id: String,
    mode: String,
    bms_file: Option<String>,
) -> Result<String, String> {
    let inst = {
        let guard = state.data.lock().map_err(|_| "State lock error")?;
        guard
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .cloned()
            .ok_or("Instance not found")?
    };
    tokio::task::spawn_blocking(move || {
        launcher::build_command_preview(&inst, &mode, bms_file.as_deref())
    })
    .await
    .map_err(|e| format!("Command preview task failed: {}", e))?
}

#[tauri::command]
fn launch_game_cmd(
    app: AppHandle,
    state: State<AppState>,
    req: LaunchRequest,
) -> Result<u32, String> {
    let _busy_guard = {
        let busy = state
            .updater_busy
            .lock()
            .map_err(|_| "Updater lock error".to_string())?;
        if *busy {
            return Err(
                "Cannot launch game while an update, rollback, or recovery is in progress."
                    .to_string(),
            );
        }
        busy
    };
    let inst = {
        let guard = state.data.lock().map_err(|_| "State lock error")?;
        guard
            .instances
            .iter()
            .find(|i| i.id == req.instance_id)
            .cloned()
            .ok_or("Instance not found")?
    };
    launcher::launch_game(app, state.proc_state.clone(), inst, req)
}

#[tauri::command]
fn stop_game_cmd(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    launcher::stop_game(&app, &state.proc_state)
}

#[tauri::command]
fn get_game_state(state: State<AppState>) -> Result<GameStateEvent, String> {
    let guard = state
        .proc_state
        .lock()
        .map_err(|_| "Process state lock error")?;
    Ok(GameStateEvent {
        running: guard.pid.is_some(),
        pid: guard.pid,
        core_jar: guard.core_jar.clone(),
        mode: guard.mode.clone(),
        message: None,
    })
}

#[tauri::command]
async fn test_ir_login_cmd(
    state: State<'_, AppState>,
    instance_id: String,
    ir_jar_rel: Option<String>,
    ir_name: String,
    ir_class: Option<String>,
    userid: String,
    password: String,
    player_name: String,
) -> Result<IrLoginTestResult, String> {
    let (game_dir, core_jar, rt_mode, custom_java) = {
        let guard = state.data.lock().map_err(|_| "State lock error")?;
        let inst = guard
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .ok_or("Instance not found")?;
        (
            inst.game_dir.clone(),
            inst.selected_core_jar
                .clone()
                .ok_or("No core JAR selected")?,
            inst.runtime_mode.clone(),
            inst.custom_java_path
                .clone()
                .or_else(|| guard.global_custom_java_path.clone()),
        )
    };

    tokio::task::spawn_blocking(move || {
        let gd = Path::new(&game_dir);
        let rt = runtime::resolve_java_exe(gd, &rt_mode, custom_java.as_deref())?;
        ir_tester::test_ir_login(
            &rt.java_exe,
            gd,
            &core_jar,
            ir_jar_rel.as_deref(),
            &ir_name,
            ir_class.as_deref(),
            &userid,
            &password,
            &player_name,
        )
    })
    .await
    .map_err(|e| format!("IR login test task failed: {}", e))?
}

// === Difficulty Table Commands ===

#[tauri::command]
fn inspect_tables_cmd(
    game_dir: String,
    table_dir: Option<String>,
    table_urls: Vec<String>,
) -> Vec<TableEntryInfo> {
    let td = table_dir.unwrap_or_else(|| "table".to_string());
    tables::inspect_tables(Path::new(&game_dir), &td, &table_urls)
}

#[tauri::command]
async fn check_table_updates_cmd(
    game_dir: String,
    table_dir: Option<String>,
    urls: Vec<String>,
) -> Result<Vec<TableUpdateCheckResult>, String> {
    let td = table_dir.unwrap_or_else(|| "table".to_string());
    tables::check_table_updates(Path::new(&game_dir), &td, urls).await
}

#[tauri::command]
async fn update_tables_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    instance_id: String,
    table_dir: Option<String>,
    urls: Vec<String>,
    new_only: bool,
) -> Result<TableUpdateBatchResult, String> {
    let (game_dir, core_jar, rt_mode, custom_java) = {
        let guard = state.data.lock().map_err(|_| "State lock error")?;
        let inst = guard
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .ok_or("Instance not found")?;
        (
            inst.game_dir.clone(),
            inst.selected_core_jar.clone(),
            inst.runtime_mode.clone(),
            inst.custom_java_path
                .clone()
                .or_else(|| guard.global_custom_java_path.clone()),
        )
    };
    let td = table_dir.unwrap_or_else(|| "table".to_string());
    let gd = std::path::PathBuf::from(&game_dir);
    let java_fallback = core_jar.and_then(|cj| {
        runtime::resolve_java_exe(&gd, &rt_mode, custom_java.as_deref())
            .ok()
            .map(|rt| (rt.java_exe, cj))
    });
    tables::update_tables(&app, &gd, &td, urls, new_only, java_fallback).await
}

// === Everything & Turbo SongDB Commands ===

#[tauri::command]
fn get_everything_status_cmd() -> EverythingStatus {
    everything::get_everything_status()
}

#[tauri::command]
async fn start_bundled_everything_cmd(bms_roots: Vec<String>) -> Result<EverythingStatus, String> {
    tokio::task::spawn_blocking(move || everything::ensure_bundled_everything(&bms_roots))
        .await
        .map_err(|e| format!("Everything task error: {}", e))?
}

#[tauri::command]
fn stop_bundled_everything_cmd() -> EverythingStatus {
    everything::stop_bundled_everything();
    everything::get_everything_status()
}

#[tauri::command]
fn get_songdb_stats_cmd(game_dir: String, bms_roots: Vec<String>) -> SongDbStats {
    songdb::get_songdb_stats(Path::new(&game_dir), &bms_roots)
}

#[tauri::command]
async fn scan_song_library_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    instance_id: String,
    bms_roots: Vec<String>,
    target_root: Option<String>,
    mode: String,
) -> Result<SongScanSummary, String> {
    let (game_dir, core_jar, rt_mode, custom_java) = {
        let guard = state.data.lock().map_err(|_| "State lock error")?;
        let inst = guard
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .ok_or("Instance not found")?;
        (
            inst.game_dir.clone(),
            inst.selected_core_jar
                .clone()
                .ok_or("No core JAR selected")?,
            inst.runtime_mode.clone(),
            inst.custom_java_path
                .clone()
                .or_else(|| guard.global_custom_java_path.clone()),
        )
    };

    tokio::task::spawn_blocking(move || {
        let gd = Path::new(&game_dir);
        let rt = runtime::resolve_java_exe(gd, &rt_mode, custom_java.as_deref())?;
        songdb::scan_song_library(
            &app,
            &rt.java_exe,
            gd,
            &core_jar,
            &bms_roots,
            target_root.as_deref(),
            &mode,
        )
    })
    .await
    .map_err(|e| format!("Song library scan task failed: {}", e))?
}

#[tauri::command]
async fn import_song_pack_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    instance_id: String,
    bms_roots: Vec<String>,
    zip_path: String,
    target_root: String,
) -> Result<SongScanSummary, String> {
    let (game_dir, core_jar, rt_mode, custom_java) = {
        let guard = state.data.lock().map_err(|_| "State lock error")?;
        let inst = guard
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .ok_or("Instance not found")?;
        (
            inst.game_dir.clone(),
            inst.selected_core_jar
                .clone()
                .ok_or("No core JAR selected")?,
            inst.runtime_mode.clone(),
            inst.custom_java_path
                .clone()
                .or_else(|| guard.global_custom_java_path.clone()),
        )
    };

    tokio::task::spawn_blocking(move || {
        let gd = Path::new(&game_dir);
        let rt = runtime::resolve_java_exe(gd, &rt_mode, custom_java.as_deref())?;
        songdb::import_song_pack_zip(
            &app,
            &rt.java_exe,
            gd,
            &core_jar,
            &bms_roots,
            Path::new(&zip_path),
            Path::new(&target_root),
        )
    })
    .await
    .map_err(|e| format!("Song pack import task failed: {}", e))?
}

// === Skin Configurator & Live Preview Commands ===

#[tauri::command]
async fn scan_all_skins_cmd(
    state: State<'_, AppState>,
    instance_id: String,
    skin_dir: Option<String>,
) -> Result<Vec<SkinListItem>, String> {
    let (game_dir, core_jar, rt_mode, custom_java) = {
        let guard = state.data.lock().map_err(|_| "State lock error")?;
        let inst = guard
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .ok_or("Instance not found")?;
        (
            inst.game_dir.clone(),
            inst.selected_core_jar
                .clone()
                .ok_or("No core JAR selected")?,
            inst.runtime_mode.clone(),
            inst.custom_java_path
                .clone()
                .or_else(|| guard.global_custom_java_path.clone()),
        )
    };
    let sd = skin_dir.unwrap_or_else(|| "skin".to_string());
    tokio::task::spawn_blocking(move || {
        let gd = Path::new(&game_dir);
        let rt = runtime::resolve_java_exe(gd, &rt_mode, custom_java.as_deref())?;
        skins::scan_all_skins(&rt.java_exe, gd, &core_jar, &sd)
    })
    .await
    .map_err(|e| format!("Skin scan task failed: {}", e))?
}

#[tauri::command]
async fn inspect_skin_detail_cmd(
    state: State<'_, AppState>,
    instance_id: String,
    skin_rel_path: String,
    properties: Option<SkinPropertyValues>,
) -> Result<SkinDetailPayload, String> {
    let (game_dir, core_jar, rt_mode, custom_java) = {
        let guard = state.data.lock().map_err(|_| "State lock error")?;
        let inst = guard
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .ok_or("Instance not found")?;
        (
            inst.game_dir.clone(),
            inst.selected_core_jar
                .clone()
                .ok_or("No core JAR selected")?,
            inst.runtime_mode.clone(),
            inst.custom_java_path
                .clone()
                .or_else(|| guard.global_custom_java_path.clone()),
        )
    };
    tokio::task::spawn_blocking(move || {
        let gd = Path::new(&game_dir);
        let rt = runtime::resolve_java_exe(gd, &rt_mode, custom_java.as_deref())?;
        skins::inspect_skin_detail(
            &rt.java_exe,
            gd,
            &core_jar,
            &skin_rel_path,
            properties.as_ref(),
        )
    })
    .await
    .map_err(|e| format!("Skin inspect task failed: {}", e))?
}

#[tauri::command]
fn read_skin_asset_cmd(game_dir: String, asset_path: String) -> Result<String, String> {
    skins::read_skin_asset_data_url(Path::new(&game_dir), &asset_path)
}

#[tauri::command]
fn resolve_skin_source_override_cmd(
    game_dir: String,
    skin_rel_path: String,
    source_pattern: String,
    custom_file_pattern: String,
    selected_file_name: String,
) -> Option<String> {
    skins::resolve_overridden_source_path(
        Path::new(&game_dir),
        &skin_rel_path,
        &source_pattern,
        &custom_file_pattern,
        &selected_file_name,
    )
}

#[tauri::command]
fn read_player_skins_cmd(game_dir: String, player_id: String) -> Result<Vec<SkinSlotConfig>, String> {
    skins::read_player_skins(Path::new(&game_dir), &player_id)
}

#[tauri::command]
fn save_player_skin_slot_cmd(
    game_dir: String,
    player_id: String,
    slot_config: SkinSlotConfig,
) -> Result<Vec<SkinSlotConfig>, String> {
    skins::save_player_skin_slot(Path::new(&game_dir), &player_id, slot_config)
}

#[tauri::command]
fn lookup_skin_history_cmd(
    game_dir: String,
    player_id: String,
    skin_path: String,
) -> Result<Option<SkinPropertyValues>, String> {
    skins::lookup_skin_history(Path::new(&game_dir), &player_id, &skin_path)
}

// === Toolbox Commands ===

#[tauri::command]
fn backup_score_db_cmd(game_dir: String, player_id: String) -> Result<ToolboxActionResult, String> {
    toolbox::backup_score_db(Path::new(&game_dir), &player_id)
}

#[tauri::command]
fn clean_lock_files_cmd(game_dir: String) -> Result<ToolboxActionResult, String> {
    toolbox::clean_lock_files(Path::new(&game_dir))
}

#[tauri::command]
fn list_log_files_cmd(game_dir: String) -> Vec<String> {
    toolbox::list_log_files(Path::new(&game_dir))
}

#[tauri::command]
fn read_game_log_file_cmd(game_dir: String, file_name: String) -> Result<String, String> {
    toolbox::read_game_log_file(Path::new(&game_dir), &file_name)
}

#[tauri::command]
fn path_exists(path: String) -> bool {
    Path::new(&path).exists()
}

// === Generic Plugin UI Host Commands ===

fn resolve_instance_and_plugin(
    state: &State<'_, AppState>,
    instance_id: &str,
    mod_id: &str,
) -> Result<(GameInstance, plugins::ResolvedPlugin), String> {
    let guard = state.data.lock().map_err(|_| "State lock error")?;
    let inst = guard
        .instances
        .iter()
        .find(|i| i.id == instance_id)
        .cloned()
        .ok_or_else(|| "Instance not found".to_string())?;
    let resolved = plugins::resolve_plugin_for_mod(&inst, mod_id)?;
    Ok((inst, resolved))
}

#[tauri::command]
fn list_plugin_uis(
    state: State<AppState>,
    instance_id: String,
) -> Result<Vec<plugins::PluginUiDescriptor>, String> {
    let inst = {
        let guard = state.data.lock().map_err(|_| "State lock error")?;
        guard
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .cloned()
            .ok_or_else(|| "Instance not found".to_string())?
    };
    Ok(plugins::list_plugin_uis_for_instance(&inst))
}

#[tauri::command]
fn plugin_get_context(
    state: State<AppState>,
    instance_id: String,
    mod_id: String,
) -> Result<plugins::PluginContextPayload, String> {
    let (inst, resolved) = resolve_instance_and_plugin(&state, &instance_id, &mod_id)?;
    let running = state
        .proc_state
        .lock()
        .map(|p| p.pid.is_some())
        .unwrap_or(false);
    Ok(plugins::build_plugin_context(&inst, &resolved, running))
}

#[tauri::command]
fn plugin_read_data_file(
    state: State<AppState>,
    instance_id: String,
    mod_id: String,
    rel_path: String,
) -> Result<Option<String>, String> {
    let (_, resolved) = resolve_instance_and_plugin(&state, &instance_id, &mod_id)?;
    plugins::ensure_permission(&resolved.descriptor, "plugin-data")?;
    plugins::read_plugin_data_file(&resolved.plugin_dir, &rel_path)
}

#[tauri::command]
fn plugin_write_data_file(
    state: State<AppState>,
    instance_id: String,
    mod_id: String,
    rel_path: String,
    content: String,
) -> Result<(), String> {
    let (_, resolved) = resolve_instance_and_plugin(&state, &instance_id, &mod_id)?;
    plugins::ensure_permission(&resolved.descriptor, "plugin-data")?;
    plugins::write_plugin_data_file(&resolved.plugin_dir, &rel_path, &content)
}

#[tauri::command]
fn plugin_list_local_tables(
    state: State<AppState>,
    instance_id: String,
    mod_id: String,
) -> Result<Vec<plugins::LocalTableInfo>, String> {
    let (_, resolved) = resolve_instance_and_plugin(&state, &instance_id, &mod_id)?;
    plugins::ensure_permission(&resolved.descriptor, "tables")?;
    Ok(plugins::read_local_tables(&resolved.game_dir))
}

#[tauri::command]
async fn plugin_http_request(
    state: State<'_, AppState>,
    instance_id: String,
    mod_id: String,
    req: plugins::PluginHttpRequest,
) -> Result<plugins::PluginHttpResponse, String> {
    let (_, resolved) = resolve_instance_and_plugin(&state, &instance_id, &mod_id)?;
    plugins::ensure_permission(&resolved.descriptor, "http-local")?;
    plugins::execute_local_http_request(req).await
}

#[tauri::command]
fn plugin_set_mod_enabled(
    state: State<AppState>,
    instance_id: String,
    mod_id: String,
    enabled: bool,
) -> Result<LauncherData, String> {
    let mut guard = state.data.lock().map_err(|_| "State lock error")?;
    let inst = guard
        .instances
        .iter_mut()
        .find(|i| i.id == instance_id)
        .ok_or_else(|| "Instance not found".to_string())?;
    let m = inst
        .mods
        .iter_mut()
        .find(|m| m.id == mod_id)
        .ok_or_else(|| format!("Mod not found: {}", mod_id))?;
    m.enabled = enabled;
    storage::save_launcher_data(&guard)?;
    Ok(guard.clone())
}

// === Enhanced & Launcher Self-Update Commands ===

#[tauri::command]
fn list_mod_feeds_cmd(state: State<AppState>) -> Vec<models::ModFeedSource> {
    let data = state.data.lock().unwrap();
    mod_feeds::effective_feeds(&data)
}

#[tauri::command]
fn add_mod_feed_cmd(
    url: String,
    name: Option<String>,
    state: State<AppState>,
) -> Result<Vec<models::ModFeedSource>, String> {
    let parsed = mod_feeds::validate_https_url(&url)?;
    let norm = parsed.to_string();
    if norm.eq_ignore_ascii_case(mod_feeds::OFFICIAL_MOD_FEED_URL) {
        return Err("The official Beatoraja-Mods feed is already built in.".to_string());
    }
    let mut data = state.data.lock().unwrap();
    if data.mod_feeds.iter().any(|f| f.url.eq_ignore_ascii_case(&norm)) {
        return Err("This MOD feed URL is already added.".to_string());
    }
    let id = format!("custom.{}", &mod_feeds::sha256_hex(norm.as_bytes())[..12]);
    let display = name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| mod_feeds::extract_host(&norm))
        .unwrap_or_else(|| "Custom Feed".to_string());
    data.mod_feeds.push(models::ModFeedSource {
        id,
        name: display,
        url: norm,
        enabled: true,
        trust: "third_party".to_string(),
    });
    storage::save_launcher_data(&data)?;
    Ok(mod_feeds::effective_feeds(&data))
}

#[tauri::command]
fn remove_mod_feed_cmd(
    feed_id: String,
    state: State<AppState>,
) -> Result<Vec<models::ModFeedSource>, String> {
    if feed_id == mod_feeds::OFFICIAL_MOD_FEED_ID {
        return Err("The built-in official feed cannot be removed.".to_string());
    }
    let mut data = state.data.lock().unwrap();
    data.mod_feeds.retain(|f| f.id != feed_id);
    storage::save_launcher_data(&data)?;
    Ok(mod_feeds::effective_feeds(&data))
}

#[tauri::command]
fn toggle_mod_feed_cmd(
    feed_id: String,
    enabled: bool,
    state: State<AppState>,
) -> Result<Vec<models::ModFeedSource>, String> {
    if feed_id == mod_feeds::OFFICIAL_MOD_FEED_ID {
        return Err("The built-in official feed stays enabled.".to_string());
    }
    let mut data = state.data.lock().unwrap();
    let Some(feed) = data.mod_feeds.iter_mut().find(|f| f.id == feed_id) else {
        return Err("Feed not found.".to_string());
    };
    feed.enabled = enabled;
    storage::save_launcher_data(&data)?;
    Ok(mod_feeds::effective_feeds(&data))
}

#[tauri::command]
async fn check_mod_updates_cmd(
    instance_id: String,
    state: State<'_, AppState>,
) -> Result<models::ModFeedsCheckResult, String> {
    let (data_snap, inst_snap) = {
        let data = state.data.lock().unwrap();
        let inst = data
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .cloned()
            .ok_or_else(|| "Instance not found.".to_string())?;
        (data.clone(), inst)
    };
    Ok(mod_feeds::check_all_mod_feeds(&data_snap, &inst_snap).await)
}

#[tauri::command]
async fn install_mod_from_feed_cmd(
    instance_id: String,
    feed_id: String,
    mod_id: String,
    state: State<'_, AppState>,
) -> Result<models::ModInstallResult, String> {
    if state.proc_state.lock().unwrap().pid.is_some() {
        return Err("Cannot modify MOD files while game is running. Stop the game first.".to_string());
    }
    let _install_guard = {
        let mut busy = state.mod_install_busy.lock().unwrap();
        if !busy.insert(instance_id.clone()) {
            return Err("Another MOD installation is already running for this instance.".to_string());
        }
        ModInstallLockGuard {
            busy: Arc::clone(&state.mod_install_busy),
            instance_id: instance_id.clone(),
        }
    };
    let (source, mut inst_snap) = {
        let data = state.data.lock().unwrap();
        let source = mod_feeds::effective_feeds(&data)
            .into_iter()
            .find(|f| f.id == feed_id && f.enabled)
            .ok_or_else(|| "MOD feed not found or disabled.".to_string())?;
        let inst = data
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .cloned()
            .ok_or_else(|| "Instance not found.".to_string())?;
        (source, inst)
    };
    let (doc_res, _, _) = mod_feeds::fetch_feed_document(&source).await;
    let doc = doc_res?;
    let entry = doc
        .mods
        .into_iter()
        .find(|m| m.id == mod_id)
        .ok_or_else(|| format!("MOD '{}' not found in feed '{}'.", mod_id, source.id))?;
    let prev_mod_ids: Vec<String> = inst_snap.mods.iter().map(|m| m.id.clone()).collect();
    let res = mod_feeds::download_and_install_mod(&source, &entry, &mut inst_snap).await?;
    {
        let next_mod_ids: std::collections::HashSet<&str> =
            inst_snap.mods.iter().map(|m| m.id.as_str()).collect();
        let adopted_prev_id = prev_mod_ids
            .iter()
            .find(|old_id| !next_mod_ids.contains(old_id.as_str()))
            .cloned();
        let mut data = state.data.lock().unwrap();
        if let Some(target) = data.instances.iter_mut().find(|i| i.id == instance_id) {
            if let Some(updated_mod) = inst_snap.mods.iter().find(|m| m.id == res.mod_id).cloned() {
                if let Some(existing) = target.mods.iter_mut().find(|m| m.id == res.mod_id) {
                    *existing = updated_mod;
                } else if let Some(ref old_id) = adopted_prev_id {
                    if let Some(adopted) = target.mods.iter_mut().find(|m| &m.id == old_id) {
                        *adopted = updated_mod;
                    } else {
                        target.mods.push(updated_mod);
                    }
                } else if let Some(by_path) = target.mods.iter_mut().find(|m| {
                    m.jar_path
                        .replace('\\', "/")
                        .eq_ignore_ascii_case(&updated_mod.jar_path.replace('\\', "/"))
                }) {
                    *by_path = updated_mod;
                } else {
                    target.mods.push(updated_mod);
                }
            }
            storage::save_launcher_data(&data)?;
        }
    }
    Ok(res)
}

#[tauri::command]
fn set_spi_mod_enabled_cmd(
    instance_id: String,
    mod_id: String,
    enabled: bool,
    state: State<AppState>,
) -> Result<GameInstance, String> {
    if state.proc_state.lock().unwrap().pid.is_some() {
        return Err("Cannot toggle Host Mod SPI JAR while game is running. Stop the game first.".to_string());
    }
    let mut data = state.data.lock().unwrap();
    let Some(target) = data.instances.iter_mut().find(|i| i.id == instance_id) else {
        return Err("Instance not found.".to_string());
    };
    mod_feeds::set_spi_mod_enabled(target, &mod_id, enabled)?;
    let updated = target.clone();
    storage::save_launcher_data(&data)?;
    Ok(updated)
}

#[tauri::command]
fn get_launcher_version_cmd() -> String {
    updater::get_launcher_version()
}

#[tauri::command]
fn get_enhanced_install_state_cmd(
    game_dir: String,
) -> Result<Option<updater::InstalledEnhancedState>, String> {
    updater::get_enhanced_install_state(Path::new(&game_dir))
}

#[tauri::command]
async fn check_enhanced_update_cmd(
    game_dir: Option<String>,
    include_prerelease: bool,
    force_refresh: Option<bool>,
) -> Result<updater::EnhancedUpdateCheckResult, String> {
    updater::check_enhanced_update(
        game_dir.as_deref().map(Path::new),
        include_prerelease,
        force_refresh.unwrap_or(false),
    )
    .await
}

#[tauri::command]
async fn check_bundled_runtime_status_cmd(
    game_dir: Option<String>,
    selected_core_jar: Option<String>,
    include_prerelease: bool,
    force_refresh: Option<bool>,
) -> Result<updater::BundledRuntimeStatusResult, String> {
    updater::check_bundled_runtime_status(
        game_dir.as_deref().map(Path::new),
        selected_core_jar.as_deref(),
        include_prerelease,
        force_refresh.unwrap_or(false),
    )
    .await
}

#[tauri::command]
async fn install_bundled_runtime_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    game_dir: Option<String>,
    selected_core_jar: Option<String>,
    manifest: updater::EnhancedManifest,
    runtime_asset_url: String,
    mirror_base_url: Option<String>,
    allow_update_existing: bool,
) -> Result<updater::StandaloneRuntimeInstallResult, String> {
    let _upd_guard = acquire_updater_lock(&state.updater_busy, &state.proc_state)?;
    let cancel_token = state.updater_cancel.clone();
    cancel_token.store(false, Ordering::SeqCst);

    let proc_state_for_check = state.proc_state.clone();
    let app_for_events = app.clone();
    updater::install_bundled_runtime(
        game_dir.as_deref().map(Path::new),
        selected_core_jar.as_deref(),
        &manifest,
        &runtime_asset_url,
        mirror_base_url.as_deref(),
        allow_update_existing,
        &cancel_token,
        move || {
            proc_state_for_check
                .lock()
                .map(|p| p.pid.is_some())
                .unwrap_or(false)
        },
        move |evt| {
            let _ = app_for_events.emit("updater-progress", evt.clone());
        },
    )
    .await
}

#[tauri::command]
fn plan_enhanced_update_cmd(
    game_dir: String,
    manifest: updater::EnhancedManifest,
) -> Result<updater::EnhancedUpdatePlan, String> {
    updater::plan_enhanced_install_or_update(Path::new(&game_dir), &manifest)
}

#[tauri::command]
async fn apply_enhanced_update_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    game_dir: String,
    manifest: updater::EnhancedManifest,
    asset_urls: updater::EnhancedAssetUrls,
    allow_in_place_adopt: bool,
    allow_modified_overwrite: bool,
    mirror_base_url: Option<String>,
    custom_instance_name: Option<String>,
    target_instance_id: Option<String>,
    bind_enhanced_core: Option<bool>,
) -> Result<updater::EnhancedApplyResult, String> {
    let _upd_guard = acquire_updater_lock(&state.updater_busy, &state.proc_state)?;
    let bind_core = bind_enhanced_core.unwrap_or(false);
    let core_jar = manifest.resolved_core_jar_path();
    let mut launcher_data_copy = state
        .data
        .lock()
        .map_err(|_| "State lock error".to_string())?
        .clone();
    updater::ensure_instance_channel_allows_apply(
        &launcher_data_copy,
        Path::new(&game_dir),
        target_instance_id.as_deref(),
        &manifest.channel,
    )?;

    let cancel_token = state.updater_cancel.clone();
    cancel_token.store(false, Ordering::SeqCst);

    let proc_state_for_check = state.proc_state.clone();
    let app_for_events = app.clone();
    let mut result = updater::apply_enhanced_install_or_update_with_process_check(
        Path::new(&game_dir),
        &manifest,
        &asset_urls,
        updater::ApplyEnhancedOptions {
            allow_in_place_adopt,
            allow_modified_overwrite,
            mirror_base_url,
            custom_instance_name: custom_instance_name.clone(),
            target_instance_id: target_instance_id.clone(),
            bind_enhanced_core: bind_core,
        },
        &cancel_token,
        move || {
            proc_state_for_check
                .lock()
                .map(|p| p.pid.is_some())
                .unwrap_or(false)
        },
        &mut launcher_data_copy,
        &updater::EndpointConfig::official(),
        move |evt| {
            let _ = app_for_events.emit("updater-progress", evt.clone());
        },
    )
    .await?;

    let mut guard = state.data.lock().map_err(|_| "State lock error")?;
    let updated_inst = updater::upsert_enhanced_instance(
        &mut guard,
        Path::new(&game_dir),
        custom_instance_name,
        &core_jar,
        target_instance_id.as_deref(),
        bind_core,
    );
    storage::save_launcher_data(&guard)?;
    result.instance = updated_inst;
    result.launcher_data = guard.clone();
    Ok(result)
}

#[tauri::command]
fn set_instance_update_channel_cmd(
    state: State<AppState>,
    instance_id: String,
    channel: String,
) -> Result<LauncherData, String> {
    let normalized = updater::normalize_instance_update_channel(&channel)?;
    let mut guard = state.data.lock().map_err(|_| "State lock error".to_string())?;
    let Some(inst) = guard.instances.iter_mut().find(|i| i.id == instance_id) else {
        return Err(format!("Instance '{}' not found", instance_id));
    };
    inst.update_channel = normalized.to_string();
    storage::save_launcher_data(&guard)?;
    Ok(guard.clone())
}

#[tauri::command]
fn save_update_mirror_url_cmd(
    state: State<AppState>,
    mirror_base_url: Option<String>,
) -> Result<Option<String>, String> {
    let cleaned = match mirror_base_url.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => {
            updater::validate_mirror_base_url(raw, false)?;
            Some(raw.to_string())
        }
    };
    let mut guard = state.data.lock().map_err(|_| "State lock error".to_string())?;
    guard.update_mirror_base_url = cleaned.clone();
    storage::save_launcher_data(&guard)?;
    Ok(cleaned)
}

#[tauri::command]
fn inspect_offline_enhanced_bundle_cmd(
    bundle_dir: String,
    game_dir: String,
) -> Result<updater::OfflineEnhancedInspectResult, String> {
    updater::inspect_offline_enhanced_bundle(Path::new(&bundle_dir), Path::new(&game_dir))
}

#[tauri::command]
async fn apply_offline_enhanced_bundle_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    bundle_dir: String,
    game_dir: String,
    allow_in_place_adopt: bool,
    allow_modified_overwrite: bool,
    custom_instance_name: Option<String>,
    target_instance_id: Option<String>,
    bind_enhanced_core: Option<bool>,
) -> Result<updater::EnhancedApplyResult, String> {
    let _upd_guard = acquire_updater_lock(&state.updater_busy, &state.proc_state)?;
    let bind_core = bind_enhanced_core.unwrap_or(false);
    let offline_manifest = updater::read_offline_manifest(Path::new(&bundle_dir))?;
    let mut launcher_data_copy = state
        .data
        .lock()
        .map_err(|_| "State lock error".to_string())?
        .clone();
    updater::ensure_instance_channel_allows_apply(
        &launcher_data_copy,
        Path::new(&game_dir),
        target_instance_id.as_deref(),
        &offline_manifest.channel,
    )?;

    let cancel_token = state.updater_cancel.clone();
    cancel_token.store(false, Ordering::SeqCst);

    let proc_state_for_check = state.proc_state.clone();
    let app_for_events = app.clone();
    let mut result = updater::apply_offline_enhanced_bundle_with_process_check(
        Path::new(&bundle_dir),
        Path::new(&game_dir),
        updater::ApplyEnhancedOptions {
            allow_in_place_adopt,
            allow_modified_overwrite,
            mirror_base_url: None,
            custom_instance_name: custom_instance_name.clone(),
            target_instance_id: target_instance_id.clone(),
            bind_enhanced_core: bind_core,
        },
        &cancel_token,
        move || {
            proc_state_for_check
                .lock()
                .map(|p| p.pid.is_some())
                .unwrap_or(false)
        },
        &mut launcher_data_copy,
        move |evt| {
            let _ = app_for_events.emit("updater-progress", evt.clone());
        },
    )
    .await?;

    let core_jar = offline_manifest.resolved_core_jar_path();
    let mut guard = state.data.lock().map_err(|_| "State lock error")?;
    let updated_inst = updater::upsert_enhanced_instance(
        &mut guard,
        Path::new(&game_dir),
        custom_instance_name,
        &core_jar,
        target_instance_id.as_deref(),
        bind_core,
    );
    storage::save_launcher_data(&guard)?;
    result.instance = updated_inst;
    result.launcher_data = guard.clone();
    Ok(result)
}

#[tauri::command]
fn cancel_updater_cmd(state: State<AppState>) {
    state.updater_cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn rollback_enhanced_update_cmd(
    state: State<AppState>,
    game_dir: String,
) -> Result<updater::RollbackResult, String> {
    let _upd_guard = acquire_updater_lock(&state.updater_busy, &state.proc_state)?;
    updater::rollback_last_enhanced_update(Path::new(&game_dir))
}

#[tauri::command]
fn recover_enhanced_transaction_cmd(
    state: State<AppState>,
    game_dir: String,
) -> Result<bool, String> {
    let _upd_guard = acquire_updater_lock(&state.updater_busy, &state.proc_state)?;
    updater::recover_pending_transaction(Path::new(&game_dir))
}

#[tauri::command]
async fn check_launcher_update_cmd(
    include_prerelease: bool,
    force_refresh: Option<bool>,
) -> Result<updater::LauncherUpdateCheckResult, String> {
    updater::check_launcher_update(include_prerelease, force_refresh.unwrap_or(false)).await
}

#[tauri::command]
async fn apply_launcher_self_update_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    manifest: updater::LauncherManifest,
    asset_url: String,
    mirror_base_url: Option<String>,
) -> Result<updater::LauncherSelfUpdateResult, String> {
    let upd_guard = acquire_updater_lock(&state.updater_busy, &state.proc_state)?;
    let cancel_token = state.updater_cancel.clone();
    cancel_token.store(false, Ordering::SeqCst);

    let res = updater::apply_launcher_self_update(
        Some(&app),
        &manifest,
        &asset_url,
        mirror_base_url,
        &cancel_token,
    )
    .await?;

    // Keep updater_busy locked across the 250ms exit window so no concurrent
    // game launch or updater action can race process shutdown.
    std::mem::forget(upd_guard);
    let app_to_exit = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        app_to_exit.exit(0);
    });

    Ok(res)
}

pub fn try_run_cli_launch() -> Option<i32> {
    cli::try_run_cli_launch()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let pending_self_update_backup = Arc::new(Mutex::new(
        updater::parse_self_update_cleanup_arg(std::env::args()),
    ));
    let initial_data = storage::load_launcher_data();
    for inst in &initial_data.instances {
        let gd = Path::new(&inst.game_dir);
        let _ = launcher::recover_stale_download_source_restore(gd);
        if gd.is_dir() {
            let _ = updater::recover_pending_transaction(gd);
        }
    }
    let app_state = AppState {
        data: Mutex::new(initial_data),
        proc_state: Arc::new(Mutex::new(RunningProcessState::default())),
        updater_cancel: Arc::new(AtomicBool::new(false)),
        updater_busy: Arc::new(Mutex::new(false)),
        mod_install_busy: Arc::new(Mutex::new(std::collections::HashSet::new())),
    };

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(app_state)
        .on_page_load(move |webview, payload| {
            if webview.label() == "main"
                && matches!(payload.event(), tauri::webview::PageLoadEvent::Finished)
                && payload.url().scheme() != "about"
            {
                let backup = pending_self_update_backup
                    .lock()
                    .ok()
                    .and_then(|mut guard| guard.take());
                if let Some(backup_name) = backup {
                    let _ = updater::cleanup_self_update_backup_after_ui_ready(&backup_name);
                }
            }
        })
        .register_uri_scheme_protocol("rajaplugin", |ctx, request| {
            let state = ctx.app_handle().state::<AppState>();
            plugins::handle_protocol_request(&state.data, request)
        })
        .invoke_handler(tauri::generate_handler![
            get_system_locale,
            get_launcher_data,
            save_launcher_data_cmd,
            add_game_instance,
            remove_game_instance,
            update_game_instance,
            scan_instance,
            inspect_mod_jar,
            inspect_core_capabilities_cmd,
            inspect_java_path,
            probe_instance_zgc_support,
            read_sys_config_cmd,
            save_sys_config_cmd,
            restore_sys_config_bak,
            read_player_config_cmd,
            save_player_config_cmd,
            save_ir_accounts_cmd,
            config::switch_active_player_cmd,
            config::create_player_profile_cmd,
            config::rename_player_display_name_cmd,
            list_audio_devices_cmd,
            get_command_preview,
            launch_game_cmd,
            stop_game_cmd,
            get_game_state,
            test_ir_login_cmd,
            inspect_tables_cmd,
            check_table_updates_cmd,
            update_tables_cmd,
            get_everything_status_cmd,
            start_bundled_everything_cmd,
            stop_bundled_everything_cmd,
            get_songdb_stats_cmd,
            scan_song_library_cmd,
            import_song_pack_cmd,
            scan_all_skins_cmd,
            inspect_skin_detail_cmd,
            read_skin_asset_cmd,
            resolve_skin_source_override_cmd,
            read_player_skins_cmd,
            save_player_skin_slot_cmd,
            lookup_skin_history_cmd,
            backup_score_db_cmd,
            clean_lock_files_cmd,
            list_log_files_cmd,
            read_game_log_file_cmd,
            path_exists,
            list_plugin_uis,
            plugin_get_context,
            plugin_read_data_file,
            plugin_write_data_file,
            plugin_list_local_tables,
            plugin_http_request,
            plugin_set_mod_enabled,
            list_mod_feeds_cmd,
            add_mod_feed_cmd,
            remove_mod_feed_cmd,
            toggle_mod_feed_cmd,
            check_mod_updates_cmd,
            install_mod_from_feed_cmd,
            set_spi_mod_enabled_cmd,
            get_launcher_version_cmd,
            get_enhanced_install_state_cmd,
            check_enhanced_update_cmd,
            check_bundled_runtime_status_cmd,
            install_bundled_runtime_cmd,
            plan_enhanced_update_cmd,
            apply_enhanced_update_cmd,
            set_instance_update_channel_cmd,
            save_update_mirror_url_cmd,
            inspect_offline_enhanced_bundle_cmd,
            apply_offline_enhanced_bundle_cmd,
            cancel_updater_cmd,
            rollback_enhanced_update_cmd,
            recover_enhanced_transaction_cmd,
            check_launcher_update_cmd,
            apply_launcher_self_update_cmd,
        ])
        .build(tauri::generate_context!())
        .expect("error while building RajaLauncher");

    app.run(|_app_handle, event| {
        if let RunEvent::Exit = event {
            everything::stop_bundled_everything();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquire_updater_lock_fails_when_updater_busy_is_true() {
        let busy = Arc::new(Mutex::new(true));
        let proc_state = Arc::new(Mutex::new(RunningProcessState::default()));

        let err = match acquire_updater_lock(&busy, &proc_state) {
            Ok(_) => panic!("expected lock acquisition to fail when updater_busy is true"),
            Err(e) => e,
        };
        assert!(err.contains("already in progress"), "unexpected err: {}", err);
        assert!(*busy.lock().unwrap());
    }

    #[test]
    fn acquire_updater_lock_fails_when_game_running_and_leaves_busy_false() {
        let busy = Arc::new(Mutex::new(false));
        let proc_state = Arc::new(Mutex::new(RunningProcessState {
            pid: Some(4242),
            ..Default::default()
        }));

        let err = match acquire_updater_lock(&busy, &proc_state) {
            Ok(_) => panic!("expected lock acquisition to fail while game is running"),
            Err(e) => e,
        };
        assert!(err.contains("while game is running"), "unexpected err: {}", err);
        assert!(!*busy.lock().unwrap());
    }

    #[test]
    fn acquire_updater_lock_releases_on_drop_and_stays_locked_when_forgotten() {
        let busy = Arc::new(Mutex::new(false));
        let proc_state = Arc::new(Mutex::new(RunningProcessState::default()));

        let guard = acquire_updater_lock(&busy, &proc_state).expect("lock should succeed");
        assert!(*busy.lock().unwrap());
        drop(guard);
        assert!(!*busy.lock().unwrap());

        let exit_guard =
            acquire_updater_lock(&busy, &proc_state).expect("re-acquire after drop should succeed");
        std::mem::forget(exit_guard);
        assert!(*busy.lock().unwrap());
        assert!(acquire_updater_lock(&busy, &proc_state).is_err());
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn updater_lock_blocks_concurrent_ops_and_running_game_and_releases_on_drop() {
        let busy = Arc::new(Mutex::new(false));
        let proc_state = Arc::new(Mutex::new(RunningProcessState::default()));

        {
            let guard = acquire_updater_lock(&busy, &proc_state).expect("first acquire succeeds");
            assert!(*busy.lock().unwrap());
            assert!(acquire_updater_lock(&busy, &proc_state).is_err());
            drop(guard);
        }
        assert!(!*busy.lock().unwrap());

        {
            let mut ps = proc_state.lock().unwrap();
            ps.pid = Some(12345);
        }
        assert!(acquire_updater_lock(&busy, &proc_state).is_err());
        assert!(!*busy.lock().unwrap());
    }

    #[test]
    fn scans_real_beatoraja_directory_if_present() {
        let Ok(raw_dir) = std::env::var("BEATORAJA_GAME_DIR") else {
            return;
        };
        let dir = Path::new(&raw_dir);
        if !dir.is_dir() {
            return;
        }
        let scan = scanner::scan_game_directory(dir, &[], None);
        assert!(scan.valid);
        assert!(!scan.core_jars.is_empty(), "Expected core jars");
        assert!(!scan.players.is_empty());

        for cj in &scan.core_jars {
            let jar_path = dir.join(&cj.file_name);
            let sources = launcher::detect_jar_download_sources(&jar_path)
                .expect("JAR download source inspection should succeed");
            println!("Core JAR {} -> download sources: {:?}", cj.file_name, sources);
        }

        let sys = config::read_sys_config(dir).expect("config_sys.json should parse");
        assert!(sys.raw.is_object());

        // Inspect real difficulty tables from table/*.bmt
        let urls: Vec<String> = sys
            .raw
            .get("tableURL")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let inspected = tables::inspect_tables(dir, "table", &urls);
        let loaded_cnt = inspected.iter().filter(|t| t.loaded).count();
        println!(
            "Inspected {} tableURLs: {} loaded from .bmt (sample: {:?})",
            inspected.len(),
            loaded_cnt,
            inspected.iter().find(|t| t.loaded).map(|t| (&t.name, &t.symbol, t.song_count))
        );
        assert_eq!(inspected.len(), urls.len());

        // Inspect real songdata.db stats
        let roots: Vec<String> = sys
            .raw
            .get("bmsroot")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let db_stats = songdb::get_songdb_stats(dir, &roots);
        println!(
            "songdata.db: {} songs, {} folders, {:.1} MB",
            db_stats.total_songs,
            db_stats.total_folders,
            db_stats.db_size_bytes as f64 / 1024.0 / 1024.0
        );
        if db_stats.exists {
            assert!(db_stats.total_songs > 0);
        }

        // Inspect real ModernChic 7K Lua skin headlessly!
        let java_exe = dir.join("jre").join("bin").join("java.exe");
        let mc_skin = "skin/ModernChic/play7_hw.luaskin";
        if java_exe.is_file() && dir.join(mc_skin).is_file() {
            let detail = skins::inspect_skin_detail(
                &java_exe.to_string_lossy(),
                dir,
                "beatoraja.jar",
                mc_skin,
                None,
            )
            .expect("ModernChic play7_hw.luaskin headless inspect should succeed");
            println!(
                "ModernChic 7K: {}x{} | opts={} files={} offsets={} sources={} sprites={} dests={} lanes={} judges={}",
                detail.canvas_w,
                detail.canvas_h,
                detail.options.len(),
                detail.files.len(),
                detail.offsets.len(),
                detail.sources.len(),
                detail.sprites.len(),
                detail.destinations.len(),
                detail.lanes.len(),
                detail.judges.len(),
            );
            assert!(detail.files.len() > 5, "Expected custom files");
            assert!(detail.sprites.len() > 10, "Expected evaluated sprites");
            assert!(!detail.lanes.is_empty(), "Expected playfield lanes");
            assert!(!detail.judges.is_empty(), "Expected judges");
        }

        // Inspect real LR2 CSV skin (Askin + LR2 default with .tga textures!)
        let lr2_askin = "skin/Askin/Play/play_AC1PWIDE.lr2skin";
        if java_exe.is_file() && dir.join(lr2_askin).is_file() {
            let detail = skins::inspect_skin_detail(
                &java_exe.to_string_lossy(),
                dir,
                "beatoraja.jar",
                lr2_askin,
                None,
            )
            .expect("Askin LR2 CSV skin inspect should succeed");
            let total_choices: usize = detail.files.iter().map(|f| f.choices.len()).sum();
            println!(
                "Askin LR2 CSV: {}x{} | files={} (choices={}) sources={} sprites={} lanes={} judges={}",
                detail.canvas_w,
                detail.canvas_h,
                detail.files.len(),
                total_choices,
                detail.sources.len(),
                detail.sprites.len(),
                detail.lanes.len(),
                detail.judges.len(),
            );
            assert!(total_choices > 10, "Expected LR2files\\Theme custom file choices to resolve");
            assert!(!detail.sources.is_empty(), "Expected LR2 CSV #IMAGE sources");
            assert!(!detail.sprites.is_empty(), "Expected LR2 CSV sprites");
            assert!(!detail.lanes.is_empty(), "Expected LR2 CSV playfield lanes");
            assert!(!detail.judges.is_empty(), "Expected LR2 CSV judges");
        }

        let lr2_tga = "skin/LR2/Play/play_7.lr2skin";
        if java_exe.is_file() && dir.join(lr2_tga).is_file() {
            let detail = skins::inspect_skin_detail(
                &java_exe.to_string_lossy(),
                dir,
                "beatoraja.jar",
                lr2_tga,
                None,
            )
            .expect("LR2 default play_7.lr2skin inspect should succeed");
            let first_tga = detail
                .files
                .iter()
                .flat_map(|f| f.choices.iter())
                .find(|c| c.file_name.to_ascii_lowercase().ends_with(".tga"));
            assert!(first_tga.is_some(), "Expected .tga choices in LR2 default skin");
            let data_url = skins::read_skin_asset_data_url(dir, &first_tga.unwrap().abs_path)
                .expect("TGA -> PNG data URL decode should succeed");
            assert!(data_url.starts_with("data:image/png;base64,"));
            println!(
                "LR2 .tga decode OK: {} ({} bytes base64)",
                first_tga.unwrap().file_name,
                data_url.len()
            );
        }
    }
}
