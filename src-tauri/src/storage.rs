use crate::models::{GameInstance, LauncherData};
use crate::runtime::exe_dir;
use crate::scanner::scan_game_directory;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Returns true if `dir` looks like a beatoraja game root (classic root JAR, Gradle `lib/beatoraja*.jar`, or `config_sys.json`).
pub fn is_embedded_game_dir(dir: &Path) -> bool {
    if dir.join("beatoraja.jar").is_file() || dir.join("config_sys.json").is_file() {
        return true;
    }
    let lib_dir = dir.join("lib");
    if lib_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&lib_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() {
                    let lower = entry.file_name().to_string_lossy().to_lowercase();
                    if lower.starts_with("beatoraja") && lower.ends_with(".jar") {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Determines where `launcher_data.json` is stored:
/// 1. Portable mode: if exe dir contains `portable.flag`, `launcher_data.json`, or embedded beatoraja game files, store alongside exe.
/// 2. Otherwise store in `%APPDATA%\RajaLauncher\launcher_data.json` (or fallback to exe dir).
pub fn data_file_path() -> PathBuf {
    let exe_d = exe_dir();
    if exe_d.join("portable.flag").exists()
        || exe_d.join("launcher_data.json").exists()
        || is_embedded_game_dir(&exe_d)
    {
        return exe_d.join("launcher_data.json");
    }

    if let Some(cfg_dir) = dirs::config_dir() {
        let app_dir = cfg_dir.join("RajaLauncher");
        if fs::create_dir_all(&app_dir).is_ok() {
            return app_dir.join("launcher_data.json");
        }
    }

    exe_d.join("launcher_data.json")
}

/// Builds a fresh `GameInstance` from a game directory path, with optional core JAR and runtime overrides.
fn build_instance_with_overrides(
    game_dir: &Path,
    custom_name: Option<String>,
    selected_core_jar_override: Option<String>,
    runtime_mode_override: Option<String>,
) -> GameInstance {
    let scan = scan_game_directory(game_dir, &[], None);
    let name = custom_name.unwrap_or_else(|| {
        game_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "beatoraja".to_string())
    });

    // Prefer latest Endless Dream, else LR2oraja, else beatoraja.jar / lib/beatoraja*.jar
    let selected_core_jar = selected_core_jar_override.or_else(|| {
        scan.core_jars
            .iter()
            .find(|j| j.variant == "endlessdream")
            .or_else(|| scan.core_jars.iter().find(|j| j.variant == "lr2oraja"))
            .or_else(|| scan.core_jars.first())
            .map(|j| j.rel_path.clone())
    });

    // Default-enable IR plugins in `ir/` that are active `.jar` (not `.jarr` disabled)
    let enabled_ir_paths: Vec<String> = scan
        .ir_plugins
        .iter()
        .filter(|ir| ir.source_dir.eq_ignore_ascii_case("ir") && !ir.is_renamed_disabled)
        .map(|ir| ir.rel_path.clone())
        .collect();

    // Pick runtime mode: bundled if exists, else game_jre if exists, else system
    let runtime_mode = runtime_mode_override.unwrap_or_else(|| {
        if scan.runtimes.iter().any(|r| r.source == "bundled" && r.exists) {
            "bundled"
        } else if scan.runtimes.iter().any(|r| r.source == "game_jre" && r.exists) {
            "game_jre"
        } else {
            "system"
        }
        .to_string()
    });

    GameInstance {
        id: Uuid::new_v4().to_string(),
        name,
        game_dir: game_dir.to_string_lossy().to_string(),
        selected_core_jar,
        runtime_mode,
        custom_java_path: None,
        jvm_max_mem_mb: 4096,
        jvm_extra_args: String::new(),
        process_priority: "above_normal".to_string(),
        protect_config: true,
        wasapi_mode: "off".to_string(),
        windows_raw_keyboard: false,
        audio_diagnostics: false,
        gc_preset: "auto-zgc".to_string(),
        update_channel: "auto".to_string(),
        mods: scan.discovered_mods,
        enabled_ir_paths,
        extra_ir_dirs: Vec::new(),
        presets: Vec::new(),
        active_preset_id: None,
    }
}

/// Builds a fresh `GameInstance` from a game directory path, auto-populating core JAR, mods, and active IRs.
pub fn build_instance_from_dir(game_dir: &Path, custom_name: Option<String>) -> GameInstance {
    build_instance_with_overrides(game_dir, custom_name, None, None)
}

/// Builds a `GameInstance` specifically for a managed beatoraja Enhanced installation,
/// pinning `selected_core_jar` (default `"lib/beatoraja-0.9.0.jar"`) and `runtime_mode = "bundled"`.
pub fn build_enhanced_instance_from_dir(
    game_dir: &Path,
    custom_name: Option<String>,
    core_jar_rel: Option<&str>,
) -> GameInstance {
    let jar = core_jar_rel
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(crate::updater::ENHANCED_CORE_JAR_REL);
    let mut inst = build_instance_with_overrides(
        game_dir,
        custom_name,
        Some(jar.to_string()),
        Some("bundled".to_string()),
    );
    inst.update_channel = "enhanced".to_string();
    inst
}

/// Reconciles `LauncherData` when the executable sits inside a relocatable/embedded game directory:
/// - Creates a default embedded instance if `instances` is empty
/// - Rebinds the active (or first) stale instance whose saved `game_dir` moved/no longer exists on disk
pub fn reconcile_embedded_instance(data: &mut LauncherData, exe_d: &Path) -> bool {
    if !is_embedded_game_dir(exe_d) {
        return false;
    }

    if data.instances.is_empty() {
        let inst = build_instance_from_dir(exe_d, None);
        data.active_instance_id = Some(inst.id.clone());
        data.instances.push(inst);
        return true;
    }

    let exe_str = exe_d.to_string_lossy().to_string();
    let already_bound = data
        .instances
        .iter()
        .any(|i| i.game_dir.eq_ignore_ascii_case(&exe_str));
    if already_bound {
        return false;
    }

    let target_idx = data
        .active_instance_id
        .as_ref()
        .and_then(|aid| data.instances.iter().position(|i| &i.id == aid))
        .unwrap_or(0);

    let needs_rebind = !Path::new(&data.instances[target_idx].game_dir).is_dir();
    if !needs_rebind {
        return false;
    }

    let fresh = build_instance_from_dir(exe_d, None);
    let inst = &mut data.instances[target_idx];
    inst.game_dir = exe_str;
    let old_core_exists = inst
        .selected_core_jar
        .as_deref()
        .map(|rel| exe_d.join(rel).is_file())
        .unwrap_or(false);
    if !old_core_exists {
        inst.selected_core_jar = fresh.selected_core_jar;
    }
    data.active_instance_id = Some(inst.id.clone());
    true
}

/// Loads `LauncherData` from disk; if empty or moved in an embedded game dir, auto-discovers/rebinds it.
pub fn load_launcher_data() -> LauncherData {
    let path = data_file_path();
    let mut data = if let Ok(raw) = fs::read_to_string(&path) {
        serde_json::from_str::<LauncherData>(&raw).unwrap_or_default()
    } else {
        LauncherData::default()
    };

    let exe_d = exe_dir();
    if reconcile_embedded_instance(&mut data, &exe_d) {
        let _ = save_launcher_data(&data);
    }

    data
}

pub fn save_launcher_data(data: &LauncherData) -> Result<(), String> {
    let path = data_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create config dir: {}", e))?;
    }
    let json = serde_json::to_string_pretty(data)
        .map_err(|e| format!("Failed to serialize launcher data: {}", e))?;
    fs::write(&path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

/// Syncs discovered mods into an existing instance:
/// - Prunes `auto_discovered` entries whose JAR file no longer exists on disk
/// - Refreshes manifest metadata (`version` / `premain_class`) for surviving auto-discovered entries
/// - Appends newly discovered JARs without losing existing user settings
pub fn merge_discovered_mods(instance: &mut GameInstance) {
    let game_dir = Path::new(&instance.game_dir);
    let discovered = crate::scanner::discover_mod_agents(game_dir);

    instance.mods.retain(|m| {
        if !m.auto_discovered {
            return true;
        }
        let p = Path::new(&m.jar_path);
        let abs = if p.is_absolute() {
            p.to_path_buf()
        } else {
            game_dir.join(p)
        };
        abs.is_file()
    });

    for d in discovered {
        let d_norm = d.jar_path.replace('\\', "/");
        if let Some(existing) = instance
            .mods
            .iter_mut()
            .find(|m| m.jar_path.replace('\\', "/").eq_ignore_ascii_case(&d_norm))
        {
            if existing.auto_discovered {
                existing.version = d.version;
                existing.premain_class = d.premain_class;
            }
        } else {
            instance.mods.push(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ModAgentConfig;

    #[test]
    fn merge_discovered_mods_prunes_deleted_auto_mod_and_preserves_existing() {
        let tmp = std::env::temp_dir().join(format!("raja-mod-prune-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp.join("mod").join("keep")).unwrap();
        let kept_jar = tmp.join("mod").join("keep").join("keep-agent.jar");
        fs::write(&kept_jar, b"dummy").unwrap();

        let mut inst = GameInstance {
            id: "t1".to_string(),
            name: "Test".to_string(),
            game_dir: tmp.to_string_lossy().to_string(),
            selected_core_jar: None,
            runtime_mode: "bundled".to_string(),
            custom_java_path: None,
            jvm_max_mem_mb: 2048,
            jvm_extra_args: String::new(),
            process_priority: "normal".to_string(),
            protect_config: true,
            wasapi_mode: "off".to_string(),
            windows_raw_keyboard: false,
            audio_diagnostics: false,
            gc_preset: "default".to_string(),
            update_channel: "auto".to_string(),
            mods: vec![
                ModAgentConfig {
                    id: "auto:mod/deleted.jar".to_string(),
                    name: "deleted".to_string(),
                    jar_path: "mod/deleted.jar".to_string(),
                    enabled: false,
                    agent_args: String::new(),
                    extra_classpath: vec![],
                    extra_jvm_args: vec![],
                    pre_launch_cmd: String::new(),
                    kill_companion_on_exit: true,
                    premain_class: Some("test.Deleted".to_string()),
                    version: None,
                    description: String::new(),
                    auto_discovered: true,
                    load_kind: "javaagent".to_string(),
                    source_feed_id: None,
                },
                ModAgentConfig {
                    id: "auto:mod/keep/keep-agent.jar".to_string(),
                    name: "keep".to_string(),
                    jar_path: "mod/keep/keep-agent.jar".to_string(),
                    enabled: true,
                    agent_args: "foo=bar".to_string(),
                    extra_classpath: vec![],
                    extra_jvm_args: vec![],
                    pre_launch_cmd: String::new(),
                    kill_companion_on_exit: true,
                    premain_class: Some("test.Keep".to_string()),
                    version: None,
                    description: String::new(),
                    auto_discovered: true,
                    load_kind: "javaagent".to_string(),
                    source_feed_id: None,
                },
            ],
            enabled_ir_paths: vec![],
            extra_ir_dirs: vec![],
            presets: vec![],
            active_preset_id: None,
        };

        merge_discovered_mods(&mut inst);
        let _ = fs::remove_dir_all(&tmp);

        assert_eq!(inst.mods.len(), 1);
        assert_eq!(inst.mods[0].jar_path, "mod/keep/keep-agent.jar");
        assert!(inst.mods[0].enabled);
        assert_eq!(inst.mods[0].agent_args, "foo=bar");
    }

    fn write_test_agent_jar(path: &Path, premain: &str, version: &str) {
        use std::io::Write;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let file = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("META-INF/MANIFEST.MF", opts).unwrap();
        let mf = format!(
            "Manifest-Version: 1.0\r\nPremain-Class: {}\r\nImplementation-Version: {}\r\n\r\n",
            premain, version
        );
        zip.write_all(mf.as_bytes()).unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn merge_discovered_mods_discovers_nested_mod_and_mods_dirs_and_refreshes_metadata() {
        let tmp = std::env::temp_dir().join(format!("raja-mod-disc-{}", Uuid::new_v4()));
        let mod_jar = tmp.join("mod").join("alpha").join("alpha-agent.jar");
        let mods_jar = tmp.join("mods").join("beta-agent.jar");
        write_test_agent_jar(&mod_jar, "demo.alpha.AgentMain", "2.1.0");
        write_test_agent_jar(&mods_jar, "demo.beta.AgentMain", "1.0.0");

        let mut inst = GameInstance {
            id: "t2".to_string(),
            name: "Test".to_string(),
            game_dir: tmp.to_string_lossy().to_string(),
            selected_core_jar: None,
            runtime_mode: "bundled".to_string(),
            custom_java_path: None,
            jvm_max_mem_mb: 2048,
            jvm_extra_args: String::new(),
            process_priority: "normal".to_string(),
            protect_config: true,
            wasapi_mode: "off".to_string(),
            windows_raw_keyboard: false,
            audio_diagnostics: false,
            gc_preset: "default".to_string(),
            update_channel: "auto".to_string(),
            mods: vec![ModAgentConfig {
                id: "auto:mod/alpha/alpha-agent.jar".to_string(),
                name: "alpha-agent".to_string(),
                jar_path: "mod/alpha/alpha-agent.jar".to_string(),
                enabled: true,
                agent_args: "x=1".to_string(),
                extra_classpath: vec![],
                extra_jvm_args: vec![],
                pre_launch_cmd: String::new(),
                kill_companion_on_exit: true,
                premain_class: Some("demo.alpha.OldMain".to_string()),
                version: Some("1.0.0".to_string()),
                description: String::new(),
                auto_discovered: true,
                load_kind: "javaagent".to_string(),
                source_feed_id: None,
            }],
            enabled_ir_paths: vec![],
            extra_ir_dirs: vec![],
            presets: vec![],
            active_preset_id: None,
        };

        merge_discovered_mods(&mut inst);
        let _ = fs::remove_dir_all(&tmp);

        assert_eq!(inst.mods.len(), 2);
        let alpha = inst
            .mods
            .iter()
            .find(|m| m.jar_path == "mod/alpha/alpha-agent.jar")
            .unwrap();
        assert!(alpha.enabled);
        assert_eq!(alpha.agent_args, "x=1");
        assert_eq!(alpha.version.as_deref(), Some("2.1.0"));
        assert_eq!(alpha.premain_class.as_deref(), Some("demo.alpha.AgentMain"));

        let beta = inst
            .mods
            .iter()
            .find(|m| m.jar_path == "mods/beta-agent.jar")
            .unwrap();
        assert!(!beta.enabled);
        assert_eq!(beta.premain_class.as_deref(), Some("demo.beta.AgentMain"));
    }

    #[test]
    fn embedded_detection_and_relocation_rebind_work_for_root_and_lib_layouts() {
        let tmp = std::env::temp_dir().join(format!("raja-reloc-{}", Uuid::new_v4()));
        let moved_dir = tmp.join("beatoraja-perf-dist");
        fs::create_dir_all(moved_dir.join("lib")).unwrap();
        let jar = moved_dir.join("lib").join("beatoraja-0.9.0.jar");
        let file = fs::File::create(&jar).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("bms/player/beatoraja/MainLoader.class", opts)
            .unwrap();
        zip.start_file("bms/player/beatoraja/DesktopLauncher.class", opts)
            .unwrap();
        zip.finish().unwrap();

        assert!(is_embedded_game_dir(&moved_dir));
        let fresh = build_instance_from_dir(&moved_dir, None);
        assert_eq!(fresh.jvm_max_mem_mb, 4096);
        assert_eq!(fresh.gc_preset, "auto-zgc");
        assert_eq!(fresh.jvm_extra_args, "");

        let missing_old = tmp.join("old-missing-dir").to_string_lossy().to_string();
        let mut data = LauncherData {
            language: None,
            active_instance_id: Some("inst-1".to_string()),
            instances: vec![GameInstance {
                id: "inst-1".to_string(),
                name: "beatoraja-perf".to_string(),
                game_dir: missing_old,
                selected_core_jar: Some("beatoraja.jar".to_string()),
                runtime_mode: "bundled".to_string(),
                custom_java_path: None,
                jvm_max_mem_mb: 2048,
                jvm_extra_args: "-XX:+UseG1GC".to_string(),
                process_priority: "above_normal".to_string(),
                protect_config: true,
                wasapi_mode: "off".to_string(),
                windows_raw_keyboard: false,
                audio_diagnostics: false,
                gc_preset: "default".to_string(),
                update_channel: "auto".to_string(),
                mods: vec![],
                enabled_ir_paths: vec![],
                extra_ir_dirs: vec![],
                presets: vec![],
                active_preset_id: None,
            }],
            global_custom_java_path: None,
            update_mirror_base_url: None,
            mod_feeds: Vec::new(),
        };

        let changed = reconcile_embedded_instance(&mut data, &moved_dir);
        let _ = fs::remove_dir_all(&tmp);

        assert!(changed);
        assert_eq!(data.instances[0].game_dir, moved_dir.to_string_lossy());
        assert_eq!(
            data.instances[0].selected_core_jar.as_deref(),
            Some("lib/beatoraja-0.9.0.jar")
        );
        assert_eq!(data.instances[0].jvm_max_mem_mb, 2048);
        assert_eq!(data.instances[0].gc_preset, "default");
        assert_eq!(data.instances[0].jvm_extra_args, "-XX:+UseG1GC");
    }

    #[test]
    fn create_default_instance_uses_4096mb_auto_zgc_and_empty_extra_args() {
        let tmp = std::env::temp_dir().join(format!("raja-default-inst-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let jar = tmp.join("beatoraja.jar");
        let file = fs::File::create(&jar).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("bms/player/beatoraja/MainLoader.class", opts)
            .unwrap();
        zip.finish().unwrap();

        let inst = build_instance_from_dir(&tmp, None);
        let _ = fs::remove_dir_all(&tmp);

        assert_eq!(inst.jvm_max_mem_mb, 4096);
        assert_eq!(inst.gc_preset, "auto-zgc");
        assert_eq!(inst.jvm_extra_args, "");
    }

    #[test]
    fn reconcile_embedded_instance_preserves_existing_jvm_and_gc_settings() {
        let tmp = std::env::temp_dir().join(format!("raja-reconcile-keep-{}", Uuid::new_v4()));
        let moved_dir = tmp.join("moved-game");
        fs::create_dir_all(&moved_dir).unwrap();
        let jar = moved_dir.join("beatoraja.jar");
        let file = fs::File::create(&jar).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("bms/player/beatoraja/MainLoader.class", opts)
            .unwrap();
        zip.finish().unwrap();

        let missing_old = tmp.join("old-game-dir").to_string_lossy().to_string();
        let mut data = LauncherData {
            language: None,
            active_instance_id: Some("inst-existing".to_string()),
            instances: vec![GameInstance {
                id: "inst-existing".to_string(),
                name: "Existing".to_string(),
                game_dir: missing_old,
                selected_core_jar: Some("missing-core.jar".to_string()),
                runtime_mode: "bundled".to_string(),
                custom_java_path: None,
                jvm_max_mem_mb: 2048,
                jvm_extra_args: "-XX:+UseG1GC".to_string(),
                process_priority: "above_normal".to_string(),
                protect_config: true,
                wasapi_mode: "off".to_string(),
                windows_raw_keyboard: false,
                audio_diagnostics: false,
                gc_preset: "default".to_string(),
                update_channel: "auto".to_string(),
                mods: vec![],
                enabled_ir_paths: vec![],
                extra_ir_dirs: vec![],
                presets: vec![],
                active_preset_id: None,
            }],
            global_custom_java_path: None,
            update_mirror_base_url: None,
            mod_feeds: Vec::new(),
        };

        let changed = reconcile_embedded_instance(&mut data, &moved_dir);
        let _ = fs::remove_dir_all(&tmp);

        assert!(changed);
        assert_eq!(data.instances[0].game_dir, moved_dir.to_string_lossy());
        assert_eq!(
            data.instances[0].selected_core_jar.as_deref(),
            Some("beatoraja.jar")
        );
        assert_eq!(data.instances[0].jvm_max_mem_mb, 2048);
        assert_eq!(data.instances[0].gc_preset, "default");
        assert_eq!(data.instances[0].jvm_extra_args, "-XX:+UseG1GC");
    }

    #[test]
    fn legacy_game_instance_json_without_gc_preset_defaults_to_default() {
        let json = r#"{
            "id": "legacy-1",
            "name": "beatoraja",
            "gameDir": "D:\\Games\\beatoraja",
            "selectedCoreJar": "beatoraja.jar",
            "runtimeMode": "bundled",
            "customJavaPath": null,
            "jvmMaxMemMb": 2048,
            "jvmExtraArgs": "-XX:+UseG1GC -XX:MaxDirectMemorySize=1G",
            "processPriority": "above_normal",
            "protectConfig": true,
            "mods": [],
            "enabledIrPaths": [],
            "extraIrDirs": [],
            "presets": [],
            "activePresetId": null
        }"#;
        let inst: GameInstance = serde_json::from_str(json).expect("legacy GameInstance should deserialize");
        assert_eq!(inst.gc_preset, "default");
        assert_eq!(inst.jvm_extra_args, "-XX:+UseG1GC -XX:MaxDirectMemorySize=1G");
        assert_eq!(inst.wasapi_mode, "off");
        assert!(!inst.windows_raw_keyboard);
        assert!(!inst.audio_diagnostics);
    }

    #[test]
    fn build_enhanced_instance_pins_beatoraja_090_and_bundled_even_with_legacy_cores() {
        let tmp = std::env::temp_dir().join(format!("raja-enh-inst-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();
        // Create fake EndlessDream.jar at root and lib/beatoraja-0.9.0.jar
        let ed_jar = tmp.join("EndlessDream.jar");
        let f1 = fs::File::create(&ed_jar).unwrap();
        let mut z1 = zip::ZipWriter::new(f1);
        let opts = zip::write::SimpleFileOptions::default();
        z1.start_file("bms/player/beatoraja/MainLoader.class", opts).unwrap();
        z1.finish().unwrap();

        let enh_jar = tmp.join("lib").join("beatoraja-e-0.9.0.jar");
        let f2 = fs::File::create(&enh_jar).unwrap();
        let mut z2 = zip::ZipWriter::new(f2);
        z2.start_file("bms/player/beatoraja/DesktopLauncher.class", opts).unwrap();
        z2.finish().unwrap();

        let inst = build_enhanced_instance_from_dir(&tmp, Some("My Enhanced".to_string()), None);
        let inst_custom =
            build_enhanced_instance_from_dir(&tmp, None, Some("lib/beatoraja-0.9.1.jar"));
        let _ = fs::remove_dir_all(&tmp);

        assert_eq!(inst.name, "My Enhanced");
        assert_eq!(inst.selected_core_jar.as_deref(), Some("lib/beatoraja-e-0.9.0.jar"));
        assert_eq!(inst.runtime_mode, "bundled");
        assert_eq!(inst.jvm_max_mem_mb, 4096);
        assert_eq!(inst.gc_preset, "auto-zgc");
        assert_eq!(inst.jvm_extra_args, "");
        assert_eq!(
            inst_custom.selected_core_jar.as_deref(),
            Some("lib/beatoraja-0.9.1.jar")
        );
    }
}
