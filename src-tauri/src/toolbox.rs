use crate::models::ToolboxActionResult;
use chrono::Local;
use std::fs;
use std::path::Path;

/// Backs up `<player_root>/<player_id>/score.db` (and `scoredatalog.db` / `scorelog.db` if present)
/// into `<player_root>/<player_id>/backups/<timestamp>/`.
pub fn backup_score_db(game_dir: &Path, player_id: &str) -> Result<ToolboxActionResult, String> {
    let player_dir = crate::config::resolve_player_dir(game_dir, player_id)?;
    if !player_dir.is_dir() {
        return Err(format!("Player folder not found: {}", player_dir.display()));
    }
    let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
    let backup_dir = player_dir.join("backups").join(&stamp);
    fs::create_dir_all(&backup_dir)
        .map_err(|e| format!("Failed to create backup folder: {}", e))?;

    let targets = [
        "score.db",
        "scoredatalog.db",
        "scorelog.db",
        "config_player.json",
    ];
    let mut copied = Vec::new();
    for name in targets {
        let src = player_dir.join(name);
        if src.is_file() {
            let dst = backup_dir.join(name);
            fs::copy(&src, &dst)
                .map_err(|e| format!("Failed to copy {}: {}", name, e))?;
            copied.push(name);
        }
    }

    Ok(ToolboxActionResult {
        success: true,
        message: format!("Backed up {} file(s)", copied.len()),
        detail: Some(backup_dir.to_string_lossy().to_string()),
    })
}

/// Removes stale `*.lck` lock files in the game root (left behind by Java logging after crashes).
pub fn clean_lock_files(game_dir: &Path) -> Result<ToolboxActionResult, String> {
    let entries = fs::read_dir(game_dir)
        .map_err(|e| format!("Failed to read game dir: {}", e))?;
    let mut removed = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(ext) = p.extension() {
                if ext.eq_ignore_ascii_case("lck") {
                    if fs::remove_file(&p).is_ok() {
                        removed.push(entry.file_name().to_string_lossy().to_string());
                    }
                }
            }
        }
    }
    Ok(ToolboxActionResult {
        success: true,
        message: format!("Removed {} .lck file(s)", removed.len()),
        detail: if removed.is_empty() {
            None
        } else {
            Some(removed.join(", "))
        },
    })
}

/// Reads the tail of a log file in the game directory (e.g. `beatoraja_log.xml`, `endlessdream.log`, `lumi-agent.log`).
pub fn read_game_log_file(game_dir: &Path, file_name: &str) -> Result<String, String> {
    // Only allow safe file names directly inside game_dir
    if file_name.contains("..") || file_name.contains('/') || file_name.contains('\\') {
        return Err("Invalid log file name".to_string());
    }
    let path = game_dir.join(file_name);
    if !path.is_file() {
        return Ok(String::new());
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    // Return up to the last 40KB so UI stays snappy
    if raw.len() > 40_000 {
        let start = raw.len() - 40_000;
        let aligned = raw.ceil_char_boundary(start);
        Ok(raw[aligned..].to_string())
    } else {
        Ok(raw)
    }
}

/// Lists available log files in the game root directory.
pub fn list_log_files(game_dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(game_dir) else {
        return Vec::new();
    };
    let mut logs = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        if lower.ends_with(".log")
            || (lower.starts_with("beatoraja_log") && !lower.ends_with(".lck"))
        {
            logs.push(name);
        }
    }
    logs.sort();
    logs
}
