use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::time::Duration;

const SONGREQ_AGENT_JAR: &[u8] = include_bytes!("../resources/songrequest.jar");
pub const SONGREQ_REL_JAR_PATH: &str = "mod/songreq/songrequest.jar";
pub const DEFAULT_WORKER_PUBLIC_URL: &str = "https://req.otogame-lab.com";
pub const DEFAULT_WORKER_WS_URL: &str = "wss://req.otogame-lab.com";
pub const DEFAULT_IN_GAME_MENU_KEY: &str = "HOME";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongReqTableFolder {
    pub name: String,
    pub order: usize,
    pub song_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongReqTableInfo {
    pub key: String,
    pub tag: String,
    pub name: String,
    pub url: String,
    pub folders: Vec<SongReqTableFolder>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongReqOverview {
    pub agent_installed: bool,
    pub agent_enabled: bool,
    pub running: bool,
    pub port: u16,
    pub lan_ip: String,
    pub lan_admin_url: String,
    pub obs_overlay_url: String,
    pub room_slug: String,
    pub public_viewer_url: String,
    pub worker_connected: bool,
    pub worker_status_text: String,
    pub total_songs: u64,
    pub config: Value,
    pub queue: Vec<Value>,
    pub blacklist: Vec<Value>,
    pub history: Vec<Value>,
    pub last_result: Option<Value>,
    pub tables: Vec<SongReqTableInfo>,
}

pub fn songreq_dir(game_dir: &Path) -> PathBuf {
    game_dir.join("mod").join("songreq")
}

fn legacy_songreq_dir(game_dir: &Path) -> PathBuf {
    game_dir.join("songreq")
}

pub fn is_legacy_songreq_jar_path(jar_path: &str) -> bool {
    let norm = jar_path.replace('\\', "/").to_ascii_lowercase();
    let file_name = norm.rsplit('/').next().unwrap_or(&norm);
    file_name == "raja-songreq-agent.jar"
}

pub fn is_songreq_jar_path(jar_path: &str) -> bool {
    let norm = jar_path.replace('\\', "/").to_ascii_lowercase();
    let file_name = norm.rsplit('/').next().unwrap_or(&norm);
    file_name == "songrequest.jar" || file_name == "raja-songreq-agent.jar"
}

pub fn agent_jar_path(game_dir: &Path) -> PathBuf {
    songreq_dir(game_dir).join("songrequest.jar")
}

fn write_jar_if_changed(target: &Path) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating dir: {}", e))?;
    }
    let needs_write = match fs::read(target) {
        Ok(existing) => existing != SONGREQ_AGENT_JAR,
        Err(_) => true,
    };
    if needs_write {
        fs::write(target, SONGREQ_AGENT_JAR)
            .map_err(|e| format!("Failed writing {}: {}", target.display(), e))?;
    }
    Ok(())
}

pub fn ensure_agent_installed(game_dir: &Path) -> Result<PathBuf, String> {
    let target = agent_jar_path(game_dir);
    write_jar_if_changed(&target)?;
    Ok(target)
}

pub fn sync_enabled_agent_copies(game_dir: &Path, mods: &[crate::models::ModAgentConfig]) {
    let _ = ensure_agent_installed(game_dir);
    for m in mods {
        if m.enabled && is_songreq_jar_path(&m.jar_path) {
            let p = Path::new(&m.jar_path);
            let abs = if p.is_absolute() {
                p.to_path_buf()
            } else {
                game_dir.join(p)
            };
            // Only update existing custom/legacy agent files; never resurrect a JAR the user deleted.
            if abs.is_file() {
                let _ = write_jar_if_changed(&abs);
            }
        }
    }
}

pub fn detect_lan_ipv4() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                let ip = addr.ip();
                if ip.is_ipv4() && !ip.is_loopback() && !ip.is_unspecified() {
                    return ip.to_string();
                }
            }
        }
    }
    "127.0.0.1".to_string()
}

pub fn default_config_value() -> Value {
    let pin_num = (uuid::Uuid::new_v4().as_u128() % 9000 + 1000) as u32;
    json!({
        "enabled": true,
        "roomOpen": true,
        "roomName": "",
        "folderName": "[REQUEST]",
        "language": "auto",
        "allowOutsideTables": true,
        "port": 2626,
        "workerPublicUrl": DEFAULT_WORKER_PUBLIC_URL,
        "workerWsUrl": DEFAULT_WORKER_WS_URL,
        "lanPin": pin_num.to_string(),
        "inGameMenuKey": DEFAULT_IN_GAME_MENU_KEY,
        "maxQueueSize": 20,
        "maxPerUser": 3,
        "cooldownSec": 90,
        "allowDuplicates": false,
        "duplicateCooldownMin": 15,
        "minLevel": 0,
        "maxLevel": 99,
        "notesMin": 0,
        "notesMax": 99999,
        "bpmMax": 999,
        "lengthMaxSec": 600,
        "lnPolicy": "allow",
        "minePolicy": "allow",
        "soflanPolicy": "allow",
        "keyModes": [7],
        "defaultOverlayStyle": "v1",
        "obsOverlayMode": "all",
        "obsResolution": "720p",
        "obsQrSize": 180,
        "obsScale": 100,
        "obsOpacity": 82,
        "obsMaxQueueItems": 4,
        "obsShowTimer": true,
        "obsShowLastResult": true,
        "sessionRequestLimit": 0,
        "autoRemoveOnFinish": true,
        "removeOnlyOnClear": false,
        "clearReqText": "EASY",
        "tableRanges": {},
        "songBlacklist": []
    })
}

pub fn read_or_init_config(game_dir: &Path) -> Value {
    let cfg_path = songreq_dir(game_dir).join("songreq-config.json");
    let legacy_path = legacy_songreq_dir(game_dir).join("songreq-config.json");
    let (source_path, migrated_from_legacy) = if cfg_path.is_file() {
        (Some(cfg_path), false)
    } else if legacy_path.is_file() {
        (Some(legacy_path), true)
    } else {
        (None, false)
    };

    let mut cfg = default_config_value();
    if let Some(path) = source_path {
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(Value::Object(parsed)) = serde_json::from_str::<Value>(&raw) {
                if let Some(base) = cfg.as_object_mut() {
                    for (k, v) in parsed {
                        base.insert(k, v);
                    }
                    let cur_pub = base
                        .get("workerPublicUrl")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    if cur_pub.is_empty() {
                        base.insert("workerPublicUrl".to_string(), json!(DEFAULT_WORKER_PUBLIC_URL));
                        base.insert("workerWsUrl".to_string(), json!(DEFAULT_WORKER_WS_URL));
                    }
                    let cur_folder = base
                        .get("folderName")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    if cur_folder.is_empty() || cur_folder == "[观众点歌]" {
                        base.insert("folderName".to_string(), json!("[REQUEST]"));
                    }
                    if base
                        .get("lanPin")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().is_empty())
                        .unwrap_or(true)
                    {
                        let pin_num = (uuid::Uuid::new_v4().as_u128() % 9000 + 1000) as u32;
                        base.insert("lanPin".to_string(), json!(pin_num.to_string()));
                    }
                    let cur_key = base
                        .get("inGameMenuKey")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_ascii_uppercase())
                        .unwrap_or_default();
                    if cur_key.is_empty() {
                        base.insert("inGameMenuKey".to_string(), json!(DEFAULT_IN_GAME_MENU_KEY));
                    } else {
                        base.insert("inGameMenuKey".to_string(), json!(cur_key));
                    }
                }
                if migrated_from_legacy {
                    let _ = write_config_file(game_dir, &cfg);
                }
                return cfg;
            }
        }
    }
    let _ = write_config_file(game_dir, &cfg);
    cfg
}

pub fn write_config_file(game_dir: &Path, cfg: &Value) -> Result<(), String> {
    let dir = songreq_dir(game_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating songreq dir: {}", e))?;
    let target = dir.join("songreq-config.json");
    let tmp = dir.join("songreq-config.json.tmp");
    let text = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Failed serializing config: {}", e))?;
    fs::write(&tmp, &text).map_err(|e| format!("Failed writing config: {}", e))?;
    if fs::rename(&tmp, &target).is_err() {
        let _ = fs::remove_file(&tmp);
        fs::write(&target, &text).map_err(|e| format!("Failed saving config: {}", e))?;
    }
    Ok(())
}

pub fn read_blacklist_file(game_dir: &Path) -> Vec<Value> {
    let path = songreq_dir(game_dir).join("songreq-blacklist.json");
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&raw) {
            return arr;
        }
    }
    let legacy_path = legacy_songreq_dir(game_dir).join("songreq-blacklist.json");
    if let Ok(raw) = fs::read_to_string(&legacy_path) {
        if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&raw) {
            let _ = write_blacklist_file(game_dir, &arr);
            return arr;
        }
    }
    Vec::new()
}

pub fn write_blacklist_file(game_dir: &Path, items: &[Value]) -> Result<(), String> {
    let dir = songreq_dir(game_dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let target = dir.join("songreq-blacklist.json");
    let text = serde_json::to_string_pretty(items).map_err(|e| e.to_string())?;
    fs::write(target, text).map_err(|e| e.to_string())?;
    Ok(())
}

fn read_runtime_state_file(game_dir: &Path) -> Option<Value> {
    let path = songreq_dir(game_dir).join("runtime-state.json");
    let raw = fs::read_to_string(&path)
        .or_else(|_| fs::read_to_string(legacy_songreq_dir(game_dir).join("runtime-state.json")))
        .ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn read_local_tables(game_dir: &Path) -> Vec<SongReqTableInfo> {
    let mut table_dir = game_dir.join("table");
    let mut url_order: Vec<String> = Vec::new();
    if let Ok(sys_raw) = fs::read_to_string(game_dir.join("config_sys.json")) {
        if let Ok(sys_val) = serde_json::from_str::<Value>(&sys_raw) {
            if let Some(tp) = sys_val.get("tablepath").and_then(|v| v.as_str()) {
                let p = Path::new(tp);
                table_dir = if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    game_dir.join(p)
                };
            }
            if let Some(arr) = sys_val.get("tableURL").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        url_order.push(s.trim().to_string());
                    }
                }
            }
        }
    }

    let rank_map: HashMap<String, usize> = url_order
        .into_iter()
        .enumerate()
        .map(|(i, u)| (u, i))
        .collect();

    let Ok(entries) = fs::read_dir(&table_dir) else {
        return Vec::new();
    };

    let mut tables = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let is_bmt = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|e| e.eq_ignore_ascii_case("bmt"))
            .unwrap_or(false);
        if !is_bmt || !path.is_file() {
            continue;
        }
        let Ok(raw) = fs::read(&path) else {
            continue;
        };
        let json_str = if raw.len() >= 2 && raw[0] == 0x1F && raw[1] == 0x8B {
            let mut dec = GzDecoder::new(&raw[..]);
            let mut out = String::new();
            if dec.read_to_string(&mut out).is_err() {
                continue;
            }
            out
        } else {
            match String::from_utf8(raw) {
                Ok(s) => s,
                Err(_) => continue,
            }
        };

        let Ok(val) = serde_json::from_str::<Value>(&json_str) else {
            continue;
        };
        let key = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let name = val
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(&key)
            .trim()
            .to_string();
        let mut tag = val
            .get("tag")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if tag.is_empty() {
            tag = name.clone();
        }
        let url = val
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();

        let Some(folders_val) = val.get("folder").and_then(|v| v.as_array()) else {
            continue;
        };

        let mut folders = Vec::new();
        for (order, fo) in folders_val.iter().enumerate() {
            let fname = fo
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let count = fo
                .get("songs")
                .or_else(|| fo.get("song"))
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            if count > 0 {
                folders.push(SongReqTableFolder {
                    name: fname,
                    order,
                    song_count: count,
                });
            }
        }
        if !folders.is_empty() {
            tables.push(SongReqTableInfo {
                key,
                tag,
                name,
                url,
                folders,
            });
        }
    }

    tables.sort_by(|a, b| {
        let ra = rank_map.get(&a.url).copied().unwrap_or(usize::MAX);
        let rb = rank_map.get(&b.url).copied().unwrap_or(usize::MAX);
        ra.cmp(&rb).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    tables
}

pub async fn build_overview(
    game_dir: &Path,
    agent_enabled: bool,
    game_running: bool,
) -> SongReqOverview {
    let config = read_or_init_config(game_dir);
    let port = config
        .get("port")
        .and_then(|v| v.as_u64())
        .map(|p| p.clamp(1024, 65535) as u16)
        .unwrap_or(2626);
    let agent_installed = agent_jar_path(game_dir).is_file();
    let lan_ip = detect_lan_ipv4();
    let lan_admin_url = format!("http://{}:{}/admin", lan_ip, port);
    let obs_overlay_url = format!("http://127.0.0.1:{}/overlay", port);

    // Probe live HTTP server only if game or runtime-state indicates it might be up
    let rt_file = read_runtime_state_file(game_dir);
    let should_probe = game_running
        || rt_file
            .as_ref()
            .and_then(|v| v.get("running"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

    if should_probe {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_millis(450))
            .build();
        if let Ok(c) = client {
            if let Ok(resp) = c
                .get(format!("http://127.0.0.1:{}/api/admin/state", port))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(live) = resp.json::<Value>().await {
                        let tables: Vec<SongReqTableInfo> = live
                            .get("tables")
                            .and_then(|v| serde_json::from_value(v.clone()).ok())
                            .unwrap_or_else(|| read_local_tables(game_dir));
                        return SongReqOverview {
                            agent_installed,
                            agent_enabled,
                            running: true,
                            port,
                            lan_ip: live
                                .get("lanIp")
                                .and_then(|v| v.as_str())
                                .unwrap_or(&lan_ip)
                                .to_string(),
                            lan_admin_url: live
                                .get("lanAdminUrl")
                                .and_then(|v| v.as_str())
                                .unwrap_or(&lan_admin_url)
                                .to_string(),
                            obs_overlay_url: live
                                .get("obsOverlayUrl")
                                .and_then(|v| v.as_str())
                                .unwrap_or(&obs_overlay_url)
                                .to_string(),
                            room_slug: live
                                .get("roomSlug")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            public_viewer_url: live
                                .get("publicViewerUrl")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            worker_connected: live
                                .get("workerConnected")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                            worker_status_text: live
                                .get("workerStatusText")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            total_songs: live
                                .get("totalSongs")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0),
                            config: live.get("config").cloned().unwrap_or(config),
                            queue: live
                                .get("queue")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default(),
                            blacklist: live
                                .get("blacklist")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default(),
                            history: live
                                .get("history")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default(),
                            last_result: live.get("lastResult").cloned().filter(|v| !v.is_null()),
                            tables,
                        };
                    }
                }
            }
        }
    }

    let blacklist = read_blacklist_file(game_dir);
    let tables = read_local_tables(game_dir);
    SongReqOverview {
        agent_installed,
        agent_enabled,
        running: false,
        port,
        lan_ip,
        lan_admin_url,
        obs_overlay_url,
        room_slug: String::new(),
        public_viewer_url: String::new(),
        worker_connected: false,
        worker_status_text: "waiting_for_game".to_string(),
        total_songs: 0,
        config,
        queue: Vec::new(),
        blacklist,
        history: Vec::new(),
        last_result: None,
        tables,
    }
}

pub async fn save_and_sync_config(game_dir: &Path, mut cfg: Value) -> Result<Value, String> {
    if let Some(obj) = cfg.as_object_mut() {
        let pub_url = obj
            .get("workerPublicUrl")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .trim_end_matches('/')
            .to_string();
        obj.insert("workerPublicUrl".to_string(), json!(pub_url));
        let ws_url = if let Some(rest) = pub_url.strip_prefix("https://") {
            format!("wss://{}", rest)
        } else if let Some(rest) = pub_url.strip_prefix("http://") {
            format!("ws://{}", rest)
        } else {
            String::new()
        };
        obj.insert("workerWsUrl".to_string(), json!(ws_url));
        if let Some(raw_key) = obj.get("inGameMenuKey").and_then(|v| v.as_str()) {
            let norm_key = raw_key.trim().to_ascii_uppercase();
            obj.insert(
                "inGameMenuKey".to_string(),
                json!(if norm_key.is_empty() {
                    DEFAULT_IN_GAME_MENU_KEY.to_string()
                } else {
                    norm_key
                }),
            );
        }
    }

    write_config_file(game_dir, &cfg)?;

    let port = cfg
        .get("port")
        .and_then(|v| v.as_u64())
        .map(|p| p.clamp(1024, 65535) as u16)
        .unwrap_or(2626);

    if let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(600))
        .build()
    {
        let _ = client
            .post(format!("http://127.0.0.1:{}/api/admin/config", port))
            .json(&cfg)
            .send()
            .await;
    }

    Ok(cfg)
}

pub async fn dispatch_action(
    game_dir: &Path,
    action: &str,
    payload: Value,
) -> Result<Value, String> {
    let cfg = read_or_init_config(game_dir);
    let port = cfg
        .get("port")
        .and_then(|v| v.as_u64())
        .map(|p| p.clamp(1024, 65535) as u16)
        .unwrap_or(2626);

    let endpoint = match action {
        "pin" => "/queue/pin",
        "remove" => "/queue/remove",
        "clear" => "/queue/clear",
        "ban" => "/queue/ban",
        "unban" => "/blacklist/unban",
        "rotate" => "/session/rotate",
        _ => return Err(format!("Unknown action: {}", action)),
    };

    if let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(900))
        .build()
    {
        if let Ok(resp) = client
            .post(format!("http://127.0.0.1:{}/api/admin{}", port, endpoint))
            .json(&payload)
            .send()
            .await
        {
            if let Ok(val) = resp.json::<Value>().await {
                return Ok(val);
            }
        }
    }

    // Offline fallback for blacklist unban when Beatoraja is closed
    if action == "unban" {
        let target_fp = payload
            .get("fingerprintHash")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let target_ip = payload
            .get("ipHash")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let mut bl = read_blacklist_file(game_dir);
        bl.retain(|item| {
            let fp = item.get("fingerprintHash").and_then(|v| v.as_str()).unwrap_or("");
            let ip = item.get("ipHash").and_then(|v| v.as_str()).unwrap_or("");
            let hit_fp = !target_fp.is_empty() && fp == target_fp;
            let hit_ip = !target_ip.is_empty() && ip == target_ip;
            !(hit_fp || hit_ip)
        });
        write_blacklist_file(game_dir, &bl)?;
        return Ok(json!({ "ok": true }));
    }

    Err("Game is not running; live queue actions require Beatoraja to be active.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embeds_valid_agent_jar() {
        assert!(SONGREQ_AGENT_JAR.len() > 4096);
        assert_eq!(&SONGREQ_AGENT_JAR[0..2], b"PK");
    }

    #[test]
    fn recognizes_new_and_legacy_songreq_jar_paths() {
        assert!(is_songreq_jar_path("mod/songreq/songrequest.jar"));
        assert!(is_songreq_jar_path(r"mod\songreq\songrequest.jar"));
        assert!(is_songreq_jar_path("songrequest.jar"));
        assert!(is_songreq_jar_path("songreq/raja-songreq-agent.jar"));
        assert!(is_songreq_jar_path(r"C:\Games\beatoraja\songreq\RAJA-SONGREQ-AGENT.JAR"));
        assert!(!is_songreq_jar_path("mod/other/my-songrequest.jar"));
        assert!(!is_songreq_jar_path("lumi/lumi-agent.jar"));

        assert!(is_legacy_songreq_jar_path("songreq/raja-songreq-agent.jar"));
        assert!(!is_legacy_songreq_jar_path("mod/songreq/songrequest.jar"));
    }

    #[test]
    fn migrates_legacy_config_and_blacklist_into_mod_songreq() {
        let tmp = std::env::temp_dir().join(format!("raja-songreq-mig-{}", uuid::Uuid::new_v4()));
        let legacy_dir = tmp.join("songreq");
        fs::create_dir_all(&legacy_dir).unwrap();
        fs::write(
            legacy_dir.join("songreq-config.json"),
            r#"{"port": 2727, "lanPin": "4321", "maxQueueSize": 12}"#,
        )
        .unwrap();
        fs::write(
            legacy_dir.join("songreq-blacklist.json"),
            r#"[{"fingerprintHash": "fp1", "ipHash": "ip1", "nickname": "BadUser", "reason": "spam"}]"#,
        )
        .unwrap();

        let cfg = read_or_init_config(&tmp);
        assert_eq!(cfg.get("port").and_then(|v| v.as_u64()), Some(2727));
        assert_eq!(cfg.get("lanPin").and_then(|v| v.as_str()), Some("4321"));
        assert_eq!(cfg.get("maxQueueSize").and_then(|v| v.as_u64()), Some(12));
        assert_eq!(
            cfg.get("inGameMenuKey").and_then(|v| v.as_str()),
            Some(DEFAULT_IN_GAME_MENU_KEY)
        );
        assert!(tmp.join("mod").join("songreq").join("songreq-config.json").is_file());

        let bl = read_blacklist_file(&tmp);
        assert_eq!(bl.len(), 1);
        assert_eq!(bl[0].get("nickname").and_then(|v| v.as_str()), Some("BadUser"));
        assert!(tmp.join("mod").join("songreq").join("songreq-blacklist.json").is_file());

        assert_eq!(
            agent_jar_path(&tmp),
            tmp.join("mod").join("songreq").join("songrequest.jar")
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn reads_real_bmt_tables_if_present() {
        let Ok(raw_dir) = std::env::var("BEATORAJA_GAME_DIR") else {
            return;
        };
        let dir = Path::new(&raw_dir);
        if dir.is_dir() {
            let tables = read_local_tables(dir);
            assert!(!tables.is_empty(), "Expected local .bmt tables to load");
            assert!(!tables[0].folders.is_empty());
        }
    }
}
