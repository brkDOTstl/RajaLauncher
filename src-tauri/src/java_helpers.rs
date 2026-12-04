use std::fs;
use std::path::PathBuf;

const HELPERS_JAR_BYTES: &[u8] = include_bytes!("../resources/raja-helpers.jar");

/// Ensures the embedded precompiled `raja-helpers.jar` (Java 11 bytecode — works on any JRE without `jdk.compiler`)
/// is extracted to `%TEMP%\raja_launcher_probe\raja-helpers.jar` and returns its path.
pub fn ensure_helpers_jar() -> Result<PathBuf, String> {
    let temp_dir = std::env::temp_dir().join("raja_launcher_probe");
    fs::create_dir_all(&temp_dir).map_err(|e| format!("Failed to create temp dir: {}", e))?;
    let jar_path = temp_dir.join("raja-helpers-v6.jar");
    let needs_write = match fs::metadata(&jar_path) {
        Ok(m) => m.len() != HELPERS_JAR_BYTES.len() as u64,
        Err(_) => true,
    };
    if needs_write {
        fs::write(&jar_path, HELPERS_JAR_BYTES)
            .map_err(|e| format!("Failed to extract raja-helpers.jar: {}", e))?;
    }
    Ok(jar_path)
}
