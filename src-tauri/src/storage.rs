use crate::models::{GameInstance, LauncherData};
use crate::runtime::exe_dir;
use crate::scanner::scan_game_directory;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Determines where `launcher_data.json` is stored:
/// 1. Portable mode: if exe dir contains `portable.flag`, `launcher_data.json`, `beatoraja.jar`, or `config_sys.json`, store alongside exe.
/// 2. Otherwise store in `%APPDATA%\RajaLauncher\launcher_data.json` (or fallback to exe dir).
pub fn data_file_path() -> PathBuf {
    let exe_d = exe_dir();
    let portable_markers = [
        exe_d.join("portable.flag"),
        exe_d.join("launcher_data.json"),
        exe_d.join("beatoraja.jar"),
        exe_d.join("config_sys.json"),
    ];
    if portable_markers.iter().any(|p| p.exists()) {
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

/// Builds a fresh `GameInstance` from a game directory path, auto-populating core JAR, mods, and active IRs.
pub fn build_instance_from_dir(game_dir: &Path, custom_name: Option<String>) -> GameInstance {
    let scan = scan_game_directory(game_dir, &[], None);
    let name = custom_name.unwrap_or_else(|| {
        game_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "beatoraja".to_string())
    });

    // Prefer latest Endless Dream, else LR2oraja, else beatoraja.jar
    let selected_core_jar = scan
        .core_jars
        .iter()
        .find(|j| j.variant == "endlessdream")
        .or_else(|| scan.core_jars.iter().find(|j| j.variant == "lr2oraja"))
        .or_else(|| scan.core_jars.first())
        .map(|j| j.rel_path.clone());

    // Default-enable IR plugins in `ir/` that are active `.jar` (not `.jarr` disabled)
    let enabled_ir_paths: Vec<String> = scan
        .ir_plugins
        .iter()
        .filter(|ir| ir.source_dir.eq_ignore_ascii_case("ir") && !ir.is_renamed_disabled)
        .map(|ir| ir.rel_path.clone())
        .collect();

    // Pick runtime mode: bundled if exists, else game_jre if exists, else system
    let runtime_mode = if scan.runtimes.iter().any(|r| r.source == "bundled" && r.exists) {
        "bundled"
    } else if scan.runtimes.iter().any(|r| r.source == "game_jre" && r.exists) {
        "game_jre"
    } else {
        "system"
    }
    .to_string();

    GameInstance {
        id: Uuid::new_v4().to_string(),
        name,
        game_dir: game_dir.to_string_lossy().to_string(),
        selected_core_jar,
        runtime_mode,
        custom_java_path: None,
        jvm_max_mem_mb: 2048,
        jvm_extra_args: "-XX:+UseG1GC".to_string(),
        process_priority: "above_normal".to_string(),
        protect_config: true,
        mods: scan.discovered_mods,
        enabled_ir_paths,
        extra_ir_dirs: Vec::new(),
        presets: Vec::new(),
        active_preset_id: None,
    }
}

/// Loads `LauncherData` from disk; if empty and portable game dir is detected next to exe, auto-adds it.
pub fn load_launcher_data() -> LauncherData {
    let path = data_file_path();
    let mut data = if let Ok(raw) = fs::read_to_string(&path) {
        serde_json::from_str::<LauncherData>(&raw).unwrap_or_default()
    } else {
        LauncherData::default()
    };

    // Portable auto-discovery: if exe is placed inside a beatoraja folder and instances is empty
    if data.instances.is_empty() {
        let exe_d = exe_dir();
        if exe_d.join("beatoraja.jar").is_file() || exe_d.join("config_sys.json").is_file() {
            let inst = build_instance_from_dir(&exe_d, None);
            data.active_instance_id = Some(inst.id.clone());
            data.instances.push(inst);
            let _ = save_launcher_data(&data);
        }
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
/// - Migrates legacy `raja-songreq-agent.jar` enabled state onto newly discovered `mod/songreq/songrequest.jar`
/// - Refreshes manifest metadata (`version` / `premain_class`) for surviving auto-discovered entries
/// - Appends newly discovered JARs without losing existing user settings
pub fn merge_discovered_mods(instance: &mut GameInstance) {
    let game_dir = Path::new(&instance.game_dir);
    let discovered = crate::scanner::discover_mod_agents(game_dir);

    let has_new_songreq = discovered.iter().any(|d| {
        crate::songreq::is_songreq_jar_path(&d.jar_path)
            && !crate::songreq::is_legacy_songreq_jar_path(&d.jar_path)
    }) || instance.mods.iter().any(|m| {
        crate::songreq::is_songreq_jar_path(&m.jar_path)
            && !crate::songreq::is_legacy_songreq_jar_path(&m.jar_path)
            && {
                let p = Path::new(&m.jar_path);
                let abs = if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    game_dir.join(p)
                };
                !m.auto_discovered || abs.is_file()
            }
    });

    let mut legacy_songreq_was_enabled = false;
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
        let is_legacy = crate::songreq::is_legacy_songreq_jar_path(&m.jar_path);
        let keep = abs.is_file() && !(is_legacy && has_new_songreq);
        if !keep && is_legacy && m.enabled {
            legacy_songreq_was_enabled = true;
        }
        keep
    });

    for mut d in discovered {
        if has_new_songreq && crate::songreq::is_legacy_songreq_jar_path(&d.jar_path) {
            continue;
        }
        let d_norm = d.jar_path.replace('\\', "/");
        if let Some(existing) = instance
            .mods
            .iter_mut()
            .find(|m| m.jar_path.replace('\\', "/").eq_ignore_ascii_case(&d_norm))
        {
            if existing.auto_discovered {
                existing.version = d.version;
                existing.premain_class = d.premain_class;
                if legacy_songreq_was_enabled
                    && crate::songreq::is_songreq_jar_path(&existing.jar_path)
                    && !crate::songreq::is_legacy_songreq_jar_path(&existing.jar_path)
                {
                    existing.enabled = true;
                }
            }
        } else {
            if legacy_songreq_was_enabled
                && crate::songreq::is_songreq_jar_path(&d.jar_path)
                && !crate::songreq::is_legacy_songreq_jar_path(&d.jar_path)
            {
                d.enabled = true;
            }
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
        fs::create_dir_all(tmp.join("songreq")).unwrap();
        let kept_jar = tmp.join("songreq").join("keep-agent.jar");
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
                },
                ModAgentConfig {
                    id: "auto:songreq/keep-agent.jar".to_string(),
                    name: "keep".to_string(),
                    jar_path: "songreq/keep-agent.jar".to_string(),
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
        assert_eq!(inst.mods[0].jar_path, "songreq/keep-agent.jar");
        assert!(inst.mods[0].enabled);
        assert_eq!(inst.mods[0].agent_args, "foo=bar");
    }

    fn write_test_agent_jar(path: &Path, premain: &str) {
        use std::io::Write;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let file = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("META-INF/MANIFEST.MF", opts).unwrap();
        let mf = format!(
            "Manifest-Version: 1.0\r\nPremain-Class: {}\r\nImplementation-Version: 1.0.0\r\n\r\n",
            premain
        );
        zip.write_all(mf.as_bytes()).unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn merge_discovered_mods_migrates_legacy_songreq_enabled_state() {
        let tmp = std::env::temp_dir().join(format!("raja-mod-mig-{}", Uuid::new_v4()));
        let new_jar = tmp.join("mod").join("songreq").join("songrequest.jar");
        write_test_agent_jar(&new_jar, "raja.songreq.AgentMain");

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
            mods: vec![ModAgentConfig {
                id: "auto:songreq/raja-songreq-agent.jar".to_string(),
                name: "Raja Song Request".to_string(),
                jar_path: "songreq/raja-songreq-agent.jar".to_string(),
                enabled: true,
                agent_args: String::new(),
                extra_classpath: vec![],
                extra_jvm_args: vec![],
                pre_launch_cmd: String::new(),
                kill_companion_on_exit: true,
                premain_class: Some("raja.songreq.AgentMain".to_string()),
                version: Some("1.0.0".to_string()),
                description: String::new(),
                auto_discovered: true,
            }],
            enabled_ir_paths: vec![],
            extra_ir_dirs: vec![],
            presets: vec![],
            active_preset_id: None,
        };

        merge_discovered_mods(&mut inst);
        let _ = fs::remove_dir_all(&tmp);

        assert_eq!(inst.mods.len(), 1);
        assert_eq!(inst.mods[0].jar_path, "mod/songreq/songrequest.jar");
        assert_eq!(inst.mods[0].name, "songrequest");
        assert!(
            inst.mods[0].enabled,
            "Expected enabled=true to migrate from pruned legacy raja-songreq-agent.jar"
        );
    }

    #[test]
    fn merge_discovered_mods_deduplicates_legacy_songreq_when_both_jars_exist() {
        let tmp = std::env::temp_dir().join(format!("raja-mod-dedup-{}", Uuid::new_v4()));
        write_test_agent_jar(
            &tmp.join("songreq").join("raja-songreq-agent.jar"),
            "raja.songreq.AgentMain",
        );
        write_test_agent_jar(
            &tmp.join("mod").join("songreq").join("songrequest.jar"),
            "raja.songreq.AgentMain",
        );

        let mut inst = GameInstance {
            id: "t3".to_string(),
            name: "Test".to_string(),
            game_dir: tmp.to_string_lossy().to_string(),
            selected_core_jar: None,
            runtime_mode: "bundled".to_string(),
            custom_java_path: None,
            jvm_max_mem_mb: 2048,
            jvm_extra_args: String::new(),
            process_priority: "normal".to_string(),
            protect_config: true,
            mods: vec![ModAgentConfig {
                id: "auto:songreq/raja-songreq-agent.jar".to_string(),
                name: "raja-songreq-agent".to_string(),
                jar_path: "songreq/raja-songreq-agent.jar".to_string(),
                enabled: true,
                agent_args: String::new(),
                extra_classpath: vec![],
                extra_jvm_args: vec![],
                pre_launch_cmd: String::new(),
                kill_companion_on_exit: true,
                premain_class: Some("raja.songreq.AgentMain".to_string()),
                version: Some("1.0.0".to_string()),
                description: String::new(),
                auto_discovered: true,
            }],
            enabled_ir_paths: vec![],
            extra_ir_dirs: vec![],
            presets: vec![],
            active_preset_id: None,
        };

        merge_discovered_mods(&mut inst);
        let _ = fs::remove_dir_all(&tmp);

        assert_eq!(inst.mods.len(), 1);
        assert_eq!(inst.mods[0].jar_path, "mod/songreq/songrequest.jar");
        assert!(inst.mods[0].enabled);
    }
}
