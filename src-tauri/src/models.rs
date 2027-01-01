use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherData {
    pub language: Option<String>, // "zh" | "ja" | "en" | None (auto)
    pub active_instance_id: Option<String>,
    pub instances: Vec<GameInstance>,
    pub global_custom_java_path: Option<String>,
    #[serde(default)]
    pub update_mirror_base_url: Option<String>,
    #[serde(default)]
    pub mod_feeds: Vec<ModFeedSource>,
}

impl Default for LauncherData {
    fn default() -> Self {
        Self {
            language: None,
            active_instance_id: None,
            instances: Vec::new(),
            global_custom_java_path: None,
            update_mirror_base_url: None,
            mod_feeds: Vec::new(),
        }
    }
}

fn default_wasapi_mode() -> String {
    "off".to_string()
}

fn default_gc_preset() -> String {
    "default".to_string()
}

fn default_update_channel() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameInstance {
    pub id: String,
    pub name: String,
    pub game_dir: String,
    pub selected_core_jar: Option<String>, // relative path in game_dir
    pub runtime_mode: String,              // "bundled" | "game_jre" | "custom" | "system"
    pub custom_java_path: Option<String>,
    pub jvm_max_mem_mb: u32,
    pub jvm_extra_args: String,
    pub process_priority: String,          // "normal" | "above_normal" | "high"
    pub protect_config: bool,
    #[serde(default = "default_wasapi_mode")]
    pub wasapi_mode: String,               // "off" | "shared-lowlatency" | "exclusive"
    #[serde(default)]
    pub windows_raw_keyboard: bool,
    #[serde(default)]
    pub audio_diagnostics: bool,
    #[serde(default = "default_gc_preset")]
    pub gc_preset: String,                 // "default" | "auto-zgc" | "zgc" | "g1-lowpause"
    #[serde(default = "default_update_channel")]
    pub update_channel: String,            // "auto" | "enhanced" | "enhanced_dev" | "unmanaged"
    pub mods: Vec<ModAgentConfig>,
    pub enabled_ir_paths: Vec<String>,     // relative paths to IR jars, e.g. "ir/bms_ir_ed_0.0.78.jar"
    pub extra_ir_dirs: Vec<String>,        // optional extra dirs like "ir-gbattle-test"
    pub presets: Vec<LaunchPreset>,
    pub active_preset_id: Option<String>,
}

fn default_load_kind() -> String {
    "javaagent".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModAgentConfig {
    pub id: String,
    pub name: String,
    pub jar_path: String,                  // relative to game_dir or absolute
    pub enabled: bool,
    pub agent_args: String,                // appended after '=' in -javaagent:jar=args
    pub extra_classpath: Vec<String>,      // e.g. ["lumi/byte-buddy.jar"]
    pub extra_jvm_args: Vec<String>,       // e.g. ["-Dcytus.force=true"]
    pub pre_launch_cmd: String,            // optional companion command (e.g. python lumi_driver.py)
    pub kill_companion_on_exit: bool,
    pub premain_class: Option<String>,
    pub version: Option<String>,
    pub description: String,
    pub auto_discovered: bool,
    #[serde(default = "default_load_kind")]
    pub load_kind: String,                 // "javaagent" | "host-mod-spi" | "ir-plugin"
    #[serde(default)]
    pub source_feed_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchPreset {
    pub id: String,
    pub name: String,
    pub core_jar: String,
    pub enabled_mod_ids: Vec<String>,
    pub enabled_ir_paths: Vec<String>,
    pub jvm_max_mem_mb: u32,
    pub jvm_extra_args: String,
    pub process_priority: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreJarCapabilities {
    #[serde(default)]
    pub wasapi_mode: bool,
    #[serde(default)]
    pub windows_raw_keyboard: bool,
    #[serde(default)]
    pub audio_diagnostics: bool,
    #[serde(default)]
    pub lr2_mode: bool,
    #[serde(default)]
    pub sync_scoring: bool,
    #[serde(default)]
    pub draw_long_note_end: bool,
    #[serde(default)]
    pub normalize_volume: bool,
    #[serde(default)]
    pub skip_decide_screen: bool,
    #[serde(default)]
    pub enable_http: bool,
    #[serde(default)]
    pub download_source: bool,
    #[serde(default)]
    pub default_download_url: bool,
    #[serde(default)]
    pub download_directory: bool,
    #[serde(default)]
    pub obs_ws: bool,
    #[serde(default)]
    pub discord_rpc: bool,
    #[serde(default)]
    pub clipboard_screenshot: bool,
    #[serde(default)]
    pub host_mod_spi: bool,
    #[serde(default)]
    pub ir_connection: bool,
    #[serde(default)]
    pub multi_rule_ir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModFeedSource {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default = "default_true_bool")]
    pub enabled: bool,
    #[serde(default = "default_third_party")]
    pub trust: String, // "official" | "third_party" (client-enforced)
}

fn default_true_bool() -> bool {
    true
}

fn default_third_party() -> String {
    "third_party".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModFeedEntry {
    pub id: String,
    #[serde(default)]
    pub name: HashMap<String, String>,
    #[serde(default)]
    pub subtitle: HashMap<String, String>,
    pub version: String,
    #[serde(default = "default_stable_channel")]
    pub channel: String,
    pub load_kind: String, // "javaagent" | "host-mod-spi" | "ir-plugin"
    pub install_dir: String,
    pub file_name: String,
    #[serde(default)]
    pub required_capabilities: Vec<String>,
    #[serde(default)]
    pub enhanced_capabilities: Vec<String>,
    #[serde(default)]
    pub supported_clients: Vec<String>,
    #[serde(default)]
    pub min_host_api_version: Option<u32>,
    pub download_url: String,
    pub sha256: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub release_notes_url: Option<String>,
    #[serde(default)]
    pub enabled_by_default: bool,
}

fn default_stable_channel() -> String {
    "stable".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModFeedDocument {
    pub schema_version: u32,
    pub feed_id: String,
    #[serde(default)]
    pub name: HashMap<String, String>,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub mods: Vec<ModFeedEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModFeedEntryView {
    pub feed_id: String,
    pub feed_name: String,
    pub feed_host: String,
    pub trust: String,
    pub stale: bool,
    pub entry: ModFeedEntry,
    pub compatible: bool,
    pub missing_capabilities: Vec<String>,
    pub validation_error: Option<String>,
    pub installed_version: Option<String>,
    pub installed_enabled: Option<bool>,
    pub update_available: bool,
    pub source_conflict: bool,
    pub conflict_feed_id: Option<String>,
    pub instance_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModFeedsCheckResult {
    pub feeds: Vec<ModFeedSource>,
    pub entries: Vec<ModFeedEntryView>,
    pub errors: Vec<String>,
    pub capabilities: CoreJarCapabilities,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModInstallResult {
    pub ok: bool,
    pub feed_id: String,
    pub mod_id: String,
    pub version: String,
    pub load_kind: String,
    pub installed_path: String,
    pub enabled: bool,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreJarInfo {
    pub file_name: String,
    pub rel_path: String,
    pub size_bytes: u64,
    pub modified_at: String,
    pub variant: String, // "beatoraja" | "lr2oraja" | "endlessdream" | "arena" | "custom"
    pub display_name: String,
    pub main_class: Option<String>,
    pub builtin_irs: Vec<BuiltinIrInfo>,
    #[serde(default)]
    pub has_desktop_launcher: bool,
    #[serde(default)]
    pub uses_lib_dir: bool,
    #[serde(default)]
    pub capabilities: CoreJarCapabilities,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinIrInfo {
    pub name: String,
    pub home_url: String,
    pub class_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrPluginInfo {
    pub file_name: String,
    pub rel_path: String,
    pub source_dir: String,
    pub is_renamed_disabled: bool, // e.g. .jarr or .disabled
    pub ir_name: String,
    pub home_url: String,
    pub class_name: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrAccountEntry {
    pub irname: String,
    pub userid: String,
    pub password: String,
    pub irsend: i32,         // 0=always, 1=complete, 2=update
    pub importscore: bool,
    pub importrival: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaRuntimeInfo {
    pub source: String, // "bundled" | "game_jre" | "custom" | "system"
    pub java_exe: String,
    pub home_dir: String,
    pub version: String,
    pub implementor: String,
    pub has_javafx: bool,
    #[serde(default)]
    pub has_javafx_web: bool,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZgcProbeResult {
    pub supported: bool,
    pub java_exe: String,
    pub version: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerProfileSummary {
    pub id: String,
    pub name: String,
    pub config_path: String,
    pub has_score_db: bool,
    pub score_db_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameScanResult {
    pub game_dir: String,
    pub valid: bool,
    pub core_jars: Vec<CoreJarInfo>,
    pub discovered_mods: Vec<ModAgentConfig>,
    pub ir_plugins: Vec<IrPluginInfo>,
    pub players: Vec<PlayerProfileSummary>,
    pub bat_files: Vec<BatImportSuggestion>,
    pub runtimes: Vec<JavaRuntimeInfo>,
    pub has_config_sys: bool,
    pub has_config_backup: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatImportSuggestion {
    pub file_name: String,
    pub core_jar: Option<String>,
    pub agent_jars: Vec<String>,
    pub extra_cp: Vec<String>,
    pub max_mem_mb: Option<u32>,
    pub companion_cmd: Option<String>,
    pub raw_preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SysConfigPayload {
    pub raw: Value,
    pub has_endless_dream_fields: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerConfigPayload {
    pub player_id: String,
    pub raw: Value,
    pub ir_accounts: Vec<IrAccountEntry>,
    pub duplicate_ir_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
    pub instance_id: String,
    pub mode: String,             // "play" (-s) | "config" (native GUI) | "bms" | "autoplay" | "practice" | "replay1"
    pub bms_file: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStateEvent {
    pub running: bool,
    pub pid: Option<u32>,
    pub core_jar: Option<String>,
    pub mode: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLineEvent {
    pub timestamp: String,
    pub level: String, // "info" | "stdout" | "stderr" | "warn" | "error"
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrLoginTestResult {
    pub success: bool,
    pub message: String,
    pub player_name: Option<String>,
    pub ir_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolboxActionResult {
    pub success: bool,
    pub message: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableEntryInfo {
    pub url: String,
    pub loaded: bool,
    pub name: String,
    pub symbol: String,
    pub folder_count: usize,
    pub song_count: usize,
    pub course_count: usize,
    pub bmt_file: Option<String>,
    pub file_size: u64,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableUpdateCheckResult {
    pub url: String,
    pub status: String, // "up_to_date" | "update_available" | "not_loaded" | "error"
    pub remote_name: Option<String>,
    pub remote_symbol: Option<String>,
    pub remote_song_count: Option<usize>,
    pub local_song_count: usize,
    pub delta: i64,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableUpdateProgressEvent {
    pub running: bool,
    pub current: usize,
    pub total: usize,
    pub current_url: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableUpdateItemResult {
    pub url: String,
    pub status: String, // "updated" | "skipped" | "error"
    pub name: Option<String>,
    pub symbol: Option<String>,
    pub folder_count: usize,
    pub song_count: usize,
    pub course_count: usize,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableUpdateBatchResult {
    pub updated: usize,
    pub skipped: usize,
    pub failed: usize,
    pub results: Vec<TableUpdateItemResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EverythingStatus {
    pub mode: String, // "system" | "bundled_running" | "bundled_stopped" | "es_cli" | "unavailable"
    pub instance_name: Option<String>,
    pub bundled_available: bool,
    pub bundled_exe_path: String,
    pub es_cli_available: bool,
    pub pipe_detected: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RootSongStat {
    pub path: String,
    pub exists: bool,
    pub song_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongDbStats {
    pub exists: bool,
    pub db_path: String,
    pub db_size_bytes: u64,
    pub updated_at: Option<String>,
    pub total_songs: usize,
    pub total_folders: usize,
    pub root_stats: Vec<RootSongStat>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongScanProgressEvent {
    pub running: bool,
    pub phase: String,  // "discover" | "diff" | "prune" | "update" | "done" | "error"
    pub engine: String, // "everything" | "parallel_fs" | "native_full"
    pub discovered_files: usize,
    pub changed_folders: usize,
    pub processed_folders: usize,
    pub removed_songs: usize,
    pub elapsed_ms: u64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongScanSummary {
    pub engine: String,
    pub discovered_files: usize,
    pub changed_folders: usize,
    pub removed_songs: usize,
    pub elapsed_ms: u64,
    pub message: String,
}

// === Skin Configurator & Live Part Preview Models ===

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinListItem {
    pub path: String, // relative to game_dir, forward slashes
    pub name: String,
    pub author: String,
    pub skin_type_id: i32,
    pub skin_type_name: String,
    pub resolution_w: i32,
    pub resolution_h: i32,
    pub format: String, // "lua" | "json" | "lr2"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinCustomOptionDef {
    pub name: String,
    pub contents: Vec<String>,
    pub option_ids: Vec<i32>,
    pub default_option: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinFileChoice {
    pub file_name: String,
    pub abs_path: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinCustomFileDef {
    pub name: String,
    pub pattern: String,
    pub default_name: String,
    pub choices: Vec<SkinFileChoice>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinCustomOffsetDef {
    pub name: String,
    pub id: i32,
    pub x: bool,
    pub y: bool,
    pub w: bool,
    pub h: bool,
    pub r: bool,
    pub a: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinCategoryDef {
    pub name: String,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinSourceDef {
    pub id: String,
    pub pattern: String,
    pub resolved_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinSpriteDef {
    pub id: String,
    pub src_id: String,
    pub kind: String, // "image" | "slider" | "hidden" | "lift" | "value"
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub divx: i32,
    pub divy: i32,
    pub cycle: i32,
    pub timer_id: i32,
    #[serde(default)]
    pub digit: i32,
    #[serde(default)]
    pub align: i32,
    #[serde(default)]
    pub space: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinKeyframeDef {
    pub time: i32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub a: i32,
    pub r: i32,
    pub g: i32,
    pub b: i32,
    pub angle: i32,
    pub acc: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinDestDef {
    pub id: String,
    pub blend: i32,
    pub loop_time: i32,
    pub timer_id: i32,
    pub offset_ids: Vec<i32>,
    pub keyframes: Vec<SkinKeyframeDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinLaneDef {
    pub index: usize,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    #[serde(default)]
    pub note_h: i32,
    pub note_id: String,
    pub ln_start_id: String,
    pub ln_body_id: String,
    pub ln_end_id: String,
    pub mine_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinJudgeDef {
    pub index: i32,
    pub shift: bool,
    pub images: Vec<SkinDestDef>,
    pub numbers: Vec<SkinDestDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinDetailPayload {
    pub header: SkinListItem,
    pub options: Vec<SkinCustomOptionDef>,
    pub files: Vec<SkinCustomFileDef>,
    pub offsets: Vec<SkinCustomOffsetDef>,
    pub categories: Vec<SkinCategoryDef>,
    pub canvas_w: i32,
    pub canvas_h: i32,
    pub sources: Vec<SkinSourceDef>,
    pub sprites: Vec<SkinSpriteDef>,
    pub destinations: Vec<SkinDestDef>,
    pub lanes: Vec<SkinLaneDef>,
    pub note_offset_ids: Vec<i32>,
    pub judges: Vec<SkinJudgeDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinOptionValue {
    pub name: String,
    pub value: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinFileValue {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinOffsetValue {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub r: i32,
    pub a: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinPropertyValues {
    pub option: Vec<SkinOptionValue>,
    pub file: Vec<SkinFileValue>,
    pub offset: Vec<SkinOffsetValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinSlotConfig {
    pub slot_index: usize,
    pub path: String,
    pub properties: SkinPropertyValues,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_launcher_data_deserializes_with_perf_defaults() {
        let legacy_json = r#"{
            "language": "en",
            "activeInstanceId": "inst-legacy",
            "instances": [
                {
                    "id": "inst-legacy",
                    "name": "beatoraja",
                    "gameDir": "D:\\Games\\beatoraja",
                    "selectedCoreJar": "beatoraja.jar",
                    "runtimeMode": "bundled",
                    "customJavaPath": null,
                    "jvmMaxMemMb": 2048,
                    "jvmExtraArgs": "-XX:+UseG1GC",
                    "processPriority": "above_normal",
                    "protectConfig": true,
                    "mods": [],
                    "enabledIrPaths": [],
                    "extraIrDirs": [],
                    "presets": [],
                    "activePresetId": null
                }
            ],
            "globalCustomJavaPath": null
        }"#;

        let data: LauncherData = serde_json::from_str(legacy_json).expect("legacy JSON should deserialize");
        assert_eq!(data.instances.len(), 1);
        let inst = &data.instances[0];
        assert_eq!(inst.wasapi_mode, "off");
        assert!(!inst.windows_raw_keyboard);
        assert!(!inst.audio_diagnostics);
    }

    #[test]
    fn game_instance_roundtrips_perf_fields_in_camel_case() {
        let legacy_json = r#"{
            "id": "inst-1",
            "name": "perf",
            "gameDir": "D:\\Games\\beatoraja-perf",
            "selectedCoreJar": "lib/beatoraja-0.9.0.jar",
            "runtimeMode": "bundled",
            "customJavaPath": null,
            "jvmMaxMemMb": 2048,
            "jvmExtraArgs": "",
            "processPriority": "normal",
            "protectConfig": true,
            "wasapiMode": "shared-lowlatency",
            "windowsRawKeyboard": true,
            "audioDiagnostics": true,
            "mods": [],
            "enabledIrPaths": [],
            "extraIrDirs": [],
            "presets": [],
            "activePresetId": null
        }"#;

        let inst: GameInstance = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(inst.wasapi_mode, "shared-lowlatency");
        assert!(inst.windows_raw_keyboard);
        assert!(inst.audio_diagnostics);

        let serialized = serde_json::to_value(&inst).unwrap();
        assert_eq!(serialized["wasapiMode"], "shared-lowlatency");
        assert_eq!(serialized["windowsRawKeyboard"], true);
        assert_eq!(serialized["audioDiagnostics"], true);
    }

    #[test]
    fn launcher_data_roundtrip_isolates_perf_settings_per_instance() {
        let mut inst_b = serde_json::from_str::<GameInstance>(
            r#"{
                "id": "inst-b",
                "name": "Stock",
                "gameDir": "D:\\Games\\stock",
                "selectedCoreJar": "beatoraja.jar",
                "runtimeMode": "bundled",
                "customJavaPath": null,
                "jvmMaxMemMb": 2048,
                "jvmExtraArgs": "",
                "processPriority": "normal",
                "protectConfig": true,
                "mods": [],
                "enabledIrPaths": [],
                "extraIrDirs": [],
                "presets": [],
                "activePresetId": null
            }"#,
        )
        .unwrap();
        let mut inst_a = inst_b.clone();
        inst_a.id = "inst-a".to_string();
        inst_a.name = "Perf".to_string();
        inst_a.wasapi_mode = "exclusive".to_string();
        inst_a.windows_raw_keyboard = true;
        inst_a.audio_diagnostics = true;
        inst_b.wasapi_mode = "off".to_string();

        let data = LauncherData {
            language: Some("zh".to_string()),
            active_instance_id: Some("inst-a".to_string()),
            instances: vec![inst_a, inst_b],
            global_custom_java_path: None,
            update_mirror_base_url: Some("https://mirror.example.com".to_string()),
            mod_feeds: Vec::new(),
        };

        let raw = serde_json::to_string_pretty(&data).unwrap();
        let reloaded: LauncherData = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            reloaded.update_mirror_base_url.as_deref(),
            Some("https://mirror.example.com")
        );
        let legacy: LauncherData = serde_json::from_str(
            r#"{"language":null,"activeInstanceId":null,"instances":[],"globalCustomJavaPath":null}"#,
        )
        .unwrap();
        assert_eq!(legacy.update_mirror_base_url, None);
        assert_eq!(reloaded.instances[0].wasapi_mode, "exclusive");
        assert!(reloaded.instances[0].windows_raw_keyboard);
        assert!(reloaded.instances[0].audio_diagnostics);
        assert_eq!(reloaded.instances[1].wasapi_mode, "off");
        assert!(!reloaded.instances[1].windows_raw_keyboard);
        assert!(!reloaded.instances[1].audio_diagnostics);
    }
}


