use crate::models::JavaRuntimeInfo;
use crate::scanner::CoreLaunchTarget;
use std::collections::HashMap;
use std::fs;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Clone, Eq, PartialEq, Hash)]
struct ZgcCacheKey {
    java_exe: PathBuf,
    exe_meta: (Option<u64>, Option<SystemTime>),
    release_bytes: Option<Vec<u8>>,
    lib_modules_meta: (Option<u64>, Option<SystemTime>),
    bin_server_jvm_meta: (Option<u64>, Option<SystemTime>),
    lib_server_jvm_meta: (Option<u64>, Option<SystemTime>),
    jre_bin_server_jvm_meta: (Option<u64>, Option<SystemTime>),
}

type ZgcProbeCache = Mutex<HashMap<ZgcCacheKey, bool>>;

static ZGC_PROBE_CACHE: OnceLock<ZgcProbeCache> = OnceLock::new();

/// Returns true iff `path` is an existing file whose lowercase filename is a Java launcher executable.
pub fn is_likely_java_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    #[cfg(windows)]
    {
        lower == "java.exe" || lower == "javaw.exe"
    }
    #[cfg(not(windows))]
    {
        lower == "java"
    }
}

fn file_meta_sig(path: &Path) -> (Option<u64>, Option<SystemTime>) {
    match fs::metadata(path) {
        Ok(m) => (Some(m.len()), m.modified().ok()),
        Err(_) => (None, None),
    }
}

fn build_zgc_cache_key(java_exe: &Path) -> ZgcCacheKey {
    let canonical_exe = fs::canonicalize(java_exe).unwrap_or_else(|_| java_exe.to_path_buf());
    let exe_meta = file_meta_sig(&canonical_exe);
    let home = canonical_exe
        .parent()
        .and_then(|p| p.parent())
        .or_else(|| java_exe.parent().and_then(|p| p.parent()));

    let (
        release_bytes,
        lib_modules_meta,
        bin_server_jvm_meta,
        lib_server_jvm_meta,
        jre_bin_server_jvm_meta,
    ) = if let Some(home) = home {
        let release_bytes = fs::read(home.join("release")).ok().map(|mut b| {
            b.truncate(65536);
            b
        });
        (
            release_bytes,
            file_meta_sig(&home.join("lib").join("modules")),
            file_meta_sig(&home.join("bin").join("server").join("jvm.dll")),
            file_meta_sig(&home.join("lib").join("server").join("jvm.dll")),
            file_meta_sig(&home.join("jre").join("bin").join("server").join("jvm.dll")),
        )
    } else {
        (None, (None, None), (None, None), (None, None), (None, None))
    };

    ZgcCacheKey {
        java_exe: canonical_exe,
        exe_meta,
        release_bytes,
        lib_modules_meta,
        bin_server_jvm_meta,
        lib_server_jvm_meta,
        jre_bin_server_jvm_meta,
    }
}

fn probe_zgc_support_cached_with<F>(
    cache: &Mutex<HashMap<ZgcCacheKey, bool>>,
    java_exe: &Path,
    runner: F,
) -> bool
where
    F: FnOnce(&Path) -> bool,
{
    if !is_likely_java_executable(java_exe) {
        return false;
    }

    let key = build_zgc_cache_key(java_exe);
    if let Ok(guard) = cache.lock() {
        if let Some(&cached) = guard.get(&key) {
            return cached;
        }
    }

    let supported = runner(java_exe);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, supported);
    }
    supported
}

fn run_real_zgc_probe(java_exe: &Path) -> bool {
    let mut cmd = Command::new(java_exe);
    cmd.args(["-XX:+UseZGC", "-version"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    match cmd.spawn() {
        Ok(mut child) => {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status.success(),
                    Ok(None) => {
                        if Instant::now() >= deadline {
                            let _ = child.kill();
                            let _ = child.wait();
                            break false;
                        }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    Err(_) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break false;
                    }
                }
            }
        }
        Err(_) => false,
    }
}

/// Probes whether `java_exe` accepts `-XX:+UseZGC` without `-XX:+IgnoreUnrecognizedVMOptions`.
/// Results are cached by canonical path, executable metadata, and runtime payload metadata.
pub fn probe_zgc_support(java_exe: &Path) -> bool {
    let cache = ZGC_PROBE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    probe_zgc_support_cached_with(cache, java_exe, run_real_zgc_probe)
}

/// Returns the launcher's executable directory (used for bundled `./runtime` and portable mode).
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// Inspects a JRE/JDK home directory via its `release` file and `bin/java.exe`.
pub fn inspect_java_home(source: &str, home: &Path) -> JavaRuntimeInfo {
    let java_exe = home.join("bin").join("java.exe");
    let exists = java_exe.is_file();
    let mut version = String::new();
    let mut implementor = String::new();
    let mut has_javafx = false;
    let mut has_javafx_web = false;

    let release_path = home.join("release");
    if let Ok(content) = fs::read_to_string(&release_path) {
        for line in content.lines() {
            let line = line.trim();
            if let Some(v) = line.strip_prefix("JAVA_VERSION=") {
                version = v.trim_matches('"').to_string();
            } else if let Some(v) = line.strip_prefix("IMPLEMENTOR=") {
                implementor = v.trim_matches('"').to_string();
            } else if let Some(v) = line.strip_prefix("MODULES=") {
                if v.contains("javafx.graphics") || v.contains("javafx.controls") {
                    has_javafx = true;
                }
                if v.contains("javafx.web") {
                    has_javafx_web = true;
                }
            }
        }
    }

    // Java 8 check: jfxrt.jar in lib/ext or lib
    if !has_javafx && exists {
        let jfx8_a = home.join("lib").join("ext").join("jfxrt.jar");
        let jfx8_b = home.join("jre").join("lib").join("ext").join("jfxrt.jar");
        if jfx8_a.is_file() || jfx8_b.is_file() {
            has_javafx = true;
            has_javafx_web = true;
        }
    }

    JavaRuntimeInfo {
        source: source.to_string(),
        java_exe: java_exe.to_string_lossy().to_string(),
        home_dir: home.to_string_lossy().to_string(),
        version: if version.is_empty() && exists {
            "Unknown".to_string()
        } else {
            version
        },
        implementor,
        has_javafx,
        has_javafx_web,
        exists,
    }
}

/// Inspects a custom path which might point either to `java.exe` or to a JRE home directory.
pub fn inspect_custom_java(custom_path: &str) -> JavaRuntimeInfo {
    let p = PathBuf::from(custom_path);
    if p.is_file() {
        let valid_java_exe = is_likely_java_executable(&p);
        // Expecting .../bin/java.exe -> go up 2 levels
        if let Some(home) = p.parent().and_then(|b| b.parent()) {
            let mut info = inspect_java_home("custom", home);
            info.java_exe = p.to_string_lossy().to_string();
            info.exists = valid_java_exe;
            return info;
        }
        return JavaRuntimeInfo {
            source: "custom".to_string(),
            java_exe: custom_path.to_string(),
            home_dir: p
                .parent()
                .map(|x| x.to_string_lossy().to_string())
                .unwrap_or_default(),
            version: "Custom".to_string(),
            implementor: String::new(),
            has_javafx: false,
            has_javafx_web: false,
            exists: valid_java_exe,
        };
    }
    inspect_java_home("custom", &p)
}

/// Resolves the bundled `./runtime` directory path, preferring `launcher_exe_dir/runtime`
/// if `bin/java.exe` exists there, else `game_dir/runtime` if `bin/java.exe` exists there,
/// else `launcher_exe_dir/runtime`.
pub fn resolve_bundled_runtime_dir(launcher_exe_dir: &Path, game_dir: Option<&Path>) -> PathBuf {
    let exe_runtime = launcher_exe_dir.join("runtime");
    if exe_runtime.join("bin").join("java.exe").is_file() {
        exe_runtime
    } else if let Some(gd) = game_dir {
        let game_runtime = gd.join("runtime");
        if game_runtime.join("bin").join("java.exe").is_file() {
            game_runtime
        } else {
            exe_runtime
        }
    } else {
        exe_runtime
    }
}

/// Discovers only the bundled Java runtime for `launcher_exe_dir` and optional `game_dir`.
pub fn discover_bundled_runtime(
    launcher_exe_dir: &Path,
    game_dir: Option<&Path>,
) -> JavaRuntimeInfo {
    let bundled = resolve_bundled_runtime_dir(launcher_exe_dir, game_dir);
    inspect_java_home("bundled", &bundled)
}

/// Discovers all candidate Java runtimes relevant to a game directory using an explicit launcher executable directory.
pub fn discover_runtimes_with_exe_dir(
    launcher_exe_dir: &Path,
    game_dir: &Path,
    custom_java_path: Option<&str>,
) -> Vec<JavaRuntimeInfo> {
    let mut list = Vec::new();

    // 1. Bundled ./runtime next to launcher exe (or <game>/runtime if distinct)
    let bundled = resolve_bundled_runtime_dir(launcher_exe_dir, Some(game_dir));
    list.push(inspect_java_home("bundled", &bundled));

    // 2. Game directory ./jre (fallback to ./runtime if ./jre absent and ./runtime wasn't picked as bundled)
    let game_jre = if game_dir.join("jre").join("bin").join("java.exe").is_file() {
        game_dir.join("jre")
    } else if bundled != game_dir.join("runtime")
        && game_dir.join("runtime").join("bin").join("java.exe").is_file()
    {
        game_dir.join("runtime")
    } else {
        game_dir.join("jre")
    };
    list.push(inspect_java_home("game_jre", &game_jre));

    // 3. Custom java if configured
    if let Some(custom) = custom_java_path {
        if !custom.trim().is_empty() {
            list.push(inspect_custom_java(custom));
        }
    }

    // 4. System JAVA_HOME or PATH java.exe
    if let Ok(jh) = std::env::var("JAVA_HOME") {
        if !jh.trim().is_empty() {
            list.push(inspect_java_home("system", Path::new(&jh)));
        }
    } else if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("java.exe");
            if candidate.is_file() {
                if let Some(home) = dir.parent() {
                    list.push(inspect_java_home("system", home));
                    break;
                }
            }
        }
    }

    list
}

/// Discovers all candidate Java runtimes relevant to a game directory.
pub fn discover_runtimes(
    game_dir: &Path,
    custom_java_path: Option<&str>,
) -> Vec<JavaRuntimeInfo> {
    discover_runtimes_with_exe_dir(&exe_dir(), game_dir, custom_java_path)
}

/// Parses a Java version string (e.g. `"1.8.0_402"`, `"17.0.21.1"`, `"21.0.1"`, `"25.0.5.1"`) into its major feature version.
pub fn parse_java_major_version(version: &str) -> Option<u16> {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split('.');
    let first = parts.next()?;
    let first_digits: String = first.chars().take_while(|c| c.is_ascii_digit()).collect();
    if first_digits.is_empty() {
        return None;
    }
    let major = first_digits.parse::<u16>().ok()?;
    if major == 1 {
        let second = parts.next()?;
        let second_digits: String = second.chars().take_while(|c| c.is_ascii_digit()).collect();
        if second_digits.is_empty() {
            return None;
        }
        return second_digits.parse::<u16>().ok();
    }
    Some(major)
}

#[derive(Debug, Clone)]
pub struct ResolvedRuntime {
    pub runtime: JavaRuntimeInfo,
    pub fallback_notice: Option<String>,
}

/// Returns `Some(reason)` if `rt` cannot satisfy the target core's JavaFX or Java major version requirements.
#[allow(dead_code)]
pub fn runtime_incompatibility_reason(
    rt: &JavaRuntimeInfo,
    requires_javafx: bool,
    required_java_major: Option<u16>,
) -> Option<String> {
    runtime_incompatibility_reason_for_target(rt, requires_javafx, false, required_java_major)
}

/// Returns `Some(reason)` if `rt` cannot satisfy the target core's JavaFX, `javafx.web`, or Java major version requirements.
pub fn runtime_incompatibility_reason_for_target(
    rt: &JavaRuntimeInfo,
    requires_javafx: bool,
    requires_javafx_web: bool,
    required_java_major: Option<u16>,
) -> Option<String> {
    if !rt.exists {
        return Some(format!(
            "Java runtime '{}' was not found ({})",
            rt.source, rt.java_exe
        ));
    }
    if requires_javafx && !rt.has_javafx {
        return Some(format!(
            "Java runtime '{}' ({}) is missing JavaFX",
            rt.source, rt.version
        ));
    }
    if requires_javafx_web && !rt.has_javafx_web {
        return Some(format!(
            "Java runtime '{}' ({}) is missing javafx.web",
            rt.source, rt.version
        ));
    }
    if let (Some(req_major), Some(actual_major)) =
        (required_java_major, parse_java_major_version(&rt.version))
    {
        if actual_major < req_major {
            return Some(format!(
                "Java runtime '{}' is Java {}, but core requires Java {}+",
                rt.source, actual_major, req_major
            ));
        }
    }
    None
}

/// Resolves the best java.exe for a specific core launch target using metadata only (0 subprocess spawns).
#[allow(dead_code)]
pub fn resolve_java_exe_for_target(
    game_dir: &Path,
    runtime_mode: &str,
    custom_java_path: Option<&str>,
    requires_javafx: bool,
    required_java_major: Option<u16>,
) -> Result<ResolvedRuntime, String> {
    resolve_compatible_java_exe_opts(
        game_dir,
        runtime_mode,
        custom_java_path,
        requires_javafx,
        false,
        required_java_major,
    )
}

/// Resolves the best java.exe for an inspected `CoreLaunchTarget` (including `javafx.web` checks)
/// using metadata only (0 subprocess spawns).
pub fn resolve_compatible_java_exe(
    game_dir: &Path,
    runtime_mode: &str,
    custom_java_path: Option<&str>,
    target: &CoreLaunchTarget,
) -> Result<ResolvedRuntime, String> {
    resolve_compatible_java_exe_opts(
        game_dir,
        runtime_mode,
        custom_java_path,
        target.requires_javafx,
        target.requires_javafx_web,
        target.required_java_major,
    )
}

fn resolve_compatible_java_exe_opts(
    game_dir: &Path,
    runtime_mode: &str,
    custom_java_path: Option<&str>,
    requires_javafx: bool,
    requires_javafx_web: bool,
    required_java_major: Option<u16>,
) -> Result<ResolvedRuntime, String> {
    let runtimes = discover_runtimes(game_dir, custom_java_path);

    if runtime_mode == "custom" {
        let Some(rt) = runtimes.iter().find(|r| r.source == "custom") else {
            return Err(
                "Custom Java runtime is selected, but no custom Java path is configured."
                    .to_string(),
            );
        };
        if let Some(reason) = runtime_incompatibility_reason_for_target(
            rt,
            requires_javafx,
            requires_javafx_web,
            required_java_major,
        ) {
            return Err(format!("Custom Java runtime is incompatible: {}", reason));
        }
        return Ok(ResolvedRuntime {
            runtime: rt.clone(),
            fallback_notice: None,
        });
    }

    let requested_reason = if let Some(rt) = runtimes.iter().find(|r| r.source == runtime_mode) {
        match runtime_incompatibility_reason_for_target(
            rt,
            requires_javafx,
            requires_javafx_web,
            required_java_major,
        ) {
            None => {
                return Ok(ResolvedRuntime {
                    runtime: rt.clone(),
                    fallback_notice: None,
                });
            }
            Some(reason) => reason,
        }
    } else {
        format!("Requested Java runtime '{}' was not found", runtime_mode)
    };

    let is_compat = |r: &&JavaRuntimeInfo| {
        runtime_incompatibility_reason_for_target(
            r,
            requires_javafx,
            requires_javafx_web,
            required_java_major,
        )
        .is_none()
    };

    let fallback = runtimes
        .iter()
        .find(|r| {
            is_compat(r)
                && r.has_javafx
                && r.has_javafx_web
                && parse_java_major_version(&r.version).is_some()
        })
        .or_else(|| {
            runtimes
                .iter()
                .find(|r| is_compat(r) && r.has_javafx && r.has_javafx_web)
        })
        .or_else(|| {
            runtimes.iter().find(|r| {
                is_compat(r) && r.has_javafx && parse_java_major_version(&r.version).is_some()
            })
        })
        .or_else(|| runtimes.iter().find(|r| is_compat(r) && r.has_javafx))
        .or_else(|| {
            runtimes
                .iter()
                .find(|r| is_compat(r) && parse_java_major_version(&r.version).is_some())
        })
        .or_else(|| runtimes.iter().find(is_compat));

    if let Some(rt) = fallback {
        let fx_label = if rt.has_javafx && rt.has_javafx_web {
            ", JavaFX+Web"
        } else if rt.has_javafx {
            ", JavaFX"
        } else {
            ""
        };
        let notice = format!(
            "Selected runtime '{}' cannot run this core ({}); switched to '{}' (Java {}{}).",
            runtime_mode, requested_reason, rt.source, rt.version, fx_label
        );
        return Ok(ResolvedRuntime {
            runtime: rt.clone(),
            fallback_notice: Some(notice),
        });
    }

    let mut req_parts = Vec::new();
    if let Some(major) = required_java_major {
        req_parts.push(format!("Java {}+", major));
    }
    if requires_javafx_web {
        req_parts.push("JavaFX (including javafx.web)".to_string());
    } else if requires_javafx {
        req_parts.push("JavaFX".to_string());
    }
    let req_desc = if req_parts.is_empty() {
        "a valid Java runtime".to_string()
    } else {
        req_parts.join(" with ")
    };
    Err(format!(
        "No compatible Java runtime found (requires {}). {}. Place a compatible JRE in ./runtime or <game>/jre, or select a custom java.exe.",
        req_desc, requested_reason
    ))
}

/// Resolves the best java.exe for the instance's chosen runtime mode with graceful fallback.
pub fn resolve_java_exe(
    game_dir: &Path,
    runtime_mode: &str,
    custom_java_path: Option<&str>,
) -> Result<JavaRuntimeInfo, String> {
    let runtimes = discover_runtimes(game_dir, custom_java_path);

    // Try exact requested source first
    if let Some(rt) = runtimes.iter().find(|r| r.source == runtime_mode && r.exists) {
        return Ok(rt.clone());
    }

    // Fallback order: bundled -> game_jre -> custom -> system (preferring JavaFX-capable ones first)
    if let Some(rt) = runtimes.iter().find(|r| r.exists && r.has_javafx) {
        return Ok(rt.clone());
    }
    if let Some(rt) = runtimes.iter().find(|r| r.exists) {
        return Ok(rt.clone());
    }

    Err(
        "No Java runtime found. Place a Java 17+ or Java 21 JRE in ./runtime or <game>/jre, or select a custom java.exe."
            .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn probe_zgc_support_returns_false_for_nonexistent_and_bogus_paths() {
        let missing = std::env::temp_dir().join(format!("raja-missing-{}\\bin\\java.exe", Uuid::new_v4()));
        assert!(!probe_zgc_support(&missing));

        let bogus_dir = std::env::temp_dir().join(format!("raja-bogus-java-{}", Uuid::new_v4()));
        fs::create_dir_all(&bogus_dir).unwrap();
        let bogus_exe = bogus_dir.join("java.exe");
        fs::write(&bogus_exe, b"not a valid executable").unwrap();
        assert!(!probe_zgc_support(&bogus_exe));
        // Second call exercises cache path as well.
        assert!(!probe_zgc_support(&bogus_exe));
        let _ = fs::remove_dir_all(&bogus_dir);
    }

    #[test]
    fn inspect_and_discover_are_metadata_only_and_reject_non_java_custom_files() {
        let tmp = std::env::temp_dir().join(format!("raja-rt-meta-{}", Uuid::new_v4()));
        let jre_home = tmp.join("jre");
        let jre_bin = jre_home.join("bin");
        fs::create_dir_all(&jre_bin).unwrap();
        let jre_java = jre_bin.join("java.exe");
        // Dummy non-executable bytes prove metadata-only inspection never spawns the file.
        fs::write(&jre_java, b"not-a-pe-executable").unwrap();
        fs::write(
            jre_home.join("release"),
            "JAVA_VERSION=\"21.0.3\"\nIMPLEMENTOR=\"Eclipse Adoptium\"\nMODULES=\"java.base javafx.controls\"\n",
        )
        .unwrap();

        let notes_txt = tmp.join("notes.txt");
        fs::write(&notes_txt, b"just some notes").unwrap();

        let home_info = inspect_java_home("game_jre", &jre_home);
        assert!(home_info.exists);
        assert_eq!(home_info.version, "21.0.3");
        assert_eq!(home_info.implementor, "Eclipse Adoptium");
        assert!(home_info.has_javafx);

        let custom_txt_info = inspect_custom_java(&notes_txt.to_string_lossy());
        assert!(!custom_txt_info.exists);
        assert!(!is_likely_java_executable(&notes_txt));
        assert!(is_likely_java_executable(&jre_java));

        let cache = Mutex::new(HashMap::new());
        let mut runner_calls = 0usize;
        let probed_txt = probe_zgc_support_cached_with(&cache, &notes_txt, |_| {
            runner_calls += 1;
            true
        });
        assert!(!probed_txt);
        assert_eq!(runner_calls, 0);

        let discovered = discover_runtimes(&tmp, Some(&notes_txt.to_string_lossy()));
        assert!(discovered.iter().any(|r| r.source == "game_jre" && r.exists));
        assert!(discovered.iter().any(|r| r.source == "custom" && !r.exists));

        let resolved = resolve_java_exe(&tmp, "game_jre", Some(&notes_txt.to_string_lossy())).unwrap();
        assert_eq!(resolved.source, "game_jre");
        assert_eq!(PathBuf::from(&resolved.java_exe), jre_java);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn zgc_probe_cache_invalidates_when_runtime_payload_changes() {
        let tmp = std::env::temp_dir().join(format!("raja-zgc-cache-{}", Uuid::new_v4()));
        let bin_dir = tmp.join("bin");
        let lib_dir = tmp.join("lib");
        let server_dir = bin_dir.join("server");
        fs::create_dir_all(&server_dir).unwrap();
        fs::create_dir_all(&lib_dir).unwrap();

        let java_exe = bin_dir.join("java.exe");
        let release_file = tmp.join("release");
        let modules_file = lib_dir.join("modules");
        let jvm_dll = server_dir.join("jvm.dll");

        fs::write(&java_exe, b"stub-java-exe").unwrap();
        fs::write(&release_file, b"JAVA_VERSION=\"17.0.10\"\n").unwrap();
        fs::write(&modules_file, b"modules-v1").unwrap();
        fs::write(&jvm_dll, b"jvm-dll-v1").unwrap();

        let cache = Mutex::new(HashMap::new());
        let mut calls = 0usize;

        assert!(probe_zgc_support_cached_with(&cache, &java_exe, |_| {
            calls += 1;
            true
        }));
        assert_eq!(calls, 1);

        // Cache hit when runtime payload is unchanged.
        assert!(probe_zgc_support_cached_with(&cache, &java_exe, |_| {
            calls += 1;
            false
        }));
        assert_eq!(calls, 1);

        // Mutate `release` while leaving `java.exe` untouched -> cache must invalidate.
        fs::write(&release_file, b"JAVA_VERSION=\"21.0.2\"\n").unwrap();
        assert!(!probe_zgc_support_cached_with(&cache, &java_exe, |_| {
            calls += 1;
            false
        }));
        assert_eq!(calls, 2);

        // Mutate `lib/modules` (different byte length guarantees metadata change) -> cache must invalidate.
        fs::write(&modules_file, b"modules-v2-updated").unwrap();
        assert!(probe_zgc_support_cached_with(&cache, &java_exe, |_| {
            calls += 1;
            true
        }));
        assert_eq!(calls, 3);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parse_java_major_version_and_javafx_web_detection() {
        assert_eq!(parse_java_major_version("1.8.0_402"), Some(8));
        assert_eq!(parse_java_major_version("17.0.21.1"), Some(17));
        assert_eq!(parse_java_major_version("21.0.1"), Some(21));
        assert_eq!(parse_java_major_version("25.0.5.1"), Some(25));
        assert_eq!(parse_java_major_version("Custom"), None);
        assert_eq!(parse_java_major_version("Unknown"), None);
        assert_eq!(parse_java_major_version(""), None);

        let tmp = std::env::temp_dir().join(format!("raja-rt-web-{}", Uuid::new_v4()));
        // bundled: Java 17 with javafx.controls + javafx.graphics, WITHOUT javafx.web
        let bundled_home = tmp.join("runtime");
        fs::create_dir_all(bundled_home.join("bin")).unwrap();
        fs::write(bundled_home.join("bin").join("java.exe"), b"stub").unwrap();
        fs::write(
            bundled_home.join("release"),
            "JAVA_VERSION=\"17.0.10\"\nMODULES=\"java.base javafx.controls javafx.graphics\"\n",
        )
        .unwrap();

        // game_jre: Java 21 with javafx.controls + javafx.graphics + javafx.web
        let jre_home = tmp.join("jre");
        fs::create_dir_all(jre_home.join("bin")).unwrap();
        fs::write(jre_home.join("bin").join("java.exe"), b"stub").unwrap();
        fs::write(
            jre_home.join("release"),
            "JAVA_VERSION=\"21.0.3\"\nMODULES=\"java.base javafx.controls javafx.graphics javafx.web\"\n",
        )
        .unwrap();

        let bundled_info = inspect_java_home("bundled", &bundled_home);
        assert!(bundled_info.has_javafx);
        assert!(!bundled_info.has_javafx_web);

        let jre_info = inspect_java_home("game_jre", &jre_home);
        assert!(jre_info.has_javafx);
        assert!(jre_info.has_javafx_web);

        let target_web = CoreLaunchTarget {
            has_desktop_launcher: false,
            requires_javafx: true,
            requires_javafx_web: true,
            required_java_major: Some(17),
            builtin_ir_names: vec![],
        };

        // Non-custom bundled missing javafx.web falls back to game_jre
        let resolved =
            resolve_compatible_java_exe(&tmp, "bundled", None, &target_web).unwrap();
        assert_eq!(resolved.runtime.source, "game_jre");
        assert!(resolved
            .fallback_notice
            .as_deref()
            .unwrap()
            .contains("javafx.web"));

        // Direct API checks for runtime_incompatibility_reason & resolve_java_exe_for_target
        assert!(runtime_incompatibility_reason(&bundled_info, true, Some(21)).is_some());
        assert!(runtime_incompatibility_reason(&jre_info, true, Some(21)).is_none());
        let resolved_direct =
            resolve_java_exe_for_target(&tmp, "bundled", None, true, Some(21)).unwrap();
        assert_eq!(resolved_direct.runtime.source, "game_jre");

        // Explicit custom missing javafx.web fails closed
        let custom_exe = bundled_home.join("bin").join("java.exe");
        let custom_err = resolve_compatible_java_exe(
            &tmp,
            "custom",
            Some(&custom_exe.to_string_lossy()),
            &target_web,
        )
        .unwrap_err();
        assert!(custom_err.contains("javafx.web"), "err={}", custom_err);

        let _ = fs::remove_dir_all(&tmp);
    }
}
