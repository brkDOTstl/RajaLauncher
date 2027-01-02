use crate::models::{GameInstance, LauncherData};
use crate::storage;
use base64::Engine;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Read, Write};
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use uuid::Uuid;
use zip::ZipArchive;

pub type SharedCancelToken = Arc<AtomicBool>;

pub const ENHANCED_REPO: &str = "brkDOTstl/beatoraja";
pub const LAUNCHER_REPO: &str = "brkDOTstl/RajaLauncher";
pub const ENHANCED_CHANNEL: &str = "enhanced";
pub const LAUNCHER_CHANNEL: &str = "stable";
pub const INSTANCE_CHANNEL_AUTO: &str = "auto";
pub const INSTANCE_CHANNEL_ENHANCED: &str = "enhanced";
pub const INSTANCE_CHANNEL_ENHANCED_DEV: &str = "enhanced_dev";
pub const INSTANCE_CHANNEL_UNMANAGED: &str = "unmanaged";
pub const PLATFORM_WIN_X64: &str = "windows-x64";
pub const ENHANCED_TAG_PREFIX: &str = "enhanced-v";
pub const LAUNCHER_TAG_PREFIX: &str = "v";
pub const ENHANCED_MANIFEST_ASSET: &str = "enhanced-manifest.json";
pub const LAUNCHER_MANIFEST_ASSET: &str = "launcher-manifest.json";
pub const LAUNCHER_EXE_ASSET: &str = "RajaLauncher.exe";
pub const SELF_UPDATE_CLEANUP_ARG_PREFIX: &str = "--self-update-cleanup=";
pub const ENHANCED_CORE_JAR_REL: &str = "lib/beatoraja-e-0.9.0.jar";

pub const STATE_FILE: &str = ".raja-enhanced-state.json";
pub const RUNTIME_STATE_FILE: &str = ".raja-runtime-state.json";
pub const OFFICIAL_ENHANCED_RUNTIME_JAVA_MAJOR: u16 = 25;
pub const TX_FILE: &str = ".raja-enhanced-tx.json";
pub const ROLLBACK_FILE: &str = ".raja-enhanced-rollback.json";
pub const ROLLBACK_DIR: &str = ".raja-enhanced-rollback";
pub const STAGING_DIR: &str = ".raja-enhanced-staging";
pub const BACKUP_DIR: &str = ".raja-enhanced-backup";
const INTERNAL_META_PREFIX: &str = ".raja-enhanced-";

const MAX_MANIFEST_BYTES: usize = 16 * 1024 * 1024;
const MAX_COMPONENT_DECOMPRESSED_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_LAUNCHER_EXE_BYTES: u64 = 256 * 1024 * 1024;

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// Hardcoded client-enforced protected paths that remote manifests or stale local state
/// can never overwrite or delete via `managedFiles`.
pub const CLIENT_PROTECTED_PATHS: &[&str] = &[
    "config_sys.json",
    "config_sys.json.bak",
    "config.json",
    "launcher_data.json",
    "player",
    "songdata.db",
    "songinfo.db",
    "skin",
    "mod",
    "bgm",
    "sound",
    "table",
    "folder",
    "ir",
    "runtime/everything",
    ".raja-enhanced-state.json",
    ".raja-enhanced-tx.json",
    ".raja-runtime-state.json",
];

/// Hardcoded client-enforced paths that must always be preserved across runtime/core updates.
pub const CLIENT_PRESERVE_PATHS: &[&str] = &[
    "runtime/everything",
    "runtime/LICENSE",
    "runtime/readme.txt",
];

/// Hardcoded prefixes where `seedFiles` are permitted (created only when absent).
pub const ALLOWED_SEED_PREFIXES: &[&str] = &[
    "skin/default/",
    "defaultsound/",
    "bgm/",
    "folder/",
    "font/",
    "manual/",
];

pub const ALLOWED_SEED_EXACT: &[&str] = &["LICENSE", "README.md", "random/default.json"];

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

// === Frozen v1 Manifest & Local State Schemas ===

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFileEntry {
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnhancedComponentManifest {
    pub version: String,
    pub asset: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub file_list_sha256: Option<String>,
    #[serde(default)]
    pub core_jar_path: Option<String>,
    #[serde(default)]
    pub java_major: Option<u16>,
    pub managed_files: Vec<ManifestFileEntry>,
    #[serde(default)]
    pub seed_files: Vec<ManifestFileEntry>,
    #[serde(default)]
    pub preserve_paths: Vec<String>,
    #[serde(default)]
    pub ensure_dirs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnhancedComponents {
    pub core: EnhancedComponentManifest,
    pub deps: EnhancedComponentManifest,
    pub runtime: EnhancedComponentManifest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnhancedManifest {
    pub schema_version: u32,
    pub channel: String,
    pub repo: String,
    pub platform: String,
    pub tag: String,
    pub build_id: u64,
    pub game_version: String,
    pub commit_sha: String,
    pub published_at: String,
    pub min_launcher_version: String,
    pub components: EnhancedComponents,
    #[serde(default)]
    pub protected_paths: Vec<String>,
    #[serde(default)]
    pub ensure_dirs: Vec<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

impl EnhancedManifest {
    pub fn resolved_core_jar_path(&self) -> String {
        if let Some(raw) = &self.components.core.core_jar_path {
            if let Ok(clean) = validate_rel_path(raw) {
                if clean.starts_with("lib/beatoraja")
                    && clean.ends_with(".jar")
                    && !clean["lib/".len()..].contains('/')
                {
                    if let Some(matched) = self
                        .components
                        .core
                        .managed_files
                        .iter()
                        .find(|e| e.path.eq_ignore_ascii_case(&clean))
                    {
                        return matched.path.clone();
                    }
                }
            }
        }
        ENHANCED_CORE_JAR_REL.to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherManifest {
    pub schema_version: u32,
    pub repo: String,
    pub channel: String,
    pub platform: String,
    pub tag: String,
    pub version: String,
    pub commit_sha: String,
    pub published_at: String,
    pub asset: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledComponentState {
    pub version: String,
    pub sha256: String,
    pub managed_files: Vec<ManifestFileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledEnhancedComponents {
    pub core: InstalledComponentState,
    pub deps: InstalledComponentState,
    pub runtime: InstalledComponentState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledEnhancedState {
    pub schema_version: u32,
    pub build_id: u64,
    pub game_version: String,
    pub tag: String,
    pub commit_sha: String,
    pub installed_at: String,
    pub components: InstalledEnhancedComponents,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledStandaloneRuntimeState {
    pub schema_version: u32,
    pub tag: String,
    pub build_id: u64,
    pub version: String,
    pub sha256: String,
    pub installed_at: String,
    #[serde(default)]
    pub managed_files: Vec<ManifestFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundledRuntimeStatusResult {
    pub bundled_exists: bool,
    pub bundled_home_dir: String,
    pub install_target_dir: String,
    pub update_available: bool,
    pub installed_runtime_version: Option<String>,
    pub latest_tag: String,
    pub latest_build_id: u64,
    pub latest_runtime_version: String,
    pub runtime_asset_name: String,
    pub runtime_size_bytes: u64,
    pub runtime_asset_url: String,
    pub manifest: EnhancedManifest,
    pub expected_java_major: u16,
    pub target_core_play_java_major: Option<u16>,
    pub target_core_config_java_major: Option<u16>,
    pub target_core_requires_javafx_web: bool,
    pub target_core_compatibility_warning: Option<String>,
    #[serde(default)]
    pub downgrade_blocked: bool,
    #[serde(default)]
    pub installed_build_id: Option<u64>,
    #[serde(default)]
    pub release_feed: ReleaseFeedInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StandaloneRuntimeInstallResult {
    pub runtime_dir: String,
    pub tag: String,
    pub runtime_version: String,
    pub files_written: usize,
    pub installed_runtime: crate::models::JavaRuntimeInfo,
    pub compatible_with_play: bool,
    pub play_incompatibility_reason: Option<String>,
    pub compatible_with_config: bool,
    pub config_incompatibility_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackBackedUpFile {
    pub rel_path: String,
    pub backup_rel_path: String,
    #[serde(default)]
    pub backup_sha256: String,
    #[serde(default)]
    pub backup_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTransactionJournal {
    pub schema_version: u32,
    pub tx_id: String,
    pub started_at: String,
    pub phase: String,
    pub staging_dir: String,
    pub backup_dir: String,
    pub previous_state: Option<InstalledEnhancedState>,
    pub backed_up_files: Vec<RollbackBackedUpFile>,
    pub created_managed_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackSnapshot {
    pub schema_version: u32,
    pub tx_id: String,
    pub committed_at: String,
    pub target_build_id: u64,
    pub target_tag: String,
    pub previous_state: Option<InstalledEnhancedState>,
    pub restored_files: Vec<RollbackBackedUpFile>,
    pub added_files: Vec<String>,
}

// === Tauri Command & Event DTOs ===

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdaterProgressEvent {
    pub scope: String,
    pub stage: String,
    pub message: String,
    pub current_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnhancedAssetUrls {
    pub core: String,
    pub deps: String,
    pub runtime: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnhancedUpdateCheckResult {
    pub update_available: bool,
    pub launcher_too_old: bool,
    pub downgrade_blocked: bool,
    pub current_launcher_version: String,
    pub installed_state: Option<InstalledEnhancedState>,
    pub manifest: EnhancedManifest,
    pub asset_urls: EnhancedAssetUrls,
    pub release_notes: Option<String>,
    pub release_html_url: String,
    #[serde(default)]
    pub release_feed: ReleaseFeedInfo,
}

/// Describes where the remote release metadata behind a check result came from, so the UI
/// can explain stale/fallback data instead of surfacing raw GitHub API errors.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseFeedInfo {
    /// `network` | `cache` | `notModified` | `staleCache` | `manifestFallback`
    #[serde(default)]
    pub source: String,
    /// Unix seconds when the release list used for this result was last confirmed by GitHub.
    #[serde(default)]
    pub fetched_at: Option<i64>,
    /// True when the GitHub API was rate limited and stale/fallback data was served instead.
    #[serde(default)]
    pub rate_limited: bool,
    /// Unix seconds when the GitHub API rate limit is expected to reset.
    #[serde(default)]
    pub rate_limit_resume_at: Option<i64>,
    /// True when prereleases were requested but only the latest stable manifest could be read.
    #[serde(default)]
    pub prerelease_not_checked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallConflict {
    pub path: String,
    pub local_sha256: Option<String>,
    pub expected_sha256: Option<String>,
    pub target_sha256: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnhancedUpdatePlan {
    pub mode: String,
    pub target_build_id: u64,
    pub target_tag: String,
    pub installed_build_id: Option<u64>,
    pub installed_tag: Option<String>,
    pub launcher_too_old: bool,
    pub downgrade_blocked: bool,
    pub current_launcher_version: String,
    pub min_launcher_version: String,
    pub components_to_download: Vec<String>,
    pub total_download_bytes: u64,
    pub conflicts: Vec<InstallConflict>,
    pub files_to_replace: Vec<String>,
    pub files_to_create: Vec<String>,
    pub files_to_delete: Vec<String>,
    pub seed_files_to_create: Vec<String>,
    pub seed_files_preserved: Vec<String>,
    pub preserved_legacy_cores: Vec<String>,
    pub ensure_dirs: Vec<String>,
    pub pending_recovery: bool,
    #[serde(default)]
    pub looks_like_beta_or_custom_dir: bool,
    #[serde(default)]
    pub beta_dir_requires_explicit_channel: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnhancedApplyResult {
    pub mode: String,
    pub applied_build_id: u64,
    pub applied_tag: String,
    pub installed_state: InstalledEnhancedState,
    pub instance: GameInstance,
    pub launcher_data: LauncherData,
    pub components_downloaded: Vec<String>,
    pub files_written: usize,
    pub files_deleted: usize,
    pub seed_files_created: usize,
    pub seed_files_preserved: usize,
    pub rollback_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackResult {
    pub restored_files: usize,
    pub removed_files: usize,
    pub restored_build_id: Option<u64>,
    pub restored_tag: Option<String>,
    pub removed_state: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherUpdateCheckResult {
    pub update_available: bool,
    pub current_version: String,
    pub manifest: LauncherManifest,
    pub asset_url: String,
    pub release_html_url: String,
    #[serde(default)]
    pub release_feed: ReleaseFeedInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherSelfUpdateResult {
    pub version: String,
    pub tag: String,
    pub staged_new_path: String,
    pub backup_path: String,
    pub relaunch_spawned: bool,
}

// === GitHub API Structures & Endpoint Configuration ===

#[derive(Debug, Clone, Deserialize)]
struct GitHubReleaseAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GitHubReleaseAsset>,
}

#[derive(Debug, Clone)]
pub struct EndpointConfig {
    pub api_base_url: String,
    #[cfg(test)]
    pub allow_insecure_http_for_tests: bool,
}

impl EndpointConfig {
    pub fn official() -> Self {
        Self {
            api_base_url: "https://api.github.com".to_string(),
            #[cfg(test)]
            allow_insecure_http_for_tests: false,
        }
    }

    fn allows_test_http(&self) -> bool {
        #[cfg(test)]
        {
            self.allow_insecure_http_for_tests
        }
        #[cfg(not(test))]
        {
            false
        }
    }

    /// Base URL for non-API GitHub web endpoints (e.g. `releases/latest/download/<asset>`),
    /// which are not subject to the REST API rate limit. The official API host maps to
    /// `https://github.com`; any other (test/mock) API base serves both from the same origin.
    fn web_base_url(&self) -> String {
        let api = self.api_base_url.trim_end_matches('/');
        if api.eq_ignore_ascii_case("https://api.github.com") {
            "https://github.com".to_string()
        } else {
            api.to_string()
        }
    }
}

pub fn get_launcher_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

// === Path, Hash, Semver, and Security Invariant Validation ===

pub fn is_valid_lowercase_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn is_valid_commit_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn validate_rel_path(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("Relative path cannot be empty".to_string());
    }
    if raw.starts_with('/') || raw.ends_with('/') {
        return Err(format!("Path cannot start or end with '/': {}", raw));
    }
    if raw.contains('\\') {
        return Err(format!("Path cannot contain backslash '\\': {}", raw));
    }
    if raw.contains(':') {
        return Err(format!("Path cannot contain ':' (drive/ADS): {}", raw));
    }
    if raw.chars().any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*')) {
        return Err(format!("Path contains illegal characters: {}", raw));
    }

    let mut normalized_segments = Vec::new();
    for seg in raw.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("Path contains invalid segment '{}': {}", seg, raw));
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            return Err(format!(
                "Path segment cannot end with space or dot: {}",
                raw
            ));
        }
        let stem = seg.split('.').next().unwrap_or(seg).to_ascii_uppercase();
        if WINDOWS_RESERVED_NAMES.contains(&stem.as_str()) {
            return Err(format!("Path uses Windows reserved device name '{}': {}", seg, raw));
        }
        normalized_segments.push(seg);
    }

    Ok(normalized_segments.join("/"))
}

fn path_matches_prefix_ci(rel_path: &str, prefix_or_exact: &str) -> bool {
    let rel_lower = rel_path.to_ascii_lowercase();
    let target_lower = prefix_or_exact.trim_end_matches('/').to_ascii_lowercase();
    rel_lower == target_lower || rel_lower.starts_with(&format!("{}/", target_lower))
}

fn path_is_internal_updater_meta(rel_path: &str) -> bool {
    rel_path
        .split('/')
        .next()
        .map(|first| first.to_ascii_lowercase().starts_with(INTERNAL_META_PREFIX))
        .unwrap_or(false)
}

pub fn is_client_protected_or_preserved_path(rel_path: &str) -> bool {
    if path_is_internal_updater_meta(rel_path) {
        return true;
    }
    CLIENT_PROTECTED_PATHS
        .iter()
        .chain(CLIENT_PRESERVE_PATHS.iter())
        .any(|p| path_matches_prefix_ci(rel_path, p))
}

pub fn is_allowed_seed_path(rel_path: &str) -> bool {
    if path_is_internal_updater_meta(rel_path) {
        return false;
    }
    let rel_lower = rel_path.to_ascii_lowercase();
    if ALLOWED_SEED_EXACT
        .iter()
        .any(|exact| rel_lower == exact.to_ascii_lowercase())
    {
        return true;
    }
    ALLOWED_SEED_PREFIXES
        .iter()
        .any(|prefix| rel_lower.starts_with(&prefix.to_ascii_lowercase()))
}

fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

/// Ensures neither `root` nor any existing ancestor/target along `rel_path` inside `root`
/// is a symlink or Windows reparse point/junction.
pub fn ensure_no_symlink_or_reparse(root: &Path, rel_path: &str) -> Result<(), String> {
    if let Ok(root_meta) = fs::symlink_metadata(root) {
        if is_symlink_or_reparse(&root_meta) {
            return Err(format!(
                "Game directory itself is a symlink or reparse point: {}",
                root.display()
            ));
        }
    }
    let segments: Vec<&str> = rel_path.split('/').collect();
    let mut cur = root.to_path_buf();
    for (idx, seg) in segments.iter().enumerate() {
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) {
                    return Err(format!(
                        "Refusing symlink/reparse point at '{}'",
                        cur.display()
                    ));
                }
                let is_last = idx + 1 == segments.len();
                if !is_last && !meta.is_dir() {
                    return Err(format!(
                        "Expected directory at ancestor '{}', found file",
                        cur.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => {
                return Err(format!(
                    "Failed to inspect path '{}': {}",
                    cur.display(),
                    e
                ))
            }
        }
    }
    Ok(())
}

fn ensure_dir_safe_for_create(root: &Path, rel_dir: &str) -> Result<PathBuf, String> {
    let clean = validate_rel_path(rel_dir)?;
    if path_is_internal_updater_meta(&clean) {
        return Err(format!("Reserved updater metadata path: {}", clean));
    }
    ensure_no_symlink_or_reparse(root, &clean)?;
    let full = root.join(clean.replace('/', "\\"));
    if let Ok(meta) = fs::symlink_metadata(&full) {
        if !meta.is_dir() {
            return Err(format!(
                "Cannot create directory '{}': existing non-directory present",
                clean
            ));
        }
    } else {
        fs::create_dir_all(&full)
            .map_err(|e| format!("Failed to create directory '{}': {}", full.display(), e))?;
    }
    Ok(full)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedSemver {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<String>,
}

fn parse_semver(raw: &str) -> Result<ParsedSemver, String> {
    let trimmed = raw
        .trim()
        .strip_prefix(ENHANCED_TAG_PREFIX)
        .or_else(|| raw.trim().strip_prefix('v'))
        .unwrap_or_else(|| raw.trim());
    let no_build = trimmed.split('+').next().unwrap_or(trimmed);
    let (core, prerelease) = match no_build.split_once('-') {
        Some((c, pre)) if !pre.is_empty() => (c, Some(pre.to_string())),
        Some((c, _)) => (c, None),
        None => (no_build, None),
    };
    let mut parts = core.split('.');
    let major = parts
        .next()
        .and_then(|p| p.parse::<u64>().ok())
        .ok_or_else(|| format!("Invalid semver major: {}", raw))?;
    let minor = parts
        .next()
        .and_then(|p| p.parse::<u64>().ok())
        .ok_or_else(|| format!("Invalid semver minor: {}", raw))?;
    let patch = parts
        .next()
        .and_then(|p| p.parse::<u64>().ok())
        .ok_or_else(|| format!("Invalid semver patch: {}", raw))?;
    if parts.next().is_some() {
        return Err(format!("Invalid semver extra segments: {}", raw));
    }
    Ok(ParsedSemver {
        major,
        minor,
        patch,
        prerelease,
    })
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let mut ia = a.split('.');
    let mut ib = b.split('.');
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(pa), Some(pb)) => {
                let ord = match (pa.parse::<u64>(), pb.parse::<u64>()) {
                    (Ok(na), Ok(nb)) => na.cmp(&nb),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => pa.cmp(pb),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

pub fn compare_semver(a: &str, b: &str) -> Result<Ordering, String> {
    let pa = parse_semver(a)?;
    let pb = parse_semver(b)?;
    let ord = (pa.major, pa.minor, pa.patch).cmp(&(pb.major, pb.minor, pb.patch));
    if ord != Ordering::Equal {
        return Ok(ord);
    }
    Ok(match (&pa.prerelease, &pb.prerelease) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(sa), Some(sb)) => compare_prerelease(sa, sb),
    })
}

pub fn compute_component_file_list_sha256(comp: &EnhancedComponentManifest) -> String {
    let mut items: Vec<(u8, &ManifestFileEntry)> =
        Vec::with_capacity(comp.managed_files.len() + comp.seed_files.len());
    for entry in &comp.managed_files {
        items.push((b'M', entry));
    }
    for entry in &comp.seed_files {
        items.push((b'S', entry));
    }
    items.sort_by(|(tag_a, a), (tag_b, b)| {
        a.path
            .as_bytes()
            .cmp(b.path.as_bytes())
            .then_with(|| tag_a.cmp(tag_b))
    });

    let mut payload = String::new();
    for (tag, entry) in items {
        let tag_ch = tag as char;
        payload.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            tag_ch, entry.path, entry.size, entry.sha256
        ));
    }

    let mut hasher = Sha256::new();
    hasher.update(payload.as_bytes());
    hasher.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

fn is_valid_core_managed_path(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    lower == "beatoraja-portable.bat"
        || lower == "beatoraja-e-portable.bat"
        || lower == "portable.flag"
        || (lower.starts_with("lib/beatoraja")
            && lower.ends_with(".jar")
            && !lower["lib/".len()..].contains('/'))
}

fn is_valid_deps_managed_path(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    let is_third_party_lib_jar = lower.starts_with("lib/")
        && lower.ends_with(".jar")
        && !lower["lib/".len()..].contains('/')
        && !lower.starts_with("lib/beatoraja")
        && !lower.starts_with("lib/lr2oraja");
    let is_native = lower.starts_with("natives/") && lower.len() > "natives/".len();
    is_third_party_lib_jar
        || is_native
        || lower == "bin/beatoraja"
        || lower == "bin/beatoraja.bat"
        || lower == "bin/beatoraja-e"
        || lower == "bin/beatoraja-e.bat"
}

/// Paths previously used by Enhanced e1 that collide with stock beatoraja/lr2oraja
/// distributions. Once retired from Enhanced manifests, these paths may ONLY be deleted
/// if their on-disk SHA-256 still exactly matches the previously installed Enhanced manifest;
/// they must NEVER be overwritten or deleted when modified/replaced (even if the user enables
/// `allow_modified_overwrite`).
fn is_retired_stock_colliding_path(rel: &str) -> bool {
    let lower = rel.replace('\\', "/").to_ascii_lowercase();
    if lower == "beatoraja-portable.bat"
        || lower == "bin/beatoraja"
        || lower == "bin/beatoraja.bat"
    {
        return true;
    }
    if let Some(rest) = lower.strip_prefix("lib/") {
        if !rest.contains('/') && rest.ends_with(".jar") {
            if (rest.starts_with("beatoraja") && !rest.starts_with("beatoraja-e"))
                || rest.starts_with("lr2oraja")
            {
                return true;
            }
        }
    }
    false
}

fn jar_contains_beatoraja_entrypoint(path: &Path) -> bool {
    File::open(path)
        .ok()
        .and_then(|f| ZipArchive::new(f).ok())
        .map(|mut arc| {
            arc.by_name("bms/player/beatoraja/MainLoader.class").is_ok()
                || arc.by_name("bms/player/beatoraja/DesktopLauncher.class").is_ok()
        })
        .unwrap_or(false)
}

fn resolve_installed_core_jar_path(state: &InstalledEnhancedState) -> Option<String> {
    let matches: Vec<&ManifestFileEntry> = state
        .components
        .core
        .managed_files
        .iter()
        .filter(|e| {
            let lower = e.path.to_ascii_lowercase();
            lower.starts_with("lib/beatoraja")
                && lower.ends_with(".jar")
                && !lower["lib/".len()..].contains('/')
        })
        .collect();
    if matches.len() == 1 {
        Some(matches[0].path.clone())
    } else {
        matches
            .into_iter()
            .find(|e| e.path.to_ascii_lowercase().starts_with("lib/beatoraja-e"))
            .map(|e| e.path.clone())
    }
}

fn manifest_expected_java_major(manifest: &EnhancedManifest) -> u16 {
    manifest
        .components
        .runtime
        .java_major
        .filter(|&m| m >= 8)
        .unwrap_or(OFFICIAL_ENHANCED_RUNTIME_JAVA_MAJOR)
}

fn is_valid_runtime_managed_path(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    lower.starts_with("runtime/") && lower.len() > "runtime/".len()
}

fn validate_component_manifest(
    comp_name: &str,
    comp: &EnhancedComponentManifest,
    seen_paths: &mut HashSet<String>,
) -> Result<(), String> {
    if comp.version.trim().is_empty() {
        return Err(format!("Component '{}' version is empty", comp_name));
    }
    if comp_name != "core" && comp.core_jar_path.is_some() {
        return Err(format!(
            "Component '{}' cannot declare coreJarPath",
            comp_name
        ));
    }
    if comp.asset.trim().is_empty() || comp.asset.contains('/') || comp.asset.contains('\\') {
        return Err(format!(
            "Component '{}' has invalid asset name '{}'",
            comp_name, comp.asset
        ));
    }
    if !is_valid_lowercase_sha256(&comp.sha256) {
        return Err(format!(
            "Component '{}' sha256 must be 64 lowercase hex chars",
            comp_name
        ));
    }
    if let Some(fl) = &comp.file_list_sha256 {
        if !is_valid_lowercase_sha256(fl) {
            return Err(format!(
                "Component '{}' fileListSha256 must be 64 lowercase hex chars",
                comp_name
            ));
        }
    }

    if (comp_name == "core" || comp_name == "runtime") && !comp.seed_files.is_empty() {
        return Err(format!(
            "Component '{}' must not declare seedFiles",
            comp_name
        ));
    }

    for entry in &comp.managed_files {
        let rel = validate_rel_path(&entry.path)?;
        if !is_valid_lowercase_sha256(&entry.sha256) {
            return Err(format!(
                "Invalid sha256 for managed file '{}' in '{}'",
                rel, comp_name
            ));
        }
        if is_client_protected_or_preserved_path(&rel) {
            return Err(format!(
                "Manifest security violation: managed file '{}' intersects protected/preserved path",
                rel
            ));
        }
        let owner_ok = match comp_name {
            "core" => is_valid_core_managed_path(&rel),
            "deps" => is_valid_deps_managed_path(&rel),
            "runtime" => is_valid_runtime_managed_path(&rel),
            _ => false,
        };
        if !owner_ok {
            return Err(format!(
                "Manifest ownership violation: managed file '{}' is not allowed in component '{}'",
                rel, comp_name
            ));
        }
        let key = rel.to_ascii_lowercase();
        if !seen_paths.insert(key) {
            return Err(format!(
                "Duplicate or case-colliding path across manifest components: '{}'",
                rel
            ));
        }
    }

    for seed in &comp.seed_files {
        let rel = validate_rel_path(&seed.path)?;
        if !is_valid_lowercase_sha256(&seed.sha256) {
            return Err(format!(
                "Invalid sha256 for seed file '{}' in '{}'",
                rel, comp_name
            ));
        }
        if !is_allowed_seed_path(&rel) {
            return Err(format!(
                "Manifest security violation: seed file '{}' is outside allowed seed prefixes",
                rel
            ));
        }
        if CLIENT_PRESERVE_PATHS
            .iter()
            .any(|p| path_matches_prefix_ci(&rel, p))
        {
            return Err(format!(
                "Manifest security violation: seed file '{}' intersects preserve path",
                rel
            ));
        }
        let key = rel.to_ascii_lowercase();
        if !seen_paths.insert(key) {
            return Err(format!(
                "Duplicate or case-colliding path across manifest components: '{}'",
                rel
            ));
        }
    }

    if comp_name == "core" {
        if let Some(raw_core_jar) = &comp.core_jar_path {
            let clean_jar = validate_rel_path(raw_core_jar)?;
            if !clean_jar.starts_with("lib/beatoraja")
                || !clean_jar.ends_with(".jar")
                || clean_jar["lib/".len()..].contains('/')
            {
                return Err(format!(
                    "Invalid coreJarPath '{}': must start with 'lib/beatoraja' and end with '.jar'",
                    clean_jar
                ));
            }
            if !comp
                .managed_files
                .iter()
                .any(|e| e.path.eq_ignore_ascii_case(&clean_jar))
            {
                return Err(format!(
                    "coreJarPath '{}' does not exist in core.managedFiles",
                    clean_jar
                ));
            }
        }
    }

    let computed_sha256 = compute_component_file_list_sha256(comp);
    if let Some(fl) = &comp.file_list_sha256 {
        if fl != &computed_sha256 {
            return Err(format!(
                "Component '{}' fileListSha256 mismatch: expected {}, computed {}",
                comp_name, fl, computed_sha256
            ));
        }
    }
    if comp.version != computed_sha256[..12] {
        return Err(format!(
            "Component '{}' version '{}' does not match canonical fileListSha256 prefix '{}'",
            comp_name,
            comp.version,
            &computed_sha256[..12]
        ));
    }

    for dir in &comp.ensure_dirs {
        let clean = validate_rel_path(dir)?;
        if path_is_internal_updater_meta(&clean) {
            return Err(format!("Invalid ensureDirs entry '{}'", clean));
        }
    }
    for p in &comp.preserve_paths {
        let _ = validate_rel_path(p)?;
    }

    Ok(())
}

pub fn validate_enhanced_manifest(m: &EnhancedManifest) -> Result<(), String> {
    if m.schema_version != 1 {
        return Err(format!(
            "Unsupported EnhancedManifest schemaVersion: {}",
            m.schema_version
        ));
    }
    if m.channel != ENHANCED_CHANNEL {
        return Err(format!("Unexpected EnhancedManifest channel: {}", m.channel));
    }
    if m.repo != ENHANCED_REPO {
        return Err(format!("Unexpected EnhancedManifest repo: {}", m.repo));
    }
    if m.platform != PLATFORM_WIN_X64 {
        return Err(format!("Unexpected EnhancedManifest platform: {}", m.platform));
    }
    if !m.tag.starts_with(ENHANCED_TAG_PREFIX) {
        return Err(format!("Invalid EnhancedManifest tag: {}", m.tag));
    }
    if !is_valid_commit_sha(&m.commit_sha) {
        return Err(format!("Invalid commitSha: {}", m.commit_sha));
    }
    parse_semver(&m.min_launcher_version)?;

    for dir in &m.ensure_dirs {
        let clean = validate_rel_path(dir)?;
        if path_is_internal_updater_meta(&clean) {
            return Err(format!("Invalid ensureDirs entry '{}'", clean));
        }
    }
    for p in &m.protected_paths {
        let _ = validate_rel_path(p)?;
    }

    let mut seen_paths = HashSet::new();
    validate_component_manifest("core", &m.components.core, &mut seen_paths)?;
    validate_component_manifest("deps", &m.components.deps, &mut seen_paths)?;
    validate_component_manifest("runtime", &m.components.runtime, &mut seen_paths)?;

    let min_ver = parse_semver(&m.min_launcher_version)?;
    let requires_coexistence_names = (min_ver.major, min_ver.minor, min_ver.patch) >= (0, 3, 7)
        || m.components
            .core
            .core_jar_path
            .as_deref()
            .map(|p| p.replace('\\', "/").to_ascii_lowercase().starts_with("lib/beatoraja-e"))
            .unwrap_or(false);
    if requires_coexistence_names {
        for entry in m
            .components
            .core
            .managed_files
            .iter()
            .chain(m.components.deps.managed_files.iter())
        {
            if is_retired_stock_colliding_path(&entry.path) {
                return Err(format!(
                    "Manifest coexistence violation: '{}' collides with stock beatoraja/lr2oraja paths and cannot be managed by beatoraja-e",
                    entry.path
                ));
            }
        }
    }

    Ok(())
}

pub fn validate_launcher_manifest(m: &LauncherManifest) -> Result<(), String> {
    if m.schema_version != 1 {
        return Err(format!(
            "Unsupported LauncherManifest schemaVersion: {}",
            m.schema_version
        ));
    }
    if m.repo != LAUNCHER_REPO {
        return Err(format!("Unexpected LauncherManifest repo: {}", m.repo));
    }
    if m.channel != LAUNCHER_CHANNEL {
        return Err(format!("Unexpected LauncherManifest channel: {}", m.channel));
    }
    if m.platform != PLATFORM_WIN_X64 {
        return Err(format!("Unexpected LauncherManifest platform: {}", m.platform));
    }
    if !m.tag.starts_with(LAUNCHER_TAG_PREFIX) {
        return Err(format!("Invalid LauncherManifest tag: {}", m.tag));
    }
    if !is_valid_commit_sha(&m.commit_sha) {
        return Err(format!("Invalid commitSha: {}", m.commit_sha));
    }
    if m.asset != LAUNCHER_EXE_ASSET {
        return Err(format!("Unexpected LauncherManifest asset: {}", m.asset));
    }
    if m.size == 0 || m.size > MAX_LAUNCHER_EXE_BYTES {
        return Err(format!("Invalid LauncherManifest asset size: {}", m.size));
    }
    if !is_valid_lowercase_sha256(&m.sha256) {
        return Err("Invalid LauncherManifest sha256".to_string());
    }
    parse_semver(&m.version)?;
    Ok(())
}

// === HTTPS Allowlist & Mirror Validation ===

fn is_official_github_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "api.github.com"
            | "github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
    ) {
        return true;
    }
    if let Some(prefix) = lower.strip_suffix(".githubusercontent.com") {
        return !prefix.is_empty()
            && !prefix.starts_with('.')
            && !prefix.ends_with('.')
            && prefix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    }
    false
}

pub fn validate_official_url(raw_url: &str, allow_test_http: bool) -> Result<reqwest::Url, String> {
    let parsed = reqwest::Url::parse(raw_url)
        .map_err(|e| format!("Invalid URL '{}': {}", raw_url, e))?;
    if allow_test_http {
        if parsed.scheme() == "http" {
            if let Some(host) = parsed.host_str() {
                if host == "127.0.0.1" || host == "localhost" {
                    return Ok(parsed);
                }
            }
        }
    }
    if parsed.scheme() != "https" {
        return Err(format!(
            "Blocked non-HTTPS URL '{}': only https is allowed",
            raw_url
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| format!("URL missing host: {}", raw_url))?;
    if !is_official_github_host(host) {
        return Err(format!(
            "Blocked host '{}' in URL '{}': outside official GitHub allowlist",
            host, raw_url
        ));
    }
    Ok(parsed)
}

pub fn validate_mirror_base_url(raw: &str, allow_test_http: bool) -> Result<reqwest::Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Mirror URL cannot be empty".to_string());
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|e| format!("Invalid mirror URL '{}': {}", trimmed, e))?;
    if allow_test_http && parsed.scheme() == "http" {
        if matches!(parsed.host_str(), Some("127.0.0.1") | Some("localhost")) {
            return Ok(parsed);
        }
    }
    if parsed.scheme() != "https" {
        return Err("Mirror base URL must use https://".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("Mirror base URL missing host".to_string());
    }
    Ok(parsed)
}

fn rewrite_asset_url_with_mirror(
    official_asset_url: &str,
    mirror_base_url: Option<&str>,
    allow_test_http: bool,
) -> Result<(String, Option<String>), String> {
    let official = validate_official_url(official_asset_url, allow_test_http)?;
    let Some(mirror_raw) = mirror_base_url.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok((official.to_string(), None));
    };
    let mirror = validate_mirror_base_url(mirror_raw, allow_test_http)?;
    let mirror_host = mirror
        .host_str()
        .map(|h| h.to_ascii_lowercase())
        .ok_or_else(|| "Mirror base URL missing host".to_string())?;

    let rewritten = if mirror_raw.contains("{url}") {
        mirror_raw.replace("{url}", official.as_str())
    } else {
        let base = mirror_raw.trim_end_matches('/');
        let path_and_query = match official.query() {
            Some(q) => format!("{}?{}", official.path(), q),
            None => official.path().to_string(),
        };
        format!("{}{}", base, path_and_query)
    };
    let _ = reqwest::Url::parse(&rewritten)
        .map_err(|e| format!("Rewritten mirror URL invalid '{}': {}", rewritten, e))?;
    Ok((rewritten, Some(mirror_host)))
}

fn build_http_client(
    timeout_secs: u64,
    extra_allowed_host: Option<String>,
    allow_test_http: bool,
) -> Result<reqwest::Client, String> {
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("Too many HTTP redirects");
        }
        let url = attempt.url();
        let scheme = url.scheme();
        let host = url.host_str().unwrap_or("");
        let is_test_local = allow_test_http
            && scheme == "http"
            && (host == "127.0.0.1" || host == "localhost");
        let allowed_scheme = scheme == "https" || is_test_local;
        let allowed_host = is_official_github_host(host)
            || extra_allowed_host
                .as_deref()
                .map(|m| m.eq_ignore_ascii_case(host))
                .unwrap_or(false)
            || is_test_local;

        if !allowed_scheme || !allowed_host {
            let msg = format!("Blocked redirect to disallowed URL: {}", url);
            return attempt.error(msg);
        }
        attempt.follow()
    });

    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(15))
        .redirect(policy)
        .user_agent(format!("RajaLauncher/{}", get_launcher_version()));

    if allow_test_http {
        builder = builder.no_proxy();
    }

    builder
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {}", e))
}

async fn fetch_json_official<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    allow_test_http: bool,
) -> Result<T, String> {
    let parsed = validate_official_url(url, allow_test_http)?;
    let resp = client
        .get(parsed)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|e| format!("HTTP request failed for {}: {}", url, e))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {} from {}", status, url));
    }

    let mut resp = resp;
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed reading response from {}: {}", url, e))?
    {
        if buf.len() + chunk.len() > MAX_MANIFEST_BYTES {
            return Err(format!("Response from {} exceeded max manifest size", url));
        }
        buf.extend_from_slice(&chunk);
    }

    serde_json::from_slice::<T>(&buf)
        .map_err(|e| format!("Failed parsing JSON from {}: {}", url, e))
}

// === GitHub Release Feed Cache, Conditional Requests & Rate-Limit Handling ===
//
// Anonymous GitHub REST API access is limited to 60 requests/hour per IP. The game, runtime
// and launcher tabs (plus the background startup checks) all need the releases list, so the
// list is fetched at most once per repo per TTL window: concurrent callers share one
// in-flight request (per-repo async lock), the result is cached in memory (and on disk in
// production so restarts do not refetch), revalidation uses `If-None-Match`, and when the
// API is rate limited a stale cache or the non-API `releases/latest/download/<manifest>`
// URL is used instead. Only remote release metadata is cached; per-instance local state and
// compatibility are recomputed by every caller.

/// How long a fetched (or 304-confirmed) releases list is reused without contacting GitHub.
const RELEASE_FEED_TTL_SECS: i64 = 10 * 60;
/// Back-off used when a rate-limit response carries no usable reset hint.
const RATE_LIMIT_MIN_BACKOFF_SECS: i64 = 60;
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;
const RELEASE_FEED_CACHE_SCHEMA: u32 = 1;

/// Machine-readable prefix of rate-limit errors returned to the frontend. It is followed by
/// a compact JSON payload (`{"repo":"..","resumeAt":<unix secs>}`) and an English message.
pub const GITHUB_RATE_LIMIT_ERROR_PREFIX: &str = "RAJA_GITHUB_RATE_LIMIT:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GitHubRateLimit {
    /// Unix seconds when API requests are expected to succeed again.
    pub resume_at: i64,
}

fn header_value(headers: &reqwest::header::HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Classifies a GitHub API error response as a rate limit. Only 403/429 responses whose
/// headers (`X-RateLimit-Remaining: 0`, `Retry-After`) or body explicitly signal a rate
/// limit qualify (429 is "Too Many Requests" by definition). Ordinary 403 denials return
/// `None` and keep surfacing as plain HTTP errors.
pub fn classify_github_rate_limit(
    status: u16,
    headers: &reqwest::header::HeaderMap,
    body: &str,
    now_unix: i64,
) -> Option<GitHubRateLimit> {
    if status != 403 && status != 429 {
        return None;
    }
    let remaining_zero = header_value(headers, "x-ratelimit-remaining")
        .map(|v| v == "0")
        .unwrap_or(false);
    let retry_after_raw = header_value(headers, "retry-after");
    let retry_after_secs = retry_after_raw
        .as_deref()
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|v| *v >= 0);
    let body_says_rate_limit = body.to_ascii_lowercase().contains("rate limit");
    if !(remaining_zero || retry_after_raw.is_some() || body_says_rate_limit || status == 429) {
        return None;
    }
    let reset = header_value(headers, "x-ratelimit-reset")
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|v| *v > 0);
    let resume_at = match (retry_after_secs, remaining_zero, reset) {
        (Some(secs), _, _) => now_unix + secs,
        (None, true, Some(reset_at)) => reset_at,
        _ => now_unix + RATE_LIMIT_MIN_BACKOFF_SECS,
    };
    Some(GitHubRateLimit {
        resume_at: resume_at.max(now_unix),
    })
}

pub fn format_github_rate_limit_error(
    repo: &str,
    limit: &GitHubRateLimit,
    fallback_error: Option<&str>,
) -> String {
    let payload = serde_json::json!({ "repo": repo, "resumeAt": limit.resume_at });
    let resume = chrono::DateTime::<Utc>::from_timestamp(limit.resume_at, 0)
        .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_else(|| limit.resume_at.to_string());
    let mut msg = format!(
        "{}{} GitHub API rate limit exceeded for {}; resets at {}",
        GITHUB_RATE_LIMIT_ERROR_PREFIX, payload, repo, resume
    );
    if let Some(e) = fallback_error.filter(|e| !e.trim().is_empty()) {
        msg.push_str(&format!(" (manifest fallback failed: {})", e));
    }
    msg
}

fn sha256_hex_of(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedReleaseList {
    schema_version: u32,
    url: String,
    #[serde(default)]
    etag: Option<String>,
    fetched_at_ms: i64,
    body: String,
}

struct ResolvedReleaseEntry {
    /// SHA-256 of the release-list body the value was derived from (empty for fallbacks).
    list_digest: String,
    created_at_ms: i64,
    value: Arc<dyn std::any::Any + Send + Sync>,
}

#[derive(Default)]
struct ReleaseFeedSlot {
    list: Option<CachedReleaseList>,
    disk_checked: bool,
    rate_limit: Option<GitHubRateLimit>,
    resolved: HashMap<String, ResolvedReleaseEntry>,
}

type ReleaseFeedSlotHandle = Arc<tokio::sync::Mutex<ReleaseFeedSlot>>;

/// One slot per `api_base|owner/repo`, so the launcher and game repos never share data.
fn release_feed_slot(key: &str) -> ReleaseFeedSlotHandle {
    static SLOTS: std::sync::OnceLock<std::sync::Mutex<HashMap<String, ReleaseFeedSlotHandle>>> =
        std::sync::OnceLock::new();
    let map = SLOTS.get_or_init(Default::default);
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard.entry(key.to_string()).or_default().clone()
}

/// On-disk cache location (launcher data dir) for the official endpoints only.
fn release_feed_cache_file(repo: &str) -> Option<PathBuf> {
    #[cfg(test)]
    {
        let _ = repo;
        None
    }
    #[cfg(not(test))]
    {
        let data_file = storage::data_file_path();
        let safe: String = repo
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' })
            .collect();
        Some(
            data_file
                .parent()?
                .join("cache")
                .join(format!("github-releases-{}.json", safe)),
        )
    }
}

fn load_release_list_cache_file(path: &Path, expected_url: &str) -> Option<CachedReleaseList> {
    let raw = fs::read(path).ok()?;
    if raw.len() > MAX_MANIFEST_BYTES * 2 {
        return None;
    }
    let entry: CachedReleaseList = serde_json::from_slice(&raw).ok()?;
    if entry.schema_version != RELEASE_FEED_CACHE_SCHEMA || entry.url != expected_url {
        return None;
    }
    serde_json::from_str::<Vec<GitHubRelease>>(&entry.body).ok()?;
    Some(entry)
}

fn save_release_list_cache_file(path: &Path, entry: &CachedReleaseList) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create cache dir {}: {}", parent.display(), e))?;
    }
    write_json_atomic(path, entry)
}

enum ReleaseListFetch {
    Modified { etag: Option<String>, body: String },
    NotModified,
}

enum ReleaseListFetchError {
    RateLimited(GitHubRateLimit),
    Other(String),
}

async fn read_body_capped(
    resp: &mut reqwest::Response,
    cap: usize,
    truncate: bool,
    url: &str,
) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed reading response from {}: {}", url, e))?
    {
        if buf.len() + chunk.len() > cap {
            if truncate {
                let room = cap - buf.len();
                buf.extend_from_slice(&chunk[..room]);
                break;
            }
            return Err(format!("Response from {} exceeded max manifest size", url));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

async fn fetch_release_list_conditional(
    client: &reqwest::Client,
    url: &str,
    etag: Option<&str>,
    allow_test_http: bool,
) -> Result<ReleaseListFetch, ReleaseListFetchError> {
    let parsed = validate_official_url(url, allow_test_http).map_err(ReleaseListFetchError::Other)?;
    let mut req = client
        .get(parsed)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    if let Some(tag) = etag {
        req = req.header("If-None-Match", tag);
    }
    let mut resp = req
        .send()
        .await
        .map_err(|e| ReleaseListFetchError::Other(format!("HTTP request failed for {}: {}", url, e)))?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_MODIFIED && etag.is_some() {
        return Ok(ReleaseListFetch::NotModified);
    }
    let headers = resp.headers().clone();
    if !status.is_success() {
        let body = read_body_capped(&mut resp, MAX_ERROR_BODY_BYTES, true, url)
            .await
            .unwrap_or_default();
        let body = String::from_utf8_lossy(&body);
        if let Some(limit) =
            classify_github_rate_limit(status.as_u16(), &headers, &body, Utc::now().timestamp())
        {
            return Err(ReleaseListFetchError::RateLimited(limit));
        }
        return Err(ReleaseListFetchError::Other(format!("HTTP {} from {}", status, url)));
    }
    let bytes = read_body_capped(&mut resp, MAX_MANIFEST_BYTES, false, url)
        .await
        .map_err(ReleaseListFetchError::Other)?;
    let body = String::from_utf8(bytes).map_err(|e| {
        ReleaseListFetchError::Other(format!("Response from {} is not UTF-8: {}", url, e))
    })?;
    serde_json::from_str::<Vec<GitHubRelease>>(&body).map_err(|e| {
        ReleaseListFetchError::Other(format!("Failed parsing JSON from {}: {}", url, e))
    })?;
    Ok(ReleaseListFetch::Modified {
        etag: header_value(&headers, "etag"),
        body,
    })
}

struct ReleaseFeedRequest<'a> {
    endpoints: &'a EndpointConfig,
    repo: &'a str,
    /// Distinguishes derived values computed from the same list (e.g. prerelease on/off).
    resolve_key: String,
    include_prerelease: bool,
    /// Explicit user retry: bypass the TTL (still conditional, still deduped).
    force_refresh: bool,
}

/// Returns the remote release selected by `resolve` from the (cached) releases list of
/// `req.repo`, or, if the API is rate limited and nothing is cached, the value produced by
/// `fallback` (non-API latest stable manifest). All callers for the same repo are
/// serialized on one async lock, so concurrent tabs share a single network round-trip.
async fn resolve_release_feed<T, R, RFut, F, FFut>(
    client: &reqwest::Client,
    req: ReleaseFeedRequest<'_>,
    resolve: R,
    fallback: F,
) -> Result<(T, ReleaseFeedInfo), String>
where
    T: Clone + Send + Sync + 'static,
    R: FnOnce(Vec<GitHubRelease>) -> RFut,
    RFut: std::future::Future<Output = Result<T, String>>,
    F: FnOnce() -> FFut,
    FFut: std::future::Future<Output = Result<T, String>>,
{
    let allow_test_http = req.endpoints.allows_test_http();
    let api_base = req.endpoints.api_base_url.trim_end_matches('/');
    let url = format!("{}/repos/{}/releases?per_page=20", api_base, req.repo);
    let slot_handle = release_feed_slot(&format!("{}|{}", api_base, req.repo));
    let call_started_ms = Utc::now().timestamp_millis();
    let mut slot = slot_handle.lock().await;

    let disk_path = if allow_test_http {
        None
    } else {
        release_feed_cache_file(req.repo)
    };
    if !slot.disk_checked {
        slot.disk_checked = true;
        if slot.list.is_none() {
            if let Some(p) = &disk_path {
                slot.list = load_release_list_cache_file(p, &url);
            }
        }
    }

    let now_ms = Utc::now().timestamp_millis();
    let now = now_ms / 1000;
    let ttl_ms = RELEASE_FEED_TTL_SECS * 1000;
    let list_fresh = slot
        .list
        .as_ref()
        .map(|l| {
            if req.force_refresh {
                // Only reuse a list that some other caller fetched while we were waiting.
                l.fetched_at_ms >= call_started_ms
            } else {
                (0..ttl_ms).contains(&(now_ms - l.fetched_at_ms))
            }
        })
        .unwrap_or(false);

    let mut info = ReleaseFeedInfo::default();
    let mut rate_limited: Option<GitHubRateLimit> = None;

    if list_fresh {
        info.source = "cache".to_string();
    } else if let Some(limit) = slot.rate_limit.filter(|l| l.resume_at > now) {
        // Still inside a known rate-limit window: don't spend another request.
        rate_limited = Some(limit);
    } else {
        let etag = slot.list.as_ref().and_then(|l| l.etag.clone());
        match fetch_release_list_conditional(client, &url, etag.as_deref(), allow_test_http).await {
            Ok(ReleaseListFetch::Modified { etag, body }) => {
                slot.rate_limit = None;
                slot.list = Some(CachedReleaseList {
                    schema_version: RELEASE_FEED_CACHE_SCHEMA,
                    url: url.clone(),
                    etag,
                    fetched_at_ms: Utc::now().timestamp_millis(),
                    body,
                });
                info.source = "network".to_string();
            }
            Ok(ReleaseListFetch::NotModified) => {
                slot.rate_limit = None;
                if let Some(l) = slot.list.as_mut() {
                    l.fetched_at_ms = Utc::now().timestamp_millis();
                }
                info.source = "notModified".to_string();
            }
            Err(ReleaseListFetchError::RateLimited(limit)) => {
                slot.rate_limit = Some(limit);
                rate_limited = Some(limit);
            }
            Err(ReleaseListFetchError::Other(e)) => return Err(e),
        }
        if !info.source.is_empty() {
            if let (Some(p), Some(l)) = (&disk_path, slot.list.as_ref()) {
                let _ = save_release_list_cache_file(p, l);
            }
        }
    }

    if let Some(limit) = rate_limited {
        info.rate_limited = true;
        info.rate_limit_resume_at = Some(limit.resume_at);
        if slot.list.is_some() {
            info.source = "staleCache".to_string();
        } else {
            info.source = "manifestFallback".to_string();
            info.prerelease_not_checked = req.include_prerelease;
            let fallback_key = format!("fallback|{}", req.resolve_key);
            if !req.force_refresh {
                if let Some(entry) = slot.resolved.get(&fallback_key) {
                    if (0..ttl_ms).contains(&(now_ms - entry.created_at_ms)) {
                        if let Some(v) = entry.value.downcast_ref::<T>() {
                            info.fetched_at = Some(entry.created_at_ms / 1000);
                            return Ok((v.clone(), info));
                        }
                    }
                }
            }
            return match fallback().await {
                Ok(value) => {
                    info.fetched_at = Some(now);
                    slot.resolved.insert(
                        fallback_key,
                        ResolvedReleaseEntry {
                            list_digest: String::new(),
                            created_at_ms: now_ms,
                            value: Arc::new(value.clone()),
                        },
                    );
                    Ok((value, info))
                }
                Err(e) => Err(format_github_rate_limit_error(req.repo, &limit, Some(&e))),
            };
        }
    }

    let list = slot
        .list
        .clone()
        .ok_or_else(|| format!("Release list cache for {} is unexpectedly empty", req.repo))?;
    info.fetched_at = Some(list.fetched_at_ms / 1000);
    let digest = sha256_hex_of(list.body.as_bytes());
    if let Some(entry) = slot.resolved.get(&req.resolve_key) {
        if entry.list_digest == digest {
            if let Some(v) = entry.value.downcast_ref::<T>() {
                return Ok((v.clone(), info));
            }
        }
    }
    let releases: Vec<GitHubRelease> = serde_json::from_str(&list.body)
        .map_err(|e| format!("Failed parsing JSON from {}: {}", url, e))?;
    let value = resolve(releases).await?;
    slot.resolved.insert(
        req.resolve_key.clone(),
        ResolvedReleaseEntry {
            list_digest: digest,
            created_at_ms: now_ms,
            value: Arc::new(value.clone()),
        },
    );
    Ok((value, info))
}

/// Rejects asset/tag strings that could escape the `releases/download/<tag>/<asset>` path.
fn is_safe_release_path_segment(s: &str) -> bool {
    !s.trim().is_empty()
        && s != "."
        && s != ".."
        && !s
            .chars()
            .any(|c| matches!(c, '/' | '\\' | '?' | '#' | '%') || c.is_whitespace() || c.is_control())
}

fn release_download_url(
    endpoints: &EndpointConfig,
    repo: &str,
    tag: &str,
    asset: &str,
    allow_test_http: bool,
) -> Result<String, String> {
    if !is_safe_release_path_segment(tag) || !is_safe_release_path_segment(asset) {
        return Err(format!("Unsafe release tag/asset '{}' / '{}'", tag, asset));
    }
    let url = format!(
        "{}/{}/releases/download/{}/{}",
        endpoints.web_base_url(),
        repo,
        tag,
        asset
    );
    validate_official_url(&url, allow_test_http)?;
    Ok(url)
}

fn latest_release_manifest_url(endpoints: &EndpointConfig, repo: &str, manifest_asset: &str) -> String {
    format!(
        "{}/{}/releases/latest/download/{}",
        endpoints.web_base_url(),
        repo,
        manifest_asset
    )
}

// === Local File Hashing, Atomic Writes, and Lock Probes ===

pub fn sha256_file_hex(path: &Path) -> Result<(String, u64), String> {
    let mut file = File::open(path)
        .map_err(|e| format!("Failed to open {} for hashing: {}", path.display(), e))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Failed reading {}: {}", path.display(), e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    let hex: String = hasher.finalize().iter().map(|b| format!("{:02x}", b)).collect();
    Ok((hex, total))
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create parent dir {}: {}", parent.display(), e))?;
    }
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| format!("Failed to serialize {}: {}", path.display(), e))?;
    let tmp = path.with_extension(format!("tmp.{}", Uuid::new_v4()));
    fs::write(&tmp, json)
        .map_err(|e| format!("Failed to write temp file {}: {}", tmp.display(), e))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed to commit {}: {}", path.display(), e)
    })
}

fn probe_file_writable_unlocked(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("Failed inspecting {}: {}", path.display(), e)),
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) {
                return Err(format!("Refusing symlink/reparse point: {}", path.display()));
            }
            if meta.is_dir() {
                return Err(format!(
                    "Expected file at '{}', found directory",
                    path.display()
                ));
            }
        }
    }

    let mut opts = OpenOptions::new();
    opts.write(true);
    #[cfg(windows)]
    opts.share_mode(0);

    opts.open(path)
        .map(|_| ())
        .map_err(|e| format!("File '{}' is locked or unwritable: {}", path.display(), e))
}

fn emit_progress<F>(cb: &F, scope: &str, stage: &str, message: impl Into<String>, current: u64, total: u64)
where
    F: Fn(&UpdaterProgressEvent),
{
    let percent = if total > 0 {
        ((current as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    cb(&UpdaterProgressEvent {
        scope: scope.to_string(),
        stage: stage.to_string(),
        message: message.into(),
        current_bytes: current,
        total_bytes: total,
        percent,
    });
}

fn app_progress_emitter(app: Option<&AppHandle>) -> impl Fn(&UpdaterProgressEvent) + '_ {
    move |evt: &UpdaterProgressEvent| {
        if let Some(handle) = app {
            let _ = handle.emit("updater-progress", evt.clone());
        }
    }
}

// === State, Transaction Recovery, and Rollback ===

pub fn read_installed_enhanced_state(
    game_dir: &Path,
) -> Result<Option<InstalledEnhancedState>, String> {
    let state_path = game_dir.join(STATE_FILE);
    match fs::symlink_metadata(&state_path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(format!(
                "Failed to inspect {}: {}",
                state_path.display(),
                e
            ))
        }
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.is_file() {
                return Err(format!(
                    "Invalid state file at {}",
                    state_path.display()
                ));
            }
        }
    }
    let raw = fs::read_to_string(&state_path)
        .map_err(|e| format!("Failed reading {}: {}", state_path.display(), e))?;
    let state: InstalledEnhancedState = serde_json::from_str(&raw)
        .map_err(|e| format!("Corrupt {}: {}", state_path.display(), e))?;
    if state.schema_version != 1 {
        return Err(format!(
            "Unsupported installed state schemaVersion {}",
            state.schema_version
        ));
    }
    Ok(Some(state))
}

pub fn get_enhanced_install_state(
    game_dir: &Path,
) -> Result<Option<InstalledEnhancedState>, String> {
    read_installed_enhanced_state(game_dir)
}

pub fn read_standalone_runtime_state(
    target_root: &Path,
) -> Result<Option<InstalledStandaloneRuntimeState>, String> {
    let state_path = target_root.join(RUNTIME_STATE_FILE);
    match fs::symlink_metadata(&state_path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(format!(
                "Failed to inspect {}: {}",
                state_path.display(),
                e
            ))
        }
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.is_file() {
                return Err(format!(
                    "Invalid runtime state file at {}",
                    state_path.display()
                ));
            }
        }
    }
    let raw = fs::read_to_string(&state_path)
        .map_err(|e| format!("Failed reading {}: {}", state_path.display(), e))?;
    let state: InstalledStandaloneRuntimeState = serde_json::from_str(&raw)
        .map_err(|e| format!("Corrupt {}: {}", state_path.display(), e))?;
    if state.schema_version != 1 {
        return Err(format!(
            "Unsupported standalone runtime state schemaVersion {}",
            state.schema_version
        ));
    }
    Ok(Some(state))
}

fn restore_file_from_backup(backup_file: &Path, dest: &Path) -> Result<(), String> {
    if !backup_file.is_file() {
        return Err(format!(
            "Missing backup file for restore: {}",
            backup_file.display()
        ));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating parent {}: {}", parent.display(), e))?;
    }
    let tmp = dest.with_extension(format!("restore_tmp.{}", Uuid::new_v4()));
    fs::copy(backup_file, &tmp).map_err(|e| {
        format!(
            "Failed copying backup {} -> {}: {}",
            backup_file.display(),
            tmp.display(),
            e
        )
    })?;
    fs::rename(&tmp, dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!(
            "Failed restoring backup {} -> {}: {}",
            backup_file.display(),
            dest.display(),
            e
        )
    })
}

fn safe_remove_managed_file(game_dir: &Path, rel_path: &str) -> Result<bool, String> {
    let clean = validate_rel_path(rel_path)?;
    if is_client_protected_or_preserved_path(&clean) || is_allowed_seed_path(&clean) {
        return Ok(false);
    }
    ensure_no_symlink_or_reparse(game_dir, &clean)?;
    let full = game_dir.join(clean.replace('/', "\\"));
    match fs::symlink_metadata(&full) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("Failed inspecting {}: {}", full.display(), e)),
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.is_file() {
                return Err(format!("Refusing to delete non-file {}", full.display()));
            }
            fs::remove_file(&full)
                .map_err(|e| format!("Failed deleting {}: {}", full.display(), e))?;
            Ok(true)
        }
    }
}

pub fn is_valid_tx_id(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Recovers any incomplete `.raja-enhanced-tx.json` left by an interrupted install/update.
/// Returns `Ok(true)` if a pending transaction was found and recovered.
pub fn recover_pending_transaction(game_dir: &Path) -> Result<bool, String> {
    let tx_path = game_dir.join(TX_FILE);
    match fs::symlink_metadata(&tx_path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("Failed checking {}: {}", tx_path.display(), e)),
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.is_file() {
                return Err(format!("Invalid transaction journal {}", tx_path.display()));
            }
        }
    }

    let raw = fs::read_to_string(&tx_path)
        .map_err(|e| format!("Failed reading {}: {}", tx_path.display(), e))?;
    let tx: UpdateTransactionJournal = serde_json::from_str(&raw)
        .map_err(|e| format!("Corrupt transaction journal {}: {}", tx_path.display(), e))?;

    if tx.schema_version != 1 {
        return Err(format!(
            "Unsupported transaction journal schemaVersion: {}",
            tx.schema_version
        ));
    }
    if !is_valid_tx_id(&tx.tx_id) {
        return Err(format!("Invalid transaction tx_id: '{}'", tx.tx_id));
    }
    let expected_staging = format!("{}/{}", STAGING_DIR, tx.tx_id);
    let expected_backup = format!("{}/{}", BACKUP_DIR, tx.tx_id);
    if tx.staging_dir != expected_staging {
        return Err(format!(
            "Tampered transaction staging_dir '{}' (expected '{}')",
            tx.staging_dir, expected_staging
        ));
    }
    if tx.backup_dir != expected_backup {
        return Err(format!(
            "Tampered transaction backup_dir '{}' (expected '{}')",
            tx.backup_dir, expected_backup
        ));
    }

    let staging_rel = validate_rel_path(&tx.staging_dir)?;
    let backup_rel = validate_rel_path(&tx.backup_dir)?;
    ensure_no_symlink_or_reparse(game_dir, &staging_rel)?;
    ensure_no_symlink_or_reparse(game_dir, &backup_rel)?;
    let staging_path = game_dir.join(staging_rel.replace('/', "\\"));
    let backup_path = game_dir.join(backup_rel.replace('/', "\\"));

    match tx.phase.as_str() {
        "applying" => {
            for created in &tx.created_managed_files {
                let _ = safe_remove_managed_file(game_dir, created)?;
            }
            for backed in &tx.backed_up_files {
                let clean_rel = validate_rel_path(&backed.rel_path)?;
                if is_client_protected_or_preserved_path(&clean_rel)
                    || is_allowed_seed_path(&clean_rel)
                {
                    continue;
                }
                ensure_no_symlink_or_reparse(game_dir, &clean_rel)?;
                let b_rel = validate_rel_path(&backed.backup_rel_path)?;
                let src = backup_path.join(b_rel.replace('/', "\\"));
                let dst = game_dir.join(clean_rel.replace('/', "\\"));
                restore_file_from_backup(&src, &dst)?;
            }

            let state_path = game_dir.join(STATE_FILE);
            match &tx.previous_state {
                Some(prev) => write_json_atomic(&state_path, prev)?,
                None => {
                    if state_path.exists() {
                        let _ = fs::remove_file(&state_path);
                    }
                }
            }
        }
        "committed" | "staging" => {
            // "committed": new files and state are already persisted; only clean up leftover dirs & tx.
            // "staging": no target files or state were mutated yet; only clean up leftover dirs & tx.
        }
        other => {
            return Err(format!(
                "Unsupported transaction journal phase '{}' in {}",
                other,
                tx_path.display()
            ));
        }
    }

    if staging_path.exists() {
        let _ = fs::remove_dir_all(&staging_path);
    }
    if backup_path.exists() {
        let _ = fs::remove_dir_all(&backup_path);
    }
    let _ = fs::remove_file(&tx_path);
    cleanup_empty_updater_dirs(game_dir);
    Ok(true)
}

fn cleanup_empty_updater_dirs(game_dir: &Path) {
    for dir_name in [STAGING_DIR, BACKUP_DIR] {
        let p = game_dir.join(dir_name);
        if p.is_dir() {
            if let Ok(mut entries) = fs::read_dir(&p) {
                if entries.next().is_none() {
                    let _ = fs::remove_dir(&p);
                }
            }
        }
    }
}

fn copy_and_hash_backup_file(
    src: &Path,
    backup_files_dir: &Path,
    rel_path: &str,
) -> Result<RollbackBackedUpFile, String> {
    let backup_dest = backup_files_dir.join(rel_path.replace('/', "\\"));
    if let Some(parent) = backup_dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating backup parent: {}", e))?;
    }
    fs::copy(src, &backup_dest)
        .map_err(|e| format!("Failed backing up {}: {}", rel_path, e))?;
    let (backup_sha256, backup_size) = sha256_file_hex(&backup_dest)
        .map_err(|e| format!("Failed hashing backup {}: {}", rel_path, e))?;
    Ok(RollbackBackedUpFile {
        rel_path: rel_path.to_string(),
        backup_rel_path: format!("files/{}", rel_path),
        backup_sha256,
        backup_size,
    })
}

fn verify_rollback_target_disk_file(
    dst: &Path,
    clean_rel: &str,
    current_managed_map: &HashMap<String, &ManifestFileEntry>,
    context_label: &str,
) -> Result<(), String> {
    match fs::symlink_metadata(dst) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Failed inspecting {}: {}", dst.display(), e)),
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.is_file() {
                return Err(format!(
                    "Refusing rollback on non-file or symlink path {}",
                    dst.display()
                ));
            }
            probe_file_writable_unlocked(dst)?;
            let (disk_sha, disk_size) = sha256_file_hex(dst)?;
            let expected = current_managed_map
                .get(&clean_rel.to_ascii_lowercase())
                .ok_or_else(|| {
                    format!(
                        "Refusing rollback: '{}' {} on disk is not tracked in current installed manifest",
                        clean_rel, context_label
                    )
                })?;
            if disk_sha != expected.sha256 || disk_size != expected.size {
                return Err(format!(
                    "Refusing rollback: '{}' was modified locally after install (expected {} / {} bytes, found {} / {} bytes)",
                    clean_rel, expected.sha256, expected.size, disk_sha, disk_size
                ));
            }
            Ok(())
        }
    }
}

pub fn rollback_last_enhanced_update(game_dir: &Path) -> Result<RollbackResult, String> {
    if !game_dir.is_dir() {
        return Err(format!(
            "Game directory does not exist: {}",
            game_dir.display()
        ));
    }
    recover_pending_transaction(game_dir)?;

    let rb_json_path = game_dir.join(ROLLBACK_FILE);
    match fs::symlink_metadata(&rb_json_path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err("No committed update rollback snapshot available".to_string());
        }
        Err(e) => {
            return Err(format!(
                "Failed inspecting {}: {}",
                rb_json_path.display(),
                e
            ));
        }
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.is_file() {
                return Err(format!(
                    "Invalid rollback snapshot {}",
                    rb_json_path.display()
                ));
            }
        }
    }
    ensure_no_symlink_or_reparse(game_dir, ROLLBACK_FILE)?;

    let rb_dir = game_dir.join(ROLLBACK_DIR);
    match fs::symlink_metadata(&rb_dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!(
                "Missing rollback backup directory {}",
                rb_dir.display()
            ));
        }
        Err(e) => {
            return Err(format!("Failed inspecting {}: {}", rb_dir.display(), e));
        }
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.is_dir() {
                return Err(format!(
                    "Invalid rollback backup directory {}",
                    rb_dir.display()
                ));
            }
        }
    }
    ensure_no_symlink_or_reparse(game_dir, ROLLBACK_DIR)?;

    let raw = fs::read_to_string(&rb_json_path)
        .map_err(|e| format!("Failed reading {}: {}", rb_json_path.display(), e))?;
    let rb: RollbackSnapshot = serde_json::from_str(&raw)
        .map_err(|e| format!("Corrupt rollback snapshot {}: {}", rb_json_path.display(), e))?;
    if rb.schema_version != 1 {
        return Err(format!(
            "Unsupported rollback snapshot schemaVersion: {}",
            rb.schema_version
        ));
    }

    // Bind rollback snapshot strictly to the currently installed build/tag
    let current_state = read_installed_enhanced_state(game_dir)?.ok_or_else(|| {
        "Cannot rollback: installed Enhanced state file is missing".to_string()
    })?;
    if current_state.build_id != rb.target_build_id || current_state.tag != rb.target_tag {
        return Err(format!(
            "Rollback snapshot targets {} (build {}), but installed state is {} (build {})",
            rb.target_tag, rb.target_build_id, current_state.tag, current_state.build_id
        ));
    }

    // Full read-only preflight before deleting or modifying any target file
    let mut current_managed_map: HashMap<String, &ManifestFileEntry> = HashMap::new();
    for entry in current_state
        .components
        .core
        .managed_files
        .iter()
        .chain(current_state.components.deps.managed_files.iter())
        .chain(current_state.components.runtime.managed_files.iter())
    {
        current_managed_map.insert(entry.path.to_ascii_lowercase(), entry);
    }

    for entry in &rb.restored_files {
        let clean_rel = validate_rel_path(&entry.rel_path)?;
        if is_client_protected_or_preserved_path(&clean_rel) || is_allowed_seed_path(&clean_rel) {
            continue;
        }
        ensure_no_symlink_or_reparse(game_dir, &clean_rel)?;

        let b_rel = validate_rel_path(&entry.backup_rel_path)?;
        if !b_rel.starts_with("files/") {
            return Err(format!(
                "Invalid rollback backup_rel_path '{}' for '{}'",
                entry.backup_rel_path, clean_rel
            ));
        }
        ensure_no_symlink_or_reparse(&rb_dir, &b_rel)?;
        let backup_src = rb_dir.join(b_rel.replace('/', "\\"));
        match fs::symlink_metadata(&backup_src) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(format!(
                    "Missing rollback backup file '{}' for '{}'",
                    backup_src.display(),
                    clean_rel
                ));
            }
            Err(e) => {
                return Err(format!(
                    "Failed inspecting rollback backup '{}': {}",
                    backup_src.display(),
                    e
                ));
            }
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) || !meta.is_file() {
                    return Err(format!(
                        "Invalid rollback backup file '{}'",
                        backup_src.display()
                    ));
                }
            }
        }
        if entry.backup_sha256.is_empty() {
            return Err(format!(
                "Rollback backup entry '{}' is missing backup_sha256",
                clean_rel
            ));
        }
        let (actual_sha, actual_size) = sha256_file_hex(&backup_src)?;
        if actual_sha != entry.backup_sha256 || actual_size != entry.backup_size {
            return Err(format!(
                "Corrupted rollback backup file '{}' for '{}' (expected {} / {} bytes, found {} / {} bytes)",
                b_rel, clean_rel, entry.backup_sha256, entry.backup_size, actual_sha, actual_size
            ));
        }

        let dst = game_dir.join(clean_rel.replace('/', "\\"));
        verify_rollback_target_disk_file(
            &dst,
            &clean_rel,
            &current_managed_map,
            "created/modified locally",
        )?;
    }

    for added in &rb.added_files {
        let clean_rel = validate_rel_path(added)?;
        if is_client_protected_or_preserved_path(&clean_rel) || is_allowed_seed_path(&clean_rel) {
            continue;
        }
        ensure_no_symlink_or_reparse(game_dir, &clean_rel)?;
        let dst = game_dir.join(clean_rel.replace('/', "\\"));
        verify_rollback_target_disk_file(
            &dst,
            &clean_rel,
            &current_managed_map,
            "modified locally",
        )?;
    }

    ensure_no_symlink_or_reparse(game_dir, STATE_FILE)?;
    probe_file_writable_unlocked(&game_dir.join(STATE_FILE))?;

    // Transactional rollback protected by .raja-enhanced-tx.json
    let tx_id = format!("rb-{}", Uuid::new_v4());
    let staging_rel = format!("{}/{}", STAGING_DIR, tx_id);
    let backup_rel = format!("{}/{}", BACKUP_DIR, tx_id);
    let staging_dir = game_dir.join(STAGING_DIR).join(&tx_id);
    let backup_dir = game_dir.join(BACKUP_DIR).join(&tx_id);
    let backup_files_dir = backup_dir.join("files");

    let cleanup_pre_tx = |game_dir: &Path, staging_dir: &Path, backup_dir: &Path| {
        if staging_dir.exists() {
            let _ = fs::remove_dir_all(staging_dir);
        }
        if backup_dir.exists() {
            let _ = fs::remove_dir_all(backup_dir);
        }
        cleanup_empty_updater_dirs(game_dir);
    };

    ensure_no_symlink_or_reparse(game_dir, &staging_rel)?;
    ensure_no_symlink_or_reparse(game_dir, &backup_rel)?;
    if let Err(e) = fs::create_dir_all(&staging_dir) {
        cleanup_pre_tx(game_dir, &staging_dir, &backup_dir);
        return Err(format!("Failed creating rollback staging dir: {}", e));
    }
    if let Err(e) = fs::create_dir_all(&backup_files_dir) {
        cleanup_pre_tx(game_dir, &staging_dir, &backup_dir);
        return Err(format!("Failed creating rollback backup dir: {}", e));
    }

    let mut backed_up_set: HashSet<String> = HashSet::new();
    let mut backed_up_files: Vec<RollbackBackedUpFile> = Vec::new();
    let mut created_managed_files: Vec<String> = Vec::new();

    for added in &rb.added_files {
        let clean_rel = validate_rel_path(added)?;
        if is_client_protected_or_preserved_path(&clean_rel) || is_allowed_seed_path(&clean_rel) {
            continue;
        }
        let lower = clean_rel.to_ascii_lowercase();
        if backed_up_set.contains(&lower) {
            continue;
        }
        let dst = game_dir.join(clean_rel.replace('/', "\\"));
        if dst.is_file() {
            let rec = match copy_and_hash_backup_file(&dst, &backup_files_dir, &clean_rel) {
                Ok(r) => r,
                Err(e) => {
                    cleanup_pre_tx(game_dir, &staging_dir, &backup_dir);
                    return Err(e);
                }
            };
            backed_up_files.push(rec);
            backed_up_set.insert(lower);
        }
    }

    for entry in &rb.restored_files {
        let clean_rel = validate_rel_path(&entry.rel_path)?;
        if is_client_protected_or_preserved_path(&clean_rel) || is_allowed_seed_path(&clean_rel) {
            continue;
        }
        let lower = clean_rel.to_ascii_lowercase();
        if backed_up_set.contains(&lower) {
            continue;
        }
        let dst = game_dir.join(clean_rel.replace('/', "\\"));
        if dst.is_file() {
            let rec = match copy_and_hash_backup_file(&dst, &backup_files_dir, &clean_rel) {
                Ok(r) => r,
                Err(e) => {
                    cleanup_pre_tx(game_dir, &staging_dir, &backup_dir);
                    return Err(e);
                }
            };
            backed_up_files.push(rec);
            backed_up_set.insert(lower);
        } else {
            created_managed_files.push(clean_rel);
        }
    }

    let tx_path = game_dir.join(TX_FILE);
    let mut tx = UpdateTransactionJournal {
        schema_version: 1,
        tx_id,
        started_at: Utc::now().to_rfc3339(),
        phase: "applying".to_string(),
        staging_dir: staging_rel,
        backup_dir: backup_rel,
        previous_state: Some(current_state),
        backed_up_files,
        created_managed_files,
    };
    if let Err(e) = write_json_atomic(&tx_path, &tx) {
        cleanup_pre_tx(game_dir, &staging_dir, &backup_dir);
        return Err(e);
    }

    let rb_exec: Result<(usize, usize, Option<u64>, Option<String>, bool), String> = (|| {
        let mut removed_count = 0usize;
        for added in &rb.added_files {
            if safe_remove_managed_file(game_dir, added)? {
                removed_count += 1;
            }
        }

        let mut restored_count = 0usize;
        for entry in &rb.restored_files {
            let clean_rel = validate_rel_path(&entry.rel_path)?;
            if is_client_protected_or_preserved_path(&clean_rel) || is_allowed_seed_path(&clean_rel)
            {
                continue;
            }
            let b_rel = validate_rel_path(&entry.backup_rel_path)?;
            let src = rb_dir.join(b_rel.replace('/', "\\"));
            let dst = game_dir.join(clean_rel.replace('/', "\\"));
            restore_file_from_backup(&src, &dst)?;
            restored_count += 1;
        }

        let state_path = game_dir.join(STATE_FILE);
        let (restored_build_id, restored_tag, removed_state) = match &rb.previous_state {
            Some(prev) => {
                write_json_atomic(&state_path, prev)?;
                (Some(prev.build_id), Some(prev.tag.clone()), false)
            }
            None => {
                let removed = if state_path.exists() {
                    fs::remove_file(&state_path)
                        .map_err(|e| format!("Failed removing {}: {}", state_path.display(), e))?;
                    true
                } else {
                    false
                };
                (None, None, removed)
            }
        };

        Ok((
            restored_count,
            removed_count,
            restored_build_id,
            restored_tag,
            removed_state,
        ))
    })();

    let (restored_count, removed_count, restored_build_id, restored_tag, removed_state) =
        match rb_exec {
            Ok(res) => res,
            Err(e) => {
                let _ = recover_pending_transaction(game_dir);
                return Err(e);
            }
        };

    tx.phase = "committed".to_string();
    write_json_atomic(&tx_path, &tx)?;

    if rb_dir.exists() {
        let _ = fs::remove_dir_all(&rb_dir);
    }
    let _ = fs::remove_file(&rb_json_path);
    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    if backup_dir.exists() {
        let _ = fs::remove_dir_all(&backup_dir);
    }
    let _ = fs::remove_file(&tx_path);
    cleanup_empty_updater_dirs(game_dir);

    Ok(RollbackResult {
        restored_files: restored_count,
        removed_files: removed_count,
        restored_build_id,
        restored_tag,
        removed_state,
    })
}

// === Release Enumeration ===

#[derive(Debug, Clone)]
struct RemoteEnhancedRelease {
    manifest: EnhancedManifest,
    asset_urls: EnhancedAssetUrls,
    release_notes: Option<String>,
    release_html_url: String,
}

#[derive(Debug, Clone)]
struct RemoteLauncherRelease {
    manifest: LauncherManifest,
    asset_url: String,
    release_html_url: String,
}

async fn select_enhanced_release(
    client: &reqwest::Client,
    releases: Vec<GitHubRelease>,
    include_prerelease: bool,
    allow_test_http: bool,
) -> Result<RemoteEnhancedRelease, String> {
    let mut candidates: Vec<RemoteEnhancedRelease> = Vec::new();
    let mut last_validation_err: Option<String> = None;

    for rel in releases {
        if rel.draft || (rel.prerelease && !include_prerelease) {
            continue;
        }
        if !rel.tag_name.starts_with(ENHANCED_TAG_PREFIX) {
            continue;
        }
        let Some(manifest_asset) = rel
            .assets
            .iter()
            .find(|a| a.name == ENHANCED_MANIFEST_ASSET)
        else {
            continue;
        };

        let manifest: EnhancedManifest = match fetch_json_official(
            client,
            &manifest_asset.browser_download_url,
            allow_test_http,
        )
        .await
        {
            Ok(m) => m,
            Err(e) => {
                last_validation_err = Some(e);
                continue;
            }
        };

        if manifest.tag != rel.tag_name {
            last_validation_err = Some(format!(
                "Manifest tag '{}' does not match release tag '{}'",
                manifest.tag, rel.tag_name
            ));
            continue;
        }
        if let Err(e) = validate_enhanced_manifest(&manifest) {
            last_validation_err = Some(e);
            continue;
        }

        let find_asset_url = |comp: &EnhancedComponentManifest| -> Result<String, String> {
            let asset = rel
                .assets
                .iter()
                .find(|a| a.name == comp.asset)
                .ok_or_else(|| {
                    format!(
                        "Release '{}' missing component asset '{}'",
                        rel.tag_name, comp.asset
                    )
                })?;
            if asset.size > 0 && asset.size != comp.size {
                return Err(format!(
                    "Asset '{}' size mismatch in release metadata ({} vs {})",
                    comp.asset, asset.size, comp.size
                ));
            }
            validate_official_url(&asset.browser_download_url, allow_test_http)?;
            Ok(asset.browser_download_url.clone())
        };

        let core_url = match find_asset_url(&manifest.components.core) {
            Ok(u) => u,
            Err(e) => {
                last_validation_err = Some(e);
                continue;
            }
        };
        let deps_url = match find_asset_url(&manifest.components.deps) {
            Ok(u) => u,
            Err(e) => {
                last_validation_err = Some(e);
                continue;
            }
        };
        let runtime_url = match find_asset_url(&manifest.components.runtime) {
            Ok(u) => u,
            Err(e) => {
                last_validation_err = Some(e);
                continue;
            }
        };

        candidates.push(RemoteEnhancedRelease {
            manifest,
            asset_urls: EnhancedAssetUrls {
                core: core_url,
                deps: deps_url,
                runtime: runtime_url,
            },
            release_notes: rel.body,
            release_html_url: rel.html_url,
        });
    }

    candidates.sort_by(|a, b| {
        a.manifest
            .build_id
            .cmp(&b.manifest.build_id)
            .then_with(|| {
                compare_semver(&a.manifest.game_version, &b.manifest.game_version)
                    .unwrap_or(Ordering::Equal)
            })
            .then_with(|| a.manifest.published_at.cmp(&b.manifest.published_at))
    });

    candidates.pop().ok_or_else(|| {
        last_validation_err.unwrap_or_else(|| {
            format!(
                "No valid Enhanced release with '{}' found in {}",
                ENHANCED_MANIFEST_ASSET, ENHANCED_REPO
            )
        })
    })
}

/// Rate-limit fallback: reads the latest *stable* Enhanced manifest via the non-API
/// `releases/latest/download/` URL. The manifest is fully validated (schema, channel,
/// repo, platform, tag prefix, commit, component hashes/file lists); component archives
/// are still SHA-256/size verified at download time exactly as on the API path.
async fn enhanced_release_from_latest_manifest(
    client: &reqwest::Client,
    endpoints: &EndpointConfig,
    allow_test_http: bool,
) -> Result<RemoteEnhancedRelease, String> {
    let url = latest_release_manifest_url(endpoints, ENHANCED_REPO, ENHANCED_MANIFEST_ASSET);
    let manifest: EnhancedManifest = fetch_json_official(client, &url, allow_test_http).await?;
    validate_enhanced_manifest(&manifest)?;
    let asset_url = |asset: &str| {
        release_download_url(endpoints, ENHANCED_REPO, &manifest.tag, asset, allow_test_http)
    };
    let asset_urls = EnhancedAssetUrls {
        core: asset_url(&manifest.components.core.asset)?,
        deps: asset_url(&manifest.components.deps.asset)?,
        runtime: asset_url(&manifest.components.runtime.asset)?,
    };
    let release_html_url = format!(
        "{}/{}/releases/tag/{}",
        endpoints.web_base_url(),
        ENHANCED_REPO,
        manifest.tag
    );
    Ok(RemoteEnhancedRelease {
        manifest,
        asset_urls,
        release_notes: None,
        release_html_url,
    })
}

async fn resolve_remote_enhanced_release(
    client: &reqwest::Client,
    include_prerelease: bool,
    force_refresh: bool,
    endpoints: &EndpointConfig,
) -> Result<(RemoteEnhancedRelease, ReleaseFeedInfo), String> {
    let allow_test_http = endpoints.allows_test_http();
    resolve_release_feed(
        client,
        ReleaseFeedRequest {
            endpoints,
            repo: ENHANCED_REPO,
            resolve_key: format!("enhanced|prerelease={}", include_prerelease),
            include_prerelease,
            force_refresh,
        },
        |releases| select_enhanced_release(client, releases, include_prerelease, allow_test_http),
        || enhanced_release_from_latest_manifest(client, endpoints, allow_test_http),
    )
    .await
}

#[cfg(test)]
pub async fn check_enhanced_update_with_endpoints(
    game_dir: Option<&Path>,
    include_prerelease: bool,
    endpoints: &EndpointConfig,
) -> Result<EnhancedUpdateCheckResult, String> {
    check_enhanced_update_with_options(game_dir, include_prerelease, false, endpoints).await
}

pub async fn check_enhanced_update_with_options(
    game_dir: Option<&Path>,
    include_prerelease: bool,
    force_refresh: bool,
    endpoints: &EndpointConfig,
) -> Result<EnhancedUpdateCheckResult, String> {
    let allow_test_http = endpoints.allows_test_http();
    let client = build_http_client(30, None, allow_test_http)?;
    let (best, release_feed) =
        resolve_remote_enhanced_release(&client, include_prerelease, force_refresh, endpoints)
            .await?;

    let installed_state = match game_dir {
        Some(gd) => get_enhanced_install_state(gd)?,
        None => None,
    };

    let current_launcher_version = get_launcher_version();
    let launcher_too_old = compare_semver(&best.manifest.min_launcher_version, &current_launcher_version)?
        == Ordering::Greater;
    let downgrade_blocked = installed_state
        .as_ref()
        .map(|st| best.manifest.build_id < st.build_id)
        .unwrap_or(false);

    let update_available = match &installed_state {
        None => true,
        Some(st) => {
            !downgrade_blocked
                && (st.build_id != best.manifest.build_id
                    || st.components.core.version != best.manifest.components.core.version
                    || st.components.core.sha256 != best.manifest.components.core.sha256
                    || st.components.deps.version != best.manifest.components.deps.version
                    || st.components.deps.sha256 != best.manifest.components.deps.sha256
                    || st.components.runtime.version != best.manifest.components.runtime.version
                    || st.components.runtime.sha256 != best.manifest.components.runtime.sha256)
        }
    };

    Ok(EnhancedUpdateCheckResult {
        update_available,
        launcher_too_old,
        downgrade_blocked,
        current_launcher_version,
        installed_state,
        manifest: best.manifest,
        asset_urls: best.asset_urls,
        release_notes: best.release_notes,
        release_html_url: best.release_html_url,
        release_feed,
    })
}

pub async fn check_enhanced_update(
    game_dir: Option<&Path>,
    include_prerelease: bool,
    force_refresh: bool,
) -> Result<EnhancedUpdateCheckResult, String> {
    check_enhanced_update_with_options(
        game_dir,
        include_prerelease,
        force_refresh,
        &EndpointConfig::official(),
    )
    .await
}

async fn select_launcher_release(
    client: &reqwest::Client,
    releases: Vec<GitHubRelease>,
    include_prerelease: bool,
    allow_test_http: bool,
) -> Result<RemoteLauncherRelease, String> {
    let mut candidates: Vec<RemoteLauncherRelease> = Vec::new();
    let mut last_validation_err: Option<String> = None;

    for rel in releases {
        if rel.draft || (rel.prerelease && !include_prerelease) {
            continue;
        }
        if !rel.tag_name.starts_with(LAUNCHER_TAG_PREFIX) {
            continue;
        }
        let Some(manifest_asset) = rel
            .assets
            .iter()
            .find(|a| a.name == LAUNCHER_MANIFEST_ASSET)
        else {
            continue;
        };

        let manifest: LauncherManifest = match fetch_json_official(
            client,
            &manifest_asset.browser_download_url,
            allow_test_http,
        )
        .await
        {
            Ok(m) => m,
            Err(e) => {
                last_validation_err = Some(e);
                continue;
            }
        };

        if manifest.tag != rel.tag_name {
            last_validation_err = Some(format!(
                "Launcher manifest tag '{}' does not match release tag '{}'",
                manifest.tag, rel.tag_name
            ));
            continue;
        }
        if let Err(e) = validate_launcher_manifest(&manifest) {
            last_validation_err = Some(e);
            continue;
        }

        let Some(exe_asset) = rel.assets.iter().find(|a| a.name == manifest.asset) else {
            last_validation_err = Some(format!(
                "Release '{}' missing '{}'",
                rel.tag_name, manifest.asset
            ));
            continue;
        };
        if exe_asset.size > 0 && exe_asset.size != manifest.size {
            last_validation_err = Some(format!(
                "Asset '{}' size mismatch ({} vs {})",
                manifest.asset, exe_asset.size, manifest.size
            ));
            continue;
        }
        if let Err(e) = validate_official_url(&exe_asset.browser_download_url, allow_test_http) {
            last_validation_err = Some(e);
            continue;
        }

        candidates.push(RemoteLauncherRelease {
            manifest,
            asset_url: exe_asset.browser_download_url.clone(),
            release_html_url: rel.html_url,
        });
    }

    candidates.sort_by(|a, b| {
        compare_semver(&a.manifest.version, &b.manifest.version)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.manifest.published_at.cmp(&b.manifest.published_at))
    });

    candidates.pop().ok_or_else(|| {
        last_validation_err.unwrap_or_else(|| {
            format!(
                "No valid Launcher release with '{}' found in {}",
                LAUNCHER_MANIFEST_ASSET, LAUNCHER_REPO
            )
        })
    })
}

/// Rate-limit fallback for the launcher repo: latest stable `launcher-manifest.json` via the
/// non-API download URL. Repo/channel/platform/asset/size/sha256 format are validated and
/// the tag must equal `v<version>` (as produced by the release workflow); the executable is
/// still SHA-256/size verified when staged.
async fn launcher_release_from_latest_manifest(
    client: &reqwest::Client,
    endpoints: &EndpointConfig,
    allow_test_http: bool,
) -> Result<RemoteLauncherRelease, String> {
    let url = latest_release_manifest_url(endpoints, LAUNCHER_REPO, LAUNCHER_MANIFEST_ASSET);
    let manifest: LauncherManifest = fetch_json_official(client, &url, allow_test_http).await?;
    validate_launcher_manifest(&manifest)?;
    if manifest.tag != format!("{}{}", LAUNCHER_TAG_PREFIX, manifest.version) {
        return Err(format!(
            "Launcher manifest tag '{}' does not match version '{}'",
            manifest.tag, manifest.version
        ));
    }
    let asset_url = release_download_url(
        endpoints,
        LAUNCHER_REPO,
        &manifest.tag,
        &manifest.asset,
        allow_test_http,
    )?;
    let release_html_url = format!(
        "{}/{}/releases/tag/{}",
        endpoints.web_base_url(),
        LAUNCHER_REPO,
        manifest.tag
    );
    Ok(RemoteLauncherRelease {
        manifest,
        asset_url,
        release_html_url,
    })
}

#[cfg(test)]
pub async fn check_launcher_update_with_endpoints(
    include_prerelease: bool,
    endpoints: &EndpointConfig,
) -> Result<LauncherUpdateCheckResult, String> {
    check_launcher_update_with_options(include_prerelease, false, endpoints).await
}

pub async fn check_launcher_update_with_options(
    include_prerelease: bool,
    force_refresh: bool,
    endpoints: &EndpointConfig,
) -> Result<LauncherUpdateCheckResult, String> {
    let allow_test_http = endpoints.allows_test_http();
    let client = build_http_client(30, None, allow_test_http)?;
    let (best, release_feed) = resolve_release_feed(
        &client,
        ReleaseFeedRequest {
            endpoints,
            repo: LAUNCHER_REPO,
            resolve_key: format!("launcher|prerelease={}", include_prerelease),
            include_prerelease,
            force_refresh,
        },
        |releases| select_launcher_release(&client, releases, include_prerelease, allow_test_http),
        || launcher_release_from_latest_manifest(&client, endpoints, allow_test_http),
    )
    .await?;

    let current_version = get_launcher_version();
    let update_available =
        compare_semver(&best.manifest.version, &current_version)? == Ordering::Greater;

    Ok(LauncherUpdateCheckResult {
        update_available,
        current_version,
        manifest: best.manifest,
        asset_url: best.asset_url,
        release_html_url: best.release_html_url,
        release_feed,
    })
}

pub async fn check_launcher_update(
    include_prerelease: bool,
    force_refresh: bool,
) -> Result<LauncherUpdateCheckResult, String> {
    check_launcher_update_with_options(include_prerelease, force_refresh, &EndpointConfig::official())
        .await
}

// === Preflight & In-Place Adoption Planner ===

fn collect_all_managed_entries(manifest: &EnhancedManifest) -> Vec<(&'static str, &ManifestFileEntry)> {
    let mut out = Vec::new();
    for e in &manifest.components.core.managed_files {
        out.push(("core", e));
    }
    for e in &manifest.components.deps.managed_files {
        out.push(("deps", e));
    }
    for e in &manifest.components.runtime.managed_files {
        out.push(("runtime", e));
    }
    out
}

fn collect_all_seed_entries(manifest: &EnhancedManifest) -> Vec<(&'static str, &ManifestFileEntry)> {
    let mut out = Vec::new();
    for e in &manifest.components.core.seed_files {
        out.push(("core", e));
    }
    for e in &manifest.components.deps.seed_files {
        out.push(("deps", e));
    }
    for e in &manifest.components.runtime.seed_files {
        out.push(("runtime", e));
    }
    out
}

fn collect_all_ensure_dirs(manifest: &EnhancedManifest) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut dirs = Vec::new();
    for d in manifest
        .ensure_dirs
        .iter()
        .chain(manifest.components.core.ensure_dirs.iter())
        .chain(manifest.components.deps.ensure_dirs.iter())
        .chain(manifest.components.runtime.ensure_dirs.iter())
    {
        if let Ok(clean) = validate_rel_path(d) {
            if seen.insert(clean.to_ascii_lowercase()) {
                dirs.push(clean);
            }
        }
    }
    dirs
}

fn detect_preserved_legacy_cores(game_dir: &Path) -> Vec<String> {
    if !game_dir.is_dir() {
        return Vec::new();
    }
    let mut cores = Vec::new();
    if let Ok(entries) = fs::read_dir(game_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension() else {
                continue;
            };
            if !ext.eq_ignore_ascii_case("jar") {
                continue;
            }
            let file_name = entry.file_name().to_string_lossy().to_string();
            let is_core = File::open(&path)
                .ok()
                .and_then(|f| ZipArchive::new(f).ok())
                .map(|mut arc| {
                    arc.by_name("bms/player/beatoraja/MainLoader.class").is_ok()
                        || arc.by_name("bms/player/beatoraja/DesktopLauncher.class").is_ok()
                })
                .unwrap_or(false);
            if is_core {
                cores.push(file_name);
            }
        }
    }
    cores.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));
    cores
}

fn component_pair<'a>(
    name: &str,
    manifest: &'a EnhancedManifest,
    installed: Option<&'a InstalledEnhancedState>,
) -> (&'a EnhancedComponentManifest, Option<&'a InstalledComponentState>) {
    match name {
        "core" => (
            &manifest.components.core,
            installed.map(|s| &s.components.core),
        ),
        "deps" => (
            &manifest.components.deps,
            installed.map(|s| &s.components.deps),
        ),
        _ => (
            &manifest.components.runtime,
            installed.map(|s| &s.components.runtime),
        ),
    }
}

fn normalize_dir_key(path: &Path) -> String {
    path.to_string_lossy()
        .trim()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

pub fn normalize_instance_update_channel(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | INSTANCE_CHANNEL_AUTO => Ok(INSTANCE_CHANNEL_AUTO),
        INSTANCE_CHANNEL_ENHANCED => Ok(INSTANCE_CHANNEL_ENHANCED),
        INSTANCE_CHANNEL_ENHANCED_DEV => Ok(INSTANCE_CHANNEL_ENHANCED_DEV),
        INSTANCE_CHANNEL_UNMANAGED => Ok(INSTANCE_CHANNEL_UNMANAGED),
        other => Err(format!(
            "Unsupported instance update channel '{}'. Allowed values: auto, enhanced, enhanced_dev, unmanaged.",
            other
        )),
    }
}

pub fn check_instance_channel_block(instance_channel: &str, manifest_channel: &str) -> Option<String> {
    match instance_channel.trim().to_ascii_lowercase().as_str() {
        "" | INSTANCE_CHANNEL_AUTO | INSTANCE_CHANNEL_ENHANCED => None,
        INSTANCE_CHANNEL_ENHANCED_DEV => {
            if manifest_channel.eq_ignore_ascii_case(ENHANCED_CHANNEL) {
                Some(
                    "INSTANCE_CHANNEL_MISMATCH: This instance is pinned to Beta / Enhanced_dev and cannot be overwritten by Enhanced stable releases."
                        .to_string(),
                )
            } else {
                None
            }
        }
        INSTANCE_CHANNEL_UNMANAGED => Some(
            "INSTANCE_CHANNEL_UNMANAGED: This instance is marked Unmanaged (locked) and cannot be modified by the Enhanced updater."
                .to_string(),
        ),
        other => Some(format!(
            "INSTANCE_CHANNEL_UNKNOWN: Unsupported instance update channel '{}'. Update blocked to protect this directory.",
            other
        )),
    }
}

fn dir_has_any_entry(game_dir: &Path) -> bool {
    fs::read_dir(game_dir)
        .ok()
        .and_then(|mut it| it.next())
        .is_some()
}

pub fn ensure_instance_channel_allows_apply(
    launcher_data: &LauncherData,
    game_dir: &Path,
    target_instance_id: Option<&str>,
    manifest_channel: &str,
) -> Result<(), String> {
    let target_key = normalize_dir_key(game_dir);
    if target_key.is_empty() {
        return Ok(());
    }
    let dir_instances: Vec<&GameInstance> = launcher_data
        .instances
        .iter()
        .filter(|i| normalize_dir_key(Path::new(&i.game_dir)) == target_key)
        .collect();

    // 1. Directory-wide protection: every instance registered on this physical directory
    //    must allow the manifest channel, regardless of target_instance_id or list order.
    for inst in &dir_instances {
        if let Some(reason) = check_instance_channel_block(&inst.update_channel, manifest_channel) {
            return Err(reason);
        }
    }

    // 2. Existing Beta / dev directories default to protected when applying Enhanced stable:
    //    legacy JSON defaults to "auto", so require explicit opt-in to "enhanced" on all entries
    //    for that physical directory (and refuse unregistered non-empty Beta/dev directories).
    if manifest_channel.eq_ignore_ascii_case(ENHANCED_CHANNEL)
        && dir_name_looks_like_beta_or_dev(game_dir)
        && dir_has_any_entry(game_dir)
    {
        let trimmed_tid = target_instance_id.map(str::trim).filter(|s| !s.is_empty());
        let target_is_explicit_enhanced = trimmed_tid
            .and_then(|tid| dir_instances.iter().find(|i| i.id == tid))
            .map(|i| {
                i.update_channel
                    .trim()
                    .eq_ignore_ascii_case(INSTANCE_CHANNEL_ENHANCED)
            })
            .unwrap_or(false);
        let all_registered_explicit_enhanced = !dir_instances.is_empty()
            && dir_instances.iter().all(|i| {
                i.update_channel
                    .trim()
                    .eq_ignore_ascii_case(INSTANCE_CHANNEL_ENHANCED)
            });
        let allowed = if dir_instances.is_empty() {
            false
        } else if trimmed_tid.is_some() {
            target_is_explicit_enhanced && all_registered_explicit_enhanced
        } else {
            all_registered_explicit_enhanced
        };
        if !allowed {
            return Err(
                "INSTANCE_CHANNEL_BETA_DIR_PROTECTED: Existing Beta / dev directory is protected by default. Switch all instance entries for this folder to Enhanced Stable explicitly before applying Enhanced stable updates."
                    .to_string(),
            );
        }
    }
    Ok(())
}

pub fn dir_name_looks_like_beta_or_dev(game_dir: &Path) -> bool {
    let Some(name) = game_dir.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.contains("beta") || lower.contains("enhanced_dev") || lower.contains("enhanced-dev")
}

pub fn plan_enhanced_install_or_update(
    game_dir: &Path,
    manifest: &EnhancedManifest,
) -> Result<EnhancedUpdatePlan, String> {
    validate_enhanced_manifest(manifest)?;

    let pending_recovery = game_dir.join(TX_FILE).exists();

    let installed_state = if game_dir.is_dir() {
        read_installed_enhanced_state(game_dir)?
    } else {
        None
    };

    let current_launcher_version = get_launcher_version();
    let launcher_too_old =
        compare_semver(&manifest.min_launcher_version, &current_launcher_version)?
            == Ordering::Greater;
    let downgrade_blocked = installed_state
        .as_ref()
        .map(|st| manifest.build_id < st.build_id)
        .unwrap_or(false);

    let all_managed = collect_all_managed_entries(manifest);
    let all_seeds = collect_all_seed_entries(manifest);
    let ensure_dirs = collect_all_ensure_dirs(manifest);
    let preserved_legacy_cores = detect_preserved_legacy_cores(game_dir);

    for (_, entry) in all_managed.iter().chain(all_seeds.iter()) {
        if game_dir.is_dir() {
            ensure_no_symlink_or_reparse(game_dir, &entry.path)?;
        }
    }

    let mut conflicts = Vec::new();
    let mut files_to_replace = Vec::new();
    let mut files_to_create = Vec::new();
    let mut files_to_delete = Vec::new();
    let mut seed_files_to_create = Vec::new();
    let mut seed_files_preserved = Vec::new();

    for (_, seed) in &all_seeds {
        let dest = game_dir.join(seed.path.replace('/', "\\"));
        match fs::symlink_metadata(&dest) {
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) {
                    return Err(format!("Symlink/reparse point at seed file {}", seed.path));
                }
                seed_files_preserved.push(seed.path.clone());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                seed_files_to_create.push(seed.path.clone());
            }
            Err(e) => {
                return Err(format!(
                    "Failed inspecting seed file {}: {}",
                    dest.display(),
                    e
                ))
            }
        }
    }

    let old_managed_paths: HashSet<String> = installed_state
        .as_ref()
        .map(|st| {
            st.components
                .core
                .managed_files
                .iter()
                .chain(st.components.deps.managed_files.iter())
                .chain(st.components.runtime.managed_files.iter())
                .filter_map(|e| validate_rel_path(&e.path).ok())
                .map(|p| p.to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();

    let mut any_managed_exists = false;
    let mut any_untracked_differs = false;
    for (_, entry) in &all_managed {
        let is_previously_managed = installed_state.is_some()
            && old_managed_paths.contains(&entry.path.to_ascii_lowercase());
        let dest = game_dir.join(entry.path.replace('/', "\\"));
        match fs::symlink_metadata(&dest) {
            Ok(meta) => {
                any_managed_exists = true;
                if is_symlink_or_reparse(&meta) {
                    return Err(format!(
                        "Symlink/reparse point at managed path {}",
                        entry.path
                    ));
                }
                if !meta.is_file() {
                    any_untracked_differs = true;
                    files_to_replace.push(entry.path.clone());
                    conflicts.push(InstallConflict {
                        path: entry.path.clone(),
                        local_sha256: None,
                        expected_sha256: None,
                        target_sha256: Some(entry.sha256.clone()),
                        reason: "existing_path_is_not_file".to_string(),
                    });
                } else {
                    let (disk_sha, _) = sha256_file_hex(&dest)?;
                    if disk_sha != entry.sha256 {
                        files_to_replace.push(entry.path.clone());
                        if !is_previously_managed {
                            any_untracked_differs = true;
                            conflicts.push(InstallConflict {
                                path: entry.path.clone(),
                                local_sha256: Some(disk_sha),
                                expected_sha256: None,
                                target_sha256: Some(entry.sha256.clone()),
                                reason: "existing_untracked_differs".to_string(),
                            });
                        }
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                files_to_create.push(entry.path.clone());
            }
            Err(e) => {
                return Err(format!("Failed inspecting {}: {}", dest.display(), e));
            }
        }
    }

    let mode = if let Some(st) = &installed_state {
        let state_matches = st.build_id == manifest.build_id
            && st.components.core.version == manifest.components.core.version
            && st.components.core.sha256 == manifest.components.core.sha256
            && st.components.deps.version == manifest.components.deps.version
            && st.components.deps.sha256 == manifest.components.deps.sha256
            && st.components.runtime.version == manifest.components.runtime.version
            && st.components.runtime.sha256 == manifest.components.runtime.sha256;
        if state_matches && files_to_create.is_empty() && files_to_replace.is_empty() {
            "up_to_date"
        } else {
            "upgrade"
        }
    } else if !any_managed_exists {
        "fresh_install"
    } else if any_untracked_differs {
        "first_adoption_needs_confirm"
    } else {
        "first_adoption_exact"
    }
    .to_string();

    if let Some(st) = &installed_state {
        let mut new_managed_by_path: HashMap<String, &ManifestFileEntry> = HashMap::new();
        for (_, e) in &all_managed {
            new_managed_by_path.insert(e.path.to_ascii_lowercase(), e);
        }

        let old_entries = st
            .components
            .core
            .managed_files
            .iter()
            .chain(st.components.deps.managed_files.iter())
            .chain(st.components.runtime.managed_files.iter());

        for old_e in old_entries {
            let Ok(clean) = validate_rel_path(&old_e.path) else {
                continue;
            };
            if is_client_protected_or_preserved_path(&clean) || is_allowed_seed_path(&clean) {
                continue;
            }
            ensure_no_symlink_or_reparse(game_dir, &clean)?;
            let dest = game_dir.join(clean.replace('/', "\\"));
            let Ok(meta) = fs::symlink_metadata(&dest) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let (disk_sha, _) = sha256_file_hex(&dest)?;
            if let Some(target_entry) = new_managed_by_path.get(&clean.to_ascii_lowercase()) {
                if disk_sha != old_e.sha256 && disk_sha != target_entry.sha256 {
                    conflicts.push(InstallConflict {
                        path: clean,
                        local_sha256: Some(disk_sha),
                        expected_sha256: Some(old_e.sha256.clone()),
                        target_sha256: Some(target_entry.sha256.clone()),
                        reason: "locally_modified_managed_file".to_string(),
                    });
                }
            } else if disk_sha == old_e.sha256 {
                files_to_delete.push(clean);
            } else if is_retired_stock_colliding_path(&clean) {
                // Never delete or mark as overwritable conflict a retired stock-colliding
                // path whose bytes no longer match the old Enhanced manifest.
                continue;
            } else {
                conflicts.push(InstallConflict {
                    path: clean,
                    local_sha256: Some(disk_sha),
                    expected_sha256: Some(old_e.sha256.clone()),
                    target_sha256: None,
                    reason: "locally_modified_before_delete".to_string(),
                });
            }
        }
    }

    let mut components_to_download = Vec::new();
    let mut total_download_bytes = 0u64;

    if mode != "up_to_date" {
        for comp_name in ["core", "deps", "runtime"] {
            let (new_comp, old_comp_opt) = component_pair(comp_name, manifest, installed_state.as_ref());
            let needs_download = match mode.as_str() {
                "fresh_install" => true,
                "upgrade" => {
                    let meta_changed = old_comp_opt
                        .map(|old| old.version != new_comp.version || old.sha256 != new_comp.sha256)
                        .unwrap_or(true);
                    let any_file_missing_or_diff = new_comp.managed_files.iter().any(|e| {
                        let p = game_dir.join(e.path.replace('/', "\\"));
                        sha256_file_hex(&p)
                            .map(|(h, _)| h != e.sha256)
                            .unwrap_or(true)
                    });
                    meta_changed || any_file_missing_or_diff
                }
                _ => {
                    let any_managed_missing_or_diff = new_comp.managed_files.iter().any(|e| {
                        let p = game_dir.join(e.path.replace('/', "\\"));
                        sha256_file_hex(&p)
                            .map(|(h, _)| h != e.sha256)
                            .unwrap_or(true)
                    });
                    let any_seed_missing = new_comp
                        .seed_files
                        .iter()
                        .any(|s| !game_dir.join(s.path.replace('/', "\\")).exists());
                    any_managed_missing_or_diff || any_seed_missing
                }
            };

            if needs_download {
                components_to_download.push(comp_name.to_string());
                total_download_bytes = total_download_bytes.saturating_add(new_comp.size);
            }
        }
    }

    let beta_dir_requires_explicit_channel = manifest.channel.eq_ignore_ascii_case(ENHANCED_CHANNEL)
        && dir_name_looks_like_beta_or_dev(game_dir)
        && dir_has_any_entry(game_dir);
    let looks_like_beta_or_custom_dir = installed_state.is_none()
        && (mode == "first_adoption_needs_confirm" || dir_name_looks_like_beta_or_dev(game_dir));

    Ok(EnhancedUpdatePlan {
        mode,
        target_build_id: manifest.build_id,
        target_tag: manifest.tag.clone(),
        installed_build_id: installed_state.as_ref().map(|s| s.build_id),
        installed_tag: installed_state.as_ref().map(|s| s.tag.clone()),
        launcher_too_old,
        downgrade_blocked,
        current_launcher_version,
        min_launcher_version: manifest.min_launcher_version.clone(),
        components_to_download,
        total_download_bytes,
        conflicts,
        files_to_replace,
        files_to_create,
        files_to_delete,
        seed_files_to_create,
        seed_files_preserved,
        preserved_legacy_cores,
        ensure_dirs,
        pending_recovery,
        looks_like_beta_or_custom_dir,
        beta_dir_requires_explicit_channel,
    })
}

// === Download & ZIP Extraction Verification ===

async fn download_verified_file<F>(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected_size: u64,
    expected_sha256: &str,
    cancel_flag: &AtomicBool,
    scope: &str,
    stage_label: &str,
    base_bytes: u64,
    total_all_bytes: u64,
    progress_cb: &F,
) -> Result<(), String>
where
    F: Fn(&UpdaterProgressEvent),
{
    if cancel_flag.load(AtomicOrdering::SeqCst) {
        return Err("Update cancelled by user".to_string());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating download dir {}: {}", parent.display(), e))?;
    }

    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Download failed for {}: {}", url, e))?;

    if !resp.status().is_success() {
        return Err(format!("Download HTTP {} from {}", resp.status(), url));
    }

    if let Some(cl) = resp.content_length() {
        if cl != expected_size {
            return Err(format!(
                "Content-Length mismatch for {}: expected {} bytes, got {}",
                url, expected_size, cl
            ));
        }
    }

    let file = File::create(dest)
        .map_err(|e| format!("Failed creating {}: {}", dest.display(), e))?;
    let mut writer = BufWriter::new(file);
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Download stream error for {}: {}", url, e))?
    {
        if cancel_flag.load(AtomicOrdering::SeqCst) {
            drop(writer);
            let _ = fs::remove_file(dest);
            emit_progress(
                progress_cb,
                scope,
                "cancelled",
                "Update cancelled",
                base_bytes + downloaded,
                total_all_bytes,
            );
            return Err("Update cancelled by user".to_string());
        }

        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > expected_size {
            drop(writer);
            let _ = fs::remove_file(dest);
            return Err(format!(
                "Download exceeded declared size {} bytes for {}",
                expected_size, url
            ));
        }

        writer
            .write_all(&chunk)
            .map_err(|e| format!("Failed writing {}: {}", dest.display(), e))?;
        hasher.update(&chunk);

        emit_progress(
            progress_cb,
            scope,
            "downloading",
            stage_label,
            base_bytes + downloaded,
            total_all_bytes,
        );
    }

    writer
        .flush()
        .map_err(|e| format!("Failed flushing {}: {}", dest.display(), e))?;
    drop(writer);

    if downloaded != expected_size {
        let _ = fs::remove_file(dest);
        return Err(format!(
            "Downloaded size mismatch for {}: expected {} bytes, got {}",
            url, expected_size, downloaded
        ));
    }

    let actual_sha: String = hasher.finalize().iter().map(|b| format!("{:02x}", b)).collect();
    if actual_sha != expected_sha256 {
        let _ = fs::remove_file(dest);
        return Err(format!(
            "SHA-256 mismatch for {}: expected {}, got {}",
            url, expected_sha256, actual_sha
        ));
    }

    Ok(())
}

fn verify_and_extract_component_zip(
    zip_path: &Path,
    comp: &EnhancedComponentManifest,
    extract_root: &Path,
    cancel_flag: &AtomicBool,
) -> Result<(), String> {
    let file = File::open(zip_path)
        .map_err(|e| format!("Failed opening component ZIP {}: {}", zip_path.display(), e))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("Invalid component ZIP {}: {}", zip_path.display(), e))?;

    let mut expected_entries: HashMap<String, &ManifestFileEntry> = HashMap::new();
    for entry in comp.managed_files.iter().chain(comp.seed_files.iter()) {
        expected_entries.insert(entry.path.to_ascii_lowercase(), entry);
    }

    let mut seen_zip_files: HashSet<String> = HashSet::new();
    let mut total_decompressed: u64 = 0;

    for i in 0..archive.len() {
        if cancel_flag.load(AtomicOrdering::SeqCst) {
            return Err("Update cancelled by user".to_string());
        }
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Failed reading ZIP entry #{}: {}", i, e))?;

        let raw_name = entry.name().to_string();
        if raw_name.contains('\\') || raw_name.contains(':') {
            return Err(format!("Illegal characters in ZIP entry name: {}", raw_name));
        }

        if entry.is_symlink() {
            return Err(format!("ZIP symlink entry rejected: {}", raw_name));
        }
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                return Err(format!("ZIP symlink entry rejected: {}", raw_name));
            }
        }

        let enclosed = entry
            .enclosed_name()
            .ok_or_else(|| format!("Unsafe ZIP path (Zip-Slip rejected): {}", raw_name))?
            .to_path_buf();

        let enclosed_str = enclosed
            .iter()
            .map(|s| s.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/");

        if entry.is_dir() {
            let trimmed_dir = enclosed_str.trim_end_matches('/');
            if !trimmed_dir.is_empty() {
                validate_rel_path(trimmed_dir)?;
            }
            continue;
        }

        let clean_rel = validate_rel_path(&enclosed_str)?;
        let lower_key = clean_rel.to_ascii_lowercase();
        if !seen_zip_files.insert(lower_key.clone()) {
            return Err(format!(
                "Duplicate or case-colliding ZIP entry rejected: {}",
                clean_rel
            ));
        }

        let expected = expected_entries.get(&lower_key).ok_or_else(|| {
            format!(
                "Undeclared extra file in ZIP '{}' (not in manifest): {}",
                comp.asset, clean_rel
            )
        })?;
        if expected.path != clean_rel {
            return Err(format!(
                "ZIP entry casing '{}' does not match manifest '{}'",
                clean_rel, expected.path
            ));
        }

        total_decompressed = total_decompressed.saturating_add(expected.size);
        if total_decompressed > MAX_COMPONENT_DECOMPRESSED_BYTES {
            return Err(format!(
                "Component '{}' exceeded maximum decompressed byte cap",
                comp.asset
            ));
        }

        let out_path = extract_root.join(clean_rel.replace('/', "\\"));
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating staging dir {}: {}", parent.display(), e))?;
        }

        let out_file = File::create(&out_path)
            .map_err(|e| format!("Failed creating staged file {}: {}", out_path.display(), e))?;
        let mut writer = BufWriter::new(out_file);
        let mut hasher = Sha256::new();
        let mut limited = (&mut entry).take(expected.size.saturating_add(1));
        let mut buf = [0u8; 64 * 1024];
        let mut extracted_bytes: u64 = 0;

        loop {
            let n = limited.read(&mut buf).map_err(|e| {
                format!("Failed decompressing ZIP entry '{}': {}", clean_rel, e)
            })?;
            if n == 0 {
                break;
            }
            extracted_bytes = extracted_bytes.saturating_add(n as u64);
            if extracted_bytes > expected.size {
                return Err(format!(
                    "ZIP entry '{}' decompressed size exceeded declared {} bytes",
                    clean_rel, expected.size
                ));
            }
            writer
                .write_all(&buf[..n])
                .map_err(|e| format!("Failed writing {}: {}", out_path.display(), e))?;
            hasher.update(&buf[..n]);
        }
        writer
            .flush()
            .map_err(|e| format!("Failed flushing {}: {}", out_path.display(), e))?;

        if extracted_bytes != expected.size {
            return Err(format!(
                "ZIP entry '{}' size mismatch: expected {}, got {}",
                clean_rel, expected.size, extracted_bytes
            ));
        }
        let actual_sha: String = hasher.finalize().iter().map(|b| format!("{:02x}", b)).collect();
        if actual_sha != expected.sha256 {
            return Err(format!(
                "ZIP entry '{}' SHA-256 mismatch: expected {}, got {}",
                clean_rel, expected.sha256, actual_sha
            ));
        }
    }

    for (lower_key, expected) in &expected_entries {
        if !seen_zip_files.contains(lower_key) {
            return Err(format!(
                "Component ZIP '{}' is missing declared manifest file '{}'",
                comp.asset, expected.path
            ));
        }
    }

    Ok(())
}

// === Transactional Installer / Updater ===

fn build_installed_state(manifest: &EnhancedManifest) -> InstalledEnhancedState {
    InstalledEnhancedState {
        schema_version: 1,
        build_id: manifest.build_id,
        game_version: manifest.game_version.clone(),
        tag: manifest.tag.clone(),
        commit_sha: manifest.commit_sha.clone(),
        installed_at: Utc::now().to_rfc3339(),
        components: InstalledEnhancedComponents {
            core: InstalledComponentState {
                version: manifest.components.core.version.clone(),
                sha256: manifest.components.core.sha256.clone(),
                managed_files: manifest.components.core.managed_files.clone(),
            },
            deps: InstalledComponentState {
                version: manifest.components.deps.version.clone(),
                sha256: manifest.components.deps.sha256.clone(),
                managed_files: manifest.components.deps.managed_files.clone(),
            },
            runtime: InstalledComponentState {
                version: manifest.components.runtime.version.clone(),
                sha256: manifest.components.runtime.sha256.clone(),
                managed_files: manifest.components.runtime.managed_files.clone(),
            },
        },
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst)
        .map_err(|e| format!("Failed creating {}: {}", dst.display(), e))?;
    for entry in fs::read_dir(src)
        .map_err(|e| format!("Failed reading {}: {}", src.display(), e))?
        .flatten()
    {
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        let meta = fs::symlink_metadata(&sp)
            .map_err(|e| format!("Failed inspecting {}: {}", sp.display(), e))?;
        if meta.is_dir() {
            copy_dir_recursive(&sp, &dp)?;
        } else if meta.is_file() {
            fs::copy(&sp, &dp).map_err(|e| {
                format!(
                    "Failed copying {} -> {}: {}",
                    sp.display(),
                    dp.display(),
                    e
                )
            })?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyEnhancedOptions {
    #[serde(default)]
    pub allow_in_place_adopt: bool,
    #[serde(default)]
    pub allow_modified_overwrite: bool,
    #[serde(default)]
    pub mirror_base_url: Option<String>,
    #[serde(default)]
    pub custom_instance_name: Option<String>,
    #[serde(default)]
    pub target_instance_id: Option<String>,
    #[serde(default)]
    pub bind_enhanced_core: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DiskSnapshotEntry {
    Absent,
    File { sha256: String, size: u64 },
    NonFile,
}

fn capture_disk_snapshot(game_dir: &Path, rel_paths: &[String]) -> Result<Vec<(String, DiskSnapshotEntry)>, String> {
    let mut seen = HashSet::new();
    let mut snapshot = Vec::new();
    for rel in rel_paths {
        let key = rel.to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        ensure_no_symlink_or_reparse(game_dir, rel)?;
        let dest = game_dir.join(rel.replace('/', "\\"));
        let entry = match fs::symlink_metadata(&dest) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => DiskSnapshotEntry::Absent,
            Err(e) => {
                return Err(format!(
                    "Failed inspecting '{}' during preflight snapshot: {}",
                    dest.display(),
                    e
                ))
            }
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) {
                    return Err(format!("Symlink/reparse point at '{}'", rel));
                }
                if !meta.is_file() {
                    DiskSnapshotEntry::NonFile
                } else {
                    let (sha256, size) = sha256_file_hex(&dest)?;
                    DiskSnapshotEntry::File { sha256, size }
                }
            }
        };
        snapshot.push((rel.clone(), entry));
    }
    Ok(snapshot)
}

fn verify_disk_snapshot(game_dir: &Path, snapshot: &[(String, DiskSnapshotEntry)]) -> Result<(), String> {
    for (rel, expected) in snapshot {
        ensure_no_symlink_or_reparse(game_dir, rel)?;
        let dest = game_dir.join(rel.replace('/', "\\"));
        let current = match fs::symlink_metadata(&dest) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => DiskSnapshotEntry::Absent,
            Err(e) => {
                return Err(format!(
                    "Failed re-checking '{}' before commit: {}",
                    dest.display(),
                    e
                ))
            }
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) {
                    return Err(format!("Symlink/reparse point detected at '{}'", rel));
                }
                if !meta.is_file() {
                    DiskSnapshotEntry::NonFile
                } else {
                    let (sha256, size) = sha256_file_hex(&dest)?;
                    DiskSnapshotEntry::File { sha256, size }
                }
            }
        };
        if &current != expected {
            return Err(format!(
                "Target file '{}' changed on disk during update; aborting to prevent race corruption.",
                rel
            ));
        }
    }
    Ok(())
}

#[allow(dead_code)]
pub async fn apply_enhanced_install_or_update_with_endpoints<F>(
    game_dir: &Path,
    manifest: &EnhancedManifest,
    asset_urls: &EnhancedAssetUrls,
    opts: ApplyEnhancedOptions,
    cancel_flag: &AtomicBool,
    game_running: bool,
    launcher_data: &mut LauncherData,
    endpoints: &EndpointConfig,
    progress_cb: F,
) -> Result<EnhancedApplyResult, String>
where
    F: Fn(&UpdaterProgressEvent),
{
    apply_enhanced_install_or_update_with_process_check(
        game_dir,
        manifest,
        asset_urls,
        opts,
        cancel_flag,
        || game_running,
        launcher_data,
        endpoints,
        progress_cb,
    )
    .await
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineBundleComponentStatus {
    pub name: String,
    pub asset: String,
    pub expected_size: u64,
    pub required: bool,
    pub found: bool,
    pub size_matches: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineEnhancedInspectResult {
    pub bundle_dir: String,
    pub manifest: EnhancedManifest,
    pub plan: EnhancedUpdatePlan,
    pub components: Vec<OfflineBundleComponentStatus>,
    pub sha256sums_present: bool,
    pub ready_to_apply: bool,
    pub missing_or_mismatched: Vec<String>,
}

enum ZipSource<'a> {
    Remote {
        asset_urls: &'a EnhancedAssetUrls,
        mirror_base_url: Option<&'a str>,
        allow_test_http: bool,
    },
    LocalDir(&'a Path),
}

fn validate_single_asset_name(asset: &str) -> Result<String, String> {
    let clean = validate_rel_path(asset)?;
    if clean.contains('/') {
        return Err(format!("Asset name must not contain directory separators: {}", asset));
    }
    Ok(clean)
}

pub fn read_offline_manifest(bundle_dir: &Path) -> Result<EnhancedManifest, String> {
    let dir_meta = fs::symlink_metadata(bundle_dir)
        .map_err(|e| format!("Bundle folder not accessible {}: {}", bundle_dir.display(), e))?;
    if is_symlink_or_reparse(&dir_meta) || !dir_meta.is_dir() {
        return Err(format!("Bundle path must be a regular directory: {}", bundle_dir.display()));
    }
    let manifest_path = bundle_dir.join(ENHANCED_MANIFEST_ASSET);
    let meta = match fs::symlink_metadata(&manifest_path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let has_sums = bundle_dir.join("SHA256SUMS.txt").is_file();
            return Err(if has_sums {
                "Found SHA256SUMS.txt, but enhanced-manifest.json is missing. Download enhanced-manifest.json from the same GitHub Release into this folder for safe offline verification, conflict checks, and rollback.".to_string()
            } else {
                format!(
                    "Missing {} in bundle folder: {}",
                    ENHANCED_MANIFEST_ASSET,
                    bundle_dir.display()
                )
            });
        }
        Err(e) => {
            return Err(format!(
                "Failed inspecting {}: {}",
                manifest_path.display(),
                e
            ));
        }
    };
    if is_symlink_or_reparse(&meta) || !meta.is_file() {
        return Err(format!(
            "Manifest path must be a regular non-symlink file: {}",
            manifest_path.display()
        ));
    }
    if meta.len() > MAX_MANIFEST_BYTES as u64 {
        return Err(format!(
            "Offline manifest exceeds {} byte limit",
            MAX_MANIFEST_BYTES
        ));
    }
    let raw = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("Failed reading {}: {}", manifest_path.display(), e))?;
    let manifest: EnhancedManifest = serde_json::from_str(&raw)
        .map_err(|e| format!("Invalid {}: {}", ENHANCED_MANIFEST_ASSET, e))?;
    validate_enhanced_manifest(&manifest)?;
    Ok(manifest)
}

fn copy_verified_local_file<F>(
    src: &Path,
    dest: &Path,
    expected_size: u64,
    expected_sha256: &str,
    cancel_flag: &AtomicBool,
    scope: &str,
    stage_label: &str,
    base_bytes: u64,
    total_all_bytes: u64,
    progress_cb: &F,
) -> Result<(), String>
where
    F: Fn(&UpdaterProgressEvent),
{
    let meta = fs::symlink_metadata(src)
        .map_err(|e| format!("Missing local package {}: {}", src.display(), e))?;
    if is_symlink_or_reparse(&meta) || !meta.is_file() {
        return Err(format!(
            "Local package must be a regular non-symlink file: {}",
            src.display()
        ));
    }
    if meta.len() != expected_size {
        return Err(format!(
            "Local package size mismatch for {}: expected {} bytes, got {}",
            src.display(),
            expected_size,
            meta.len()
        ));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating staging dir {}: {}", parent.display(), e))?;
    }
    let mut reader = File::open(src)
        .map_err(|e| format!("Failed opening local package {}: {}", src.display(), e))?;
    let out_file = File::create(dest)
        .map_err(|e| format!("Failed creating staged package {}: {}", dest.display(), e))?;
    let mut writer = BufWriter::new(out_file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut copied: u64 = 0;

    loop {
        if cancel_flag.load(AtomicOrdering::SeqCst) {
            drop(writer);
            let _ = fs::remove_file(dest);
            emit_progress(
                progress_cb,
                scope,
                "cancelled",
                "Update cancelled",
                base_bytes + copied,
                total_all_bytes,
            );
            return Err("Update cancelled by user".to_string());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Failed reading local package {}: {}", src.display(), e))?;
        if n == 0 {
            break;
        }
        copied = copied.saturating_add(n as u64);
        if copied > expected_size {
            drop(writer);
            let _ = fs::remove_file(dest);
            return Err(format!(
                "Local package exceeded declared size {} bytes for {}",
                expected_size,
                src.display()
            ));
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| format!("Failed writing {}: {}", dest.display(), e))?;
        hasher.update(&buf[..n]);
        emit_progress(
            progress_cb,
            scope,
            "verifying",
            stage_label,
            base_bytes + copied,
            total_all_bytes,
        );
    }
    writer
        .flush()
        .map_err(|e| format!("Failed flushing {}: {}", dest.display(), e))?;
    drop(writer);

    if copied != expected_size {
        let _ = fs::remove_file(dest);
        return Err(format!(
            "Local package size mismatch for {}: expected {} bytes, got {}",
            src.display(),
            expected_size,
            copied
        ));
    }
    let actual_sha: String = hasher.finalize().iter().map(|b| format!("{:02x}", b)).collect();
    if actual_sha != expected_sha256 {
        let _ = fs::remove_file(dest);
        return Err(format!(
            "SHA-256 mismatch for local package {}: expected {}, got {}",
            src.display(),
            expected_sha256,
            actual_sha
        ));
    }
    Ok(())
}

pub fn inspect_offline_enhanced_bundle(
    bundle_dir: &Path,
    game_dir: &Path,
) -> Result<OfflineEnhancedInspectResult, String> {
    let manifest = read_offline_manifest(bundle_dir)?;
    let plan = plan_enhanced_install_or_update(game_dir, &manifest)?;
    let required_set: HashSet<&str> = plan
        .components_to_download
        .iter()
        .map(String::as_str)
        .collect();
    let mut components = Vec::with_capacity(3);
    let mut missing_or_mismatched = Vec::new();

    for comp_name in ["core", "deps", "runtime"] {
        let (comp, _) = component_pair(comp_name, &manifest, None);
        let required = required_set.contains(comp_name);
        let clean_asset = validate_single_asset_name(&comp.asset)?;
        let asset_path = bundle_dir.join(&clean_asset);
        let (found, size_matches) = match fs::symlink_metadata(&asset_path) {
            Ok(meta) if !is_symlink_or_reparse(&meta) && meta.is_file() => {
                (true, meta.len() == comp.size)
            }
            _ => (false, false),
        };
        if required && (!found || !size_matches) {
            missing_or_mismatched.push(if !found {
                format!("Missing {}: {}", comp_name, clean_asset)
            } else {
                format!("Size mismatch {}: {}", comp_name, clean_asset)
            });
        }
        components.push(OfflineBundleComponentStatus {
            name: comp_name.to_string(),
            asset: clean_asset,
            expected_size: comp.size,
            required,
            found,
            size_matches,
        });
    }

    let sha256sums_present = bundle_dir.join("SHA256SUMS.txt").is_file();
    let ready_to_apply =
        !plan.launcher_too_old && !plan.downgrade_blocked && missing_or_mismatched.is_empty();

    Ok(OfflineEnhancedInspectResult {
        bundle_dir: bundle_dir.to_string_lossy().to_string(),
        manifest,
        plan,
        components,
        sha256sums_present,
        ready_to_apply,
        missing_or_mismatched,
    })
}

pub async fn apply_offline_enhanced_bundle_with_process_check<F, G>(
    bundle_dir: &Path,
    game_dir: &Path,
    opts: ApplyEnhancedOptions,
    cancel_flag: &AtomicBool,
    is_game_running: G,
    launcher_data: &mut LauncherData,
    progress_cb: F,
) -> Result<EnhancedApplyResult, String>
where
    F: Fn(&UpdaterProgressEvent),
    G: Fn() -> bool,
{
    let manifest = read_offline_manifest(bundle_dir)?;
    ensure_instance_channel_allows_apply(
        launcher_data,
        game_dir,
        opts.target_instance_id.as_deref(),
        &manifest.channel,
    )?;
    let inspected = inspect_offline_enhanced_bundle(bundle_dir, game_dir)?;
    if !inspected.missing_or_mismatched.is_empty() {
        return Err(format!(
            "Offline bundle incomplete: {}",
            inspected.missing_or_mismatched.join("; ")
        ));
    }
    apply_enhanced_from_zip_source(
        game_dir,
        &inspected.manifest,
        ZipSource::LocalDir(bundle_dir),
        opts,
        cancel_flag,
        is_game_running,
        launcher_data,
        progress_cb,
    )
    .await
}

pub async fn apply_enhanced_install_or_update_with_process_check<F, G>(
    game_dir: &Path,
    manifest: &EnhancedManifest,
    asset_urls: &EnhancedAssetUrls,
    opts: ApplyEnhancedOptions,
    cancel_flag: &AtomicBool,
    is_game_running: G,
    launcher_data: &mut LauncherData,
    endpoints: &EndpointConfig,
    progress_cb: F,
) -> Result<EnhancedApplyResult, String>
where
    F: Fn(&UpdaterProgressEvent),
    G: Fn() -> bool,
{
    let mirror_copy = opts.mirror_base_url.clone();
    apply_enhanced_from_zip_source(
        game_dir,
        manifest,
        ZipSource::Remote {
            asset_urls,
            mirror_base_url: mirror_copy.as_deref(),
            allow_test_http: endpoints.allows_test_http(),
        },
        opts,
        cancel_flag,
        is_game_running,
        launcher_data,
        progress_cb,
    )
    .await
}

async fn apply_enhanced_from_zip_source<F, G>(
    game_dir: &Path,
    manifest: &EnhancedManifest,
    zip_source: ZipSource<'_>,
    opts: ApplyEnhancedOptions,
    cancel_flag: &AtomicBool,
    is_game_running: G,
    launcher_data: &mut LauncherData,
    progress_cb: F,
) -> Result<EnhancedApplyResult, String>
where
    F: Fn(&UpdaterProgressEvent),
    G: Fn() -> bool,
{
    if is_game_running() {
        return Err("Cannot update while game is running. Stop the game first.".to_string());
    }
    if cancel_flag.load(AtomicOrdering::SeqCst) {
        return Err("Update cancelled by user".to_string());
    }

    validate_enhanced_manifest(manifest)?;
    ensure_instance_channel_allows_apply(
        launcher_data,
        game_dir,
        opts.target_instance_id.as_deref(),
        &manifest.channel,
    )?;
    if let ZipSource::Remote {
        asset_urls,
        allow_test_http,
        ..
    } = zip_source
    {
        validate_official_url(&asset_urls.core, allow_test_http)?;
        validate_official_url(&asset_urls.deps, allow_test_http)?;
        validate_official_url(&asset_urls.runtime, allow_test_http)?;
    }

    fs::create_dir_all(game_dir)
        .map_err(|e| format!("Failed creating game directory {}: {}", game_dir.display(), e))?;
    ensure_no_symlink_or_reparse(game_dir, STATE_FILE)?;
    recover_pending_transaction(game_dir)?;

    let plan = plan_enhanced_install_or_update(game_dir, manifest)?;
    if plan.launcher_too_old {
        return Err(format!(
            "Launcher version {} is too old; requires >= {}",
            plan.current_launcher_version, plan.min_launcher_version
        ));
    }
    if plan.downgrade_blocked {
        return Err(format!(
            "Downgrade blocked: installed buildId {:?} > target buildId {}",
            plan.installed_build_id, plan.target_build_id
        ));
    }
    if plan.mode == "first_adoption_needs_confirm" && !opts.allow_in_place_adopt {
        return Err(
            "Existing files differ from Enhanced manifest; explicit in-place adoption confirmation is required."
                .to_string(),
        );
    }
    if plan.mode == "upgrade" && !plan.conflicts.is_empty() && !opts.allow_modified_overwrite {
        return Err(format!(
            "{} locally modified managed file(s) detected; explicit overwrite confirmation is required.",
            plan.conflicts.len()
        ));
    }

    let previous_state = read_installed_enhanced_state(game_dir)?;
    let core_jar = manifest.resolved_core_jar_path();

    if plan.mode == "up_to_date" {
        for dir in &plan.ensure_dirs {
            ensure_dir_safe_for_create(game_dir, dir)?;
        }
        let installed_state = previous_state
            .clone()
            .unwrap_or_else(|| build_installed_state(manifest));
        let instance = upsert_enhanced_instance(
            launcher_data,
            game_dir,
            opts.custom_instance_name.clone(),
            &core_jar,
            opts.target_instance_id.as_deref(),
            opts.bind_enhanced_core,
        );
        return Ok(EnhancedApplyResult {
            mode: plan.mode,
            applied_build_id: manifest.build_id,
            applied_tag: manifest.tag.clone(),
            installed_state,
            instance,
            launcher_data: launcher_data.clone(),
            components_downloaded: Vec::new(),
            files_written: 0,
            files_deleted: 0,
            seed_files_created: 0,
            seed_files_preserved: plan.seed_files_preserved.len(),
            rollback_available: game_dir.join(ROLLBACK_FILE).is_file(),
        });
    }

    let downloaded_set: HashSet<&str> = plan
        .components_to_download
        .iter()
        .map(String::as_str)
        .collect();

    let mut staged_managed_to_write: Vec<&ManifestFileEntry> = Vec::new();
    let mut staged_seeds_to_check: Vec<&ManifestFileEntry> = Vec::new();
    for comp_name in ["core", "deps", "runtime"] {
        if !downloaded_set.contains(comp_name) {
            continue;
        }
        let (comp, _) = component_pair(comp_name, manifest, previous_state.as_ref());
        staged_managed_to_write.extend(comp.managed_files.iter());
        staged_seeds_to_check.extend(comp.seed_files.iter());
    }

    let old_sha_by_path: HashMap<String, String> = previous_state
        .as_ref()
        .map(|st| {
            st.components
                .core
                .managed_files
                .iter()
                .chain(st.components.deps.managed_files.iter())
                .chain(st.components.runtime.managed_files.iter())
                .map(|e| (e.path.replace('\\', "/").to_ascii_lowercase(), e.sha256.clone()))
                .collect()
        })
        .unwrap_or_default();

    let can_delete_retired_path = |rel: &str| -> Result<bool, String> {
        if !is_retired_stock_colliding_path(rel) {
            return Ok(true);
        }
        let Some(expected_old_sha) = old_sha_by_path.get(&rel.replace('\\', "/").to_ascii_lowercase())
        else {
            return Ok(false);
        };
        let dest = game_dir.join(rel.replace('/', "\\"));
        if !dest.is_file() {
            return Ok(false);
        }
        let (disk_sha, _) = sha256_file_hex(&dest)?;
        Ok(disk_sha == *expected_old_sha)
    };

    let mut delete_targets = Vec::new();
    for p in &plan.files_to_delete {
        if can_delete_retired_path(p)? {
            delete_targets.push(p.clone());
        }
    }
    if opts.allow_modified_overwrite {
        for c in &plan.conflicts {
            if c.reason == "locally_modified_before_delete"
                && !is_retired_stock_colliding_path(&c.path)
                && !delete_targets.iter().any(|p| p.eq_ignore_ascii_case(&c.path))
            {
                delete_targets.push(c.path.clone());
            }
        }
    }

    let mut snapshot_targets: Vec<String> = staged_managed_to_write
        .iter()
        .map(|e| e.path.clone())
        .collect();
    snapshot_targets.extend(delete_targets.iter().cloned());
    let preflight_snapshot = capture_disk_snapshot(game_dir, &snapshot_targets)?;

    let tx_id = Uuid::new_v4().to_string();
    let staging_rel = format!("{}/{}", STAGING_DIR, tx_id);
    let backup_rel = format!("{}/{}", BACKUP_DIR, tx_id);
    let staging_dir = game_dir.join(STAGING_DIR).join(&tx_id);
    let download_dir = staging_dir.join("downloads");
    let extract_dir = staging_dir.join("extracted");
    let backup_dir = game_dir.join(BACKUP_DIR).join(&tx_id);
    let backup_files_dir = backup_dir.join("files");

    fs::create_dir_all(&download_dir)
        .map_err(|e| format!("Failed creating staging dir: {}", e))?;
    fs::create_dir_all(&extract_dir)
        .map_err(|e| format!("Failed creating extract dir: {}", e))?;
    fs::create_dir_all(&backup_files_dir)
        .map_err(|e| format!("Failed creating backup dir: {}", e))?;

    let tx_path = game_dir.join(TX_FILE);
    let mut tx = UpdateTransactionJournal {
        schema_version: 1,
        tx_id: tx_id.clone(),
        started_at: Utc::now().to_rfc3339(),
        phase: "staging".to_string(),
        staging_dir: staging_rel,
        backup_dir: backup_rel,
        previous_state: previous_state.clone(),
        backed_up_files: Vec::new(),
        created_managed_files: Vec::new(),
    };
    write_json_atomic(&tx_path, &tx)?;

    let cleanup_staging_and_tx = |game_dir: &Path, staging_dir: &Path, backup_dir: &Path| {
        if staging_dir.exists() {
            let _ = fs::remove_dir_all(staging_dir);
        }
        if backup_dir.exists() {
            let _ = fs::remove_dir_all(backup_dir);
        }
        let _ = fs::remove_file(game_dir.join(TX_FILE));
        cleanup_empty_updater_dirs(game_dir);
    };

    // 1. Obtain & verify component ZIPs (remote download or local offline bundle)
    let total_bytes = plan.total_download_bytes;
    let mut downloaded_so_far: u64 = 0;

    for comp_name in &plan.components_to_download {
        let (comp, _) = component_pair(comp_name, manifest, previous_state.as_ref());
        let clean_asset = match validate_single_asset_name(&comp.asset) {
            Ok(a) => a,
            Err(e) => {
                cleanup_staging_and_tx(game_dir, &staging_dir, &backup_dir);
                return Err(e);
            }
        };
        let zip_dest = download_dir.join(&clean_asset);
        let acquire_res = match zip_source {
            ZipSource::Remote {
                asset_urls,
                mirror_base_url,
                allow_test_http,
            } => {
                let official_url = match comp_name.as_str() {
                    "core" => &asset_urls.core,
                    "deps" => &asset_urls.deps,
                    _ => &asset_urls.runtime,
                };
                match rewrite_asset_url_with_mirror(official_url, mirror_base_url, allow_test_http)
                    .and_then(|(fetch_url, extra_host)| {
                        build_http_client(300, extra_host, allow_test_http)
                            .map(|client| (fetch_url, client))
                    }) {
                    Ok((fetch_url, client)) => {
                        let stage_msg = format!("Downloading {} ({})", comp_name, clean_asset);
                        download_verified_file(
                            &client,
                            &fetch_url,
                            &zip_dest,
                            comp.size,
                            &comp.sha256,
                            cancel_flag,
                            "enhanced",
                            &stage_msg,
                            downloaded_so_far,
                            total_bytes,
                            &progress_cb,
                        )
                        .await
                    }
                    Err(e) => Err(e),
                }
            }
            ZipSource::LocalDir(bundle_dir) => {
                let local_src = bundle_dir.join(&clean_asset);
                let stage_msg = format!("Verifying local {} ({})", comp_name, clean_asset);
                copy_verified_local_file(
                    &local_src,
                    &zip_dest,
                    comp.size,
                    &comp.sha256,
                    cancel_flag,
                    "enhanced",
                    &stage_msg,
                    downloaded_so_far,
                    total_bytes,
                    &progress_cb,
                )
            }
        };
        if let Err(e) = acquire_res {
            cleanup_staging_and_tx(game_dir, &staging_dir, &backup_dir);
            return Err(e);
        }
        downloaded_so_far = downloaded_so_far.saturating_add(comp.size);

        emit_progress(
            &progress_cb,
            "enhanced",
            "extracting",
            format!("Verifying and extracting {}", clean_asset),
            downloaded_so_far,
            total_bytes,
        );
        if let Err(e) =
            verify_and_extract_component_zip(&zip_dest, comp, &extract_dir, cancel_flag)
        {
            cleanup_staging_and_tx(game_dir, &staging_dir, &backup_dir);
            return Err(e);
        }
        if comp_name == "deps" {
            for entry in &comp.managed_files {
                let lower = entry.path.replace('\\', "/").to_ascii_lowercase();
                if lower.starts_with("lib/") && lower.ends_with(".jar") {
                    let staged_jar = extract_dir.join(entry.path.replace('/', "\\"));
                    if jar_contains_beatoraja_entrypoint(&staged_jar) {
                        cleanup_staging_and_tx(game_dir, &staging_dir, &backup_dir);
                        return Err(format!(
                            "Manifest security violation: deps JAR '{}' contains a beatoraja core entrypoint (MainLoader/DesktopLauncher)",
                            entry.path
                        ));
                    }
                }
            }
        }
    }

    if cancel_flag.load(AtomicOrdering::SeqCst) {
        cleanup_staging_and_tx(game_dir, &staging_dir, &backup_dir);
        return Err("Update cancelled by user".to_string());
    }

    // 2. Re-check game-running state, preflight disk SHA-256 snapshot, and Windows write/delete lock probe BEFORE touching any target file
    if is_game_running() {
        cleanup_staging_and_tx(game_dir, &staging_dir, &backup_dir);
        return Err("Cannot update while game is running. Stop the game first.".to_string());
    }

    emit_progress(
        &progress_cb,
        "enhanced",
        "verifying",
        "Checking file locks and paths",
        downloaded_so_far,
        total_bytes,
    );
    if let Err(e) = verify_disk_snapshot(game_dir, &preflight_snapshot) {
        cleanup_staging_and_tx(game_dir, &staging_dir, &backup_dir);
        return Err(e);
    }
    for entry in &staged_managed_to_write {
        if let Err(e) = ensure_no_symlink_or_reparse(game_dir, &entry.path)
            .and_then(|_| probe_file_writable_unlocked(&game_dir.join(entry.path.replace('/', "\\"))))
        {
            cleanup_staging_and_tx(game_dir, &staging_dir, &backup_dir);
            return Err(e);
        }
    }
    for del_rel in &delete_targets {
        if let Err(e) = ensure_no_symlink_or_reparse(game_dir, del_rel)
            .and_then(|_| probe_file_writable_unlocked(&game_dir.join(del_rel.replace('/', "\\"))))
        {
            cleanup_staging_and_tx(game_dir, &staging_dir, &backup_dir);
            return Err(e);
        }
    }
    for seed in &staged_seeds_to_check {
        if let Err(e) = ensure_no_symlink_or_reparse(game_dir, &seed.path) {
            cleanup_staging_and_tx(game_dir, &staging_dir, &backup_dir);
            return Err(e);
        }
    }

    // 3. Backup all existing managed files that will be replaced or deleted BEFORE modifying game_dir
    emit_progress(
        &progress_cb,
        "enhanced",
        "backing_up",
        "Backing up existing managed files",
        downloaded_so_far,
        total_bytes,
    );

    let mut backed_up_set: HashSet<String> = HashSet::new();
    for entry in &staged_managed_to_write {
        let dest = game_dir.join(entry.path.replace('/', "\\"));
        if dest.is_file() {
            let rec = match copy_and_hash_backup_file(&dest, &backup_files_dir, &entry.path) {
                Ok(r) => r,
                Err(e) => {
                    cleanup_staging_and_tx(game_dir, &staging_dir, &backup_dir);
                    return Err(e);
                }
            };
            backed_up_set.insert(entry.path.to_ascii_lowercase());
            tx.backed_up_files.push(rec);
        } else {
            tx.created_managed_files.push(entry.path.clone());
        }
    }

    for del_rel in &delete_targets {
        if backed_up_set.contains(&del_rel.to_ascii_lowercase()) {
            continue;
        }
        let dest = game_dir.join(del_rel.replace('/', "\\"));
        if dest.is_file() {
            let rec = match copy_and_hash_backup_file(&dest, &backup_files_dir, del_rel) {
                Ok(r) => r,
                Err(e) => {
                    cleanup_staging_and_tx(game_dir, &staging_dir, &backup_dir);
                    return Err(e);
                }
            };
            tx.backed_up_files.push(rec);
        }
    }

    tx.phase = "applying".to_string();
    write_json_atomic(&tx_path, &tx)?;

    // 4. Apply file mutations, rollback staging, AND STATE_FILE persistence while tx.phase == "applying"
    // Any error before STATE_FILE completes triggers recover_pending_transaction compensation!
    emit_progress(
        &progress_cb,
        "enhanced",
        "applying",
        "Installing updated files",
        downloaded_so_far,
        total_bytes,
    );

    let rb_stage_next = game_dir.join(format!("{}.next.{}", ROLLBACK_DIR, Uuid::new_v4()));
    let commit_result: Result<(usize, usize, usize, InstalledEnhancedState, HashSet<String>), String> = (|| {
        let mut files_deleted = 0usize;
        let mut actually_deleted_paths: HashSet<String> = HashSet::new();
        for del_rel in &delete_targets {
            if !can_delete_retired_path(del_rel)? {
                continue;
            }
            if safe_remove_managed_file(game_dir, del_rel)? {
                files_deleted += 1;
                actually_deleted_paths.insert(del_rel.replace('\\', "/").to_ascii_lowercase());
            }
        }

        let mut files_written = 0usize;
        for entry in &staged_managed_to_write {
            let staged_src = extract_dir.join(entry.path.replace('/', "\\"));
            let dest = game_dir.join(entry.path.replace('/', "\\"));
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("Failed creating target dir {}: {}", parent.display(), e)
                })?;
            }
            fs::rename(&staged_src, &dest).map_err(|e| {
                format!(
                    "Failed swapping staged file {} -> {}: {}",
                    staged_src.display(),
                    dest.display(),
                    e
                )
            })?;
            files_written += 1;
        }

        for dir in &plan.ensure_dirs {
            ensure_dir_safe_for_create(game_dir, dir)?;
        }

        let mut seed_created = 0usize;
        for seed in &staged_seeds_to_check {
            let dest = game_dir.join(seed.path.replace('/', "\\"));
            if dest.exists() {
                continue;
            }
            let staged_src = extract_dir.join(seed.path.replace('/', "\\"));
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("Failed creating seed dir {}: {}", parent.display(), e)
                })?;
            }
            fs::rename(&staged_src, &dest).map_err(|e| {
                format!(
                    "Failed placing seed file {} -> {}: {}",
                    staged_src.display(),
                    dest.display(),
                    e
                )
            })?;
            seed_created += 1;
        }

        emit_progress(
            &progress_cb,
            "enhanced",
            "committing",
            "Finalizing installation state",
            downloaded_so_far,
            total_bytes,
        );

        let rb_dir = game_dir.join(ROLLBACK_DIR);
        copy_dir_recursive(&backup_files_dir, &rb_stage_next.join("files"))?;
        if rb_dir.exists() {
            let _ = fs::remove_dir_all(&rb_dir);
        }
        fs::rename(&rb_stage_next, &rb_dir).map_err(|e| {
            let _ = fs::remove_dir_all(&rb_stage_next);
            format!("Failed committing rollback directory: {}", e)
        })?;

        let rollback_snapshot = RollbackSnapshot {
            schema_version: 1,
            tx_id: tx_id.clone(),
            committed_at: Utc::now().to_rfc3339(),
            target_build_id: manifest.build_id,
            target_tag: manifest.tag.clone(),
            previous_state: previous_state.clone(),
            restored_files: tx.backed_up_files.clone(),
            added_files: tx.created_managed_files.clone(),
        };
        write_json_atomic(&game_dir.join(ROLLBACK_FILE), &rollback_snapshot)?;

        let installed_state = build_installed_state(manifest);
        write_json_atomic(&game_dir.join(STATE_FILE), &installed_state)?;

        Ok((
            files_written,
            files_deleted,
            seed_created,
            installed_state,
            actually_deleted_paths,
        ))
    })();

    let (files_written, files_deleted, seed_created, installed_state, actually_deleted_paths) =
        match commit_result {
        Ok(res) => res,
        Err(commit_err) => {
            if rb_stage_next.exists() {
                let _ = fs::remove_dir_all(&rb_stage_next);
            }
            let _ = recover_pending_transaction(game_dir);
            return Err(commit_err);
        }
    };

    // 5. Transition tx journal to "committed" BEFORE removing staging_dir & backup_dir, and delete tx.json LAST
    tx.phase = "committed".to_string();
    write_json_atomic(&tx_path, &tx)?;

    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    if backup_dir.exists() {
        let _ = fs::remove_dir_all(&backup_dir);
    }
    let _ = fs::remove_file(&tx_path);
    cleanup_empty_updater_dirs(game_dir);

    let retired_core_jar = previous_state
        .as_ref()
        .and_then(resolve_installed_core_jar_path)
        .filter(|old| {
            !old.eq_ignore_ascii_case(&core_jar)
                && actually_deleted_paths.contains(&old.replace('\\', "/").to_ascii_lowercase())
        });
    let instance = upsert_enhanced_instance_with_migration(
        launcher_data,
        game_dir,
        opts.custom_instance_name,
        &core_jar,
        opts.target_instance_id.as_deref(),
        opts.bind_enhanced_core,
        retired_core_jar.as_deref(),
    );

    emit_progress(
        &progress_cb,
        "enhanced",
        "done",
        format!("Installed Enhanced {} (build {})", manifest.tag, manifest.build_id),
        total_bytes,
        total_bytes,
    );

    Ok(EnhancedApplyResult {
        mode: plan.mode,
        applied_build_id: manifest.build_id,
        applied_tag: manifest.tag.clone(),
        installed_state,
        instance,
        launcher_data: launcher_data.clone(),
        components_downloaded: plan.components_to_download,
        files_written,
        files_deleted,
        seed_files_created: seed_created,
        seed_files_preserved: plan.seed_files_preserved.len(),
        rollback_available: true,
    })
}

pub fn upsert_enhanced_instance(
    launcher_data: &mut LauncherData,
    game_dir: &Path,
    custom_name: Option<String>,
    core_jar: &str,
    target_instance_id: Option<&str>,
    bind_enhanced_core: bool,
) -> GameInstance {
    upsert_enhanced_instance_with_migration(
        launcher_data,
        game_dir,
        custom_name,
        core_jar,
        target_instance_id,
        bind_enhanced_core,
        None,
    )
}

fn upsert_enhanced_instance_with_migration(
    launcher_data: &mut LauncherData,
    game_dir: &Path,
    custom_name: Option<String>,
    core_jar: &str,
    target_instance_id: Option<&str>,
    bind_enhanced_core: bool,
    retired_enhanced_core_jar: Option<&str>,
) -> GameInstance {
    let gd_str = game_dir.to_string_lossy().to_string();
    let has_any_for_dir = launcher_data
        .instances
        .iter()
        .any(|i| i.game_dir.eq_ignore_ascii_case(&gd_str));

    if has_any_for_dir {
        if let Some(old_core) = retired_enhanced_core_jar {
            let norm_old = old_core.trim().replace('\\', "/").to_ascii_lowercase();
            for inst in launcher_data
                .instances
                .iter_mut()
                .filter(|i| i.game_dir.eq_ignore_ascii_case(&gd_str))
            {
                let matches_retired = inst
                    .selected_core_jar
                    .as_deref()
                    .map(|sel| {
                        sel.trim()
                            .replace('\\', "/")
                            .trim_start_matches("./")
                            .to_ascii_lowercase()
                            == norm_old
                    })
                    .unwrap_or(false);
                if matches_retired {
                    inst.selected_core_jar = Some(core_jar.to_string());
                }
            }
        }
        if let Some(tid) = target_instance_id {
            if let Some(targeted) = launcher_data
                .instances
                .iter_mut()
                .find(|i| i.id == tid && i.game_dir.eq_ignore_ascii_case(&gd_str))
            {
                if bind_enhanced_core {
                    targeted.selected_core_jar = Some(core_jar.to_string());
                }
                if targeted.update_channel.trim().is_empty()
                    || targeted
                        .update_channel
                        .eq_ignore_ascii_case(INSTANCE_CHANNEL_AUTO)
                {
                    targeted.update_channel = INSTANCE_CHANNEL_ENHANCED.to_string();
                }
                storage::merge_discovered_mods(targeted);
                let cloned = targeted.clone();
                launcher_data.active_instance_id = Some(cloned.id.clone());
                return cloned;
            }
        }

        // Fall back to returning the existing instance for `game_dir` unchanged
        let existing = launcher_data
            .instances
            .iter()
            .find(|i| i.game_dir.eq_ignore_ascii_case(&gd_str))
            .cloned()
            .expect("has_any_for_dir was true");
        if launcher_data.active_instance_id.is_none() {
            launcher_data.active_instance_id = Some(existing.id.clone());
        }
        return existing;
    }

    let inst = storage::build_enhanced_instance_from_dir(game_dir, custom_name, Some(core_jar));
    launcher_data.active_instance_id = Some(inst.id.clone());
    launcher_data.instances.push(inst.clone());
    inst
}

// === Standalone Bundled Runtime Status & Installer ===

struct RuntimeStagingDirGuard {
    path: PathBuf,
    retain_on_drop: bool,
}

impl RuntimeStagingDirGuard {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            retain_on_drop: false,
        }
    }

    fn preserve(&mut self) {
        self.retain_on_drop = true;
    }
}

impl Drop for RuntimeStagingDirGuard {
    fn drop(&mut self) {
        if !self.retain_on_drop && self.path.exists() {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

fn resolve_runtime_target_root(
    launcher_exe_dir: &Path,
    game_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    if let Some(gd) = game_dir {
        if !gd.is_dir() {
            return Err(format!("Game directory not found: {}", gd.display()));
        }
    }
    if launcher_exe_dir
        .join("runtime")
        .join("bin")
        .join("java.exe")
        .is_file()
    {
        Ok(launcher_exe_dir.to_path_buf())
    } else if let Some(gd) = game_dir {
        Ok(gd.to_path_buf())
    } else {
        Ok(launcher_exe_dir.to_path_buf())
    }
}

fn resolve_core_jar_path(game_dir: Option<&Path>, selected_core_jar: Option<&str>) -> Option<PathBuf> {
    let raw = selected_core_jar.map(str::trim).filter(|s| !s.is_empty())?;
    let p = Path::new(raw);
    let full = if p.is_absolute() {
        p.to_path_buf()
    } else {
        game_dir?.join(p)
    };
    if full.is_file() {
        Some(full)
    } else {
        None
    }
}

fn manifest_runtime_has_javafx_web(manifest: &EnhancedManifest) -> bool {
    manifest.components.runtime.managed_files.iter().any(|e| {
        let lower = e.path.to_ascii_lowercase();
        lower.ends_with("/jfxwebkit.dll")
            || lower.ends_with("/javafx.web.jmod")
            || lower.contains("javafx.web")
            || lower.contains("jfxwebkit")
    })
}

#[derive(Debug, Default)]
struct TargetCoreRuntimeRequirements {
    play_java_major: Option<u16>,
    config_java_major: Option<u16>,
    requires_javafx_web: bool,
    compatibility_warning: Option<String>,
}

fn inspect_target_core_runtime_requirements(
    game_dir: Option<&Path>,
    selected_core_jar: Option<&str>,
    manifest: &EnhancedManifest,
) -> TargetCoreRuntimeRequirements {
    let Some(core_path) = resolve_core_jar_path(game_dir, selected_core_jar) else {
        return TargetCoreRuntimeRequirements::default();
    };
    let play_target = crate::scanner::inspect_core_launch_target(&core_path, "play");
    let config_target = crate::scanner::inspect_core_launch_target(&core_path, "config");

    let play_java_major = play_target.required_java_major;
    let config_java_major = config_target.required_java_major;
    let requires_javafx_web = play_target.requires_javafx_web || config_target.requires_javafx_web;

    let mut warnings = Vec::new();
    let max_required_major = play_java_major
        .unwrap_or(0)
        .max(config_java_major.unwrap_or(0));
    let expected_java_major = manifest_expected_java_major(manifest);
    if max_required_major > expected_java_major {
        warnings.push(format!(
            "Selected core requires Java {}+, while the official bundled runtime is Java {}",
            max_required_major, expected_java_major
        ));
    }
    if requires_javafx_web && !manifest_runtime_has_javafx_web(manifest) {
        warnings.push(
            "Selected core requires javafx.web, which is not included in the official bundled runtime"
                .to_string(),
        );
    }

    TargetCoreRuntimeRequirements {
        play_java_major,
        config_java_major,
        requires_javafx_web,
        compatibility_warning: if warnings.is_empty() {
            None
        } else {
            Some(format!("{}.", warnings.join("; ")))
        },
    }
}

fn inspect_core_runtime_compatibility(
    runtime: &crate::models::JavaRuntimeInfo,
    game_dir: Option<&Path>,
    selected_core_jar: Option<&str>,
) -> (bool, Option<String>, bool, Option<String>) {
    let Some(core_path) = resolve_core_jar_path(game_dir, selected_core_jar) else {
        return (true, None, true, None);
    };
    let play_target = crate::scanner::inspect_core_launch_target(&core_path, "play");
    let config_target = crate::scanner::inspect_core_launch_target(&core_path, "config");

    let play_reason = crate::runtime::runtime_incompatibility_reason_for_target(
        runtime,
        play_target.requires_javafx,
        play_target.requires_javafx_web,
        play_target.required_java_major,
    );
    let config_reason = crate::runtime::runtime_incompatibility_reason_for_target(
        runtime,
        config_target.requires_javafx,
        config_target.requires_javafx_web,
        config_target.required_java_major,
    );

    (
        play_reason.is_none(),
        play_reason,
        config_reason.is_none(),
        config_reason,
    )
}

#[cfg(test)]
pub async fn check_bundled_runtime_status_with_endpoints_and_exe_dir(
    launcher_exe_dir: &Path,
    game_dir: Option<&Path>,
    selected_core_jar: Option<&str>,
    include_prerelease: bool,
    endpoints: &EndpointConfig,
) -> Result<BundledRuntimeStatusResult, String> {
    check_bundled_runtime_status_with_options(
        launcher_exe_dir,
        game_dir,
        selected_core_jar,
        include_prerelease,
        false,
        endpoints,
    )
    .await
}

#[derive(Debug, Clone)]
struct EffectiveInstalledRuntime {
    build_id: u64,
    version: String,
    sha256: String,
}

fn read_effective_installed_runtime(
    target_root: &Path,
) -> Result<Option<EffectiveInstalledRuntime>, String> {
    let enhanced = read_installed_enhanced_state(target_root)?;
    let standalone = read_standalone_runtime_state(target_root)?;
    let eff = match (enhanced, standalone) {
        (Some(enh), Some(st)) => {
            if st.build_id >= enh.build_id {
                Some(EffectiveInstalledRuntime {
                    build_id: st.build_id,
                    version: st.version,
                    sha256: st.sha256,
                })
            } else {
                Some(EffectiveInstalledRuntime {
                    build_id: enh.build_id,
                    version: enh.components.runtime.version,
                    sha256: enh.components.runtime.sha256,
                })
            }
        }
        (Some(enh), None) => Some(EffectiveInstalledRuntime {
            build_id: enh.build_id,
            version: enh.components.runtime.version,
            sha256: enh.components.runtime.sha256,
        }),
        (None, Some(st)) => Some(EffectiveInstalledRuntime {
            build_id: st.build_id,
            version: st.version,
            sha256: st.sha256,
        }),
        (None, None) => None,
    };
    Ok(eff)
}

pub async fn check_bundled_runtime_status_with_options(
    launcher_exe_dir: &Path,
    game_dir: Option<&Path>,
    selected_core_jar: Option<&str>,
    include_prerelease: bool,
    force_refresh: bool,
    endpoints: &EndpointConfig,
) -> Result<BundledRuntimeStatusResult, String> {
    let target_root = resolve_runtime_target_root(launcher_exe_dir, game_dir)?;
    let install_target_dir = target_root.join("runtime");
    let bundled = crate::runtime::discover_bundled_runtime(launcher_exe_dir, game_dir);

    // Shares the per-repo release feed (cache + in-flight dedupe) with the game update check.
    let enhanced =
        check_enhanced_update_with_options(game_dir, include_prerelease, force_refresh, endpoints)
            .await?;
    let runtime_comp = &enhanced.manifest.components.runtime;

    let installed_runtime_state = read_effective_installed_runtime(&target_root)?;
    let installed_build_id = installed_runtime_state.as_ref().map(|st| st.build_id);
    let downgrade_blocked = installed_build_id
        .map(|id| enhanced.manifest.build_id < id)
        .unwrap_or(false);

    let (update_available, installed_runtime_version) = if bundled.exists {
        let bundled_version = if !bundled.version.is_empty() && bundled.version != "Unknown" {
            Some(bundled.version.clone())
        } else {
            None
        };
        if downgrade_blocked {
            (false, bundled_version)
        } else if let Some(st) = &installed_runtime_state {
            let upd = st.version != runtime_comp.version || st.sha256 != runtime_comp.sha256;
            (upd, bundled_version)
        } else {
            let bundled_home = Path::new(&bundled.home_dir);
            let mut checked_any = false;
            let mut mismatch = false;
            for (manifest_rel, local_path) in [
                ("runtime/bin/java.exe", bundled_home.join("bin").join("java.exe")),
                ("runtime/release", bundled_home.join("release")),
            ] {
                if let Some(expected) = runtime_comp
                    .managed_files
                    .iter()
                    .find(|e| e.path.eq_ignore_ascii_case(manifest_rel))
                {
                    checked_any = true;
                    match sha256_file_hex(&local_path) {
                        Ok((local_sha, _)) if local_sha == expected.sha256 => {}
                        _ => {
                            mismatch = true;
                            break;
                        }
                    }
                }
            }
            (if checked_any { mismatch } else { true }, bundled_version)
        }
    } else {
        (false, None)
    };

    let core_reqs =
        inspect_target_core_runtime_requirements(game_dir, selected_core_jar, &enhanced.manifest);

    let expected_java_major = manifest_expected_java_major(&enhanced.manifest);
    Ok(BundledRuntimeStatusResult {
        bundled_exists: bundled.exists,
        bundled_home_dir: bundled.home_dir,
        install_target_dir: install_target_dir.to_string_lossy().to_string(),
        update_available,
        installed_runtime_version,
        latest_tag: enhanced.manifest.tag.clone(),
        latest_build_id: enhanced.manifest.build_id,
        latest_runtime_version: runtime_comp.version.clone(),
        runtime_asset_name: runtime_comp.asset.clone(),
        runtime_size_bytes: runtime_comp.size,
        runtime_asset_url: enhanced.asset_urls.runtime.clone(),
        manifest: enhanced.manifest,
        expected_java_major,
        target_core_play_java_major: core_reqs.play_java_major,
        target_core_config_java_major: core_reqs.config_java_major,
        target_core_requires_javafx_web: core_reqs.requires_javafx_web,
        target_core_compatibility_warning: core_reqs.compatibility_warning,
        downgrade_blocked,
        installed_build_id,
        release_feed: enhanced.release_feed,
    })
}

pub async fn check_bundled_runtime_status(
    game_dir: Option<&Path>,
    selected_core_jar: Option<&str>,
    include_prerelease: bool,
    force_refresh: bool,
) -> Result<BundledRuntimeStatusResult, String> {
    check_bundled_runtime_status_with_options(
        &crate::runtime::exe_dir(),
        game_dir,
        selected_core_jar,
        include_prerelease,
        force_refresh,
        &EndpointConfig::official(),
    )
    .await
}

fn commit_staged_runtime_with_states<W>(
    target_root: &Path,
    extract_dir: &Path,
    backup_dir: &Path,
    managed_files: &[ManifestFileEntry],
    prune_targets: &[String],
    has_previous_enhanced_state: bool,
    cancel_flag: &AtomicBool,
    staging_guard: &mut RuntimeStagingDirGuard,
    write_states: W,
) -> Result<(usize, crate::models::JavaRuntimeInfo), String>
where
    W: FnOnce(&crate::models::JavaRuntimeInfo) -> Result<(), String>,
{
    let mut backed_up: Vec<(String, PathBuf)> = Vec::new();
    let mut backed_up_seen: HashSet<String> = HashSet::new();
    let mut created_files: Vec<String> = Vec::new();

    for entry in managed_files {
        let clean = validate_rel_path(&entry.path)?;
        ensure_no_symlink_or_reparse(target_root, &clean)?;
        let dest = target_root.join(clean.replace('/', "\\"));
        probe_file_writable_unlocked(&dest)?;
        if dest.is_file() {
            let key = clean.to_ascii_lowercase();
            if backed_up_seen.insert(key) {
                let backup_dest = backup_dir.join(clean.replace('/', "\\"));
                if let Some(parent) = backup_dest.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("Failed creating runtime backup dir: {}", e))?;
                }
                fs::copy(&dest, &backup_dest).map_err(|e| {
                    format!("Failed backing up existing runtime file '{}': {}", clean, e)
                })?;
                backed_up.push((clean, backup_dest));
            }
        } else {
            created_files.push(clean);
        }
    }

    for prune_rel in prune_targets {
        let clean = validate_rel_path(prune_rel)?;
        if !is_valid_runtime_managed_path(&clean) || is_client_protected_or_preserved_path(&clean) {
            continue;
        }
        ensure_no_symlink_or_reparse(target_root, &clean)?;
        let dest = target_root.join(clean.replace('/', "\\"));
        probe_file_writable_unlocked(&dest)?;
        if dest.is_file() {
            let key = clean.to_ascii_lowercase();
            if backed_up_seen.insert(key) {
                let backup_dest = backup_dir.join(clean.replace('/', "\\"));
                if let Some(parent) = backup_dest.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("Failed creating runtime backup dir: {}", e))?;
                }
                fs::copy(&dest, &backup_dest).map_err(|e| {
                    format!("Failed backing up obsolete runtime file '{}': {}", clean, e)
                })?;
                backed_up.push((clean, backup_dest));
            }
        }
    }

    ensure_no_symlink_or_reparse(target_root, RUNTIME_STATE_FILE)?;
    let runtime_state_dest = target_root.join(RUNTIME_STATE_FILE);
    probe_file_writable_unlocked(&runtime_state_dest)?;
    let runtime_state_backup = if runtime_state_dest.is_file() {
        let backup_dest = backup_dir.join(RUNTIME_STATE_FILE);
        if let Some(parent) = backup_dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating runtime state backup dir: {}", e))?;
        }
        fs::copy(&runtime_state_dest, &backup_dest).map_err(|e| {
            format!("Failed backing up {}: {}", RUNTIME_STATE_FILE, e)
        })?;
        Some(backup_dest)
    } else {
        None
    };

    let enhanced_state_dest = target_root.join(STATE_FILE);
    let enhanced_state_backup = if has_previous_enhanced_state {
        ensure_no_symlink_or_reparse(target_root, STATE_FILE)?;
        probe_file_writable_unlocked(&enhanced_state_dest)?;
        if !enhanced_state_dest.is_file() {
            return Err(format!(
                "Expected existing {} before runtime commit",
                enhanced_state_dest.display()
            ));
        }
        let backup_dest = backup_dir.join(STATE_FILE);
        if let Some(parent) = backup_dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating enhanced state backup dir: {}", e))?;
        }
        fs::copy(&enhanced_state_dest, &backup_dest).map_err(|e| {
            format!("Failed backing up {}: {}", STATE_FILE, e)
        })?;
        Some(backup_dest)
    } else {
        None
    };

    let apply_result: Result<(usize, crate::models::JavaRuntimeInfo), String> = (|| {
        for prune_rel in prune_targets {
            if cancel_flag.load(AtomicOrdering::SeqCst) {
                return Err("Update cancelled by user".to_string());
            }
            let _ = safe_remove_managed_file(target_root, prune_rel)?;
        }

        let mut files_written = 0usize;
        for entry in managed_files {
            if cancel_flag.load(AtomicOrdering::SeqCst) {
                return Err("Update cancelled by user".to_string());
            }
            let clean = validate_rel_path(&entry.path)?;
            let staged_src = extract_dir.join(clean.replace('/', "\\"));
            let dest = target_root.join(clean.replace('/', "\\"));
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("Failed creating runtime dir {}: {}", parent.display(), e)
                })?;
            }
            fs::rename(&staged_src, &dest).map_err(|e| {
                format!(
                    "Failed installing runtime file {} -> {}: {}",
                    staged_src.display(),
                    dest.display(),
                    e
                )
            })?;
            files_written += 1;
        }

        let runtime_dir = target_root.join("runtime");
        let installed_runtime = crate::runtime::inspect_java_home("bundled", &runtime_dir);
        if !installed_runtime.exists {
            return Err(format!(
                "Runtime installation completed, but {} was not found",
                runtime_dir.join("bin").join("java.exe").display()
            ));
        }

        if cancel_flag.load(AtomicOrdering::SeqCst) {
            return Err("Update cancelled by user".to_string());
        }
        write_states(&installed_runtime)?;
        Ok((files_written, installed_runtime))
    })();

    match apply_result {
        Ok(res) => Ok(res),
        Err(apply_err) => {
            let mut rollback_errors: Vec<String> = Vec::new();

            for created in &created_files {
                if let Err(e) = safe_remove_managed_file(target_root, created) {
                    rollback_errors.push(format!("remove created '{}': {}", created, e));
                }
            }
            for (rel_path, backup_src) in &backed_up {
                let dst = target_root.join(rel_path.replace('/', "\\"));
                if let Err(e) = restore_file_from_backup(backup_src, &dst) {
                    rollback_errors.push(e);
                }
            }

            if let Some(backup_src) = &runtime_state_backup {
                if let Err(e) = restore_file_from_backup(backup_src, &runtime_state_dest) {
                    rollback_errors.push(e);
                }
            } else {
                match fs::symlink_metadata(&runtime_state_dest) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => rollback_errors.push(format!(
                        "Failed inspecting {} during rollback: {}",
                        runtime_state_dest.display(),
                        e
                    )),
                    Ok(meta) => {
                        if is_symlink_or_reparse(&meta) || !meta.is_file() {
                            rollback_errors.push(format!(
                                "Refusing to delete non-file {} during rollback",
                                runtime_state_dest.display()
                            ));
                        } else if let Err(e) = fs::remove_file(&runtime_state_dest) {
                            rollback_errors.push(format!(
                                "Failed removing {} during rollback: {}",
                                runtime_state_dest.display(),
                                e
                            ));
                        }
                    }
                }
            }

            if let Some(backup_src) = &enhanced_state_backup {
                if let Err(e) = restore_file_from_backup(backup_src, &enhanced_state_dest) {
                    rollback_errors.push(e);
                }
            }

            if !rollback_errors.is_empty() {
                staging_guard.preserve();
                return Err(format!(
                    "{} (rollback also encountered errors: {}; recovery backup preserved at {})",
                    apply_err,
                    rollback_errors.join("; "),
                    backup_dir.display()
                ));
            }

            Err(apply_err)
        }
    }
}

#[cfg(test)]
fn commit_staged_runtime(
    target_root: &Path,
    extract_dir: &Path,
    backup_dir: &Path,
    managed_files: &[ManifestFileEntry],
    prune_targets: &[String],
    cancel_flag: &AtomicBool,
) -> Result<usize, String> {
    let mut guard = RuntimeStagingDirGuard::new(backup_dir.to_path_buf());
    guard.preserve();
    commit_staged_runtime_with_states(
        target_root,
        extract_dir,
        backup_dir,
        managed_files,
        prune_targets,
        false,
        cancel_flag,
        &mut guard,
        |_| Ok(()),
    )
    .map(|(written, _)| written)
}

pub async fn install_bundled_runtime_with_endpoints_and_exe_dir<F, G>(
    launcher_exe_dir: &Path,
    game_dir: Option<&Path>,
    selected_core_jar: Option<&str>,
    manifest: &EnhancedManifest,
    runtime_asset_url: &str,
    mirror_base_url: Option<&str>,
    allow_update_existing: bool,
    cancel_flag: &AtomicBool,
    is_game_running: G,
    endpoints: &EndpointConfig,
    progress_cb: F,
) -> Result<StandaloneRuntimeInstallResult, String>
where
    F: Fn(&UpdaterProgressEvent),
    G: Fn() -> bool,
{
    if is_game_running() {
        return Err(
            "Cannot install or update runtime while game is running. Stop the game first."
                .to_string(),
        );
    }
    if cancel_flag.load(AtomicOrdering::SeqCst) {
        return Err("Update cancelled by user".to_string());
    }

    let target_root = resolve_runtime_target_root(launcher_exe_dir, game_dir)?;
    if !target_root.is_dir() {
        return Err(format!(
            "Target directory not found: {}",
            target_root.display()
        ));
    }
    ensure_no_symlink_or_reparse(&target_root, "runtime")?;
    ensure_no_symlink_or_reparse(&target_root, RUNTIME_STATE_FILE)?;
    if target_root.join(STATE_FILE).exists() {
        ensure_no_symlink_or_reparse(&target_root, STATE_FILE)?;
    }

    let bundled = crate::runtime::discover_bundled_runtime(launcher_exe_dir, game_dir);
    if !allow_update_existing && bundled.exists {
        return Err(format!(
            "Bundled Java runtime already exists at {}; use Install & Updates -> Runtime updates to update it.",
            bundled.home_dir
        ));
    }

    validate_enhanced_manifest(manifest)?;
    if let Some(installed) = read_effective_installed_runtime(&target_root)? {
        if manifest.build_id < installed.build_id {
            return Err(format!(
                "Refusing to downgrade Java runtime from build {} to older build {} ({}).",
                installed.build_id, manifest.build_id, manifest.tag
            ));
        }
    }
    let allow_test_http = endpoints.allows_test_http();
    validate_official_url(runtime_asset_url, allow_test_http)?;

    let runtime_comp = &manifest.components.runtime;
    for entry in &runtime_comp.managed_files {
        let clean = validate_rel_path(&entry.path)?;
        if !path_matches_prefix_ci(&clean, "runtime") || !is_valid_runtime_managed_path(&clean) {
            return Err(format!(
                "Manifest security violation: runtime managed file '{}' is outside runtime/",
                clean
            ));
        }
        if is_client_protected_or_preserved_path(&clean) {
            return Err(format!(
                "Manifest security violation: runtime managed file '{}' intersects protected/preserved path",
                clean
            ));
        }
        ensure_no_symlink_or_reparse(&target_root, &clean)?;
        probe_file_writable_unlocked(&target_root.join(clean.replace('/', "\\")))?;
    }

    let staging_dir = target_root.join(format!(".raja-runtime-staging-{}", Uuid::new_v4()));
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("Failed creating runtime staging dir: {}", e))?;
    let mut staging_guard = RuntimeStagingDirGuard::new(staging_dir.clone());
    let download_dir = staging_dir.join("downloads");
    let extract_dir = staging_dir.join("extracted");
    let backup_dir = staging_dir.join("backup");
    fs::create_dir_all(&download_dir)
        .map_err(|e| format!("Failed creating runtime download dir: {}", e))?;
    fs::create_dir_all(&extract_dir)
        .map_err(|e| format!("Failed creating runtime extract dir: {}", e))?;
    fs::create_dir_all(&backup_dir)
        .map_err(|e| format!("Failed creating runtime backup dir: {}", e))?;

    let (fetch_url, extra_host) =
        rewrite_asset_url_with_mirror(runtime_asset_url, mirror_base_url, allow_test_http)?;
    let client = build_http_client(600, extra_host, allow_test_http)?;

    let zip_dest = download_dir.join(&runtime_comp.asset);
    let stage_msg = format!("Downloading runtime ({})", runtime_comp.asset);
    download_verified_file(
        &client,
        &fetch_url,
        &zip_dest,
        runtime_comp.size,
        &runtime_comp.sha256,
        cancel_flag,
        "runtime",
        &stage_msg,
        0,
        runtime_comp.size,
        &progress_cb,
    )
    .await?;

    emit_progress(
        &progress_cb,
        "runtime",
        "extracting",
        format!("Verifying and extracting {}", runtime_comp.asset),
        runtime_comp.size,
        runtime_comp.size,
    );
    verify_and_extract_component_zip(&zip_dest, runtime_comp, &extract_dir, cancel_flag)?;

    if !extract_dir
        .join("runtime")
        .join("bin")
        .join("java.exe")
        .is_file()
    {
        return Err(
            "Runtime archive does not contain runtime/bin/java.exe; aborting before modifying target."
                .to_string(),
        );
    }

    if cancel_flag.load(AtomicOrdering::SeqCst) {
        return Err("Update cancelled by user".to_string());
    }
    if is_game_running() {
        return Err(
            "Cannot install or update runtime while game is running. Stop the game first."
                .to_string(),
        );
    }

    let previous_standalone_state = read_standalone_runtime_state(&target_root)?;
    let previous_enhanced_state = read_installed_enhanced_state(&target_root)?;

    let mut prune_targets = Vec::new();
    if allow_update_existing {
        let old_entries: &[ManifestFileEntry] = if let Some(st) = &previous_enhanced_state {
            &st.components.runtime.managed_files
        } else if let Some(st) = &previous_standalone_state {
            &st.managed_files
        } else {
            &[]
        };

        let new_paths: HashSet<String> = runtime_comp
            .managed_files
            .iter()
            .filter_map(|e| validate_rel_path(&e.path).ok())
            .map(|p| p.to_ascii_lowercase())
            .collect();

        for old_e in old_entries {
            let Ok(clean) = validate_rel_path(&old_e.path) else {
                continue;
            };
            if !is_valid_runtime_managed_path(&clean)
                || is_client_protected_or_preserved_path(&clean)
                || new_paths.contains(&clean.to_ascii_lowercase())
            {
                continue;
            }
            ensure_no_symlink_or_reparse(&target_root, &clean)?;
            let dest = target_root.join(clean.replace('/', "\\"));
            if dest.is_file() {
                probe_file_writable_unlocked(&dest)?;
                if let Ok((disk_sha, _)) = sha256_file_hex(&dest) {
                    if disk_sha == old_e.sha256 {
                        prune_targets.push(clean);
                    }
                }
            }
        }
    }

    emit_progress(
        &progress_cb,
        "runtime",
        "applying",
        "Installing runtime files",
        runtime_comp.size,
        runtime_comp.size,
    );
    let runtime_dir = target_root.join("runtime");
    let has_previous_enhanced_state = previous_enhanced_state.is_some();
    let (files_written, installed_runtime) = commit_staged_runtime_with_states(
        &target_root,
        &extract_dir,
        &backup_dir,
        &runtime_comp.managed_files,
        &prune_targets,
        has_previous_enhanced_state,
        cancel_flag,
        &mut staging_guard,
        |_| {
            let standalone_state = InstalledStandaloneRuntimeState {
                schema_version: 1,
                tag: manifest.tag.clone(),
                build_id: manifest.build_id,
                version: runtime_comp.version.clone(),
                sha256: runtime_comp.sha256.clone(),
                installed_at: Utc::now().to_rfc3339(),
                managed_files: runtime_comp.managed_files.clone(),
            };
            write_json_atomic(&target_root.join(RUNTIME_STATE_FILE), &standalone_state)?;

            if let Some(mut enh_state) = previous_enhanced_state {
                enh_state.components.runtime = InstalledComponentState {
                    version: runtime_comp.version.clone(),
                    sha256: runtime_comp.sha256.clone(),
                    managed_files: runtime_comp.managed_files.clone(),
                };
                write_json_atomic(&target_root.join(STATE_FILE), &enh_state)?;
            }
            Ok(())
        },
    )?;

    let (
        compatible_with_play,
        play_incompatibility_reason,
        compatible_with_config,
        config_incompatibility_reason,
    ) = inspect_core_runtime_compatibility(&installed_runtime, game_dir, selected_core_jar);

    emit_progress(
        &progress_cb,
        "runtime",
        "completed",
        format!("Installed bundled runtime ({})", manifest.tag),
        runtime_comp.size,
        runtime_comp.size,
    );

    Ok(StandaloneRuntimeInstallResult {
        runtime_dir: runtime_dir.to_string_lossy().to_string(),
        tag: manifest.tag.clone(),
        runtime_version: runtime_comp.version.clone(),
        files_written,
        installed_runtime,
        compatible_with_play,
        play_incompatibility_reason,
        compatible_with_config,
        config_incompatibility_reason,
    })
}

pub async fn install_bundled_runtime<F, G>(
    game_dir: Option<&Path>,
    selected_core_jar: Option<&str>,
    manifest: &EnhancedManifest,
    runtime_asset_url: &str,
    mirror_base_url: Option<&str>,
    allow_update_existing: bool,
    cancel_flag: &AtomicBool,
    is_game_running: G,
    progress_cb: F,
) -> Result<StandaloneRuntimeInstallResult, String>
where
    F: Fn(&UpdaterProgressEvent),
    G: Fn() -> bool,
{
    install_bundled_runtime_with_endpoints_and_exe_dir(
        &crate::runtime::exe_dir(),
        game_dir,
        selected_core_jar,
        manifest,
        runtime_asset_url,
        mirror_base_url,
        allow_update_existing,
        cancel_flag,
        is_game_running,
        &EndpointConfig::official(),
        progress_cb,
    )
    .await
}

// === Independent Launcher Self-Update ===

pub async fn stage_launcher_update_to_path<F>(
    current_exe: &Path,
    manifest: &LauncherManifest,
    asset_url: &str,
    mirror_base_url: Option<&str>,
    cancel_flag: &AtomicBool,
    endpoints: &EndpointConfig,
    progress_cb: F,
) -> Result<(PathBuf, PathBuf), String>
where
    F: Fn(&UpdaterProgressEvent),
{
    validate_launcher_manifest(manifest)?;
    let allow_test_http = endpoints.allows_test_http();
    let (fetch_url, extra_host) =
        rewrite_asset_url_with_mirror(asset_url, mirror_base_url, allow_test_http)?;
    let client = build_http_client(300, extra_host, allow_test_http)?;

    let exe_name = current_exe
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(LAUNCHER_EXE_ASSET);
    let exe_parent = current_exe
        .parent()
        .ok_or_else(|| "Current exe has no parent directory".to_string())?;
    fs::create_dir_all(exe_parent)
        .map_err(|e| format!("Failed creating exe dir {}: {}", exe_parent.display(), e))?;

    let update_tx_id = Uuid::new_v4().to_string();
    let staged_new = exe_parent.join(format!("{}.new.{}", exe_name, update_tx_id));
    let backup_old = exe_parent.join(format!("{}.selfupdate-{}.bak", exe_name, update_tx_id));

    download_verified_file(
        &client,
        &fetch_url,
        &staged_new,
        manifest.size,
        &manifest.sha256,
        cancel_flag,
        "launcher",
        format!("Downloading {} {}", manifest.asset, manifest.tag).as_str(),
        0,
        manifest.size,
        &progress_cb,
    )
    .await?;

    emit_progress(
        &progress_cb,
        "launcher",
        "verifying",
        "Verified launcher binary SHA-256",
        manifest.size,
        manifest.size,
    );

    Ok((staged_new, backup_old))
}

fn ps_single_quote(s: &str) -> String {
    s.replace('\'', "''")
}

#[allow(dead_code)]
pub fn build_windows_self_update_script(
    current_exe: &Path,
    staged_new: &Path,
    backup_old: &Path,
    pid: u32,
) -> String {
    build_windows_self_update_script_with_ready(current_exe, staged_new, backup_old, pid, None)
}

pub fn build_windows_self_update_script_with_ready(
    current_exe: &Path,
    staged_new: &Path,
    backup_old: &Path,
    pid: u32,
    ready_file: Option<&Path>,
) -> String {
    let cur = ps_single_quote(&current_exe.to_string_lossy());
    let work_dir = current_exe
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| ps_single_quote(&p.to_string_lossy()))
        .unwrap_or_else(|| ".".to_string());
    let new = ps_single_quote(&staged_new.to_string_lossy());
    let bak = ps_single_quote(&backup_old.to_string_lossy());
    let backup_name = backup_old
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let cleanup_arg = ps_single_quote(&format!("{}{}", SELF_UPDATE_CLEANUP_ARG_PREFIX, backup_name));
    let ready_stmt = match ready_file {
        Some(rf) => {
            let rf_q = ps_single_quote(&rf.to_string_lossy());
            format!(
                "         $readyFile = '{rf_q}'\n\
                 \x20        Set-Content -LiteralPath '{rf_q}' -Value 'READY' -Encoding Ascii -NoNewline -ErrorAction Stop\n"
            )
        }
        None => "         $readyFile = ''\n".to_string(),
    };

    format!(
        "$ErrorActionPreference = 'Stop'\n\
         $pidToWait = {pid}\n\
         $cur = '{cur}'\n\
         $workDir = '{work_dir}'\n\
         $new = '{new}'\n\
         $bak = '{bak}'\n\
         $cleanupArg = '{cleanup_arg}'\n\
{ready_stmt}\
         for ($i = 0; $i -lt 300; $i++) {{\n\
           if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{ break }}\n\
           Start-Sleep -Milliseconds 100\n\
         }}\n\
         Start-Sleep -Milliseconds 200\n\
         $launched = $false\n\
         for ($attempt = 0; $attempt -lt 25; $attempt++) {{\n\
           $swapSucceeded = $false\n\
           try {{\n\
             if (Test-Path -LiteralPath $cur) {{\n\
               if (Test-Path -LiteralPath $bak) {{ Remove-Item -LiteralPath $bak -Force -ErrorAction Stop }}\n\
               Move-Item -LiteralPath $cur -Destination $bak -Force -ErrorAction Stop\n\
             }}\n\
             Move-Item -LiteralPath $new -Destination $cur -Force -ErrorAction Stop\n\
             $swapSucceeded = $true\n\
             $proc = Start-Process -FilePath $cur -WorkingDirectory $workDir -ArgumentList $cleanupArg -PassThru -ErrorAction Stop\n\
             if ($null -eq $proc) {{ throw 'Start-Process returned null' }}\n\
             for ($w = 0; $w -lt 10; $w++) {{\n\
               Start-Sleep -Milliseconds 150\n\
               if ($proc.HasExited) {{\n\
                 if ($proc.ExitCode -ne 0) {{\n\
                   throw \"Relaunched process exited immediately with code $($proc.ExitCode)\"\n\
                 }}\n\
                 break\n\
               }}\n\
             }}\n\
             $launched = $true\n\
             break\n\
           }} catch {{\n\
             if ((Test-Path -LiteralPath $cur) -and (Test-Path -LiteralPath $bak)) {{\n\
               $failedCur = \"$cur.failed\"\n\
               if (Test-Path -LiteralPath $failedCur) {{ Remove-Item -LiteralPath $failedCur -Force -ErrorAction SilentlyContinue }}\n\
               Move-Item -LiteralPath $cur -Destination $failedCur -Force -ErrorAction SilentlyContinue\n\
             }}\n\
             if ((-not (Test-Path -LiteralPath $cur)) -and (Test-Path -LiteralPath $bak)) {{\n\
               Move-Item -LiteralPath $bak -Destination $cur -Force -ErrorAction SilentlyContinue\n\
             }}\n\
             if ($swapSucceeded) {{ break }}\n\
             Start-Sleep -Milliseconds 200\n\
           }}\n\
         }}\n\
         if (-not $launched) {{\n\
           if ((-not (Test-Path -LiteralPath $cur)) -and (Test-Path -LiteralPath $bak)) {{\n\
             Move-Item -LiteralPath $bak -Destination $cur -Force -ErrorAction SilentlyContinue\n\
           }}\n\
         }}\n\
         if ($readyFile) {{\n\
           Remove-Item -LiteralPath $readyFile -Force -ErrorAction SilentlyContinue\n\
         }}\n"
    )
}

#[cfg(windows)]
fn wait_for_helper_ready(
    child: &mut std::process::Child,
    ready_file: &Path,
    timeout: Duration,
) -> Result<(), String> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if let Ok(content) = fs::read_to_string(ready_file) {
            if content.trim() == "READY" {
                let _ = fs::remove_file(ready_file);
                return Ok(());
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let _ = fs::remove_file(ready_file);
                return Err(format!(
                    "Launcher self-update helper exited prematurely before ready (status: {})",
                    status
                ));
            }
            Ok(None) => {}
            Err(e) => {
                let _ = fs::remove_file(ready_file);
                return Err(format!(
                    "Failed checking launcher self-update helper status: {}",
                    e
                ));
            }
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(ready_file);
            return Err(format!(
                "Timed out waiting for launcher self-update helper readiness after {}ms",
                timeout.as_millis()
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(windows)]
fn spawn_windows_self_update_helper(
    current_exe: &Path,
    staged_new: &Path,
    backup_old: &Path,
    pid: u32,
) -> Result<(), String> {
    let ready_file =
        std::env::temp_dir().join(format!("raja-selfupdate-ready-{}.flag", Uuid::new_v4()));
    let script = build_windows_self_update_script_with_ready(
        current_exe,
        staged_new,
        backup_old,
        pid,
        Some(&ready_file),
    );

    let utf16: Vec<u8> = script
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(&utf16);

    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-WindowStyle",
        "Hidden",
        "-EncodedCommand",
        &encoded,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed spawning launcher self-update helper: {}", e))?;
    wait_for_helper_ready(&mut child, &ready_file, Duration::from_secs(8))?;
    Ok(())
}

#[cfg(not(windows))]
fn spawn_windows_self_update_helper(
    _current_exe: &Path,
    _staged_new: &Path,
    _backup_old: &Path,
    _pid: u32,
) -> Result<(), String> {
    Err("Launcher self-update swap helper is Windows-only".to_string())
}

pub async fn apply_launcher_self_update(
    app: Option<&AppHandle>,
    manifest: &LauncherManifest,
    asset_url: &str,
    mirror_base_url: Option<String>,
    cancel_flag: &AtomicBool,
) -> Result<LauncherSelfUpdateResult, String> {
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Cannot resolve current executable path: {}", e))?;
    let progress_cb = app_progress_emitter(app);
    let (staged_new, backup_old) = stage_launcher_update_to_path(
        &current_exe,
        manifest,
        asset_url,
        mirror_base_url.as_deref(),
        cancel_flag,
        &EndpointConfig::official(),
        &progress_cb,
    )
    .await?;

    if let Err(err) =
        spawn_windows_self_update_helper(&current_exe, &staged_new, &backup_old, std::process::id())
    {
        let _ = fs::remove_file(&staged_new);
        return Err(err);
    }

    emit_progress(
        &progress_cb,
        "launcher",
        "done",
        format!("Restarting into RajaLauncher {}", manifest.tag),
        manifest.size,
        manifest.size,
    );

    Ok(LauncherSelfUpdateResult {
        version: manifest.version.clone(),
        tag: manifest.tag.clone(),
        staged_new_path: staged_new.to_string_lossy().to_string(),
        backup_path: backup_old.to_string_lossy().to_string(),
        relaunch_spawned: true,
    })
}

pub fn parse_self_update_cleanup_arg<I: IntoIterator<Item = String>>(args: I) -> Option<String> {
    let mut iter = args.into_iter();
    let _exe = iter.next();
    for raw in iter {
        if let Some(rest) = raw.trim().strip_prefix(SELF_UPDATE_CLEANUP_ARG_PREFIX) {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

pub fn cleanup_scoped_launcher_backup_in_dir(
    dir: &Path,
    expected_exe_name: &str,
    backup_file_name: &str,
) -> Result<bool, String> {
    if expected_exe_name.is_empty() {
        return Err("Expected executable name is empty".to_string());
    }
    if backup_file_name.is_empty()
        || backup_file_name.contains('/')
        || backup_file_name.contains('\\')
        || backup_file_name.contains(':')
        || backup_file_name.contains("..")
        || backup_file_name.contains('\0')
    {
        return Err(format!(
            "Invalid self-update backup file name '{}'",
            backup_file_name
        ));
    }

    let prefix = format!("{}.selfupdate-", expected_exe_name);
    let tx_id = backup_file_name
        .strip_prefix(&prefix)
        .and_then(|s| s.strip_suffix(".bak"))
        .ok_or_else(|| {
            format!(
                "Backup file name '{}' does not match scoped pattern '{}.selfupdate-<tx_id>.bak'",
                backup_file_name, expected_exe_name
            )
        })?;
    if !is_valid_tx_id(tx_id) {
        return Err(format!(
            "Invalid self-update transaction ID in backup file name '{}'",
            backup_file_name
        ));
    }

    let target = dir.join(backup_file_name);
    match fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!(
            "Failed inspecting self-update backup {}: {}",
            target.display(),
            e
        )),
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.is_file() {
                return Err(format!(
                    "Refusing to remove non-regular or symlink self-update backup {}",
                    target.display()
                ));
            }
            fs::remove_file(&target).map_err(|e| {
                format!(
                    "Failed removing self-update backup {}: {}",
                    target.display(),
                    e
                )
            })?;
            Ok(true)
        }
    }
}

pub fn cleanup_self_update_backup_after_ui_ready(backup_file_name: &str) -> Result<bool, String> {
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Cannot resolve current executable path: {}", e))?;
    let dir = current_exe
        .parent()
        .ok_or_else(|| "Current exe has no parent directory".to_string())?;
    let exe_name = current_exe
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Current exe has no valid file name".to_string())?;
    cleanup_scoped_launcher_backup_in_dir(dir, exe_name, backup_file_name)
}

// === Comprehensive Offline Tests ===

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;
    use std::thread;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn sha256_bytes_hex(bytes: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(bytes);
        h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
    }

    fn build_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zw = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default();
            for (name, data) in entries {
                zw.start_file(*name, opts).unwrap();
                zw.write_all(data).unwrap();
            }
            zw.finish().unwrap();
        }
        cursor.into_inner()
    }

    fn make_entry(path: &str, bytes: &[u8]) -> ManifestFileEntry {
        ManifestFileEntry {
            path: path.to_string(),
            sha256: sha256_bytes_hex(bytes),
            size: bytes.len() as u64,
        }
    }

    fn spawn_mock_http_server(
        routes: HashMap<String, (u16, String, Vec<u8>)>,
        chunked_delay_ms: u64,
    ) -> (String, Arc<AtomicUsize>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hit_count = Arc::new(AtomicUsize::new(0));
        let hit_clone = hit_count.clone();
        listener.set_nonblocking(false).unwrap();

        let handle = thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request_line = String::new();
                if reader.read_line(&mut request_line).is_err() {
                    continue;
                }
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
                        break;
                    }
                }
                let path = request_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_string();
                if path == "/__stop__" {
                    let mut s = stream;
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                    break;
                }
                hit_clone.fetch_add(1, AtomicOrdering::SeqCst);
                let mut s = stream;
                if let Some((status, ctype, body)) = routes.get(&path) {
                    let header = format!(
                        "HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        status,
                        ctype,
                        body.len()
                    );
                    let _ = s.write_all(header.as_bytes());
                    if chunked_delay_ms > 0 && body.len() > 4 {
                        let mid = body.len() / 2;
                        let _ = s.write_all(&body[..mid]);
                        let _ = s.flush();
                        thread::sleep(Duration::from_millis(chunked_delay_ms));
                        let _ = s.write_all(&body[mid..]);
                    } else {
                        let _ = s.write_all(body);
                    }
                    let _ = s.flush();
                } else {
                    let _ = s.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found",
                    );
                }
            }
        });

        (format!("http://127.0.0.1:{}", addr.port()), hit_count, handle)
    }

    fn stop_mock_server(base_url: &str, handle: thread::JoinHandle<()>) {
        let addr = base_url.strip_prefix("http://").unwrap();
        if let Ok(mut s) = std::net::TcpStream::connect(addr) {
            let _ = s.write_all(b"GET /__stop__ HTTP/1.1\r\nHost: localhost\r\n\r\n");
        }
        let _ = handle.join();
    }

    fn finalize_test_component(mut comp: EnhancedComponentManifest) -> EnhancedComponentManifest {
        let fl = compute_component_file_list_sha256(&comp);
        comp.version = fl[..12].to_string();
        comp.file_list_sha256 = Some(fl);
        comp
    }

    fn build_synthetic_release_routes(
        base_url: &str,
        tag: &str,
        build_id: u64,
        game_version: &str,
        core_files: &[(&str, &[u8])],
        deps_seeds: &[(&str, &[u8])],
        deps_files: &[(&str, &[u8])],
        runtime_files: &[(&str, &[u8])],
        ensure_dirs: Vec<String>,
        _core_ver: &str,
        _deps_ver: &str,
        runtime_ver: &str,
    ) -> (EnhancedManifest, EnhancedAssetUrls, HashMap<String, (u16, String, Vec<u8>)>) {
        let core_zip = build_zip_bytes(core_files);
        let mut deps_zip_entries = Vec::new();
        deps_zip_entries.extend_from_slice(deps_files);
        deps_zip_entries.extend_from_slice(deps_seeds);
        let deps_zip = build_zip_bytes(&deps_zip_entries);
        let runtime_zip = build_zip_bytes(runtime_files);

        let core_jar_path = core_files
            .iter()
            .map(|(p, _)| *p)
            .find(|p| p.starts_with("lib/beatoraja") && p.ends_with(".jar"))
            .map(|p| p.to_string());

        let core_comp = finalize_test_component(EnhancedComponentManifest {
            version: String::new(),
            asset: format!("beatoraja-enhanced-core-{}.zip", tag),
            size: core_zip.len() as u64,
            sha256: sha256_bytes_hex(&core_zip),
            file_list_sha256: None,
            core_jar_path,
            java_major: None,
            managed_files: core_files.iter().map(|(p, b)| make_entry(p, b)).collect(),
            seed_files: vec![],
            preserve_paths: vec![],
            ensure_dirs: vec![],
        });
        let deps_comp = finalize_test_component(EnhancedComponentManifest {
            version: String::new(),
            asset: format!("beatoraja-enhanced-deps-{}.zip", tag),
            size: deps_zip.len() as u64,
            sha256: sha256_bytes_hex(&deps_zip),
            file_list_sha256: None,
            core_jar_path: None,
            java_major: None,
            managed_files: deps_files.iter().map(|(p, b)| make_entry(p, b)).collect(),
            seed_files: deps_seeds.iter().map(|(p, b)| make_entry(p, b)).collect(),
            preserve_paths: vec![],
            ensure_dirs: vec![],
        });
        let runtime_comp = finalize_test_component(EnhancedComponentManifest {
            version: String::new(),
            asset: format!("beatoraja-enhanced-runtime-{}.zip", tag),
            size: runtime_zip.len() as u64,
            sha256: sha256_bytes_hex(&runtime_zip),
            file_list_sha256: None,
            core_jar_path: None,
            java_major: crate::runtime::parse_java_major_version(runtime_ver),
            managed_files: runtime_files.iter().map(|(p, b)| make_entry(p, b)).collect(),
            seed_files: vec![],
            preserve_paths: CLIENT_PRESERVE_PATHS.iter().map(|s| s.to_string()).collect(),
            ensure_dirs: vec![],
        });

        let manifest = EnhancedManifest {
            schema_version: 1,
            channel: ENHANCED_CHANNEL.to_string(),
            repo: ENHANCED_REPO.to_string(),
            platform: PLATFORM_WIN_X64.to_string(),
            tag: tag.to_string(),
            build_id,
            game_version: game_version.to_string(),
            commit_sha: "a".repeat(40),
            published_at: "2026-12-16T00:00:00Z".to_string(),
            min_launcher_version: "0.2.0".to_string(),
            components: EnhancedComponents {
                core: core_comp,
                deps: deps_comp,
                runtime: runtime_comp,
            },
            protected_paths: CLIENT_PROTECTED_PATHS.iter().map(|s| s.to_string()).collect(),
            ensure_dirs,
            notes: Some("test release".to_string()),
        };

        let core_path = format!("/assets/{}", manifest.components.core.asset);
        let deps_path = format!("/assets/{}", manifest.components.deps.asset);
        let runtime_path = format!("/assets/{}", manifest.components.runtime.asset);
        let manifest_path = format!("/assets/{}/enhanced-manifest.json", tag);

        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        let releases_json = serde_json::json!([{
            "tag_name": tag,
            "draft": false,
            "prerelease": false,
            "body": "release notes",
            "html_url": format!("{}/releases/{}", base_url, tag),
            "assets": [
                {
                    "name": ENHANCED_MANIFEST_ASSET,
                    "browser_download_url": format!("{}{}", base_url, manifest_path),
                    "size": manifest_bytes.len() as u64
                },
                {
                    "name": manifest.components.core.asset,
                    "browser_download_url": format!("{}{}", base_url, core_path),
                    "size": core_zip.len() as u64
                },
                {
                    "name": manifest.components.deps.asset,
                    "browser_download_url": format!("{}{}", base_url, deps_path),
                    "size": deps_zip.len() as u64
                },
                {
                    "name": manifest.components.runtime.asset,
                    "browser_download_url": format!("{}{}", base_url, runtime_path),
                    "size": runtime_zip.len() as u64
                }
            ]
        }]);

        let mut routes = HashMap::new();
        routes.insert(
            format!("/repos/{}/releases?per_page=20", ENHANCED_REPO),
            (
                200,
                "application/json".to_string(),
                serde_json::to_vec(&releases_json).unwrap(),
            ),
        );
        routes.insert(
            manifest_path,
            (200, "application/json".to_string(), manifest_bytes),
        );
        routes.insert(core_path, (200, "application/zip".to_string(), core_zip));
        routes.insert(deps_path, (200, "application/zip".to_string(), deps_zip));
        routes.insert(
            runtime_path,
            (200, "application/zip".to_string(), runtime_zip),
        );

        let asset_urls = EnhancedAssetUrls {
            core: format!("{}/assets/{}", base_url, manifest.components.core.asset),
            deps: format!("{}/assets/{}", base_url, manifest.components.deps.asset),
            runtime: format!("{}/assets/{}", base_url, manifest.components.runtime.asset),
        };

        (manifest, asset_urls, routes)
    }

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Runtime::new().unwrap().block_on(f)
    }

    #[test]
    fn scenario_1_empty_dir_fresh_install_and_instance_defaults() {
        block_on(async {
        let tmp = std::env::temp_dir().join(format!("raja-upd-s1-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let jar_bytes = b"CORE_JAR_V1";
        let dep_bytes = b"DEP_LIB_V1";
        let rt_bytes = b"JAVA_EXE_V1";
        let font_bytes = b"FONT_TTF";
        let folder_bytes = b"{\"folders\":[]}";
        let license_bytes = b"GPL-3.0";
        let readme_bytes = b"# beatoraja Enhanced";
        let manual_bytes = b"<html>manual</html>";

        let core_files = [("lib/beatoraja-0.9.0.jar", &jar_bytes[..])];
        let core_seeds = [
            ("font/VL-Gothic-Regular.ttf", &font_bytes[..]),
            ("folder/default.json", &folder_bytes[..]),
            ("LICENSE", &license_bytes[..]),
            ("README.md", &readme_bytes[..]),
            ("manual/index.html", &manual_bytes[..]),
        ];
        let deps_files = [("lib/gdx-1.12.jar", &dep_bytes[..])];
        let runtime_files = [("runtime/bin/java.exe", &rt_bytes[..])];
        let ensure_dirs = vec![
            "table".to_string(),
            "skin".to_string(),
            "folder".to_string(),
            "ir".to_string(),
            "mod".to_string(),
        ];

        let (base_url2, manifest, asset_urls, _, handle2) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b10",
                    10,
                    "0.9.0",
                    &core_files,
                    &core_seeds,
                    &deps_files,
                    &runtime_files,
                    ensure_dirs,
                    "0.9.0-b10",
                    "1.0.0",
                    "21.0.5",
                )
            },
            0,
        );

        let endpoints = EndpointConfig {
            api_base_url: base_url2.clone(),
            allow_insecure_http_for_tests: true,
        };

        let checked = check_enhanced_update_with_endpoints(Some(&tmp), false, &endpoints)
            .await
            .unwrap();
        assert!(checked.update_available);
        assert_eq!(checked.manifest.build_id, 10);

        let plan = plan_enhanced_install_or_update(&tmp, &manifest).unwrap();
        assert_eq!(plan.mode, "fresh_install");
        assert_eq!(plan.components_to_download, vec!["core", "deps", "runtime"]);

        let mut data = LauncherData::default();
        let cancel = AtomicBool::new(false);
        let res = apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &manifest,
            &asset_urls,
            ApplyEnhancedOptions {
                allow_in_place_adopt: false,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: Some("Enhanced".to_string()),
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &endpoints,
            |_| {},
        )
        .await
        .unwrap();

        stop_mock_server(&base_url2, handle2);

        assert_eq!(res.mode, "fresh_install");
        assert!(tmp.join("font/VL-Gothic-Regular.ttf").is_file());
        assert!(tmp.join("folder/default.json").is_file());
        assert!(tmp.join("LICENSE").is_file());
        assert!(tmp.join("README.md").is_file());
        assert!(tmp.join("manual/index.html").is_file());
        assert!(tmp.join("table").is_dir());
        assert!(tmp.join("skin").is_dir());
        assert!(tmp.join("ir").is_dir());
        assert!(tmp.join("mod").is_dir());
        assert!(tmp.join(STATE_FILE).is_file());
        assert!(!tmp.join(TX_FILE).exists());

        // Verify seedFiles NEVER end up in managedFiles
        assert!(res
            .installed_state
            .components
            .core
            .managed_files
            .iter()
            .chain(res.installed_state.components.deps.managed_files.iter())
            .all(|m| !m.path.contains("LICENSE")
                && m.path != "README.md"
                && !m.path.starts_with("manual/")
                && !m.path.starts_with("font/")));

        assert_eq!(
            res.instance.selected_core_jar.as_deref(),
            Some("lib/beatoraja-0.9.0.jar")
        );
        assert_eq!(res.instance.runtime_mode, "bundled");
        assert_eq!(res.instance.jvm_max_mem_mb, 4096);
        assert_eq!(res.instance.gc_preset, "auto-zgc");

        let _ = fs::remove_dir_all(&tmp);
        });
    }
    fn run_mock_server_with_routes(
        routes: HashMap<String, (u16, String, Vec<u8>)>,
        chunk_delay_ms: u64,
    ) -> (String, Arc<AtomicUsize>, thread::JoinHandle<()>) {
        spawn_mock_http_server(routes, chunk_delay_ms)
    }

    fn build_routes_for_server(
        routes_builder: impl FnOnce(&str) -> (EnhancedManifest, EnhancedAssetUrls, HashMap<String, (u16, String, Vec<u8>)>),
        chunk_delay_ms: u64,
    ) -> (
        String,
        EnhancedManifest,
        EnhancedAssetUrls,
        Arc<AtomicUsize>,
        thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://127.0.0.1:{}", addr.port());
        let (manifest, asset_urls, routes) = routes_builder(&base_url);
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();

        let handle = thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req = String::new();
                if reader.read_line(&mut req).is_err() {
                    continue;
                }
                loop {
                    let mut l = String::new();
                    if reader.read_line(&mut l).is_err() || l.trim().is_empty() {
                        break;
                    }
                }
                let p = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                if p == "/__stop__" {
                    break;
                }
                hits_clone.fetch_add(1, AtomicOrdering::SeqCst);
                let mut s = stream;
                if let Some((code, ct, body)) = routes.get(&p) {
                    let hdr = format!(
                        "HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        code,
                        ct,
                        body.len()
                    );
                    let _ = s.write_all(hdr.as_bytes());
                    if chunk_delay_ms > 0 && body.len() > 8 {
                        for chunk in body.chunks(std::cmp::max(1, body.len() / 6)) {
                            let _ = s.write_all(chunk);
                            let _ = s.flush();
                            thread::sleep(Duration::from_millis(chunk_delay_ms));
                        }
                    } else {
                        let _ = s.write_all(body);
                    }
                } else {
                    let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                }
            }
        });

        (base_url, manifest, asset_urls, hits, handle)
    }

    #[test]
    fn scenario_2_same_filename_core_update_downloads_only_core_and_preserves_seed_files() {
        block_on(async {
        let tmp = std::env::temp_dir().join(format!("raja-upd-s2-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let jar_v1 = b"CORE_JAR_BUILD_1";
        let jar_v2 = b"CORE_JAR_BUILD_2";
        let dep_v1 = b"DEP_V1";
        let rt_v1 = b"RT_V1";
        let seed_v1 = b"DEFAULT_SEED_FOLDER";
        let seed_readme_v1 = b"DEFAULT_SEED_README";
        let seed_manual_v1 = b"DEFAULT_SEED_MANUAL";
        let user_edited_seed = b"USER_EDITED_FOLDER_JSON";

        // V1 install
        let (base1, m1, urls1, _, srv1) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b1",
                    1,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", jar_v1)],
                    &[
                        ("folder/default.json", seed_v1),
                        ("README.md", seed_readme_v1),
                        ("manual/index.html", seed_manual_v1),
                    ],
                    &[("lib/deps.jar", dep_v1)],
                    &[("runtime/bin/java.exe", rt_v1)],
                    vec!["folder".to_string()],
                    "0.9.0-b1",
                    "1.0.0",
                    "21.0.5",
                )
            },
            0,
        );
        let mut data = LauncherData::default();
        let cancel = AtomicBool::new(false);
        let ep1 = EndpointConfig {
            api_base_url: base1.clone(),
            allow_insecure_http_for_tests: true,
        };
        apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m1,
            &urls1,
            ApplyEnhancedOptions {
                allow_in_place_adopt: false,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: None,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep1,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base1, srv1);

        // User edits seedFiles
        fs::write(tmp.join("folder/default.json"), user_edited_seed).unwrap();
        let user_readme = b"USER_CUSTOM_README";
        let user_manual = b"USER_CUSTOM_MANUAL";
        fs::write(tmp.join("README.md"), user_readme).unwrap();
        fs::create_dir_all(tmp.join("manual")).unwrap();
        fs::write(tmp.join("manual/index.html"), user_manual).unwrap();

        // V2 core-only update (same jar filename, deps unchanged!)
        let (base2, m2, urls2, hits2, srv2) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b2",
                    2,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", jar_v2)],
                    &[
                        ("folder/default.json", seed_v1),
                        ("README.md", seed_readme_v1),
                        ("manual/index.html", seed_manual_v1),
                    ],
                    &[("lib/deps.jar", dep_v1)],
                    &[("runtime/bin/java.exe", rt_v1)],
                    vec!["folder".to_string()],
                    "0.9.0-b2",
                    "1.0.0",
                    "21.0.5",
                )
            },
            0,
        );
        let ep2 = EndpointConfig {
            api_base_url: base2.clone(),
            allow_insecure_http_for_tests: true,
        };
        let plan = plan_enhanced_install_or_update(&tmp, &m2).unwrap();
        assert_eq!(plan.mode, "upgrade");
        assert_eq!(plan.components_to_download, vec!["core"]);
        assert_eq!(
            plan.seed_files_preserved,
            vec!["folder/default.json", "README.md", "manual/index.html"]
        );

        let res2 = apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m2,
            &urls2,
            ApplyEnhancedOptions {
                allow_in_place_adopt: false,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: None,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep2,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base2, srv2);

        assert_eq!(res2.components_downloaded, vec!["core"]);
        assert_eq!(hits2.load(AtomicOrdering::SeqCst), 1); // Only core.zip downloaded
        assert_eq!(fs::read(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap(), jar_v2);
        assert_eq!(fs::read(tmp.join("folder/default.json")).unwrap(), user_edited_seed);
        assert_eq!(fs::read(tmp.join("README.md")).unwrap(), user_readme);
        assert_eq!(fs::read(tmp.join("manual/index.html")).unwrap(), user_manual);

        let _ = fs::remove_dir_all(&tmp);
        });
    }

    #[test]
    fn scenario_3_runtime_only_update_preserves_everything_and_docs() {
        block_on(async {
        let tmp = std::env::temp_dir().join(format!("raja-upd-s3-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp.join("runtime/everything")).unwrap();
        fs::write(tmp.join("runtime/everything/Everything.exe"), b"EVERYTHING_BIN").unwrap();
        fs::write(tmp.join("runtime/LICENSE"), b"USER_RUNTIME_LICENSE").unwrap();
        fs::write(tmp.join("runtime/readme.txt"), b"USER_RUNTIME_README").unwrap();

        let jar_v1 = b"CORE_1";
        let dep_v1 = b"DEP_1";
        let rt_v1 = b"JAVA_21_0_4";
        let rt_v2 = b"JAVA_21_0_5";

        let (base1, m1, urls1, _, srv1) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b1",
                    1,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", jar_v1)],
                    &[],
                    &[("lib/deps.jar", dep_v1)],
                    &[("runtime/bin/java.exe", rt_v1)],
                    vec![],
                    "0.9.0-b1",
                    "1.0.0",
                    "21.0.4",
                )
            },
            0,
        );
        let mut data = LauncherData::default();
        let cancel = AtomicBool::new(false);
        let ep1 = EndpointConfig {
            api_base_url: base1.clone(),
            allow_insecure_http_for_tests: true,
        };
        apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m1,
            &urls1,
            ApplyEnhancedOptions {
                allow_in_place_adopt: false,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: None,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep1,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base1, srv1);

        let (base2, m2, urls2, hits2, srv2) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b2",
                    2,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", jar_v1)],
                    &[],
                    &[("lib/deps.jar", dep_v1)],
                    &[("runtime/bin/java.exe", rt_v2)],
                    vec![],
                    "0.9.0-b1",
                    "1.0.0",
                    "21.0.5",
                )
            },
            0,
        );
        let ep2 = EndpointConfig {
            api_base_url: base2.clone(),
            allow_insecure_http_for_tests: true,
        };
        let res2 = apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m2,
            &urls2,
            ApplyEnhancedOptions {
                allow_in_place_adopt: false,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: None,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep2,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base2, srv2);

        assert_eq!(res2.components_downloaded, vec!["runtime"]);
        assert_eq!(hits2.load(AtomicOrdering::SeqCst), 1);
        assert_eq!(fs::read(tmp.join("runtime/bin/java.exe")).unwrap(), rt_v2);
        assert_eq!(
            fs::read(tmp.join("runtime/everything/Everything.exe")).unwrap(),
            b"EVERYTHING_BIN"
        );
        assert_eq!(
            fs::read(tmp.join("runtime/LICENSE")).unwrap(),
            b"USER_RUNTIME_LICENSE"
        );
        assert_eq!(
            fs::read(tmp.join("runtime/readme.txt")).unwrap(),
            b"USER_RUNTIME_README"
        );

        let _ = fs::remove_dir_all(&tmp);
        });
    }

    #[test]
    fn scenario_4_deps_update_adds_new_removes_deprecated_keeps_custom_and_legacy_cores() {
        block_on(async {
        let tmp = std::env::temp_dir().join(format!("raja-upd-s4-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();
        fs::write(tmp.join("lib/user-custom.jar"), b"USER_CUSTOM_LIB").unwrap();
        fs::write(tmp.join("beatoraja.jar"), b"LEGACY_STOCK_CORE").unwrap();

        let jar_v1 = b"CORE_1";
        let old_dep = b"OLD_DEP_JAR";
        let keep_dep = b"KEEP_DEP_JAR";
        let new_dep = b"NEW_DEP_JAR";
        let rt_v1 = b"RT_1";

        let (base1, m1, urls1, _, srv1) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b1",
                    1,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", jar_v1)],
                    &[],
                    &[
                        ("lib/old-dep.jar", old_dep),
                        ("lib/keep-dep.jar", keep_dep),
                    ],
                    &[("runtime/bin/java.exe", rt_v1)],
                    vec![],
                    "0.9.0-b1",
                    "1.0.0",
                    "21.0.5",
                )
            },
            0,
        );
        let mut data = LauncherData::default();
        let cancel = AtomicBool::new(false);
        let ep1 = EndpointConfig {
            api_base_url: base1.clone(),
            allow_insecure_http_for_tests: true,
        };
        apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m1,
            &urls1,
            ApplyEnhancedOptions {
                allow_in_place_adopt: false,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: None,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep1,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base1, srv1);

        let (base2, m2, urls2, _, srv2) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b2",
                    2,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", jar_v1)],
                    &[],
                    &[
                        ("lib/keep-dep.jar", keep_dep),
                        ("lib/new-dep.jar", new_dep),
                    ],
                    &[("runtime/bin/java.exe", rt_v1)],
                    vec![],
                    "0.9.0-b1",
                    "1.0.1",
                    "21.0.5",
                )
            },
            0,
        );
        let ep2 = EndpointConfig {
            api_base_url: base2.clone(),
            allow_insecure_http_for_tests: true,
        };
        let plan = plan_enhanced_install_or_update(&tmp, &m2).unwrap();
        assert_eq!(plan.files_to_delete, vec!["lib/old-dep.jar"]);
        assert_eq!(plan.files_to_create, vec!["lib/new-dep.jar"]);

        let res2 = apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m2,
            &urls2,
            ApplyEnhancedOptions {
                allow_in_place_adopt: false,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: None,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep2,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base2, srv2);

        assert_eq!(res2.components_downloaded, vec!["deps"]);
        assert!(!tmp.join("lib/old-dep.jar").exists());
        assert_eq!(fs::read(tmp.join("lib/new-dep.jar")).unwrap(), new_dep);
        assert_eq!(fs::read(tmp.join("lib/user-custom.jar")).unwrap(), b"USER_CUSTOM_LIB");
        assert_eq!(fs::read(tmp.join("beatoraja.jar")).unwrap(), b"LEGACY_STOCK_CORE");

        let _ = fs::remove_dir_all(&tmp);
        });
    }

    #[test]
    fn scenario_5_mixed_dir_adoption_blocks_silent_overwrite_then_adopts_and_rolls_back() {
        block_on(async {
        let tmp = std::env::temp_dir().join(format!("raja-upd-s5-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();
        fs::create_dir_all(tmp.join("runtime/everything")).unwrap();
        let old_desout_jar = b"OLD_MIXED_CORE_JAR";
        fs::write(tmp.join("lib/beatoraja-0.9.0.jar"), old_desout_jar).unwrap();
        fs::write(tmp.join("config_sys.json"), b"{\"audio\":1}").unwrap();
        fs::write(tmp.join("runtime/everything/Everything.exe"), b"EV_BIN").unwrap();
        // Write a minimal legacy core JAR so preservedLegacyCores sees it
        let legacy_zip = build_zip_bytes(&[("bms/player/beatoraja/MainLoader.class", b"CLASS")]);
        fs::write(tmp.join("beatoraja.jar"), &legacy_zip).unwrap();

        let new_core = b"NEW_ENHANCED_CORE";
        let new_dep = b"NEW_ENHANCED_DEP";
        let new_rt = b"NEW_ENHANCED_RT";

        let (base, m, urls, _, srv) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b5",
                    5,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", new_core)],
                    &[],
                    &[("lib/new-dep.jar", new_dep)],
                    &[("runtime/bin/java.exe", new_rt)],
                    vec![],
                    "0.9.0-b5",
                    "1.0.0",
                    "21.0.5",
                )
            },
            0,
        );
        let ep = EndpointConfig {
            api_base_url: base.clone(),
            allow_insecure_http_for_tests: true,
        };

        let plan = plan_enhanced_install_or_update(&tmp, &m).unwrap();
        assert_eq!(plan.mode, "first_adoption_needs_confirm");
        assert_eq!(plan.conflicts.len(), 1);
        assert_eq!(plan.conflicts[0].path, "lib/beatoraja-0.9.0.jar");
        assert_eq!(plan.preserved_legacy_cores, vec!["beatoraja.jar"]);

        let mut data = LauncherData::default();
        let cancel = AtomicBool::new(false);

        // Silent overwrite must fail closed
        let blocked = apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m,
            &urls,
            ApplyEnhancedOptions {
                allow_in_place_adopt: false,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: None,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep,
            |_| {},
        )
        .await;
        assert!(blocked.is_err());
        assert_eq!(fs::read(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap(), old_desout_jar);
        assert!(!tmp.join(STATE_FILE).exists());

        // Explicit confirm adopts cleanly
        let applied = apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m,
            &urls,
            ApplyEnhancedOptions {
                allow_in_place_adopt: true,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: None,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base, srv);

        assert!(applied.rollback_available);
        assert_eq!(fs::read(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap(), new_core);
        assert_eq!(fs::read(tmp.join("lib/new-dep.jar")).unwrap(), new_dep);
        assert!(tmp.join(STATE_FILE).is_file());

        // Rollback restores byte-for-byte & removes first-adoption state
        let rb = rollback_last_enhanced_update(&tmp).unwrap();
        assert_eq!(rb.restored_files, 1);
        assert!(rb.removed_state);
        assert_eq!(fs::read(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap(), old_desout_jar);
        assert!(!tmp.join("lib/new-dep.jar").exists());
        assert!(!tmp.join(STATE_FILE).exists());
        assert_eq!(fs::read(tmp.join("config_sys.json")).unwrap(), b"{\"audio\":1}");
        assert_eq!(fs::read(tmp.join("beatoraja.jar")).unwrap(), legacy_zip);

        let _ = fs::remove_dir_all(&tmp);
        });
    }

    #[test]
    fn scenario_6_corrupt_sha_zip_slip_symlink_extra_missing_reserved_duplicate_and_downgrade_fail_closed() {
        block_on(async {
        let tmp = std::env::temp_dir().join(format!("raja-upd-s6-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        // 6a. Windows reserved device names & invalid paths
        assert!(validate_rel_path("CON").is_err());
        assert!(validate_rel_path("lib/NUL.jar").is_err());
        assert!(validate_rel_path("lib/com1.txt").is_err());
        assert!(validate_rel_path("../escape.jar").is_err());
        assert!(validate_rel_path("a\\b.jar").is_err());
        assert!(validate_rel_path("C:foo.jar").is_err());
        assert!(validate_rel_path("foo ").is_err());
        assert!(validate_rel_path("foo.").is_err());

        // 6b. Duplicate path across components (case-insensitive)
        let dup_manifest = EnhancedManifest {
            schema_version: 1,
            channel: ENHANCED_CHANNEL.to_string(),
            repo: ENHANCED_REPO.to_string(),
            platform: PLATFORM_WIN_X64.to_string(),
            tag: "enhanced-v0.9.0-b1".to_string(),
            build_id: 1,
            game_version: "0.9.0".to_string(),
            commit_sha: "b".repeat(40),
            published_at: "2026-12-16T00:00:00Z".to_string(),
            min_launcher_version: "0.2.0".to_string(),
            components: EnhancedComponents {
                core: finalize_test_component(EnhancedComponentManifest {
                    version: String::new(),
                    asset: "core.zip".to_string(),
                    size: 10,
                    sha256: "0".repeat(64),
                    file_list_sha256: None,
                    core_jar_path: Some("lib/beatoraja-0.9.0.jar".to_string()),
                    java_major: None,
                    managed_files: vec![make_entry("lib/beatoraja-0.9.0.jar", b"1")],
                    seed_files: vec![],
                    preserve_paths: vec![],
                    ensure_dirs: vec![],
                }),
                deps: finalize_test_component(EnhancedComponentManifest {
                    version: String::new(),
                    asset: "deps.zip".to_string(),
                    size: 10,
                    sha256: "0".repeat(64),
                    file_list_sha256: None,
                    core_jar_path: None,
            java_major: None,
                    managed_files: vec![make_entry("lib/BEATORAJA-0.9.0.JAR", b"1")],
                    seed_files: vec![],
                    preserve_paths: vec![],
                    ensure_dirs: vec![],
                }),
                runtime: finalize_test_component(EnhancedComponentManifest {
                    version: String::new(),
                    asset: "rt.zip".to_string(),
                    size: 10,
                    sha256: "0".repeat(64),
                    file_list_sha256: None,
                    core_jar_path: None,
            java_major: None,
                    managed_files: vec![],
                    seed_files: vec![],
                    preserve_paths: vec![],
                    ensure_dirs: vec![],
                }),
            },
            protected_paths: vec![],
            ensure_dirs: vec![],
            notes: None,
        };
        assert!(validate_enhanced_manifest(&dup_manifest).is_err());

        // 6c. Zip-Slip, symlink, extra entry, missing entry
        let extract_dir = tmp.join("extract");
        fs::create_dir_all(&extract_dir).unwrap();
        let cancel = AtomicBool::new(false);

        let zip_slip_bytes = build_zip_bytes(&[("../evil.txt", b"EVIL")]);
        let zip_slip_path = tmp.join("slip.zip");
        fs::write(&zip_slip_path, &zip_slip_bytes).unwrap();
        let comp_slip = EnhancedComponentManifest {
            version: "1".to_string(),
            asset: "slip.zip".to_string(),
            size: zip_slip_bytes.len() as u64,
            sha256: sha256_bytes_hex(&zip_slip_bytes),
            file_list_sha256: None,
            core_jar_path: None,
            java_major: None,
            managed_files: vec![],
            seed_files: vec![],
            preserve_paths: vec![],
            ensure_dirs: vec![],
        };
        assert!(verify_and_extract_component_zip(&zip_slip_path, &comp_slip, &extract_dir, &cancel).is_err());

        // Symlink entry in ZIP
        let sym_zip_path = tmp.join("sym.zip");
        {
            let f = File::create(&sym_zip_path).unwrap();
            let mut zw = ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            zw.add_symlink("lib/link.jar", "target", opts).unwrap();
            zw.finish().unwrap();
        }
        let sym_comp = EnhancedComponentManifest {
            version: "1".to_string(),
            asset: "sym.zip".to_string(),
            size: 1,
            sha256: "0".repeat(64),
            file_list_sha256: None,
            core_jar_path: None,
            java_major: None,
            managed_files: vec![make_entry("lib/link.jar", b"target")],
            seed_files: vec![],
            preserve_paths: vec![],
            ensure_dirs: vec![],
        };
        assert!(verify_and_extract_component_zip(&sym_zip_path, &sym_comp, &extract_dir, &cancel).is_err());

        // Extra entry & missing entry
        let extra_zip = build_zip_bytes(&[("lib/a.jar", b"A"), ("lib/extra.jar", b"X")]);
        let extra_path = tmp.join("extra.zip");
        fs::write(&extra_path, &extra_zip).unwrap();
        let extra_comp = EnhancedComponentManifest {
            version: "1".to_string(),
            asset: "extra.zip".to_string(),
            size: extra_zip.len() as u64,
            sha256: sha256_bytes_hex(&extra_zip),
            file_list_sha256: None,
            core_jar_path: None,
            java_major: None,
            managed_files: vec![make_entry("lib/a.jar", b"A")],
            seed_files: vec![],
            preserve_paths: vec![],
            ensure_dirs: vec![],
        };
        assert!(verify_and_extract_component_zip(&extra_path, &extra_comp, &extract_dir, &cancel).is_err());

        let missing_zip = build_zip_bytes(&[("lib/a.jar", b"A")]);
        let missing_path = tmp.join("missing.zip");
        fs::write(&missing_path, &missing_zip).unwrap();
        let missing_comp = EnhancedComponentManifest {
            version: "1".to_string(),
            asset: "missing.zip".to_string(),
            size: missing_zip.len() as u64,
            sha256: sha256_bytes_hex(&missing_zip),
            file_list_sha256: None,
            core_jar_path: None,
            java_major: None,
            managed_files: vec![make_entry("lib/a.jar", b"A"), make_entry("lib/b.jar", b"B")],
            seed_files: vec![],
            preserve_paths: vec![],
            ensure_dirs: vec![],
        };
        assert!(verify_and_extract_component_zip(&missing_path, &missing_comp, &extract_dir, &cancel).is_err());

        // 6d. Corrupt ZIP download SHA-256 fails closed
        let (base, mut m_bad, urls, _, srv) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b1",
                    1,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", b"GOOD")],
                    &[],
                    &[],
                    &[],
                    vec![],
                    "0.9.0-b1",
                    "1.0.0",
                    "21.0.5",
                )
            },
            0,
        );
        m_bad.components.core.sha256 = "f".repeat(64);
        let ep = EndpointConfig {
            api_base_url: base.clone(),
            allow_insecure_http_for_tests: true,
        };
        let mut data = LauncherData::default();
        let bad_res = apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m_bad,
            &urls,
            ApplyEnhancedOptions {
                allow_in_place_adopt: false,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: None,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep,
            |_| {},
        )
        .await;
        stop_mock_server(&base, srv);
        assert!(bad_res.is_err());

        // 6e. buildId downgrade blocked
        let state = InstalledEnhancedState {
            schema_version: 1,
            build_id: 99,
            game_version: "0.9.0".to_string(),
            tag: "enhanced-v0.9.0-b99".to_string(),
            commit_sha: "c".repeat(40),
            installed_at: "2026-12-16T00:00:00Z".to_string(),
            components: InstalledEnhancedComponents {
                core: InstalledComponentState {
                    version: "1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![],
                },
                deps: InstalledComponentState {
                    version: "1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![],
                },
                runtime: InstalledComponentState {
                    version: "1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![],
                },
            },
        };
        write_json_atomic(&tmp.join(STATE_FILE), &state).unwrap();
        let (base_dg, m_dg, _, _, srv_dg) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b10",
                    10,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", b"OLD")],
                    &[],
                    &[],
                    &[],
                    vec![],
                    "0.9.0-b10",
                    "1.0.0",
                    "21.0.5",
                )
            },
            0,
        );
        stop_mock_server(&base_dg, srv_dg);
        let plan_dg = plan_enhanced_install_or_update(&tmp, &m_dg).unwrap();
        assert!(plan_dg.downgrade_blocked);

        let _ = fs::remove_dir_all(&tmp);
        });
    }

    #[test]
    fn scenario_7_download_cancel_and_windows_file_lock_abort_preserving_previous() {
        block_on(async {
        let tmp = std::env::temp_dir().join(format!("raja-upd-s7-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let v1_jar = b"V1_JAR_CONTENT";
        let (base1, m1, urls1, _, srv1) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b1",
                    1,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", v1_jar)],
                    &[],
                    &[],
                    &[],
                    vec![],
                    "0.9.0-b1",
                    "1.0.0",
                    "21.0.5",
                )
            },
            0,
        );
        let mut data = LauncherData::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let ep1 = EndpointConfig {
            api_base_url: base1.clone(),
            allow_insecure_http_for_tests: true,
        };
        apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m1,
            &urls1,
            ApplyEnhancedOptions {
                allow_in_place_adopt: false,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: None,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep1,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base1, srv1);

        // 7a. Cancel mid-download
        let big_payload = vec![b'Z'; 64 * 1024];
        let (base2, m2, urls2, _, srv2) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b2",
                    2,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", &big_payload)],
                    &[],
                    &[],
                    &[],
                    vec![],
                    "0.9.0-b2",
                    "1.0.0",
                    "21.0.5",
                )
            },
            25,
        );
        let ep2 = EndpointConfig {
            api_base_url: base2.clone(),
            allow_insecure_http_for_tests: true,
        };
        let cancel_trigger = cancel.clone();
        let cancel_res = apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m2,
            &urls2,
            ApplyEnhancedOptions {
                allow_in_place_adopt: false,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: None,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep2,
            |evt| {
                if evt.stage == "downloading" {
                    cancel_trigger.store(true, AtomicOrdering::SeqCst);
                }
            },
        )
        .await;
        stop_mock_server(&base2, srv2);
        assert!(cancel_res.is_err());
        assert_eq!(fs::read(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap(), v1_jar);
        assert_eq!(read_installed_enhanced_state(&tmp).unwrap().unwrap().build_id, 1);

        // 7b. Windows file lock probe aborts cleanly
        cancel.store(false, AtomicOrdering::SeqCst);
        let (base3, m3, urls3, _, srv3) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b3",
                    3,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", b"V3_JAR")],
                    &[],
                    &[],
                    &[],
                    vec![],
                    "0.9.0-b3",
                    "1.0.0",
                    "21.0.5",
                )
            },
            0,
        );
        let ep3 = EndpointConfig {
            api_base_url: base3.clone(),
            allow_insecure_http_for_tests: true,
        };

        let mut lock_opts = OpenOptions::new();
        lock_opts.read(true);
        #[cfg(windows)]
        lock_opts.share_mode(0);
        let _held_lock = lock_opts.open(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap();

        let lock_res = apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m3,
            &urls3,
            ApplyEnhancedOptions {
                allow_in_place_adopt: false,
                allow_modified_overwrite: false,
                mirror_base_url: None,
                custom_instance_name: None,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep3,
            |_| {},
        )
        .await;
        drop(_held_lock);
        stop_mock_server(&base3, srv3);

        assert!(lock_res.is_err());
        assert_eq!(fs::read(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap(), v1_jar);
        assert_eq!(read_installed_enhanced_state(&tmp).unwrap().unwrap().build_id, 1);

        let _ = fs::remove_dir_all(&tmp);
        });
    }

    #[test]
    fn scenario_8_crash_recovery_restores_interrupted_tx_and_old_state() {
        let tmp = std::env::temp_dir().join(format!("raja-upd-s8-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();

        let old_jar = b"OLD_JAR_BEFORE_CRASH";
        let old_state = InstalledEnhancedState {
            schema_version: 1,
            build_id: 1,
            game_version: "0.9.0".to_string(),
            tag: "enhanced-v0.9.0-b1".to_string(),
            commit_sha: "d".repeat(40),
            installed_at: "2026-12-16T00:00:00Z".to_string(),
            components: InstalledEnhancedComponents {
                core: InstalledComponentState {
                    version: "0.9.0-b1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![make_entry("lib/beatoraja-0.9.0.jar", old_jar)],
                },
                deps: InstalledComponentState {
                    version: "1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![],
                },
                runtime: InstalledComponentState {
                    version: "1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![],
                },
            },
        };
        write_json_atomic(&tmp.join(STATE_FILE), &old_state).unwrap();

        // Simulate crash mid-apply: item 1 already overwritten & new file created before crash
        let tx_id = "crash-tx-1";
        let backup_files = tmp.join(BACKUP_DIR).join(tx_id).join("files").join("lib");
        fs::create_dir_all(&backup_files).unwrap();
        fs::write(backup_files.join("beatoraja-0.9.0.jar"), old_jar).unwrap();
        fs::create_dir_all(tmp.join(STAGING_DIR).join(tx_id)).unwrap();

        fs::write(tmp.join("lib/beatoraja-0.9.0.jar"), b"HALF_WRITTEN_NEW_JAR").unwrap();
        fs::write(tmp.join("lib/partial-new.jar"), b"ORPHAN_NEW_FILE").unwrap();

        let tx = UpdateTransactionJournal {
            schema_version: 1,
            tx_id: tx_id.to_string(),
            started_at: "2026-12-16T00:01:00Z".to_string(),
            phase: "applying".to_string(),
            staging_dir: format!("{}/{}", STAGING_DIR, tx_id),
            backup_dir: format!("{}/{}", BACKUP_DIR, tx_id),
            previous_state: Some(old_state.clone()),
            backed_up_files: vec![RollbackBackedUpFile {
                rel_path: "lib/beatoraja-0.9.0.jar".to_string(),
                backup_rel_path: "files/lib/beatoraja-0.9.0.jar".to_string(),
                backup_sha256: sha256_bytes_hex(old_jar),
                backup_size: old_jar.len() as u64,
            }],
            created_managed_files: vec!["lib/partial-new.jar".to_string()],
        };
        write_json_atomic(&tmp.join(TX_FILE), &tx).unwrap();

        let recovered = recover_pending_transaction(&tmp).unwrap();
        assert!(recovered);
        assert!(!tmp.join(TX_FILE).exists());
        assert!(!tmp.join("lib/partial-new.jar").exists());
        assert_eq!(fs::read(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap(), old_jar);
        assert_eq!(read_installed_enhanced_state(&tmp).unwrap().unwrap().build_id, 1);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn scenario_9_protected_paths_cannot_be_relaxed_and_wrong_channel_repo_tag_min_version_blocked() {
        let tmp = std::env::temp_dir().join(format!("raja-upd-s9-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        // Attempt to touch protected path via managedFiles even when manifest.protectedPaths is empty
        let mut m = EnhancedManifest {
            schema_version: 1,
            channel: ENHANCED_CHANNEL.to_string(),
            repo: ENHANCED_REPO.to_string(),
            platform: PLATFORM_WIN_X64.to_string(),
            tag: "enhanced-v0.9.0-b1".to_string(),
            build_id: 1,
            game_version: "0.9.0".to_string(),
            commit_sha: "e".repeat(40),
            published_at: "2026-12-16T00:00:00Z".to_string(),
            min_launcher_version: "0.2.0".to_string(),
            components: EnhancedComponents {
                core: finalize_test_component(EnhancedComponentManifest {
                    version: String::new(),
                    asset: "core.zip".to_string(),
                    size: 10,
                    sha256: "0".repeat(64),
                    file_list_sha256: None,
                    core_jar_path: None,
            java_major: None,
                    managed_files: vec![make_entry("config_sys.json", b"{}")],
                    seed_files: vec![],
                    preserve_paths: vec![],
                    ensure_dirs: vec![],
                }),
                deps: finalize_test_component(EnhancedComponentManifest {
                    version: String::new(),
                    asset: "deps.zip".to_string(),
                    size: 10,
                    sha256: "0".repeat(64),
                    file_list_sha256: None,
                    core_jar_path: None,
            java_major: None,
                    managed_files: vec![],
                    seed_files: vec![],
                    preserve_paths: vec![],
                    ensure_dirs: vec![],
                }),
                runtime: finalize_test_component(EnhancedComponentManifest {
                    version: String::new(),
                    asset: "rt.zip".to_string(),
                    size: 10,
                    sha256: "0".repeat(64),
                    file_list_sha256: None,
                    core_jar_path: None,
            java_major: None,
                    managed_files: vec![],
                    seed_files: vec![],
                    preserve_paths: vec![],
                    ensure_dirs: vec![],
                }),
            },
            protected_paths: vec![],
            ensure_dirs: vec![],
            notes: None,
        };
        assert!(validate_enhanced_manifest(&m).is_err());

        // Seed file in core component rejected
        m.components.core.managed_files.clear();
        m.components.core.seed_files = vec![make_entry("README.md", b"ok")];
        m.components.core = finalize_test_component(m.components.core);
        assert!(validate_enhanced_manifest(&m).is_err());
        m.components.core.seed_files.clear();
        m.components.core = finalize_test_component(m.components.core);

        // Seed file outside allowed prefixes rejected on deps
        m.components.deps.seed_files = vec![make_entry("skin/ModernChic/play.luaskin", b"x")];
        m.components.deps = finalize_test_component(m.components.deps);
        assert!(validate_enhanced_manifest(&m).is_err());
        m.components.deps.seed_files = vec![make_entry("docs/extra.txt", b"x")];
        m.components.deps = finalize_test_component(m.components.deps);
        assert!(validate_enhanced_manifest(&m).is_err());
        m.components.deps.seed_files = vec![
            make_entry("README.md", b"ok"),
            make_entry("manual/index.html", b"ok"),
        ];
        m.components.deps = finalize_test_component(m.components.deps);
        assert!(validate_enhanced_manifest(&m).is_ok());

        // Wrong channel, repo, tag rejected
        m.components.deps.seed_files.clear();
        m.components.deps = finalize_test_component(m.components.deps);
        m.channel = "nightly".to_string();
        assert!(validate_enhanced_manifest(&m).is_err());
        m.channel = ENHANCED_CHANNEL.to_string();

        m.repo = "evil/beatoraja".to_string();
        assert!(validate_enhanced_manifest(&m).is_err());
        m.repo = ENHANCED_REPO.to_string();

        m.tag = "v0.9.0".to_string();
        assert!(validate_enhanced_manifest(&m).is_err());
        m.tag = "enhanced-v0.9.0-b1".to_string();

        // minLauncherVersion > CARGO_PKG_VERSION sets launcher_too_old
        m.min_launcher_version = "99.0.0".to_string();
        let plan = plan_enhanced_install_or_update(&tmp, &m).unwrap();
        assert!(plan.launcher_too_old);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn scenario_10_launcher_self_update_stages_verifies_sha_and_cleans_backup() {
        block_on(async {
        let tmp = std::env::temp_dir().join(format!("raja-upd-s10-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let fake_exe = tmp.join("RajaLauncher.exe");
        fs::write(&fake_exe, b"OLD_LAUNCHER_EXE").unwrap();

        let new_exe_bytes = b"NEW_LAUNCHER_EXE_V2";
        let good_sha = sha256_bytes_hex(new_exe_bytes);

        let mut routes = HashMap::new();
        routes.insert(
            "/RajaLauncher.exe".to_string(),
            (200, "application/octet-stream".to_string(), new_exe_bytes.to_vec()),
        );
        let (base_url, _hits, srv) = run_mock_server_with_routes(routes, 0);
        let ep = EndpointConfig {
            api_base_url: base_url.clone(),
            allow_insecure_http_for_tests: true,
        };
        let cancel = AtomicBool::new(false);

        let mut manifest = LauncherManifest {
            schema_version: 1,
            repo: LAUNCHER_REPO.to_string(),
            channel: LAUNCHER_CHANNEL.to_string(),
            platform: PLATFORM_WIN_X64.to_string(),
            tag: "v0.2.0".to_string(),
            version: "0.2.0".to_string(),
            commit_sha: "f".repeat(40),
            published_at: "2026-12-16T00:00:00Z".to_string(),
            asset: LAUNCHER_EXE_ASSET.to_string(),
            size: new_exe_bytes.len() as u64,
            sha256: "0".repeat(64), // wrong sha
            notes: None,
        };

        let exe_url = format!("{}/RajaLauncher.exe", base_url);
        let bad = stage_launcher_update_to_path(
            &fake_exe,
            &manifest,
            &exe_url,
            None,
            &cancel,
            &ep,
            |_| {},
        )
        .await;
        assert!(bad.is_err());
        let leftover_new: Vec<_> = fs::read_dir(&tmp)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("RajaLauncher.exe.new")
            })
            .collect();
        assert!(leftover_new.is_empty());

        manifest.sha256 = good_sha;
        let (staged, bak) = stage_launcher_update_to_path(
            &fake_exe,
            &manifest,
            &exe_url,
            None,
            &cancel,
            &ep,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base_url, srv);

        assert_eq!(staged.parent(), Some(tmp.as_path()));
        assert_eq!(bak.parent(), Some(tmp.as_path()));
        let staged_name = staged.file_name().unwrap().to_str().unwrap();
        let bak_name = bak.file_name().unwrap().to_str().unwrap();
        let staged_tx_id = staged_name
            .strip_prefix("RajaLauncher.exe.new.")
            .expect("staged_new must use <exe>.new.<tx_id>");
        let bak_tx_id = bak_name
            .strip_prefix("RajaLauncher.exe.selfupdate-")
            .and_then(|s| s.strip_suffix(".bak"))
            .expect("backup_old must use <exe>.selfupdate-<tx_id>.bak");
        assert!(is_valid_tx_id(staged_tx_id));
        assert_eq!(staged_tx_id, bak_tx_id);
        assert_eq!(fs::read(&staged).unwrap(), new_exe_bytes);

        // Simulate completed swap leaving scoped .selfupdate-<tx_id>.bak, then test scoped UI-ready cleanup
        fs::write(&bak, b"OLD_BACKUP").unwrap();
        assert_eq!(
            cleanup_scoped_launcher_backup_in_dir(&tmp, "RajaLauncher.exe", bak_name).unwrap(),
            true
        );
        assert!(!bak.exists());

        let _ = fs::remove_dir_all(&tmp);
        });
    }

    #[test]
    fn https_allowlist_and_mirror_policy_reject_untrusted_urls() {
        assert!(validate_official_url("https://api.github.com/repos/brkDOTstl/beatoraja/releases", false).is_ok());
        assert!(validate_official_url("https://github.com/brkDOTstl/beatoraja/releases/download/v1/a.zip", false).is_ok());
        assert!(validate_official_url("https://objects.githubusercontent.com/foo", false).is_ok());
        assert!(validate_official_url("https://release-assets.githubusercontent.com/foo", false).is_ok());

        // Non-HTTPS or non-GitHub hosts blocked
        assert!(validate_official_url("http://github.com/foo", false).is_err());
        assert!(validate_official_url("https://evil.com/foo", false).is_err());
        assert!(validate_official_url("https://evilgithubusercontent.com/foo", false).is_err());

        // Mirror policy requires https:// outside tests and preserves official-only manifest channel
        assert!(validate_mirror_base_url("http://mirror.example.com", false).is_err());
        let (rewritten, host) = rewrite_asset_url_with_mirror(
            "https://github.com/brkDOTstl/beatoraja/releases/download/enhanced-v0.9.0/core.zip",
            Some("https://mirror.example.com/gh"),
            false,
        )
        .unwrap();
        assert_eq!(
            rewritten,
            "https://mirror.example.com/gh/brkDOTstl/beatoraja/releases/download/enhanced-v0.9.0/core.zip"
        );
        assert_eq!(host.as_deref(), Some("mirror.example.com"));
    }

    #[test]
    fn manifest_rejects_mismatched_file_list_sha256_version_ownership_and_invalid_core_jar_path() {
        let make_valid = || EnhancedManifest {
            schema_version: 1,
            channel: ENHANCED_CHANNEL.to_string(),
            repo: ENHANCED_REPO.to_string(),
            platform: PLATFORM_WIN_X64.to_string(),
            tag: "enhanced-v0.9.0-b1".to_string(),
            build_id: 1,
            game_version: "0.9.0".to_string(),
            commit_sha: "a".repeat(40),
            published_at: "2026-12-16T00:00:00Z".to_string(),
            min_launcher_version: "0.2.0".to_string(),
            components: EnhancedComponents {
                core: finalize_test_component(EnhancedComponentManifest {
                    version: String::new(),
                    asset: "core.zip".to_string(),
                    size: 10,
                    sha256: "0".repeat(64),
                    file_list_sha256: None,
                    core_jar_path: Some("lib/beatoraja-0.9.1.jar".to_string()),
                    java_major: None,
                    managed_files: vec![
                        make_entry("lib/beatoraja-0.9.1.jar", b"CORE"),
                        make_entry("beatoraja-portable.bat", b"BAT"),
                        make_entry("portable.flag", b""),
                    ],
                    seed_files: vec![],
                    preserve_paths: vec![],
                    ensure_dirs: vec![],
                }),
                deps: finalize_test_component(EnhancedComponentManifest {
                    version: String::new(),
                    asset: "deps.zip".to_string(),
                    size: 10,
                    sha256: "0".repeat(64),
                    file_list_sha256: None,
                    core_jar_path: None,
            java_major: None,
                    managed_files: vec![
                        make_entry("lib/gdx-1.14.2.jar", b"GDX"),
                        make_entry("natives/portaudio_x64.dll", b"DLL"),
                        make_entry("bin/beatoraja", b"SH"),
                        make_entry("bin/beatoraja.bat", b"BAT"),
                    ],
                    seed_files: vec![make_entry("LICENSE", b"GPL")],
                    preserve_paths: vec![],
                    ensure_dirs: vec![],
                }),
                runtime: finalize_test_component(EnhancedComponentManifest {
                    version: String::new(),
                    asset: "runtime.zip".to_string(),
                    size: 10,
                    sha256: "0".repeat(64),
                    file_list_sha256: None,
                    core_jar_path: None,
            java_major: None,
                    managed_files: vec![make_entry("runtime/bin/java.exe", b"JAVA")],
                    seed_files: vec![],
                    preserve_paths: vec![],
                    ensure_dirs: vec![],
                }),
            },
            protected_paths: vec![],
            ensure_dirs: vec![],
            notes: None,
        };

        let valid = make_valid();
        assert!(validate_enhanced_manifest(&valid).is_ok());
        assert_eq!(valid.resolved_core_jar_path(), "lib/beatoraja-0.9.1.jar");

        // Fallback when coreJarPath is None
        let mut fallback = make_valid();
        fallback.components.core.core_jar_path = None;
        assert!(validate_enhanced_manifest(&fallback).is_ok());
        assert_eq!(fallback.resolved_core_jar_path(), ENHANCED_CORE_JAR_REL);

        // Mismatched fileListSha256 rejected
        let mut bad_fl = make_valid();
        bad_fl.components.core.file_list_sha256 = Some("f".repeat(64));
        assert!(validate_enhanced_manifest(&bad_fl).is_err());

        // Mismatched 12-char version rejected
        let mut bad_ver = make_valid();
        bad_ver.components.deps.version = "000000000000".to_string();
        assert!(validate_enhanced_manifest(&bad_ver).is_err());

        // Invalid coreJarPath rejected (not in managedFiles, wrong prefix, or nested)
        let mut bad_jar_missing = make_valid();
        bad_jar_missing.components.core.core_jar_path = Some("lib/beatoraja-9.9.9.jar".to_string());
        assert!(validate_enhanced_manifest(&bad_jar_missing).is_err());

        let mut bad_jar_prefix = make_valid();
        bad_jar_prefix.components.core.core_jar_path = Some("lib/gdx-1.14.2.jar".to_string());
        assert!(validate_enhanced_manifest(&bad_jar_prefix).is_err());

        // Ownership violations:
        // core cannot own third-party jar
        let mut core_owns_dep = make_valid();
        core_owns_dep.components.core.managed_files.push(make_entry("lib/extra.jar", b"X"));
        core_owns_dep.components.core = finalize_test_component(core_owns_dep.components.core);
        assert!(validate_enhanced_manifest(&core_owns_dep).is_err());

        // deps cannot own lib/beatoraja*.jar or runtime/*
        let mut deps_owns_core = make_valid();
        deps_owns_core.components.deps.managed_files.push(make_entry("lib/beatoraja-0.9.0.jar", b"X"));
        deps_owns_core.components.deps = finalize_test_component(deps_owns_core.components.deps);
        assert!(validate_enhanced_manifest(&deps_owns_core).is_err());

        let mut deps_owns_rt = make_valid();
        deps_owns_rt.components.deps.managed_files.push(make_entry("runtime/bin/other.dll", b"X"));
        deps_owns_rt.components.deps = finalize_test_component(deps_owns_rt.components.deps);
        assert!(validate_enhanced_manifest(&deps_owns_rt).is_err());

        // runtime cannot own lib/* or seed_files
        let mut rt_owns_lib = make_valid();
        rt_owns_lib.components.runtime.managed_files.push(make_entry("lib/foo.jar", b"X"));
        rt_owns_lib.components.runtime = finalize_test_component(rt_owns_lib.components.runtime);
        assert!(validate_enhanced_manifest(&rt_owns_lib).is_err());

        let mut rt_has_seed = make_valid();
        rt_has_seed.components.runtime.seed_files.push(make_entry("README.md", b"X"));
        rt_has_seed.components.runtime = finalize_test_component(rt_has_seed.components.runtime);
        assert!(validate_enhanced_manifest(&rt_has_seed).is_err());
    }

    #[test]
    fn upsert_enhanced_instance_preserves_endless_dream_and_custom_java_unless_explicitly_bound() {
        let tmp = std::env::temp_dir().join(format!("raja-upd-bind-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();

        let ed_inst = GameInstance {
            id: "ed-inst-1".to_string(),
            name: "Endless Dream".to_string(),
            game_dir: tmp.to_string_lossy().to_string(),
            selected_core_jar: Some("EndlessDream.jar".to_string()),
            runtime_mode: "custom".to_string(),
            custom_java_path: Some("C:\\CustomJava\\bin\\java.exe".to_string()),
            jvm_max_mem_mb: 8192,
            jvm_extra_args: "-XX:+UseG1GC".to_string(),
            process_priority: "high".to_string(),
            protect_config: true,
            wasapi_mode: "exclusive".to_string(),
            windows_raw_keyboard: true,
            audio_diagnostics: false,
            gc_preset: "default".to_string(),
            update_channel: "auto".to_string(),
            mods: vec![],
            enabled_ir_paths: vec![],
            extra_ir_dirs: vec![],
            presets: vec![],
            active_preset_id: None,
        };
        let mut data = LauncherData {
            language: None,
            active_instance_id: Some("ed-inst-1".to_string()),
            instances: vec![ed_inst],
            global_custom_java_path: None,
            update_mirror_base_url: None,
            mod_feeds: Vec::new(),
        };

        // 1. Default update in shared dir preserves ED + custom Java
        let res1 = upsert_enhanced_instance(
            &mut data,
            &tmp,
            None,
            "lib/beatoraja-0.9.1.jar",
            Some("ed-inst-1"),
            false,
        );
        assert_eq!(res1.selected_core_jar.as_deref(), Some("EndlessDream.jar"));
        assert_eq!(res1.runtime_mode, "custom");
        assert_eq!(
            res1.custom_java_path.as_deref(),
            Some("C:\\CustomJava\\bin\\java.exe")
        );
        assert_eq!(res1.jvm_max_mem_mb, 8192);
        assert_eq!(res1.gc_preset, "default");

        // 2. bind_enhanced_core=true WITHOUT matching target_instance_id does NOT touch existing instance
        let res2 = upsert_enhanced_instance(
            &mut data,
            &tmp,
            None,
            "lib/beatoraja-0.9.1.jar",
            None,
            true,
        );
        assert_eq!(res2.selected_core_jar.as_deref(), Some("EndlessDream.jar"));
        assert_eq!(res2.runtime_mode, "custom");

        // 3. bind_enhanced_core=true WITH matching target_instance_id updates selected_core_jar, STILL preserves runtime_mode/custom_java_path
        let res3 = upsert_enhanced_instance(
            &mut data,
            &tmp,
            None,
            "lib/beatoraja-0.9.1.jar",
            Some("ed-inst-1"),
            true,
        );
        assert_eq!(
            res3.selected_core_jar.as_deref(),
            Some("lib/beatoraja-0.9.1.jar")
        );
        assert_eq!(res3.runtime_mode, "custom");
        assert_eq!(
            res3.custom_java_path.as_deref(),
            Some("C:\\CustomJava\\bin\\java.exe")
        );

        // 4. Fresh install into empty LauncherData creates new enhanced instance with coreJarPath + bundled + 4096 + auto-zgc
        let mut fresh_data = LauncherData::default();
        let res4 = upsert_enhanced_instance(
            &mut fresh_data,
            &tmp,
            Some("Enhanced Fresh".to_string()),
            "lib/beatoraja-0.9.1.jar",
            None,
            false,
        );
        assert_eq!(res4.name, "Enhanced Fresh");
        assert_eq!(
            res4.selected_core_jar.as_deref(),
            Some("lib/beatoraja-0.9.1.jar")
        );
        assert_eq!(res4.runtime_mode, "bundled");
        assert_eq!(res4.jvm_max_mem_mb, 4096);
        assert_eq!(res4.gc_preset, "auto-zgc");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn read_only_state_and_plan_do_not_mutate_pending_tx_and_reject_tampered_tx_paths() {
        let tmp = std::env::temp_dir().join(format!("raja-upd-ro-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let tx_id = "valid-tx_1";
        let tx = UpdateTransactionJournal {
            schema_version: 1,
            tx_id: tx_id.to_string(),
            started_at: "2026-12-16T00:00:00Z".to_string(),
            phase: "applying".to_string(),
            staging_dir: format!("{}/{}", STAGING_DIR, tx_id),
            backup_dir: format!("{}/{}", BACKUP_DIR, tx_id),
            previous_state: None,
            backed_up_files: vec![],
            created_managed_files: vec![],
        };
        let tx_path = tmp.join(TX_FILE);
        write_json_atomic(&tx_path, &tx).unwrap();

        let manifest = EnhancedManifest {
            schema_version: 1,
            channel: ENHANCED_CHANNEL.to_string(),
            repo: ENHANCED_REPO.to_string(),
            platform: PLATFORM_WIN_X64.to_string(),
            tag: "enhanced-v0.9.0-b1".to_string(),
            build_id: 1,
            game_version: "0.9.0".to_string(),
            commit_sha: "a".repeat(40),
            published_at: "2026-12-16T00:00:00Z".to_string(),
            min_launcher_version: "0.2.0".to_string(),
            components: EnhancedComponents {
                core: finalize_test_component(EnhancedComponentManifest {
                    version: String::new(),
                    asset: "core.zip".to_string(),
                    size: 10,
                    sha256: "0".repeat(64),
                    file_list_sha256: None,
                    core_jar_path: Some("lib/beatoraja-0.9.0.jar".to_string()),
                    java_major: None,
                    managed_files: vec![make_entry("lib/beatoraja-0.9.0.jar", b"CORE")],
                    seed_files: vec![],
                    preserve_paths: vec![],
                    ensure_dirs: vec![],
                }),
                deps: finalize_test_component(EnhancedComponentManifest {
                    version: String::new(),
                    asset: "deps.zip".to_string(),
                    size: 10,
                    sha256: "0".repeat(64),
                    file_list_sha256: None,
                    core_jar_path: None,
            java_major: None,
                    managed_files: vec![],
                    seed_files: vec![],
                    preserve_paths: vec![],
                    ensure_dirs: vec![],
                }),
                runtime: finalize_test_component(EnhancedComponentManifest {
                    version: String::new(),
                    asset: "runtime.zip".to_string(),
                    size: 10,
                    sha256: "0".repeat(64),
                    file_list_sha256: None,
                    core_jar_path: None,
            java_major: None,
                    managed_files: vec![],
                    seed_files: vec![],
                    preserve_paths: vec![],
                    ensure_dirs: vec![],
                }),
            },
            protected_paths: vec![],
            ensure_dirs: vec![],
            notes: None,
        };

        // Read-only calls MUST NOT touch or remove TX_FILE
        assert!(get_enhanced_install_state(&tmp).unwrap().is_none());
        assert!(tx_path.is_file());

        let plan = plan_enhanced_install_or_update(&tmp, &manifest).unwrap();
        assert!(plan.pending_recovery);
        assert!(tx_path.is_file());

        // Tampered staging_dir rejected
        let mut tampered_staging = tx.clone();
        tampered_staging.staging_dir = "player".to_string();
        write_json_atomic(&tx_path, &tampered_staging).unwrap();
        assert!(recover_pending_transaction(&tmp).is_err());

        // Tampered backup_dir rejected
        let mut tampered_backup = tx.clone();
        tampered_backup.backup_dir = format!("{}/other-tx", BACKUP_DIR);
        write_json_atomic(&tx_path, &tampered_backup).unwrap();
        assert!(recover_pending_transaction(&tmp).is_err());

        // Invalid tx_id rejected
        let mut bad_tx_id = tx;
        bad_tx_id.tx_id = "../escape".to_string();
        bad_tx_id.staging_dir = format!("{}/{}", STAGING_DIR, bad_tx_id.tx_id);
        bad_tx_id.backup_dir = format!("{}/{}", BACKUP_DIR, bad_tx_id.tx_id);
        write_json_atomic(&tx_path, &bad_tx_id).unwrap();
        assert!(recover_pending_transaction(&tmp).is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn mid_download_race_file_mutation_and_game_start_abort_cleanly() {
        block_on(async {
        let tmp = std::env::temp_dir().join(format!("raja-upd-race-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let v1_jar = b"V1_JAR_ORIG";
        let (base1, m1, urls1, _, srv1) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b1",
                    1,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", v1_jar)],
                    &[],
                    &[],
                    &[],
                    vec![],
                    "",
                    "",
                    "",
                )
            },
            0,
        );
        let mut data = LauncherData::default();
        let cancel = AtomicBool::new(false);
        let ep1 = EndpointConfig {
            api_base_url: base1.clone(),
            allow_insecure_http_for_tests: true,
        };
        apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m1,
            &urls1,
            ApplyEnhancedOptions::default(),
            &cancel,
            false,
            &mut data,
            &ep1,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base1, srv1);

        // Race 1: disk file mutated mid-download -> re-verification before commit aborts!
        let (base2, m2, urls2, _, srv2) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b2",
                    2,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", b"V2_JAR_NEW")],
                    &[],
                    &[],
                    &[],
                    vec![],
                    "",
                    "",
                    "",
                )
            },
            0,
        );
        let ep2 = EndpointConfig {
            api_base_url: base2.clone(),
            allow_insecure_http_for_tests: true,
        };
        let tmp_race = tmp.clone();
        let mutated = AtomicBool::new(false);
        let race_res = apply_enhanced_install_or_update_with_process_check(
            &tmp,
            &m2,
            &urls2,
            ApplyEnhancedOptions::default(),
            &cancel,
            || false,
            &mut data,
            &ep2,
            |evt| {
                if evt.stage == "extracting" && !mutated.swap(true, AtomicOrdering::SeqCst) {
                    let _ = fs::write(tmp_race.join("lib/beatoraja-0.9.0.jar"), b"MID_DOWNLOAD_EXTERNAL_WRITE");
                }
            },
        )
        .await;
        assert!(race_res.is_err());
        assert_eq!(
            fs::read(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap(),
            b"MID_DOWNLOAD_EXTERNAL_WRITE"
        );
        assert_eq!(read_installed_enhanced_state(&tmp).unwrap().unwrap().build_id, 1);

        // Restore V1 jar for Race 2: game starts mid-download
        fs::write(tmp.join("lib/beatoraja-0.9.0.jar"), v1_jar).unwrap();
        let game_started = Arc::new(AtomicBool::new(false));
        let gs_cb = game_started.clone();
        let gs_chk = game_started.clone();
        let race2_res = apply_enhanced_install_or_update_with_process_check(
            &tmp,
            &m2,
            &urls2,
            ApplyEnhancedOptions::default(),
            &cancel,
            move || gs_chk.load(AtomicOrdering::SeqCst),
            &mut data,
            &ep2,
            move |evt| {
                if evt.stage == "extracting" {
                    gs_cb.store(true, AtomicOrdering::SeqCst);
                }
            },
        )
        .await;
        stop_mock_server(&base2, srv2);
        assert!(race2_res.is_err());
        assert_eq!(fs::read(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap(), v1_jar);
        assert_eq!(read_installed_enhanced_state(&tmp).unwrap().unwrap().build_id, 1);

        let _ = fs::remove_dir_all(&tmp);
        });
    }

    #[test]
    fn crash_recovery_committed_phase_keeps_new_state_and_cleans_up_while_invalid_phase_rejected() {
        let tmp = std::env::temp_dir().join(format!("raja-upd-commit-rec-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();

        let new_jar = b"NEW_COMMITTED_JAR";
        let old_state = InstalledEnhancedState {
            schema_version: 1,
            build_id: 1,
            game_version: "0.9.0".to_string(),
            tag: "enhanced-v0.9.0-b1".to_string(),
            commit_sha: "d".repeat(40),
            installed_at: "2026-12-16T00:00:00Z".to_string(),
            components: InstalledEnhancedComponents {
                core: InstalledComponentState {
                    version: "0.9.0-b1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![make_entry("lib/beatoraja-0.9.0.jar", b"OLD_JAR")],
                },
                deps: InstalledComponentState {
                    version: "1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![],
                },
                runtime: InstalledComponentState {
                    version: "1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![],
                },
            },
        };
        let mut new_state = old_state.clone();
        new_state.build_id = 2;
        new_state.tag = "enhanced-v0.9.0-b2".to_string();
        write_json_atomic(&tmp.join(STATE_FILE), &new_state).unwrap();
        fs::write(tmp.join("lib/beatoraja-0.9.0.jar"), new_jar).unwrap();

        let tx_id = "commit-tx-2";
        let staging_dir = tmp.join(STAGING_DIR).join(tx_id);
        let backup_files = tmp.join(BACKUP_DIR).join(tx_id).join("files").join("lib");
        fs::create_dir_all(&staging_dir).unwrap();
        fs::create_dir_all(&backup_files).unwrap();
        fs::write(backup_files.join("beatoraja-0.9.0.jar"), b"OLD_JAR").unwrap();

        let tx = UpdateTransactionJournal {
            schema_version: 1,
            tx_id: tx_id.to_string(),
            started_at: "2026-12-16T00:01:00Z".to_string(),
            phase: "committed".to_string(),
            staging_dir: format!("{}/{}", STAGING_DIR, tx_id),
            backup_dir: format!("{}/{}", BACKUP_DIR, tx_id),
            previous_state: Some(old_state),
            backed_up_files: vec![RollbackBackedUpFile {
                rel_path: "lib/beatoraja-0.9.0.jar".to_string(),
                backup_rel_path: "files/lib/beatoraja-0.9.0.jar".to_string(),
                backup_sha256: sha256_bytes_hex(b"OLD_JAR"),
                backup_size: b"OLD_JAR".len() as u64,
            }],
            created_managed_files: vec![],
        };
        write_json_atomic(&tmp.join(TX_FILE), &tx).unwrap();

        let recovered = recover_pending_transaction(&tmp).unwrap();
        assert!(recovered);
        assert!(!tmp.join(TX_FILE).exists());
        assert!(!staging_dir.exists());
        assert!(!tmp.join(BACKUP_DIR).join(tx_id).exists());
        // New files and new state MUST be preserved!
        assert_eq!(fs::read(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap(), new_jar);
        assert_eq!(read_installed_enhanced_state(&tmp).unwrap().unwrap().build_id, 2);

        // Unsupported phase rejected
        let mut bad_tx = tx;
        bad_tx.phase = "corrupt_phase".to_string();
        write_json_atomic(&tmp.join(TX_FILE), &bad_tx).unwrap();
        assert!(recover_pending_transaction(&tmp).is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn windows_self_update_script_has_stop_try_catch_rollback_and_preserves_backup() {
        let tx_id = "12345678-1234-1234-1234-123456789abc";
        let cur = Path::new("C:\\Games\\Raja'Launcher\\RajaLauncher.exe");
        let new_path = format!("C:\\Games\\Raja'Launcher\\RajaLauncher.exe.new.{}", tx_id);
        let bak_path = format!(
            "C:\\Games\\Raja'Launcher\\RajaLauncher.exe.selfupdate-{}.bak",
            tx_id
        );
        let new = Path::new(&new_path);
        let bak = Path::new(&bak_path);
        let script = build_windows_self_update_script(cur, new, bak, 4242);

        assert!(script.starts_with("$ErrorActionPreference = 'Stop'"));
        assert!(script.contains("$pidToWait = 4242"));
        assert!(script.contains("Raja''Launcher"));
        assert!(script.contains(&format!(
            "$cleanupArg = '--self-update-cleanup=RajaLauncher.exe.selfupdate-{}.bak'",
            tx_id
        )));
        assert!(script.contains("try {"));
        assert!(script.contains("} catch {"));
        assert!(script.contains("$workDir = 'C:\\Games\\Raja''Launcher'"));
        assert!(script.contains(
            "Start-Process -FilePath $cur -WorkingDirectory $workDir -ArgumentList $cleanupArg -PassThru -ErrorAction Stop"
        ));
        assert!(script.contains("for ($attempt = 0; $attempt -lt 25; $attempt++)"));
        assert!(script.contains("if ($null -eq $proc)"));
        assert!(script.contains("for ($w = 0; $w -lt 10; $w++)"));
        assert!(script.contains("Start-Sleep -Milliseconds 150"));
        assert!(script.contains("if ($proc.HasExited)"));
        assert!(script.contains("if ($proc.ExitCode -ne 0)"));
        assert!(script.contains("$failedCur = \"$cur.failed\""));
        assert!(script.contains("Move-Item -LiteralPath $bak -Destination $cur -Force"));

        // Must NEVER remove $bak after Start-Process succeeds
        let start_pos = script.find("Start-Process").unwrap();
        let after_start = &script[start_pos..];
        assert!(
            !after_start.contains("Remove-Item -LiteralPath $bak"),
            "Self-update helper must not delete $bak after Start-Process"
        );

        let ready_path = Path::new("C:\\Temp\\raja'ready.flag");
        let script_with_ready =
            build_windows_self_update_script_with_ready(cur, new, bak, 4242, Some(ready_path));
        let ready_pos = script_with_ready
            .find("Set-Content -LiteralPath 'C:\\Temp\\raja''ready.flag' -Value 'READY' -Encoding Ascii -NoNewline -ErrorAction Stop")
            .expect("ready handshake Set-Content missing");
        let wait_pos = script_with_ready
            .find("for ($i = 0; $i -lt 300; $i++)")
            .unwrap();
        assert!(ready_pos < wait_pos, "Set-Content must run before pid wait loop");
        assert!(script_with_ready.contains("Remove-Item -LiteralPath $readyFile -Force -ErrorAction SilentlyContinue"));
    }

    #[test]
    fn release_workflow_publish_step_requires_push_event_and_v_tag() {
        let wf_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/workflows/release.yml");
        let content = fs::read_to_string(&wf_path)
            .unwrap_or_else(|e| panic!("Failed reading {}: {}", wf_path.display(), e));
        let lines: Vec<&str> = content.lines().collect();
        assert!(
            lines.get(26).map(|l| l.trim()) == Some("if: github.event_name == 'push'"),
            "Line 27 must keep `if: github.event_name == 'push'` for tag reachability verification"
        );
        let publish_idx = content
            .find("- name: Publish GitHub Release")
            .expect("Publish GitHub Release step missing");
        let publish_tail = &content[publish_idx..];
        assert!(
            publish_tail.contains(
                "if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v')"
            ),
            "Publish GitHub Release step must require push event and refs/tags/v"
        );
    }

    #[test]
    fn self_update_backup_cleanup_is_tx_scoped_and_preserves_unrelated_backups() {
        let normal_args: Vec<String> = vec!["RajaLauncher.exe".to_string()];
        assert_eq!(parse_self_update_cleanup_arg(normal_args), None);
        assert_eq!(
            parse_self_update_cleanup_arg(vec![
                "RajaLauncher.exe".to_string(),
                "--psn_0_12345".to_string(),
                "--self-update-cleanup=   ".to_string(),
            ]),
            None
        );

        let id1 = "11111111-1111-4111-8111-111111111111";
        let id2 = "22222222-2222-4222-8222-222222222222";
        let target_name = format!("RajaLauncher.exe.selfupdate-{}.bak", id1);
        let other_tx_name = format!("RajaLauncher.exe.selfupdate-{}.bak", id2);
        let legacy_name = "RajaLauncher.exe.old.bak";

        assert_eq!(
            parse_self_update_cleanup_arg(vec![
                "RajaLauncher.exe".to_string(),
                format!("--self-update-cleanup={}", target_name),
            ]),
            Some(target_name.clone())
        );

        let tmp = std::env::temp_dir().join(format!("raja-selfupd-scope-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let legacy_path = tmp.join(legacy_name);
        let target_path = tmp.join(&target_name);
        let other_tx_path = tmp.join(&other_tx_name);
        fs::write(&legacy_path, b"legacy").unwrap();
        fs::write(&target_path, b"target").unwrap();
        fs::write(&other_tx_path, b"other").unwrap();

        assert_eq!(
            cleanup_scoped_launcher_backup_in_dir(&tmp, "RajaLauncher.exe", &target_name).unwrap(),
            true
        );
        assert!(!target_path.exists());
        assert!(legacy_path.is_file());
        assert!(other_tx_path.is_file());

        // Second call for already-cleaned target is a no-op returning Ok(false)
        assert_eq!(
            cleanup_scoped_launcher_backup_in_dir(&tmp, "RajaLauncher.exe", &target_name).unwrap(),
            false
        );

        // Reject legacy .old.bak, path traversal, and wrong exe prefixes
        assert!(cleanup_scoped_launcher_backup_in_dir(&tmp, "RajaLauncher.exe", legacy_name).is_err());
        assert!(cleanup_scoped_launcher_backup_in_dir(
            &tmp,
            "RajaLauncher.exe",
            &format!("../{}", other_tx_name)
        )
        .is_err());
        assert!(cleanup_scoped_launcher_backup_in_dir(
            &tmp,
            "RajaLauncher.exe",
            &format!("OtherLauncher.exe.selfupdate-{}.bak", id2)
        )
        .is_err());
        assert!(cleanup_scoped_launcher_backup_in_dir(
            &tmp,
            "RajaLauncher.exe",
            "RajaLauncher.exe.selfupdate-.bak"
        )
        .is_err());

        assert!(legacy_path.is_file());
        assert!(other_tx_path.is_file());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn real_d1_enhanced_release_bundle_install_and_idempotent_preflight() {
        let d1_dir = match std::env::var("RAJA_ENHANCED_BUNDLE_DIR") {
            Ok(val) if !val.trim().is_empty() => PathBuf::from(val.trim()),
            _ => PathBuf::from(r"D:\beatoraja-perf\worktrees\phase4\build-gradle\enhanced-release"),
        };
        let manifest_path = d1_dir.join(ENHANCED_MANIFEST_ASSET);
        if !manifest_path.is_file() {
            eprintln!(
                "SKIPPED: real D1 enhanced-release bundle not found at {} (set RAJA_ENHANCED_BUNDLE_DIR to run)",
                d1_dir.display()
            );
            return;
        }

        block_on(async {
        let manifest_bytes = fs::read(&manifest_path).unwrap();
        let manifest: EnhancedManifest = serde_json::from_slice(&manifest_bytes).unwrap();
        validate_enhanced_manifest(&manifest).expect("D1 manifest must pass strict validation");
        assert_eq!(manifest.resolved_core_jar_path(), "lib/beatoraja-0.9.0.jar");

        let core_zip_path = d1_dir.join(&manifest.components.core.asset);
        let deps_zip_path = d1_dir.join(&manifest.components.deps.asset);
        let runtime_zip_path = d1_dir.join(&manifest.components.runtime.asset);
        assert!(core_zip_path.is_file());
        assert!(deps_zip_path.is_file());
        assert!(runtime_zip_path.is_file());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://127.0.0.1:{}", addr.port());

        let releases_json = serde_json::json!([{
            "tag_name": manifest.tag,
            "draft": false,
            "prerelease": false,
            "body": "Real D1 enhanced release",
            "html_url": format!("{}/releases/{}", base_url, manifest.tag),
            "assets": [
                {
                    "name": ENHANCED_MANIFEST_ASSET,
                    "browser_download_url": format!("{}/assets/{}", base_url, ENHANCED_MANIFEST_ASSET),
                    "size": manifest_bytes.len() as u64
                },
                {
                    "name": manifest.components.core.asset,
                    "browser_download_url": format!("{}/assets/{}", base_url, manifest.components.core.asset),
                    "size": manifest.components.core.size
                },
                {
                    "name": manifest.components.deps.asset,
                    "browser_download_url": format!("{}/assets/{}", base_url, manifest.components.deps.asset),
                    "size": manifest.components.deps.size
                },
                {
                    "name": manifest.components.runtime.asset,
                    "browser_download_url": format!("{}/assets/{}", base_url, manifest.components.runtime.asset),
                    "size": manifest.components.runtime.size
                }
            ]
        }]);
        let releases_bytes = serde_json::to_vec(&releases_json).unwrap();

        let releases_route = format!("/repos/{}/releases?per_page=20", ENHANCED_REPO);
        let manifest_route = format!("/assets/{}", ENHANCED_MANIFEST_ASSET);
        let core_route = format!("/assets/{}", manifest.components.core.asset);
        let deps_route = format!("/assets/{}", manifest.components.deps.asset);
        let runtime_route = format!("/assets/{}", manifest.components.runtime.asset);

        let d1_dir_srv = d1_dir.to_path_buf();
        let handle = thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req = String::new();
                if reader.read_line(&mut req).is_err() {
                    continue;
                }
                loop {
                    let mut l = String::new();
                    if reader.read_line(&mut l).is_err() || l.trim().is_empty() {
                        break;
                    }
                }
                let p = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let mut s = stream;
                if p == "/__stop__" {
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                    break;
                } else if p == releases_route {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        releases_bytes.len()
                    );
                    let _ = s.write_all(hdr.as_bytes());
                    let _ = s.write_all(&releases_bytes);
                } else if p == manifest_route {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        manifest_bytes.len()
                    );
                    let _ = s.write_all(hdr.as_bytes());
                    let _ = s.write_all(&manifest_bytes);
                } else {
                    let file_opt = if p == core_route {
                        Some(d1_dir_srv.join(&manifest.components.core.asset))
                    } else if p == deps_route {
                        Some(d1_dir_srv.join(&manifest.components.deps.asset))
                    } else if p == runtime_route {
                        Some(d1_dir_srv.join(&manifest.components.runtime.asset))
                    } else {
                        None
                    };
                    if let Some(fp) = file_opt {
                        if let Ok(mut f) = File::open(&fp) {
                            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                len
                            );
                            let _ = s.write_all(hdr.as_bytes());
                            let _ = std::io::copy(&mut f, &mut s);
                        } else {
                            let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                        }
                    } else {
                        let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                    }
                }
                let _ = s.flush();
            }
        });

        let tmp = std::env::temp_dir().join(format!("raja-d1-real-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let endpoints = EndpointConfig {
            api_base_url: base_url.clone(),
            allow_insecure_http_for_tests: true,
        };

        let checked = check_enhanced_update_with_endpoints(Some(&tmp), false, &endpoints)
            .await
            .expect("check_enhanced_update should succeed against D1 release");
        assert!(checked.update_available);
        assert!(!checked.launcher_too_old);

        let plan1 = plan_enhanced_install_or_update(&tmp, &checked.manifest).unwrap();
        assert_eq!(plan1.mode, "fresh_install");
        assert!(!plan1.pending_recovery);
        assert_eq!(plan1.components_to_download, vec!["core", "deps", "runtime"]);

        let mut data = LauncherData::default();
        let cancel = AtomicBool::new(false);
        let apply_res = apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &checked.manifest,
            &checked.asset_urls,
            ApplyEnhancedOptions {
                custom_instance_name: Some("D1 Enhanced".to_string()),
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &endpoints,
            |_| {},
        )
        .await
        .expect("apply_enhanced_install_or_update should succeed with D1 3-ZIP bundle");

        stop_mock_server(&base_url, handle);

        assert_eq!(apply_res.mode, "fresh_install");
        assert!(tmp.join("lib/beatoraja-0.9.0.jar").is_file());
        assert!(tmp.join("runtime/bin/jfxwebkit.dll").is_file());
        assert!(tmp.join("font").is_dir());
        assert!(tmp.join("folder/default.json").is_file());
        assert!(tmp.join("LICENSE").is_file());
        assert!(tmp.join("README.md").is_file());
        assert!(tmp.join("manual").is_dir());
        assert!(tmp.join("skin/default").is_dir());
        assert!(tmp.join("table").is_dir());
        assert!(tmp.join("bgm").is_dir());
        assert!(tmp.join("sound").is_dir());
        assert!(tmp.join("ir").is_dir());
        assert!(tmp.join(STATE_FILE).is_file());
        assert!(!tmp.join(TX_FILE).exists());
        assert_eq!(
            apply_res.instance.selected_core_jar.as_deref(),
            Some("lib/beatoraja-0.9.0.jar")
        );

        let plan2 = plan_enhanced_install_or_update(&tmp, &checked.manifest).unwrap();
        assert_eq!(plan2.mode, "up_to_date");
        assert!(plan2.components_to_download.is_empty());

        let _ = fs::remove_dir_all(&tmp);
        });
    }

    fn setup_rollback_fixture(
        tmp: &Path,
        old_core: &[u8],
        new_core: &[u8],
        added_dep: &[u8],
    ) -> (InstalledEnhancedState, InstalledEnhancedState, RollbackSnapshot) {
        fs::create_dir_all(tmp.join("lib")).unwrap();
        let rb_files_dir = tmp.join(ROLLBACK_DIR).join("files").join("lib");
        fs::create_dir_all(&rb_files_dir).unwrap();

        fs::write(tmp.join("lib/beatoraja-0.9.0.jar"), new_core).unwrap();
        fs::write(tmp.join("lib/added-dep.jar"), added_dep).unwrap();
        fs::write(rb_files_dir.join("beatoraja-0.9.0.jar"), old_core).unwrap();

        let prev_state = InstalledEnhancedState {
            schema_version: 1,
            build_id: 1,
            game_version: "0.9.0".to_string(),
            tag: "enhanced-v0.9.0-b1".to_string(),
            commit_sha: "a".repeat(40),
            installed_at: "2026-12-16T00:00:00Z".to_string(),
            components: InstalledEnhancedComponents {
                core: InstalledComponentState {
                    version: "0.9.0-b1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![make_entry("lib/beatoraja-0.9.0.jar", old_core)],
                },
                deps: InstalledComponentState {
                    version: "1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![],
                },
                runtime: InstalledComponentState {
                    version: "1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![],
                },
            },
        };

        let cur_state = InstalledEnhancedState {
            schema_version: 1,
            build_id: 2,
            game_version: "0.9.0".to_string(),
            tag: "enhanced-v0.9.0-b2".to_string(),
            commit_sha: "b".repeat(40),
            installed_at: "2026-12-16T00:01:00Z".to_string(),
            components: InstalledEnhancedComponents {
                core: InstalledComponentState {
                    version: "0.9.0-b2".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![make_entry("lib/beatoraja-0.9.0.jar", new_core)],
                },
                deps: InstalledComponentState {
                    version: "2".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![make_entry("lib/added-dep.jar", added_dep)],
                },
                runtime: InstalledComponentState {
                    version: "1".to_string(),
                    sha256: "0".repeat(64),
                    managed_files: vec![],
                },
            },
        };
        write_json_atomic(&tmp.join(STATE_FILE), &cur_state).unwrap();

        let rb_snapshot = RollbackSnapshot {
            schema_version: 1,
            tx_id: "tx-rb-fixture".to_string(),
            committed_at: "2026-12-16T00:01:00Z".to_string(),
            target_build_id: 2,
            target_tag: "enhanced-v0.9.0-b2".to_string(),
            previous_state: Some(prev_state.clone()),
            restored_files: vec![RollbackBackedUpFile {
                rel_path: "lib/beatoraja-0.9.0.jar".to_string(),
                backup_rel_path: "files/lib/beatoraja-0.9.0.jar".to_string(),
                backup_sha256: sha256_bytes_hex(old_core),
                backup_size: old_core.len() as u64,
            }],
            added_files: vec!["lib/added-dep.jar".to_string()],
        };
        write_json_atomic(&tmp.join(ROLLBACK_FILE), &rb_snapshot).unwrap();

        (prev_state, cur_state, rb_snapshot)
    }

    #[test]
    fn rollback_preflight_fails_closed_on_missing_or_corrupted_backup_with_zero_mutations() {
        let old_core = b"OLD_CORE_V1";
        let new_core = b"NEW_CORE_V2";
        let added_dep = b"ADDED_DEP_V2";

        // Case A: corrupted backup file
        let tmp_corrupt =
            std::env::temp_dir().join(format!("raja-rb-corrupt-{}", Uuid::new_v4()));
        setup_rollback_fixture(&tmp_corrupt, old_core, new_core, added_dep);
        fs::write(
            tmp_corrupt.join(ROLLBACK_DIR).join("files/lib/beatoraja-0.9.0.jar"),
            b"CORRUPTED_BACKUP_BYTES",
        )
        .unwrap();

        let err = rollback_last_enhanced_update(&tmp_corrupt).unwrap_err();
        assert!(err.contains("Corrupted rollback backup"), "unexpected err: {}", err);
        assert_eq!(fs::read(tmp_corrupt.join("lib/beatoraja-0.9.0.jar")).unwrap(), new_core);
        assert_eq!(fs::read(tmp_corrupt.join("lib/added-dep.jar")).unwrap(), added_dep);
        assert_eq!(read_installed_enhanced_state(&tmp_corrupt).unwrap().unwrap().build_id, 2);
        let _ = fs::remove_dir_all(&tmp_corrupt);

        // Case B: missing backup file
        let tmp_missing =
            std::env::temp_dir().join(format!("raja-rb-missing-{}", Uuid::new_v4()));
        setup_rollback_fixture(&tmp_missing, old_core, new_core, added_dep);
        fs::remove_file(
            tmp_missing.join(ROLLBACK_DIR).join("files/lib/beatoraja-0.9.0.jar"),
        )
        .unwrap();

        let err = rollback_last_enhanced_update(&tmp_missing).unwrap_err();
        assert!(err.contains("Missing rollback backup"), "unexpected err: {}", err);
        assert_eq!(fs::read(tmp_missing.join("lib/beatoraja-0.9.0.jar")).unwrap(), new_core);
        assert_eq!(fs::read(tmp_missing.join("lib/added-dep.jar")).unwrap(), added_dep);
        assert_eq!(read_installed_enhanced_state(&tmp_missing).unwrap().unwrap().build_id, 2);
        let _ = fs::remove_dir_all(&tmp_missing);
    }

    #[test]
    fn rollback_preflight_blocks_post_install_local_modification_with_zero_mutations() {
        let old_core = b"OLD_CORE_V1";
        let new_core = b"NEW_CORE_V2";
        let added_dep = b"ADDED_DEP_V2";

        // Case A: user modified a restored file on disk
        let tmp_mod_restored =
            std::env::temp_dir().join(format!("raja-rb-mod-restored-{}", Uuid::new_v4()));
        setup_rollback_fixture(&tmp_mod_restored, old_core, new_core, added_dep);
        let user_core = b"USER_PATCHED_CORE";
        fs::write(tmp_mod_restored.join("lib/beatoraja-0.9.0.jar"), user_core).unwrap();

        let err = rollback_last_enhanced_update(&tmp_mod_restored).unwrap_err();
        assert!(err.contains("modified locally"), "unexpected err: {}", err);
        assert_eq!(
            fs::read(tmp_mod_restored.join("lib/beatoraja-0.9.0.jar")).unwrap(),
            user_core
        );
        assert_eq!(
            fs::read(tmp_mod_restored.join("lib/added-dep.jar")).unwrap(),
            added_dep
        );
        assert_eq!(
            read_installed_enhanced_state(&tmp_mod_restored).unwrap().unwrap().build_id,
            2
        );
        let _ = fs::remove_dir_all(&tmp_mod_restored);

        // Case B: user modified an added file on disk
        let tmp_mod_added =
            std::env::temp_dir().join(format!("raja-rb-mod-added-{}", Uuid::new_v4()));
        setup_rollback_fixture(&tmp_mod_added, old_core, new_core, added_dep);
        let user_dep = b"USER_CUSTOM_DEP";
        fs::write(tmp_mod_added.join("lib/added-dep.jar"), user_dep).unwrap();

        let err = rollback_last_enhanced_update(&tmp_mod_added).unwrap_err();
        assert!(err.contains("modified locally"), "unexpected err: {}", err);
        assert_eq!(
            fs::read(tmp_mod_added.join("lib/beatoraja-0.9.0.jar")).unwrap(),
            new_core
        );
        assert_eq!(
            fs::read(tmp_mod_added.join("lib/added-dep.jar")).unwrap(),
            user_dep
        );
        assert_eq!(
            read_installed_enhanced_state(&tmp_mod_added).unwrap().unwrap().build_id,
            2
        );
        let _ = fs::remove_dir_all(&tmp_mod_added);
    }

    #[test]
    fn rollback_preflight_blocks_installed_version_mismatch_with_zero_mutations() {
        let old_core = b"OLD_CORE_V1";
        let new_core = b"NEW_CORE_V2";
        let added_dep = b"ADDED_DEP_V2";

        // Case A: build_id mismatch
        let tmp_build =
            std::env::temp_dir().join(format!("raja-rb-mismatch-b-{}", Uuid::new_v4()));
        let (_, mut cur_state, _) =
            setup_rollback_fixture(&tmp_build, old_core, new_core, added_dep);
        cur_state.build_id = 99;
        write_json_atomic(&tmp_build.join(STATE_FILE), &cur_state).unwrap();

        let err = rollback_last_enhanced_update(&tmp_build).unwrap_err();
        assert!(err.contains("Rollback snapshot targets"), "unexpected err: {}", err);
        assert_eq!(fs::read(tmp_build.join("lib/beatoraja-0.9.0.jar")).unwrap(), new_core);
        assert_eq!(fs::read(tmp_build.join("lib/added-dep.jar")).unwrap(), added_dep);
        assert_eq!(read_installed_enhanced_state(&tmp_build).unwrap().unwrap().build_id, 99);
        let _ = fs::remove_dir_all(&tmp_build);

        // Case B: tag mismatch
        let tmp_tag =
            std::env::temp_dir().join(format!("raja-rb-mismatch-t-{}", Uuid::new_v4()));
        let (_, mut cur_state_tag, _) =
            setup_rollback_fixture(&tmp_tag, old_core, new_core, added_dep);
        cur_state_tag.tag = "enhanced-v0.9.0-b99".to_string();
        write_json_atomic(&tmp_tag.join(STATE_FILE), &cur_state_tag).unwrap();

        let err = rollback_last_enhanced_update(&tmp_tag).unwrap_err();
        assert!(err.contains("Rollback snapshot targets"), "unexpected err: {}", err);
        assert_eq!(fs::read(tmp_tag.join("lib/beatoraja-0.9.0.jar")).unwrap(), new_core);
        assert_eq!(fs::read(tmp_tag.join("lib/added-dep.jar")).unwrap(), added_dep);
        assert_eq!(
            read_installed_enhanced_state(&tmp_tag).unwrap().unwrap().tag,
            "enhanced-v0.9.0-b99"
        );
        let _ = fs::remove_dir_all(&tmp_tag);
    }

    #[test]
    fn rollback_crash_recovery_restores_target_build_and_preserves_rollback_snapshot_for_retry() {
        let tmp = std::env::temp_dir().join(format!("raja-rb-crash-{}", Uuid::new_v4()));
        let old_core = b"OLD_CORE_V1";
        let new_core = b"NEW_CORE_V2";
        let added_dep = b"ADDED_DEP_V2";

        let (_, cur_state, _) = setup_rollback_fixture(&tmp, old_core, new_core, added_dep);

        // Simulate an interrupted rollback tx left in phase = "applying":
        // pre-rollback target-build files were backed up, added-dep.jar was deleted,
        // and beatoraja-0.9.0.jar was partially overwritten with old_core.
        let tx_id = "rb-crash-1";
        let staging_dir = tmp.join(STAGING_DIR).join(tx_id);
        let backup_dir = tmp.join(BACKUP_DIR).join(tx_id);
        let backup_files_dir = backup_dir.join("files").join("lib");
        fs::create_dir_all(&staging_dir).unwrap();
        fs::create_dir_all(&backup_files_dir).unwrap();
        fs::write(backup_files_dir.join("beatoraja-0.9.0.jar"), new_core).unwrap();
        fs::write(backup_files_dir.join("added-dep.jar"), added_dep).unwrap();

        fs::remove_file(tmp.join("lib/added-dep.jar")).unwrap();
        fs::write(tmp.join("lib/beatoraja-0.9.0.jar"), old_core).unwrap();

        let tx = UpdateTransactionJournal {
            schema_version: 1,
            tx_id: tx_id.to_string(),
            started_at: "2026-12-16T00:02:00Z".to_string(),
            phase: "applying".to_string(),
            staging_dir: format!("{}/{}", STAGING_DIR, tx_id),
            backup_dir: format!("{}/{}", BACKUP_DIR, tx_id),
            previous_state: Some(cur_state),
            backed_up_files: vec![
                RollbackBackedUpFile {
                    rel_path: "lib/added-dep.jar".to_string(),
                    backup_rel_path: "files/lib/added-dep.jar".to_string(),
                    backup_sha256: sha256_bytes_hex(added_dep),
                    backup_size: added_dep.len() as u64,
                },
                RollbackBackedUpFile {
                    rel_path: "lib/beatoraja-0.9.0.jar".to_string(),
                    backup_rel_path: "files/lib/beatoraja-0.9.0.jar".to_string(),
                    backup_sha256: sha256_bytes_hex(new_core),
                    backup_size: new_core.len() as u64,
                },
            ],
            created_managed_files: vec![],
        };
        write_json_atomic(&tmp.join(TX_FILE), &tx).unwrap();

        // Recovery must restore pre-rollback target-build files & current_state,
        // clean tx/staging/backup dirs, and preserve .raja-enhanced-rollback* for retry.
        let recovered = recover_pending_transaction(&tmp).unwrap();
        assert!(recovered);
        assert!(!tmp.join(TX_FILE).exists());
        assert!(!staging_dir.exists());
        assert!(!backup_dir.exists());
        assert_eq!(fs::read(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap(), new_core);
        assert_eq!(fs::read(tmp.join("lib/added-dep.jar")).unwrap(), added_dep);
        assert_eq!(read_installed_enhanced_state(&tmp).unwrap().unwrap().build_id, 2);
        assert!(tmp.join(ROLLBACK_FILE).is_file());
        assert!(tmp.join(ROLLBACK_DIR).is_dir());

        // Retrying rollback now succeeds cleanly
        let res = rollback_last_enhanced_update(&tmp).unwrap();
        assert_eq!(res.restored_files, 1);
        assert_eq!(res.removed_files, 1);
        assert_eq!(res.restored_build_id, Some(1));
        assert_eq!(fs::read(tmp.join("lib/beatoraja-0.9.0.jar")).unwrap(), old_core);
        assert!(!tmp.join("lib/added-dep.jar").exists());
        assert_eq!(read_installed_enhanced_state(&tmp).unwrap().unwrap().build_id, 1);
        assert!(!tmp.join(ROLLBACK_FILE).exists());
        assert!(!tmp.join(ROLLBACK_DIR).exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn upgrade_detects_existing_untracked_file_conflict_for_newly_introduced_managed_path() {
        block_on(async {
        let tmp = std::env::temp_dir().join(format!("raja-upd-t331-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let jar_v1 = b"CORE_JAR_V1";
        let dep_v1 = b"DEP_V1";
        let rt_v1 = b"RT_V1";

        let user_extra_dep = b"USER_CUSTOM_EXTRA_DEP";
        let v2_extra_dep = b"ENHANCED_EXTRA_DEP_V2";
        let same_dep = b"SAME_DEP_CONTENT";

        let user_sha = sha256_bytes_hex(user_extra_dep);
        let v2_sha = sha256_bytes_hex(v2_extra_dep);

        // Fresh-install v1 (build_id = 1)
        let (base1, m1, urls1, _, srv1) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b1",
                    1,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", jar_v1)],
                    &[],
                    &[("lib/deps.jar", dep_v1)],
                    &[("runtime/bin/java.exe", rt_v1)],
                    vec![],
                    "0.9.0-b1",
                    "1.0.0",
                    "21.0.5",
                )
            },
            0,
        );
        let mut data = LauncherData::default();
        let cancel = AtomicBool::new(false);
        let ep1 = EndpointConfig {
            api_base_url: base1.clone(),
            allow_insecure_http_for_tests: true,
        };
        apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m1,
            &urls1,
            ApplyEnhancedOptions::default(),
            &cancel,
            false,
            &mut data,
            &ep1,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base1, srv1);

        // Write two untracked files into game_dir
        fs::write(tmp.join("lib/extra-dep.jar"), user_extra_dep).unwrap();
        fs::write(tmp.join("lib/same-dep.jar"), same_dep).unwrap();

        // Plan upgrade to v2 (build_id = 2) introducing both newly managed files
        let (base2, m2, urls2, _, srv2) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b2",
                    2,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", jar_v1)],
                    &[],
                    &[
                        ("lib/deps.jar", dep_v1),
                        ("lib/extra-dep.jar", v2_extra_dep),
                        ("lib/same-dep.jar", same_dep),
                    ],
                    &[("runtime/bin/java.exe", rt_v1)],
                    vec![],
                    "0.9.0-b1",
                    "1.0.1",
                    "21.0.5",
                )
            },
            0,
        );
        let ep2 = EndpointConfig {
            api_base_url: base2.clone(),
            allow_insecure_http_for_tests: true,
        };

        let plan = plan_enhanced_install_or_update(&tmp, &m2).unwrap();
        assert_eq!(plan.mode, "upgrade");
        assert!(
            plan.files_to_replace
                .iter()
                .any(|p| p == "lib/extra-dep.jar"),
            "expected lib/extra-dep.jar in files_to_replace: {:?}",
            plan.files_to_replace
        );
        assert_eq!(plan.conflicts.len(), 1, "conflicts: {:?}", plan.conflicts);
        assert_eq!(plan.conflicts[0].path, "lib/extra-dep.jar");
        assert_eq!(plan.conflicts[0].reason, "existing_untracked_differs");
        assert!(plan.conflicts[0].expected_sha256.is_none());
        assert_eq!(plan.conflicts[0].local_sha256, Some(user_sha));
        assert_eq!(plan.conflicts[0].target_sha256, Some(v2_sha));

        // Apply with allow_modified_overwrite: false must fail without touching disk or state
        let err = apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m2,
            &urls2,
            ApplyEnhancedOptions {
                allow_modified_overwrite: false,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep2,
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(
            err.contains("explicit overwrite confirmation is required"),
            "unexpected err: {}",
            err
        );
        assert_eq!(
            fs::read(tmp.join("lib/extra-dep.jar")).unwrap(),
            user_extra_dep
        );
        assert_eq!(
            read_installed_enhanced_state(&tmp)
                .unwrap()
                .unwrap()
                .build_id,
            1
        );

        // Apply with allow_modified_overwrite: true must succeed and allow rollback
        let res2 = apply_enhanced_install_or_update_with_endpoints(
            &tmp,
            &m2,
            &urls2,
            ApplyEnhancedOptions {
                allow_modified_overwrite: true,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data,
            &ep2,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base2, srv2);

        assert_eq!(res2.applied_build_id, 2);
        assert_eq!(
            fs::read(tmp.join("lib/extra-dep.jar")).unwrap(),
            v2_extra_dep
        );
        assert_eq!(
            fs::read(tmp.join("lib/same-dep.jar")).unwrap(),
            same_dep
        );
        assert_eq!(
            read_installed_enhanced_state(&tmp)
                .unwrap()
                .unwrap()
                .build_id,
            2
        );

        let rb = rollback_last_enhanced_update(&tmp).unwrap();
        assert_eq!(rb.restored_build_id, Some(1));
        assert_eq!(
            fs::read(tmp.join("lib/extra-dep.jar")).unwrap(),
            user_extra_dep
        );
        assert_eq!(
            read_installed_enhanced_state(&tmp)
                .unwrap()
                .unwrap()
                .build_id,
            1
        );

        let _ = fs::remove_dir_all(&tmp);
        });
    }

    fn build_synthetic_class_bytes(major: u16, super_class_internal: &str) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&0xCAFEBABEu32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes()); // minor
        out.extend_from_slice(&major.to_be_bytes()); // major
        out.extend_from_slice(&3u16.to_be_bytes()); // cp_count = 3 (entries 1..=2)
        // #1 CONSTANT_Utf8
        out.push(1);
        let sc = super_class_internal.as_bytes();
        out.extend_from_slice(&(sc.len() as u16).to_be_bytes());
        out.extend_from_slice(sc);
        // #2 CONSTANT_Class -> #1
        out.push(7);
        out.extend_from_slice(&1u16.to_be_bytes());
        // access_flags, this_class, super_class
        out.extend_from_slice(&0x0021u16.to_be_bytes());
        out.extend_from_slice(&2u16.to_be_bytes());
        out.extend_from_slice(&2u16.to_be_bytes());
        out
    }

    #[test]
    fn standalone_runtime_install_distinct_exe_dir_preserves_files_and_syncs_enhanced_plan() {
        block_on(async {
        let root = std::env::temp_dir().join(format!("raja-rt-s1-{}", Uuid::new_v4()));
        let exe_dir = root.join("launcher-exe");
        let game_dir = root.join("game-dir");
        fs::create_dir_all(exe_dir.join("runtime/everything")).unwrap();
        fs::create_dir_all(game_dir.join("runtime/everything")).unwrap();

        let exe_es = b"EXE_ES_EXE";
        let game_es = b"GAME_ES_EXE";
        let rt_license = b"USER_RUNTIME_LICENSE";
        let rt_readme = b"USER_RUNTIME_README";
        let config_sys = b"{\"resolution\":\"1920x1080\"}";
        let legacy_jar = b"LEGACY_BEATORAJA_JAR";

        fs::write(exe_dir.join("runtime/everything/es.exe"), exe_es).unwrap();
        fs::write(game_dir.join("runtime/everything/es.exe"), game_es).unwrap();
        fs::write(game_dir.join("runtime/LICENSE"), rt_license).unwrap();
        fs::write(game_dir.join("runtime/readme.txt"), rt_readme).unwrap();
        fs::write(game_dir.join("config_sys.json"), config_sys).unwrap();
        fs::write(game_dir.join("beatoraja.jar"), legacy_jar).unwrap();

        let core_bytes = b"CORE_V1";
        let dep_bytes = b"DEP_V1";
        let java_bytes = b"JAVA_EXE_17";
        let release_bytes =
            b"JAVA_VERSION=\"17.0.10\"\nIMPLEMENTOR=\"BellSoft\"\nMODULES=\"java.base javafx.controls javafx.graphics\"\n";

        let (base_url, manifest, asset_urls, _, srv) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b1",
                    1,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", core_bytes)],
                    &[],
                    &[("lib/gdx.jar", dep_bytes)],
                    &[
                        ("runtime/bin/java.exe", java_bytes),
                        ("runtime/release", release_bytes),
                    ],
                    vec![],
                    "0.9.0-b1",
                    "1.0.0",
                    "17.0.10",
                )
            },
            0,
        );
        let endpoints = EndpointConfig {
            api_base_url: base_url.clone(),
            allow_insecure_http_for_tests: true,
        };

        let status = check_bundled_runtime_status_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            false,
            &endpoints,
        )
        .await
        .unwrap();
        assert!(!status.bundled_exists);
        assert_eq!(
            PathBuf::from(&status.install_target_dir),
            game_dir.join("runtime")
        );

        let cancel = AtomicBool::new(false);
        let stages = std::sync::Mutex::new(Vec::new());
        let res = install_bundled_runtime_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            &manifest,
            &asset_urls.runtime,
            None,
            false,
            &cancel,
            || false,
            &endpoints,
            |evt| {
                assert_eq!(evt.scope, "runtime");
                stages.lock().unwrap().push(evt.stage.clone());
            },
        )
        .await
        .unwrap();

        stop_mock_server(&base_url, srv);

        assert_eq!(PathBuf::from(&res.runtime_dir), game_dir.join("runtime"));
        assert!(res.installed_runtime.exists);
        assert_eq!(res.installed_runtime.version, "17.0.10");
        assert!(stages.lock().unwrap().iter().any(|s| s == "completed"));

        let discovered = crate::runtime::discover_runtimes_with_exe_dir(&exe_dir, &game_dir, None);
        let bundled = discovered.iter().find(|r| r.source == "bundled").unwrap();
        assert!(bundled.exists);
        assert_eq!(PathBuf::from(&bundled.home_dir), game_dir.join("runtime"));

        // Protected/preserved files untouched
        assert_eq!(fs::read(exe_dir.join("runtime/everything/es.exe")).unwrap(), exe_es);
        assert_eq!(fs::read(game_dir.join("runtime/everything/es.exe")).unwrap(), game_es);
        assert_eq!(fs::read(game_dir.join("runtime/LICENSE")).unwrap(), rt_license);
        assert_eq!(fs::read(game_dir.join("runtime/readme.txt")).unwrap(), rt_readme);
        assert_eq!(fs::read(game_dir.join("config_sys.json")).unwrap(), config_sys);
        assert_eq!(fs::read(game_dir.join("beatoraja.jar")).unwrap(), legacy_jar);

        // .raja-enhanced-state.json must be absent, .raja-runtime-state.json must be present
        assert!(!game_dir.join(STATE_FILE).exists());
        let rt_state = read_standalone_runtime_state(&game_dir).unwrap().unwrap();
        assert_eq!(rt_state.schema_version, 1);
        assert_eq!(rt_state.tag, manifest.tag);
        assert_eq!(rt_state.version, manifest.components.runtime.version);

        // Subsequent plan_enhanced_install_or_update sees 0 runtime conflicts and omits "runtime"
        let plan = plan_enhanced_install_or_update(&game_dir, &manifest).unwrap();
        assert!(
            plan.conflicts
                .iter()
                .all(|c| !c.path.to_ascii_lowercase().starts_with("runtime/")),
            "unexpected runtime conflicts: {:?}",
            plan.conflicts
        );
        assert!(
            !plan.components_to_download.iter().any(|c| c == "runtime"),
            "runtime should not need download: {:?}",
            plan.components_to_download
        );

        let _ = fs::remove_dir_all(&root);
        });
    }

    #[test]
    fn standalone_runtime_compatibility_checks_java_21_vs_java_17_jars() {
        block_on(async {
        let root = std::env::temp_dir().join(format!("raja-rt-compat-{}", Uuid::new_v4()));
        let exe_dir = root.join("exe");
        let game_dir_21 = root.join("game21");
        let game_dir_17 = root.join("game17");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(&game_dir_21).unwrap();
        fs::create_dir_all(&game_dir_17).unwrap();

        let class_21 = build_synthetic_class_bytes(65, "javafx/application/Application");
        let class_17 = build_synthetic_class_bytes(61, "javafx/application/Application");
        let jar_21_bytes = build_zip_bytes(&[("bms/player/beatoraja/MainLoader.class", &class_21)]);
        let jar_17_bytes = build_zip_bytes(&[("bms/player/beatoraja/MainLoader.class", &class_17)]);
        fs::write(game_dir_21.join("beatoraja-21.jar"), &jar_21_bytes).unwrap();
        fs::write(game_dir_17.join("beatoraja-17.jar"), &jar_17_bytes).unwrap();

        let java_bytes = b"JAVA_EXE_17";
        let release_bytes =
            b"JAVA_VERSION=\"17.0.10\"\nMODULES=\"java.base javafx.controls javafx.graphics\"\n";

        let (base_url, manifest, asset_urls, _, srv) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b1",
                    1,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", b"CORE")],
                    &[],
                    &[("lib/gdx.jar", b"DEP")],
                    &[
                        ("runtime/bin/java.exe", java_bytes),
                        ("runtime/release", release_bytes),
                    ],
                    vec![],
                    "0.9.0-b1",
                    "1.0.0",
                    "17.0.10",
                )
            },
            0,
        );
        let endpoints = EndpointConfig {
            api_base_url: base_url.clone(),
            allow_insecure_http_for_tests: true,
        };

        let status_21 = check_bundled_runtime_status_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir_21),
            Some("beatoraja-21.jar"),
            false,
            &endpoints,
        )
        .await
        .unwrap();
        assert_eq!(status_21.target_core_play_java_major, Some(21));
        assert!(status_21.target_core_compatibility_warning.is_some());

        let status_17 = check_bundled_runtime_status_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir_17),
            Some("beatoraja-17.jar"),
            false,
            &endpoints,
        )
        .await
        .unwrap();
        assert_eq!(status_17.target_core_play_java_major, Some(17));
        assert!(status_17.target_core_compatibility_warning.is_none());

        let cancel = AtomicBool::new(false);
        let res_21 = install_bundled_runtime_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir_21),
            Some("beatoraja-21.jar"),
            &manifest,
            &asset_urls.runtime,
            None,
            false,
            &cancel,
            || false,
            &endpoints,
            |_| {},
        )
        .await
        .unwrap();
        assert!(!res_21.compatible_with_play);
        assert!(res_21.play_incompatibility_reason.is_some());

        let res_17 = install_bundled_runtime_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir_17),
            Some("beatoraja-17.jar"),
            &manifest,
            &asset_urls.runtime,
            None,
            false,
            &cancel,
            || false,
            &endpoints,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base_url, srv);
        assert!(res_17.compatible_with_play);
        assert!(res_17.play_incompatibility_reason.is_none());

        let _ = fs::remove_dir_all(&root);
        });
    }

    #[test]
    fn standalone_runtime_existing_detection_update_available_refuses_overwrite_and_missing_dir() {
        block_on(async {
        let root = std::env::temp_dir().join(format!("raja-rt-exist-{}", Uuid::new_v4()));
        let exe_dir = root.join("exe");
        let game_dir = root.join("game");
        let missing_dir = root.join("does-not-exist");
        fs::create_dir_all(exe_dir.join("runtime/bin")).unwrap();
        fs::create_dir_all(&game_dir).unwrap();

        // Pre-existing v1 bundled runtime in exe_dir/runtime
        fs::write(exe_dir.join("runtime/bin/java.exe"), b"JAVA_V1").unwrap();
        fs::write(
            exe_dir.join("runtime/release"),
            b"JAVA_VERSION=\"17.0.9\"\nMODULES=\"java.base javafx.controls\"\n",
        )
        .unwrap();

        let (base_v2, manifest_v2, urls_v2, _, srv_v2) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b2",
                    2,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", b"CORE_V2")],
                    &[],
                    &[("lib/gdx.jar", b"DEP_V2")],
                    &[
                        ("runtime/bin/java.exe", b"JAVA_V2"),
                        ("runtime/release", b"JAVA_VERSION=\"17.0.10\"\n"),
                    ],
                    vec![],
                    "0.9.0-b2",
                    "1.0.0",
                    "17.0.10",
                )
            },
            0,
        );
        let ep_v2 = EndpointConfig {
            api_base_url: base_v2.clone(),
            allow_insecure_http_for_tests: true,
        };

        // Missing/non-dir game_dir returns clean error
        let missing_err = check_bundled_runtime_status_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&missing_dir),
            None,
            false,
            &ep_v2,
        )
        .await
        .unwrap_err();
        assert!(missing_err.contains("Game directory not found"), "err={}", missing_err);

        let cancel = AtomicBool::new(false);
        let install_missing_err = install_bundled_runtime_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&missing_dir),
            None,
            &manifest_v2,
            &urls_v2.runtime,
            None,
            false,
            &cancel,
            || false,
            &ep_v2,
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(
            install_missing_err.contains("Game directory not found"),
            "err={}",
            install_missing_err
        );

        // Existing exe_dir/runtime sets bundled_exists == true and detects update_available == true on v2 manifest
        let status = check_bundled_runtime_status_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            false,
            &ep_v2,
        )
        .await
        .unwrap();
        assert!(status.bundled_exists);
        assert!(status.update_available);
        assert_eq!(
            PathBuf::from(&status.bundled_home_dir),
            exe_dir.join("runtime")
        );

        // allow_update_existing == false refuses overwrite
        let overwrite_err = install_bundled_runtime_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            &manifest_v2,
            &urls_v2.runtime,
            None,
            false,
            &cancel,
            || false,
            &ep_v2,
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(
            overwrite_err.contains("already exists"),
            "unexpected err: {}",
            overwrite_err
        );

        stop_mock_server(&base_v2, srv_v2);
        let _ = fs::remove_dir_all(&root);
        });
    }

    #[test]
    fn standalone_runtime_sha256_mismatch_fails_closed_cleans_staging_and_preserves_files() {
        block_on(async {
        let root = std::env::temp_dir().join(format!("raja-rt-sha-{}", Uuid::new_v4()));
        let exe_dir = root.join("exe");
        let game_dir = root.join("game");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(game_dir.join("runtime/everything")).unwrap();
        let es_bytes = b"KEEP_EVERYTHING_ES";
        fs::write(game_dir.join("runtime/everything/es.exe"), es_bytes).unwrap();

        let (base_url, manifest, asset_urls, _, srv) = build_routes_for_server(
            |b| {
                let (m, urls, mut routes) = build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b1",
                    1,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", b"CORE")],
                    &[],
                    &[("lib/gdx.jar", b"DEP")],
                    &[("runtime/bin/java.exe", b"GOOD_JAVA")],
                    vec![],
                    "0.9.0-b1",
                    "1.0.0",
                    "17.0.10",
                );
                let bad_zip = build_zip_bytes(&[("runtime/bin/java.exe", b"TAMPERED!")]);
                let rt_path = format!("/assets/{}", m.components.runtime.asset);
                routes.insert(rt_path, (200, "application/zip".to_string(), bad_zip));
                (m, urls, routes)
            },
            0,
        );
        let endpoints = EndpointConfig {
            api_base_url: base_url.clone(),
            allow_insecure_http_for_tests: true,
        };
        let cancel = AtomicBool::new(false);
        let err = install_bundled_runtime_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            &manifest,
            &asset_urls.runtime,
            None,
            false,
            &cancel,
            || false,
            &endpoints,
            |_| {},
        )
        .await
        .unwrap_err();
        stop_mock_server(&base_url, srv);

        assert!(
            err.contains("SHA-256") || err.contains("size mismatch") || err.contains("exceeded"),
            "unexpected err: {}",
            err
        );
        assert_eq!(fs::read(game_dir.join("runtime/everything/es.exe")).unwrap(), es_bytes);
        assert!(!game_dir.join("runtime/bin/java.exe").exists());
        assert!(!game_dir.join(RUNTIME_STATE_FILE).exists());
        let has_leftover_staging = fs::read_dir(&game_dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with(".raja-runtime-staging-"));
        assert!(!has_leftover_staging, "staging directory was not cleaned up");

        let _ = fs::remove_dir_all(&root);
        });
    }

    #[test]
    fn standalone_runtime_update_existing_prunes_preserves_and_updates_states_and_rollback() {
        block_on(async {
        let root = std::env::temp_dir().join(format!("raja-rt-upd-{}", Uuid::new_v4()));
        let exe_dir = root.join("exe");
        let game_dir = root.join("game");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(game_dir.join("runtime/everything")).unwrap();

        let es_bytes = b"ES_EXE_KEEP";
        let lic_bytes = b"LICENSE_KEEP";
        let readme_bytes = b"README_KEEP";
        let user_extra_bytes = b"USER_EXTRA_KEEP";
        fs::write(game_dir.join("runtime/everything/es.exe"), es_bytes).unwrap();
        fs::write(game_dir.join("runtime/LICENSE"), lic_bytes).unwrap();
        fs::write(game_dir.join("runtime/readme.txt"), readme_bytes).unwrap();
        fs::write(game_dir.join("runtime/custom-user-note.txt"), user_extra_bytes).unwrap();

        // Install v1
        let (base1, m1, urls1, _, srv1) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b1",
                    1,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", b"CORE_V1")],
                    &[],
                    &[("lib/gdx.jar", b"DEP_V1")],
                    &[
                        ("runtime/bin/java.exe", b"JAVA_V1"),
                        ("runtime/lib/old-only.txt", b"OLD_V1"),
                        ("runtime/release", b"JAVA_VERSION=\"17.0.9\"\n"),
                    ],
                    vec![],
                    "0.9.0-b1",
                    "1.0.0",
                    "17.0.9",
                )
            },
            0,
        );
        let ep1 = EndpointConfig {
            api_base_url: base1.clone(),
            allow_insecure_http_for_tests: true,
        };
        let cancel = AtomicBool::new(false);
        install_bundled_runtime_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            &m1,
            &urls1.runtime,
            None,
            false,
            &cancel,
            || false,
            &ep1,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base1, srv1);
        assert!(game_dir.join("runtime/lib/old-only.txt").is_file());

        // Check v1 status -> up to date
        let (base2, m2, urls2, _, srv2) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b2",
                    2,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", b"CORE_V2")],
                    &[],
                    &[("lib/gdx.jar", b"DEP_V2")],
                    &[
                        ("runtime/bin/java.exe", b"JAVA_V2"),
                        ("runtime/lib/new-v2.txt", b"NEW_V2"),
                        ("runtime/release", b"JAVA_VERSION=\"17.0.10\"\n"),
                    ],
                    vec![],
                    "0.9.0-b2",
                    "1.0.0",
                    "17.0.10",
                )
            },
            0,
        );
        let ep2 = EndpointConfig {
            api_base_url: base2.clone(),
            allow_insecure_http_for_tests: true,
        };

        let status2 = check_bundled_runtime_status_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            false,
            &ep2,
        )
        .await
        .unwrap();
        assert!(status2.bundled_exists);
        assert!(status2.update_available);
        assert_eq!(status2.installed_runtime_version.as_deref(), Some("17.0.9"));

        // Update existing v1 -> v2 (standalone mode: .raja-enhanced-state.json still absent)
        let res2 = install_bundled_runtime_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            &m2,
            &urls2.runtime,
            None,
            true,
            &cancel,
            || false,
            &ep2,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(res2.installed_runtime.version, "17.0.10");
        assert!(!game_dir.join("runtime/lib/old-only.txt").exists());
        assert_eq!(fs::read(game_dir.join("runtime/lib/new-v2.txt")).unwrap(), b"NEW_V2");
        assert_eq!(fs::read(game_dir.join("runtime/everything/es.exe")).unwrap(), es_bytes);
        assert_eq!(fs::read(game_dir.join("runtime/LICENSE")).unwrap(), lic_bytes);
        assert_eq!(fs::read(game_dir.join("runtime/readme.txt")).unwrap(), readme_bytes);
        assert_eq!(fs::read(game_dir.join("runtime/custom-user-note.txt")).unwrap(), user_extra_bytes);
        assert!(!game_dir.join(STATE_FILE).exists());

        let rt_state2 = read_standalone_runtime_state(&game_dir).unwrap().unwrap();
        assert_eq!(rt_state2.build_id, 2);
        assert_eq!(rt_state2.version, m2.components.runtime.version);

        // Now test updating when .raja-enhanced-state.json ALREADY exists:
        // write v1-like .raja-enhanced-state.json with custom core/deps, then apply v2 runtime update
        let fake_enh_state = build_installed_state(&m1);
        write_json_atomic(&game_dir.join(STATE_FILE), &fake_enh_state).unwrap();
        install_bundled_runtime_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            &m2,
            &urls2.runtime,
            None,
            true,
            &cancel,
            || false,
            &ep2,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base2, srv2);

        let after_enh = read_installed_enhanced_state(&game_dir).unwrap().unwrap();
        assert_eq!(after_enh.build_id, m1.build_id);
        assert_eq!(after_enh.tag, m1.tag);
        assert_eq!(after_enh.commit_sha, m1.commit_sha);
        assert_eq!(after_enh.components.core, fake_enh_state.components.core);
        assert_eq!(after_enh.components.deps, fake_enh_state.components.deps);
        assert_eq!(
            after_enh.components.runtime.version,
            m2.components.runtime.version
        );
        assert_eq!(
            after_enh.components.runtime.sha256,
            m2.components.runtime.sha256
        );
        assert_eq!(
            after_enh.components.runtime.managed_files,
            m2.components.runtime.managed_files
        );

        // Verify rollback on mid-copy failure restores existing files and removes newly created files
        let extract_dir = root.join("fail-extract");
        let backup_dir = root.join("fail-backup");
        fs::create_dir_all(extract_dir.join("runtime/bin")).unwrap();
        fs::create_dir_all(&backup_dir).unwrap();
        fs::write(extract_dir.join("runtime/bin/java.exe"), b"BROKEN_PARTIAL").unwrap();
        let fail_entries = vec![
            make_entry("runtime/bin/java.exe", b"BROKEN_PARTIAL"),
            make_entry("runtime/lib/new-created.txt", b"NEW_CREATED"),
        ];
        let prune_v2 = vec!["runtime/lib/new-v2.txt".to_string()];
        let rollback_err = commit_staged_runtime(
            &game_dir,
            &extract_dir,
            &backup_dir,
            &fail_entries,
            &prune_v2,
            &cancel,
        )
        .unwrap_err();
        assert!(rollback_err.contains("Failed installing runtime file"));
        assert_eq!(fs::read(game_dir.join("runtime/bin/java.exe")).unwrap(), b"JAVA_V2");
        assert_eq!(fs::read(game_dir.join("runtime/lib/new-v2.txt")).unwrap(), b"NEW_V2");
        assert!(!game_dir.join("runtime/lib/new-created.txt").exists());

        let _ = fs::remove_dir_all(&root);
        });
    }

    #[test]
    fn standalone_runtime_pure_portable_exe_mode_installs_and_updates_without_game_dir() {
        block_on(async {
        let root = std::env::temp_dir().join(format!("raja-rt-portable-{}", Uuid::new_v4()));
        let exe_dir = root.join("portable-exe");
        fs::create_dir_all(&exe_dir).unwrap();

        let (base1, m1, urls1, _, srv1) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b1",
                    1,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", b"CORE_V1")],
                    &[],
                    &[("lib/gdx.jar", b"DEP_V1")],
                    &[
                        ("runtime/bin/java.exe", b"PORTABLE_JAVA_V1"),
                        ("runtime/release", b"JAVA_VERSION=\"17.0.9\"\n"),
                    ],
                    vec![],
                    "0.9.0-b1",
                    "1.0.0",
                    "17.0.9",
                )
            },
            0,
        );
        let ep1 = EndpointConfig {
            api_base_url: base1.clone(),
            allow_insecure_http_for_tests: true,
        };

        let status1 = check_bundled_runtime_status_with_endpoints_and_exe_dir(
            &exe_dir,
            None,
            None,
            false,
            &ep1,
        )
        .await
        .unwrap();
        assert!(!status1.bundled_exists);
        assert_eq!(
            PathBuf::from(&status1.install_target_dir),
            exe_dir.join("runtime")
        );

        let cancel = AtomicBool::new(false);
        let res1 = install_bundled_runtime_with_endpoints_and_exe_dir(
            &exe_dir,
            None,
            None,
            &m1,
            &urls1.runtime,
            None,
            false,
            &cancel,
            || false,
            &ep1,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base1, srv1);
        assert_eq!(PathBuf::from(&res1.runtime_dir), exe_dir.join("runtime"));
        assert!(res1.installed_runtime.exists);
        assert!(exe_dir.join(RUNTIME_STATE_FILE).is_file());
        assert!(!exe_dir.join(STATE_FILE).exists());

        // Update portable runtime v1 -> v2 with game_dir: None
        let (base2, m2, urls2, _, srv2) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b2",
                    2,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", b"CORE_V2")],
                    &[],
                    &[("lib/gdx.jar", b"DEP_V2")],
                    &[
                        ("runtime/bin/java.exe", b"PORTABLE_JAVA_V2"),
                        ("runtime/release", b"JAVA_VERSION=\"17.0.10\"\n"),
                    ],
                    vec![],
                    "0.9.0-b2",
                    "1.0.0",
                    "17.0.10",
                )
            },
            0,
        );
        let ep2 = EndpointConfig {
            api_base_url: base2.clone(),
            allow_insecure_http_for_tests: true,
        };

        let status2 = check_bundled_runtime_status_with_endpoints_and_exe_dir(
            &exe_dir,
            None,
            None,
            false,
            &ep2,
        )
        .await
        .unwrap();
        assert!(status2.bundled_exists);
        assert!(status2.update_available);

        let res2 = install_bundled_runtime_with_endpoints_and_exe_dir(
            &exe_dir,
            None,
            None,
            &m2,
            &urls2.runtime,
            None,
            true,
            &cancel,
            || false,
            &ep2,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base2, srv2);
        assert_eq!(res2.installed_runtime.version, "17.0.10");
        assert_eq!(
            fs::read(exe_dir.join("runtime/bin/java.exe")).unwrap(),
            b"PORTABLE_JAVA_V2"
        );
        assert!(!exe_dir.join(STATE_FILE).exists());

        let _ = fs::remove_dir_all(&root);
        });
    }

    #[test]
    fn standalone_runtime_commit_state_write_failure_rolls_back_files_and_both_json_states() {
        let root = std::env::temp_dir().join(format!("raja-rt-state-rb-{}", Uuid::new_v4()));
        let target_root = root.join("game");
        fs::create_dir_all(target_root.join("runtime/bin")).unwrap();
        fs::create_dir_all(target_root.join("runtime/lib")).unwrap();

        let java_v1 = b"JAVA_V1";
        let release_v1 = b"JAVA_VERSION=\"17.0.9\"\n";
        let old_only_v1 = b"OLD_ONLY_V1";
        fs::write(target_root.join("runtime/bin/java.exe"), java_v1).unwrap();
        fs::write(target_root.join("runtime/release"), release_v1).unwrap();
        fs::write(target_root.join("runtime/lib/old-only.txt"), old_only_v1).unwrap();

        let v1_entries = vec![
            make_entry("runtime/bin/java.exe", java_v1),
            make_entry("runtime/release", release_v1),
            make_entry("runtime/lib/old-only.txt", old_only_v1),
        ];
        let v1_enh_state = InstalledEnhancedState {
            schema_version: 1,
            build_id: 1,
            game_version: "0.9.0".to_string(),
            tag: "enhanced-v0.9.0-b1".to_string(),
            commit_sha: "deadbeef".to_string(),
            installed_at: "2026-01-01T00:00:00Z".to_string(),
            components: InstalledEnhancedComponents {
                core: InstalledComponentState {
                    version: "0.9.0".to_string(),
                    sha256: "core_sha".to_string(),
                    managed_files: vec![],
                },
                deps: InstalledComponentState {
                    version: "1.0.0".to_string(),
                    sha256: "deps_sha".to_string(),
                    managed_files: vec![],
                },
                runtime: InstalledComponentState {
                    version: "17.0.9".to_string(),
                    sha256: "rt_v1_sha".to_string(),
                    managed_files: v1_entries.clone(),
                },
            },
        };
        write_json_atomic(&target_root.join(STATE_FILE), &v1_enh_state).unwrap();

        let java_v2 = b"JAVA_V2";
        let release_v2 = b"JAVA_VERSION=\"17.0.10\"\n";
        let new_only_v2 = b"NEW_ONLY_V2";
        let v2_entries = vec![
            make_entry("runtime/bin/java.exe", java_v2),
            make_entry("runtime/release", release_v2),
            make_entry("runtime/lib/new-only.txt", new_only_v2),
        ];
        let prune_targets = vec!["runtime/lib/old-only.txt".to_string()];
        let cancel = AtomicBool::new(false);

        let stage_v2 = |staging_dir: &Path| {
            let extract_dir = staging_dir.join("extracted");
            let backup_dir = staging_dir.join("backup");
            fs::create_dir_all(extract_dir.join("runtime/bin")).unwrap();
            fs::create_dir_all(extract_dir.join("runtime/lib")).unwrap();
            fs::create_dir_all(&backup_dir).unwrap();
            fs::write(extract_dir.join("runtime/bin/java.exe"), java_v2).unwrap();
            fs::write(extract_dir.join("runtime/release"), release_v2).unwrap();
            fs::write(extract_dir.join("runtime/lib/new-only.txt"), new_only_v2).unwrap();
            (extract_dir, backup_dir)
        };

        // Case A: No pre-existing .raja-runtime-state.json; .raja-runtime-state.json succeeds,
        // then .raja-enhanced-state.json fails -> removes newly written .raja-runtime-state.json
        // and rolls back all runtime files + .raja-enhanced-state.json to v1.
        let staging_a = target_root.join(".raja-runtime-staging-a");
        let (extract_a, backup_a) = stage_v2(&staging_a);
        {
            let mut guard_a = RuntimeStagingDirGuard::new(staging_a.clone());
            let err = commit_staged_runtime_with_states(
                &target_root,
                &extract_a,
                &backup_a,
                &v2_entries,
                &prune_targets,
                true,
                &cancel,
                &mut guard_a,
                |_| {
                    let rt_v2 = InstalledStandaloneRuntimeState {
                        schema_version: 1,
                        tag: "enhanced-v0.9.0-b2".to_string(),
                        build_id: 2,
                        version: "17.0.10".to_string(),
                        sha256: "rt_v2_sha".to_string(),
                        installed_at: "2026-01-02T00:00:00Z".to_string(),
                        managed_files: v2_entries.clone(),
                    };
                    write_json_atomic(&target_root.join(RUNTIME_STATE_FILE), &rt_v2)?;
                    Err("injected enhanced state write failure".to_string())
                },
            )
            .unwrap_err();
            assert!(err.contains("injected enhanced state write failure"));
        }
        assert!(!staging_a.exists(), "staging_a should be cleaned up after clean rollback");
        assert!(!target_root.join(RUNTIME_STATE_FILE).exists());
        assert_eq!(fs::read(target_root.join("runtime/bin/java.exe")).unwrap(), java_v1);
        assert_eq!(fs::read(target_root.join("runtime/release")).unwrap(), release_v1);
        assert_eq!(fs::read(target_root.join("runtime/lib/old-only.txt")).unwrap(), old_only_v1);
        assert!(!target_root.join("runtime/lib/new-only.txt").exists());
        assert_eq!(
            read_installed_enhanced_state(&target_root).unwrap().unwrap().build_id,
            1
        );

        // Now write pre-existing v1 .raja-runtime-state.json
        let v1_rt_state = InstalledStandaloneRuntimeState {
            schema_version: 1,
            tag: "enhanced-v0.9.0-b1".to_string(),
            build_id: 1,
            version: "17.0.9".to_string(),
            sha256: "rt_v1_sha".to_string(),
            installed_at: "2026-01-01T00:00:00Z".to_string(),
            managed_files: v1_entries.clone(),
        };
        write_json_atomic(&target_root.join(RUNTIME_STATE_FILE), &v1_rt_state).unwrap();

        // Case B: Failing .raja-runtime-state.json write directly
        let staging_b = target_root.join(".raja-runtime-staging-b");
        let (extract_b, backup_b) = stage_v2(&staging_b);
        {
            let mut guard_b = RuntimeStagingDirGuard::new(staging_b.clone());
            let err = commit_staged_runtime_with_states(
                &target_root,
                &extract_b,
                &backup_b,
                &v2_entries,
                &prune_targets,
                true,
                &cancel,
                &mut guard_b,
                |_| Err("injected runtime state write failure".to_string()),
            )
            .unwrap_err();
            assert!(err.contains("injected runtime state write failure"));
        }
        assert!(!staging_b.exists());
        assert_eq!(fs::read(target_root.join("runtime/bin/java.exe")).unwrap(), java_v1);
        assert_eq!(fs::read(target_root.join("runtime/release")).unwrap(), release_v1);
        assert_eq!(fs::read(target_root.join("runtime/lib/old-only.txt")).unwrap(), old_only_v1);
        assert!(!target_root.join("runtime/lib/new-only.txt").exists());
        assert_eq!(
            read_standalone_runtime_state(&target_root).unwrap().unwrap().build_id,
            1
        );
        assert_eq!(
            read_installed_enhanced_state(&target_root).unwrap().unwrap().build_id,
            1
        );

        // Case C: Pre-existing v1 .raja-runtime-state.json overwritten with v2, THEN
        // .raja-enhanced-state.json write fails -> both JSON states + all files roll back to v1!
        let staging_c = target_root.join(".raja-runtime-staging-c");
        let (extract_c, backup_c) = stage_v2(&staging_c);
        {
            let mut guard_c = RuntimeStagingDirGuard::new(staging_c.clone());
            let err = commit_staged_runtime_with_states(
                &target_root,
                &extract_c,
                &backup_c,
                &v2_entries,
                &prune_targets,
                true,
                &cancel,
                &mut guard_c,
                |_| {
                    let rt_v2 = InstalledStandaloneRuntimeState {
                        schema_version: 1,
                        tag: "enhanced-v0.9.0-b2".to_string(),
                        build_id: 2,
                        version: "17.0.10".to_string(),
                        sha256: "rt_v2_sha".to_string(),
                        installed_at: "2026-01-02T00:00:00Z".to_string(),
                        managed_files: v2_entries.clone(),
                    };
                    write_json_atomic(&target_root.join(RUNTIME_STATE_FILE), &rt_v2)?;
                    Err("injected enhanced state failure after runtime state".to_string())
                },
            )
            .unwrap_err();
            assert!(err.contains("injected enhanced state failure after runtime state"));
        }
        assert!(!staging_c.exists());
        assert_eq!(fs::read(target_root.join("runtime/bin/java.exe")).unwrap(), java_v1);
        assert_eq!(fs::read(target_root.join("runtime/release")).unwrap(), release_v1);
        assert_eq!(fs::read(target_root.join("runtime/lib/old-only.txt")).unwrap(), old_only_v1);
        assert!(!target_root.join("runtime/lib/new-only.txt").exists());
        let rt_after = read_standalone_runtime_state(&target_root).unwrap().unwrap();
        assert_eq!(rt_after.build_id, 1);
        assert_eq!(rt_after.version, "17.0.9");
        let enh_after = read_installed_enhanced_state(&target_root).unwrap().unwrap();
        assert_eq!(enh_after.build_id, 1);
        assert_eq!(enh_after.components.runtime.version, "17.0.9");

        // Case D: Missing java.exe after commit triggers rollback before state writes
        let staging_d = target_root.join(".raja-runtime-staging-d");
        let extract_d = staging_d.join("extracted");
        let backup_d = staging_d.join("backup");
        fs::create_dir_all(extract_d.join("runtime/lib")).unwrap();
        fs::create_dir_all(&backup_d).unwrap();
        fs::write(extract_d.join("runtime/lib/new-only.txt"), new_only_v2).unwrap();
        let no_java_entries = vec![make_entry("runtime/lib/new-only.txt", new_only_v2)];
        let prune_java = vec![
            "runtime/bin/java.exe".to_string(),
            "runtime/lib/old-only.txt".to_string(),
        ];
        {
            let mut guard_d = RuntimeStagingDirGuard::new(staging_d.clone());
            let mut writer_called = false;
            let err = commit_staged_runtime_with_states(
                &target_root,
                &extract_d,
                &backup_d,
                &no_java_entries,
                &prune_java,
                true,
                &cancel,
                &mut guard_d,
                |_| {
                    writer_called = true;
                    Ok(())
                },
            )
            .unwrap_err();
            assert!(!writer_called, "write_states must not run if java.exe is missing");
            assert!(err.contains("was not found"));
        }
        assert_eq!(fs::read(target_root.join("runtime/bin/java.exe")).unwrap(), java_v1);
        assert_eq!(fs::read(target_root.join("runtime/lib/old-only.txt")).unwrap(), old_only_v1);
        assert!(!target_root.join("runtime/lib/new-only.txt").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn standalone_runtime_commit_rollback_failure_preserves_backup_dir_and_mentions_path() {
        let root = std::env::temp_dir().join(format!("raja-rt-rb-fail-{}", Uuid::new_v4()));
        let target_root = root.join("game");
        fs::create_dir_all(target_root.join("runtime/bin")).unwrap();
        fs::create_dir_all(target_root.join("runtime/lib")).unwrap();

        let java_v1 = b"JAVA_V1";
        let replaced_v1 = b"REPLACED_V1";
        let old_only_v1 = b"OLD_ONLY_V1";
        fs::write(target_root.join("runtime/bin/java.exe"), java_v1).unwrap();
        fs::write(target_root.join("runtime/lib/replaced.txt"), replaced_v1).unwrap();
        fs::write(target_root.join("runtime/lib/old-only.txt"), old_only_v1).unwrap();

        let v1_entries = vec![
            make_entry("runtime/bin/java.exe", java_v1),
            make_entry("runtime/lib/replaced.txt", replaced_v1),
            make_entry("runtime/lib/old-only.txt", old_only_v1),
        ];
        let v1_rt_state = InstalledStandaloneRuntimeState {
            schema_version: 1,
            tag: "enhanced-v0.9.0-b1".to_string(),
            build_id: 1,
            version: "17.0.9".to_string(),
            sha256: "rt_v1_sha".to_string(),
            installed_at: "2026-01-01T00:00:00Z".to_string(),
            managed_files: v1_entries,
        };
        write_json_atomic(&target_root.join(RUNTIME_STATE_FILE), &v1_rt_state).unwrap();

        let staging_dir = target_root.join(".raja-runtime-staging-preserve");
        let extract_dir = staging_dir.join("extracted");
        let backup_dir = staging_dir.join("backup");
        fs::create_dir_all(extract_dir.join("runtime/bin")).unwrap();
        fs::create_dir_all(extract_dir.join("runtime/lib")).unwrap();
        fs::create_dir_all(&backup_dir).unwrap();

        let java_v2 = b"JAVA_V2";
        let replaced_v2 = b"REPLACED_V2";
        let new_v2 = b"NEW_V2";
        fs::write(extract_dir.join("runtime/bin/java.exe"), java_v2).unwrap();
        fs::write(extract_dir.join("runtime/lib/replaced.txt"), replaced_v2).unwrap();
        fs::write(extract_dir.join("runtime/lib/new-v2.txt"), new_v2).unwrap();

        let v2_entries = vec![
            make_entry("runtime/bin/java.exe", java_v2),
            make_entry("runtime/lib/replaced.txt", replaced_v2),
            make_entry("runtime/lib/new-v2.txt", new_v2),
        ];
        let prune_targets = vec!["runtime/lib/old-only.txt".to_string()];
        let cancel = AtomicBool::new(false);

        let err = {
            let mut staging_guard = RuntimeStagingDirGuard::new(staging_dir.clone());
            commit_staged_runtime_with_states(
                &target_root,
                &extract_dir,
                &backup_dir,
                &v2_entries,
                &prune_targets,
                false,
                &cancel,
                &mut staging_guard,
                |_| {
                    let replaced_dest = target_root.join("runtime/lib/replaced.txt");
                    fs::remove_file(&replaced_dest).unwrap();
                    fs::create_dir_all(replaced_dest.join("blocker")).unwrap();
                    fs::write(replaced_dest.join("blocker/keep.txt"), b"BLOCK").unwrap();
                    Err("injected post-commit state failure".to_string())
                },
            )
            .unwrap_err()
        };

        let backup_str = backup_dir.to_string_lossy().to_string();
        assert!(
            err.contains(&backup_str),
            "expected error to mention preserved backup path '{}', got: {}",
            backup_str,
            err
        );
        assert!(
            staging_dir.is_dir() && backup_dir.is_dir(),
            "staging/backup dir must remain on disk when rollback fails"
        );
        assert_eq!(
            fs::read(backup_dir.join("runtime/lib/replaced.txt")).unwrap(),
            replaced_v1
        );
        assert_eq!(fs::read(target_root.join("runtime/bin/java.exe")).unwrap(), java_v1);
        assert_eq!(
            fs::read(target_root.join("runtime/lib/old-only.txt")).unwrap(),
            old_only_v1
        );
        assert!(!target_root.join("runtime/lib/new-v2.txt").exists());
        assert_eq!(
            read_standalone_runtime_state(&target_root).unwrap().unwrap().build_id,
            1
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn standalone_runtime_state_priority_uses_enhanced_state_for_pruning_and_keeps_java_version_clean() {
        block_on(async {
        let root = std::env::temp_dir().join(format!("raja-rt-prio-{}", Uuid::new_v4()));
        let exe_dir = root.join("exe");
        let game_dir = root.join("game");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(game_dir.join("runtime/bin")).unwrap();
        fs::create_dir_all(game_dir.join("runtime/lib")).unwrap();

        let java_v2 = b"JAVA_V2";
        let release_v2 = b"JAVA_VERSION=\"17.0.21\"\nMODULES=\"java.base javafx.controls\"\n";
        let enh_only_v2 = b"ENH_ONLY_V2";
        fs::write(game_dir.join("runtime/bin/java.exe"), java_v2).unwrap();
        fs::write(game_dir.join("runtime/release"), release_v2).unwrap();
        fs::write(game_dir.join("runtime/lib/enh-only.txt"), enh_only_v2).unwrap();

        // Stale standalone state (v1) does NOT include runtime/lib/enh-only.txt
        let stale_rt_state = InstalledStandaloneRuntimeState {
            schema_version: 1,
            tag: "enhanced-v0.9.0-b1".to_string(),
            build_id: 1,
            version: "a0a0a0a0a0a0".to_string(),
            sha256: "stale_sha".to_string(),
            installed_at: "2026-01-01T00:00:00Z".to_string(),
            managed_files: vec![
                make_entry("runtime/bin/java.exe", b"JAVA_V1"),
                make_entry("runtime/lib/stale-only.txt", b"STALE_V1"),
            ],
        };
        write_json_atomic(&game_dir.join(RUNTIME_STATE_FILE), &stale_rt_state).unwrap();

        // Newer enhanced state (v2) has fingerprint hash version "b1f8d18ebd39" and tracks enh-only.txt
        let newer_enh_entries = vec![
            make_entry("runtime/bin/java.exe", java_v2),
            make_entry("runtime/release", release_v2),
            make_entry("runtime/lib/enh-only.txt", enh_only_v2),
        ];
        let newer_enh_state = InstalledEnhancedState {
            schema_version: 1,
            build_id: 2,
            game_version: "0.9.0".to_string(),
            tag: "enhanced-v0.9.0-b2".to_string(),
            commit_sha: "cafebabe".to_string(),
            installed_at: "2026-01-02T00:00:00Z".to_string(),
            components: InstalledEnhancedComponents {
                core: InstalledComponentState {
                    version: "0.9.0".to_string(),
                    sha256: "core_sha".to_string(),
                    managed_files: vec![],
                },
                deps: InstalledComponentState {
                    version: "1.0.0".to_string(),
                    sha256: "deps_sha".to_string(),
                    managed_files: vec![],
                },
                runtime: InstalledComponentState {
                    version: "b1f8d18ebd39".to_string(),
                    sha256: "rt_v2_sha".to_string(),
                    managed_files: newer_enh_entries,
                },
            },
        };
        write_json_atomic(&game_dir.join(STATE_FILE), &newer_enh_state).unwrap();

        let (base_v3, m_v3, urls_v3, _, srv_v3) = build_routes_for_server(
            |b| {
                build_synthetic_release_routes(
                    b,
                    "enhanced-v0.9.0-b3",
                    3,
                    "0.9.0",
                    &[("lib/beatoraja-0.9.0.jar", b"CORE_V3")],
                    &[],
                    &[("lib/gdx.jar", b"DEP_V3")],
                    &[
                        ("runtime/bin/java.exe", b"JAVA_V3"),
                        ("runtime/lib/new-v3.txt", b"NEW_V3"),
                        ("runtime/release", b"JAVA_VERSION=\"17.0.22\"\n"),
                    ],
                    vec![],
                    "0.9.0-b3",
                    "1.0.0",
                    "c2d3e4f5a6b7",
                )
            },
            0,
        );
        let ep_v3 = EndpointConfig {
            api_base_url: base_v3.clone(),
            allow_insecure_http_for_tests: true,
        };

        // Real Java version 17.0.21 is returned cleanly
        let status_with_release = check_bundled_runtime_status_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            false,
            &ep_v3,
        )
        .await
        .unwrap();
        assert!(status_with_release.bundled_exists);
        assert!(status_with_release.update_available);
        assert_eq!(
            status_with_release.installed_runtime_version.as_deref(),
            Some("17.0.21")
        );

        // When release file lacks JAVA_VERSION (bundled.version == "Unknown"),
        // installed_runtime_version MUST be None 窶・never fall back to fingerprint "b1f8d18ebd39".
        fs::remove_file(game_dir.join("runtime/release")).unwrap();
        let status_unknown = check_bundled_runtime_status_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            false,
            &ep_v3,
        )
        .await
        .unwrap();
        assert!(status_unknown.bundled_exists);
        assert!(status_unknown.update_available);
        assert_eq!(status_unknown.installed_runtime_version, None);

        // Also verify standalone fallback when STATE_FILE is absent never leaks fingerprint hash
        fs::remove_file(game_dir.join(STATE_FILE)).unwrap();
        let status_unknown_standalone = check_bundled_runtime_status_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            false,
            &ep_v3,
        )
        .await
        .unwrap();
        assert_eq!(status_unknown_standalone.installed_runtime_version, None);

        // Restore release and STATE_FILE before running upgrade
        fs::write(game_dir.join("runtime/release"), release_v2).unwrap();
        write_json_atomic(&game_dir.join(STATE_FILE), &newer_enh_state).unwrap();

        let cancel = AtomicBool::new(false);
        let res_v3 = install_bundled_runtime_with_endpoints_and_exe_dir(
            &exe_dir,
            Some(&game_dir),
            None,
            &m_v3,
            &urls_v3.runtime,
            None,
            true,
            &cancel,
            || false,
            &ep_v3,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base_v3, srv_v3);

        assert_eq!(res_v3.installed_runtime.version, "17.0.22");
        assert!(
            !game_dir.join("runtime/lib/enh-only.txt").exists(),
            "expected obsolete file tracked by .raja-enhanced-state.json to be pruned"
        );
        assert_eq!(
            fs::read(game_dir.join("runtime/lib/new-v3.txt")).unwrap(),
            b"NEW_V3"
        );
        assert_eq!(
            read_standalone_runtime_state(&game_dir).unwrap().unwrap().build_id,
            3
        );
        assert_eq!(
            read_installed_enhanced_state(&game_dir)
                .unwrap()
                .unwrap()
                .components
                .runtime
                .version,
            m_v3.components.runtime.version
        );

        let _ = fs::remove_dir_all(&root);
        });
    }

    #[cfg(windows)]
    #[test]
    fn windows_self_update_helper_swaps_and_relaunches_after_parent_exit() {
        let tmp = std::env::temp_dir().join(format!("raja-selfupd-e2e-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let tx_id = Uuid::new_v4().to_string();
        let cur_exe = tmp.join("RajaLauncher.exe");
        let staged_new = tmp.join(format!("RajaLauncher.exe.new.{}", tx_id));
        let bak_name = format!("RajaLauncher.exe.selfupdate-{}.bak", tx_id);
        let backup_old = tmp.join(&bak_name);

        let old_src = tmp.join("old_v1.rs");
        fs::write(
            &old_src,
            r#"
use std::{env, fs, path::Path, thread, time::{Duration, Instant}};
fn main() {
    let args: Vec<String> = env::args().collect();
    let started = Path::new(&args[1]);
    let stop = Path::new(&args[2]);
    fs::write(started, b"STARTED").unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !stop.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(50));
    }
}
"#,
        )
        .unwrap();

        let new_src = tmp.join("new_v2.rs");
        fs::write(
            &new_src,
            r#"
use std::{env, fs, path::Path, thread, time::Duration};
fn main() {
    let args: Vec<String> = env::args().collect();
    let mut out = String::from("RELAUNCHED_V2\n");
    out.push_str(&args.join("\n"));
    fs::write(Path::new("relaunch_receipt.txt"), out.as_bytes()).unwrap();
    thread::sleep(Duration::from_millis(400));
}
"#,
        )
        .unwrap();

        let compile_old = Command::new(&rustc)
            .arg(&old_src)
            .arg("-o")
            .arg(&cur_exe)
            .output()
            .expect("failed to run rustc for old_v1");
        assert!(
            compile_old.status.success(),
            "rustc old_v1 failed: {}",
            String::from_utf8_lossy(&compile_old.stderr)
        );

        let compile_new = Command::new(&rustc)
            .arg(&new_src)
            .arg("-o")
            .arg(&staged_new)
            .output()
            .expect("failed to run rustc for new_v2");
        assert!(
            compile_new.status.success(),
            "rustc new_v2 failed: {}",
            String::from_utf8_lossy(&compile_new.stderr)
        );

        let old_bytes = fs::read(&cur_exe).unwrap();
        let new_bytes = fs::read(&staged_new).unwrap();
        assert_ne!(old_bytes, new_bytes);

        let started_file = tmp.join("old_started.flag");
        let stop_file = tmp.join("old_stop.flag");
        let mut old_child = Command::new(&cur_exe)
            .arg(&started_file)
            .arg(&stop_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("failed spawning old_v1");

        let start_deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !started_file.exists() {
            assert!(
                std::time::Instant::now() < start_deadline,
                "Timed out waiting for old_v1 started_file"
            );
            std::thread::sleep(Duration::from_millis(25));
        }

        spawn_windows_self_update_helper(&cur_exe, &staged_new, &backup_old, old_child.id())
            .expect("spawn_windows_self_update_helper should succeed");

        fs::write(&stop_file, b"STOP").unwrap();
        let old_status = old_child.wait().unwrap();
        assert!(old_status.success(), "old_v1 exited with {}", old_status);

        let receipt_path = tmp.join("relaunch_receipt.txt");
        let relaunch_deadline = std::time::Instant::now() + Duration::from_secs(15);
        let receipt = loop {
            if let Ok(content) = fs::read_to_string(&receipt_path) {
                if content.contains("RELAUNCHED_V2") {
                    break content;
                }
            }
            assert!(
                std::time::Instant::now() < relaunch_deadline,
                "Timed out waiting for relaunch_receipt.txt containing RELAUNCHED_V2"
            );
            std::thread::sleep(Duration::from_millis(50));
        };

        let expected_cleanup_arg = format!("--self-update-cleanup={}", bak_name);
        assert!(
            receipt.contains(&expected_cleanup_arg),
            "relaunch_receipt.txt missing {}: {}",
            expected_cleanup_arg,
            receipt
        );
        assert_eq!(fs::read(&cur_exe).unwrap(), new_bytes);
        assert!(!staged_new.exists(), "staged_new should be moved away");
        assert_eq!(fs::read(&backup_old).unwrap(), old_bytes);
        assert_eq!(
            cleanup_scoped_launcher_backup_in_dir(&tmp, "RajaLauncher.exe", &bak_name).unwrap(),
            true
        );
        assert!(!backup_old.exists(), "backup_old should be deleted by cleanup");

        // Wait briefly for relaunched v2 process to exit before removing temp dir
        for _ in 0..20 {
            if fs::remove_dir_all(&tmp).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_self_update_helper_ready_check_rejects_premature_exit_and_timeout() {
        let tmp = std::env::temp_dir().join(format!("raja-selfupd-neg-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let cur_exe = tmp.join("RajaLauncher.exe");
        fs::write(&cur_exe, b"DUMMY_V1").unwrap();

        let ready_premature = tmp.join("ready-premature.flag");
        let mut premature_child = Command::new("cmd.exe")
            .args(["/C", "exit", "0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .expect("failed spawning cmd.exe");
        let err_premature =
            wait_for_helper_ready(&mut premature_child, &ready_premature, Duration::from_secs(5))
                .expect_err("premature exit must fail ready check");
        assert!(
            err_premature.contains("prematurely"),
            "unexpected premature exit error: {}",
            err_premature
        );

        let ready_timeout = tmp.join("ready-timeout.flag");
        let mut slow_child = Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 5"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .expect("failed spawning powershell.exe");
        let err_timeout =
            wait_for_helper_ready(&mut slow_child, &ready_timeout, Duration::from_millis(300))
                .expect_err("slow child must time out");
        assert!(
            err_timeout.contains("Timed out"),
            "unexpected timeout error: {}",
            err_timeout
        );
        assert!(
            matches!(slow_child.try_wait(), Ok(Some(_))),
            "timed out child must be killed"
        );

        assert_eq!(fs::read(&cur_exe).unwrap(), b"DUMMY_V1");
        let _ = fs::remove_dir_all(&tmp);
    }

    // === GitHub release feed cache / rate-limit tests ===

    #[derive(Debug, Clone)]
    struct ScriptedRequest {
        path: String,
        headers: HashMap<String, String>,
    }

    type ScriptedResponse = (u16, Vec<(String, String)>, Vec<u8>);
    type ScriptedHandler = Box<dyn Fn(&ScriptedRequest) -> ScriptedResponse + Send>;

    /// Sequential mock server that records request headers and lets each test script
    /// status codes / response headers (ETag, X-RateLimit-*, 304s) per request.
    fn spawn_scripted_server(
        build: impl FnOnce(&str) -> ScriptedHandler,
    ) -> (
        String,
        Arc<std::sync::Mutex<Vec<ScriptedRequest>>>,
        thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let handler = build(&base_url);
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log_clone = log.clone();
        let handle = thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request_line = String::new();
                if reader.read_line(&mut request_line).is_err() {
                    continue;
                }
                let mut headers = HashMap::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                    }
                }
                let path = request_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_string();
                let mut s = stream;
                if path == "/__stop__" {
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                    break;
                }
                let req = ScriptedRequest { path, headers };
                log_clone.lock().unwrap().push(req.clone());
                let (status, extra_headers, body) = handler(&req);
                let mut head = format!(
                    "HTTP/1.1 {} Scripted\r\nContent-Length: {}\r\nConnection: close\r\n",
                    status,
                    body.len()
                );
                for (k, v) in extra_headers {
                    head.push_str(&format!("{}: {}\r\n", k, v));
                }
                head.push_str("\r\n");
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
                let _ = s.flush();
            }
        });
        (base_url, log, handle)
    }

    fn count_requests(log: &Arc<std::sync::Mutex<Vec<ScriptedRequest>>>, path: &str) -> usize {
        log.lock().unwrap().iter().filter(|r| r.path == path).count()
    }

    fn enhanced_releases_path() -> String {
        format!("/repos/{}/releases?per_page=20", ENHANCED_REPO)
    }

    fn launcher_releases_path() -> String {
        format!("/repos/{}/releases?per_page=20", LAUNCHER_REPO)
    }

    fn enhanced_latest_manifest_path() -> String {
        format!("/{}/releases/latest/download/{}", ENHANCED_REPO, ENHANCED_MANIFEST_ASSET)
    }

    fn launcher_latest_manifest_path() -> String {
        format!("/{}/releases/latest/download/{}", LAUNCHER_REPO, LAUNCHER_MANIFEST_ASSET)
    }

    fn feed_test_endpoints(base_url: &str) -> EndpointConfig {
        EndpointConfig {
            api_base_url: base_url.to_string(),
            allow_insecure_http_for_tests: true,
        }
    }

    fn rate_limited_response(reset_at: i64) -> ScriptedResponse {
        (
            403,
            vec![
                ("Content-Type".to_string(), "application/json".to_string()),
                ("X-RateLimit-Limit".to_string(), "60".to_string()),
                ("X-RateLimit-Remaining".to_string(), "0".to_string()),
                ("X-RateLimit-Reset".to_string(), reset_at.to_string()),
            ],
            br#"{"message":"API rate limit exceeded for 127.0.0.1. (But here's the good news: Authenticated requests get a higher rate limit.)","documentation_url":"https://docs.github.com/rest/overview/resources-in-the-rest-api#rate-limiting"}"#.to_vec(),
        )
    }

    fn route_response(
        routes: &HashMap<String, (u16, String, Vec<u8>)>,
        path: &str,
    ) -> ScriptedResponse {
        match routes.get(path) {
            Some((code, ct, body)) => (*code, vec![("Content-Type".to_string(), ct.clone())], body.clone()),
            None => (404, vec![], b"not found".to_vec()),
        }
    }

    fn synthetic_feed_release(
        base: &str,
        tag: &str,
        build_id: u64,
    ) -> (EnhancedManifest, EnhancedAssetUrls, HashMap<String, (u16, String, Vec<u8>)>) {
        build_synthetic_release_routes(
            base,
            tag,
            build_id,
            "0.9.0",
            &[("lib/beatoraja-0.9.0.jar", b"FEED_CORE")],
            &[],
            &[("lib/gdx.jar", b"FEED_DEP")],
            &[
                ("runtime/bin/java.exe", b"FEED_JAVA"),
                ("runtime/release", b"JAVA_VERSION=\"17.0.10\"\n"),
            ],
            vec![],
            "",
            "",
            "",
        )
    }

    fn synthetic_launcher_release(
        base: &str,
        version: &str,
        tag: &str,
    ) -> (LauncherManifest, HashMap<String, (u16, String, Vec<u8>)>) {
        let exe = b"FAKE_LAUNCHER_EXE".to_vec();
        let manifest = LauncherManifest {
            schema_version: 1,
            repo: LAUNCHER_REPO.to_string(),
            channel: LAUNCHER_CHANNEL.to_string(),
            platform: PLATFORM_WIN_X64.to_string(),
            tag: tag.to_string(),
            version: version.to_string(),
            commit_sha: "b".repeat(40),
            published_at: "2026-12-18T00:00:00Z".to_string(),
            asset: LAUNCHER_EXE_ASSET.to_string(),
            size: exe.len() as u64,
            sha256: sha256_bytes_hex(&exe),
            notes: Some(format!("RajaLauncher {}", tag)),
        };
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        let manifest_path = format!("/assets/launcher/{}/{}", tag, LAUNCHER_MANIFEST_ASSET);
        let exe_path = format!("/assets/launcher/{}/{}", tag, LAUNCHER_EXE_ASSET);
        let releases = serde_json::json!([{
            "tag_name": tag,
            "draft": false,
            "prerelease": false,
            "body": "launcher notes",
            "html_url": format!("{}/launcher/releases/{}", base, tag),
            "assets": [
                {
                    "name": LAUNCHER_MANIFEST_ASSET,
                    "browser_download_url": format!("{}{}", base, manifest_path),
                    "size": manifest_bytes.len() as u64
                },
                {
                    "name": LAUNCHER_EXE_ASSET,
                    "browser_download_url": format!("{}{}", base, exe_path),
                    "size": exe.len() as u64
                }
            ]
        }]);
        let mut routes = HashMap::new();
        routes.insert(
            launcher_releases_path(),
            (200, "application/json".to_string(), serde_json::to_vec(&releases).unwrap()),
        );
        routes.insert(manifest_path, (200, "application/json".to_string(), manifest_bytes));
        routes.insert(exe_path, (200, "application/octet-stream".to_string(), exe));
        (manifest, routes)
    }

    fn expire_release_feed_cache_for_tests(api_base: &str, repo: &str) {
        let slot = release_feed_slot(&format!("{}|{}", api_base.trim_end_matches('/'), repo));
        let mut guard = slot.try_lock().expect("release feed slot must be idle");
        if let Some(list) = guard.list.as_mut() {
            list.fetched_at_ms = 0;
        }
    }

    fn header_map(pairs: &[(&str, &str)]) -> reqwest::header::HeaderMap {
        let mut map = reqwest::header::HeaderMap::new();
        for (k, v) in pairs {
            map.insert(
                reqwest::header::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                reqwest::header::HeaderValue::from_str(v).unwrap(),
            );
        }
        map
    }

    #[test]
    fn github_rate_limit_classification_distinguishes_plain_403_and_parses_reset() {
        let now = 1_766_000_000_i64;

        let primary = classify_github_rate_limit(
            403,
            &header_map(&[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1766001800")]),
            r#"{"message":"API rate limit exceeded for 1.2.3.4."}"#,
            now,
        );
        assert_eq!(primary, Some(GitHubRateLimit { resume_at: 1_766_001_800 }));

        // Remaining 0 is enough even with an unexpected body.
        let headers_only = classify_github_rate_limit(
            403,
            &header_map(&[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1766000600")]),
            "",
            now,
        );
        assert_eq!(headers_only, Some(GitHubRateLimit { resume_at: 1_766_000_600 }));

        // Ordinary permission denial: quota left, no Retry-After, no rate-limit text.
        let plain = classify_github_rate_limit(
            403,
            &header_map(&[("x-ratelimit-remaining", "57"), ("x-ratelimit-reset", "1766001800")]),
            r#"{"message":"Resource not accessible by integration"}"#,
            now,
        );
        assert_eq!(plain, None);
        assert_eq!(classify_github_rate_limit(403, &header_map(&[]), "Forbidden", now), None);

        // Secondary limit without Retry-After: at least one minute back-off, not the primary reset.
        let secondary = classify_github_rate_limit(
            403,
            &header_map(&[("x-ratelimit-remaining", "41"), ("x-ratelimit-reset", "1766001800")]),
            r#"{"message":"You have exceeded a secondary rate limit. Please wait a few minutes."}"#,
            now,
        );
        assert_eq!(secondary, Some(GitHubRateLimit { resume_at: now + 60 }));

        // Retry-After wins over everything else.
        let retry_after = classify_github_rate_limit(
            429,
            &header_map(&[("retry-after", "120"), ("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1766009999")]),
            "",
            now,
        );
        assert_eq!(retry_after, Some(GitHubRateLimit { resume_at: now + 120 }));
        assert_eq!(
            classify_github_rate_limit(429, &header_map(&[]), "", now),
            Some(GitHubRateLimit { resume_at: now + 60 })
        );

        // Non-403/429 statuses are never rate limits, and a reset in the past clamps to now.
        assert_eq!(
            classify_github_rate_limit(404, &header_map(&[("x-ratelimit-remaining", "0")]), "rate limit", now),
            None
        );
        assert_eq!(
            classify_github_rate_limit(
                403,
                &header_map(&[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1765999000")]),
                "",
                now
            ),
            Some(GitHubRateLimit { resume_at: now })
        );

        // Error string: machine-readable prefix + JSON payload, then a readable description.
        let msg = format_github_rate_limit_error(
            ENHANCED_REPO,
            &GitHubRateLimit { resume_at: 1_766_001_800 },
            Some("HTTP 404 Not Found"),
        );
        let rest = msg.strip_prefix(GITHUB_RATE_LIMIT_ERROR_PREFIX).expect("prefix");
        let json_end = rest.find('}').unwrap() + 1;
        let payload: serde_json::Value = serde_json::from_str(&rest[..json_end]).unwrap();
        assert_eq!(payload["repo"], ENHANCED_REPO);
        assert_eq!(payload["resumeAt"], 1_766_001_800_i64);
        assert!(rest.contains("2025-12-17T20:03:20Z"), "{}", msg);
        assert!(rest.contains("manifest fallback failed: HTTP 404 Not Found"), "{}", msg);
        assert!(!msg.contains("HTTP 403"), "{}", msg);
    }

    #[test]
    fn release_feed_reuses_cache_within_ttl_and_revalidates_with_if_none_match_304() {
        block_on(async {
            let (base, log, srv) = spawn_scripted_server(|base| {
                let (_, _, routes) = synthetic_feed_release(base, "enhanced-v0.9.0-b11", 11);
                Box::new(move |req: &ScriptedRequest| {
                    if req.path == enhanced_releases_path() {
                        if req.headers.get("if-none-match").map(String::as_str) == Some("\"feed-v1\"") {
                            return (304, vec![("ETag".to_string(), "\"feed-v1\"".to_string())], vec![]);
                        }
                        let (code, mut headers, body) = route_response(&routes, &req.path);
                        headers.push(("ETag".to_string(), "\"feed-v1\"".to_string()));
                        return (code, headers, body);
                    }
                    route_response(&routes, &req.path)
                })
            });
            let endpoints = feed_test_endpoints(&base);
            let manifest_path = "/assets/enhanced-v0.9.0-b11/enhanced-manifest.json";

            let first = check_enhanced_update_with_options(None, false, false, &endpoints)
                .await
                .unwrap();
            assert_eq!(first.release_feed.source, "network");
            assert!(!first.release_feed.rate_limited);
            assert!(first.release_feed.fetched_at.is_some());
            assert_eq!(first.manifest.build_id, 11);

            // Within TTL: served from memory, no request at all.
            let second = check_enhanced_update_with_options(None, false, false, &endpoints)
                .await
                .unwrap();
            assert_eq!(second.release_feed.source, "cache");
            assert_eq!(count_requests(&log, &enhanced_releases_path()), 1);
            assert_eq!(count_requests(&log, manifest_path), 1);

            // Explicit retry bypasses the TTL but is conditional; 304 reuses list + resolved manifest.
            let forced = check_enhanced_update_with_options(None, false, true, &endpoints)
                .await
                .unwrap();
            assert_eq!(forced.release_feed.source, "notModified");
            assert_eq!(forced.manifest.tag, "enhanced-v0.9.0-b11");
            assert_eq!(forced.asset_urls.core, first.asset_urls.core);
            {
                let requests = log.lock().unwrap();
                let list_requests: Vec<_> = requests
                    .iter()
                    .filter(|r| r.path == enhanced_releases_path())
                    .collect();
                assert_eq!(list_requests.len(), 2);
                assert!(list_requests[0].headers.get("if-none-match").is_none());
                assert_eq!(
                    list_requests[1].headers.get("if-none-match").map(String::as_str),
                    Some("\"feed-v1\"")
                );
                assert!(list_requests[1].headers.get("user-agent").unwrap().starts_with("RajaLauncher/"));
            }
            assert_eq!(count_requests(&log, manifest_path), 1);

            // TTL expiry also revalidates conditionally.
            expire_release_feed_cache_for_tests(&base, ENHANCED_REPO);
            let expired = check_enhanced_update_with_options(None, false, false, &endpoints)
                .await
                .unwrap();
            assert_eq!(expired.release_feed.source, "notModified");
            assert_eq!(count_requests(&log, &enhanced_releases_path()), 3);

            stop_mock_server(&base, srv);
        });
    }

    #[test]
    fn release_feed_rate_limit_serves_stale_cache_and_skips_requests_until_reset() {
        block_on(async {
            let limited = Arc::new(AtomicBool::new(false));
            let reset_at = Utc::now().timestamp() + 1800;
            let limited_srv = limited.clone();
            let (base, log, srv) = spawn_scripted_server(move |base| {
                let (_, _, routes) = synthetic_feed_release(base, "enhanced-v0.9.0-b12", 12);
                Box::new(move |req: &ScriptedRequest| {
                    if req.path == enhanced_releases_path() && limited_srv.load(AtomicOrdering::SeqCst) {
                        return rate_limited_response(reset_at);
                    }
                    route_response(&routes, &req.path)
                })
            });
            let endpoints = feed_test_endpoints(&base);

            let fresh = check_enhanced_update_with_options(None, false, false, &endpoints)
                .await
                .unwrap();
            assert_eq!(fresh.release_feed.source, "network");

            limited.store(true, AtomicOrdering::SeqCst);
            let stale = check_enhanced_update_with_options(None, true, true, &endpoints)
                .await
                .unwrap();
            assert_eq!(stale.release_feed.source, "staleCache");
            assert!(stale.release_feed.rate_limited);
            assert_eq!(stale.release_feed.rate_limit_resume_at, Some(reset_at));
            assert!(!stale.release_feed.prerelease_not_checked, "stale list still includes prereleases");
            assert_eq!(stale.manifest.build_id, 12);
            assert_eq!(count_requests(&log, &enhanced_releases_path()), 2);

            // Inside the known rate-limit window an expired cache is served without a new request.
            expire_release_feed_cache_for_tests(&base, ENHANCED_REPO);
            let again = check_enhanced_update_with_options(None, false, false, &endpoints)
                .await
                .unwrap();
            assert_eq!(again.release_feed.source, "staleCache");
            assert_eq!(count_requests(&log, &enhanced_releases_path()), 2);
            assert_eq!(count_requests(&log, &enhanced_latest_manifest_path()), 0);

            stop_mock_server(&base, srv);
        });
    }

    #[test]
    fn release_feed_rate_limit_without_cache_falls_back_to_latest_stable_manifest() {
        block_on(async {
            let reset_at = Utc::now().timestamp() + 900;
            let tag = "enhanced-v0.9.0-b13";
            let (base, log, srv) = spawn_scripted_server(move |base| {
                let (_, _, mut routes) = synthetic_feed_release(base, tag, 13);
                let manifest_bytes = routes
                    .get(&format!("/assets/{}/enhanced-manifest.json", tag))
                    .unwrap()
                    .clone();
                routes.insert(enhanced_latest_manifest_path(), manifest_bytes);
                Box::new(move |req: &ScriptedRequest| {
                    if req.path == enhanced_releases_path() {
                        return rate_limited_response(reset_at);
                    }
                    route_response(&routes, &req.path)
                })
            });
            let endpoints = feed_test_endpoints(&base);

            let tmp = std::env::temp_dir().join(format!("raja-feed-fb-{}", Uuid::new_v4()));
            let exe_dir = tmp.join("exe");
            let game_dir = tmp.join("game");
            fs::create_dir_all(&exe_dir).unwrap();
            fs::create_dir_all(&game_dir).unwrap();

            // Prerelease requested: stable-only fallback must say prereleases were not checked.
            let with_pre = check_enhanced_update_with_options(Some(&game_dir), true, false, &endpoints)
                .await
                .unwrap();
            assert_eq!(with_pre.release_feed.source, "manifestFallback");
            assert!(with_pre.release_feed.rate_limited);
            assert!(with_pre.release_feed.prerelease_not_checked);
            assert_eq!(with_pre.release_feed.rate_limit_resume_at, Some(reset_at));
            assert_eq!(with_pre.manifest.tag, tag);
            assert_eq!(with_pre.manifest.channel, ENHANCED_CHANNEL);
            assert!(with_pre.update_available);
            assert_eq!(
                with_pre.asset_urls.core,
                format!(
                    "{}/{}/releases/download/{}/{}",
                    base, ENHANCED_REPO, tag, with_pre.manifest.components.core.asset
                )
            );
            assert_eq!(
                with_pre.asset_urls.runtime,
                format!(
                    "{}/{}/releases/download/{}/{}",
                    base, ENHANCED_REPO, tag, with_pre.manifest.components.runtime.asset
                )
            );
            assert_eq!(
                with_pre.release_html_url,
                format!("{}/{}/releases/tag/{}", base, ENHANCED_REPO, tag)
            );

            // Stable-only request through the runtime tab: same fallback, no prerelease notice.
            let runtime = check_bundled_runtime_status_with_options(
                &exe_dir,
                Some(&game_dir),
                None,
                false,
                false,
                &endpoints,
            )
            .await
            .unwrap();
            assert_eq!(runtime.release_feed.source, "manifestFallback");
            assert!(!runtime.release_feed.prerelease_not_checked);
            assert_eq!(runtime.latest_tag, tag);
            assert_eq!(runtime.runtime_asset_url, with_pre.asset_urls.runtime);

            // Only one API request was ever spent; later calls honour the reset window.
            assert_eq!(count_requests(&log, &enhanced_releases_path()), 1);
            assert_eq!(count_requests(&log, &enhanced_latest_manifest_path()), 2);

            let _ = fs::remove_dir_all(&tmp);
            stop_mock_server(&base, srv);
        });
    }

    #[test]
    fn release_feed_fallback_validates_manifest_and_reports_localizable_rate_limit_error() {
        block_on(async {
            let reset_at = Utc::now().timestamp() + 600;
            let (base, log, srv) = spawn_scripted_server(move |base| {
                let (mut bad_manifest, _, _) = synthetic_feed_release(base, "enhanced-v0.9.0-b14", 14);
                bad_manifest.channel = "nightly".to_string();
                let bad_bytes = serde_json::to_vec(&bad_manifest).unwrap();
                let (mut launcher_manifest, _) = synthetic_launcher_release(base, "9.9.9", "v9.9.9");
                launcher_manifest.tag = "v9.9.8".to_string();
                let launcher_bytes = serde_json::to_vec(&launcher_manifest).unwrap();
                Box::new(move |req: &ScriptedRequest| {
                    if req.path == enhanced_releases_path() || req.path == launcher_releases_path() {
                        return rate_limited_response(reset_at);
                    }
                    if req.path == enhanced_latest_manifest_path() {
                        return (200, vec![], bad_bytes.clone());
                    }
                    if req.path == launcher_latest_manifest_path() {
                        return (200, vec![], launcher_bytes.clone());
                    }
                    (404, vec![], b"not found".to_vec())
                })
            });
            let endpoints = feed_test_endpoints(&base);

            let err = check_enhanced_update_with_options(None, false, false, &endpoints)
                .await
                .unwrap_err();
            assert!(err.starts_with(GITHUB_RATE_LIMIT_ERROR_PREFIX), "{}", err);
            assert!(err.contains(&format!("\"resumeAt\":{}", reset_at)), "{}", err);
            assert!(err.contains("Unexpected EnhancedManifest channel: nightly"), "{}", err);
            assert!(!err.contains("HTTP 403"), "{}", err);

            let launcher_err = check_launcher_update_with_endpoints(false, &endpoints)
                .await
                .unwrap_err();
            assert!(launcher_err.starts_with(GITHUB_RATE_LIMIT_ERROR_PREFIX), "{}", launcher_err);
            assert!(launcher_err.contains(LAUNCHER_REPO), "{}", launcher_err);
            assert!(launcher_err.contains("does not match version"), "{}", launcher_err);

            // A failed fallback is not cached: the next call retries the (non-API) manifest only.
            let _ = check_enhanced_update_with_options(None, false, false, &endpoints).await;
            assert_eq!(count_requests(&log, &enhanced_releases_path()), 1);
            assert_eq!(count_requests(&log, &enhanced_latest_manifest_path()), 2);

            stop_mock_server(&base, srv);
        });
    }

    #[test]
    fn release_feed_plain_403_is_not_treated_as_rate_limit() {
        block_on(async {
            let (base, log, srv) = spawn_scripted_server(|base| {
                let (_, _, mut routes) = synthetic_feed_release(base, "enhanced-v0.9.0-b15", 15);
                let manifest = routes
                    .get("/assets/enhanced-v0.9.0-b15/enhanced-manifest.json")
                    .unwrap()
                    .clone();
                routes.insert(enhanced_latest_manifest_path(), manifest);
                Box::new(move |req: &ScriptedRequest| {
                    if req.path == enhanced_releases_path() {
                        return (
                            403,
                            vec![
                                ("X-RateLimit-Remaining".to_string(), "58".to_string()),
                                ("X-RateLimit-Reset".to_string(), "1766001800".to_string()),
                            ],
                            br#"{"message":"Repository access blocked"}"#.to_vec(),
                        );
                    }
                    route_response(&routes, &req.path)
                })
            });
            let endpoints = feed_test_endpoints(&base);

            let err = check_enhanced_update_with_options(None, false, false, &endpoints)
                .await
                .unwrap_err();
            assert!(!err.starts_with(GITHUB_RATE_LIMIT_ERROR_PREFIX), "{}", err);
            assert!(err.contains("HTTP 403"), "{}", err);
            assert_eq!(count_requests(&log, &enhanced_latest_manifest_path()), 0);

            // No rate-limit memo either: the next check asks the API again.
            let _ = check_enhanced_update_with_options(None, false, false, &endpoints).await;
            assert_eq!(count_requests(&log, &enhanced_releases_path()), 2);

            stop_mock_server(&base, srv);
        });
    }

    #[test]
    fn release_feed_concurrent_runtime_and_game_checks_share_one_request() {
        block_on(async {
            let (base, log, srv) = spawn_scripted_server(|base| {
                let (_, _, routes) = synthetic_feed_release(base, "enhanced-v0.9.0-b16", 16);
                Box::new(move |req: &ScriptedRequest| {
                    if req.path == enhanced_releases_path() {
                        // Make the in-flight window wide enough for all callers to overlap.
                        thread::sleep(Duration::from_millis(150));
                    }
                    route_response(&routes, &req.path)
                })
            });
            let endpoints = feed_test_endpoints(&base);
            let tmp = std::env::temp_dir().join(format!("raja-feed-dedupe-{}", Uuid::new_v4()));
            let exe_dir = tmp.join("exe");
            let game_dir = tmp.join("game");
            let other_game_dir = tmp.join("other-game");
            fs::create_dir_all(&exe_dir).unwrap();
            fs::create_dir_all(&game_dir).unwrap();
            fs::create_dir_all(&other_game_dir).unwrap();

            // Spawned on the multi-threaded runtime so the checks genuinely run in parallel
            // (this also proves the check futures are Send, as Tauri commands require).
            let game_task = {
                let (gd, ep) = (game_dir.clone(), endpoints.clone());
                tokio::spawn(async move { check_enhanced_update_with_endpoints(Some(&gd), false, &ep).await })
            };
            let runtime_task = {
                let (xd, gd, ep) = (exe_dir.clone(), game_dir.clone(), endpoints.clone());
                tokio::spawn(async move {
                    check_bundled_runtime_status_with_endpoints_and_exe_dir(&xd, Some(&gd), None, false, &ep)
                        .await
                })
            };
            let other_task = {
                let (gd, ep) = (other_game_dir.clone(), endpoints.clone());
                tokio::spawn(async move { check_enhanced_update_with_endpoints(Some(&gd), false, &ep).await })
            };
            let portable_task = {
                let (xd, ep) = (exe_dir.clone(), endpoints.clone());
                tokio::spawn(async move {
                    check_bundled_runtime_status_with_endpoints_and_exe_dir(&xd, None, None, false, &ep).await
                })
            };
            let game = game_task.await.unwrap().unwrap();
            let runtime = runtime_task.await.unwrap().unwrap();
            let other = other_task.await.unwrap().unwrap();
            let portable = portable_task.await.unwrap().unwrap();

            assert_eq!(count_requests(&log, &enhanced_releases_path()), 1);
            assert_eq!(
                count_requests(&log, "/assets/enhanced-v0.9.0-b16/enhanced-manifest.json"),
                1
            );
            assert_eq!(game.manifest.build_id, 16);
            assert_eq!(runtime.latest_build_id, 16);
            assert_eq!(other.manifest.tag, game.manifest.tag);
            let sources: Vec<&str> = [
                game.release_feed.source.as_str(),
                runtime.release_feed.source.as_str(),
                other.release_feed.source.as_str(),
                portable.release_feed.source.as_str(),
            ]
            .to_vec();
            assert_eq!(sources.iter().filter(|s| **s == "network").count(), 1, "{:?}", sources);
            assert_eq!(sources.iter().filter(|s| **s == "cache").count(), 3, "{:?}", sources);

            // Local per-instance state is still computed per caller, not cached.
            assert_eq!(
                PathBuf::from(&runtime.install_target_dir),
                game_dir.join("runtime")
            );
            assert_eq!(
                PathBuf::from(&portable.install_target_dir),
                exe_dir.join("runtime")
            );

            let _ = fs::remove_dir_all(&tmp);
            stop_mock_server(&base, srv);
        });
    }

    #[test]
    fn release_feed_caches_and_rate_limit_state_are_isolated_per_repo() {
        block_on(async {
            let reset_at = Utc::now().timestamp() + 1200;
            let (base, log, srv) = spawn_scripted_server(move |base| {
                let (_, _, mut routes) = synthetic_feed_release(base, "enhanced-v0.9.0-b17", 17);
                let enhanced_manifest = routes
                    .get("/assets/enhanced-v0.9.0-b17/enhanced-manifest.json")
                    .unwrap()
                    .clone();
                routes.insert(enhanced_latest_manifest_path(), enhanced_manifest);
                let (_, launcher_routes) = synthetic_launcher_release(base, "9.9.9", "v9.9.9");
                routes.extend(launcher_routes);
                Box::new(move |req: &ScriptedRequest| {
                    if req.path == enhanced_releases_path() {
                        return rate_limited_response(reset_at);
                    }
                    route_response(&routes, &req.path)
                })
            });
            let endpoints = feed_test_endpoints(&base);

            let enhanced = check_enhanced_update_with_options(None, false, false, &endpoints)
                .await
                .unwrap();
            assert_eq!(enhanced.release_feed.source, "manifestFallback");

            // The game repo's rate-limit/fallback state must not leak into the launcher repo.
            let launcher = check_launcher_update_with_endpoints(false, &endpoints)
                .await
                .unwrap();
            assert_eq!(launcher.release_feed.source, "network");
            assert!(!launcher.release_feed.rate_limited);
            assert_eq!(launcher.manifest.repo, LAUNCHER_REPO);
            assert_eq!(launcher.manifest.version, "9.9.9");
            assert!(launcher.update_available);
            assert!(launcher.asset_url.ends_with("/assets/launcher/v9.9.9/RajaLauncher.exe"));

            let launcher_again = check_launcher_update_with_endpoints(false, &endpoints)
                .await
                .unwrap();
            assert_eq!(launcher_again.release_feed.source, "cache");
            let enhanced_again = check_enhanced_update_with_options(None, false, false, &endpoints)
                .await
                .unwrap();
            assert_eq!(enhanced_again.release_feed.source, "manifestFallback");
            assert_eq!(enhanced_again.manifest.repo, ENHANCED_REPO);

            assert_eq!(count_requests(&log, &launcher_releases_path()), 1);
            assert_eq!(count_requests(&log, &enhanced_releases_path()), 1);
            // Fallback result is cached for the TTL too.
            assert_eq!(count_requests(&log, &enhanced_latest_manifest_path()), 1);

            // Distinct slot keys per repo.
            let api = base.trim_end_matches('/');
            assert!(!Arc::ptr_eq(
                &release_feed_slot(&format!("{}|{}", api, ENHANCED_REPO)),
                &release_feed_slot(&format!("{}|{}", api, LAUNCHER_REPO))
            ));

            stop_mock_server(&base, srv);
        });
    }

    #[test]
    fn launcher_rate_limit_fallback_uses_latest_launcher_manifest() {
        block_on(async {
            let reset_at = Utc::now().timestamp() + 300;
            let (base, _log, srv) = spawn_scripted_server(move |base| {
                let (manifest, _) = synthetic_launcher_release(base, "9.9.9", "v9.9.9");
                let bytes = serde_json::to_vec(&manifest).unwrap();
                Box::new(move |req: &ScriptedRequest| {
                    if req.path == launcher_releases_path() {
                        return rate_limited_response(reset_at);
                    }
                    if req.path == launcher_latest_manifest_path() {
                        return (200, vec![], bytes.clone());
                    }
                    (404, vec![], b"not found".to_vec())
                })
            });
            let endpoints = feed_test_endpoints(&base);
            let res = check_launcher_update_with_options(true, false, &endpoints)
                .await
                .unwrap();
            assert_eq!(res.release_feed.source, "manifestFallback");
            assert!(res.release_feed.prerelease_not_checked);
            assert_eq!(res.release_feed.rate_limit_resume_at, Some(reset_at));
            assert_eq!(res.manifest.tag, "v9.9.9");
            assert!(res.update_available);
            assert_eq!(
                res.asset_url,
                format!("{}/{}/releases/download/v9.9.9/{}", base, LAUNCHER_REPO, LAUNCHER_EXE_ASSET)
            );
            stop_mock_server(&base, srv);
        });
    }

    #[test]
    fn release_feed_disk_cache_round_trip_rejects_mismatched_or_corrupt_files() {
        let tmp = std::env::temp_dir().join(format!("raja-feed-disk-{}", Uuid::new_v4()));
        let path = tmp.join("cache").join("github-releases-test.json");
        let url = "https://api.github.com/repos/brkDOTstl/beatoraja/releases?per_page=20";
        let entry = CachedReleaseList {
            schema_version: RELEASE_FEED_CACHE_SCHEMA,
            url: url.to_string(),
            etag: Some("W/\"abc\"".to_string()),
            fetched_at_ms: 1_766_000_000_000,
            body: r#"[{"tag_name":"enhanced-v1","draft":false,"prerelease":false,"assets":[]}]"#
                .to_string(),
        };
        save_release_list_cache_file(&path, &entry).unwrap();
        let loaded = load_release_list_cache_file(&path, url).expect("round trip");
        assert_eq!(loaded.etag.as_deref(), Some("W/\"abc\""));
        assert_eq!(loaded.fetched_at_ms, entry.fetched_at_ms);
        assert_eq!(loaded.body, entry.body);

        assert!(load_release_list_cache_file(
            &path,
            "https://api.github.com/repos/brkDOTstl/RajaLauncher/releases?per_page=20"
        )
        .is_none());

        let mut bad_body = entry.clone();
        bad_body.body = "{not json".to_string();
        save_release_list_cache_file(&path, &bad_body).unwrap();
        assert!(load_release_list_cache_file(&path, url).is_none());

        fs::write(&path, b"garbage").unwrap();
        assert!(load_release_list_cache_file(&path, url).is_none());

        // Official endpoints map to the non-API web host; test endpoints keep their origin.
        assert_eq!(EndpointConfig::official().web_base_url(), "https://github.com");
        assert_eq!(
            latest_release_manifest_url(&EndpointConfig::official(), ENHANCED_REPO, ENHANCED_MANIFEST_ASSET),
            "https://github.com/brkDOTstl/beatoraja/releases/latest/download/enhanced-manifest.json"
        );
        assert!(release_download_url(
            &EndpointConfig::official(),
            ENHANCED_REPO,
            "enhanced-v1",
            "../evil.zip",
            false
        )
        .is_err());
        assert!(release_download_url(
            &EndpointConfig::official(),
            LAUNCHER_REPO,
            "v1.0.0",
            LAUNCHER_EXE_ASSET,
            false
        )
        .is_ok());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bundled_runtime_status_and_install_block_downgrade_from_stale_or_older_manifest() {
        block_on(async {
            let tmp = std::env::temp_dir().join(format!("raja-rt-downgrade-{}", Uuid::new_v4()));
            let launcher_dir = tmp.join("launcher");
            let game_dir = tmp.join("game");
            let rt_bin = game_dir.join("runtime").join("bin");
            fs::create_dir_all(&launcher_dir).unwrap();
            fs::create_dir_all(&rt_bin).unwrap();
            fs::write(rt_bin.join("java.exe"), b"installed-newer-java").unwrap();
            fs::write(
                game_dir.join("runtime").join("release"),
                "JAVA_VERSION=\"17.0.21\"\n",
            )
            .unwrap();

            let limited = Arc::new(AtomicBool::new(false));
            let limited_srv = limited.clone();
            let reset_at = Utc::now().timestamp() + 1800;
            let (base, log, srv) = spawn_scripted_server(move |base| {
                // Feed serves an older build (build_id = 10) that becomes stale cache under rate limit.
                let (_, _, routes) = synthetic_feed_release(base, "enhanced-v0.9.0-b10", 10);
                Box::new(move |req: &ScriptedRequest| {
                    if req.path == enhanced_releases_path() && limited_srv.load(AtomicOrdering::SeqCst) {
                        return rate_limited_response(reset_at);
                    }
                    route_response(&routes, &req.path)
                })
            });
            let endpoints = feed_test_endpoints(&base);

            // Seed release feed cache with older build 10, then expire & rate-limit -> staleCache.
            let initial = check_enhanced_update_with_options(None, false, false, &endpoints)
                .await
                .unwrap();
            assert_eq!(initial.manifest.build_id, 10);
            expire_release_feed_cache_for_tests(&base, ENHANCED_REPO);
            limited.store(true, AtomicOrdering::SeqCst);

            // Case A: target game_dir has newer Enhanced install (build_id = 20) with a different runtime hash.
            let newer_enh_state = InstalledEnhancedState {
                schema_version: 1,
                build_id: 20,
                game_version: "0.9.0".to_string(),
                tag: "enhanced-v0.9.0-b20".to_string(),
                commit_sha: "b".repeat(40),
                installed_at: Utc::now().to_rfc3339(),
                components: InstalledEnhancedComponents {
                    core: InstalledComponentState {
                        version: "core-20".to_string(),
                        sha256: "1".repeat(64),
                        managed_files: vec![],
                    },
                    deps: InstalledComponentState {
                        version: "deps-20".to_string(),
                        sha256: "2".repeat(64),
                        managed_files: vec![],
                    },
                    runtime: InstalledComponentState {
                        version: "rt-20".to_string(),
                        sha256: "3".repeat(64),
                        managed_files: vec![],
                    },
                },
            };
            write_json_atomic(&game_dir.join(STATE_FILE), &newer_enh_state).unwrap();

            let status = check_bundled_runtime_status_with_options(
                &launcher_dir,
                Some(&game_dir),
                None,
                false,
                false,
                &endpoints,
            )
            .await
            .unwrap();
            assert_eq!(status.release_feed.source, "staleCache");
            assert!(status.downgrade_blocked, "stale older build 10 must be downgrade_blocked vs installed 20");
            assert_eq!(status.installed_build_id, Some(20));
            assert!(!status.update_available, "downgrade must NEVER be reported as update_available");

            let cancel = AtomicBool::new(false);
            let before_reqs = log.lock().unwrap().len();
            let err = install_bundled_runtime_with_endpoints_and_exe_dir(
                &launcher_dir,
                Some(&game_dir),
                None,
                &status.manifest,
                &status.runtime_asset_url,
                None,
                true,
                &cancel,
                || false,
                &endpoints,
                |_| {},
            )
            .await
            .unwrap_err();
            assert!(err.to_ascii_lowercase().contains("downgrade"), "unexpected err: {}", err);
            assert_eq!(
                log.lock().unwrap().len(),
                before_reqs,
                "blocked downgrade must abort BEFORE downloading runtime asset"
            );
            assert_eq!(
                fs::read(rt_bin.join("java.exe")).unwrap(),
                b"installed-newer-java"
            );

            // Case B: mixed states — Enhanced at build_id = 8, standalone runtime upgraded to build_id = 25.
            let mut older_enh = newer_enh_state.clone();
            older_enh.build_id = 8;
            write_json_atomic(&game_dir.join(STATE_FILE), &older_enh).unwrap();
            let newer_standalone = InstalledStandaloneRuntimeState {
                schema_version: 1,
                tag: "enhanced-v0.9.0-b25".to_string(),
                build_id: 25,
                version: "rt-25".to_string(),
                sha256: "4".repeat(64),
                installed_at: Utc::now().to_rfc3339(),
                managed_files: vec![],
            };
            write_json_atomic(&game_dir.join(RUNTIME_STATE_FILE), &newer_standalone).unwrap();

            let status_mixed = check_bundled_runtime_status_with_options(
                &launcher_dir,
                Some(&game_dir),
                None,
                false,
                false,
                &endpoints,
            )
            .await
            .unwrap();
            assert!(status_mixed.downgrade_blocked);
            assert_eq!(status_mixed.installed_build_id, Some(25));
            assert!(!status_mixed.update_available);

            // Case C: portable target (game_dir = None -> target_root = launcher_dir) with standalone state build_id = 30.
            let portable_rt_bin = launcher_dir.join("runtime").join("bin");
            fs::create_dir_all(&portable_rt_bin).unwrap();
            fs::write(portable_rt_bin.join("java.exe"), b"portable-newer-java").unwrap();
            let portable_standalone = InstalledStandaloneRuntimeState {
                schema_version: 1,
                tag: "enhanced-v0.9.0-b30".to_string(),
                build_id: 30,
                version: "rt-30".to_string(),
                sha256: "5".repeat(64),
                installed_at: Utc::now().to_rfc3339(),
                managed_files: vec![],
            };
            write_json_atomic(&launcher_dir.join(RUNTIME_STATE_FILE), &portable_standalone).unwrap();

            let status_portable = check_bundled_runtime_status_with_options(
                &launcher_dir,
                None,
                None,
                false,
                false,
                &endpoints,
            )
            .await
            .unwrap();
            assert!(status_portable.downgrade_blocked);
            assert_eq!(status_portable.installed_build_id, Some(30));
            assert!(!status_portable.update_available);

            let portable_err = install_bundled_runtime_with_endpoints_and_exe_dir(
                &launcher_dir,
                None,
                None,
                &status_portable.manifest,
                &status_portable.runtime_asset_url,
                None,
                true,
                &cancel,
                || false,
                &endpoints,
                |_| {},
            )
            .await
            .unwrap_err();
            assert!(
                portable_err.to_ascii_lowercase().contains("downgrade"),
                "unexpected portable err: {}",
                portable_err
            );

            // Case C2: distinct launcher_dir (with bundled runtime build_id = 30) + older game_dir (build_id = 5):
            // resolve_runtime_target_root chooses launcher_dir, so build_id check MUST use launcher_dir (30), NOT game_dir (5)!
            let mut older_game_enh = newer_enh_state.clone();
            older_game_enh.build_id = 5;
            write_json_atomic(&game_dir.join(STATE_FILE), &older_game_enh).unwrap();
            fs::remove_file(game_dir.join(RUNTIME_STATE_FILE)).unwrap();
            let status_launcher_root = check_bundled_runtime_status_with_options(
                &launcher_dir,
                Some(&game_dir),
                None,
                false,
                false,
                &endpoints,
            )
            .await
            .unwrap();
            assert!(status_launcher_root.downgrade_blocked);
            assert_eq!(status_launcher_root.installed_build_id, Some(30));
            assert!(!status_launcher_root.update_available);

            // Case D: with fresh launcher_dir (no launcher/runtime), target_root is game_dir.
            // Same build_id (10 == 10) is NOT downgrade_blocked; older installed (build_id = 5) reports update_available = true.
            let clean_launcher_dir = tmp.join("launcher_clean");
            fs::create_dir_all(&clean_launcher_dir).unwrap();
            let mut same_enh = newer_enh_state.clone();
            same_enh.build_id = 10;
            same_enh.components.runtime.version = status.manifest.components.runtime.version.clone();
            same_enh.components.runtime.sha256 = status.manifest.components.runtime.sha256.clone();
            write_json_atomic(&game_dir.join(STATE_FILE), &same_enh).unwrap();
            let status_same = check_bundled_runtime_status_with_options(
                &clean_launcher_dir,
                Some(&game_dir),
                None,
                false,
                false,
                &endpoints,
            )
            .await
            .unwrap();
            assert!(!status_same.downgrade_blocked);
            assert_eq!(status_same.installed_build_id, Some(10));
            assert!(!status_same.update_available);

            let mut older_local = newer_enh_state;
            older_local.build_id = 5;
            write_json_atomic(&game_dir.join(STATE_FILE), &older_local).unwrap();
            let status_upgrade = check_bundled_runtime_status_with_options(
                &clean_launcher_dir,
                Some(&game_dir),
                None,
                false,
                false,
                &endpoints,
            )
            .await
            .unwrap();
            assert!(!status_upgrade.downgrade_blocked);
            assert_eq!(status_upgrade.installed_build_id, Some(5));
            assert!(status_upgrade.update_available);

            stop_mock_server(&base, srv);
            let _ = fs::remove_dir_all(&tmp);
        });
    }

    #[test]
    fn offline_bundle_fresh_install_core_only_upgrade_rollback_and_tamper_guards() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let tmp = std::env::temp_dir().join(format!("raja-offline-7d-{}", Uuid::new_v4()));
            let bundle_v1 = tmp.join("bundle-v1");
            let bundle_v2 = tmp.join("bundle-v2");
            let bundle_no_manifest = tmp.join("bundle-no-manifest");
            let game_dir = tmp.join("game");
            fs::create_dir_all(&bundle_v1).unwrap();
            fs::create_dir_all(&bundle_v2).unwrap();
            fs::create_dir_all(&bundle_no_manifest).unwrap();

            // Missing enhanced-manifest.json with SHA256SUMS.txt yields clear guidance
            fs::write(bundle_no_manifest.join("SHA256SUMS.txt"), "deadbeef  core.zip\n").unwrap();
            let missing_err = inspect_offline_enhanced_bundle(&bundle_no_manifest, &game_dir)
                .unwrap_err();
            assert!(missing_err.contains("enhanced-manifest.json"));
            assert!(missing_err.contains("SHA256SUMS.txt"));

            // Synthetic v1 release with core, deps (+seed), runtime
            let (m1, urls1, routes1) = build_synthetic_release_routes(
                "http://127.0.0.1:1",
                "enhanced-v0.9.0-build.1",
                1,
                "0.9.0",
                &[("lib/beatoraja-0.9.0.jar", b"core-v1-bytes")],
                &[("skin/default/play.lua", b"-- seed v1")],
                &[("lib/dep-a.jar", b"dep-a-v1")],
                &[("runtime/bin/java.exe", b"rt-v1")],
                vec!["player".to_string()],
                "1",
                "1",
                "1",
            );
            let write_route = |dir: &Path, url: &str, name: &str, routes: &HashMap<String, (u16, String, Vec<u8>)>| {
                let path = url.strip_prefix("http://127.0.0.1:1").unwrap();
                fs::write(dir.join(name), &routes[path].2).unwrap();
            };
            write_json_atomic(&bundle_v1.join(ENHANCED_MANIFEST_ASSET), &m1).unwrap();
            write_route(&bundle_v1, &urls1.core, &m1.components.core.asset, &routes1);
            write_route(&bundle_v1, &urls1.deps, &m1.components.deps.asset, &routes1);
            write_route(&bundle_v1, &urls1.runtime, &m1.components.runtime.asset, &routes1);

            let inspected_v1 = inspect_offline_enhanced_bundle(&bundle_v1, &game_dir).unwrap();
            assert!(inspected_v1.ready_to_apply);
            assert_eq!(inspected_v1.plan.mode, "fresh_install");
            assert_eq!(inspected_v1.components.iter().filter(|c| c.required).count(), 3);

            let mut launcher_data = LauncherData::default();
            let cancel = AtomicBool::new(false);
            let res_v1 = apply_offline_enhanced_bundle_with_process_check(
                &bundle_v1,
                &game_dir,
                ApplyEnhancedOptions::default(),
                &cancel,
                || false,
                &mut launcher_data,
                |_| {},
            )
            .await
            .unwrap();
            assert_eq!(res_v1.applied_build_id, 1);
            assert_eq!(fs::read(game_dir.join("lib/beatoraja-0.9.0.jar")).unwrap(), b"core-v1-bytes");
            assert_eq!(fs::read_to_string(game_dir.join("skin/default/play.lua")).unwrap(), "-- seed v1");
            assert!(game_dir.join("player").is_dir());

            // Simulate user seed edit (must survive offline upgrade!)
            fs::write(game_dir.join("skin/default/play.lua"), "-- user edit").unwrap();

            // Synthetic v2 release where only core changed; put ONLY core.zip in bundle_v2
            let (m2, urls2, routes2) = build_synthetic_release_routes(
                "http://127.0.0.1:1",
                "enhanced-v0.9.0-build.2",
                2,
                "0.9.0",
                &[("lib/beatoraja-0.9.0.jar", b"core-v2-bytes")],
                &[("skin/default/play.lua", b"-- seed v1")],
                &[("lib/dep-a.jar", b"dep-a-v1")],
                &[("runtime/bin/java.exe", b"rt-v1")],
                vec!["player".to_string()],
                "2",
                "1",
                "1",
            );
            write_json_atomic(&bundle_v2.join(ENHANCED_MANIFEST_ASSET), &m2).unwrap();
            write_route(&bundle_v2, &urls2.core, &m2.components.core.asset, &routes2);

            let inspected_v2 = inspect_offline_enhanced_bundle(&bundle_v2, &game_dir).unwrap();
            assert!(inspected_v2.ready_to_apply);
            assert_eq!(inspected_v2.plan.mode, "upgrade");
            assert_eq!(inspected_v2.plan.components_to_download, vec!["core"]);

            // Tampered core ZIP (same size, wrong byte) fails closed without touching v1
            let core_v2_path = bundle_v2.join(&m2.components.core.asset);
            let orig_v2 = fs::read(&core_v2_path).unwrap();
            let mut tampered = orig_v2.clone();
            tampered[0] ^= 0xFF;
            fs::write(&core_v2_path, &tampered).unwrap();
            let tamper_err = apply_offline_enhanced_bundle_with_process_check(
                &bundle_v2,
                &game_dir,
                ApplyEnhancedOptions::default(),
                &cancel,
                || false,
                &mut launcher_data,
                |_| {},
            )
            .await
            .unwrap_err();
            assert!(tamper_err.contains("SHA-256 mismatch"));
            assert_eq!(fs::read(game_dir.join("lib/beatoraja-0.9.0.jar")).unwrap(), b"core-v1-bytes");
            assert!(!game_dir.join(TX_FILE).exists());

            // Restore valid core v2 -> upgrade succeeds, preserves user config, rollback restores v1
            fs::write(&core_v2_path, &orig_v2).unwrap();
            let res_v2 = apply_offline_enhanced_bundle_with_process_check(
                &bundle_v2,
                &game_dir,
                ApplyEnhancedOptions::default(),
                &cancel,
                || false,
                &mut launcher_data,
                |_| {},
            )
            .await
            .unwrap();
            assert_eq!(res_v2.applied_build_id, 2);
            assert_eq!(res_v2.components_downloaded, vec!["core"]);
            assert_eq!(fs::read(game_dir.join("lib/beatoraja-0.9.0.jar")).unwrap(), b"core-v2-bytes");
            assert_eq!(fs::read_to_string(game_dir.join("skin/default/play.lua")).unwrap(), "-- user edit");

            let rb = rollback_last_enhanced_update(&game_dir).unwrap();
            assert_eq!(rb.restored_build_id, Some(1));
            assert_eq!(fs::read(game_dir.join("lib/beatoraja-0.9.0.jar")).unwrap(), b"core-v1-bytes");

            let _ = fs::remove_dir_all(&tmp);
        });
    }

    #[test]
    fn instance_update_channel_blocks_beta_and_unmanaged_and_flags_beta_dir() {
        assert_eq!(normalize_instance_update_channel("AUTO").unwrap(), "auto");
        assert_eq!(normalize_instance_update_channel("enhanced_dev").unwrap(), "enhanced_dev");
        assert_eq!(normalize_instance_update_channel("unmanaged").unwrap(), "unmanaged");
        assert!(normalize_instance_update_channel("nightly").is_err());

        assert!(check_instance_channel_block("auto", ENHANCED_CHANNEL).is_none());
        assert!(check_instance_channel_block("enhanced", ENHANCED_CHANNEL).is_none());
        assert!(check_instance_channel_block("enhanced_dev", ENHANCED_CHANNEL)
            .unwrap()
            .contains("INSTANCE_CHANNEL_MISMATCH"));
        assert!(check_instance_channel_block("enhanced_dev", "enhanced_dev").is_none());
        assert!(check_instance_channel_block("unmanaged", ENHANCED_CHANNEL)
            .unwrap()
            .contains("INSTANCE_CHANNEL_UNMANAGED"));
        assert!(check_instance_channel_block("unmanaged", "enhanced_dev")
            .unwrap()
            .contains("INSTANCE_CHANNEL_UNMANAGED"));
        assert!(check_instance_channel_block("unknown_chan", ENHANCED_CHANNEL)
            .unwrap()
            .contains("INSTANCE_CHANNEL_UNKNOWN"));

        assert!(dir_name_looks_like_beta_or_dev(Path::new(r"D:\Games\Beatoraja_Desout_Beta")));
        assert!(dir_name_looks_like_beta_or_dev(Path::new(r"D:\Games\beatoraja-enhanced-dev")));
        assert!(!dir_name_looks_like_beta_or_dev(Path::new(r"D:\Games\Beatoraja_Desout")));

        // Legacy JSON omitting updateChannel defaults to "auto"
        let legacy_json = r#"{
            "id": "legacy-1",
            "name": "Legacy",
            "gameDir": "D:\\Games\\Beatoraja_Desout_Beta",
            "selectedCoreJar": "lib/beatoraja-0.9.0.jar",
            "runtimeMode": "bundled",
            "customJavaPath": null,
            "jvmMaxMemMb": 4096,
            "jvmExtraArgs": "",
            "processPriority": "normal",
            "protectConfig": true,
            "mods": [],
            "enabledIrPaths": [],
            "extraIrDirs": [],
            "presets": [],
            "activePresetId": null
        }"#;
        let mut legacy_inst: GameInstance = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(legacy_inst.update_channel, "auto");

        // Block enforcement before any disk mutation
        let tmp = std::env::temp_dir().join(format!("raja-chan-guard-{}", Uuid::new_v4()));
        let beta_dir = tmp.join("Beatoraja_Desout_Beta");
        fs::create_dir_all(beta_dir.join("lib")).unwrap();
        fs::write(beta_dir.join("lib/beatoraja-0.9.0.jar"), b"beta-core-bytes").unwrap();
        let manifest = build_synthetic_release_routes(
            "http://127.0.0.1:1",
            "enhanced-v0.9.0-build.10",
            10,
            "0.9.0",
            &[("lib/beatoraja-0.9.0.jar", b"stable-core-bytes")],
            &[],
            &[("lib/dep-a.jar", b"dep-a-v1")],
            &[("runtime/bin/java.exe", b"rt-v1")],
            vec!["player".to_string()],
            "1",
            "1",
            "1",
        )
        .0;

        // "auto" on Beatoraja_Desout_Beta flags looks_like_beta_or_custom_dir AND beta_dir_requires_explicit_channel
        let plan = plan_enhanced_install_or_update(&beta_dir, &manifest).unwrap();
        assert_eq!(plan.mode, "first_adoption_needs_confirm");
        assert!(plan.looks_like_beta_or_custom_dir);
        assert!(plan.beta_dir_requires_explicit_channel);

        // Legacy JSON defaulting to "auto" on an existing Beta dir MUST be blocked before overwrite
        legacy_inst.game_dir = beta_dir.to_string_lossy().to_string();
        let legacy_data = LauncherData {
            language: None,
            active_instance_id: Some("legacy-1".to_string()),
            instances: vec![legacy_inst.clone()],
            global_custom_java_path: None,
            update_mirror_base_url: None,
            mod_feeds: Vec::new(),
        };
        assert!(
            ensure_instance_channel_allows_apply(&legacy_data, &beta_dir, Some("legacy-1"), ENHANCED_CHANNEL)
                .unwrap_err()
                .contains("INSTANCE_CHANNEL_BETA_DIR_PROTECTED")
        );
        // Unregistered non-empty Beta dir MUST also be blocked
        let empty_reg_data = LauncherData {
            language: None,
            active_instance_id: None,
            instances: vec![],
            global_custom_java_path: None,
            update_mirror_base_url: None,
            mod_feeds: Vec::new(),
        };
        assert!(
            ensure_instance_channel_allows_apply(&empty_reg_data, &beta_dir, None, ENHANCED_CHANNEL)
                .unwrap_err()
                .contains("INSTANCE_CHANNEL_BETA_DIR_PROTECTED")
        );

        // Dual-instance same physical directory: BOTH orders MUST enforce sibling protection!
        legacy_inst.update_channel = "enhanced_dev".to_string();
        let mut enh_inst = legacy_inst.clone();
        enh_inst.id = "enh-1".to_string();
        enh_inst.update_channel = "enhanced".to_string();
        let data_beta_first = LauncherData {
            language: None,
            active_instance_id: Some("enh-1".to_string()),
            instances: vec![legacy_inst.clone(), enh_inst.clone()],
            global_custom_java_path: None,
            update_mirror_base_url: None,
            mod_feeds: Vec::new(),
        };
        let data_enh_first = LauncherData {
            language: None,
            active_instance_id: Some("enh-1".to_string()),
            instances: vec![enh_inst.clone(), legacy_inst.clone()],
            global_custom_java_path: None,
            update_mirror_base_url: None,
            mod_feeds: Vec::new(),
        };
        for d in [&data_beta_first, &data_enh_first] {
            assert!(ensure_instance_channel_allows_apply(d, &beta_dir, Some("legacy-1"), ENHANCED_CHANNEL)
                .unwrap_err()
                .contains("INSTANCE_CHANNEL_MISMATCH"));
            assert!(ensure_instance_channel_allows_apply(d, &beta_dir, Some("enh-1"), ENHANCED_CHANNEL)
                .unwrap_err()
                .contains("INSTANCE_CHANNEL_MISMATCH"));
            assert!(ensure_instance_channel_allows_apply(d, &beta_dir, None, ENHANCED_CHANNEL)
                .unwrap_err()
                .contains("INSTANCE_CHANNEL_MISMATCH"));
        }

        // Dual-instance unmanaged on normal directory: BOTH orders blocked!
        let normal_dir = tmp.join("Beatoraja_Desout");
        fs::create_dir_all(&normal_dir).unwrap();
        let mut unm_norm = legacy_inst.clone();
        unm_norm.game_dir = normal_dir.to_string_lossy().to_string();
        unm_norm.update_channel = "unmanaged".to_string();
        let mut enh_norm = enh_inst.clone();
        enh_norm.game_dir = normal_dir.to_string_lossy().to_string();
        for pair in [vec![unm_norm.clone(), enh_norm.clone()], vec![enh_norm.clone(), unm_norm.clone()]] {
            let d = LauncherData {
                language: None,
                active_instance_id: Some("enh-1".to_string()),
                instances: pair,
                global_custom_java_path: None,
                update_mirror_base_url: None,
                mod_feeds: Vec::new(),
            };
            assert!(ensure_instance_channel_allows_apply(&d, &normal_dir, Some("enh-1"), ENHANCED_CHANNEL)
                .unwrap_err()
                .contains("INSTANCE_CHANNEL_UNMANAGED"));
        }

        // Dual-instance [auto, enhanced] and [enhanced, auto] on Beta dir: BOTH orders blocked until all entries are explicit enhanced
        let mut auto_beta = legacy_inst.clone();
        auto_beta.update_channel = "auto".to_string();
        for pair in [vec![auto_beta.clone(), enh_inst.clone()], vec![enh_inst.clone(), auto_beta.clone()]] {
            let d = LauncherData {
                language: None,
                active_instance_id: Some("enh-1".to_string()),
                instances: pair,
                global_custom_java_path: None,
                update_mirror_base_url: None,
                mod_feeds: Vec::new(),
            };
            assert!(ensure_instance_channel_allows_apply(&d, &beta_dir, Some("enh-1"), ENHANCED_CHANNEL)
                .unwrap_err()
                .contains("INSTANCE_CHANNEL_BETA_DIR_PROTECTED"));
        }

        // Explicitly switching all entries on Beta dir to "enhanced" unlocks apply
        let mut explicit_beta = legacy_inst.clone();
        explicit_beta.update_channel = "enhanced".to_string();
        let all_enh_data = LauncherData {
            language: None,
            active_instance_id: Some("enh-1".to_string()),
            instances: vec![explicit_beta, enh_inst.clone()],
            global_custom_java_path: None,
            update_mirror_base_url: None,
            mod_feeds: Vec::new(),
        };
        assert!(ensure_instance_channel_allows_apply(&all_enh_data, &beta_dir, Some("enh-1"), ENHANCED_CHANNEL).is_ok());

        // Offline apply also blocks legacy "auto" on Beta dir and dual-instance enhanced_dev before touching disk
        let bundle_dir = tmp.join("bundle");
        fs::create_dir_all(&bundle_dir).unwrap();
        write_json_atomic(&bundle_dir.join(ENHANCED_MANIFEST_ASSET), &manifest).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let cancel = AtomicBool::new(false);
        let mut legacy_mut = legacy_data.clone();
        let legacy_offline_err = rt
            .block_on(apply_offline_enhanced_bundle_with_process_check(
                &bundle_dir,
                &beta_dir,
                ApplyEnhancedOptions {
                    allow_in_place_adopt: true,
                    allow_modified_overwrite: true,
                    target_instance_id: Some("legacy-1".to_string()),
                    ..Default::default()
                },
                &cancel,
                || false,
                &mut legacy_mut,
                |_| {},
            ))
            .unwrap_err();
        assert!(legacy_offline_err.contains("INSTANCE_CHANNEL_BETA_DIR_PROTECTED"));
        assert_eq!(fs::read(beta_dir.join("lib/beatoraja-0.9.0.jar")).unwrap(), b"beta-core-bytes");

        let mut data_mut = data_beta_first.clone();
        let offline_err = rt
            .block_on(apply_offline_enhanced_bundle_with_process_check(
                &bundle_dir,
                &beta_dir,
                ApplyEnhancedOptions {
                    allow_in_place_adopt: true,
                    allow_modified_overwrite: true,
                    target_instance_id: Some("enh-1".to_string()),
                    ..Default::default()
                },
                &cancel,
                || false,
                &mut data_mut,
                |_| {},
            ))
            .unwrap_err();
        assert!(offline_err.contains("INSTANCE_CHANNEL_MISMATCH"));
        assert_eq!(fs::read(beta_dir.join("lib/beatoraja-0.9.0.jar")).unwrap(), b"beta-core-bytes");

        // upsert_enhanced_instance must never overwrite explicit enhanced_dev / unmanaged
        let mut dev_data = data_beta_first.clone();
        let kept_dev = upsert_enhanced_instance(
            &mut dev_data,
            &beta_dir,
            None,
            "lib/beatoraja-0.9.0.jar",
            Some("legacy-1"),
            false,
        );
        assert_eq!(kept_dev.update_channel, "enhanced_dev");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn allowed_seed_exact_permits_only_random_default_json_and_preserves_existing() {
        assert!(is_allowed_seed_path("random/default.json"));
        assert!(!is_allowed_seed_path("random/custom.json"));
        assert!(!is_allowed_seed_path("random/sub/default.json"));
        assert!(!is_allowed_seed_path("random/default.json.bak"));

        let tmp = std::env::temp_dir().join(format!("raja-upd-rand-seed-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp.join("random")).unwrap();
        let existing_bytes = br#"{"user":"keep-me"}"#;
        fs::write(tmp.join("random/default.json"), existing_bytes).unwrap();

        // Managed removal must skip allowed seed file `random/default.json` and keep it intact.
        assert!(!safe_remove_managed_file(&tmp, "random/default.json").unwrap());
        assert_eq!(fs::read(tmp.join("random/default.json")).unwrap(), existing_bytes);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn e1_to_e2_coexistence_paths_migration_and_dynamic_java_major() {
        assert_eq!(ENHANCED_CORE_JAR_REL, "lib/beatoraja-e-0.9.0.jar");
        assert!(is_valid_core_managed_path("lib/beatoraja-e-0.9.0.jar"));
        assert!(is_valid_core_managed_path("lib/beatoraja-0.9.0.jar"));
        assert!(is_valid_core_managed_path("beatoraja-e-portable.bat"));
        assert!(is_valid_core_managed_path("beatoraja-portable.bat"));
        assert!(!is_valid_core_managed_path("beatoraja.jar"));
        assert!(is_valid_deps_managed_path("bin/beatoraja-e"));
        assert!(is_valid_deps_managed_path("bin/beatoraja-e.bat"));
        assert!(is_valid_deps_managed_path("bin/beatoraja"));
        assert!(is_valid_deps_managed_path("bin/beatoraja.bat"));
        assert!(!is_valid_deps_managed_path("lib/beatoraja-0.9.0.jar"));
        assert!(!is_valid_deps_managed_path("lib/beatoraja-e-0.9.0.jar"));
        assert!(!is_valid_deps_managed_path("lib/lr2oraja-0.8.8.jar"));
        assert!(is_retired_stock_colliding_path("lib/beatoraja-0.9.0.jar"));
        assert!(is_retired_stock_colliding_path("lib/lr2oraja-0.8.8.jar"));
        assert!(is_retired_stock_colliding_path("beatoraja-portable.bat"));
        assert!(is_retired_stock_colliding_path("bin/beatoraja"));
        assert!(is_retired_stock_colliding_path("bin/beatoraja.bat"));
        assert!(!is_retired_stock_colliding_path("lib/beatoraja-e-0.9.0.jar"));
        assert!(!is_retired_stock_colliding_path("beatoraja-e-portable.bat"));
        assert!(!is_retired_stock_colliding_path("bin/beatoraja-e.bat"));

        let tmp = std::env::temp_dir().join(format!("raja-upd-e1-e2-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp.join("lib")).unwrap();
        fs::create_dir_all(tmp.join("bin")).unwrap();
        fs::create_dir_all(tmp.join("runtime")).unwrap();

        let e1_core_bytes = b"ENHANCED_E1_CORE";
        let e1_bat_bytes = b"E1_BAT";
        let e1_port_bytes = b"E1_PORTABLE";
        let stock_root_bytes = b"STOCK_ROOT_JAR";
        fs::write(tmp.join("lib/beatoraja-0.9.0.jar"), e1_core_bytes).unwrap();
        fs::write(tmp.join("bin/beatoraja.bat"), e1_bat_bytes).unwrap();
        fs::write(tmp.join("beatoraja-portable.bat"), e1_port_bytes).unwrap();
        fs::write(tmp.join("beatoraja.jar"), stock_root_bytes).unwrap();
        fs::write(tmp.join("runtime/release"), b"JAVA_VERSION=\"17.0.21.1\"").unwrap();

        let e1_state = InstalledEnhancedState {
            schema_version: 1,
            build_id: 1,
            game_version: "0.9.0".to_string(),
            tag: "enhanced-v0.9.0_e1".to_string(),
            commit_sha: "a".repeat(40),
            installed_at: "2027-01-01T00:00:00Z".to_string(),
            components: InstalledEnhancedComponents {
                core: InstalledComponentState {
                    version: "0.9.0_e1".to_string(),
                    sha256: "b".repeat(64),
                    managed_files: vec![
                        make_entry("lib/beatoraja-0.9.0.jar", e1_core_bytes),
                        make_entry("beatoraja-portable.bat", e1_port_bytes),
                    ],
                },
                deps: InstalledComponentState {
                    version: "1".to_string(),
                    sha256: "c".repeat(64),
                    managed_files: vec![make_entry("bin/beatoraja.bat", e1_bat_bytes)],
                },
                runtime: InstalledComponentState {
                    version: "17.0.21.1".to_string(),
                    sha256: "d".repeat(64),
                    managed_files: vec![make_entry("runtime/release", b"JAVA_VERSION=\"17.0.21.1\"")],
                },
            },
        };
        write_json_atomic(&tmp.join(STATE_FILE), &e1_state).unwrap();
        assert_eq!(
            resolve_installed_core_jar_path(&e1_state).as_deref(),
            Some("lib/beatoraja-0.9.0.jar")
        );

        let e2_core_bytes: &[u8] = b"ENHANCED_E2_CORE";
        let e2_bat_bytes: &[u8] = b"E2_BAT";
        let e2_port_bytes: &[u8] = b"E2_PORTABLE";
        let e2_rt_bytes: &[u8] = b"JAVA_VERSION=\"25.0.5.1\"";
        let (mut e2_manifest, _, _) = build_synthetic_release_routes(
            "http://127.0.0.1:0",
            "enhanced-v0.9.0_e2",
            2,
            "0.9.0",
            &[
                ("lib/beatoraja-e-0.9.0.jar", e2_core_bytes),
                ("beatoraja-e-portable.bat", e2_port_bytes),
            ],
            &[],
            &[("bin/beatoraja-e.bat", e2_bat_bytes)],
            &[("runtime/release", e2_rt_bytes)],
            vec![],
            "0.9.0_e2",
            "1",
            "25.0.5.1",
        );
        e2_manifest.components.runtime.java_major = Some(25);
        assert_eq!(manifest_expected_java_major(&e2_manifest), 25);
        let mut e1_rt_manifest = e2_manifest.clone();
        e1_rt_manifest.components.runtime.java_major = Some(17);
        assert_eq!(manifest_expected_java_major(&e1_rt_manifest), 17);
        let mut default_manifest = e2_manifest.clone();
        default_manifest.components.runtime.java_major = None;
        assert_eq!(manifest_expected_java_major(&default_manifest), 25);

        // Case A: untouched e1 files are cleanly scheduled for retirement, root beatoraja.jar untouched.
        let plan_clean = plan_enhanced_install_or_update(&tmp, &e2_manifest).unwrap();
        assert!(plan_clean.conflicts.is_empty(), "unexpected conflicts: {:?}", plan_clean.conflicts);
        assert!(plan_clean.files_to_delete.iter().any(|p| p == "lib/beatoraja-0.9.0.jar"));
        assert!(plan_clean.files_to_delete.iter().any(|p| p == "bin/beatoraja.bat"));
        assert!(plan_clean.files_to_delete.iter().any(|p| p == "beatoraja-portable.bat"));

        // Instance following: e1 instance follows to e2, stock root instance stays untouched.
        let mut data = LauncherData::default();
        let mut inst_e1 = storage::build_enhanced_instance_from_dir(
            &tmp,
            Some("Enhanced".to_string()),
            Some("lib/beatoraja-0.9.0.jar"),
        );
        inst_e1.id = "inst-e1".to_string();
        let mut inst_stock = storage::build_enhanced_instance_from_dir(
            &tmp,
            Some("Stock".to_string()),
            Some("beatoraja.jar"),
        );
        inst_stock.id = "inst-stock".to_string();
        data.instances.push(inst_e1);
        data.instances.push(inst_stock);
        let _ = upsert_enhanced_instance_with_migration(
            &mut data,
            &tmp,
            None,
            "lib/beatoraja-e-0.9.0.jar",
            Some("inst-e1"),
            false,
            Some("lib/beatoraja-0.9.0.jar"),
        );
        assert_eq!(data.instances[0].selected_core_jar.as_deref(), Some("lib/beatoraja-e-0.9.0.jar"));
        assert_eq!(data.instances[1].selected_core_jar.as_deref(), Some("beatoraja.jar"));

        // Case B: user manually replaced retired e1 paths with stock 0.9.0 files ->
        // neither deleted nor offered as overwritable `locally_modified_before_delete` conflicts.
        fs::write(tmp.join("lib/beatoraja-0.9.0.jar"), b"STOCK_090_MANUAL_REPLACE").unwrap();
        fs::write(tmp.join("bin/beatoraja.bat"), b"STOCK_BAT_MANUAL_REPLACE").unwrap();
        fs::write(tmp.join("beatoraja-portable.bat"), b"STOCK_PORTABLE_MANUAL_REPLACE").unwrap();
        let plan_stock = plan_enhanced_install_or_update(&tmp, &e2_manifest).unwrap();
        for stock_rel in [
            "lib/beatoraja-0.9.0.jar",
            "bin/beatoraja.bat",
            "beatoraja-portable.bat",
        ] {
            assert!(
                !plan_stock.files_to_delete.iter().any(|p| p == stock_rel),
                "stock-colliding path {} must not enter files_to_delete",
                stock_rel
            );
            assert!(
                !plan_stock.conflicts.iter().any(|c| c.path == stock_rel),
                "stock-colliding path {} must not enter overwritable conflicts",
                stock_rel
            );
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn e1_to_e2_overwrite_preserves_replaced_stock_files_and_blocks_deps_core_jar() {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
        let make_e1_state = |core: &[u8], port: &[u8], bat: &[u8], rt: &[u8]| {
            InstalledEnhancedState {
                schema_version: 1,
                build_id: 1,
                game_version: "0.9.0".to_string(),
                tag: "enhanced-v0.9.0_e1".to_string(),
                commit_sha: "a".repeat(40),
                installed_at: "2027-01-01T00:00:00Z".to_string(),
                components: InstalledEnhancedComponents {
                    core: InstalledComponentState {
                        version: "0.9.0_e1".to_string(),
                        sha256: "b".repeat(64),
                        managed_files: vec![
                            make_entry("lib/beatoraja-0.9.0.jar", core),
                            make_entry("beatoraja-portable.bat", port),
                        ],
                    },
                    deps: InstalledComponentState {
                        version: "1".to_string(),
                        sha256: "c".repeat(64),
                        managed_files: vec![make_entry("bin/beatoraja.bat", bat)],
                    },
                    runtime: InstalledComponentState {
                        version: "17.0.21.1".to_string(),
                        sha256: "d".repeat(64),
                        managed_files: vec![make_entry("runtime/release", rt)],
                    },
                },
            }
        };

        let e1_core = b"ENHANCED_E1_CORE";
        let e1_port = b"ENHANCED_E1_PORTABLE";
        let e1_bat = b"ENHANCED_E1_BAT";
        let e1_rt = b"JAVA_VERSION=\"17.0.21.1\"";
        let stock_root = b"STOCK_ROOT_JAR";
        let stock_090 = b"STOCK_090_REPLACED_BY_USER";
        let stock_port = b"STOCK_PORTABLE_REPLACED_BY_USER";
        let stock_bat = b"STOCK_BAT_REPLACED_BY_USER";
        let e2_core = b"ENHANCED_E2_CORE";
        let e2_port = b"ENHANCED_E2_PORTABLE";
        let e2_bat = b"ENHANCED_E2_BAT";
        let e2_rt = b"JAVA_VERSION=\"25.0.5.1\"";

        // Sub-case 1: User replaced all 3 retired e1 files with stock 0.9.0, ALSO modified
        // runtime/release, and checked `allow_modified_overwrite = true`.
        let tmp1 = std::env::temp_dir().join(format!("raja-upd-e2-keep-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp1.join("lib")).unwrap();
        fs::create_dir_all(tmp1.join("bin")).unwrap();
        fs::create_dir_all(tmp1.join("runtime")).unwrap();
        fs::write(tmp1.join("beatoraja.jar"), stock_root).unwrap();
        fs::write(tmp1.join("lib/beatoraja-0.9.0.jar"), stock_090).unwrap();
        fs::write(tmp1.join("beatoraja-portable.bat"), stock_port).unwrap();
        fs::write(tmp1.join("bin/beatoraja.bat"), stock_bat).unwrap();
        fs::write(tmp1.join("runtime/release"), b"USER_MODIFIED_RUNTIME_RELEASE").unwrap();
        write_json_atomic(
            &tmp1.join(STATE_FILE),
            &make_e1_state(e1_core, e1_port, e1_bat, e1_rt),
        )
        .unwrap();

        let (mut m2, mut urls2, routes2) = build_synthetic_release_routes(
            "http://127.0.0.1:0",
            "enhanced-v0.9.0_e2",
            2,
            "0.9.0",
            &[
                ("lib/beatoraja-e-0.9.0.jar", e2_core),
                ("beatoraja-e-portable.bat", e2_port),
            ],
            &[],
            &[("bin/beatoraja-e.bat", e2_bat)],
            &[("runtime/release", e2_rt)],
            vec![],
            "0.9.0_e2",
            "1",
            "25.0.5.1",
        );
        m2.min_launcher_version = "0.3.7".to_string();
        let (base2, _hits2, srv2) = spawn_mock_http_server(routes2, 0);
        urls2.core = urls2.core.replace("http://127.0.0.1:0", &base2);
        urls2.deps = urls2.deps.replace("http://127.0.0.1:0", &base2);
        urls2.runtime = urls2.runtime.replace("http://127.0.0.1:0", &base2);
        let ep2 = EndpointConfig {
            api_base_url: base2.clone(),
            allow_insecure_http_for_tests: true,
        };
        let cancel = AtomicBool::new(false);

        let mut data1 = LauncherData::default();
        let mut inst_e1 = storage::build_enhanced_instance_from_dir(
            &tmp1,
            Some("Enhanced".to_string()),
            Some("lib/beatoraja-0.9.0.jar"),
        );
        inst_e1.id = "inst-e1".to_string();
        let mut inst_stock = storage::build_enhanced_instance_from_dir(
            &tmp1,
            Some("Stock".to_string()),
            Some("beatoraja.jar"),
        );
        inst_stock.id = "inst-stock".to_string();
        data1.instances.push(inst_e1);
        data1.instances.push(inst_stock);

        let res1 = apply_enhanced_install_or_update_with_endpoints(
            &tmp1,
            &m2,
            &urls2,
            ApplyEnhancedOptions {
                allow_modified_overwrite: true,
                target_instance_id: Some("inst-e1".to_string()),
                bind_enhanced_core: false,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data1,
            &ep2,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(res1.applied_build_id, 2);
        assert_eq!(res1.files_deleted, 0);
        assert_eq!(fs::read(tmp1.join("lib/beatoraja-e-0.9.0.jar")).unwrap(), e2_core);
        assert_eq!(fs::read(tmp1.join("beatoraja-e-portable.bat")).unwrap(), e2_port);
        assert_eq!(fs::read(tmp1.join("bin/beatoraja-e.bat")).unwrap(), e2_bat);
        // ALL stock files survive byte-identical even with allow_modified_overwrite=true!
        assert_eq!(fs::read(tmp1.join("beatoraja.jar")).unwrap(), stock_root);
        assert_eq!(fs::read(tmp1.join("lib/beatoraja-0.9.0.jar")).unwrap(), stock_090);
        assert_eq!(fs::read(tmp1.join("beatoraja-portable.bat")).unwrap(), stock_port);
        assert_eq!(fs::read(tmp1.join("bin/beatoraja.bat")).unwrap(), stock_bat);
        // Neither instance is silently redirected because lib/beatoraja-0.9.0.jar was NOT deleted.
        assert_eq!(
            data1.instances[0].selected_core_jar.as_deref(),
            Some("lib/beatoraja-0.9.0.jar")
        );
        assert_eq!(
            data1.instances[1].selected_core_jar.as_deref(),
            Some("beatoraja.jar")
        );

        // Sub-case 2: Untouched e1 files migrate cleanly and follow selected_core_jar to e2.
        let tmp2 = std::env::temp_dir().join(format!("raja-upd-e2-clean-{}", Uuid::new_v4()));
        fs::create_dir_all(tmp2.join("lib")).unwrap();
        fs::create_dir_all(tmp2.join("bin")).unwrap();
        fs::create_dir_all(tmp2.join("runtime")).unwrap();
        fs::write(tmp2.join("beatoraja.jar"), stock_root).unwrap();
        fs::write(tmp2.join("lib/beatoraja-0.9.0.jar"), e1_core).unwrap();
        fs::write(tmp2.join("beatoraja-portable.bat"), e1_port).unwrap();
        fs::write(tmp2.join("bin/beatoraja.bat"), e1_bat).unwrap();
        fs::write(tmp2.join("runtime/release"), e1_rt).unwrap();
        write_json_atomic(
            &tmp2.join(STATE_FILE),
            &make_e1_state(e1_core, e1_port, e1_bat, e1_rt),
        )
        .unwrap();
        let mut data2 = LauncherData::default();
        let mut inst2_e1 = storage::build_enhanced_instance_from_dir(
            &tmp2,
            Some("Enhanced".to_string()),
            Some("lib/beatoraja-0.9.0.jar"),
        );
        inst2_e1.id = "inst-e1".to_string();
        let mut inst2_stock = storage::build_enhanced_instance_from_dir(
            &tmp2,
            Some("Stock".to_string()),
            Some("beatoraja.jar"),
        );
        inst2_stock.id = "inst-stock".to_string();
        data2.instances.push(inst2_e1);
        data2.instances.push(inst2_stock);

        let res2 = apply_enhanced_install_or_update_with_endpoints(
            &tmp2,
            &m2,
            &urls2,
            ApplyEnhancedOptions {
                allow_modified_overwrite: false,
                target_instance_id: Some("inst-e1".to_string()),
                bind_enhanced_core: false,
                ..Default::default()
            },
            &cancel,
            false,
            &mut data2,
            &ep2,
            |_| {},
        )
        .await
        .unwrap();
        stop_mock_server(&base2, srv2);

        assert_eq!(res2.files_deleted, 3);
        assert!(!tmp2.join("lib/beatoraja-0.9.0.jar").exists());
        assert!(!tmp2.join("beatoraja-portable.bat").exists());
        assert!(!tmp2.join("bin/beatoraja.bat").exists());
        assert_eq!(fs::read(tmp2.join("beatoraja.jar")).unwrap(), stock_root);
        assert_eq!(
            data2.instances[0].selected_core_jar.as_deref(),
            Some("lib/beatoraja-e-0.9.0.jar")
        );
        assert_eq!(
            data2.instances[1].selected_core_jar.as_deref(),
            Some("beatoraja.jar")
        );

        // Sub-case 3: Reject stock/lr2oraja paths in e2 manifests and reject disguised core JARs in deps.
        let mut bad_lr2 = m2.clone();
        bad_lr2
            .components
            .deps
            .managed_files
            .push(make_entry("lib/lr2oraja-0.8.8.jar", b"LR2"));
        bad_lr2.components.deps = finalize_test_component(bad_lr2.components.deps);
        assert!(validate_enhanced_manifest(&bad_lr2).is_err());

        let mut bad_bat = m2.clone();
        bad_bat
            .components
            .deps
            .managed_files
            .push(make_entry("bin/beatoraja.bat", b"BAT"));
        bad_bat.components.deps = finalize_test_component(bad_bat.components.deps);
        assert!(validate_enhanced_manifest(&bad_bat).is_err());

        let mut bad_core = m2.clone();
        bad_core
            .components
            .core
            .managed_files
            .push(make_entry("beatoraja-portable.bat", b"BAT"));
        bad_core.components.core = finalize_test_component(bad_core.components.core);
        assert!(validate_enhanced_manifest(&bad_core).is_err());

        let disguised_core_jar =
            build_zip_bytes(&[("bms/player/beatoraja/MainLoader.class", b"CLASS")]);
        let (mut bad_deps_m, mut bad_deps_urls, bad_deps_routes) = build_synthetic_release_routes(
            "http://127.0.0.1:0",
            "enhanced-v0.9.0_e2",
            2,
            "0.9.0",
            &[
                ("lib/beatoraja-e-0.9.0.jar", e2_core),
                ("beatoraja-e-portable.bat", e2_port),
            ],
            &[],
            &[
                ("bin/beatoraja-e.bat", e2_bat),
                ("lib/innocent-dep.jar", &disguised_core_jar),
            ],
            &[("runtime/release", e2_rt)],
            vec![],
            "0.9.0_e2",
            "1",
            "25.0.5.1",
        );
        bad_deps_m.min_launcher_version = "0.3.7".to_string();
        let (bad_base, _bad_hits, bad_srv) = spawn_mock_http_server(bad_deps_routes, 0);
        bad_deps_urls.core = bad_deps_urls.core.replace("http://127.0.0.1:0", &bad_base);
        bad_deps_urls.deps = bad_deps_urls.deps.replace("http://127.0.0.1:0", &bad_base);
        bad_deps_urls.runtime = bad_deps_urls.runtime.replace("http://127.0.0.1:0", &bad_base);
        let bad_ep = EndpointConfig {
            api_base_url: bad_base.clone(),
            allow_insecure_http_for_tests: true,
        };
        let tmp3 = std::env::temp_dir().join(format!("raja-upd-deps-core-{}", Uuid::new_v4()));
        let mut data3 = LauncherData::default();
        let deps_err = apply_enhanced_install_or_update_with_endpoints(
            &tmp3,
            &bad_deps_m,
            &bad_deps_urls,
            ApplyEnhancedOptions::default(),
            &cancel,
            false,
            &mut data3,
            &bad_ep,
            |_| {},
        )
        .await
        .unwrap_err();
        stop_mock_server(&bad_base, bad_srv);
        assert!(
            deps_err.contains("core entrypoint"),
            "unexpected deps rejection error: {}",
            deps_err
        );
        assert!(!tmp3.join("lib/innocent-dep.jar").exists());
        assert!(!tmp3.join(STATE_FILE).exists());

        let _ = fs::remove_dir_all(&tmp1);
        let _ = fs::remove_dir_all(&tmp2);
        let _ = fs::remove_dir_all(&tmp3);
        });
    }
}
