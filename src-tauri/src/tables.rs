use crate::models::{
    TableEntryInfo, TableUpdateBatchResult, TableUpdateCheckResult, TableUpdateItemResult,
    TableUpdateProgressEvent,
};
use chrono::{DateTime, Local};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use rayon::prelude::*;
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::sync::Semaphore;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const USER_AGENT: &str = "RajaLauncher/0.2 (beatoraja difficulty table client)";

/// Computes beatoraja's `.bmt` filename for a difficulty table URL (`sha256(url) + ".bmt"`).
pub fn bmt_filename_for_url(url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(url.as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{:02x}", b)).collect();
    format!("{}.bmt", hex)
}

#[derive(Debug, Clone)]
struct ParsedBmt {
    url: String,
    name: String,
    symbol: String,
    folder_count: usize,
    song_count: usize,
    course_count: usize,
    content_hash: [u8; 32],
    file_name: String,
    file_size: u64,
    updated_at: Option<String>,
}

// === Beatoraja-compatible `.bmt` Serialization Structs (LibGDX Json OutputType.json) ===

#[derive(Debug, Clone, Serialize)]
struct BmtTableData {
    url: String,
    name: String,
    tag: String,
    folder: Vec<BmtTableFolder>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    course: Vec<BmtCourseData>,
}

#[derive(Debug, Clone, Serialize)]
struct BmtTableFolder {
    #[serde(rename = "class")]
    class_name: &'static str,
    name: String,
    songs: Vec<BmtSongData>,
}

#[derive(Debug, Clone, Serialize)]
struct BmtSongData {
    #[serde(rename = "class")]
    class_name: &'static str,
    title: String,
    artist: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    md5: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    url: String,
    appendurl: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    ipfs: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    appendipfs: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    org_md5: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct BmtCourseSongData {
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    md5: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct BmtCourseData {
    #[serde(rename = "class")]
    class_name: &'static str,
    name: String,
    hash: Vec<BmtCourseSongData>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    constraint: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    trophy: Vec<BmtTrophyData>,
}

#[derive(Debug, Clone, Serialize)]
struct BmtTrophyData {
    #[serde(rename = "class")]
    class_name: &'static str,
    name: String,
    missrate: f32,
    scorerate: f32,
}

#[derive(Debug, Clone)]
struct BuiltTable {
    data: BmtTableData,
    folder_count: usize,
    song_count: usize,
    course_count: usize,
    content_hash: [u8; 32],
}

#[derive(Debug, Clone)]
enum FetchTableError {
    NoBmstableMeta(String),
    WithHeader {
        name: Option<String>,
        symbol: Option<String>,
        message: String,
    },
    General(String),
}

impl FetchTableError {
    fn message(&self) -> &str {
        match self {
            Self::NoBmstableMeta(m) => m,
            Self::WithHeader { message, .. } => message,
            Self::General(m) => m,
        }
    }

    fn header_meta(&self) -> (Option<String>, Option<String>) {
        match self {
            Self::WithHeader { name, symbol, .. } => (name.clone(), symbol.clone()),
            _ => (None, None),
        }
    }
}

/// Fast single-pass trailing-comma stripper for LibGDX JSON so `serde_json` parses multi-MB `.bmt` files in milliseconds.
fn strip_trailing_commas(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let mut in_str = false;
    let mut escape = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            out.push(b);
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
            out.push(b);
            i += 1;
            continue;
        }
        if b == b',' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && (bytes[j] == b'}' || bytes[j] == b']') {
                // Skip trailing comma
                i += 1;
                continue;
            }
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

/// Parses JSON rapidly via `serde_json`, falling back to trailing-comma stripping and `json5` for loose BMS tables.
fn parse_lenient_json(input: &str) -> Result<Value, String> {
    let trimmed = input.trim().trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("Empty JSON response".to_string());
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Ok(v);
    }
    let cleaned = strip_trailing_commas(trimmed);
    if let Ok(v) = serde_json::from_str::<Value>(&cleaned) {
        return Ok(v);
    }
    json5::from_str::<Value>(trimmed).map_err(|e| e.to_string())
}

/// Produces a clear, user-friendly error message when a `header` or `data_url` returns HTML/error text instead of JSON.
fn diagnose_non_json_body(body: &str, parse_err: &str) -> String {
    let trimmed = body.trim().trim_start_matches('\u{feff}').trim();
    let lower = trimmed.to_lowercase();
    let looks_like_html = lower.starts_with("<!doctype html")
        || lower.starts_with("<html")
        || lower.contains("<html")
        || lower.contains("<head>");

    // Google Apps Script Rhino runtime deprecation error page (common across older BMS tables)
    if (body.contains("Rhino") || lower.contains("rhino"))
        && (body.contains("非推奨")
            || body.contains("サポートが終了")
            || lower.contains("deprecated")
            || lower.contains("no longer supported")
            || lower.contains("discontinued"))
    {
        return "Google Apps Script expired (Rhino runtime discontinued)".to_string();
    }

    if looks_like_html {
        if let Ok(re) = Regex::new(r"(?is)<title[^>]*>(.*?)</title>") {
            if let Some(cap) = re.captures(trimmed) {
                let title = cap
                    .get(1)
                    .map(|m| m.as_str().split_whitespace().collect::<Vec<_>>().join(" "))
                    .unwrap_or_default();
                if !title.is_empty() && title.len() <= 80 {
                    return format!("Data URL returned HTML instead of JSON ({})", title);
                }
            }
        }
        return "Data URL returned HTML instead of JSON".to_string();
    }

    let short_err = if parse_err.len() > 96 {
        format!("{}...", &parse_err[..96])
    } else {
        parse_err.to_string()
    };
    format!("JSON parse error: {}", short_err)
}

fn canonical_song_hash(md5: Option<&str>, sha256: Option<&str>) -> String {
    if let Some(m) = md5 {
        let t = m.trim().to_ascii_lowercase();
        if !t.is_empty() {
            return format!("m:{}", t);
        }
    }
    if let Some(s) = sha256 {
        let t = s.trim().to_ascii_lowercase();
        if !t.is_empty() {
            return format!("s:{}", t);
        }
    }
    String::new()
}

/// Computes a deterministic fingerprint over `(folder_name, song_hash)` entries and course song hashes.
fn compute_table_content_hash(
    folders: &[(String, Vec<String>)],
    courses: &[(String, Vec<String>)],
) -> [u8; 32] {
    let mut entries: Vec<String> = Vec::new();
    for (fname, hashes) in folders {
        for h in hashes {
            entries.push(format!("F|{}|{}", fname, h));
        }
    }
    for (cname, hashes) in courses {
        entries.push(format!("C|{}|{}", cname, hashes.join(",")));
    }
    entries.sort();
    let mut hasher = Sha256::new();
    for e in entries {
        hasher.update(e.as_bytes());
        hasher.update(b"\n");
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn parse_bmt_file(path: &Path) -> Option<ParsedBmt> {
    let meta = fs::metadata(path).ok()?;
    let file = File::open(path).ok()?;
    let mut decoder = GzDecoder::new(file);
    let mut raw = String::new();
    if decoder.read_to_string(&mut raw).is_err() {
        // Fallback: plain JSON if uncompressed
        raw = fs::read_to_string(path).ok()?;
    }

    let val = parse_lenient_json(&raw).ok()?;
    let url = val
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let name = val
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let symbol = val
        .get("tag")
        .or_else(|| val.get("symbol"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let mut folder_count = 0usize;
    let mut song_count = 0usize;
    let mut folder_fp: Vec<(String, Vec<String>)> = Vec::new();
    if let Some(folders) = val.get("folder").and_then(|v| v.as_array()) {
        folder_count = folders.len();
        for f in folders {
            let fname = f
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let mut hashes = Vec::new();
            if let Some(songs) = f.get("songs").and_then(|s| s.as_array()) {
                song_count += songs.len();
                for s in songs {
                    let h = canonical_song_hash(
                        s.get("md5").and_then(|v| v.as_str()),
                        s.get("sha256").and_then(|v| v.as_str()),
                    );
                    if !h.is_empty() {
                        hashes.push(h);
                    }
                }
            }
            folder_fp.push((fname, hashes));
        }
    }

    let mut course_fp: Vec<(String, Vec<String>)> = Vec::new();
    let course_count = if let Some(courses) = val.get("course").and_then(|v| v.as_array()) {
        for c in courses {
            let cname = c
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let mut chashes = Vec::new();
            if let Some(arr) = c.get("hash").and_then(|v| v.as_array()) {
                for s in arr {
                    let h = canonical_song_hash(
                        s.get("md5").and_then(|v| v.as_str()),
                        s.get("sha256").and_then(|v| v.as_str()),
                    );
                    if !h.is_empty() {
                        chashes.push(h);
                    }
                }
            }
            course_fp.push((cname, chashes));
        }
        courses.len()
    } else {
        0
    };

    let content_hash = compute_table_content_hash(&folder_fp, &course_fp);

    let updated_at = meta.modified().ok().map(|t| {
        let dt: DateTime<Local> = t.into();
        dt.format("%Y-%m-%d %H:%M").to_string()
    });

    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();

    Some(ParsedBmt {
        url,
        name,
        symbol,
        folder_count,
        song_count,
        course_count,
        content_hash,
        file_name,
        file_size: meta.len(),
        updated_at,
    })
}

fn resolve_table_dir(game_dir: &Path, table_dir_rel: &str) -> PathBuf {
    if Path::new(table_dir_rel).is_absolute() {
        PathBuf::from(table_dir_rel)
    } else {
        game_dir.join(table_dir_rel)
    }
}

fn load_parsed_bmts(table_dir: &Path) -> (HashMap<String, ParsedBmt>, HashMap<String, ParsedBmt>) {
    let mut bmt_paths = Vec::new();
    if let Ok(entries) = fs::read_dir(table_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(ext) = p.extension() {
                    if ext.eq_ignore_ascii_case("bmt") {
                        bmt_paths.push(p);
                    }
                }
            }
        }
    }

    let parsed_list: Vec<ParsedBmt> = bmt_paths
        .par_iter()
        .filter_map(|p| parse_bmt_file(p))
        .collect();

    let mut by_filename: HashMap<String, ParsedBmt> = HashMap::with_capacity(parsed_list.len());
    let mut by_url: HashMap<String, ParsedBmt> = HashMap::with_capacity(parsed_list.len());
    for parsed in parsed_list {
        if !parsed.url.is_empty() {
            by_url.insert(normalize_url(&parsed.url), parsed.clone());
        }
        by_filename.insert(parsed.file_name.to_lowercase(), parsed);
    }
    (by_filename, by_url)
}

/// Reads all cached `.bmt` files in `<game_dir>/<tablepath>` and maps them onto the configured `table_urls`.
pub fn inspect_tables(
    game_dir: &Path,
    table_dir_rel: &str,
    table_urls: &[String],
) -> Vec<TableEntryInfo> {
    let table_dir = resolve_table_dir(game_dir, table_dir_rel);
    let (by_filename, by_url) = load_parsed_bmts(&table_dir);

    table_urls
        .iter()
        .map(|url| {
            let expected = bmt_filename_for_url(url).to_lowercase();
            let matched = by_filename
                .get(&expected)
                .or_else(|| by_url.get(&normalize_url(url)));

            if let Some(bmt) = matched {
                TableEntryInfo {
                    url: url.clone(),
                    loaded: true,
                    name: if bmt.name.is_empty() {
                        fallback_name_from_url(url)
                    } else {
                        bmt.name.clone()
                    },
                    symbol: bmt.symbol.clone(),
                    folder_count: bmt.folder_count,
                    song_count: bmt.song_count,
                    course_count: bmt.course_count,
                    bmt_file: Some(bmt.file_name.clone()),
                    file_size: bmt.file_size,
                    updated_at: bmt.updated_at.clone(),
                }
            } else {
                TableEntryInfo {
                    url: url.clone(),
                    loaded: false,
                    name: fallback_name_from_url(url),
                    symbol: String::new(),
                    folder_count: 0,
                    song_count: 0,
                    course_count: 0,
                    bmt_file: None,
                    file_size: 0,
                    updated_at: None,
                }
            }
        })
        .collect()
}

fn normalize_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_lowercase()
}

fn fallback_name_from_url(url: &str) -> String {
    url.trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string()
}

/// Resolves a potentially relative URL (like `header.json` or `./score.json`) against a base page URL.
fn resolve_relative_url(base_url: &str, rel: &str) -> String {
    let trimmed = rel.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return trimmed.to_string();
    }
    if let Ok(base) = reqwest::Url::parse(base_url) {
        if let Ok(joined) = base.join(trimmed) {
            return joined.to_string();
        }
    }
    trimmed.to_string()
}

/// Extracts `<meta name="bmstable" content="...">` while ignoring HTML comments and supporting unquoted/multiline attributes.
fn extract_bmstable_meta(html: &str) -> Option<String> {
    let stripped = if let Ok(comment_re) = Regex::new(r"(?s)<!--.*?-->") {
        comment_re.replace_all(html, "").into_owned()
    } else {
        html.to_string()
    };

    let meta_tag_re = Regex::new(r"(?is)<meta\b[^>]*>").ok()?;
    let name_re = Regex::new(r#"(?i)\bname\s*=\s*(?:"bmstable"|'bmstable'|bmstable(?:\s|/|>|$))"#).ok()?;
    let content_re =
        Regex::new(r#"(?is)\bcontent\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s"'=<>`]+))"#).ok()?;

    for m in meta_tag_re.find_iter(&stripped) {
        let tag = m.as_str();
        if name_re.is_match(tag) {
            if let Some(c) = content_re.captures(tag) {
                let val = c
                    .get(1)
                    .or_else(|| c.get(2))
                    .or_else(|| c.get(3))
                    .map(|v| v.as_str().trim().to_string())?;
                if !val.is_empty() {
                    return Some(val);
                }
            }
        }
    }
    None
}

// === Windows System Proxy Parsing & HTTP Client Builder ===

#[derive(Debug, Clone, PartialEq, Eq)]
struct WindowsProxyConfig {
    all: Option<String>,
    http: Option<String>,
    https: Option<String>,
    no_proxy: Option<String>,
}

fn ensure_proxy_scheme(raw: &str, default_scheme: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("{}://{}", default_scheme, trimmed)
    }
}

fn parse_windows_proxy_server(server: &str, override_list: Option<&str>) -> Option<WindowsProxyConfig> {
    let s = server.trim();
    if s.is_empty() {
        return None;
    }

    let no_proxy = override_list.and_then(|ov| {
        let parts: Vec<String> = ov
            .split(';')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .flat_map(|p| {
                if p.eq_ignore_ascii_case("<local>") {
                    vec![
                        "localhost".to_string(),
                        "127.0.0.1".to_string(),
                        "::1".to_string(),
                    ]
                } else {
                    vec![p.to_string()]
                }
            })
            .collect();
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(","))
        }
    });

    if !s.contains('=') {
        return Some(WindowsProxyConfig {
            all: Some(ensure_proxy_scheme(s, "http")),
            http: None,
            https: None,
            no_proxy,
        });
    }

    let mut http = None;
    let mut https = None;
    let mut socks = None;
    for part in s.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if val.is_empty() {
                continue;
            }
            match key.as_str() {
                "http" => http = Some(ensure_proxy_scheme(val, "http")),
                "https" => https = Some(ensure_proxy_scheme(val, "http")),
                "socks" | "socks5" => socks = Some(ensure_proxy_scheme(val, "socks5")),
                _ => {}
            }
        }
    }

    if http.is_none() && https.is_none() {
        if let Some(sk) = socks {
            return Some(WindowsProxyConfig {
                all: Some(sk),
                http: None,
                https: None,
                no_proxy,
            });
        }
        return None;
    }

    Some(WindowsProxyConfig {
        all: None,
        http,
        https,
        no_proxy,
    })
}

#[cfg(target_os = "windows")]
fn detect_windows_system_proxy() -> Option<WindowsProxyConfig> {
    // Respect explicit environment proxies first (reqwest handles them automatically).
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(v) = std::env::var(key) {
            if !v.trim().is_empty() {
                return None;
            }
        }
    }

    let mut cmd = Command::new("reg");
    cmd.args([
        "query",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut enabled = false;
    let mut server: Option<String> = None;
    let mut override_list: Option<String> = None;

    for line in text.lines() {
        let trimmed = line.trim();
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() >= 3 {
            match parts[0] {
                "ProxyEnable" => {
                    let val = parts[2].trim();
                    enabled = val == "0x1" || val == "1";
                }
                "ProxyServer" => {
                    // Preserve any spaces (unlikely in host:port, but safe)
                    server = Some(parts[2..].join(" "));
                }
                "ProxyOverride" => {
                    override_list = Some(parts[2..].join(" "));
                }
                _ => {}
            }
        }
    }

    if !enabled {
        return None;
    }
    parse_windows_proxy_server(server.as_deref()?, override_list.as_deref())
}

#[cfg(not(target_os = "windows"))]
fn detect_windows_system_proxy() -> Option<WindowsProxyConfig> {
    None
}

fn build_http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .connect_timeout(std::time::Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent(USER_AGENT);

    if let Some(pcfg) = detect_windows_system_proxy() {
        let np = pcfg
            .no_proxy
            .as_deref()
            .and_then(reqwest::NoProxy::from_string);
        if let Some(all_url) = pcfg.all {
            if let Ok(p) = reqwest::Proxy::all(&all_url) {
                builder = builder.proxy(p.no_proxy(np.clone()));
            }
        } else {
            if let Some(http_url) = pcfg.http {
                if let Ok(p) = reqwest::Proxy::http(&http_url) {
                    builder = builder.proxy(p.no_proxy(np.clone()));
                }
            }
            if let Some(https_url) = pcfg.https {
                if let Ok(p) = reqwest::Proxy::https(&https_url) {
                    builder = builder.proxy(p.no_proxy(np));
                }
            }
        }
    }

    builder
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {}", e))
}

// === Beatoraja-Compatible Table Builder ===

fn json_scalar_to_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn json_f32(v: &Value) -> Option<f32> {
    match v {
        Value::Number(n) => n.as_f64().map(|f| f as f32),
        Value::String(s) => s.trim().parse::<f32>().ok(),
        _ => None,
    }
}

/// Maps a BMS table constraint token onto Beatoraja's `CourseDataConstraint` enum name and slot type (0..4).
fn map_course_constraint(raw: &str) -> Option<(&'static str, usize)> {
    match raw.trim() {
        "grade" => Some(("CLASS", 0)),
        "grade_mirror" => Some(("MIRROR", 0)),
        "grade_random" => Some(("RANDOM", 0)),
        "no_speed" => Some(("NO_SPEED", 1)),
        "no_good" => Some(("NO_GOOD", 2)),
        "no_great" => Some(("NO_GREAT", 2)),
        "gauge_lr2" => Some(("GAUGE_LR2", 3)),
        "gauge_5k" => Some(("GAUGE_5KEYS", 3)),
        "gauge_7k" => Some(("GAUGE_7KEYS", 3)),
        "gauge_9k" => Some(("GAUGE_9KEYS", 3)),
        "gauge_24k" => Some(("GAUGE_24KEYS", 3)),
        "ln" => Some(("LN", 4)),
        "cn" => Some(("CN", 4)),
        "hcn" => Some(("HCN", 4)),
        _ => None,
    }
}

fn parse_single_course(obj: &serde_json::Map<String, Value>, default_constraints: &[&str]) -> Option<BmtCourseData> {
    let mut songs: Vec<BmtCourseSongData> = Vec::new();
    if let Some(charts) = obj.get("charts").and_then(|v| v.as_array()) {
        for (idx, item) in charts.iter().enumerate() {
            let Some(m) = item.as_object() else {
                continue;
            };
            let md5 = m
                .get("md5")
                .and_then(json_scalar_to_string)
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            let sha256 = m
                .get("sha256")
                .and_then(json_scalar_to_string)
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            if md5.is_none() && sha256.is_none() {
                return None;
            }
            let title = m
                .get("title")
                .and_then(json_scalar_to_string)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("course {}", idx + 1));
            songs.push(BmtCourseSongData { title, md5, sha256 });
        }
    } else if let Some(md5s) = obj.get("md5").and_then(|v| v.as_array()) {
        for (idx, item) in md5s.iter().enumerate() {
            let Some(hash) = json_scalar_to_string(item)
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
            else {
                return None;
            };
            songs.push(BmtCourseSongData {
                title: format!("course {}", idx + 1),
                md5: Some(hash),
                sha256: None,
            });
        }
    } else if let Some(shas) = obj.get("sha256").and_then(|v| v.as_array()) {
        for (idx, item) in shas.iter().enumerate() {
            let Some(hash) = json_scalar_to_string(item)
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
            else {
                return None;
            };
            songs.push(BmtCourseSongData {
                title: format!("course {}", idx + 1),
                md5: None,
                sha256: Some(hash),
            });
        }
    }

    if songs.is_empty() {
        return None;
    }

    let name = obj
        .get("name")
        .and_then(json_scalar_to_string)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "No Course Title".to_string());

    // Deduplicate constraints by type slot (0..5), keeping first per slot like CourseData.validate()
    let mut slots: [Option<&'static str>; 5] = [None; 5];
    if let Some(arr) = obj.get("constraint").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                if let Some((enum_name, slot)) = map_course_constraint(s) {
                    if slots[slot].is_none() {
                        slots[slot] = Some(enum_name);
                    }
                }
            }
        }
    } else {
        for &c in default_constraints {
            if let Some((enum_name, slot)) = map_course_constraint(c) {
                if slots[slot].is_none() {
                    slots[slot] = Some(enum_name);
                }
            }
        }
    }
    let constraint: Vec<String> = slots
        .into_iter()
        .flatten()
        .map(|s| s.to_string())
        .collect();

    let mut trophy = Vec::new();
    if let Some(tarr) = obj.get("trophy").and_then(|v| v.as_array()) {
        for item in tarr {
            let Some(tm) = item.as_object() else {
                continue;
            };
            let Some(tname) = tm.get("name").and_then(json_scalar_to_string) else {
                continue;
            };
            let missrate = tm.get("missrate").and_then(json_f32).unwrap_or(0.0);
            let scorerate = tm.get("scorerate").and_then(json_f32).unwrap_or(100.0);
            if !tname.is_empty() && missrate > 0.0 && scorerate < 100.0 {
                trophy.push(BmtTrophyData {
                    class_name: "bms.player.beatoraja.CourseData$TrophyData",
                    name: tname,
                    missrate,
                    scorerate,
                });
            }
        }
    }

    Some(BmtCourseData {
        class_name: "bms.player.beatoraja.CourseData",
        name,
        hash: songs,
        constraint,
        trophy,
    })
}

fn parse_courses(header_json: &Value) -> Vec<BmtCourseData> {
    let mut out = Vec::new();
    if let Some(course_val) = header_json.get("course").and_then(|v| v.as_array()) {
        if course_val.is_empty() {
            return out;
        }
        // `course` may be `[[{...}, ...], ...]` (nested groups) OR `[{...}, ...]` (flat)
        if course_val[0].is_array() {
            for group in course_val {
                if let Some(garr) = group.as_array() {
                    for item in garr {
                        if let Some(obj) = item.as_object() {
                            if let Some(c) = parse_single_course(obj, &[]) {
                                out.push(c);
                            }
                        }
                    }
                }
            }
        } else {
            for item in course_val {
                if let Some(obj) = item.as_object() {
                    if let Some(c) = parse_single_course(obj, &[]) {
                        out.push(c);
                    }
                }
            }
        }
    } else if let Some(grade_arr) = header_json.get("grade").and_then(|v| v.as_array()) {
        for item in grade_arr {
            if let Some(obj) = item.as_object() {
                if let Some(c) = parse_single_course(obj, &["grade_mirror", "gauge_lr2"]) {
                    out.push(c);
                }
            }
        }
    }
    out
}

/// Finds a common non-empty prefix shared by song levels such that stripping it matches `level_order`.
/// Handles tables like `bms_sara_1st` where `level_order` is `[-1, 0, ..., 15]` while song `level` is `"◎-1"`, `"◎0"`, ...
fn find_common_level_prefix(levels: &[String], level_order: &[String]) -> Option<String> {
    if levels.is_empty() || level_order.is_empty() {
        return None;
    }
    let lo_set: HashSet<&str> = level_order.iter().map(|s| s.as_str()).collect();
    let first = &levels[0];
    let mut prefix_len = first.len();
    for lv in &levels[1..] {
        prefix_len = first
            .char_indices()
            .zip(lv.char_indices())
            .take_while(|((_, c1), (_, c2))| c1 == c2)
            .last()
            .map(|((idx, c), _)| idx + c.len_utf8())
            .unwrap_or(0)
            .min(prefix_len);
        if prefix_len == 0 {
            return None;
        }
    }
    let candidate = &first[..prefix_len];
    if candidate.is_empty() {
        return None;
    }

    // Try candidate and any shorter char-boundary prefix (in case e.g. all songs happened to start with "◎1")
    let mut boundaries: Vec<usize> = candidate
        .char_indices()
        .map(|(i, c)| i + c.len_utf8())
        .collect();
    boundaries.reverse();
    for end in boundaries {
        let pfx = &candidate[..end];
        let matched = levels
            .iter()
            .filter(|lv| {
                lv.strip_prefix(pfx)
                    .map(|rest| lo_set.contains(rest))
                    .unwrap_or(false)
            })
            .count();
        if matched > 0 {
            return Some(pfx.to_string());
        }
    }
    None
}

/// Builds a Beatoraja-compatible `BuiltTable` from parsed `header.json` and one or more `data.json` arrays.
fn build_table_data(
    original_url: &str,
    header_json: &Value,
    data_arrays: &[Vec<Value>],
) -> Result<BuiltTable, String> {
    let name = header_json
        .get("name")
        .and_then(json_scalar_to_string)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_name_from_url(original_url));

    let tag = header_json
        .get("symbol")
        .or_else(|| header_json.get("tag"))
        .and_then(json_scalar_to_string)
        .unwrap_or_default();

    let level_order: Vec<String> = header_json
        .get("level_order")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(json_scalar_to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    // Optional `data_rule` level remapping per data_url (supported by Beatoraja DifficultyTableParser)
    let data_rules: Vec<Option<&serde_json::Map<String, Value>>> = header_json
        .get("data_rule")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().map(|v| v.as_object()).collect())
        .unwrap_or_default();

    struct RawSong {
        level: String,
        song: BmtSongData,
    }

    let mut raw_songs: Vec<RawSong> = Vec::new();
    for (arr_idx, arr) in data_arrays.iter().enumerate() {
        let rule = data_rules.get(arr_idx).and_then(|r| *r);
        for item in arr {
            let Some(m) = item.as_object() else {
                continue;
            };
            let Some(mut level) = m.get("level").and_then(json_scalar_to_string) else {
                continue;
            };
            if let Some(rule_map) = rule {
                if let Some(mapped) = rule_map.get(&level).and_then(json_scalar_to_string) {
                    level = mapped;
                }
            }

            // Exact Beatoraja DifficultyTableParser rule: (md5.len() > 24 || sha256.len() > 24)
            let md5_raw = m
                .get("md5")
                .and_then(json_scalar_to_string)
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let sha256_raw = m
                .get("sha256")
                .and_then(json_scalar_to_string)
                .map(|s| s.trim().to_string())
                .unwrap_or_default();

            if md5_raw.chars().count() <= 24 && sha256_raw.chars().count() <= 24 {
                continue;
            }

            // Exact Beatoraja SongData.validate() rule: non-empty title + non-empty md5 or sha256
            let title = m
                .get("title")
                .and_then(json_scalar_to_string)
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }

            let artist = m
                .get("artist")
                .and_then(json_scalar_to_string)
                .unwrap_or_default();
            let url = m
                .get("url")
                .and_then(json_scalar_to_string)
                .unwrap_or_default();
            let appendurl = m
                .get("url_diff")
                .and_then(json_scalar_to_string)
                .unwrap_or_default();
            let ipfs = m
                .get("ipfs")
                .and_then(json_scalar_to_string)
                .filter(|s| !s.is_empty());
            let appendipfs = m
                .get("ipfs_diff")
                .and_then(json_scalar_to_string)
                .filter(|s| !s.is_empty());

            let mut org_md5 = Vec::new();
            if let Some(om) = m.get("org_md5") {
                match om {
                    Value::String(s) if !s.trim().is_empty() => {
                        org_md5.push(s.trim().to_ascii_lowercase());
                    }
                    Value::Array(oa) => {
                        for x in oa {
                            if let Some(s) = json_scalar_to_string(x) {
                                let t = s.trim();
                                if !t.is_empty() {
                                    org_md5.push(t.to_ascii_lowercase());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }

            let md5 = if md5_raw.is_empty() {
                None
            } else {
                Some(md5_raw.to_ascii_lowercase())
            };
            let sha256 = if sha256_raw.is_empty() {
                None
            } else {
                Some(sha256_raw.to_ascii_lowercase())
            };

            raw_songs.push(RawSong {
                level,
                song: BmtSongData {
                    class_name: "bms.player.beatoraja.song.SongData",
                    title,
                    artist,
                    md5,
                    sha256,
                    url,
                    appendurl,
                    ipfs,
                    appendipfs,
                    org_md5,
                },
            });
        }
    }

    // Group songs into folders preserving Beatoraja's exact ordering and validation
    let mut folders: Vec<BmtTableFolder> = Vec::new();
    if !level_order.is_empty() {
        let mut by_level: HashMap<&str, Vec<BmtSongData>> = HashMap::new();
        for rs in &raw_songs {
            by_level
                .entry(rs.level.as_str())
                .or_default()
                .push(rs.song.clone());
        }
        for lo in &level_order {
            if let Some(songs) = by_level.remove(lo.as_str()) {
                if !songs.is_empty() {
                    folders.push(BmtTableFolder {
                        class_name: "bms.player.beatoraja.TableData$TableFolder",
                        name: format!("{}{}", tag, lo),
                        songs,
                    });
                }
            }
        }

        // Fallback ONLY if strict level_order produced 0 folders while valid songs exist
        // (fixes tables like `bms_sara_1st` where `level_order` is `[-1..15]` and song levels are `"◎-1".."◎15"`)
        if folders.is_empty() && !raw_songs.is_empty() {
            let song_levels: Vec<String> = raw_songs.iter().map(|s| s.level.clone()).collect();
            if let Some(pfx) = find_common_level_prefix(&song_levels, &level_order) {
                let mut by_stripped: HashMap<&str, Vec<BmtSongData>> = HashMap::new();
                for rs in &raw_songs {
                    if let Some(stripped) = rs.level.strip_prefix(pfx.as_str()) {
                        by_stripped
                            .entry(stripped)
                            .or_default()
                            .push(rs.song.clone());
                    }
                }
                for lo in &level_order {
                    if let Some(songs) = by_stripped.remove(lo.as_str()) {
                        if !songs.is_empty() {
                            folders.push(BmtTableFolder {
                                class_name: "bms.player.beatoraja.TableData$TableFolder",
                                name: format!("{}{}", tag, lo),
                                songs,
                            });
                        }
                    }
                }
            }

            // Secondary fallback: preserve order of appearance of actual song levels
            if folders.is_empty() {
                let mut seen: Vec<String> = Vec::new();
                let mut by_lv: HashMap<String, Vec<BmtSongData>> = HashMap::new();
                for rs in raw_songs {
                    if !by_lv.contains_key(&rs.level) {
                        seen.push(rs.level.clone());
                    }
                    by_lv.entry(rs.level).or_default().push(rs.song);
                }
                for lv in seen {
                    if let Some(songs) = by_lv.remove(&lv) {
                        if !songs.is_empty() {
                            let fname = if !tag.is_empty() && lv.starts_with(&tag) {
                                lv
                            } else {
                                format!("{}{}", tag, lv)
                            };
                            folders.push(BmtTableFolder {
                                class_name: "bms.player.beatoraja.TableData$TableFolder",
                                name: fname,
                                songs,
                            });
                        }
                    }
                }
            }
        }
    } else {
        // Empty level_order: collect distinct levels in appearance order (exact Beatoraja behavior)
        let mut seen: Vec<String> = Vec::new();
        let mut by_lv: HashMap<String, Vec<BmtSongData>> = HashMap::new();
        for rs in raw_songs {
            if !by_lv.contains_key(&rs.level) {
                seen.push(rs.level.clone());
            }
            by_lv.entry(rs.level).or_default().push(rs.song);
        }
        for lv in seen {
            if let Some(songs) = by_lv.remove(&lv) {
                if !songs.is_empty() {
                    folders.push(BmtTableFolder {
                        class_name: "bms.player.beatoraja.TableData$TableFolder",
                        name: format!("{}{}", tag, lv),
                        songs,
                    });
                }
            }
        }
    }

    let courses = parse_courses(header_json);
    if folders.is_empty() && courses.is_empty() {
        return Err("Table contains no valid songs or courses".to_string());
    }

    let folder_count = folders.len();
    let song_count: usize = folders.iter().map(|f| f.songs.len()).sum();
    let course_count = courses.len();

    let folder_fp: Vec<(String, Vec<String>)> = folders
        .iter()
        .map(|f| {
            let hs = f
                .songs
                .iter()
                .map(|s| canonical_song_hash(s.md5.as_deref(), s.sha256.as_deref()))
                .filter(|h| !h.is_empty())
                .collect();
            (f.name.clone(), hs)
        })
        .collect();
    let course_fp: Vec<(String, Vec<String>)> = courses
        .iter()
        .map(|c| {
            let hs = c
                .hash
                .iter()
                .map(|s| canonical_song_hash(s.md5.as_deref(), s.sha256.as_deref()))
                .filter(|h| !h.is_empty())
                .collect();
            (c.name.clone(), hs)
        })
        .collect();
    let content_hash = compute_table_content_hash(&folder_fp, &course_fp);

    Ok(BuiltTable {
        data: BmtTableData {
            url: original_url.to_string(),
            name,
            tag,
            folder: folders,
            course: courses,
        },
        folder_count,
        song_count,
        course_count,
        content_hash,
    })
}

/// Atomically writes a gzip-compressed Beatoraja `.bmt` file readable by both beatoraja and RajaLauncher.
fn write_bmt_file(table_dir: &Path, table: &BmtTableData) -> Result<PathBuf, String> {
    fs::create_dir_all(table_dir).map_err(|e| format!("Failed to create table dir: {}", e))?;
    let file_name = bmt_filename_for_url(&table.url);
    let target_path = table_dir.join(&file_name);
    let tmp_path = table_dir.join(format!("{}.tmp", file_name));

    let json_str = serde_json::to_string_pretty(table)
        .map_err(|e| format!("Failed to serialize .bmt JSON: {}", e))?;

    {
        let file = File::create(&tmp_path)
            .map_err(|e| format!("Failed to create temp .bmt file: {}", e))?;
        let mut encoder = GzEncoder::new(file, Compression::default());
        encoder
            .write_all(json_str.as_bytes())
            .map_err(|e| format!("Failed to write gzip .bmt data: {}", e))?;
        encoder
            .finish()
            .map_err(|e| format!("Failed to finalize gzip .bmt file: {}", e))?;
    }

    // Replace existing target cleanly on Windows
    if target_path.exists() {
        let _ = fs::remove_file(&target_path);
    }
    fs::rename(&tmp_path, &target_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("Failed to move .bmt into place: {}", e)
    })?;

    Ok(target_path)
}

async fn fetch_text_lossy(
    client: &reqwest::Client,
    url: &str,
) -> Result<(String, String), String> {
    let resp = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let final_url = resp.url().to_string();
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok((final_url, text))
}

/// Fetches a BMS difficulty table (HTML -> header JSON -> data JSON array(s)) and builds a Beatoraja-compatible `BuiltTable`.
async fn fetch_and_build_table(
    client: &reqwest::Client,
    original_url: &str,
) -> Result<BuiltTable, FetchTableError> {
    let (final_url, body) = fetch_text_lossy(client, original_url)
        .await
        .map_err(FetchTableError::General)?;

    // Determine header JSON: either URL returned JSON directly, or HTML contains <meta name="bmstable">
    let (header_base_url, header_json): (String, Value) = match parse_lenient_json(&body) {
        Ok(v) if v.is_object() => (final_url.clone(), v),
        _ => {
            let Some(meta_href) = extract_bmstable_meta(&body) else {
                return Err(FetchTableError::NoBmstableMeta(
                    "No <meta name=\"bmstable\"> found".to_string(),
                ));
            };
            let header_url = resolve_relative_url(&final_url, &meta_href);
            let (h_final, h_text) = fetch_text_lossy(client, &header_url)
                .await
                .map_err(|e| FetchTableError::General(format!("Header fetch failed: {}", e)))?;
            let h_val = parse_lenient_json(&h_text).map_err(|e| {
                FetchTableError::General(format!(
                    "Header {}",
                    diagnose_non_json_body(&h_text, &e)
                ))
            })?;
            (h_final, h_val)
        }
    };

    let remote_name = header_json
        .get("name")
        .and_then(json_scalar_to_string)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let remote_symbol = header_json
        .get("symbol")
        .or_else(|| header_json.get("tag"))
        .and_then(json_scalar_to_string)
        .filter(|s| !s.is_empty());

    let data_urls: Vec<String> = match header_json.get("data_url") {
        Some(Value::String(s)) if !s.trim().is_empty() => {
            vec![resolve_relative_url(&header_base_url, s)]
        }
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| resolve_relative_url(&header_base_url, s))
            .collect(),
        _ => Vec::new(),
    };

    if data_urls.is_empty() {
        return Err(FetchTableError::WithHeader {
            name: remote_name,
            symbol: remote_symbol,
            message: "Header missing data_url".to_string(),
        });
    }

    let mut data_arrays: Vec<Vec<Value>> = Vec::with_capacity(data_urls.len());
    for durl in &data_urls {
        let (_d_final, d_text) = match fetch_text_lossy(client, durl).await {
            Ok(res) => res,
            Err(e) => {
                return Err(FetchTableError::WithHeader {
                    name: remote_name,
                    symbol: remote_symbol,
                    message: format!("Data fetch failed: {}", e),
                });
            }
        };
        let d_val = match parse_lenient_json(&d_text) {
            Ok(v) => v,
            Err(e) => {
                return Err(FetchTableError::WithHeader {
                    name: remote_name,
                    symbol: remote_symbol,
                    message: diagnose_non_json_body(&d_text, &e),
                });
            }
        };
        match d_val {
            Value::Array(arr) => data_arrays.push(arr),
            _ => {
                return Err(FetchTableError::WithHeader {
                    name: remote_name,
                    symbol: remote_symbol,
                    message: "Data URL JSON is not an array".to_string(),
                });
            }
        }
    }

    build_table_data(original_url, &header_json, &data_arrays).map_err(|msg| {
        FetchTableError::WithHeader {
            name: remote_name,
            symbol: remote_symbol,
            message: msg,
        }
    })
}

async fn check_single_table(
    client: &reqwest::Client,
    url: &str,
    local: Option<&ParsedBmt>,
) -> TableUpdateCheckResult {
    let local_song_count = local.map(|b| b.song_count).unwrap_or(0);
    match fetch_and_build_table(client, url).await {
        Ok(built) => {
            let (status, delta) = match local {
                None => ("not_loaded".to_string(), built.song_count as i64),
                Some(bmt) => {
                    let diff = built.song_count as i64 - bmt.song_count as i64;
                    if diff != 0 {
                        ("update_available".to_string(), diff)
                    } else if built.course_count != bmt.course_count
                        || built.content_hash != bmt.content_hash
                    {
                        ("update_available".to_string(), 0)
                    } else {
                        ("up_to_date".to_string(), 0)
                    }
                }
            };
            TableUpdateCheckResult {
                url: url.to_string(),
                status,
                remote_name: Some(built.data.name),
                remote_symbol: if built.data.tag.is_empty() {
                    None
                } else {
                    Some(built.data.tag)
                },
                remote_song_count: Some(built.song_count),
                local_song_count,
                delta,
                message: None,
            }
        }
        Err(err) => {
            let (remote_name, remote_symbol) = err.header_meta();
            TableUpdateCheckResult {
                url: url.to_string(),
                status: "error".to_string(),
                remote_name,
                remote_symbol,
                remote_song_count: None,
                local_song_count,
                delta: 0,
                message: Some(err.message().to_string()),
            }
        }
    }
}

/// Checks remote status of difficulty tables concurrently (max 8 concurrent requests).
pub async fn check_table_updates(
    game_dir: &Path,
    table_dir_rel: &str,
    urls: Vec<String>,
) -> Result<Vec<TableUpdateCheckResult>, String> {
    let table_dir = resolve_table_dir(game_dir, table_dir_rel);
    let (by_filename, by_url) = load_parsed_bmts(&table_dir);
    let client = build_http_client(20)?;

    let sem = Arc::new(Semaphore::new(8));
    let mut handles = Vec::with_capacity(urls.len());
    for url in urls {
        let expected = bmt_filename_for_url(&url).to_lowercase();
        let local = by_filename
            .get(&expected)
            .or_else(|| by_url.get(&normalize_url(&url)))
            .cloned();
        let c = client.clone();
        let permit_sem = sem.clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit_sem.acquire_owned().await;
            check_single_table(&c, &url, local.as_ref()).await
        }));
    }

    let mut results = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(r) = h.await {
            results.push(r);
        }
    }
    Ok(results)
}

/// Updates difficulty tables using our native Rust HTTP + Beatoraja-compatible `.bmt` engine,
/// with optional Java `TableDataAccessor` fallback strictly for legacy non-JSON HTML tables.
pub async fn update_tables(
    app: &AppHandle,
    game_dir: &Path,
    table_dir_rel: &str,
    urls: Vec<String>,
    new_only: bool,
    java_fallback: Option<(String, String)>,
) -> Result<TableUpdateBatchResult, String> {
    if urls.is_empty() {
        return Ok(TableUpdateBatchResult {
            updated: 0,
            skipped: 0,
            failed: 0,
            results: Vec::new(),
        });
    }

    let table_dir = resolve_table_dir(game_dir, table_dir_rel);
    fs::create_dir_all(&table_dir).map_err(|e| format!("Failed to create table dir: {}", e))?;
    let client = build_http_client(30)?;
    let total = urls.len();

    let _ = app.emit(
        "table-progress",
        TableUpdateProgressEvent {
            running: true,
            current: 0,
            total,
            current_url: None,
            message: format!("Updating {} table(s)...", total),
        },
    );

    let sem = Arc::new(Semaphore::new(6));
    let completed = Arc::new(AtomicUsize::new(0));
    let game_dir_arc = Arc::new(game_dir.to_path_buf());
    let table_dir_arc = Arc::new(table_dir.clone());
    let java_fb_arc = Arc::new(java_fallback);
    let mut handles = Vec::with_capacity(total);

    for url in urls {
        let c = client.clone();
        let permit_sem = sem.clone();
        let done_cnt = completed.clone();
        let app_h = app.clone();
        let gd = game_dir_arc.clone();
        let td = table_dir_arc.clone();
        let jfb = java_fb_arc.clone();

        handles.push(tokio::spawn(async move {
            let _permit = permit_sem.acquire_owned().await;
            let trimmed = url.trim().to_string();
            let item = if trimmed.is_empty() {
                TableUpdateItemResult {
                    url: trimmed.clone(),
                    status: "skipped".to_string(),
                    name: None,
                    symbol: None,
                    folder_count: 0,
                    song_count: 0,
                    course_count: 0,
                    message: Some("Empty URL".to_string()),
                }
            } else if new_only {
                let expected = td.join(bmt_filename_for_url(&trimmed));
                if let Some(existing) = parse_bmt_file(&expected) {
                    TableUpdateItemResult {
                        url: trimmed.clone(),
                        status: "skipped".to_string(),
                        name: Some(existing.name),
                        symbol: Some(existing.symbol),
                        folder_count: existing.folder_count,
                        song_count: existing.song_count,
                        course_count: existing.course_count,
                        message: None,
                    }
                } else {
                    update_single_table(&c, &gd, &td, &trimmed, jfb.as_ref().as_ref()).await
                }
            } else {
                update_single_table(&c, &gd, &td, &trimmed, jfb.as_ref().as_ref()).await
            };

            let cur = done_cnt.fetch_add(1, Ordering::SeqCst) + 1;
            let label = item
                .name
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(&item.url);
            let _ = app_h.emit(
                "table-progress",
                TableUpdateProgressEvent {
                    running: true,
                    current: cur,
                    total,
                    current_url: Some(item.url.clone()),
                    message: label.to_string(),
                },
            );
            item
        }));
    }

    let mut results = Vec::with_capacity(total);
    for h in handles {
        if let Ok(item) = h.await {
            results.push(item);
        }
    }

    let updated = results.iter().filter(|r| r.status == "updated").count();
    let skipped = results.iter().filter(|r| r.status == "skipped").count();
    let failed = results.iter().filter(|r| r.status == "error").count();

    let _ = app.emit(
        "table-progress",
        TableUpdateProgressEvent {
            running: false,
            current: total,
            total,
            current_url: None,
            message: format!("Updated {}, failed {}", updated, failed),
        },
    );

    Ok(TableUpdateBatchResult {
        updated,
        skipped,
        failed,
        results,
    })
}

async fn update_single_table(
    client: &reqwest::Client,
    game_dir: &Path,
    table_dir: &Path,
    url: &str,
    java_fallback: Option<&(String, String)>,
) -> TableUpdateItemResult {
    match fetch_and_build_table(client, url).await {
        Ok(built) => match write_bmt_file(table_dir, &built.data) {
            Ok(_) => TableUpdateItemResult {
                url: url.to_string(),
                status: "updated".to_string(),
                name: Some(built.data.name),
                symbol: if built.data.tag.is_empty() {
                    None
                } else {
                    Some(built.data.tag)
                },
                folder_count: built.folder_count,
                song_count: built.song_count,
                course_count: built.course_count,
                message: None,
            },
            Err(e) => TableUpdateItemResult {
                url: url.to_string(),
                status: "error".to_string(),
                name: Some(built.data.name),
                symbol: if built.data.tag.is_empty() {
                    None
                } else {
                    Some(built.data.tag)
                },
                folder_count: 0,
                song_count: 0,
                course_count: 0,
                message: Some(e),
            },
        },
        Err(FetchTableError::NoBmstableMeta(msg)) => {
            // Optional fallback to Beatoraja's legacy HTML table parser if Java runtime is available
            if let Some((java_exe, core_jar)) = java_fallback {
                let je = java_exe.clone();
                let cj = core_jar.clone();
                let gd = game_dir.to_path_buf();
                let td = table_dir.to_path_buf();
                let u = url.to_string();
                if let Ok(Ok(parsed)) = tokio::task::spawn_blocking(move || {
                    try_java_single_table_fallback(&je, &gd, &cj, &td, &u)
                })
                .await
                {
                    return TableUpdateItemResult {
                        url: url.to_string(),
                        status: "updated".to_string(),
                        name: Some(parsed.name),
                        symbol: if parsed.symbol.is_empty() {
                            None
                        } else {
                            Some(parsed.symbol)
                        },
                        folder_count: parsed.folder_count,
                        song_count: parsed.song_count,
                        course_count: parsed.course_count,
                        message: None,
                    };
                }
            }
            TableUpdateItemResult {
                url: url.to_string(),
                status: "error".to_string(),
                name: None,
                symbol: None,
                folder_count: 0,
                song_count: 0,
                course_count: 0,
                message: Some(msg),
            }
        }
        Err(err) => {
            let (name, symbol) = err.header_meta();
            TableUpdateItemResult {
                url: url.to_string(),
                status: "error".to_string(),
                name,
                symbol,
                folder_count: 0,
                song_count: 0,
                course_count: 0,
                message: Some(err.message().to_string()),
            }
        }
    }
}

/// Legacy HTML-table fallback using Beatoraja's `TableDataAccessor` with system proxy enabled and strict output verification.
fn try_java_single_table_fallback(
    java_exe: &str,
    game_dir: &Path,
    core_jar_rel: &str,
    table_dir: &Path,
    url: &str,
) -> Result<ParsedBmt, String> {
    let temp_dir = std::env::temp_dir().join("raja_launcher_probe");
    fs::create_dir_all(&temp_dir).map_err(|e| format!("Failed to create temp dir: {}", e))?;
    let helpers_jar = crate::java_helpers::ensure_helpers_jar()?;
    let url_file = temp_dir.join(format!("table_url_{}.txt", bmt_filename_for_url(url)));
    fs::write(&url_file, url).map_err(|e| format!("Failed to write url list: {}", e))?;

    let target_bmt = table_dir.join(bmt_filename_for_url(url));
    let before_mtime = fs::metadata(&target_bmt).and_then(|m| m.modified()).ok();

    let core_full = game_dir.join(core_jar_rel);
    let cp = format!(
        "{};{}",
        core_full.to_string_lossy(),
        helpers_jar.to_string_lossy()
    );
    let mut cmd = Command::new(java_exe);
    cmd.current_dir(game_dir)
        .arg("-Djava.net.useSystemProxies=true")
        .arg("-cp")
        .arg(&cp)
        .arg("TableUpdaterRunner")
        .arg(table_dir)
        .arg(&url_file)
        .arg("all")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn Java table updater: {}", e))?;

    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for _ in reader.lines().map_while(Result::ok) {}
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("Table updater process error: {}", e))?;
    let _ = fs::remove_file(&url_file);

    if !output.status.success() {
        return Err(format!("Java updater exited with {}", output.status));
    }

    let after_mtime = fs::metadata(&target_bmt).and_then(|m| m.modified()).ok();
    if after_mtime.is_none() || (before_mtime.is_some() && after_mtime == before_mtime) {
        return Err("Java fallback did not write a .bmt file".to_string());
    }

    parse_bmt_file(&target_bmt).ok_or_else(|| "Written .bmt failed to parse".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hashes_table_url_to_beatoraja_bmt_name() {
        assert_eq!(
            bmt_filename_for_url("https://yaritaihoudie.fr/table.html"),
            "04f277de960bb7baf56a0762c36607ef8ef11662acd56cb2973c778eabc3ba12.bmt"
        );
    }

    #[test]
    fn extracts_bmstable_meta_ignoring_comments_and_attr_order() {
        let html = r#"
        <html><head>
        <!-- <meta name="bmstable" content="old_commented.json" /> -->
        <meta content="tsumeawase/header.json" name="bmstable" />
        </head></html>
        "#;
        assert_eq!(
            extract_bmstable_meta(html).as_deref(),
            Some("tsumeawase/header.json")
        );

        let html_unquoted = r#"<meta name=bmstable content=./indifofficial_header.json>"#;
        assert_eq!(
            extract_bmstable_meta(html_unquoted).as_deref(),
            Some("./indifofficial_header.json")
        );
    }

    #[test]
    fn parses_windows_proxy_formats() {
        let simple = parse_windows_proxy_server("127.0.0.1:7897", Some("localhost;<local>")).unwrap();
        assert_eq!(simple.all.as_deref(), Some("http://127.0.0.1:7897"));
        assert!(simple.no_proxy.as_deref().unwrap().contains("127.0.0.1"));

        let per_scheme =
            parse_windows_proxy_server("http=127.0.0.1:8080;https=127.0.0.1:8443", None).unwrap();
        assert_eq!(per_scheme.all, None);
        assert_eq!(per_scheme.http.as_deref(), Some("http://127.0.0.1:8080"));
        assert_eq!(per_scheme.https.as_deref(), Some("http://127.0.0.1:8443"));
    }

    #[test]
    fn diagnoses_google_apps_script_rhino_error_html() {
        let gas_html = r#"<!DOCTYPE html><html><head><title>エラー</title></head><body>実行に失敗しました。Rhino ランタイムは非推奨となり、サポートが終了しました。</body></html>"#;
        let msg = diagnose_non_json_body(gas_html, "expected value at line 1 column 1");
        assert!(msg.contains("Rhino"), "unexpected msg: {}", msg);

        let generic_html = "<!DOCTYPE html><html><head><title>502 Bad Gateway</title></head></html>";
        let msg2 = diagnose_non_json_body(generic_html, "expected value");
        assert!(msg2.contains("HTML") && msg2.contains("502 Bad Gateway"));
    }

    #[test]
    fn builds_bms_sara_1st_with_prefixed_level_fallback() {
        // Real structure of http://minddnim.web.fc2.com/sara/1st/bms_sara_1st.html
        let header = json!({
            "name": "1st",
            "symbol": "1◎",
            "level_order": [-1, 0, 1],
            "data_url": "http://minddnim.web.fc2.com/sara/1st/json/data.json"
        });
        let data = vec![
            json!({"level": "◎1", "title": "Song C", "artist": "Art C", "md5": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}),
            json!({"level": "◎-1", "title": "Song A", "artist": "Art A", "md5": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}),
            json!({"level": "◎0", "title": "Song B", "artist": "Art B", "md5": "cccccccccccccccccccccccccccccccc"}),
        ];
        let built = build_table_data(
            "http://minddnim.web.fc2.com/sara/1st/bms_sara_1st.html",
            &header,
            &[data],
        )
        .expect("bms_sara_1st should build cleanly via common prefix stripping");

        assert_eq!(built.folder_count, 3);
        assert_eq!(built.song_count, 3);
        // Preserves exact level_order ordering (-1, 0, 1) and symbol prefix ("1◎")
        assert_eq!(built.data.folder[0].name, "1◎-1");
        assert_eq!(built.data.folder[1].name, "1◎0");
        assert_eq!(built.data.folder[2].name, "1◎1");
    }

    #[test]
    fn filters_unlisted_levels_and_invalid_hashes_matching_beatoraja() {
        // Matches osu-table (extra level "12.5" not in level_order) and yaritaihoudie (invalid md5 "「ー」")
        let header = json!({
            "name": "Test Table",
            "symbol": "*",
            "level_order": ["1", "2"]
        });
        let data = vec![
            json!({"level": "1", "title": "Valid 1", "artist": "A", "md5": "0123456789abcdef0123456789abcdef"}),
            json!({"level": "1", "title": "Bad MD5", "artist": "B", "md5": "「ー」"}),
            json!({"level": "12.5", "title": "Unlisted Level", "artist": "C", "md5": "fedcba9876543210fedcba9876543210"}),
            json!({"level": "2", "title": "Valid SHA", "artist": "D", "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}),
        ];
        let built = build_table_data("https://example.com/table.html", &header, &[data]).unwrap();
        assert_eq!(built.folder_count, 2);
        assert_eq!(built.song_count, 2);
        assert_eq!(built.data.folder[0].songs[0].title, "Valid 1");
        assert_eq!(built.data.folder[1].songs[0].title, "Valid SHA");
    }

    #[test]
    fn roundtrip_bmt_write_and_inspect_guarantees_up_to_date_fingerprint() {
        let tmp = std::env::temp_dir().join(format!(
            "raja_table_test_{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&tmp).unwrap();

        let url = "https://www.firiex.com/tables/tenrankai.html";
        let header = json!({
            "name": "発狂譜面一覧",
            "symbol": "ε",
            "level_order": ["1", "2"],
            "course": [
                {
                    "name": "Course 1",
                    "constraint": ["grade_mirror", "gauge_lr2", "ln", ""],
                    "md5": ["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"],
                    "trophy": [
                        {"name": "silvermedal", "missrate": 5.0, "scorerate": 70.0}
                    ]
                }
            ]
        });
        let data = vec![
            json!({"level": "1", "title": "Chart 1", "artist": "Artist 1", "md5": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "url": "https://example.com/1", "url_diff": ""}),
            json!({"level": "2", "title": "Chart 2", "artist": "Artist 2", "md5": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}),
        ];

        let built = build_table_data(url, &header, &[data]).unwrap();
        let path = write_bmt_file(&tmp, &built.data).unwrap();
        assert!(path.is_file());

        let parsed = parse_bmt_file(&path).expect("parse_bmt_file must parse written .bmt");
        assert_eq!(parsed.url, url);
        assert_eq!(parsed.name, "発狂譜面一覧");
        assert_eq!(parsed.symbol, "ε");
        assert_eq!(parsed.folder_count, 2);
        assert_eq!(parsed.song_count, 2);
        assert_eq!(parsed.course_count, 1);
        assert_eq!(
            parsed.content_hash, built.content_hash,
            "Written .bmt fingerprint must match built table fingerprint to prevent false update alerts"
        );

        let inspected = inspect_tables(&tmp, ".", &[url.to_string()]);
        assert_eq!(inspected.len(), 1);
        assert!(inspected[0].loaded);
        assert_eq!(inspected[0].song_count, 2);
        assert_eq!(inspected[0].course_count, 1);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parses_nested_courses_and_legacy_grade_with_constraint_dedup() {
        let header_nested = json!({
            "name": "Nested Courses",
            "symbol": "NC",
            "course": [
                [
                    {
                        "name": "Dan 1",
                        "charts": [
                            {"md5": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
                            {"title": "Explicit Title", "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}
                        ],
                        "constraint": ["grade_mirror", "grade_random", "gauge_lr2", "ln", "cn"],
                        "trophy": [
                            {"name": "silver", "missrate": 5.0, "scorerate": 70.0},
                            {"name": "invalid", "missrate": 0.0, "scorerate": 100.0}
                        ]
                    }
                ]
            ]
        });
        let courses = parse_courses(&header_nested);
        assert_eq!(courses.len(), 1);
        assert_eq!(courses[0].hash[0].title, "course 1");
        assert_eq!(courses[0].hash[1].title, "Explicit Title");
        // First constraint per type slot wins (MIRROR beats RANDOM, LN beats CN)
        assert_eq!(courses[0].constraint, vec!["MIRROR", "GAUGE_LR2", "LN"]);
        assert_eq!(courses[0].trophy.len(), 1);

        let header_grade = json!({
            "name": "Legacy Grade",
            "grade": [
                {
                    "name": "1st Dan",
                    "md5": ["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"]
                }
            ]
        });
        let grade_courses = parse_courses(&header_grade);
        assert_eq!(grade_courses.len(), 1);
        assert_eq!(grade_courses[0].constraint, vec!["MIRROR", "GAUGE_LR2"]);
    }

    #[test]
    fn http_308_redirect_and_update_check_parity_end_to_end() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, Ordering as AtomicOrd};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let swapped = Arc::new(AtomicBool::new(false));
        let swapped_srv = swapped.clone();

        // Spawn a lightweight local HTTP server serving:
        //  - /tables/tenrankai.html -> 308 Permanent Redirect -> /tables/tenrankai
        //  - /tables/tenrankai -> HTML with <meta name="bmstable" content="tsumeawase/header.json">
        //  - /tables/tsumeawase/header.json -> header with level_order ["1", "2"]
        //  - /tables/tsumeawase/data.json -> valid songs + 1 unlisted level + 1 invalid md5
        //  - /gas/ -> HTML with <meta name="bmstable" content="header.json">
        //  - /gas/header.json -> header pointing to /gas/exec
        //  - /gas/exec -> HTTP 200 Google Apps Script Rhino deprecation HTML
        let handle = std::thread::spawn(move || {
            listener.set_nonblocking(false).unwrap();
            for stream_res in listener.incoming().take(50) {
                let Ok(mut stream) = stream_res else { break };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                if path == "/__shutdown" {
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK");
                    break;
                }

                let (status, extra_headers, body): (&str, &str, String) = match path {
                    "/tables/tenrankai.html" => (
                        "308 Permanent Redirect",
                        "Location: /tables/tenrankai\r\n",
                        String::new(),
                    ),
                    "/tables/tenrankai" => (
                        "200 OK",
                        "Content-Type: text/html; charset=utf-8\r\n",
                        r#"<html><head><meta name="bmstable" content="tsumeawase/header.json" /></head></html>"#.to_string(),
                    ),
                    "/tables/tsumeawase/header.json" => (
                        "200 OK",
                        "Content-Type: application/json\r\n",
                        r#"{"name":"Tenrankai","symbol":"ε","level_order":["1","2"],"data_url":"data.json"}"#.to_string(),
                    ),
                    "/tables/tsumeawase/data.json" => {
                        let md5_2 = if swapped_srv.load(AtomicOrd::SeqCst) {
                            "99999999999999999999999999999999"
                        } else {
                            "22222222222222222222222222222222"
                        };
                        (
                            "200 OK",
                            "Content-Type: application/json\r\n",
                            format!(
                                r#"[
                                    {{"level":"1","title":"Song 1","artist":"A","md5":"11111111111111111111111111111111"}},
                                    {{"level":"2","title":"Song 2","artist":"B","md5":"{}"}},
                                    {{"level":"12.5","title":"Extra Unlisted","artist":"C","md5":"33333333333333333333333333333333"}},
                                    {{"level":"1","title":"Broken MD5","artist":"D","md5":"「ー」"}}
                                ]"#,
                                md5_2
                            ),
                        )
                    }
                    "/gas/" => (
                        "200 OK",
                        "Content-Type: text/html; charset=utf-8\r\n",
                        r#"<html><head><meta name="bmstable" content="header.json"></head></html>"#.to_string(),
                    ),
                    "/gas/header.json" => (
                        "200 OK",
                        "Content-Type: application/json\r\n",
                        r#"{"name":"200BPMやる用","symbol":"200BPM","data_url":"exec"}"#.to_string(),
                    ),
                    "/gas/exec" => (
                        "200 OK",
                        "Content-Type: text/html; charset=utf-8\r\n",
                        "<!DOCTYPE html><html><head><title>エラー</title></head><body>実行に失敗しました。Rhino ランタイムは非推奨となり、サポートが終了しました。</body></html>".to_string(),
                    ),
                    _ => ("404 Not Found", "", "not found".to_string()),
                };

                let resp = format!(
                    "HTTP/1.1 {}\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status,
                    extra_headers,
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let rt = tokio::runtime::Runtime::new().unwrap();
        let tmp = std::env::temp_dir().join(format!("raja_e2e_table_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let tenrankai_url = format!("http://{}/tables/tenrankai.html", addr);
        let gas_url = format!("http://{}/gas/", addr);

        rt.block_on(async {
            // Bypass system proxy for localhost test client
            let client = reqwest::Client::builder()
                .no_proxy()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap();

            // 1. Check before load: tenrankai should report not_loaded with 2 valid songs (NOT 4 raw!)
            let chk_before = check_single_table(&client, &tenrankai_url, None).await;
            assert_eq!(chk_before.status, "not_loaded");
            assert_eq!(chk_before.remote_name.as_deref(), Some("Tenrankai"));
            assert_eq!(chk_before.remote_symbol.as_deref(), Some("ε"));
            assert_eq!(chk_before.remote_song_count, Some(2));

            // 2. Update tenrankai via 308 redirect -> writes .bmt keyed by ORIGINAL .html URL
            let upd = update_single_table(&client, &tmp, &tmp, &tenrankai_url, None).await;
            assert_eq!(upd.status, "updated");
            assert_eq!(upd.song_count, 2);
            let bmt_path = tmp.join(bmt_filename_for_url(&tenrankai_url));
            let parsed = parse_bmt_file(&bmt_path).expect("bmt must exist under original url hash");
            assert_eq!(parsed.url, tenrankai_url);

            // 3. Re-check immediately after update: MUST be up_to_date (NOT false-positive +2!)
            let chk_after = check_single_table(&client, &tenrankai_url, Some(&parsed)).await;
            assert_eq!(chk_after.status, "up_to_date");
            assert_eq!(chk_after.delta, 0);

            // 4. Swap a song hash in-place (count stays 2): MUST detect update_available!
            swapped.store(true, AtomicOrd::SeqCst);
            let chk_swapped = check_single_table(&client, &tenrankai_url, Some(&parsed)).await;
            assert_eq!(chk_swapped.status, "update_available");
            assert_eq!(chk_swapped.delta, 0);

            // 5. GAS Rhino-dead table: MUST return error while preserving remote_name & remote_symbol!
            let chk_gas = check_single_table(&client, &gas_url, None).await;
            assert_eq!(chk_gas.status, "error");
            assert_eq!(chk_gas.remote_name.as_deref(), Some("200BPMやる用"));
            assert_eq!(chk_gas.remote_symbol.as_deref(), Some("200BPM"));
            assert!(
                chk_gas.message.as_deref().unwrap_or("").contains("Rhino"),
                "expected Rhino message, got: {:?}",
                chk_gas.message
            );

            let upd_gas = update_single_table(&client, &tmp, &tmp, &gas_url, None).await;
            assert_eq!(upd_gas.status, "error");
            assert_eq!(upd_gas.name.as_deref(), Some("200BPMやる用"));
            assert_eq!(upd_gas.symbol.as_deref(), Some("200BPM"));
            assert!(upd_gas.message.as_deref().unwrap_or("").contains("Rhino"));

            let _ = client.get(format!("http://{}/__shutdown", addr)).send().await;
        });

        let _ = handle.join();
        let _ = fs::remove_dir_all(&tmp);
    }

    /// Live network verification against the 6 reported URLs + 3 previously false-positive/stale tables.
    /// Run manually with: `cargo test --manifest-path src-tauri\Cargo.toml live_verify_reported_tables -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_verify_reported_tables() {
        let out_dir = std::env::var("RAJA_LIVE_BMT_OUT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                std::env::temp_dir().join(format!("raja_live_bmt_{}", uuid::Uuid::new_v4()))
            });
        fs::create_dir_all(&out_dir).unwrap();

        let working_urls = [
            "http://minddnim.web.fc2.com/sara/1st/bms_sara_1st.html",
            "https://www.firiex.com/tables/tenrankai.html",
            "http://roma11.site44.com/nanidohyo/indifofficial.html",
            "https://egret9.github.io/Scramble/",
            "https://air-afother.github.io/osu-table/",
            "https://yaritaihoudie.fr/table.html",
            "https://lets-go-time-hell.github.io/code-stream-table/",
        ];
        let dead_gas_urls = [
            "https://potechang.github.io/bpm200/",
            "http://su565fx.web.fc2.com/Gachimijoy/gachimijoy.html",
        ];

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let client = build_http_client(30).unwrap();
            for url in working_urls {
                let res = update_single_table(&client, &out_dir, &out_dir, url, None).await;
                println!(
                    "UPDATE {} => status={}, name={:?}, symbol={:?}, folders={}, songs={}, courses={}, msg={:?}",
                    url, res.status, res.name, res.symbol, res.folder_count, res.song_count, res.course_count, res.message
                );
                assert_eq!(res.status, "updated", "failed updating {}: {:?}", url, res.message);
                assert!(res.song_count > 0, "expected songs > 0 for {}", url);

                let bmt_path = out_dir.join(bmt_filename_for_url(url));
                let parsed = parse_bmt_file(&bmt_path).expect("written .bmt must parse");
                assert_eq!(parsed.url, url);

                let recheck = check_single_table(&client, url, Some(&parsed)).await;
                println!(
                    "RECHECK {} => status={}, delta={}, local={}, remote={:?}",
                    url, recheck.status, recheck.delta, recheck.local_song_count, recheck.remote_song_count
                );
                assert_eq!(
                    recheck.status, "up_to_date",
                    "table {} must be up_to_date immediately after update! got {:?}",
                    url, recheck
                );
                assert_eq!(recheck.delta, 0);
            }

            for url in dead_gas_urls {
                let chk = check_single_table(&client, url, None).await;
                println!(
                    "DEAD_CHECK {} => status={}, name={:?}, symbol={:?}, msg={:?}",
                    url, chk.status, chk.remote_name, chk.remote_symbol, chk.message
                );
                assert_eq!(chk.status, "error");
                assert!(chk.remote_name.is_some());
                assert!(chk.remote_symbol.is_some());
                assert!(chk.message.as_deref().unwrap_or("").contains("Rhino"));

                let upd = update_single_table(&client, &out_dir, &out_dir, url, None).await;
                assert_eq!(upd.status, "error");
                assert!(upd.name.is_some());
                assert!(upd.symbol.is_some());
                assert!(upd.message.as_deref().unwrap_or("").contains("Rhino"));
            }
        });
    }
}
