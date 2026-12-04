use crate::crypto::{decrypt_ir_secret, encrypt_ir_secret};
use crate::models::{IrAccountEntry, PlayerConfigPayload, SysConfigPayload};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// Known Endless Dream / LR2oraja extended keys that stock `beatoraja.jar` strips on save.
const ENDLESS_DREAM_KEYS: &[&str] = &[
    "lastBootedVersion",
    "skipDecideScreen",
    "availableURL",
    "enableHttp",
    "downloadSource",
    "defaultDownloadURL",
    "overrideDownloadURL",
    "downloadDirectory",
    "monitorName",
    "webhookOption",
    "webhookName",
    "webhookAvatar",
    "webhookUrl",
    "useObsWs",
    "obsWsHost",
    "obsWsPort",
    "obsWsPass",
    "obsWsRecStopWait",
    "obsWsRecMode",
    "obsScenes",
    "obsActions",
];

const ENDLESS_DREAM_AUDIO_KEYS: &[&str] = &["normalizeVolume"];

/// Parses LibGDX JSON (which may contain trailing commas) using `json5`.
pub fn parse_tolerant_json(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    json5::from_str::<Value>(&raw)
        .map_err(|e| format!("Failed to parse JSON {}: {}", path.display(), e))
}

/// Writes pretty JSON atomically via temp file replacement.
pub fn write_json_atomic(path: &Path, value: &Value) -> Result<(), String> {
    let serialized = serde_json::to_string_pretty(value)
        .map_err(|e| format!("Failed to serialize JSON: {}", e))?;
    let tmp = path.with_extension("json.raja_tmp");
    fs::write(&tmp, serialized)
        .map_err(|e| format!("Failed to write temp file {}: {}", tmp.display(), e))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed to replace {}: {}", path.display(), e)
    })
}

/// Deep merges `patch` into `base`, preserving all existing keys in `base` not explicitly overwritten.
pub fn merge_json_non_destructive(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(base_map), Value::Object(patch_map)) => {
            for (k, v) in patch_map {
                if let Some(existing) = base_map.get_mut(k) {
                    if existing.is_object() && v.is_object() {
                        merge_json_non_destructive(existing, v);
                    } else {
                        *existing = v.clone();
                    }
                } else {
                    base_map.insert(k.clone(), v.clone());
                }
            }
        }
        (base_val, patch_val) => {
            *base_val = patch_val.clone();
        }
    }
}

pub fn read_sys_config(game_dir: &Path) -> Result<SysConfigPayload, String> {
    let path = game_dir.join("config_sys.json");
    if !path.is_file() {
        return Ok(SysConfigPayload {
            raw: Value::Object(Map::new()),
            has_endless_dream_fields: false,
        });
    }
    let raw = parse_tolerant_json(&path)?;
    let has_ed = raw
        .as_object()
        .map(|obj| ENDLESS_DREAM_KEYS.iter().any(|k| obj.contains_key(*k)))
        .unwrap_or(false);
    Ok(SysConfigPayload {
        raw,
        has_endless_dream_fields: has_ed,
    })
}

/// Non-destructively merges updated fields into `config_sys.json`.
pub fn save_sys_config(game_dir: &Path, patch: Value) -> Result<SysConfigPayload, String> {
    let path = game_dir.join("config_sys.json");
    let mut base = if path.is_file() {
        parse_tolerant_json(&path).unwrap_or_else(|_| Value::Object(Map::new()))
    } else {
        Value::Object(Map::new())
    };
    merge_json_non_destructive(&mut base, &patch);
    write_json_atomic(&path, &base)?;
    read_sys_config(game_dir)
}

/// Restores missing Endless Dream / extended keys from `config_sys.json.bak` or a pre-launch snapshot.
pub fn restore_extended_keys(
    game_dir: &Path,
    snapshot_val: &Value,
) -> Result<usize, String> {
    let path = game_dir.join("config_sys.json");
    if !path.is_file() {
        return Ok(0);
    }
    let mut current = parse_tolerant_json(&path)?;
    let Some(cur_obj) = current.as_object_mut() else {
        return Ok(0);
    };
    let Some(snap_obj) = snapshot_val.as_object() else {
        return Ok(0);
    };

    let mut restored = 0usize;
    for (k, v) in snap_obj {
        if !cur_obj.contains_key(k) {
            cur_obj.insert(k.clone(), v.clone());
            restored += 1;
        }
    }

    // Also preserve nested audio extended keys like `normalizeVolume`
    if let (Some(cur_audio), Some(snap_audio)) = (
        cur_obj.get_mut("audio").and_then(|v| v.as_object_mut()),
        snap_obj.get("audio").and_then(|v| v.as_object()),
    ) {
        for &ak in ENDLESS_DREAM_AUDIO_KEYS {
            if !cur_audio.contains_key(ak) {
                if let Some(val) = snap_audio.get(ak) {
                    cur_audio.insert(ak.to_string(), val.clone());
                    restored += 1;
                }
            }
        }
    }

    if restored > 0 {
        write_json_atomic(&path, &current)?;
    }
    Ok(restored)
}

/// Restores extended keys from `config_sys.json.bak` into `config_sys.json` on user request.
pub fn restore_from_bak(game_dir: &Path) -> Result<usize, String> {
    let bak = game_dir.join("config_sys.json.bak");
    if !bak.is_file() {
        return Err("config_sys.json.bak not found".to_string());
    }
    let snap = parse_tolerant_json(&bak)?;
    restore_extended_keys(game_dir, &snap)
}

/// Reads `player/<player_id>/config_player.json` and decrypts IR accounts.
pub fn read_player_config(game_dir: &Path, player_id: &str) -> Result<PlayerConfigPayload, String> {
    let path = game_dir
        .join("player")
        .join(player_id)
        .join("config_player.json");
    let raw = parse_tolerant_json(&path)?;

    let mut ir_accounts = Vec::new();
    let mut seen_names = HashSet::new();
    let mut duplicate_ir_count = 0usize;

    if let Some(arr) = raw.get("irconfig").and_then(|v| v.as_array()) {
        for item in arr {
            let irname = item
                .get("irname")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if irname.is_empty() {
                continue;
            }
            if !seen_names.insert(irname.clone()) {
                duplicate_ir_count += 1;
            }
            let cuserid = item.get("cuserid").and_then(|v| v.as_str()).unwrap_or("");
            let plain_uid = item.get("userid").and_then(|v| v.as_str()).unwrap_or("");
            let userid = if !cuserid.is_empty() {
                decrypt_ir_secret(cuserid).unwrap_or_else(|_| plain_uid.to_string())
            } else {
                plain_uid.to_string()
            };

            let cpassword = item.get("cpassword").and_then(|v| v.as_str()).unwrap_or("");
            let plain_pw = item.get("password").and_then(|v| v.as_str()).unwrap_or("");
            let password = if !cpassword.is_empty() {
                decrypt_ir_secret(cpassword).unwrap_or_else(|_| plain_pw.to_string())
            } else {
                plain_pw.to_string()
            };

            let irsend = item.get("irsend").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let importscore = item
                .get("importscore")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let importrival = item
                .get("importrival")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);

            ir_accounts.push(IrAccountEntry {
                irname,
                userid,
                password,
                irsend,
                importscore,
                importrival,
            });
        }
    }

    Ok(PlayerConfigPayload {
        player_id: player_id.to_string(),
        raw,
        ir_accounts,
        duplicate_ir_count,
    })
}

/// Non-destructively patches player settings (excluding `irconfig`, which has its own encrypted saver).
pub fn save_player_config_patch(
    game_dir: &Path,
    player_id: &str,
    patch: Value,
) -> Result<PlayerConfigPayload, String> {
    let path = game_dir
        .join("player")
        .join(player_id)
        .join("config_player.json");
    let mut base = parse_tolerant_json(&path)?;
    merge_json_non_destructive(&mut base, &patch);
    write_json_atomic(&path, &base)?;
    read_player_config(game_dir, player_id)
}

/// Saves IR accounts into `player/<player_id>/config_player.json` using beatoraja AES encryption
/// (`cuserid`/`cpassword` populated, plaintext `userid`/`password` cleared, duplicates deduplicated).
pub fn save_ir_accounts(
    game_dir: &Path,
    player_id: &str,
    accounts: Vec<IrAccountEntry>,
) -> Result<PlayerConfigPayload, String> {
    let path = game_dir
        .join("player")
        .join(player_id)
        .join("config_player.json");
    let mut base = parse_tolerant_json(&path)?;

    let mut deduped: Vec<IrAccountEntry> = Vec::new();
    let mut seen = HashSet::new();
    for acc in accounts {
        let name = acc.irname.trim().to_string();
        if name.is_empty() || !seen.insert(name.clone()) {
            continue;
        }
        deduped.push(IrAccountEntry {
            irname: name,
            ..acc
        });
    }

    let mut json_arr = Vec::with_capacity(deduped.len());
    for acc in deduped {
        let cuserid = encrypt_ir_secret(&acc.userid)?;
        let cpassword = encrypt_ir_secret(&acc.password)?;
        let mut obj = Map::new();
        obj.insert("irname".to_string(), Value::String(acc.irname));
        obj.insert("userid".to_string(), Value::String(String::new()));
        obj.insert("cuserid".to_string(), Value::String(cuserid));
        obj.insert("password".to_string(), Value::String(String::new()));
        obj.insert("cpassword".to_string(), Value::String(cpassword));
        obj.insert("irsend".to_string(), Value::from(acc.irsend));
        obj.insert("importscore".to_string(), Value::Bool(acc.importscore));
        obj.insert("importrival".to_string(), Value::Bool(acc.importrival));
        json_arr.push(Value::Object(obj));
    }

    if let Some(map) = base.as_object_mut() {
        map.insert("irconfig".to_string(), Value::Array(json_arr));
    }
    write_json_atomic(&path, &base)?;
    read_player_config(game_dir, player_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_libgdx_trailing_comma_json() {
        let sample = r#"{
            "playername": "Test",
            "audio": {
                "driver": "PortAudio",
                "isLoopCourseResultSound": false,
            },
        }"#;
        let val: Value = json5::from_str(sample).unwrap();
        assert_eq!(val["playername"], "Test");
        assert_eq!(val["audio"]["driver"], "PortAudio");
    }

    #[test]
    fn non_destructive_merge_preserves_unknown_keys() {
        let mut base: Value = serde_json::json!({
            "windowWidth": 1920,
            "useObsWs": true,
            "audio": {
                "driver": "PortAudio",
                "normalizeVolume": true
            }
        });
        let patch: Value = serde_json::json!({
            "windowWidth": 2560,
            "audio": {
                "driver": "OpenAL"
            }
        });
        merge_json_non_destructive(&mut base, &patch);
        assert_eq!(base["windowWidth"], 2560);
        assert_eq!(base["useObsWs"], true);
        assert_eq!(base["audio"]["driver"], "OpenAL");
        assert_eq!(base["audio"]["normalizeVolume"], true);
    }
}
