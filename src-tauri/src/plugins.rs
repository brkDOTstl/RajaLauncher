use crate::models::{GameInstance, LauncherData, ModAgentConfig};
use flate2::read::GzDecoder;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, CONTENT_TYPE};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tauri::http::{Request, Response, StatusCode};
use zip::ZipArchive;

pub const PLUGIN_MANIFEST_PATH: &str = "META-INF/rajalauncher-plugin.json";
pub const PLUGIN_SCHEMA_VERSION: u32 = 1;
const MAX_HTTP_BODY_BYTES: usize = 10 * 1024 * 1024;
const MAX_DATA_FILE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub schema_version: u32,
    pub id: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub name: HashMap<String, String>,
    #[serde(default)]
    pub subtitle: HashMap<String, String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub icon_svg: Option<String>,
    pub entry: String,
    #[serde(default)]
    pub data_dir: Option<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginUiDescriptor {
    pub mod_id: String,
    pub plugin_id: String,
    pub version: String,
    pub name: HashMap<String, String>,
    pub subtitle: HashMap<String, String>,
    pub icon: Option<String>,
    pub icon_svg: Option<String>,
    pub entry: String,
    pub jar_path: String,
    pub plugin_dir: String,
    pub permissions: Vec<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginContextPayload {
    pub schema_version: u32,
    pub instance_id: String,
    pub instance_name: String,
    pub game_dir: String,
    pub plugin_dir: String,
    pub jar_path: String,
    pub mod_id: String,
    pub mod_enabled: bool,
    pub game_running: bool,
    pub lan_ip: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalTableFolder {
    pub name: String,
    pub order: usize,
    pub song_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalTableInfo {
    pub key: String,
    pub tag: String,
    pub name: String,
    pub url: String,
    pub folders: Vec<LocalTableFolder>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginHttpRequest {
    pub url: String,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub headers: Option<HashMap<String, String>>,
    #[serde(default)]
    pub body: Option<Value>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginHttpResponse {
    pub ok: bool,
    pub status: u16,
    pub status_text: String,
    pub body: String,
    pub json: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct ResolvedPlugin {
    pub descriptor: PluginUiDescriptor,
    pub jar_abs: PathBuf,
    pub plugin_dir: PathBuf,
    pub game_dir: PathBuf,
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

/// Validates a relative path inside a JAR archive (POSIX slashes, no leading `/`, no `.` or `..`).
pub fn validate_jar_rel_path(path: &str) -> Result<String, String> {
    if path.is_empty() {
        return Err("JAR path cannot be empty".to_string());
    }
    if path.contains('\0') || path.contains('\\') {
        return Err("JAR path contains forbidden characters".to_string());
    }
    if path.starts_with('/') || path.ends_with('/') {
        return Err("JAR path must be a relative file path".to_string());
    }
    let mut parts = Vec::new();
    for seg in path.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("Invalid JAR path segment in '{}'", path));
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

/// Validates a relative filesystem path (no absolute paths, no drive letters/colons, no `..`).
pub fn validate_rel_fs_path(rel_path: &str) -> Result<PathBuf, String> {
    let trimmed = rel_path.trim();
    if trimmed.is_empty() {
        return Err("Relative path cannot be empty".to_string());
    }
    if trimmed.contains('\0') || trimmed.contains(':') {
        return Err("Path contains forbidden characters".to_string());
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err("Absolute paths are not allowed".to_string());
    }
    let normalized = trimmed.replace('\\', "/");
    let mut out = PathBuf::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("Path traversal or invalid segment in '{}'", rel_path));
        }
        out.push(seg);
    }
    // Double-check Rust Path components
    if out.as_os_str().is_empty()
        || !out
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(format!("Invalid relative path '{}'", rel_path));
    }
    Ok(out)
}

pub fn parse_and_validate_manifest(raw: &str) -> Result<PluginManifest, String> {
    let mut manifest: PluginManifest =
        serde_json::from_str(raw).map_err(|e| format!("Invalid plugin manifest JSON: {}", e))?;
    if manifest.schema_version != PLUGIN_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported plugin manifest schemaVersion: {}",
            manifest.schema_version
        ));
    }
    manifest.id = manifest.id.trim().to_string();
    if manifest.id.is_empty() {
        return Err("Plugin manifest 'id' must not be empty".to_string());
    }
    manifest.entry = validate_jar_rel_path(manifest.entry.trim())?;
    if let Some(ref raw_dir) = manifest.data_dir {
        let trimmed = raw_dir.trim();
        if trimmed.is_empty() {
            manifest.data_dir = None;
        } else {
            let safe = validate_rel_fs_path(trimmed)?;
            manifest.data_dir = Some(safe.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(manifest)
}

pub fn entry_parent_prefix(entry: &str) -> &str {
    match entry.rfind('/') {
        Some(idx) => &entry[..=idx],
        None => "",
    }
}

pub fn is_asset_allowed_in_sandbox(asset_path: &str, entry: &str) -> bool {
    let Ok(clean_asset) = validate_jar_rel_path(asset_path) else {
        return false;
    };
    let prefix = entry_parent_prefix(entry);
    if !prefix.is_empty() {
        clean_asset.starts_with(prefix)
    } else {
        let lower = clean_asset.to_ascii_lowercase();
        !lower.starts_with("meta-inf/") && !lower.ends_with(".class")
    }
}

pub fn resolve_mod_jar_abs(game_dir: &Path, jar_path: &str) -> PathBuf {
    let p = Path::new(jar_path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        game_dir.join(p)
    }
}

pub fn resolve_plugin_dir(
    game_dir: &Path,
    jar_abs: &Path,
    manifest: &PluginManifest,
) -> Result<PathBuf, String> {
    if let Some(ref rel_data_dir) = manifest.data_dir {
        let safe_rel = validate_rel_fs_path(rel_data_dir)?;
        Ok(game_dir.join(safe_rel))
    } else {
        Ok(jar_abs
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| game_dir.to_path_buf()))
    }
}

pub fn read_manifest_from_jar(jar_path: &Path) -> Result<Option<PluginManifest>, String> {
    if !jar_path.is_file() {
        return Ok(None);
    }
    let file = File::open(jar_path)
        .map_err(|e| format!("Failed to open JAR {}: {}", jar_path.display(), e))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("Failed to read JAR {}: {}", jar_path.display(), e))?;

    let raw_manifest = {
        let Ok(mut mf) = archive.by_name(PLUGIN_MANIFEST_PATH) else {
            return Ok(None);
        };
        let mut s = String::new();
        mf.read_to_string(&mut s)
            .map_err(|e| format!("Failed reading {}: {}", PLUGIN_MANIFEST_PATH, e))?;
        s
    };

    let manifest = parse_and_validate_manifest(&raw_manifest)?;

    // Ensure the declared entry exists as a file in the JAR
    {
        let entry_file = archive.by_name(&manifest.entry).map_err(|_| {
            format!(
                "Declared plugin entry '{}' not found in {}",
                manifest.entry,
                jar_path.display()
            )
        })?;
        if entry_file.is_dir() {
            return Err(format!(
                "Declared plugin entry '{}' is a directory",
                manifest.entry
            ));
        }
    }

    Ok(Some(manifest))
}

fn build_descriptor_for_mod(
    game_dir: &Path,
    mod_cfg: &ModAgentConfig,
) -> Option<ResolvedPlugin> {
    let jar_abs = resolve_mod_jar_abs(game_dir, &mod_cfg.jar_path);
    let manifest = read_manifest_from_jar(&jar_abs).ok().flatten()?;
    let plugin_dir = resolve_plugin_dir(game_dir, &jar_abs, &manifest).ok()?;

    let version = manifest
        .version
        .clone()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| mod_cfg.version.clone())
        .unwrap_or_else(|| "0.0.0".to_string());

    let descriptor = PluginUiDescriptor {
        mod_id: mod_cfg.id.clone(),
        plugin_id: manifest.id,
        version,
        name: manifest.name,
        subtitle: manifest.subtitle,
        icon: manifest.icon,
        icon_svg: manifest.icon_svg,
        entry: manifest.entry,
        jar_path: mod_cfg.jar_path.clone(),
        plugin_dir: plugin_dir.to_string_lossy().to_string(),
        permissions: manifest.permissions,
        enabled: mod_cfg.enabled,
    };

    Some(ResolvedPlugin {
        descriptor,
        jar_abs,
        plugin_dir,
        game_dir: game_dir.to_path_buf(),
    })
}

pub fn list_plugin_uis_for_instance(instance: &GameInstance) -> Vec<PluginUiDescriptor> {
    let game_dir = Path::new(&instance.game_dir);
    let mut list = Vec::new();
    for mod_cfg in &instance.mods {
        if let Some(resolved) = build_descriptor_for_mod(game_dir, mod_cfg) {
            list.push(resolved.descriptor);
        }
    }
    list
}

pub fn resolve_plugin_for_mod(
    instance: &GameInstance,
    mod_id: &str,
) -> Result<ResolvedPlugin, String> {
    let game_dir = Path::new(&instance.game_dir);
    let mod_cfg = instance
        .mods
        .iter()
        .find(|m| m.id == mod_id)
        .ok_or_else(|| format!("Mod not found: {}", mod_id))?;
    build_descriptor_for_mod(game_dir, mod_cfg)
        .ok_or_else(|| format!("Mod '{}' does not expose a valid plugin UI manifest", mod_id))
}

pub fn ensure_permission(descriptor: &PluginUiDescriptor, perm: &str) -> Result<(), String> {
    if descriptor.permissions.iter().any(|p| p == perm) {
        Ok(())
    } else {
        Err(format!(
            "Plugin '{}' is missing required permission '{}'",
            descriptor.plugin_id, perm
        ))
    }
}

pub fn build_plugin_context(
    instance: &GameInstance,
    resolved: &ResolvedPlugin,
    game_running: bool,
) -> PluginContextPayload {
    PluginContextPayload {
        schema_version: PLUGIN_SCHEMA_VERSION,
        instance_id: instance.id.clone(),
        instance_name: instance.name.clone(),
        game_dir: instance.game_dir.clone(),
        plugin_dir: resolved.descriptor.plugin_dir.clone(),
        jar_path: resolved.jar_abs.to_string_lossy().to_string(),
        mod_id: resolved.descriptor.mod_id.clone(),
        mod_enabled: resolved.descriptor.enabled,
        game_running,
        lan_ip: detect_lan_ipv4(),
    }
}

/// Reads a UTF-8 file strictly inside `plugin_dir`, blocking traversal and symlink escapes.
pub fn read_plugin_data_file(plugin_dir: &Path, rel_path: &str) -> Result<Option<String>, String> {
    let safe_rel = validate_rel_fs_path(rel_path)?;
    if !plugin_dir.exists() {
        return Ok(None);
    }
    let canon_root = fs::canonicalize(plugin_dir)
        .map_err(|e| format!("Failed resolving plugin data directory: {}", e))?;
    let target = canon_root.join(&safe_rel);
    if !target.exists() {
        return Ok(None);
    }
    let canon_target = fs::canonicalize(&target)
        .map_err(|e| format!("Failed resolving data file path: {}", e))?;
    if !canon_target.starts_with(&canon_root) {
        return Err("Access denied: path escapes plugin data directory".to_string());
    }
    let meta = fs::metadata(&canon_target)
        .map_err(|e| format!("Failed reading metadata: {}", e))?;
    if !meta.is_file() {
        return Err("Target path is not a regular file".to_string());
    }
    if meta.len() as usize > MAX_DATA_FILE_BYTES {
        return Err("Data file exceeds maximum allowed size".to_string());
    }
    let text = fs::read_to_string(&canon_target)
        .map_err(|e| format!("Failed reading plugin data file: {}", e))?;
    Ok(Some(text))
}

/// Atomically writes a UTF-8 file strictly inside `plugin_dir`, blocking traversal and symlink escapes.
pub fn write_plugin_data_file(
    plugin_dir: &Path,
    rel_path: &str,
    content: &str,
) -> Result<(), String> {
    if content.len() > MAX_DATA_FILE_BYTES {
        return Err("Data file content exceeds maximum allowed size".to_string());
    }
    let safe_rel = validate_rel_fs_path(rel_path)?;
    fs::create_dir_all(plugin_dir)
        .map_err(|e| format!("Failed creating plugin data directory: {}", e))?;
    let canon_root = fs::canonicalize(plugin_dir)
        .map_err(|e| format!("Failed resolving plugin data directory: {}", e))?;

    // Walk every ancestor component to ensure no pre-existing symlink escapes plugin_dir
    let mut cur = canon_root.clone();
    let components: Vec<_> = safe_rel.components().collect();
    if components.is_empty() {
        return Err("Invalid empty target path".to_string());
    }
    for comp in &components[..components.len() - 1] {
        cur.push(comp.as_os_str());
        if let Ok(meta) = fs::symlink_metadata(&cur) {
            if meta.file_type().is_symlink() {
                let resolved = fs::canonicalize(&cur)
                    .map_err(|_| "Refusing to traverse broken symlink".to_string())?;
                if !resolved.starts_with(&canon_root) {
                    return Err("Access denied: symlink escapes plugin data directory".to_string());
                }
            }
        } else {
            fs::create_dir_all(&cur)
                .map_err(|e| format!("Failed creating subdirectory: {}", e))?;
        }
    }

    let canon_parent = fs::canonicalize(&cur)
        .map_err(|e| format!("Failed resolving parent directory: {}", e))?;
    if !canon_parent.starts_with(&canon_root) {
        return Err("Access denied: parent escapes plugin data directory".to_string());
    }

    let file_name = components
        .last()
        .and_then(|c| c.as_os_str().to_str())
        .ok_or_else(|| "Invalid file name".to_string())?;
    let target = canon_parent.join(file_name);

    if let Ok(meta) = fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() {
            let resolved = fs::canonicalize(&target)
                .map_err(|_| "Refusing to write through broken symlink".to_string())?;
            if !resolved.starts_with(&canon_root) {
                return Err("Access denied: target symlink escapes plugin data directory".to_string());
            }
        }
    }

    let tmp_name = format!(".{}.{}.tmp", file_name, uuid::Uuid::new_v4());
    let tmp_path = canon_parent.join(tmp_name);
    fs::write(&tmp_path, content)
        .map_err(|e| format!("Failed writing temporary data file: {}", e))?;

    if fs::rename(&tmp_path, &target).is_err() {
        let _ = fs::remove_file(&tmp_path);
        fs::write(&target, content)
            .map_err(|e| format!("Failed writing plugin data file: {}", e))?;
    }
    Ok(())
}

/// Reads local `.bmt` difficulty tables ordered by `config_sys.json` `tableURL`.
pub fn read_local_tables(game_dir: &Path) -> Vec<LocalTableInfo> {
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
                folders.push(LocalTableFolder {
                    name: fname,
                    order,
                    song_count: count,
                });
            }
        }
        if !folders.is_empty() {
            tables.push(LocalTableInfo {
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
        ra.cmp(&rb)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    tables
}

fn is_allowed_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_loopback() || ip.is_private()
}

fn is_allowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_allowed_ipv4(v4),
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                return true;
            }
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_allowed_ipv4(mapped);
            }
            false
        }
    }
}

/// Strictly validates that a URL targets `http`/`https` on loopback (`127.0.0.1`, `localhost`, `::1`)
/// or RFC1918 LAN IPs (`10.*`, `172.16-31.*`, `192.168.*`).
pub fn validate_local_http_url(raw_url: &str) -> Result<reqwest::Url, String> {
    let parsed = reqwest::Url::parse(raw_url.trim())
        .map_err(|e| format!("Invalid URL '{}': {}", raw_url, e))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(format!(
                "URL scheme '{}' is not allowed; only http/https are permitted",
                other
            ));
        }
    }
    let host = parsed
        .host()
        .ok_or_else(|| "URL must specify a host".to_string())?;

    let host_str = host.to_string();
    let allowed = if host_str.eq_ignore_ascii_case("localhost") {
        true
    } else {
        let stripped = host_str.trim_start_matches('[').trim_end_matches(']');
        match stripped.parse::<IpAddr>() {
            Ok(ip) => is_allowed_ip(ip),
            Err(_) => false,
        }
    };

    if !allowed {
        return Err(format!(
            "Host '{}' is blocked by http-local policy (only loopback and RFC1918 LAN IPs are permitted)",
            host_str
        ));
    }

    Ok(parsed)
}

pub async fn execute_local_http_request(
    req: PluginHttpRequest,
) -> Result<PluginHttpResponse, String> {
    let parsed_url = validate_local_http_url(&req.url)?;
    let method_str = req
        .method
        .as_deref()
        .unwrap_or("GET")
        .trim()
        .to_ascii_uppercase();
    let method = Method::from_bytes(method_str.as_bytes())
        .map_err(|_| format!("Invalid HTTP method: {}", method_str))?;

    let timeout_ms = req.timeout_ms.unwrap_or(5000).clamp(100, 30_000);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("Failed building HTTP client: {}", e))?;

    let mut header_map = HeaderMap::new();
    let mut has_content_type = false;
    if let Some(headers) = req.headers {
        for (k, v) in headers {
            let name = HeaderName::from_bytes(k.trim().as_bytes())
                .map_err(|_| format!("Invalid header name: {}", k))?;
            let val = HeaderValue::from_str(&v)
                .map_err(|_| format!("Invalid header value for '{}'", k))?;
            if name == CONTENT_TYPE {
                has_content_type = true;
            }
            header_map.insert(name, val);
        }
    }

    let mut builder = client.request(method, parsed_url);
    if let Some(body_val) = req.body {
        match body_val {
            Value::Null => {}
            Value::String(s) => {
                builder = builder.body(s);
            }
            other => {
                let serialized = serde_json::to_string(&other)
                    .map_err(|e| format!("Failed serializing request JSON body: {}", e))?;
                if !has_content_type {
                    header_map.insert(
                        CONTENT_TYPE,
                        HeaderValue::from_static("application/json; charset=utf-8"),
                    );
                }
                builder = builder.body(serialized);
            }
        }
    }

    let resp = builder
        .headers(header_map)
        .send()
        .await
        .map_err(|e| format!("Local HTTP request failed: {}", e))?;

    let status = resp.status();
    let status_code = status.as_u16();
    let status_text = status.canonical_reason().unwrap_or("").to_string();
    let ok = status.is_success();

    if let Some(len) = resp.content_length() {
        if len as usize > MAX_HTTP_BODY_BYTES {
            return Err("HTTP response body exceeds size limit".to_string());
        }
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading HTTP response body: {}", e))?;
    if bytes.len() > MAX_HTTP_BODY_BYTES {
        return Err("HTTP response body exceeds size limit".to_string());
    }
    let body = String::from_utf8_lossy(&bytes).into_owned();
    let json = serde_json::from_str::<Value>(&body).ok();

    Ok(PluginHttpResponse {
        ok,
        status: status_code,
        status_text,
        body,
        json,
    })
}

// === Custom URI Scheme Protocol (`rajaplugin`) ===

fn percent_decode_segment(raw: &str) -> Result<String, String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err("Incomplete percent-encoding".to_string());
            }
            let h1 = (bytes[i + 1] as char)
                .to_digit(16)
                .ok_or_else(|| "Invalid hex in percent-encoding".to_string())?;
            let h2 = (bytes[i + 2] as char)
                .to_digit(16)
                .ok_or_else(|| "Invalid hex in percent-encoding".to_string())?;
            out.push(((h1 << 4) | h2) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "Invalid UTF-8 in percent-encoded segment".to_string())
}

fn decode_and_validate_asset_path(raw_path: &str) -> Result<String, String> {
    if raw_path.is_empty() {
        return Err("Empty asset path".to_string());
    }
    let mut segments = Vec::new();
    for raw_seg in raw_path.split('/') {
        let decoded = percent_decode_segment(raw_seg)?;
        if decoded.is_empty()
            || decoded == "."
            || decoded == ".."
            || decoded.contains('/')
            || decoded.contains('\\')
            || decoded.contains('\0')
        {
            return Err("Invalid or unsafe asset path segment".to_string());
        }
        segments.push(decoded);
    }
    Ok(segments.join("/"))
}

pub fn mime_type_for_path(path: &str) -> &'static str {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("json") => "application/json; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

const HOST_BRIDGE_BOOTSTRAP_SCRIPT: &str = r#"<script data-raja-host-bridge="1">(function(){
if(window.RajaLauncher&&window.RajaLauncher.__bridgeInstalled)return;
var params=new URLSearchParams(window.location.search);
var nonce=params.get("rajaNonce")||"";
var nextId=1;
var pending=new Map();
var listeners=new Set();
function applyTheme(ctx){
if(!ctx)return;
var root=document.documentElement;
if(ctx.theme==="dark"){root.classList.add("dark");root.setAttribute("data-theme","dark");}
else if(ctx.theme==="light"){root.classList.remove("dark");root.setAttribute("data-theme","light");}
if(ctx.cssVars&&typeof ctx.cssVars==="object"){
var keys=Object.keys(ctx.cssVars);
for(var i=0;i<keys.length;i++){
var k=keys[i];
if(k.indexOf("--")===0&&typeof ctx.cssVars[k]==="string"){root.style.setProperty(k,ctx.cssVars[k]);}
}}}
function callHost(method,payload){
return new Promise(function(resolve,reject){
if(!window.parent||window.parent===window){
reject(new Error("RajaLauncher host bridge is unavailable outside RajaLauncher."));
return;
}
var id=nextId++;
pending.set(id,{resolve:resolve,reject:reject,method:method});
window.parent.postMessage({__rajaPluginRpc:true,kind:"request",nonce:nonce,id:id,method:method,params:payload===undefined?{}:payload},"*");
});
}
window.addEventListener("message",function(ev){
if(ev.source!==window.parent)return;
var msg=ev.data;
if(!msg||msg.__rajaPluginRpc!==true||msg.nonce!==nonce)return;
if(msg.kind==="response"){
var entry=pending.get(msg.id);
if(!entry)return;
pending.delete(msg.id);
if(msg.ok){
if(entry.method==="getContext"&&msg.result){applyTheme(msg.result);}
entry.resolve(msg.result);
}else{
entry.reject(new Error(msg.error||"Host RPC error"));
}
}else if(msg.kind==="event"&&msg.event==="contextChange"){
applyTheme(msg.payload);
listeners.forEach(function(cb){try{cb(msg.payload);}catch(err){console.error("[RajaLauncher] onContextChange error:",err);}});
}
});
window.RajaLauncher=Object.freeze({
__bridgeInstalled:true,
schemaVersion:1,
getContext:function(){return callHost("getContext",{});},
onContextChange:function(cb){
if(typeof cb!=="function")return function(){};
listeners.add(cb);
return function(){listeners.delete(cb);};
},
readDataFile:function(relPath){return callHost("readDataFile",{relPath:String(relPath)});},
writeDataFile:function(relPath,content){return callHost("writeDataFile",{relPath:String(relPath),content:String(content)});},
listTables:function(){return callHost("listTables",{});},
httpRequest:function(req){return callHost("httpRequest",req||{});},
openExternal:function(url){return callHost("openExternal",{url:String(url)});},
copyText:function(text){return callHost("copyText",{text:String(text)});},
notify:function(message,isError){return callHost("notify",{message:String(message),isError:Boolean(isError)});},
setModEnabled:function(enabled){return callHost("setModEnabled",{enabled:Boolean(enabled)});}
});
if(window.parent&&window.parent!==window){
window.parent.postMessage({__rajaPluginRpc:true,kind:"ready",nonce:nonce},"*");
}
})();</script>"#;

pub fn inject_host_bridge_into_html(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    // Prefer inserting immediately after `<head...>` so `window.RajaLauncher` exists before any inline/head script
    if let Some(head_start) = lower.find("<head") {
        if let Some(gt_rel) = lower[head_start..].find('>') {
            let insert_at = head_start + gt_rel + 1;
            let mut out = String::with_capacity(html.len() + HOST_BRIDGE_BOOTSTRAP_SCRIPT.len() + 2);
            out.push_str(&html[..insert_at]);
            out.push('\n');
            out.push_str(HOST_BRIDGE_BOOTSTRAP_SCRIPT);
            out.push('\n');
            out.push_str(&html[insert_at..]);
            return out;
        }
    }
    if let Some(head_end) = lower.find("</head>") {
        let mut out = String::with_capacity(html.len() + HOST_BRIDGE_BOOTSTRAP_SCRIPT.len() + 2);
        out.push_str(&html[..head_end]);
        out.push_str(HOST_BRIDGE_BOOTSTRAP_SCRIPT);
        out.push('\n');
        out.push_str(&html[head_end..]);
        return out;
    }
    format!("{}\n{}", HOST_BRIDGE_BOOTSTRAP_SCRIPT, html)
}

/// Serves a single asset from a plugin JAR, enforcing strict prefix sandboxing and injecting
/// the Host Bridge bootstrap script into the declared entry HTML.
pub fn serve_jar_asset(
    jar_path: &Path,
    raw_asset_path: &str,
) -> Result<(Vec<u8>, &'static str), (u16, String)> {
    let asset_path = decode_and_validate_asset_path(raw_asset_path)
        .map_err(|e| (400u16, e))?;

    let manifest = read_manifest_from_jar(jar_path)
        .map_err(|e| (404u16, e))?
        .ok_or_else(|| (404u16, "Plugin UI manifest not found".to_string()))?;

    if !is_asset_allowed_in_sandbox(&asset_path, &manifest.entry) {
        return Err((
            403u16,
            format!(
                "Asset '{}' is outside plugin UI prefix '{}'",
                asset_path,
                entry_parent_prefix(&manifest.entry)
            ),
        ));
    }

    let file = File::open(jar_path).map_err(|e| (404u16, format!("Cannot open JAR: {}", e)))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| (500u16, format!("Corrupt JAR archive: {}", e)))?;

    let mut entry = archive
        .by_name(&asset_path)
        .map_err(|_| (404u16, format!("Asset not found in JAR: {}", asset_path)))?;
    if entry.is_dir() {
        return Err((404u16, "Requested asset is a directory".to_string()));
    }

    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|e| (500u16, format!("Failed reading JAR asset: {}", e)))?;

    let mime = mime_type_for_path(&asset_path);
    if asset_path == manifest.entry {
        let html = String::from_utf8_lossy(&bytes);
        let injected = inject_host_bridge_into_html(&html);
        return Ok((injected.into_bytes(), "text/html; charset=utf-8"));
    }

    Ok((bytes, mime))
}

fn error_response(status: u16, msg: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR))
        .header("Content-Type", "text/plain; charset=utf-8")
        .header("Cache-Control", "no-store")
        .header("Access-Control-Allow-Origin", "*")
        .body(msg.as_bytes().to_vec())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

pub fn handle_protocol_request(
    data_lock: &Mutex<LauncherData>,
    request: Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let raw_uri_path = request.uri().path().trim_start_matches('/');
    let mut parts = raw_uri_path.splitn(3, '/');
    let (Some(inst_enc), Some(mod_enc), Some(asset_raw)) =
        (parts.next(), parts.next(), parts.next())
    else {
        return error_response(
            400,
            "Invalid plugin URI: expected /<instance_id>/<mod_id>/<asset_path>",
        );
    };

    let Ok(instance_id) = percent_decode_segment(inst_enc) else {
        return error_response(400, "Invalid instance_id encoding");
    };
    let Ok(mod_id) = percent_decode_segment(mod_enc) else {
        return error_response(400, "Invalid mod_id encoding");
    };

    let jar_abs = {
        let Ok(guard) = data_lock.lock() else {
            return error_response(500, "State lock error");
        };
        let Some(inst) = guard.instances.iter().find(|i| i.id == instance_id) else {
            return error_response(404, "Instance not found");
        };
        let Some(mod_cfg) = inst.mods.iter().find(|m| m.id == mod_id) else {
            return error_response(404, "Mod not found");
        };
        resolve_mod_jar_abs(Path::new(&inst.game_dir), &mod_cfg.jar_path)
    };

    match serve_jar_asset(&jar_abs, asset_raw) {
        Ok((bytes, mime)) => Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", mime)
            .header("Cache-Control", "no-store")
            .header("Access-Control-Allow-Origin", "*")
            .body(bytes)
            .unwrap_or_else(|_| error_response(500, "Failed building protocol response")),
        Err((status, msg)) => error_response(status, &msg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn build_test_plugin_jar(
        path: &Path,
        manifest_json: Option<&str>,
        files: &[(&str, &str)],
    ) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let file = File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();

        zip.start_file("META-INF/MANIFEST.MF", opts).unwrap();
        zip.write_all(
            b"Manifest-Version: 1.0\r\nPremain-Class: demo.plugin.AgentMain\r\nImplementation-Version: 1.2.3\r\n\r\n",
        )
        .unwrap();

        if let Some(m) = manifest_json {
            zip.start_file(PLUGIN_MANIFEST_PATH, opts).unwrap();
            zip.write_all(m.as_bytes()).unwrap();
        }
        for (name, content) in files {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    fn sample_instance(game_dir: &Path, mods: Vec<ModAgentConfig>) -> GameInstance {
        GameInstance {
            id: "inst-1".to_string(),
            name: "TestInstance".to_string(),
            game_dir: game_dir.to_string_lossy().to_string(),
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
            mods,
            enabled_ir_paths: vec![],
            extra_ir_dirs: vec![],
            presets: vec![],
            active_preset_id: None,
        }
    }

    fn sample_mod(id: &str, jar_path: &str, enabled: bool) -> ModAgentConfig {
        ModAgentConfig {
            id: id.to_string(),
            name: "Demo Plugin".to_string(),
            jar_path: jar_path.to_string(),
            enabled,
            agent_args: String::new(),
            extra_classpath: vec![],
            extra_jvm_args: vec![],
            pre_launch_cmd: String::new(),
            kill_companion_on_exit: true,
            premain_class: Some("demo.plugin.AgentMain".to_string()),
            version: Some("1.2.3".to_string()),
            description: String::new(),
            auto_discovered: true,
            load_kind: "javaagent".to_string(),
            source_feed_id: None,
        }
    }

    #[test]
    fn manifest_parsing_validates_schema_entry_and_data_dir() {
        let valid = r#"{
            "schemaVersion": 1,
            "id": "demo.overlay",
            "version": "1.0.0",
            "name": { "en": "Demo Overlay", "ja": "デモ", "zh": "演示插件" },
            "subtitle": { "en": "Test subtitle" },
            "icon": "radio",
            "iconSvg": null,
            "entry": "META-INF/launcher-ui/index.html",
            "dataDir": "mod/demo",
            "permissions": ["plugin-data", "tables", "http-local", "open-url", "clipboard"]
        }"#;
        let parsed = parse_and_validate_manifest(valid).expect("valid manifest should parse");
        assert_eq!(parsed.id, "demo.overlay");
        assert_eq!(parsed.entry, "META-INF/launcher-ui/index.html");
        assert_eq!(parsed.data_dir.as_deref(), Some("mod/demo"));

        // Unsupported schema version
        assert!(parse_and_validate_manifest(
            r#"{"schemaVersion": 2, "id": "a", "entry": "META-INF/ui/index.html"}"#
        )
        .is_err());

        // Traversal in entry
        assert!(parse_and_validate_manifest(
            r#"{"schemaVersion": 1, "id": "a", "entry": "../evil.html"}"#
        )
        .is_err());
        assert!(parse_and_validate_manifest(
            r#"{"schemaVersion": 1, "id": "a", "entry": "/META-INF/ui/index.html"}"#
        )
        .is_err());

        // Traversal or absolute path in dataDir
        assert!(parse_and_validate_manifest(
            r#"{"schemaVersion": 1, "id": "a", "entry": "META-INF/ui/index.html", "dataDir": "../escape"}"#
        )
        .is_err());
        assert!(parse_and_validate_manifest(
            r#"{"schemaVersion": 1, "id": "a", "entry": "META-INF/ui/index.html", "dataDir": "C:\\Windows"}"#
        )
        .is_err());
        assert!(parse_and_validate_manifest(
            r#"{"schemaVersion": 1, "id": "a", "entry": "META-INF/ui/index.html", "dataDir": "/etc"}"#
        )
        .is_err());
    }

    #[test]
    fn data_file_sandbox_blocks_traversal_and_supports_atomic_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("raja-plugin-data-{}", uuid::Uuid::new_v4()));
        let plugin_dir = tmp.join("mod").join("demo");

        // Traversal and absolute paths rejected
        assert!(read_plugin_data_file(&plugin_dir, "../config_sys.json").is_err());
        assert!(read_plugin_data_file(&plugin_dir, "..\\config_sys.json").is_err());
        assert!(read_plugin_data_file(&plugin_dir, "/etc/passwd").is_err());
        assert!(read_plugin_data_file(&plugin_dir, "C:\\Windows\\win.ini").is_err());
        assert!(write_plugin_data_file(&plugin_dir, "../escape.json", "{}").is_err());
        assert!(write_plugin_data_file(&plugin_dir, "sub/../../escape.json", "{}").is_err());
        assert!(write_plugin_data_file(&plugin_dir, "C:drive.json", "{}").is_err());

        // Missing file returns Ok(None)
        assert_eq!(read_plugin_data_file(&plugin_dir, "settings.json").unwrap(), None);

        // Write and read back inside nested relative path
        write_plugin_data_file(&plugin_dir, "nested/settings.json", r#"{"ok":true}"#).unwrap();
        let got = read_plugin_data_file(&plugin_dir, "nested/settings.json").unwrap();
        assert_eq!(got.as_deref(), Some(r#"{"ok":true}"#));

        // Overwrite atomically
        write_plugin_data_file(&plugin_dir, "nested/settings.json", r#"{"ok":false}"#).unwrap();
        let got2 = read_plugin_data_file(&plugin_dir, "nested/settings.json").unwrap();
        assert_eq!(got2.as_deref(), Some(r#"{"ok":false}"#));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn local_http_url_guard_allows_only_loopback_and_rfc1918() {
        // Allowed
        assert!(validate_local_http_url("http://127.0.0.1:8080/api/state").is_ok());
        assert!(validate_local_http_url("http://localhost:8080/api/state").is_ok());
        assert!(validate_local_http_url("https://localhost:8443/test").is_ok());
        assert!(validate_local_http_url("http://[::1]:8080/api").is_ok());
        assert!(validate_local_http_url("http://192.168.1.50:9000/admin").is_ok());
        assert!(validate_local_http_url("http://10.0.0.5:3000/status").is_ok());
        assert!(validate_local_http_url("http://172.16.0.10:3000/status").is_ok());
        assert!(validate_local_http_url("http://172.31.255.254:3000/status").is_ok());

        // Blocked
        assert!(validate_local_http_url("https://example.com/api").is_err());
        assert!(validate_local_http_url("http://8.8.8.8/dns").is_err());
        assert!(validate_local_http_url("http://1.1.1.1/").is_err());
        assert!(validate_local_http_url("http://169.254.169.254/latest/meta-data/").is_err());
        assert!(validate_local_http_url("http://172.15.0.1/").is_err());
        assert!(validate_local_http_url("http://172.32.0.1/").is_err());
        assert!(validate_local_http_url("http://0.0.0.0:8080/").is_err());
        assert!(validate_local_http_url("http://127.0.0.1.nip.io/").is_err());
        assert!(validate_local_http_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_local_http_url("ftp://localhost/file").is_err());
    }

    #[test]
    fn jar_protocol_sandboxes_assets_and_injects_bridge() {
        let tmp = std::env::temp_dir().join(format!("raja-plugin-jar-{}", uuid::Uuid::new_v4()));
        let jar = tmp.join("mod").join("demo").join("demo.jar");
        let manifest = r#"{
            "schemaVersion": 1,
            "id": "demo.ui",
            "version": "1.0.0",
            "name": { "en": "Demo" },
            "entry": "META-INF/launcher-ui/index.html",
            "permissions": ["plugin-data"]
        }"#;
        build_test_plugin_jar(
            &jar,
            Some(manifest),
            &[
                (
                    "META-INF/launcher-ui/index.html",
                    "<!doctype html><html><head><title>Demo</title></head><body>Hi</body></html>",
                ),
                ("META-INF/launcher-ui/app.js", "console.log('ok');"),
                ("demo/plugin/AgentMain.class", "CAFEBABE"),
            ],
        );

        // Entry HTML gets Host Bridge injected
        let (html_bytes, mime) =
            serve_jar_asset(&jar, "META-INF/launcher-ui/index.html").unwrap();
        assert_eq!(mime, "text/html; charset=utf-8");
        let html = String::from_utf8(html_bytes).unwrap();
        assert!(html.contains("window.RajaLauncher=Object.freeze"));
        assert!(html.contains("<title>Demo</title>"));

        // Sibling JS asset inside prefix is allowed
        let (js_bytes, js_mime) = serve_jar_asset(&jar, "META-INF/launcher-ui/app.js").unwrap();
        assert_eq!(js_mime, "application/javascript; charset=utf-8");
        assert_eq!(String::from_utf8(js_bytes).unwrap(), "console.log('ok');");

        // Outside prefix must be blocked with 403
        assert_eq!(
            serve_jar_asset(&jar, "META-INF/MANIFEST.MF").unwrap_err().0,
            403
        );
        assert_eq!(
            serve_jar_asset(&jar, "META-INF/rajalauncher-plugin.json")
                .unwrap_err()
                .0,
            403
        );
        assert_eq!(
            serve_jar_asset(&jar, "demo/plugin/AgentMain.class")
                .unwrap_err()
                .0,
            403
        );

        // Traversal attempts (plain and percent-encoded) blocked with 400
        assert_eq!(
            serve_jar_asset(&jar, "META-INF/launcher-ui/../MANIFEST.MF")
                .unwrap_err()
                .0,
            400
        );
        assert_eq!(
            serve_jar_asset(&jar, "META-INF/launcher-ui/%2e%2e/MANIFEST.MF")
                .unwrap_err()
                .0,
            400
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn dynamic_discovery_finds_plugins_and_enforces_permissions() {
        let tmp = std::env::temp_dir().join(format!("raja-plugin-disc-{}", uuid::Uuid::new_v4()));
        let jar_with_ui = tmp.join("mod").join("alpha").join("alpha.jar");
        let jar_plain = tmp.join("mod").join("beta").join("beta.jar");
        let jar_broken = tmp.join("mod").join("gamma").join("gamma.jar");

        build_test_plugin_jar(
            &jar_with_ui,
            Some(
                r#"{
                    "schemaVersion": 1,
                    "id": "demo.alpha",
                    "version": "2.0.0",
                    "name": { "en": "Alpha", "ja": "アルファ", "zh": "阿尔法" },
                    "icon": "sparkles",
                    "entry": "META-INF/launcher-ui/index.html",
                    "dataDir": null,
                    "permissions": ["plugin-data", "tables"]
                }"#,
            ),
            &[("META-INF/launcher-ui/index.html", "<html><head></head></html>")],
        );
        build_test_plugin_jar(&jar_plain, None, &[]);
        // Missing declared entry HTML -> should be skipped cleanly
        build_test_plugin_jar(
            &jar_broken,
            Some(
                r#"{
                    "schemaVersion": 1,
                    "id": "demo.gamma",
                    "entry": "META-INF/launcher-ui/missing.html"
                }"#,
            ),
            &[],
        );

        let inst = sample_instance(
            &tmp,
            vec![
                sample_mod("auto:mod/alpha/alpha.jar", "mod/alpha/alpha.jar", true),
                sample_mod("auto:mod/beta/beta.jar", "mod/beta/beta.jar", true),
                sample_mod("auto:mod/gamma/gamma.jar", "mod/gamma/gamma.jar", true),
            ],
        );

        let discovered = list_plugin_uis_for_instance(&inst);
        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered[0].plugin_id, "demo.alpha");
        assert_eq!(discovered[0].version, "2.0.0");
        assert_eq!(discovered[0].name.get("ja").map(String::as_str), Some("アルファ"));
        assert_eq!(
            Path::new(&discovered[0].plugin_dir),
            tmp.join("mod").join("alpha")
        );
        assert!(ensure_permission(&discovered[0], "plugin-data").is_ok());
        assert!(ensure_permission(&discovered[0], "tables").is_ok());
        assert!(ensure_permission(&discovered[0], "http-local").is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn discovers_real_game_dir_plugin_uis_if_present() {
        let Ok(raw_dir) = std::env::var("BEATORAJA_GAME_DIR") else {
            return;
        };
        let dir = Path::new(&raw_dir);
        if !dir.is_dir() {
            return;
        }
        let mut mods = crate::scanner::discover_mod_agents(dir);
        for m in &mut mods {
            m.enabled = true;
        }
        let inst = sample_instance(dir, mods);
        let uis = list_plugin_uis_for_instance(&inst);
        for ui in &uis {
            assert!(!ui.plugin_id.is_empty());
            let jar_abs = resolve_mod_jar_abs(dir, &ui.jar_path);
            let (html_bytes, mime) = serve_jar_asset(&jar_abs, &ui.entry)
                .expect("Entry HTML should serve cleanly from discovered plugin JAR");
            assert_eq!(mime, "text/html; charset=utf-8");
            let html = String::from_utf8(html_bytes).unwrap();
            assert!(html.contains("window.RajaLauncher=Object.freeze"));
            assert_eq!(
                serve_jar_asset(&jar_abs, "META-INF/MANIFEST.MF")
                    .unwrap_err()
                    .0,
                403
            );
        }
        println!(
            "Real game dir plugin discovery verified: {} plugin UI(s) found",
            uis.len()
        );
    }
}
