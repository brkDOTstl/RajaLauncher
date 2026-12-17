use crate::crypto::{decrypt_ir_secret, encrypt_ir_secret};
use crate::models::{
    IrAccountEntry, PlayerConfigPayload, PlayerProfileSummary, SysConfigPayload,
};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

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

/// Matches beatoraja 0.9.0 `PlayerConfig.MAX_PLAYER_NAME_LENGTH = 64` (UTF-16 code units).
pub const MAX_PLAYER_UTF16_LEN: usize = 64;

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

fn load_optional_json_object(path: &Path) -> Result<Option<Value>, String> {
    match fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Failed to inspect {}: {}", path.display(), e)),
        Ok(meta) if !meta.is_file() => {
            return Err(format!("Expected file at {}", path.display()));
        }
        Ok(_) => {}
    }
    let raw = parse_tolerant_json(path)?;
    if !raw.is_object() {
        return Err(format!("Invalid JSON object in {}", path.display()));
    }
    Ok(Some(raw))
}

pub fn read_sys_config(game_dir: &Path) -> Result<SysConfigPayload, String> {
    let path = game_dir.join("config_sys.json");
    let Some(raw) = load_optional_json_object(&path)? else {
        return Ok(SysConfigPayload {
            raw: Value::Object(Map::new()),
            has_endless_dream_fields: false,
        });
    };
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
    if !patch.is_object() {
        return Err("Patch payload must be a JSON object".to_string());
    }
    let path = game_dir.join("config_sys.json");
    let mut base =
        load_optional_json_object(&path)?.unwrap_or_else(|| Value::Object(Map::new()));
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

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches([' ', '.'])
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Validates a player profile folder ID against path traversal and unsafe filesystem characters.
pub fn validate_player_id(player_id: &str) -> Result<&str, String> {
    if player_id.is_empty() {
        return Err("Player ID cannot be empty".to_string());
    }
    if player_id != player_id.trim() {
        return Err("Player ID cannot have leading or trailing whitespace".to_string());
    }
    if player_id == "."
        || player_id == ".."
        || player_id.starts_with('.')
        || player_id.ends_with('.')
    {
        return Err("Player ID cannot be '.' or '..' or start/end with '.'".to_string());
    }
    if player_id.encode_utf16().count() > MAX_PLAYER_UTF16_LEN {
        return Err(format!(
            "Player ID cannot exceed {} UTF-16 code units",
            MAX_PLAYER_UTF16_LEN
        ));
    }
    if player_id.chars().any(|c| {
        matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*') || c.is_control()
    }) {
        return Err("Player ID contains invalid path or control characters".to_string());
    }
    if is_windows_reserved_name(player_id) {
        return Err(format!(
            "Player ID '{}' is a reserved Windows device name",
            player_id
        ));
    }
    Ok(player_id)
}

/// Validates a player profile display name (`name` in `config_player.json`).
pub fn validate_player_display_name(display_name: &str) -> Result<&str, String> {
    let clean = display_name.trim();
    if clean.is_empty() {
        return Err("Display name cannot be empty".to_string());
    }
    if clean.encode_utf16().count() > MAX_PLAYER_UTF16_LEN {
        return Err(format!(
            "Display name cannot exceed {} UTF-16 code units",
            MAX_PLAYER_UTF16_LEN
        ));
    }
    Ok(clean)
}

/// Resolves the root directory containing player profile folders from `config_sys.json` `playerpath`.
/// Falls back to `<game_dir>/player` if `config_sys.json` does not exist or `playerpath` is missing,
/// empty, or whitespace. Fails closed on unreadable, corrupt, or non-object `config_sys.json`.
pub fn resolve_player_root(game_dir: &Path) -> Result<PathBuf, String> {
    let sys_path = game_dir.join("config_sys.json");
    let Some(raw) = load_optional_json_object(&sys_path)? else {
        return Ok(game_dir.join("player"));
    };
    let obj = raw
        .as_object()
        .ok_or_else(|| format!("Invalid JSON object in {}", sys_path.display()))?;
    if let Some(player_path) = obj.get("playerpath").and_then(|v| v.as_str()) {
        let trimmed = player_path.trim();
        if !trimmed.is_empty() {
            let candidate = Path::new(trimmed);
            return Ok(if candidate.is_absolute() {
                candidate.to_path_buf()
            } else {
                game_dir.join(candidate)
            });
        }
    }
    Ok(game_dir.join("player"))
}

/// Resolves and validates `<player_root>/<player_id>`.
pub fn resolve_player_dir(game_dir: &Path, player_id: &str) -> Result<PathBuf, String> {
    let valid_id = validate_player_id(player_id)?;
    Ok(resolve_player_root(game_dir)?.join(valid_id))
}

/// Reads `<player_root>/<player_id>/config_player.json` and decrypts IR accounts.
pub fn read_player_config(game_dir: &Path, player_id: &str) -> Result<PlayerConfigPayload, String> {
    let valid_id = validate_player_id(player_id)?;
    let path = resolve_player_dir(game_dir, valid_id)?.join("config_player.json");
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
        player_id: valid_id.to_string(),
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
    let valid_id = validate_player_id(player_id)?;
    let path = resolve_player_dir(game_dir, valid_id)?.join("config_player.json");
    let mut base = parse_tolerant_json(&path)?;
    if !base.is_object() {
        return Err(format!("Invalid JSON object in {}", path.display()));
    }
    if !base.is_object() {
        return Err(format!("Invalid JSON object in {}", path.display()));
    }
    merge_json_non_destructive(&mut base, &patch);
    write_json_atomic(&path, &base)?;
    read_player_config(game_dir, valid_id)
}

/// Saves IR accounts into `<player_root>/<player_id>/config_player.json` using beatoraja AES encryption
/// (`cuserid`/`cpassword` populated, plaintext `userid`/`password` cleared, duplicates deduplicated).
pub fn save_ir_accounts(
    game_dir: &Path,
    player_id: &str,
    accounts: Vec<IrAccountEntry>,
) -> Result<PlayerConfigPayload, String> {
    let valid_id = validate_player_id(player_id)?;
    let path = resolve_player_dir(game_dir, valid_id)?.join("config_player.json");
    let mut base = parse_tolerant_json(&path)?;
    if !base.is_object() {
        return Err(format!("Invalid JSON object in {}", path.display()));
    }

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
    read_player_config(game_dir, valid_id)
}

#[derive(Clone)]
pub struct DisabledIrBackup {
    pub irname: String,
    pub cuserid: Option<String>,
    pub cpassword: Option<String>,
    pub non_sensitive_settings: Map<String, Value>,
}

impl fmt::Debug for DisabledIrBackup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys: Vec<&str> = self
            .non_sensitive_settings
            .keys()
            .map(String::as_str)
            .collect();
        f.debug_struct("DisabledIrBackup")
            .field("irname", &self.irname)
            .field("cuserid", &self.cuserid.as_ref().map(|_| "[REDACTED]"))
            .field("cpassword", &self.cpassword.as_ref().map(|_| "[REDACTED]"))
            .field("non_sensitive_keys", &keys)
            .finish()
    }
}

#[derive(Clone)]
pub struct DisabledIrGuardSnapshot {
    pub player_id: String,
    pub player_cfg_path: PathBuf,
    pub ordered_ir_names: Vec<String>,
    pub disabled_entries: Vec<DisabledIrBackup>,
    pub enabled_ir_names: HashSet<String>,
}

impl fmt::Debug for DisabledIrGuardSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DisabledIrGuardSnapshot")
            .field("player_id", &self.player_id)
            .field("player_cfg_path", &self.player_cfg_path)
            .field("ordered_ir_names", &self.ordered_ir_names)
            .field("disabled_entries", &self.disabled_entries)
            .field("enabled_ir_names", &self.enabled_ir_names)
            .finish()
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    None | Some(Component::ParentDir | Component::RootDir | Component::Prefix(_))
                ) {
                    out.pop();
                } else if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_))
                ) {
                    out.push(comp);
                }
            }
            _ => out.push(comp),
        }
    }
    out
}

fn canonicalize_or_normalize(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| normalize_path(path))
}

fn entry_irname(entry: &Value) -> Option<&str> {
    entry
        .get("irname")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
}

fn non_empty_str_field<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
}

fn build_disabled_ir_backup(irname: &str, entry: &Value) -> DisabledIrBackup {
    let mut cuserid = None;
    let mut cpassword = None;
    let mut non_sensitive_settings = Map::new();

    if let Some(obj) = entry.as_object() {
        cuserid = non_empty_str_field(obj, "cuserid").map(str::to_string);
        cpassword = non_empty_str_field(obj, "cpassword").map(str::to_string);
        for (k, v) in obj {
            if !matches!(
                k.as_str(),
                "irname" | "cuserid" | "cpassword" | "userid" | "password"
            ) {
                non_sensitive_settings.insert(k.clone(), v.clone());
            }
        }
    }

    DisabledIrBackup {
        irname: irname.to_string(),
        cuserid,
        cpassword,
        non_sensitive_settings,
    }
}

fn backfill_disabled_ir_entry(backup: &DisabledIrBackup, post_entry: &mut Value) -> bool {
    let Some(post_obj) = post_entry.as_object_mut() else {
        return false;
    };

    let post_cuid = non_empty_str_field(post_obj, "cuserid").map(str::to_string);
    let post_cpw = non_empty_str_field(post_obj, "cpassword").map(str::to_string);
    let post_plain_uid_exists = non_empty_str_field(post_obj, "userid").is_some();
    let post_plain_pw_exists = non_empty_str_field(post_obj, "password").is_some();

    let post_has_uid = post_cuid.is_some() || post_plain_uid_exists;
    let post_has_pw = post_cpw.is_some() || post_plain_pw_exists;

    let uid_conflict = match (backup.cuserid.as_deref(), post_cuid.as_deref()) {
        (Some(b_uid), Some(p_uid)) => b_uid != p_uid,
        (_, None) => post_plain_uid_exists,
        (None, Some(_)) => true,
    };
    let pw_conflict = match (backup.cpassword.as_deref(), post_cpw.as_deref()) {
        (Some(b_pw), Some(p_pw)) => b_pw != p_pw,
        (_, None) => post_plain_pw_exists,
        (None, Some(_)) => true,
    };

    let mut modified = false;
    if !post_has_uid && !pw_conflict {
        if let Some(ref cuid) = backup.cuserid {
            post_obj.insert("cuserid".to_string(), Value::String(cuid.clone()));
            modified = true;
        }
    }
    if !post_has_pw && !uid_conflict {
        if let Some(ref cpw) = backup.cpassword {
            post_obj.insert("cpassword".to_string(), Value::String(cpw.clone()));
            modified = true;
        }
    }

    modified
}

fn reconstruct_disabled_ir_entry(backup: &DisabledIrBackup) -> Value {
    let mut obj = backup.non_sensitive_settings.clone();
    obj.insert("irname".to_string(), Value::String(backup.irname.clone()));
    if let Some(ref cuid) = backup.cuserid {
        obj.insert("cuserid".to_string(), Value::String(cuid.clone()));
    }
    if let Some(ref cpw) = backup.cpassword {
        obj.insert("cpassword".to_string(), Value::String(cpw.clone()));
    }
    Value::Object(obj)
}

/// Captures sanitized disabled `irconfig` entries and binds the resolved player config path in memory
/// when at least one stored IR account is disabled for this launch. Never decrypts credentials, never
/// stores plaintext legacy fields, and never writes extra files to disk.
pub fn capture_disabled_ir_snapshot(
    game_dir: &Path,
    enabled_ir_names: HashSet<String>,
) -> Result<Option<DisabledIrGuardSnapshot>, String> {
    let sys_path = game_dir.join("config_sys.json");
    let Some(sys_val) = load_optional_json_object(&sys_path)? else {
        return Ok(None);
    };
    let Some(raw_player_id) = sys_val
        .get("playername")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    else {
        return Ok(None);
    };
    let player_id = validate_player_id(raw_player_id)?.to_string();
    let raw_cfg_path = resolve_player_dir(game_dir, &player_id)?.join("config_player.json");
    let Some(player_val) = load_optional_json_object(&raw_cfg_path)? else {
        return Ok(None);
    };
    let player_cfg_path = canonicalize_or_normalize(&raw_cfg_path);
    let Some(ir_arr) = player_val.get("irconfig").and_then(|v| v.as_array()) else {
        return Ok(None);
    };

    let mut ordered_ir_names = Vec::new();
    let mut disabled_entries = Vec::new();
    let mut seen_names = HashSet::new();

    for entry in ir_arr {
        let Some(irname) = entry_irname(entry) else {
            continue;
        };
        if !seen_names.insert(irname.to_string()) {
            continue;
        }
        ordered_ir_names.push(irname.to_string());
        if !enabled_ir_names.contains(irname) {
            disabled_entries.push(build_disabled_ir_backup(irname, entry));
        }
    }

    if disabled_entries.is_empty() {
        return Ok(None);
    }

    Ok(Some(DisabledIrGuardSnapshot {
        player_id,
        player_cfg_path,
        ordered_ir_names,
        disabled_entries,
        enabled_ir_names,
    }))
}

/// Restores disabled IR accounts in the snapshot-bound `config_player.json` if they were
/// dropped or had credentials wiped during the game session, preserving relative order, in-session edits,
/// and never writing across profiles or mixing mismatched identities.
pub fn restore_disabled_ir_accounts(
    game_dir: &Path,
    snapshot: &DisabledIrGuardSnapshot,
) -> Result<usize, String> {
    if !snapshot.player_cfg_path.is_file() {
        return Ok(0);
    }
    let sys_path = game_dir.join("config_sys.json");
    let sys_val = match load_optional_json_object(&sys_path) {
        Ok(Some(val)) => val,
        Ok(None) | Err(_) => return Ok(0),
    };
    let current_player_id = sys_val
        .get("playername")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());
    if current_player_id != Some(snapshot.player_id.as_str()) {
        return Ok(0);
    }
    let Ok(current_player_dir) = resolve_player_dir(game_dir, &snapshot.player_id) else {
        return Ok(0);
    };
    let current_cfg_path = current_player_dir.join("config_player.json");
    if canonicalize_or_normalize(&current_cfg_path)
        != canonicalize_or_normalize(&snapshot.player_cfg_path)
    {
        return Ok(0);
    }

    let Some(mut player_val) = load_optional_json_object(&snapshot.player_cfg_path)? else {
        return Ok(0);
    };
    let Some(player_obj) = player_val.as_object_mut() else {
        return Err(format!(
            "Invalid JSON object in {}",
            snapshot.player_cfg_path.display()
        ));
    };

    let mut post_irconfig: Vec<Value> = match player_obj.get("irconfig") {
        Some(Value::Array(arr)) => arr.clone(),
        Some(Value::Null) | None => Vec::new(),
        Some(_) => {
            return Err(format!(
                "Invalid non-array irconfig in {}",
                snapshot.player_cfg_path.display()
            ));
        }
    };

    let mut pre_index_by_name: HashMap<&str, usize> = HashMap::new();
    for (idx, name) in snapshot.ordered_ir_names.iter().enumerate() {
        pre_index_by_name.entry(name.as_str()).or_insert(idx);
    }

    let mut restored = 0usize;
    for backup in &snapshot.disabled_entries {
        let irname = backup.irname.as_str();
        if snapshot.enabled_ir_names.contains(irname) {
            continue;
        }

        if let Some(existing_pos) = post_irconfig
            .iter()
            .position(|post_entry| entry_irname(post_entry) == Some(irname))
        {
            if backfill_disabled_ir_entry(backup, &mut post_irconfig[existing_pos]) {
                restored += 1;
            }
        } else {
            let pre_idx = pre_index_by_name
                .get(irname)
                .copied()
                .unwrap_or(usize::MAX);
            let insert_pos = post_irconfig
                .iter()
                .position(|post_entry| {
                    entry_irname(post_entry)
                        .and_then(|name| pre_index_by_name.get(name).copied())
                        .map(|post_pre_idx| post_pre_idx > pre_idx)
                        .unwrap_or(false)
                })
                .unwrap_or(post_irconfig.len());
            post_irconfig.insert(insert_pos, reconstruct_disabled_ir_entry(backup));
            restored += 1;
        }
    }

    if restored == 0 {
        return Ok(0);
    }

    player_obj.insert("irconfig".to_string(), Value::Array(post_irconfig));
    write_json_atomic(&snapshot.player_cfg_path, &player_val)?;
    Ok(restored)
}

/// Switches the active launch player in `config_sys.json` (`playername`) non-destructively and
/// re-reads `config_sys.json` to verify persistence.
pub fn switch_active_player(game_dir: &Path, player_id: &str) -> Result<SysConfigPayload, String> {
    let valid_id = validate_player_id(player_id)?;
    let cfg_path = resolve_player_dir(game_dir, valid_id)?.join("config_player.json");
    if !cfg_path.is_file() {
        return Err(format!(
            "Player profile '{}' does not exist ({})",
            valid_id,
            cfg_path.display()
        ));
    }

    let _ = save_sys_config(game_dir, json!({ "playername": valid_id }))?;
    let verified = read_sys_config(game_dir)?;
    let persisted = verified.raw.get("playername").and_then(|v| v.as_str());
    if persisted != Some(valid_id) {
        return Err(format!(
            "Failed to verify persisted playername (expected '{}', got {:?})",
            valid_id, persisted
        ));
    }
    Ok(verified)
}

/// Safely creates a new player profile folder and `config_player.json`.
/// Never overwrites an existing player folder or `score*.db`.
pub fn create_player_profile(
    game_dir: &Path,
    player_id: &str,
    display_name: Option<&str>,
    activate: bool,
) -> Result<Vec<PlayerProfileSummary>, String> {
    if !game_dir.is_dir() {
        return Err(format!("Game directory not found: {}", game_dir.display()));
    }
    let valid_id = validate_player_id(player_id)?;
    let clean_display_name = match display_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => validate_player_display_name(name)?,
        None => valid_id,
    };
    let player_root = resolve_player_root(game_dir)?;
    let target_dir = player_root.join(valid_id);
    if target_dir.exists() {
        return Err(format!(
            "Player profile '{}' already exists at {}",
            valid_id,
            target_dir.display()
        ));
    }
    if player_root.is_dir() {
        let lower_id = valid_id.to_lowercase();
        let entries = fs::read_dir(&player_root)
            .map_err(|e| format!("Failed to read player root {}: {}", player_root.display(), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| {
                format!("Failed to inspect player root {}: {}", player_root.display(), e)
            })?;
            if entry.file_name().to_string_lossy().to_lowercase() == lower_id {
                return Err(format!(
                    "Player profile '{}' already exists (conflicts with '{}') in {}",
                    valid_id,
                    entry.file_name().to_string_lossy(),
                    player_root.display()
                ));
            }
        }
    }

    fs::create_dir_all(&player_root)
        .map_err(|e| format!("Failed to create player root {}: {}", player_root.display(), e))?;
    fs::create_dir(&target_dir)
        .map_err(|e| format!("Failed to create player folder {}: {}", target_dir.display(), e))?;

    let cfg_path = target_dir.join("config_player.json");
    write_json_atomic(&cfg_path, &json!({ "name": clean_display_name }))?;

    if activate {
        switch_active_player(game_dir, valid_id)?;
    }

    Ok(crate::scanner::discover_players(game_dir))
}

/// Updates ONLY `name` in `<player_root>/<player_id>/config_player.json` without renaming the folder
/// or touching `score*.db`.
pub fn rename_player_display_name(
    game_dir: &Path,
    player_id: &str,
    display_name: &str,
) -> Result<Vec<PlayerProfileSummary>, String> {
    let valid_id = validate_player_id(player_id)?;
    let clean_display_name = validate_player_display_name(display_name)?;

    save_player_config_patch(game_dir, valid_id, json!({ "name": clean_display_name }))?;
    Ok(crate::scanner::discover_players(game_dir))
}

#[tauri::command]
pub fn switch_active_player_cmd(
    game_dir: String,
    player_id: String,
) -> Result<SysConfigPayload, String> {
    switch_active_player(Path::new(&game_dir), &player_id)
}

#[tauri::command]
pub fn create_player_profile_cmd(
    game_dir: String,
    player_id: String,
    display_name: Option<String>,
    activate: bool,
) -> Result<Vec<PlayerProfileSummary>, String> {
    create_player_profile(
        Path::new(&game_dir),
        &player_id,
        display_name.as_deref(),
        activate,
    )
}

#[tauri::command]
pub fn rename_player_display_name_cmd(
    game_dir: String,
    player_id: String,
    display_name: String,
) -> Result<Vec<PlayerProfileSummary>, String> {
    rename_player_display_name(Path::new(&game_dir), &player_id, &display_name)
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

    #[test]
    fn custom_playerpath_respected_across_all_player_modules() {
        let tmp = std::env::temp_dir().join(format!("raja-playerpath-{}", uuid::Uuid::new_v4()));
        let custom_root = tmp.join("profiles").join("custom");
        let p_dir = custom_root.join("p1");
        fs::create_dir_all(&p_dir).unwrap();

        fs::write(
            tmp.join("config_sys.json"),
            r#"{
                "playerpath": "profiles/custom",
                "playername": "p1",
            }"#,
        )
        .unwrap();

        fs::write(
            p_dir.join("config_player.json"),
            r#"{
                "name": "Custom Display",
                "skin": [
                    { "path": "skin/ModernChic/play7.luaskin", "properties": { "option": [], "file": [], "offset": [] } }
                ],
                "irconfig": [],
            }"#,
        )
        .unwrap();
        fs::write(p_dir.join("score.db"), b"sqlite-dummy").unwrap();

        // Relative playerpath
        assert_eq!(resolve_player_root(&tmp).unwrap(), tmp.join("profiles/custom"));
        let discovered = crate::scanner::discover_players(&tmp);
        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered[0].id, "p1");
        assert_eq!(discovered[0].name, "Custom Display");
        assert!(discovered[0].has_score_db);

        let cfg = read_player_config(&tmp, "p1").unwrap();
        assert_eq!(cfg.raw["name"], "Custom Display");

        let skins = crate::skins::read_player_skins(&tmp, "p1").unwrap();
        assert_eq!(skins.len(), 1);
        assert_eq!(skins[0].path, "skin/ModernChic/play7.luaskin");

        let backup = crate::toolbox::backup_score_db(&tmp, "p1").unwrap();
        assert!(backup.success);
        assert!(backup.message.contains("2 file(s)"));

        // Absolute playerpath
        let abs_root = std::env::temp_dir().join(format!("raja-abs-playerpath-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(abs_root.join("abs_p")).unwrap();
        fs::write(
            abs_root.join("abs_p").join("config_player.json"),
            r#"{ "name": "Abs Player" }"#,
        )
        .unwrap();
        save_sys_config(
            &tmp,
            serde_json::json!({ "playerpath": abs_root.to_string_lossy().to_string() }),
        )
        .unwrap();
        assert_eq!(resolve_player_root(&tmp).unwrap(), abs_root);
        let abs_discovered = crate::scanner::discover_players(&tmp);
        assert_eq!(abs_discovered.len(), 1);
        assert_eq!(abs_discovered[0].id, "abs_p");

        // Whitespace / missing playerpath falls back to game_dir/player
        save_sys_config(&tmp, serde_json::json!({ "playerpath": "   " })).unwrap();
        assert_eq!(resolve_player_root(&tmp).unwrap(), tmp.join("player"));

        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_dir_all(&abs_root);
    }

    #[test]
    fn switch_active_player_updates_only_playername_and_validates_target() {
        let tmp = std::env::temp_dir().join(format!("raja-switch-player-{}", uuid::Uuid::new_v4()));
        let p1 = tmp.join("player").join("p1");
        let p2 = tmp.join("player").join("p2");
        fs::create_dir_all(&p1).unwrap();
        fs::create_dir_all(&p2).unwrap();
        fs::write(p1.join("config_player.json"), r#"{"name": "Player One"}"#).unwrap();
        fs::write(p2.join("config_player.json"), r#"{"name": "Player Two"}"#).unwrap();

        fs::write(
            tmp.join("config_sys.json"),
            r#"{
                "playername": "p1",
                "useObsWs": true,
                "obsWsHost": "127.0.0.1",
                "bmsroot": ["D:/BMS/PackA", "D:/BMS/PackB"],
                "tableURL": ["https://example.com/table.html"],
                "audio": { "driver": "PortAudio", "normalizeVolume": true }
            }"#,
        )
        .unwrap();

        let res = switch_active_player(&tmp, "p2").unwrap();
        assert_eq!(res.raw["playername"], "p2");
        assert_eq!(res.raw["useObsWs"], true);
        assert_eq!(res.raw["obsWsHost"], "127.0.0.1");
        assert_eq!(res.raw["bmsroot"], serde_json::json!(["D:/BMS/PackA", "D:/BMS/PackB"]));
        assert_eq!(res.raw["tableURL"], serde_json::json!(["https://example.com/table.html"]));
        assert_eq!(res.raw["audio"]["normalizeVolume"], true);
        assert!(res.has_endless_dream_fields);

        // Re-read from disk to confirm persistence
        let reread = read_sys_config(&tmp).unwrap();
        assert_eq!(reread.raw["playername"], "p2");

        // Missing player must fail without overwriting playername
        let err = switch_active_player(&tmp, "ghost").unwrap_err();
        assert!(err.contains("does not exist"));
        assert_eq!(read_sys_config(&tmp).unwrap().raw["playername"], "p2");

        // Traversal ID must fail
        assert!(switch_active_player(&tmp, "../evil").is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn create_player_profile_is_non_destructive_and_rejects_traversal() {
        let tmp = std::env::temp_dir().join(format!("raja-create-player-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(tmp.join("player").join("existing")).unwrap();
        fs::write(
            tmp.join("player").join("existing").join("config_player.json"),
            r#"{"name": "Original"}"#,
        )
        .unwrap();
        fs::write(
            tmp.join("player").join("existing").join("score.db"),
            b"precious-score-data",
        )
        .unwrap();
        fs::write(tmp.join("config_sys.json"), r#"{"playername": "existing"}"#).unwrap();

        // Reject invalid / traversal IDs
        for bad in [
            "",
            "   ",
            ".",
            "..",
            ".hidden",
            "trailing.",
            " lead",
            "trail ",
            "a/b",
            "a\\b",
            "C:foo",
            "bad\nid",
            "bad\0id",
        ] {
            assert!(
                create_player_profile(&tmp, bad, Some("Bad"), false).is_err(),
                "expected error for player_id {:?}",
                bad
            );
        }

        // Duplicate directory rejected and score.db preserved verbatim
        let dup_err = create_player_profile(&tmp, "existing", Some("Overwrite"), true).unwrap_err();
        assert!(dup_err.contains("already exists"));
        assert_eq!(
            fs::read(tmp.join("player").join("existing").join("score.db")).unwrap(),
            b"precious-score-data"
        );
        assert_eq!(
            read_player_config(&tmp, "existing").unwrap().raw["name"],
            "Original"
        );

        // Create with activate = false and display_name = None (falls back to player_id)
        let list = create_player_profile(&tmp, "alt_1", None, false).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(read_player_config(&tmp, "alt_1").unwrap().raw["name"], "alt_1");
        assert_eq!(read_sys_config(&tmp).unwrap().raw["playername"], "existing");

        // Create with activate = true and custom display_name
        let list2 = create_player_profile(&tmp, "alt_2", Some("  Second Account  "), true).unwrap();
        assert_eq!(list2.len(), 3);
        assert_eq!(
            read_player_config(&tmp, "alt_2").unwrap().raw["name"],
            "Second Account"
        );
        assert_eq!(read_sys_config(&tmp).unwrap().raw["playername"], "alt_2");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rename_player_display_name_preserves_all_fields_folder_and_score_db() {
        let tmp = std::env::temp_dir().join(format!("raja-rename-player-{}", uuid::Uuid::new_v4()));
        let p_dir = tmp.join("player").join("main_id");
        fs::create_dir_all(&p_dir).unwrap();
        fs::write(p_dir.join("score.db"), b"my-scores-untouched").unwrap();

        // Populate 30+ player fields + arrays + nested objects
        let mut original = serde_json::Map::new();
        original.insert("name".to_string(), serde_json::json!("Old Name"));
        for i in 1..=32 {
            original.insert(format!("field_{}", i), serde_json::json!(i * 10));
        }
        original.insert("skin".to_string(), serde_json::json!([{"path": "skin/a.luaskin"}]));
        original.insert(
            "mode7".to_string(),
            serde_json::json!({"judgetiming": -5, "notesdisplaytiming": 2}),
        );
        fs::write(
            p_dir.join("config_player.json"),
            serde_json::to_string_pretty(&Value::Object(original)).unwrap(),
        )
        .unwrap();

        // Empty display name rejected
        assert!(rename_player_display_name(&tmp, "main_id", "   ").is_err());

        // Rename updates ONLY name
        let players = rename_player_display_name(&tmp, "main_id", "  New Alias  ").unwrap();
        assert_eq!(players.len(), 1);
        assert_eq!(players[0].id, "main_id");
        assert_eq!(players[0].name, "New Alias");
        assert!(p_dir.is_dir());
        assert_eq!(fs::read(p_dir.join("score.db")).unwrap(), b"my-scores-untouched");

        let after = read_player_config(&tmp, "main_id").unwrap();
        assert_eq!(after.raw["name"], "New Alias");
        for i in 1..=32 {
            assert_eq!(after.raw[format!("field_{}", i)], i * 10);
        }
        assert_eq!(after.raw["skin"][0]["path"], "skin/a.luaskin");
        assert_eq!(after.raw["mode7"]["judgetiming"], -5);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn corrupt_and_non_object_config_sys_fail_closed_without_modifying_disk() {
        for (label, raw_bytes) in [
            ("corrupt", b"{ \"playername\": \"p1\",".as_slice()),
            ("non_object", b"[]".as_slice()),
        ] {
            let tmp = std::env::temp_dir().join(format!(
                "raja-fail-closed-{}-{}",
                label,
                uuid::Uuid::new_v4()
            ));
            let p1 = tmp.join("player").join("p1");
            fs::create_dir_all(&p1).unwrap();
            fs::write(p1.join("config_player.json"), r#"{"name": "P1"}"#).unwrap();

            let sys_path = tmp.join("config_sys.json");
            fs::write(&sys_path, raw_bytes).unwrap();

            assert!(read_sys_config(&tmp).is_err(), "{label}: read_sys_config");
            assert!(
                save_sys_config(&tmp, serde_json::json!({ "playername": "p1" })).is_err(),
                "{label}: save_sys_config"
            );
            assert!(
                resolve_player_root(&tmp).is_err(),
                "{label}: resolve_player_root"
            );
            assert!(
                switch_active_player(&tmp, "p1").is_err(),
                "{label}: switch_active_player"
            );
            assert!(
                create_player_profile(&tmp, "new_p", Some("New Player"), false).is_err(),
                "{label}: create_player_profile"
            );

            assert_eq!(fs::read(&sys_path).unwrap(), raw_bytes);
            assert!(!tmp.join("player").join("new_p").exists());
            assert!(crate::scanner::discover_players(&tmp).is_empty());

            let _ = fs::remove_dir_all(&tmp);
        }
    }

    #[test]
    fn switch_active_player_preserves_custom_playerpath_and_unknown_fields() {
        let tmp = std::env::temp_dir().join(format!(
            "raja-switch-custom-root-{}",
            uuid::Uuid::new_v4()
        ));
        let custom_root = tmp.join("custom_players");
        let p1 = custom_root.join("p1");
        let p2 = custom_root.join("p2");
        fs::create_dir_all(&p1).unwrap();
        fs::create_dir_all(&p2).unwrap();
        fs::write(p1.join("config_player.json"), r#"{"name": "One"}"#).unwrap();
        fs::write(p2.join("config_player.json"), r#"{"name": "Two"}"#).unwrap();

        fs::write(
            tmp.join("config_sys.json"),
            r#"{
                "playerpath": "custom_players",
                "playername": "p1",
                "unknownCustomFlag": 42,
                "nestedCustom": { "keepMe": true }
            }"#,
        )
        .unwrap();

        let res = switch_active_player(&tmp, "p2").unwrap();
        assert_eq!(res.raw["playername"], "p2");
        assert_eq!(res.raw["playerpath"], "custom_players");
        assert_eq!(res.raw["unknownCustomFlag"], 42);
        assert_eq!(res.raw["nestedCustom"]["keepMe"], true);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn player_id_and_display_name_utf16_bounds_enforced() {
        let tmp = std::env::temp_dir().join(format!("raja-utf16-bounds-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("config_sys.json"), r#"{"playername": "OldRice"}"#).unwrap();

        let exact_ascii = "a".repeat(64);
        let exact_surrogates = "😀".repeat(32); // 32 * 2 UTF-16 code units = 64
        let over_ascii = "a".repeat(65);
        let over_surrogates = "😀".repeat(33); // 33 * 2 UTF-16 code units = 66

        for ok_val in ["OldRice", exact_ascii.as_str(), exact_surrogates.as_str()] {
            assert_eq!(validate_player_id(ok_val).unwrap(), ok_val);
            assert_eq!(validate_player_display_name(ok_val).unwrap(), ok_val);
        }

        // Valid profiles at 64 UTF-16 code units: create, switch, rename all succeed
        for id in ["OldRice", exact_ascii.as_str(), exact_surrogates.as_str()] {
            create_player_profile(&tmp, id, Some(id), true).unwrap();
            let switched = switch_active_player(&tmp, id).unwrap();
            assert_eq!(switched.raw["playername"], id);
            let renamed = rename_player_display_name(&tmp, id, id).unwrap();
            assert!(renamed.iter().any(|p| p.id == id && p.name == id));
        }

        // Over-limit IDs and display names (> 64 UTF-16 code units) fail across all entrypoints
        for bad in [over_ascii.as_str(), over_surrogates.as_str()] {
            assert!(validate_player_id(bad).is_err());
            assert!(validate_player_display_name(bad).is_err());
            assert!(create_player_profile(&tmp, bad, Some("Ok"), false).is_err());
            assert!(switch_active_player(&tmp, bad).is_err());
            assert!(rename_player_display_name(&tmp, "OldRice", bad).is_err());
        }

        // Valid ID + over-limit display name must fail without creating folder on disk
        assert!(create_player_profile(&tmp, "ValidId65", Some(&over_ascii), false).is_err());
        assert!(!tmp.join("player").join("ValidId65").exists());
        assert!(create_player_profile(&tmp, "ValidIdEmoji", Some(&over_surrogates), false).is_err());
        assert!(!tmp.join("player").join("ValidIdEmoji").exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rejects_windows_reserved_names_and_illegal_chars() {
        let tmp = std::env::temp_dir().join(format!("raja-win-names-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        for bad in [
            "CON",
            "con",
            "PRN",
            "AUX",
            "NUL",
            "COM1",
            "COM9",
            "LPT1",
            "LPT9",
            "CON.foo",
            "nul.txt",
            "COM1.bar",
            "bad<id",
            "bad>id",
            "bad\"id",
            "bad|id",
            "bad?id",
            "bad*id",
        ] {
            assert!(
                validate_player_id(bad).is_err(),
                "expected validate_player_id error for {:?}",
                bad
            );
            assert!(
                create_player_profile(&tmp, bad, Some("Valid"), false).is_err(),
                "expected create_player_profile error for {:?}",
                bad
            );
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn create_player_profile_rejects_case_insensitive_duplicate_without_touching_existing() {
        let tmp = std::env::temp_dir().join(format!("raja-case-dup-{}", uuid::Uuid::new_v4()));
        let existing = tmp.join("player").join("OldRice");
        fs::create_dir_all(&existing).unwrap();
        let orig_cfg = br#"{"name": "OldRice Display"}"#;
        let orig_score = b"oldrice-score-db";
        fs::write(existing.join("config_player.json"), orig_cfg).unwrap();
        fs::write(existing.join("score.db"), orig_score).unwrap();
        fs::write(tmp.join("config_sys.json"), r#"{"playername": "OldRice"}"#).unwrap();

        for dup in ["oldrice", "OLDRICE", "oLdRiCe"] {
            let err = create_player_profile(&tmp, dup, Some("New"), true).unwrap_err();
            assert!(
                err.contains("already exists"),
                "unexpected error for {dup}: {err}"
            );
        }

        assert_eq!(fs::read(existing.join("score.db")).unwrap(), orig_score);
        assert_eq!(fs::read(existing.join("config_player.json")).unwrap(), orig_cfg);
        assert_eq!(read_sys_config(&tmp).unwrap().raw["playername"], "OldRice");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn save_player_config_patch_preserves_draw_long_note_end_false_and_existing_keys() {
        let tmp = std::env::temp_dir().join(format!(
            "raja-lnend-patch-{}",
            uuid::Uuid::new_v4()
        ));
        let p_dir = tmp.join("player").join("OldRice");
        fs::create_dir_all(&p_dir).unwrap();
        fs::write(
            p_dir.join("config_player.json"),
            r#"{"name": "OldRice", "forcedcnendings": false, "lnmode": 0}"#,
        )
        .unwrap();
        fs::write(p_dir.join("score.db"), b"keep-scores").unwrap();

        save_player_config_patch(&tmp, "OldRice", json!({ "drawLongNoteEnd": false })).unwrap();
        let after_false = read_player_config(&tmp, "OldRice").unwrap();
        assert_eq!(after_false.raw["drawLongNoteEnd"], false);
        assert_eq!(after_false.raw["forcedcnendings"], false);
        assert_eq!(after_false.raw["lnmode"], 0);
        assert_eq!(after_false.raw["name"], "OldRice");
        assert_eq!(fs::read(p_dir.join("score.db")).unwrap(), b"keep-scores");

        save_player_config_patch(&tmp, "OldRice", json!({ "drawLongNoteEnd": true })).unwrap();
        let after_true = read_player_config(&tmp, "OldRice").unwrap();
        assert_eq!(after_true.raw["drawLongNoteEnd"], true);
        assert_eq!(after_true.raw["forcedcnendings"], false);
        assert_eq!(after_true.raw["lnmode"], 0);
        assert_eq!(after_true.raw["name"], "OldRice");
        assert_eq!(fs::read(p_dir.join("score.db")).unwrap(), b"keep-scores");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn save_player_config_patch_updates_lr2_and_sync_scoring_without_dropping_legacy_fields() {
        let tmp = std::env::temp_dir().join(format!(
            "raja-lr2-sync-patch-{}",
            uuid::Uuid::new_v4()
        ));
        let p_dir = tmp.join("player").join("p1");
        fs::create_dir_all(&p_dir).unwrap();
        let cfg_path = p_dir.join("config_player.json");
        let initial_cfg = serde_json::json!({
            "name": "p1",
            "lr2Mode": false,
            "syncScoring": true,
            "primaryScoringRuleIds": { "BEAT_7K": "lr2" },
            "secondaryScoringRuleIds": ["lr2"],
            "customFutureField": { "nested": 42 }
        });
        fs::write(
            &cfg_path,
            serde_json::to_string_pretty(&initial_cfg).unwrap(),
        )
        .unwrap();

        save_player_config_patch(
            &tmp,
            "p1",
            serde_json::json!({ "name": "p1", "lr2Mode": true, "syncScoring": false }),
        )
        .unwrap();

        let reloaded = parse_tolerant_json(&cfg_path).unwrap();
        assert_eq!(reloaded["name"], "p1");
        assert_eq!(reloaded["lr2Mode"], true);
        assert_eq!(reloaded["syncScoring"], false);
        assert_eq!(
            reloaded["primaryScoringRuleIds"],
            serde_json::json!({ "BEAT_7K": "lr2" })
        );
        assert_eq!(
            reloaded["secondaryScoringRuleIds"],
            serde_json::json!(["lr2"])
        );
        assert_eq!(
            reloaded["customFutureField"],
            serde_json::json!({ "nested": 42 })
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn disabled_ir_guard_restores_dropped_and_wiped_in_order_and_never_resurrects_enabled() {
        let tmp = std::env::temp_dir().join(format!("raja-ir-guard-{}", uuid::Uuid::new_v4()));
        let p_active = tmp.join("player").join("ActiveP");
        let p_other = tmp.join("player").join("OtherP");
        fs::create_dir_all(&p_active).unwrap();
        fs::create_dir_all(&p_other).unwrap();

        fs::write(tmp.join("config_sys.json"), r#"{"playername": "ActiveP"}"#).unwrap();

        let active_cfg_path = p_active.join("config_player.json");
        let other_cfg_path = p_other.join("config_player.json");
        let other_original = json!({
            "name": "OtherPlayer",
            "irconfig": [
                { "irname": "BMS-IR", "userid": "", "cuserid": "OTHER_ENC", "password": "", "cpassword": "OTHER_PW" }
            ]
        });
        fs::write(&other_cfg_path, serde_json::to_string_pretty(&other_original).unwrap()).unwrap();

        let pre_active = json!({
            "name": "ActivePlayer",
            "judgetiming": -3,
            "irconfig": [
                { "irname": "BMS-IR", "userid": "", "cuserid": "RAW_CIPHER_USER_1", "password": "", "cpassword": "RAW_CIPHER_PW_1", "irsend": 0, "importscore": true, "importrival": true },
                { "irname": "MinIR", "userid": "", "cuserid": "MINIR_USER", "password": "", "cpassword": "MINIR_PW", "irsend": 0, "importscore": false, "importrival": true },
                { "irname": "DreamPro", "userid": "", "cuserid": "DP_USER", "password": "", "cpassword": "DP_PW", "irsend": 1, "importscore": false, "importrival": false }
            ]
        });
        fs::write(&active_cfg_path, serde_json::to_string_pretty(&pre_active).unwrap()).unwrap();

        // Only MinIR is enabled; BMS-IR and DreamPro are disabled.
        let mut enabled = HashSet::new();
        enabled.insert("MinIR".to_string());

        let snap = capture_disabled_ir_snapshot(&tmp, enabled.clone())
            .unwrap()
            .expect("snapshot must be captured when disabled IR accounts exist");
        assert_eq!(snap.player_id, "ActiveP");
        assert_eq!(snap.ordered_ir_names.len(), 3);
        assert_eq!(snap.disabled_entries.len(), 2);
        assert_eq!(
            snap.player_cfg_path,
            canonicalize_or_normalize(&active_cfg_path)
        );

        // Case 1: Nothing dropped or wiped -> restore_disabled_ir_accounts returns Ok(0) and skips disk write.
        let before_bytes = fs::read(&active_cfg_path).unwrap();
        assert_eq!(restore_disabled_ir_accounts(&tmp, &snap).unwrap(), 0);
        assert_eq!(fs::read(&active_cfg_path).unwrap(), before_bytes);

        // Case 2: Simulate game session:
        // - User deleted enabled MinIR in-game (must NOT be resurrected)
        // - Game dropped disabled BMS-IR completely
        // - Game kept DreamPro but wiped its credentials empty
        // - User changed judgetiming to +5 and added LR2IR
        let post_active = json!({
            "name": "ActivePlayer",
            "judgetiming": 5,
            "irconfig": [
                { "irname": "LR2IR", "userid": "", "cuserid": "LR2_U", "password": "", "cpassword": "LR2_P" },
                { "irname": "DreamPro", "userid": "", "cuserid": "", "password": "", "cpassword": "", "irsend": 1 }
            ]
        });
        fs::write(&active_cfg_path, serde_json::to_string_pretty(&post_active).unwrap()).unwrap();

        let restored_count = restore_disabled_ir_accounts(&tmp, &snap).unwrap();
        assert_eq!(restored_count, 2);

        let final_active: Value = parse_tolerant_json(&active_cfg_path).unwrap();
        assert_eq!(final_active["judgetiming"], 5);
        assert_eq!(final_active["name"], "ActivePlayer");
        let irs = final_active["irconfig"].as_array().unwrap();
        let names: Vec<&str> = irs.iter().filter_map(|v| v["irname"].as_str()).collect();
        // BMS-IR was before DreamPro in pre_irconfig; MinIR must NOT be resurrected; LR2IR kept.
        assert_eq!(names, vec!["LR2IR", "BMS-IR", "DreamPro"]);
        assert_eq!(irs[1]["cuserid"], "RAW_CIPHER_USER_1");
        assert_eq!(irs[1]["cpassword"], "RAW_CIPHER_PW_1");
        assert_eq!(irs[2]["cuserid"], "DP_USER");
        assert_eq!(irs[2]["cpassword"], "DP_PW");

        // OtherP remained completely untouched
        let final_other: Value = parse_tolerant_json(&other_cfg_path).unwrap();
        assert_eq!(final_other, other_original);

        // Case 3: When all stored IRs are enabled, capture_disabled_ir_snapshot returns Ok(None)
        let mut all_enabled = HashSet::new();
        all_enabled.insert("LR2IR".to_string());
        all_enabled.insert("BMS-IR".to_string());
        all_enabled.insert("DreamPro".to_string());
        assert!(capture_disabled_ir_snapshot(&tmp, all_enabled).unwrap().is_none());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn disabled_ir_guard_binds_resolved_path_and_skips_cross_root_or_missing_config() {
        let tmp = std::env::temp_dir().join(format!("raja-ir-path-bind-{}", uuid::Uuid::new_v4()));
        let profiles_dir = tmp.join("profiles").join("PlayerA");
        let fallback_dir = tmp.join("player").join("PlayerA");
        fs::create_dir_all(&profiles_dir).unwrap();
        fs::create_dir_all(&fallback_dir).unwrap();

        let sys_path = tmp.join("config_sys.json");
        fs::write(
            &sys_path,
            serde_json::to_string_pretty(&json!({
                "playername": "PlayerA",
                "playerpath": "profiles"
            }))
            .unwrap(),
        )
        .unwrap();

        let profiles_cfg_path = profiles_dir.join("config_player.json");
        let fallback_cfg_path = fallback_dir.join("config_player.json");

        fs::write(
            &profiles_cfg_path,
            serde_json::to_string_pretty(&json!({
                "name": "Player A",
                "irconfig": [
                    { "irname": "FakeIR-1", "cuserid": "FAKE_PROFILES_U", "cpassword": "FAKE_PROFILES_P", "irsend": 0 }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        // Separate profile under default player/ root with wiped FakeIR-1 (must NEVER be written).
        let fallback_wiped = json!({
            "name": "Player A Fallback",
            "irconfig": [
                { "irname": "FakeIR-1", "cuserid": "", "cpassword": "", "irsend": 0 }
            ]
        });
        fs::write(
            &fallback_cfg_path,
            serde_json::to_string_pretty(&fallback_wiped).unwrap(),
        )
        .unwrap();
        let fallback_bytes_before = fs::read(&fallback_cfg_path).unwrap();

        let snap = capture_disabled_ir_snapshot(&tmp, HashSet::new())
            .unwrap()
            .expect("snapshot must be captured");
        assert_eq!(
            snap.player_cfg_path,
            canonicalize_or_normalize(&profiles_cfg_path)
        );

        // Simulate wipe on the captured file too.
        fs::write(
            &profiles_cfg_path,
            serde_json::to_string_pretty(&json!({
                "name": "Player A",
                "irconfig": [
                    { "irname": "FakeIR-1", "cuserid": "", "cpassword": "", "irsend": 0 }
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        let profiles_wiped_bytes = fs::read(&profiles_cfg_path).unwrap();

        // 1. Switch playerpath to "player" -> bound path mismatches resolved path -> Ok(0), both untouched.
        fs::write(
            &sys_path,
            serde_json::to_string_pretty(&json!({
                "playername": "PlayerA",
                "playerpath": "player"
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(restore_disabled_ir_accounts(&tmp, &snap).unwrap(), 0);
        assert_eq!(fs::read(&fallback_cfg_path).unwrap(), fallback_bytes_before);
        assert_eq!(fs::read(&profiles_cfg_path).unwrap(), profiles_wiped_bytes);

        // 2. Switch playername to another player under "profiles" -> Ok(0), untouched.
        fs::write(
            &sys_path,
            serde_json::to_string_pretty(&json!({
                "playername": "PlayerB",
                "playerpath": "profiles"
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(restore_disabled_ir_accounts(&tmp, &snap).unwrap(), 0);
        assert_eq!(fs::read(&profiles_cfg_path).unwrap(), profiles_wiped_bytes);

        // 3. Corrupt / invalid config_sys.json -> Ok(0), untouched.
        fs::write(&sys_path, b"{ invalid json").unwrap();
        assert_eq!(restore_disabled_ir_accounts(&tmp, &snap).unwrap(), 0);
        assert_eq!(fs::read(&profiles_cfg_path).unwrap(), profiles_wiped_bytes);

        // 4. Missing config_sys.json -> Ok(0), untouched.
        fs::remove_file(&sys_path).unwrap();
        assert_eq!(restore_disabled_ir_accounts(&tmp, &snap).unwrap(), 0);
        assert_eq!(fs::read(&profiles_cfg_path).unwrap(), profiles_wiped_bytes);

        // 5. Valid config_sys.json matching player/path, but bound config_player.json missing -> Ok(0).
        fs::write(
            &sys_path,
            serde_json::to_string_pretty(&json!({
                "playername": "PlayerA",
                "playerpath": "profiles"
            }))
            .unwrap(),
        )
        .unwrap();
        fs::remove_file(&profiles_cfg_path).unwrap();
        assert_eq!(restore_disabled_ir_accounts(&tmp, &snap).unwrap(), 0);
        assert_eq!(fs::read(&fallback_cfg_path).unwrap(), fallback_bytes_before);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn disabled_ir_guard_sanitizes_snapshot_and_backfills_preserving_session_edits() {
        let tmp = std::env::temp_dir().join(format!("raja-ir-sanitize-{}", uuid::Uuid::new_v4()));
        let p_dir = tmp.join("player").join("FakeUser");
        fs::create_dir_all(&p_dir).unwrap();
        fs::write(tmp.join("config_sys.json"), r#"{"playername": "FakeUser"}"#).unwrap();

        let cfg_path = p_dir.join("config_player.json");
        let pre_cfg = json!({
            "name": "FakeUser",
            "irconfig": [
                {
                    "irname": "FakeIR-Dropped",
                    "userid": "LEGACY_PLAIN_U1",
                    "password": "LEGACY_PLAIN_P1",
                    "cuserid": "FAKE_ENC_U1",
                    "cpassword": "FAKE_ENC_P1",
                    "irsend": 0,
                    "importscore": true,
                    "customFlag": "keep-me"
                },
                {
                    "irname": "FakeIR-Enabled",
                    "userid": "",
                    "password": "",
                    "cuserid": "FAKE_ENABLED_U",
                    "cpassword": "FAKE_ENABLED_P"
                },
                {
                    "irname": "FakeIR-Partial",
                    "userid": "LEGACY_PLAIN_U2",
                    "password": "LEGACY_PLAIN_P2",
                    "cuserid": "FAKE_ENC_U2",
                    "cpassword": "FAKE_ENC_P2",
                    "irsend": 0,
                    "importscore": false,
                    "importrival": true
                },
                {
                    "irname": "FakeIR-BothWiped",
                    "cuserid": "FAKE_ENC_U3",
                    "cpassword": "FAKE_ENC_P3",
                    "irsend": 1
                }
            ]
        });
        fs::write(&cfg_path, serde_json::to_string_pretty(&pre_cfg).unwrap()).unwrap();

        let mut enabled = HashSet::new();
        enabled.insert("FakeIR-Enabled".to_string());

        let snap = capture_disabled_ir_snapshot(&tmp, enabled)
            .unwrap()
            .expect("snapshot must be captured");

        assert_eq!(snap.disabled_entries.len(), 3);
        assert_eq!(
            snap.ordered_ir_names,
            vec![
                "FakeIR-Dropped",
                "FakeIR-Enabled",
                "FakeIR-Partial",
                "FakeIR-BothWiped"
            ]
        );

        // Debug output must omit/redact all secrets and legacy plaintext credentials.
        let debug_str = format!("{:?}", snap);
        assert!(debug_str.contains("[REDACTED]"));
        for secret in [
            "LEGACY_PLAIN_U1",
            "LEGACY_PLAIN_P1",
            "LEGACY_PLAIN_U2",
            "LEGACY_PLAIN_P2",
            "FAKE_ENC_U1",
            "FAKE_ENC_P1",
            "FAKE_ENC_U2",
            "FAKE_ENC_P2",
            "FAKE_ENC_U3",
            "FAKE_ENC_P3",
            "FAKE_ENABLED_U",
            "FAKE_ENABLED_P",
        ] {
            assert!(
                !debug_str.contains(secret),
                "Debug output leaked secret '{}': {}",
                secret,
                debug_str
            );
        }

        // Simulate session changes:
        // - FakeIR-Enabled deleted (must NOT resurrect)
        // - FakeIR-Dropped dropped (must restore in order without legacy plaintext fields)
        // - FakeIR-Partial kept cuserid, wiped cpassword, edited irsend/importscore, added syncFavorite + unknownExtra
        // - FakeIR-BothWiped wiped both cuserid and cpassword, edited irsend, added sessionNote
        let post_cfg = json!({
            "name": "FakeUser",
            "irconfig": [
                {
                    "irname": "FakeIR-Partial",
                    "userid": "",
                    "password": "",
                    "cuserid": "FAKE_ENC_U2",
                    "cpassword": "",
                    "irsend": 2,
                    "importscore": true,
                    "importrival": true,
                    "syncFavorite": true,
                    "unknownExtra": { "k": 42 }
                },
                {
                    "irname": "FakeIR-BothWiped",
                    "cuserid": "",
                    "cpassword": "",
                    "irsend": 3,
                    "sessionNote": "edited"
                }
            ]
        });
        fs::write(&cfg_path, serde_json::to_string_pretty(&post_cfg).unwrap()).unwrap();

        let restored = restore_disabled_ir_accounts(&tmp, &snap).unwrap();
        assert_eq!(restored, 3);

        let final_cfg: Value = parse_tolerant_json(&cfg_path).unwrap();
        let irs = final_cfg["irconfig"].as_array().unwrap();
        let names: Vec<&str> = irs.iter().filter_map(|v| v["irname"].as_str()).collect();
        assert_eq!(
            names,
            vec!["FakeIR-Dropped", "FakeIR-Partial", "FakeIR-BothWiped"]
        );

        // Dropped entry restored without plaintext userid/password
        assert_eq!(irs[0]["cuserid"], "FAKE_ENC_U1");
        assert_eq!(irs[0]["cpassword"], "FAKE_ENC_P1");
        assert_eq!(irs[0]["irsend"], 0);
        assert_eq!(irs[0]["importscore"], true);
        assert_eq!(irs[0]["customFlag"], "keep-me");
        assert!(irs[0].get("userid").is_none());
        assert!(irs[0].get("password").is_none());

        // Partial backfill preserved all session edits and unknown fields
        assert_eq!(irs[1]["cuserid"], "FAKE_ENC_U2");
        assert_eq!(irs[1]["cpassword"], "FAKE_ENC_P2");
        assert_eq!(irs[1]["irsend"], 2);
        assert_eq!(irs[1]["importscore"], true);
        assert_eq!(irs[1]["importrival"], true);
        assert_eq!(irs[1]["syncFavorite"], true);
        assert_eq!(irs[1]["unknownExtra"], json!({ "k": 42 }));

        // Both wiped restored while preserving session edits
        assert_eq!(irs[2]["cuserid"], "FAKE_ENC_U3");
        assert_eq!(irs[2]["cpassword"], "FAKE_ENC_P3");
        assert_eq!(irs[2]["irsend"], 3);
        assert_eq!(irs[2]["sessionNote"], "edited");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn disabled_ir_guard_never_mixes_mismatched_identity() {
        let tmp = std::env::temp_dir().join(format!("raja-ir-mismatch-{}", uuid::Uuid::new_v4()));
        let p_dir = tmp.join("player").join("FakeUser");
        fs::create_dir_all(&p_dir).unwrap();
        fs::write(tmp.join("config_sys.json"), r#"{"playername": "FakeUser"}"#).unwrap();

        let cfg_path = p_dir.join("config_player.json");
        let pre_cfg = json!({
            "name": "FakeUser",
            "irconfig": [
                {
                    "irname": "FakeIR-SwitchedUser",
                    "cuserid": "OLD_ENC_U1",
                    "cpassword": "OLD_ENC_P1",
                    "irsend": 0
                },
                {
                    "irname": "FakeIR-SwitchedPass",
                    "cuserid": "OLD_ENC_U2",
                    "cpassword": "OLD_ENC_P2",
                    "irsend": 0
                },
                {
                    "irname": "FakeIR-PlainUser",
                    "cuserid": "OLD_ENC_U3",
                    "cpassword": "OLD_ENC_P3",
                    "irsend": 0
                }
            ]
        });
        fs::write(&cfg_path, serde_json::to_string_pretty(&pre_cfg).unwrap()).unwrap();

        let snap = capture_disabled_ir_snapshot(&tmp, HashSet::new())
            .unwrap()
            .expect("snapshot must be captured");

        // User switched accounts in-session on all three entries
        let post_cfg = json!({
            "name": "FakeUser",
            "irconfig": [
                {
                    "irname": "FakeIR-SwitchedUser",
                    "cuserid": "NEW_ENC_U1",
                    "cpassword": "",
                    "irsend": 2
                },
                {
                    "irname": "FakeIR-SwitchedPass",
                    "cuserid": "",
                    "cpassword": "NEW_ENC_P2",
                    "irsend": 2
                },
                {
                    "irname": "FakeIR-PlainUser",
                    "userid": "PLAIN_NEW_U3",
                    "cuserid": "",
                    "cpassword": "",
                    "irsend": 2
                }
            ]
        });
        let post_bytes = serde_json::to_string_pretty(&post_cfg).unwrap();
        fs::write(&cfg_path, &post_bytes).unwrap();

        let restored = restore_disabled_ir_accounts(&tmp, &snap).unwrap();
        assert_eq!(restored, 0);
        assert_eq!(fs::read_to_string(&cfg_path).unwrap(), post_bytes);

        let final_cfg: Value = parse_tolerant_json(&cfg_path).unwrap();
        let irs = final_cfg["irconfig"].as_array().unwrap();
        assert_eq!(irs[0]["cuserid"], "NEW_ENC_U1");
        assert_eq!(irs[0]["cpassword"], "");
        assert_eq!(irs[1]["cuserid"], "");
        assert_eq!(irs[1]["cpassword"], "NEW_ENC_P2");
        assert_eq!(irs[2]["userid"], "PLAIN_NEW_U3");
        assert_eq!(irs[2]["cpassword"], "");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn disabled_ir_guard_never_backfills_password_when_backup_had_no_userid() {
        let tmp = std::env::temp_dir().join(format!("raja-ir-only-pw-{}", uuid::Uuid::new_v4()));
        let p_dir = tmp.join("player").join("FakeUser");
        fs::create_dir_all(&p_dir).unwrap();
        fs::write(tmp.join("config_sys.json"), r#"{"playername": "FakeUser"}"#).unwrap();

        let cfg_path = p_dir.join("config_player.json");
        let pre_cfg = json!({
            "name": "FakeUser",
            "irconfig": [
                {
                    "irname": "FakeIR-OnlyPw",
                    "cpassword": "ENC_OLD_PW",
                    "irsend": 0
                }
            ]
        });
        fs::write(&cfg_path, serde_json::to_string_pretty(&pre_cfg).unwrap()).unwrap();

        let snap = capture_disabled_ir_snapshot(&tmp, HashSet::new())
            .unwrap()
            .expect("snapshot must be captured");

        let post_cfg = json!({
            "name": "FakeUser",
            "irconfig": [
                {
                    "irname": "FakeIR-OnlyPw",
                    "cuserid": "ENC_NEW_USER",
                    "cpassword": "",
                    "irsend": 2
                }
            ]
        });
        let post_bytes = serde_json::to_string_pretty(&post_cfg).unwrap();
        fs::write(&cfg_path, &post_bytes).unwrap();

        let restored = restore_disabled_ir_accounts(&tmp, &snap).unwrap();
        assert_eq!(restored, 0);
        let raw_after = fs::read_to_string(&cfg_path).unwrap();
        assert_eq!(raw_after, post_bytes);
        assert!(!raw_after.contains("ENC_OLD_PW"));

        let final_cfg: Value = parse_tolerant_json(&cfg_path).unwrap();
        assert_eq!(final_cfg, post_cfg);
        let irs = final_cfg["irconfig"].as_array().unwrap();
        assert_eq!(irs[0]["cuserid"], "ENC_NEW_USER");
        assert_eq!(irs[0]["cpassword"], "");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn disabled_ir_guard_never_backfills_userid_when_backup_had_no_password() {
        let tmp = std::env::temp_dir().join(format!("raja-ir-only-uid-{}", uuid::Uuid::new_v4()));
        let p_dir = tmp.join("player").join("FakeUser");
        fs::create_dir_all(&p_dir).unwrap();
        fs::write(tmp.join("config_sys.json"), r#"{"playername": "FakeUser"}"#).unwrap();

        let cfg_path = p_dir.join("config_player.json");
        let pre_cfg = json!({
            "name": "FakeUser",
            "irconfig": [
                {
                    "irname": "FakeIR-OnlyUid",
                    "cuserid": "ENC_OLD_USER",
                    "irsend": 0
                }
            ]
        });
        fs::write(&cfg_path, serde_json::to_string_pretty(&pre_cfg).unwrap()).unwrap();

        let snap = capture_disabled_ir_snapshot(&tmp, HashSet::new())
            .unwrap()
            .expect("snapshot must be captured");

        let post_cfg = json!({
            "name": "FakeUser",
            "irconfig": [
                {
                    "irname": "FakeIR-OnlyUid",
                    "cpassword": "ENC_NEW_PW",
                    "irsend": 2
                }
            ]
        });
        let post_bytes = serde_json::to_string_pretty(&post_cfg).unwrap();
        fs::write(&cfg_path, &post_bytes).unwrap();

        let restored = restore_disabled_ir_accounts(&tmp, &snap).unwrap();
        assert_eq!(restored, 0);
        let raw_after = fs::read_to_string(&cfg_path).unwrap();
        assert_eq!(raw_after, post_bytes);
        assert!(!raw_after.contains("ENC_OLD_USER"));

        let final_cfg: Value = parse_tolerant_json(&cfg_path).unwrap();
        assert_eq!(final_cfg, post_cfg);
        let irs = final_cfg["irconfig"].as_array().unwrap();
        assert!(irs[0].get("cuserid").is_none());
        assert_eq!(irs[0]["cpassword"], "ENC_NEW_PW");

        let _ = fs::remove_dir_all(&tmp);
    }
}
