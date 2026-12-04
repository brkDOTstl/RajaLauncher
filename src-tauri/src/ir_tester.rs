use crate::models::IrLoginTestResult;
use std::path::Path;
use std::process::Command;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Executes a real `IRConnection.login()` test using the selected JRE and plugin JAR.
pub fn test_ir_login(
    java_exe: &str,
    game_dir: &Path,
    core_jar_rel: &str,
    ir_jar_rel: Option<&str>,
    ir_name: &str,
    ir_class: Option<&str>,
    userid: &str,
    password: &str,
    player_name: &str,
) -> Result<IrLoginTestResult, String> {
    let helpers_jar = crate::java_helpers::ensure_helpers_jar()?;

    let mut cp_parts = Vec::new();
    let core_full = game_dir.join(core_jar_rel);
    cp_parts.push(core_full.to_string_lossy().to_string());
    cp_parts.push(helpers_jar.to_string_lossy().to_string());
    if let Some(ir_rel) = ir_jar_rel {
        if !ir_rel.is_empty() {
            let p = Path::new(ir_rel);
            let ir_full = if p.is_absolute() {
                p.to_path_buf()
            } else {
                game_dir.join(p)
            };
            cp_parts.push(ir_full.to_string_lossy().to_string());
        }
    }
    let classpath = cp_parts.join(";");

    let mut cmd = Command::new(java_exe);
    cmd.current_dir(game_dir)
        .arg("-cp")
        .arg(&classpath)
        .arg("IrLoginProbe")
        .env("RAJA_IR_NAME", ir_name)
        .env("RAJA_IR_CLASS", ir_class.unwrap_or(""))
        .env("RAJA_IR_USER", userid)
        .env("RAJA_IR_PASS", password)
        .env("RAJA_IR_PLAYER", player_name);

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .map_err(|e| format!("Failed to invoke Java for IR login test: {}", e))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    for line in stdout.lines().rev() {
        if let Some(payload) = line.strip_prefix("RAJA_RESULT|") {
            let parts: Vec<&str> = payload.splitn(3, '|').collect();
            let success = parts.first().copied() == Some("true");
            let pname = parts
                .get(1)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let msg = parts
                .get(2)
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            return Ok(IrLoginTestResult {
                success,
                message: if msg.is_empty() {
                    if success {
                        "Login succeeded".to_string()
                    } else {
                        "Login failed".to_string()
                    }
                } else {
                    msg
                },
                player_name: pname,
                ir_name: ir_name.to_string(),
            });
        }
    }

    let fallback_err = stderr
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(5)
        .collect::<Vec<_>>()
        .join(" | ");

    Ok(IrLoginTestResult {
        success: false,
        message: if fallback_err.is_empty() {
            format!("Probe exited with status {}", output.status)
        } else {
            fallback_err
        },
        player_name: None,
        ir_name: ir_name.to_string(),
    })
}
