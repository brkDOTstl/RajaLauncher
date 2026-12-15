use crate::models::JavaRuntimeInfo;
use std::fs;
use std::path::{Path, PathBuf};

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
            }
        }
    }

    // Java 8 check: jfxrt.jar in lib/ext or lib
    if !has_javafx && exists {
        let jfx8_a = home.join("lib").join("ext").join("jfxrt.jar");
        let jfx8_b = home.join("jre").join("lib").join("ext").join("jfxrt.jar");
        if jfx8_a.is_file() || jfx8_b.is_file() {
            has_javafx = true;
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
        exists,
    }
}

/// Inspects a custom path which might point either to `java.exe` or to a JRE home directory.
pub fn inspect_custom_java(custom_path: &str) -> JavaRuntimeInfo {
    let p = PathBuf::from(custom_path);
    if p.is_file() {
        // Expecting .../bin/java.exe -> go up 2 levels
        if let Some(home) = p.parent().and_then(|b| b.parent()) {
            let mut info = inspect_java_home("custom", home);
            info.java_exe = p.to_string_lossy().to_string();
            info.exists = true;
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
            exists: true,
        };
    }
    inspect_java_home("custom", &p)
}

/// Discovers all candidate Java runtimes relevant to a game directory.
pub fn discover_runtimes(
    game_dir: &Path,
    custom_java_path: Option<&str>,
) -> Vec<JavaRuntimeInfo> {
    let mut list = Vec::new();

    // 1. Bundled ./runtime next to launcher exe (or <game>/runtime if distinct)
    let exe_runtime = exe_dir().join("runtime");
    let bundled = if exe_runtime.join("bin").join("java.exe").is_file() {
        exe_runtime.clone()
    } else if game_dir.join("runtime").join("bin").join("java.exe").is_file() {
        game_dir.join("runtime")
    } else {
        exe_runtime.clone()
    };
    list.push(inspect_java_home("bundled", &bundled));

    // 2. Game directory ./jre (fallback to ./runtime if ./jre absent and ./runtime wasn't picked as bundled)
    let game_jre = if game_dir.join("jre").join("bin").join("java.exe").is_file() {
        game_dir.join("jre")
    } else if bundled != game_dir.join("runtime") && game_dir.join("runtime").join("bin").join("java.exe").is_file() {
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
