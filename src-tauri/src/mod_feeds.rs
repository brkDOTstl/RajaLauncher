use crate::models::{
    CoreJarCapabilities, GameInstance, LauncherData, ModAgentConfig, ModFeedDocument,
    ModFeedEntry, ModFeedEntryView, ModFeedSource, ModFeedsCheckResult, ModInstallResult,
};
use crate::scanner;
use crate::storage;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

pub const OFFICIAL_MOD_FEED_ID: &str = "official.beatoraja-mods";
pub const OFFICIAL_MOD_FEED_URL: &str =
    "https://raw.githubusercontent.com/brkDOTstl/Beatoraja-Mods/main/mods-index.json";
pub const MODS_STATE_FILE: &str = ".raja-mods-state.json";
const MAX_FEED_BYTES: usize = 4 * 1024 * 1024;
const MAX_MOD_JAR_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ROLLBACK_COPIES: usize = 3;

const VALID_LOAD_KINDS: &[&str] = &["javaagent", "host-mod-spi", "ir-plugin"];
const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct InstalledModsState {
    #[serde(default = "default_state_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub installed: Vec<InstalledModRecord>,
}

fn default_state_schema() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledModRecord {
    pub feed_id: String,
    pub mod_id: String,
    pub version: String,
    pub load_kind: String,
    pub install_dir: String,
    pub file_name: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub enabled: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedFeedBlob {
    url: String,
    fetched_at: String,
    #[serde(default)]
    etag: Option<String>,
    document: ModFeedDocument,
}

pub fn official_feed_source() -> ModFeedSource {
    ModFeedSource {
        id: OFFICIAL_MOD_FEED_ID.to_string(),
        name: "Beatoraja Mods by BRKSTL".to_string(),
        url: OFFICIAL_MOD_FEED_URL.to_string(),
        enabled: true,
        trust: "official".to_string(),
    }
}

pub fn effective_feeds(data: &LauncherData) -> Vec<ModFeedSource> {
    let mut out = vec![official_feed_source()];
    let mut seen_urls: HashSet<String> = HashSet::new();
    seen_urls.insert(OFFICIAL_MOD_FEED_URL.to_lowercase());
    let mut seen_ids: HashSet<String> = HashSet::new();
    seen_ids.insert(OFFICIAL_MOD_FEED_ID.to_lowercase());

    for raw in &data.mod_feeds {
        let trimmed_url = raw.url.trim();
        if trimmed_url.is_empty() || validate_https_url(trimmed_url).is_err() {
            continue;
        }
        if seen_urls.contains(&trimmed_url.to_lowercase()) {
            continue;
        }
        let mut id = raw.id.trim().to_string();
        if id.is_empty() || seen_ids.contains(&id.to_lowercase()) {
            id = format!("custom.{}", &sha256_hex(trimmed_url.as_bytes())[..12]);
        }
        seen_urls.insert(trimmed_url.to_lowercase());
        seen_ids.insert(id.to_lowercase());
        // Never honor remote/saved "official" claim for non-built-in URLs.
        out.push(ModFeedSource {
            id,
            name: if raw.name.trim().is_empty() {
                extract_host(trimmed_url).unwrap_or_else(|| "Custom Feed".to_string())
            } else {
                raw.name.trim().to_string()
            },
            url: trimmed_url.to_string(),
            enabled: raw.enabled,
            trust: "third_party".to_string(),
        });
    }
    out
}

pub fn validate_https_url(raw: &str) -> Result<reqwest::Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err("Feed URL is empty or too long.".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("Feed URL contains control characters.".to_string());
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|e| format!("Invalid URL: {}", e))?;
    if parsed.scheme() != "https" {
        return Err("Only https:// URLs are allowed for MOD feeds and downloads.".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URLs with embedded credentials are not allowed.".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("URL must include a valid host.".to_string());
    }
    Ok(parsed)
}

pub fn extract_host(raw: &str) -> Option<String> {
    reqwest::Url::parse(raw.trim())
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_string()))
}

pub fn validate_safe_rel_dir(raw: &str) -> Result<String, String> {
    let norm = raw.trim().replace('\\', "/");
    if norm.is_empty() || norm.starts_with('/') || norm.contains('\0') || norm.contains(':') {
        return Err(format!("Invalid relative install directory: '{}'", raw));
    }
    let mut parts = Vec::new();
    for seg in norm.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("Forbidden path segment in installDir: '{}'", raw));
        }
        let stem = seg.split('.').next().unwrap_or(seg).to_ascii_uppercase();
        if WINDOWS_RESERVED_NAMES.contains(&stem.as_str()) {
            return Err(format!("Reserved Windows name in installDir: '{}'", raw));
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

pub fn validate_safe_jar_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.contains(':')
        || trimmed == "."
        || trimmed == ".."
    {
        return Err(format!("Invalid JAR file name: '{}'", raw));
    }
    if !trimmed.to_ascii_lowercase().ends_with(".jar") {
        return Err(format!("MOD artifact must end with .jar: '{}'", raw));
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed).to_ascii_uppercase();
    if WINDOWS_RESERVED_NAMES.contains(&stem.as_str()) {
        return Err(format!("Reserved Windows file name: '{}'", raw));
    }
    Ok(trimmed.to_string())
}

pub fn validate_sha256_hex(raw: &str) -> Result<String, String> {
    let s = raw.trim().to_ascii_lowercase();
    if s.len() != 64 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Invalid SHA-256 hex digest (expected 64 hex chars).".to_string());
    }
    Ok(s)
}

pub fn validate_feed_entry(entry: &ModFeedEntry) -> Result<(), String> {
    if entry.id.trim().is_empty() || entry.id.len() > 96 {
        return Err("MOD id is missing or too long.".to_string());
    }
    if entry.version.trim().is_empty() || entry.version.len() > 64 {
        return Err("MOD version is missing or too long.".to_string());
    }
    if !VALID_LOAD_KINDS.contains(&entry.load_kind.as_str()) {
        return Err(format!("Unsupported loadKind '{}'.", entry.load_kind));
    }
    validate_safe_rel_dir(&entry.install_dir)?;
    validate_safe_jar_name(&entry.file_name)?;
    validate_https_url(&entry.download_url)?;
    validate_sha256_hex(&entry.sha256)?;
    if entry.size_bytes == 0 || entry.size_bytes > MAX_MOD_JAR_BYTES {
        return Err(format!("Invalid sizeBytes ({}) for MOD '{}'.", entry.size_bytes, entry.id));
    }
    if let Some(notes) = &entry.release_notes_url {
        if !notes.trim().is_empty() {
            validate_https_url(notes)?;
        }
    }
    Ok(())
}

/// Parses optional `-Dbeatoraja.mods.dir=<path>` from instance extra JVM args.
pub fn resolve_effective_mods_dir(game_dir: &Path, jvm_extra_args: &str) -> PathBuf {
    let mut custom: Option<String> = None;
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut tokens = Vec::new();
    for ch in jvm_extra_args.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch.is_whitespace() && !in_quotes {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    for tok in tokens {
        if let Some(val) = tok.strip_prefix("-Dbeatoraja.mods.dir=") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                custom = Some(trimmed.to_string());
            }
        }
    }
    if let Some(dir) = custom {
        let p = PathBuf::from(&dir);
        if p.is_absolute() {
            p
        } else {
            game_dir.join(p)
        }
    } else {
        game_dir.join("mods")
    }
}

pub fn resolve_install_target_dir(
    game_dir: &Path,
    jvm_extra_args: &str,
    load_kind: &str,
    install_dir: &str,
) -> Result<PathBuf, String> {
    let safe_dir = validate_safe_rel_dir(install_dir)?;
    if load_kind == "host-mod-spi" && safe_dir.eq_ignore_ascii_case("mods") {
        Ok(resolve_effective_mods_dir(game_dir, jvm_extra_args))
    } else {
        Ok(game_dir.join(safe_dir))
    }
}

pub fn disabled_spi_path(mods_dir: &Path, file_name: &str) -> PathBuf {
    mods_dir
        .join(".disabled")
        .join(format!("{}.disabled", file_name))
}

pub fn load_installed_state(game_dir: &Path) -> InstalledModsState {
    let path = game_dir.join(MODS_STATE_FILE);
    let Ok(text) = fs::read_to_string(path) else {
        return InstalledModsState::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_installed_state(game_dir: &Path, state: &InstalledModsState) -> Result<(), String> {
    let path = game_dir.join(MODS_STATE_FILE);
    let tmp = game_dir.join(format!(".raja-mods-state-{}.tmp", Uuid::new_v4()));
    let json = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    fs::write(&tmp, json).map_err(|e| format!("Failed writing MOD state: {}", e))?;
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    fs::rename(&tmp, &path).map_err(|e| format!("Failed finalizing MOD state: {}", e))?;
    Ok(())
}

pub fn inspect_instance_capabilities(instance: &GameInstance) -> CoreJarCapabilities {
    let Some(core_rel) = instance.selected_core_jar.as_deref() else {
        return CoreJarCapabilities::default();
    };
    let core_path = Path::new(&instance.game_dir).join(core_rel);
    scanner::inspect_core_jar_capabilities(&core_path)
}

pub fn effective_required_capabilities(load_kind: &str, declared: &[String]) -> Vec<String> {
    let mut caps: Vec<String> = Vec::new();
    for c in declared {
        if !caps.iter().any(|existing| existing == c) {
            caps.push(c.clone());
        }
    }
    let implied = match load_kind {
        "host-mod-spi" => Some("hostModSpi"),
        "ir-plugin" => Some("irConnection"),
        _ => None,
    };
    if let Some(req) = implied {
        if !caps.iter().any(|existing| existing == req) {
            caps.push(req.to_string());
        }
    }
    caps
}

pub fn missing_capabilities(
    caps: &CoreJarCapabilities,
    required: &[String],
) -> Vec<String> {
    let mut missing = Vec::new();
    for cap in required {
        let ok = match cap.as_str() {
            "hostModSpi" => caps.host_mod_spi,
            "irConnection" => caps.ir_connection,
            "multiRuleIr" => caps.multi_rule_ir,
            _ => false,
        };
        if !ok {
            missing.push(cap.clone());
        }
    }
    missing
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn cache_file_path(url: &str) -> PathBuf {
    let base = storage::data_file_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("mod_feed_cache")
        .join(format!("{}.json", &sha256_hex(url.as_bytes())[..24]))
}

fn load_cached_feed(url: &str) -> Option<CachedFeedBlob> {
    let text = fs::read_to_string(cache_file_path(url)).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_cached_feed(blob: &CachedFeedBlob) {
    let path = cache_file_path(&blob.url);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(blob) {
        let _ = fs::write(path, json);
    }
}

pub async fn fetch_feed_document(source: &ModFeedSource) -> (Result<ModFeedDocument, String>, bool, Option<String>) {
    if let Err(err) = validate_https_url(&source.url) {
        return (Err(err), false, None);
    }
    let cached = load_cached_feed(&source.url);
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .user_agent("RajaLauncher-ModFeed/1")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            if let Some(c) = cached {
                return (Ok(c.document), true, Some(format!("HTTP client error ({}); using cached feed.", e)));
            }
            return (Err(e.to_string()), false, None);
        }
    };

    let mut req = client.get(&source.url);
    if let Some(c) = &cached {
        if let Some(etag) = &c.etag {
            req = req.header(reqwest::header::IF_NONE_MATCH, etag);
        }
    }

    match req.send().await {
        Ok(resp) => {
            if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
                if let Some(c) = cached {
                    return (Ok(c.document), false, None);
                }
            }
            if !resp.status().is_success() {
                let status = resp.status();
                if let Some(c) = cached {
                    return (
                        Ok(c.document),
                        true,
                        Some(format!("HTTP {} from {}; using cached feed.", status, source.url)),
                    );
                }
                return (Err(format!("HTTP {} fetching feed", status)), false, None);
            }
            let etag = resp
                .headers()
                .get(reqwest::header::ETAG)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            let bytes = match resp.bytes().await {
                Ok(b) => b,
                Err(e) => {
                    if let Some(c) = cached {
                        return (Ok(c.document), true, Some(format!("Read error ({}); using cached feed.", e)));
                    }
                    return (Err(e.to_string()), false, None);
                }
            };
            if bytes.len() > MAX_FEED_BYTES {
                return (Err("Feed document exceeds 4 MiB limit.".to_string()), false, None);
            }
            let doc: ModFeedDocument = match serde_json::from_slice(&bytes) {
                Ok(d) => d,
                Err(e) => return (Err(format!("Invalid MOD feed JSON: {}", e)), false, None),
            };
            if doc.schema_version != 1 {
                return (
                    Err(format!("Unsupported MOD feed schemaVersion: {}", doc.schema_version)),
                    false,
                    None,
                );
            }
            save_cached_feed(&CachedFeedBlob {
                url: source.url.clone(),
                fetched_at: Utc::now().to_rfc3339(),
                etag,
                document: doc.clone(),
            });
            (Ok(doc), false, None)
        }
        Err(e) => {
            if let Some(c) = cached {
                return (
                    Ok(c.document),
                    true,
                    Some(format!("Network error ({}); using cached feed.", e)),
                );
            }
            (Err(format!("Failed fetching feed: {}", e)), false, None)
        }
    }
}

fn normalize_rel_path(path: &str) -> String {
    let mut s = path.trim().replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    s.trim_start_matches('/').to_string()
}

fn find_matching_mod_index(
    mods: &[ModAgentConfig],
    mod_id: &str,
    expected_rel_paths: &[String],
) -> Option<usize> {
    if let Some(i) = mods.iter().position(|m| m.id == mod_id) {
        return Some(i);
    }
    let normalized_expected: Vec<String> = expected_rel_paths
        .iter()
        .map(|p| normalize_rel_path(p))
        .collect();
    mods.iter().position(|m| {
        let mp = normalize_rel_path(&m.jar_path);
        normalized_expected
            .iter()
            .any(|ep| mp.eq_ignore_ascii_case(ep))
    })
}

fn parse_version(raw: &str) -> Option<(Vec<u64>, Option<Vec<String>>)> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let no_build = stripped.split('+').next()?.trim();
    if no_build.is_empty() {
        return None;
    }
    let (core_str, pre_opt) = match no_build.split_once('-') {
        Some((c, p)) => {
            if p.is_empty() {
                return None;
            }
            let parts: Vec<String> = p.split('.').map(|s| s.to_string()).collect();
            if parts.iter().any(|s| s.is_empty()) {
                return None;
            }
            (c, Some(parts))
        }
        None => (no_build, None),
    };
    let core: Option<Vec<u64>> = core_str
        .split('.')
        .map(|seg| {
            if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            seg.parse::<u64>().ok()
        })
        .collect();
    Some((core?, pre_opt))
}

fn compare_versions(remote: &str, installed: &str) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    let (r_core, r_pre) = parse_version(remote)?;
    let (i_core, i_pre) = parse_version(installed)?;
    let max_len = r_core.len().max(i_core.len());
    for idx in 0..max_len {
        let rv = r_core.get(idx).copied().unwrap_or(0);
        let iv = i_core.get(idx).copied().unwrap_or(0);
        match rv.cmp(&iv) {
            Ordering::Equal => continue,
            ord => return Some(ord),
        }
    }
    match (r_pre, i_pre) {
        (None, None) => Some(Ordering::Equal),
        (Some(_), None) => Some(Ordering::Less),
        (None, Some(_)) => Some(Ordering::Greater),
        (Some(rp), Some(ip)) => {
            let plen = rp.len().min(ip.len());
            for idx in 0..plen {
                let a = &rp[idx];
                let b = &ip[idx];
                let a_num = a.bytes().all(|c| c.is_ascii_digit()).then(|| a.parse::<u64>().ok()).flatten();
                let b_num = b.bytes().all(|c| c.is_ascii_digit()).then(|| b.parse::<u64>().ok()).flatten();
                let ord = match (a_num, b_num) {
                    (Some(an), Some(bn)) => an.cmp(&bn),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => a.cmp(b),
                };
                if ord != Ordering::Equal {
                    return Some(ord);
                }
            }
            Some(rp.len().cmp(&ip.len()))
        }
    }
}

pub fn is_remote_version_newer(remote: &str, installed: &str) -> bool {
    matches!(compare_versions(remote, installed), Some(std::cmp::Ordering::Greater))
}

fn expected_rel_paths_for_entry(
    game_dir: &Path,
    jvm_extra_args: &str,
    entry: &ModFeedEntry,
) -> Vec<String> {
    let Ok(target_dir) = resolve_install_target_dir(
        game_dir,
        jvm_extra_args,
        &entry.load_kind,
        &entry.install_dir,
    ) else {
        return vec![format!("{}/{}", entry.install_dir, entry.file_name)];
    };
    let active = target_dir.join(&entry.file_name);
    let disabled = disabled_spi_path(&target_dir, &entry.file_name);
    let mut paths = Vec::with_capacity(2);
    for p in [active, disabled] {
        let rel = p
            .strip_prefix(game_dir)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/");
        paths.push(normalize_rel_path(&rel));
    }
    paths
}

pub fn evaluate_feed_entries(
    source: &ModFeedSource,
    doc: &ModFeedDocument,
    instance: &GameInstance,
    caps: &CoreJarCapabilities,
    state: &InstalledModsState,
    stale: bool,
) -> Vec<ModFeedEntryView> {
    let mut by_mod_id: HashMap<&str, &InstalledModRecord> = HashMap::new();
    for rec in &state.installed {
        by_mod_id.insert(rec.mod_id.as_str(), rec);
    }

    let trust = if source.url == OFFICIAL_MOD_FEED_URL && source.id == OFFICIAL_MOD_FEED_ID {
        "official".to_string()
    } else {
        "third_party".to_string()
    };
    let host = extract_host(&source.url).unwrap_or_default();
    let game_dir = Path::new(&instance.game_dir);

    let mut out = Vec::new();
    for entry in &doc.mods {
        let validation_err = validate_feed_entry(entry).err();
        let missing_caps = if validation_err.is_none() {
            let req = effective_required_capabilities(&entry.load_kind, &entry.required_capabilities);
            missing_capabilities(caps, &req)
        } else {
            Vec::new()
        };
        let installed_same = state
            .installed
            .iter()
            .find(|r| r.feed_id == source.id && r.mod_id == entry.id);
        let installed_other = by_mod_id
            .get(entry.id.as_str())
            .copied()
            .filter(|r| r.feed_id != source.id);

        let compatible = validation_err.is_none() && missing_caps.is_empty();
        let source_conflict = installed_other.is_some();
        let installed_file_exists = installed_same.map_or(false, |rec| {
            let Ok(rec_dir) = resolve_install_target_dir(
                game_dir,
                &instance.jvm_extra_args,
                &rec.load_kind,
                &rec.install_dir,
            ) else {
                return false;
            };
            let active = rec_dir.join(&rec.file_name);
            let disabled = disabled_spi_path(&rec_dir, &rec.file_name);
            active.is_file() || (rec.load_kind == "host-mod-spi" && disabled.is_file())
        });
        // If the recorded JAR was deleted/moved externally, clear `installed_version` so the
        // feed view exposes Install/repair even for the same version (cross-source lock stays intact).
        let installed_version = installed_same
            .filter(|_| installed_file_exists)
            .map(|r| r.version.clone());
        let expected_rels = expected_rel_paths_for_entry(game_dir, &instance.jvm_extra_args, entry);
        let matched_instance_enabled =
            find_matching_mod_index(&instance.mods, &entry.id, &expected_rels)
                .map(|i| instance.mods[i].enabled);
        let installed_enabled = matched_instance_enabled
            .or_else(|| installed_same.map(|r| r.enabled));
        let update_available = match &installed_version {
            Some(v) => is_remote_version_newer(&entry.version, v) && !source_conflict,
            None => false,
        };

        out.push(ModFeedEntryView {
            feed_id: source.id.clone(),
            feed_name: source.name.clone(),
            feed_host: host.clone(),
            trust: trust.clone(),
            stale,
            entry: entry.clone(),
            compatible,
            missing_capabilities: missing_caps,
            validation_error: validation_err,
            installed_version,
            installed_enabled,
            update_available,
            source_conflict,
            conflict_feed_id: installed_other.map(|r| r.feed_id.clone()),
            instance_id: instance.id.clone(),
        });
    }
    out
}

pub async fn check_all_mod_feeds(
    data: &LauncherData,
    instance: &GameInstance,
) -> ModFeedsCheckResult {
    let feeds = effective_feeds(data);
    let caps = inspect_instance_capabilities(instance);
    let state = load_installed_state(Path::new(&instance.game_dir));
    let mut entries = Vec::new();
    let mut errors = Vec::new();

    for source in &feeds {
        if !source.enabled {
            continue;
        }
        let (doc_res, stale, warn) = fetch_feed_document(source).await;
        if let Some(w) = warn {
            errors.push(format!("{}: {}", source.name, w));
        }
        match doc_res {
            Ok(doc) => {
                entries.extend(evaluate_feed_entries(
                    source, &doc, instance, &caps, &state, stale,
                ));
            }
            Err(err) => {
                errors.push(format!("{}: {}", source.name, err));
            }
        }
    }

    ModFeedsCheckResult {
        feeds,
        entries,
        errors,
        capabilities: caps,
    }
}

/// Core pure install routine taking already-downloaded verified bytes so tests can verify
/// atomic staging, rollback retention, per-instance isolation, cross-source block, and
/// out-of-dir SPI disabling without hitting the network.
pub fn install_mod_bytes_for_instance(
    source: &ModFeedSource,
    entry: &ModFeedEntry,
    bytes: &[u8],
    instance: &mut GameInstance,
    caps: &CoreJarCapabilities,
) -> Result<ModInstallResult, String> {
    validate_feed_entry(entry)?;
    let req = effective_required_capabilities(&entry.load_kind, &entry.required_capabilities);
    let missing = missing_capabilities(caps, &req);
    if !missing.is_empty() {
        return Err(format!(
            "Target core JAR is missing required capability: {}",
            missing.join(", ")
        ));
    }
    if bytes.len() as u64 != entry.size_bytes {
        return Err(format!(
            "Artifact size mismatch: expected {} bytes, got {}.",
            entry.size_bytes,
            bytes.len()
        ));
    }
    let expected_sha = validate_sha256_hex(&entry.sha256)?;
    let actual_sha = sha256_hex(bytes);
    if actual_sha != expected_sha {
        return Err(format!(
            "SHA-256 mismatch: expected {}, got {}.",
            expected_sha, actual_sha
        ));
    }

    let game_dir = Path::new(&instance.game_dir);
    let mut state = load_installed_state(game_dir);
    if let Some(conflict) = state
        .installed
        .iter()
        .find(|r| r.mod_id == entry.id && r.feed_id != source.id)
    {
        return Err(format!(
            "Cross-source update blocked: '{}' is already installed from feed '{}'.",
            entry.id, conflict.feed_id
        ));
    }

    let target_dir = resolve_install_target_dir(
        game_dir,
        &instance.jvm_extra_args,
        &entry.load_kind,
        &entry.install_dir,
    )?;
    fs::create_dir_all(&target_dir).map_err(|e| format!("Failed creating install dir: {}", e))?;

    let active_path = target_dir.join(&entry.file_name);
    let disabled_path = disabled_spi_path(&target_dir, &entry.file_name);
    let existing_idx = state
        .installed
        .iter()
        .position(|r| r.feed_id == source.id && r.mod_id == entry.id);

    // Collect validated old paths from prior installed state so versioned renames / directory
    // moves (e.g. `mods/widget-1.jar` -> `mods/widget-2.jar`) migrate transactionally without
    // leaving duplicate `.jar` files behind in scanned directories.
    let mut old_paths: Vec<(PathBuf, PathBuf)> = Vec::new(); // (file_path, base_dir)
    if let Some(i) = existing_idx {
        let old_rec = &state.installed[i];
        validate_safe_jar_name(&old_rec.file_name)?;
        let old_dir = resolve_install_target_dir(
            game_dir,
            &instance.jvm_extra_args,
            &old_rec.load_kind,
            &old_rec.install_dir,
        )?;
        let old_active = old_dir.join(&old_rec.file_name);
        let old_disabled = disabled_spi_path(&old_dir, &old_rec.file_name);
        old_paths.push((old_active, old_dir.clone()));
        old_paths.push((old_disabled, old_dir));
    }

    let mut expected_rels = vec![
        normalize_rel_path(
            &active_path
                .strip_prefix(game_dir)
                .unwrap_or(&active_path)
                .to_string_lossy(),
        ),
        normalize_rel_path(
            &disabled_path
                .strip_prefix(game_dir)
                .unwrap_or(&disabled_path)
                .to_string_lossy(),
        ),
    ];
    for (op, _) in &old_paths {
        let rel = normalize_rel_path(
            &op.strip_prefix(game_dir)
                .unwrap_or(op)
                .to_string_lossy(),
        );
        if !expected_rels.iter().any(|r| r.eq_ignore_ascii_case(&rel)) {
            expected_rels.push(rel);
        }
    }

    let existing_mod_idx = find_matching_mod_index(&instance.mods, &entry.id, &expected_rels);
    // Prefer live `instance.mods` enabled flag (covers regular JavaAgents toggled in ModsView
    // and first-time adoption of an existing MOD) before falling back to installed state/default.
    let preserve_enabled = existing_mod_idx
        .map(|i| instance.mods[i].enabled)
        .or_else(|| existing_idx.map(|i| state.installed[i].enabled))
        .unwrap_or(entry.enabled_by_default);

    // Stage strictly outside `mods/` so no partial .jar ever enters host scanning.
    let staging_dir = game_dir.join(".raja-mod-staging");
    fs::create_dir_all(&staging_dir).map_err(|e| format!("Failed creating staging dir: {}", e))?;
    let staged_file = staging_dir.join(format!("{}.tmp", Uuid::new_v4()));
    {
        let mut f = File::create(&staged_file)
            .map_err(|e| format!("Failed creating staged file: {}", e))?;
        f.write_all(bytes)
            .map_err(|e| format!("Failed writing staged file: {}", e))?;
        f.sync_all()
            .map_err(|e| format!("Failed flushing staged file: {}", e))?;
    }

    // Back up existing JAR strictly outside `mods/` as `.bin` (never `.jar`).
    // Fail fast before mutating any installed JAR if backup creation or verification fails.
    let backup_source = [active_path.clone(), disabled_path.clone()]
        .into_iter()
        .chain(old_paths.iter().map(|(p, _)| p.clone()))
        .find(|p| p.is_file());
    let mut backup_dir_to_prune: Option<PathBuf> = None;
    let mut verified_backup_path: Option<PathBuf> = None;
    if let Some(prev) = backup_source {
        let safe_key = format!(
            "{}__{}",
            source.id.replace(['/', '\\', ':'], "_"),
            entry.id.replace(['/', '\\', ':'], "_")
        );
        let backup_dir = game_dir.join(".raja-mod-backup").join(safe_key);
        if let Err(e) = fs::create_dir_all(&backup_dir) {
            let _ = fs::remove_file(&staged_file);
            return Err(format!("Failed creating backup dir: {}", e));
        }
        let backup_name = format!("{}-{}.bin", Utc::now().format("%Y%m%d%H%M%S"), Uuid::new_v4());
        let backup_path = backup_dir.join(backup_name);
        let src_len = match fs::metadata(&prev) {
            Ok(m) => m.len(),
            Err(e) => {
                let _ = fs::remove_file(&staged_file);
                return Err(format!("Failed reading existing MOD metadata: {}", e));
            }
        };
        let copied = match fs::copy(&prev, &backup_path) {
            Ok(n) => n,
            Err(e) => {
                let _ = fs::remove_file(&backup_path);
                let _ = fs::remove_file(&staged_file);
                return Err(format!("Failed backing up existing MOD: {}", e));
            }
        };
        if copied != src_len {
            let _ = fs::remove_file(&backup_path);
            let _ = fs::remove_file(&staged_file);
            return Err(format!(
                "Backup size mismatch: expected {} bytes, copied {}.",
                src_len, copied
            ));
        }
        backup_dir_to_prune = Some(backup_dir);
        verified_backup_path = Some(backup_path);
    }

    // Preserve disabled state on update for `host-mod-spi` so updates never re-enable disabled mods.
    let (final_path, other_path) = if entry.load_kind == "host-mod-spi" && !preserve_enabled {
        if let Some(parent) = disabled_path.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                let _ = fs::remove_file(&staged_file);
                return Err(format!("Failed creating .disabled dir: {}", e));
            }
        }
        (disabled_path, active_path)
    } else {
        (active_path, disabled_path)
    };

    // Build deduplicated list of existing files to move aside transactionally
    // (new final_path, opposite active/disabled path, and any renamed/relocated old state paths).
    let mut to_move_aside: Vec<(PathBuf, PathBuf, &str)> = vec![
        (final_path.clone(), target_dir.clone(), "final"),
        (other_path.clone(), target_dir.clone(), "other"),
    ];
    for (op, odir) in old_paths {
        let op_key = op.to_string_lossy().to_ascii_lowercase();
        if !to_move_aside
            .iter()
            .any(|(existing, _, _)| existing.to_string_lossy().to_ascii_lowercase() == op_key)
        {
            to_move_aside.push((op, odir, "legacy"));
        }
    }

    let mut rollback_entries: Vec<(PathBuf, PathBuf)> = Vec::new(); // (orig_path, temp_raja_old)
    let mut created_rollback_dirs: Vec<PathBuf> = Vec::new();
    let cleanup_created_dirs = |dirs: &[PathBuf]| {
        for d in dirs.iter().rev() {
            let _ = fs::remove_dir(d);
        }
    };
    let restore_all = |entries: &[(PathBuf, PathBuf)], created_dirs: &[PathBuf]| {
        if final_path.exists() {
            let _ = fs::remove_file(&final_path);
        }
        for (orig, tmp_old) in entries.iter().rev() {
            if fs::rename(tmp_old, orig).is_err() && orig == &final_path {
                if let Some(bp) = &verified_backup_path {
                    let _ = fs::copy(bp, orig);
                }
            }
        }
        cleanup_created_dirs(created_dirs);
    };

    for (src, base_dir, tag) in to_move_aside {
        if !src.is_file() {
            continue;
        }
        let rdir = base_dir.join(".disabled");
        let was_missing = !rdir.exists();
        if let Err(e) = fs::create_dir_all(&rdir) {
            let _ = fs::remove_file(&staged_file);
            restore_all(&rollback_entries, &created_rollback_dirs);
            return Err(format!("Failed creating rollback dir: {}", e));
        }
        if was_missing {
            created_rollback_dirs.push(rdir.clone());
        }
        let dst = rdir.join(format!("{}-{}.raja-old", tag, Uuid::new_v4()));
        if let Err(e) = fs::rename(&src, &dst) {
            let _ = fs::remove_file(&staged_file);
            restore_all(&rollback_entries, &created_rollback_dirs);
            return Err(format!("Failed moving existing MOD aside: {}", e));
        }
        rollback_entries.push((src, dst));
    }

    let place_res = match fs::rename(&staged_file, &final_path) {
        Ok(()) => Ok(()),
        Err(rename_err) => {
            // Cross-device fallback: write a non-.jar sibling temp, verify size, then rename into place.
            let sibling_tmp = final_path.with_file_name(format!(
                ".{}-{}.raja-tmp",
                entry.file_name,
                Uuid::new_v4()
            ));
            let res = (|| -> Result<(), String> {
                let copied = fs::copy(&staged_file, &sibling_tmp)
                    .map_err(|ce| format!("copy failed ({} / {})", rename_err, ce))?;
                if copied != entry.size_bytes {
                    return Err(format!(
                        "staged copy size mismatch: expected {}, got {}",
                        entry.size_bytes, copied
                    ));
                }
                if let Ok(f) = File::open(&sibling_tmp) {
                    let _ = f.sync_all();
                }
                fs::rename(&sibling_tmp, &final_path)
                    .map_err(|e| format!("sibling rename failed: {}", e))?;
                let _ = fs::remove_file(&staged_file);
                Ok(())
            })();
            if res.is_err() {
                let _ = fs::remove_file(&sibling_tmp);
            }
            res
        }
    };
    if let Err(e) = place_res {
        let _ = fs::remove_file(&staged_file);
        restore_all(&rollback_entries, &created_rollback_dirs);
        return Err(format!("Failed placing MOD ({}): {}", final_path.display(), e));
    }

    let now = Utc::now().to_rfc3339();
    let rec = InstalledModRecord {
        feed_id: source.id.clone(),
        mod_id: entry.id.clone(),
        version: entry.version.clone(),
        load_kind: entry.load_kind.clone(),
        install_dir: entry.install_dir.clone(),
        file_name: entry.file_name.clone(),
        sha256: actual_sha.clone(),
        size_bytes: entry.size_bytes,
        enabled: preserve_enabled,
        updated_at: now,
    };
    if let Some(idx) = existing_idx {
        state.installed[idx] = rec;
    } else {
        state.installed.push(rec);
    }
    if let Err(e) = save_installed_state(game_dir, &state) {
        restore_all(&rollback_entries, &created_rollback_dirs);
        return Err(e);
    }

    for (_, tmp_old) in rollback_entries {
        let _ = fs::remove_file(tmp_old);
    }
    cleanup_created_dirs(&created_rollback_dirs);
    if let Some(backup_dir) = backup_dir_to_prune {
        prune_old_backups(&backup_dir, MAX_ROLLBACK_COPIES);
    }

    // Register inside `instance.mods` with explicit loadKind + sourceFeedId (never emitting -javaagent for SPI/IR!).
    let rel_path = final_path
        .strip_prefix(game_dir)
        .unwrap_or(&final_path)
        .to_string_lossy()
        .replace('\\', "/");
    let display_name = entry
        .name
        .get("en")
        .or_else(|| entry.name.values().next())
        .cloned()
        .unwrap_or_else(|| entry.id.clone());
    let desc = entry
        .subtitle
        .get("en")
        .or_else(|| entry.subtitle.values().next())
        .cloned()
        .unwrap_or_default();

    if let Some(idx) = existing_mod_idx {
        // Adopt/update in place while preserving user flags & launch arguments.
        let existing_mod = &mut instance.mods[idx];
        existing_mod.id = entry.id.clone();
        existing_mod.version = Some(entry.version.clone());
        existing_mod.load_kind = entry.load_kind.clone();
        existing_mod.source_feed_id = Some(source.id.clone());
        existing_mod.jar_path = rel_path.clone();
        existing_mod.enabled = preserve_enabled;
    } else if entry.load_kind != "ir-plugin" {
        instance.mods.push(ModAgentConfig {
            id: entry.id.clone(),
            name: display_name,
            jar_path: rel_path.clone(),
            enabled: preserve_enabled,
            agent_args: String::new(),
            extra_classpath: Vec::new(),
            extra_jvm_args: Vec::new(),
            pre_launch_cmd: String::new(),
            kill_companion_on_exit: true,
            premain_class: None,
            version: Some(entry.version.clone()),
            description: desc,
            auto_discovered: false,
            load_kind: entry.load_kind.clone(),
            source_feed_id: Some(source.id.clone()),
        });
    }

    Ok(ModInstallResult {
        ok: true,
        feed_id: source.id.clone(),
        mod_id: entry.id.clone(),
        version: entry.version.clone(),
        load_kind: entry.load_kind.clone(),
        installed_path: final_path.to_string_lossy().to_string(),
        enabled: preserve_enabled,
        sha256: actual_sha,
    })
}

fn prune_old_backups(dir: &Path, keep: usize) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut files: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
        .collect();
    if files.len() <= keep {
        return;
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in files.into_iter().skip(keep) {
        let _ = fs::remove_file(path);
    }
}

/// Moves a `host-mod-spi` JAR out of/back into the scanned `mods/` directory so
/// `MainController` (`mods/*.jar`) and `ModRuntime` (`enabledByDefault`) cannot reload
/// a disabled MOD on next game launch.
pub fn set_spi_mod_enabled(
    instance: &mut GameInstance,
    mod_id: &str,
    enabled: bool,
) -> Result<String, String> {
    let game_dir = Path::new(&instance.game_dir);
    let mut state = load_installed_state(game_dir);

    let (install_dir, file_name) = if let Some(rec) = state
        .installed
        .iter()
        .find(|r| r.mod_id == mod_id && r.load_kind == "host-mod-spi")
    {
        (rec.install_dir.clone(), rec.file_name.clone())
    } else if let Some(m) = instance
        .mods
        .iter()
        .find(|m| m.id == mod_id && m.load_kind == "host-mod-spi")
    {
        let p = Path::new(&m.jar_path);
        let fname = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .ok_or_else(|| "Invalid SPI mod jar path.".to_string())?;
        let fname_clean = fname.strip_suffix(".disabled").unwrap_or(&fname).to_string();
        ("mods".to_string(), fname_clean)
    } else {
        return Err(format!("SPI MOD '{}' not found in instance.", mod_id));
    };

    let target_dir = resolve_install_target_dir(
        game_dir,
        &instance.jvm_extra_args,
        "host-mod-spi",
        &install_dir,
    )?;
    let active_path = target_dir.join(&file_name);
    let disabled_path = disabled_spi_path(&target_dir, &file_name);

    let dest = if enabled {
        if disabled_path.is_file() {
            fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
            if active_path.exists() {
                fs::remove_file(&active_path).map_err(|e| e.to_string())?;
            }
            fs::rename(&disabled_path, &active_path)
                .map_err(|e| format!("Failed enabling SPI MOD: {}", e))?;
        } else if !active_path.is_file() {
            return Err(format!(
                "SPI MOD '{}' file is missing on disk ({}); reinstall it from Updates & Sources.",
                mod_id, file_name
            ));
        }
        active_path
    } else {
        if active_path.is_file() {
            if let Some(parent) = disabled_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            if disabled_path.exists() {
                fs::remove_file(&disabled_path).map_err(|e| e.to_string())?;
            }
            fs::rename(&active_path, &disabled_path)
                .map_err(|e| format!("Failed disabling SPI MOD: {}", e))?;
        } else if !disabled_path.is_file() {
            return Err(format!(
                "SPI MOD '{}' file is missing on disk ({}); reinstall it from Updates & Sources.",
                mod_id, file_name
            ));
        }
        disabled_path
    };

    if let Some(rec) = state
        .installed
        .iter_mut()
        .find(|r| r.mod_id == mod_id && r.load_kind == "host-mod-spi")
    {
        rec.enabled = enabled;
        rec.updated_at = Utc::now().to_rfc3339();
        save_installed_state(game_dir, &state)?;
    }

    let rel_path = dest
        .strip_prefix(game_dir)
        .unwrap_or(&dest)
        .to_string_lossy()
        .replace('\\', "/");
    if let Some(m) = instance.mods.iter_mut().find(|m| m.id == mod_id) {
        m.enabled = enabled;
        m.jar_path = rel_path.clone();
    }
    Ok(rel_path)
}

pub async fn download_and_install_mod(
    source: &ModFeedSource,
    entry: &ModFeedEntry,
    instance: &mut GameInstance,
) -> Result<ModInstallResult, String> {
    validate_feed_entry(entry)?;
    let caps = inspect_instance_capabilities(instance);
    let req = effective_required_capabilities(&entry.load_kind, &entry.required_capabilities);
    let missing = missing_capabilities(&caps, &req);
    if !missing.is_empty() {
        return Err(format!(
            "Target core JAR is missing required capability: {}",
            missing.join(", ")
        ));
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent("RajaLauncher-ModFeed/1")
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(&entry.download_url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} downloading MOD package.", resp.status()));
    }
    if let Some(len) = resp.content_length() {
        if len > MAX_MOD_JAR_BYTES || len != entry.size_bytes {
            return Err(format!(
                "Content-Length mismatch: expected {} bytes, got {}.",
                entry.size_bytes, len
            ));
        }
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    install_mod_bytes_for_instance(source, entry, &bytes, instance, &caps)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_instance(dir: &Path, extra_jvm_args: &str) -> GameInstance {
        GameInstance {
            id: Uuid::new_v4().to_string(),
            name: "inst".to_string(),
            game_dir: dir.to_string_lossy().to_string(),
            selected_core_jar: Some("lib/beatoraja-0.9.0.jar".to_string()),
            runtime_mode: "bundled".to_string(),
            custom_java_path: None,
            jvm_max_mem_mb: 2048,
            jvm_extra_args: extra_jvm_args.to_string(),
            process_priority: "normal".to_string(),
            protect_config: true,
            wasapi_mode: "off".to_string(),
            windows_raw_keyboard: false,
            audio_diagnostics: false,
            gc_preset: "default".to_string(),
            update_channel: "auto".to_string(),
            mods: Vec::new(),
            enabled_ir_paths: Vec::new(),
            extra_ir_dirs: Vec::new(),
            presets: Vec::new(),
            active_preset_id: None,
        }
    }

    fn mk_entry(id: &str, version: &str, load_kind: &str, dir: &str, file: &str, data: &[u8]) -> ModFeedEntry {
        let mut name = HashMap::new();
        name.insert("en".to_string(), id.to_string());
        ModFeedEntry {
            id: id.to_string(),
            name,
            subtitle: HashMap::new(),
            version: version.to_string(),
            channel: "stable".to_string(),
            load_kind: load_kind.to_string(),
            install_dir: dir.to_string(),
            file_name: file.to_string(),
            required_capabilities: if load_kind == "host-mod-spi" {
                vec!["hostModSpi".to_string()]
            } else {
                Vec::new()
            },
            enhanced_capabilities: Vec::new(),
            supported_clients: vec!["beatoraja-e".to_string()],
            min_host_api_version: None,
            download_url: "https://example.com/mod.jar".to_string(),
            sha256: sha256_hex(data),
            size_bytes: data.len() as u64,
            release_notes_url: None,
            enabled_by_default: true,
        }
    }

    #[test]
    fn rejects_insecure_urls_traversal_and_forged_official_trust() {
        assert!(validate_https_url("http://example.com/mods.json").is_err());
        assert!(validate_https_url("file:///C:/mods.json").is_err());
        assert!(validate_https_url("https://user:pass@example.com/mods.json").is_err());
        assert!(validate_safe_rel_dir("../evil").is_err());
        assert!(validate_safe_jar_name("sub/a.jar").is_err());
        assert!(validate_safe_jar_name("a.exe").is_err());

        let mut data = LauncherData::default();
        data.mod_feeds.push(ModFeedSource {
            id: OFFICIAL_MOD_FEED_ID.to_string(),
            name: "Spoof".to_string(),
            url: "https://evil.example/mods-index.json".to_string(),
            enabled: true,
            trust: "official".to_string(),
        });
        let feeds = effective_feeds(&data);
        assert_eq!(feeds.len(), 2);
        assert_eq!(feeds[0].trust, "official");
        assert_eq!(feeds[1].trust, "third_party");
        assert_ne!(feeds[1].id, OFFICIAL_MOD_FEED_ID);
    }

    #[test]
    fn blocks_spi_install_without_host_capability_and_cross_source_upgrades() {
        let tmp = std::env::temp_dir().join(format!("raja-feed-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let bytes = b"fake-arena-jar";
        let entry = mk_entry("beatoraja.arena", "1.0.0", "host-mod-spi", "mods", "beatoraja-arena-mod.jar", bytes);
        let src_a = official_feed_source();
        let src_b = ModFeedSource {
            id: "custom.mirror".to_string(),
            name: "Mirror".to_string(),
            url: "https://mirror.example/mods-index.json".to_string(),
            enabled: true,
            trust: "third_party".to_string(),
        };
        let mut inst = mk_instance(&tmp, "");

        let stock_caps = CoreJarCapabilities::default();
        assert!(install_mod_bytes_for_instance(&src_a, &entry, bytes, &mut inst, &stock_caps).is_err());

        let mut e_caps = CoreJarCapabilities::default();
        e_caps.host_mod_spi = true;
        assert!(install_mod_bytes_for_instance(&src_a, &entry, bytes, &mut inst, &e_caps).is_ok());

        let bytes_v2 = b"fake-arena-jar-v2";
        let entry_v2 = mk_entry("beatoraja.arena", "2.0.0", "host-mod-spi", "mods", "beatoraja-arena-mod.jar", bytes_v2);
        assert!(install_mod_bytes_for_instance(&src_b, &entry_v2, bytes_v2, &mut inst, &e_caps).is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn disable_spi_moves_out_of_custom_mods_dir_and_update_preserves_disabled_and_instance_isolation() {
        let root = std::env::temp_dir().join(format!("raja-feed-iso-{}", Uuid::new_v4()));
        let inst_a_dir = root.join("A");
        let inst_b_dir = root.join("B");
        let custom_mods = root.join("custom-mods-a");
        fs::create_dir_all(&inst_a_dir).unwrap();
        fs::create_dir_all(&inst_b_dir).unwrap();

        let src = official_feed_source();
        let mut e_caps = CoreJarCapabilities::default();
        e_caps.host_mod_spi = true;

        let bytes_v1 = b"arena-v1";
        let entry_v1 = mk_entry("beatoraja.arena", "1.0.0", "host-mod-spi", "mods", "beatoraja-arena-mod.jar", bytes_v1);
        let mut inst_a = mk_instance(&inst_a_dir, &format!("-Dbeatoraja.mods.dir=\"{}\"", custom_mods.to_string_lossy()));
        let mut inst_b = mk_instance(&inst_b_dir, "");

        install_mod_bytes_for_instance(&src, &entry_v1, bytes_v1, &mut inst_a, &e_caps).unwrap();
        install_mod_bytes_for_instance(&src, &entry_v1, bytes_v1, &mut inst_b, &e_caps).unwrap();

        set_spi_mod_enabled(&mut inst_a, "beatoraja.arena", false).unwrap();
        let jars_in_a: Vec<_> = fs::read_dir(&custom_mods)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().to_ascii_lowercase().ends_with(".jar"))
            .collect();
        assert!(jars_in_a.is_empty(), "disabled SPI jar must leave scanned mods dir");
        assert!(inst_b_dir.join("mods").join("beatoraja-arena-mod.jar").is_file(), "instance B must stay untouched");

        let bytes_v2 = b"arena-v2";
        let entry_v2 = mk_entry("beatoraja.arena", "2.0.0", "host-mod-spi", "mods", "beatoraja-arena-mod.jar", bytes_v2);
        let res = install_mod_bytes_for_instance(&src, &entry_v2, bytes_v2, &mut inst_a, &e_caps).unwrap();
        assert!(!res.enabled, "updating a disabled SPI mod must keep it disabled");
        let jars_in_a_after: Vec<_> = fs::read_dir(&custom_mods)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().to_ascii_lowercase().ends_with(".jar"))
            .collect();
        assert!(jars_in_a_after.is_empty(), "staging/backup/updated disabled jar must not leave .jar in scanned dir");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn semver_update_rejects_downgrade_and_handles_prerelease() {
        assert!(!is_remote_version_newer("1.0.0", "1.1.0"));
        assert!(!is_remote_version_newer("1.1.0", "1.1.0"));
        assert!(!is_remote_version_newer("1.2", "1.2.0"));
        assert!(!is_remote_version_newer("1.2.0-rc.1", "1.2.0"));
        assert!(!is_remote_version_newer("not-a-semver", "1.0.0"));
        assert!(is_remote_version_newer("1.1.0", "1.0.0"));
        assert!(is_remote_version_newer("1.10.0", "1.2.0"));
        assert!(is_remote_version_newer("v1.2.0", "1.1.9"));
        assert!(is_remote_version_newer("1.2.0", "1.2.0-beta.2"));
        assert!(is_remote_version_newer("1.2.0-beta.10", "1.2.0-beta.2"));

        let tmp = std::env::temp_dir().join(format!("raja-feed-semver-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let src = official_feed_source();
        let caps = CoreJarCapabilities::default();
        let bytes_v11 = b"songreq-1.1.0";
        let entry_v11 = mk_entry("raja.songreq", "1.1.0", "javaagent", "mod", "raja-songreq.jar", bytes_v11);
        let mut inst = mk_instance(&tmp, "");
        install_mod_bytes_for_instance(&src, &entry_v11, bytes_v11, &mut inst, &caps).unwrap();

        let state = load_installed_state(&tmp);
        let stale_doc = ModFeedDocument {
            schema_version: 1,
            feed_id: src.id.clone(),
            name: HashMap::new(),
            publisher: String::new(),
            updated_at: String::new(),
            mods: vec![mk_entry("raja.songreq", "1.0.0", "javaagent", "mod", "raja-songreq.jar", b"old")],
        };
        let views = evaluate_feed_entries(&src, &stale_doc, &inst, &caps, &state, true);
        assert_eq!(views.len(), 1);
        assert!(!views[0].update_available, "stale 1.0.0 must not appear as upgrade over 1.1.0");

        let newer_doc = ModFeedDocument {
            schema_version: 1,
            feed_id: src.id.clone(),
            name: HashMap::new(),
            publisher: String::new(),
            updated_at: String::new(),
            mods: vec![mk_entry("raja.songreq", "1.2.0", "javaagent", "mod", "raja-songreq.jar", b"new")],
        };
        let views_new = evaluate_feed_entries(&src, &newer_doc, &inst, &caps, &state, false);
        assert!(views_new[0].update_available, "1.2.0 must appear as upgrade over 1.1.0");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn javaagent_adoption_and_update_preserve_enabled_args_and_ignore_other_dirs() {
        let tmp = std::env::temp_dir().join(format!("raja-feed-adopt-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp.join("mod")).unwrap();
        fs::create_dir_all(tmp.join("other")).unwrap();
        fs::write(tmp.join("mod/raja-songreq.jar"), b"legacy-songreq").unwrap();
        fs::write(tmp.join("other/raja-songreq.jar"), b"unrelated-copy").unwrap();

        let mut inst = mk_instance(&tmp, "");
        inst.mods = vec![
            ModAgentConfig {
                id: "other:raja-songreq".to_string(),
                name: "Unrelated".to_string(),
                jar_path: "other/raja-songreq.jar".to_string(),
                enabled: true,
                agent_args: "other=1".to_string(),
                extra_classpath: Vec::new(),
                extra_jvm_args: Vec::new(),
                pre_launch_cmd: String::new(),
                kill_companion_on_exit: true,
                premain_class: Some("other.Agent".to_string()),
                version: None,
                description: String::new(),
                auto_discovered: true,
                load_kind: "javaagent".to_string(),
                source_feed_id: None,
            },
            ModAgentConfig {
                id: "auto:mod/raja-songreq.jar".to_string(),
                name: "SongReq".to_string(),
                jar_path: "mod/raja-songreq.jar".to_string(),
                enabled: false,
                agent_args: "port=8888".to_string(),
                extra_classpath: vec!["lib/extra.jar".to_string()],
                extra_jvm_args: vec!["-Dfoo=bar".to_string()],
                pre_launch_cmd: "echo hi".to_string(),
                kill_companion_on_exit: false,
                premain_class: Some("raja.Agent".to_string()),
                version: Some("1.0.0".to_string()),
                description: "Legacy".to_string(),
                auto_discovered: true,
                load_kind: "javaagent".to_string(),
                source_feed_id: None,
            },
        ];

        let src = official_feed_source();
        let caps = CoreJarCapabilities::default();
        let bytes_v11 = b"songreq-v11";
        let entry_v11 = mk_entry("raja.songreq", "1.1.0", "javaagent", "mod", "raja-songreq.jar", bytes_v11);
        let res = install_mod_bytes_for_instance(&src, &entry_v11, bytes_v11, &mut inst, &caps).unwrap();
        assert!(!res.enabled, "adopting disabled existing JavaAgent must keep it disabled");

        let unrelated = inst.mods.iter().find(|m| m.jar_path == "other/raja-songreq.jar").unwrap();
        assert_eq!(unrelated.id, "other:raja-songreq", "different directory with same filename must not be hijacked");
        assert_eq!(unrelated.source_feed_id, None);
        assert!(unrelated.enabled);

        let adopted = inst.mods.iter().find(|m| m.id == "raja.songreq").unwrap();
        assert!(!adopted.enabled);
        assert_eq!(adopted.agent_args, "port=8888");
        assert_eq!(adopted.extra_classpath, vec!["lib/extra.jar"]);
        assert_eq!(adopted.extra_jvm_args, vec!["-Dfoo=bar"]);
        assert_eq!(adopted.pre_launch_cmd, "echo hi");
        assert!(!adopted.kill_companion_on_exit);

        // Simulate ModsView.tsx toggling only instance.mods (not installed_state) and upgrading again
        let m = inst.mods.iter_mut().find(|m| m.id == "raja.songreq").unwrap();
        m.enabled = true;
        let state_before = load_installed_state(&tmp);
        let doc = ModFeedDocument {
            schema_version: 1,
            feed_id: src.id.clone(),
            name: HashMap::new(),
            publisher: String::new(),
            updated_at: String::new(),
            mods: vec![mk_entry("raja.songreq", "1.2.0", "javaagent", "mod", "raja-songreq.jar", b"songreq-v12")],
        };
        let views = evaluate_feed_entries(&src, &doc, &inst, &caps, &state_before, false);
        assert_eq!(views[0].installed_enabled, Some(true));

        let bytes_v12 = b"songreq-v12";
        let entry_v12 = mk_entry("raja.songreq", "1.2.0", "javaagent", "mod", "raja-songreq.jar", bytes_v12);
        let res2 = install_mod_bytes_for_instance(&src, &entry_v12, bytes_v12, &mut inst, &caps).unwrap();
        assert!(res2.enabled, "updating after ModsView toggle must honor instance.mods enabled flag");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn backup_failure_aborts_without_modifying_existing_jar() {
        let tmp = std::env::temp_dir().join(format!("raja-feed-bkpfail-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp.join("mod")).unwrap();
        let target = tmp.join("mod/raja-songreq.jar");
        fs::write(&target, b"original-bytes").unwrap();
        // Force backup create_dir_all failure by placing a regular file at `.raja-mod-backup`.
        fs::write(tmp.join(".raja-mod-backup"), b"blocker").unwrap();

        let src = official_feed_source();
        let caps = CoreJarCapabilities::default();
        let bytes_new = b"new-bytes-should-not-land";
        let entry = mk_entry("raja.songreq", "2.0.0", "javaagent", "mod", "raja-songreq.jar", bytes_new);
        let mut inst = mk_instance(&tmp, "");

        let err = install_mod_bytes_for_instance(&src, &entry, bytes_new, &mut inst, &caps);
        assert!(err.is_err(), "backup failure must abort update");
        assert_eq!(fs::read(&target).unwrap(), b"original-bytes", "existing JAR must stay intact");
        let staging_left: Vec<_> = fs::read_dir(tmp.join(".raja-mod-staging"))
            .unwrap()
            .flatten()
            .collect();
        assert!(staging_left.is_empty(), "failed update must clean up staged temp file");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn migrates_renamed_and_relocated_spi_jars_without_leaving_duplicates() {
        let tmp = std::env::temp_dir().join(format!("raja-feed-rename-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let src = official_feed_source();
        let mut e_caps = CoreJarCapabilities::default();
        e_caps.host_mod_spi = true;
        let mut inst = mk_instance(&tmp, "");

        let v1_bytes = b"widget-v1-bytes";
        let v1 = mk_entry("vendor.widget", "1.0.0", "host-mod-spi", "mods", "widget-1.jar", v1_bytes);
        install_mod_bytes_for_instance(&src, &v1, v1_bytes, &mut inst, &e_caps).unwrap();
        assert!(tmp.join("mods/widget-1.jar").is_file());

        // Rename active SPI JAR: widget-1.jar -> widget-2.jar
        let v2_bytes = b"widget-v2-bytes";
        let v2 = mk_entry("vendor.widget", "2.0.0", "host-mod-spi", "mods", "widget-2.jar", v2_bytes);
        install_mod_bytes_for_instance(&src, &v2, v2_bytes, &mut inst, &e_caps).unwrap();
        let active_jars: Vec<String> = fs::read_dir(tmp.join("mods"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.to_ascii_lowercase().ends_with(".jar"))
            .collect();
        assert_eq!(active_jars, vec!["widget-2.jar"], "old widget-1.jar must be removed after rename migration");

        // Disable, then rename again: widget-2.jar.disabled -> widget-3.jar.disabled
        set_spi_mod_enabled(&mut inst, "vendor.widget", false).unwrap();
        let v3_bytes = b"widget-v3-bytes";
        let v3 = mk_entry("vendor.widget", "3.0.0", "host-mod-spi", "mods", "widget-3.jar", v3_bytes);
        let res3 = install_mod_bytes_for_instance(&src, &v3, v3_bytes, &mut inst, &e_caps).unwrap();
        assert!(!res3.enabled);
        let active_after_disabled: Vec<String> = fs::read_dir(tmp.join("mods"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.to_ascii_lowercase().ends_with(".jar"))
            .collect();
        assert!(active_after_disabled.is_empty());
        let disabled_files: Vec<String> = fs::read_dir(tmp.join("mods/.disabled"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(disabled_files, vec!["widget-3.jar.disabled"]);

        // Relocate across directories: mods/widget-3.jar.disabled -> mod/widget-4.jar (javaagent)
        let v4_bytes = b"widget-v4-bytes";
        let v4 = mk_entry("vendor.widget", "4.0.0", "javaagent", "mod", "widget-4.jar", v4_bytes);
        install_mod_bytes_for_instance(&src, &v4, v4_bytes, &mut inst, &e_caps).unwrap();
        assert!(tmp.join("mod/widget-4.jar").is_file());
        let disabled_left: Vec<String> = fs::read_dir(tmp.join("mods/.disabled"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert!(disabled_left.is_empty(), "old disabled file must be cleaned up on directory migration");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn missing_spi_jar_fails_enable_and_exposes_reinstall() {
        let tmp = std::env::temp_dir().join(format!("raja-feed-missing-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let src = official_feed_source();
        let mut e_caps = CoreJarCapabilities::default();
        e_caps.host_mod_spi = true;
        let mut inst = mk_instance(&tmp, "");

        let bytes = b"arena-v1";
        let entry = mk_entry("beatoraja.arena", "1.0.0", "host-mod-spi", "mods", "arena.jar", bytes);
        install_mod_bytes_for_instance(&src, &entry, bytes, &mut inst, &e_caps).unwrap();
        set_spi_mod_enabled(&mut inst, "beatoraja.arena", false).unwrap();

        // Simulate external removal of the disabled JAR
        fs::remove_file(tmp.join("mods/.disabled/arena.jar.disabled")).unwrap();
        assert!(
            set_spi_mod_enabled(&mut inst, "beatoraja.arena", true).is_err(),
            "enabling a missing SPI JAR must fail instead of reporting enabled"
        );
        let state = load_installed_state(&tmp);
        assert!(!state.installed[0].enabled, "installed state must remain disabled after missing-file error");
        assert!(!inst.mods[0].enabled, "instance mod state must remain disabled after missing-file error");

        let doc = ModFeedDocument {
            schema_version: 1,
            feed_id: src.id.clone(),
            name: HashMap::new(),
            publisher: String::new(),
            updated_at: String::new(),
            mods: vec![entry.clone()],
        };
        let views = evaluate_feed_entries(&src, &doc, &inst, &e_caps, &state, false);
        assert_eq!(views[0].installed_version, None, "missing JAR must expose reinstall even for same version");
        assert!(views[0].compatible);

        // Reinstall succeeds and keeps disabled state
        let repaired = install_mod_bytes_for_instance(&src, &entry, bytes, &mut inst, &e_caps).unwrap();
        assert!(!repaired.enabled);
        assert!(tmp.join("mods/.disabled/arena.jar.disabled").is_file());
        set_spi_mod_enabled(&mut inst, "beatoraja.arena", true).unwrap();
        assert!(tmp.join("mods/arena.jar").is_file());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn load_kind_enforces_implicit_capabilities_when_omitted() {
        let tmp = std::env::temp_dir().join(format!("raja-feed-implicit-cap-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let src = official_feed_source();
        let stock_caps = CoreJarCapabilities::default();
        let mut inst = mk_instance(&tmp, "");
        let state = InstalledModsState::default();

        let spi_bytes = b"spi-no-decl";
        let mut spi_entry = mk_entry("vendor.spi", "1.0.0", "host-mod-spi", "mods", "spi.jar", spi_bytes);
        spi_entry.required_capabilities.clear();

        let ir_bytes = b"ir-no-decl";
        let mut ir_entry = mk_entry("vendor.ir", "1.0.0", "ir-plugin", "ir", "ir.jar", ir_bytes);
        ir_entry.required_capabilities.clear();

        let doc = ModFeedDocument {
            schema_version: 1,
            feed_id: src.id.clone(),
            name: HashMap::new(),
            publisher: String::new(),
            updated_at: String::new(),
            mods: vec![spi_entry.clone(), ir_entry.clone()],
        };
        let views = evaluate_feed_entries(&src, &doc, &inst, &stock_caps, &state, false);
        assert!(!views[0].compatible);
        assert_eq!(views[0].missing_capabilities, vec!["hostModSpi"]);
        assert!(!views[1].compatible);
        assert_eq!(views[1].missing_capabilities, vec!["irConnection"]);

        assert!(install_mod_bytes_for_instance(&src, &spi_entry, spi_bytes, &mut inst, &stock_caps).is_err());
        assert!(install_mod_bytes_for_instance(&src, &ir_entry, ir_bytes, &mut inst, &stock_caps).is_err());

        let mut e_caps = CoreJarCapabilities::default();
        e_caps.host_mod_spi = true;
        e_caps.ir_connection = true;
        assert!(install_mod_bytes_for_instance(&src, &spi_entry, spi_bytes, &mut inst, &e_caps).is_ok());
        assert!(install_mod_bytes_for_instance(&src, &ir_entry, ir_bytes, &mut inst, &e_caps).is_ok());

        let _ = fs::remove_dir_all(&tmp);
    }
}
