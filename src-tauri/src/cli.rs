use crate::launcher::run_cli_direct_launch;
use crate::runtime::exe_dir;
use crate::storage::{build_instance_from_dir, is_embedded_game_dir, load_launcher_data};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliLaunchPlan {
    pub mode: String,
    pub bms_file: Option<String>,
    pub extra_flags: Vec<String>,
}

fn is_bms_chart_arg(arg: &str) -> bool {
    let lower = arg.trim().to_ascii_lowercase();
    lower.ends_with(".bms")
        || lower.ends_with(".bme")
        || lower.ends_with(".bml")
        || lower.ends_with(".pms")
        || lower.ends_with(".bmson")
}

/// Parses direct-launch CLI arguments so `RajaLauncher.exe` can act as a zero-GUI drop-in replacement
/// for `beatoraja.exe -s` / `-a chart.bms` / `-p chart.bms` / `-r1 chart.bms` / `<chart.bms>`.
/// Returns `None` when no recognized launch flag or chart path is supplied (opens GUI normally).
pub fn parse_cli_launch_args<I: IntoIterator<Item = String>>(args: I) -> Option<CliLaunchPlan> {
    let mut iter = args.into_iter();
    let _exe = iter.next();

    let mut mode: Option<String> = None;
    let mut bms_file: Option<String> = None;
    let mut extra_flags: Vec<String> = Vec::new();
    let mut matched = false;

    for raw in iter {
        let arg = raw.trim();
        if arg.is_empty() {
            continue;
        }
        match arg {
            "-s" | "--play" => {
                mode = Some("play".to_string());
                matched = true;
            }
            "-a" => {
                mode = Some("autoplay".to_string());
                matched = true;
            }
            "-p" => {
                mode = Some("practice".to_string());
                matched = true;
            }
            "-r" | "-r1" => {
                mode = Some("replay1".to_string());
                matched = true;
            }
            "-r2" => {
                mode = Some("replay2".to_string());
                matched = true;
            }
            "-r3" => {
                mode = Some("replay3".to_string());
                matched = true;
            }
            "-r4" => {
                mode = Some("replay4".to_string());
                matched = true;
            }
            "--config" => {
                mode = Some("config".to_string());
                matched = true;
            }
            "--song-updated" => {
                extra_flags.push(arg.to_string());
            }
            _ => {
                if is_bms_chart_arg(arg) {
                    bms_file = Some(raw);
                    mode.get_or_insert_with(|| "bms".to_string());
                    matched = true;
                }
            }
        }
    }

    if !matched {
        return None;
    }

    Some(CliLaunchPlan {
        mode: mode.unwrap_or_else(|| "play".to_string()),
        bms_file,
        extra_flags,
    })
}

/// Executes a headless direct launch when invoked with recognized game CLI flags (`-s`, `--play`, `-a`, etc.).
/// Returns `Some(exit_code)` if CLI mode handled the invocation, or `None` to continue booting Tauri GUI.
pub fn try_run_cli_launch() -> Option<i32> {
    let plan = parse_cli_launch_args(std::env::args())?;
    let data = load_launcher_data();

    let instance = data
        .active_instance_id
        .as_ref()
        .and_then(|id| data.instances.iter().find(|i| &i.id == id))
        .or_else(|| data.instances.first())
        .cloned()
        .or_else(|| {
            let exe_d = exe_dir();
            if is_embedded_game_dir(&exe_d) {
                Some(build_instance_from_dir(&exe_d, None))
            } else {
                None
            }
        });

    let Some(inst) = instance else {
        eprintln!("[RajaLauncher] No game instance configured or discovered beside executable.");
        return Some(1);
    };

    match run_cli_direct_launch(
        &inst,
        &plan.mode,
        plan.bms_file.as_deref(),
        &plan.extra_flags,
    ) {
        Ok(code) => Some(code),
        Err(e) => {
            eprintln!("[RajaLauncher] Direct CLI launch failed: {}", e);
            Some(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_cli_ignores_empty_and_unknown_args() {
        assert_eq!(parse_cli_launch_args(to_args(&["RajaLauncher.exe"])), None);
        assert_eq!(
            parse_cli_launch_args(to_args(&["RajaLauncher.exe", "--psn_0_12345", "--foo"])),
            None
        );
    }

    #[test]
    fn parse_cli_ignores_self_update_cleanup_flag() {
        assert_eq!(
            parse_cli_launch_args(to_args(&[
                "RajaLauncher.exe",
                "--self-update-cleanup=RajaLauncher.exe.selfupdate-12345678-1234-1234-1234-123456789abc.bak",
            ])),
            None
        );
    }

    #[test]
    fn parse_cli_handles_play_autoplay_practice_replay_config_and_chart() {
        assert_eq!(
            parse_cli_launch_args(to_args(&["beatoraja.exe", "-s"])),
            Some(CliLaunchPlan {
                mode: "play".to_string(),
                bms_file: None,
                extra_flags: vec![],
            })
        );
        assert_eq!(
            parse_cli_launch_args(to_args(&["RajaLauncher.exe", "--play"])),
            Some(CliLaunchPlan {
                mode: "play".to_string(),
                bms_file: None,
                extra_flags: vec![],
            })
        );
        assert_eq!(
            parse_cli_launch_args(to_args(&["beatoraja.exe", "-a", "D:\\BMS\\song.bms"])),
            Some(CliLaunchPlan {
                mode: "autoplay".to_string(),
                bms_file: Some("D:\\BMS\\song.bms".to_string()),
                extra_flags: vec![],
            })
        );
        assert_eq!(
            parse_cli_launch_args(to_args(&["beatoraja.exe", "-p", "chart.bme"])),
            Some(CliLaunchPlan {
                mode: "practice".to_string(),
                bms_file: Some("chart.bme".to_string()),
                extra_flags: vec![],
            })
        );
        assert_eq!(
            parse_cli_launch_args(to_args(&["beatoraja.exe", "-r1", "chart.bml"])),
            Some(CliLaunchPlan {
                mode: "replay1".to_string(),
                bms_file: Some("chart.bml".to_string()),
                extra_flags: vec![],
            })
        );
        assert_eq!(
            parse_cli_launch_args(to_args(&["beatoraja.exe", "-r2"])),
            Some(CliLaunchPlan {
                mode: "replay2".to_string(),
                bms_file: None,
                extra_flags: vec![],
            })
        );
        assert_eq!(
            parse_cli_launch_args(to_args(&["beatoraja.exe", "-r2", "chart.pms"])),
            Some(CliLaunchPlan {
                mode: "replay2".to_string(),
                bms_file: Some("chart.pms".to_string()),
                extra_flags: vec![],
            })
        );
        assert_eq!(
            parse_cli_launch_args(to_args(&["beatoraja.exe", "-r3"])),
            Some(CliLaunchPlan {
                mode: "replay3".to_string(),
                bms_file: None,
                extra_flags: vec![],
            })
        );
        assert_eq!(
            parse_cli_launch_args(to_args(&["beatoraja.exe", "-r4", "chart.bms"])),
            Some(CliLaunchPlan {
                mode: "replay4".to_string(),
                bms_file: Some("chart.bms".to_string()),
                extra_flags: vec![],
            })
        );
        assert_eq!(
            parse_cli_launch_args(to_args(&["beatoraja.exe", "chart.bmson"])),
            Some(CliLaunchPlan {
                mode: "bms".to_string(),
                bms_file: Some("chart.bmson".to_string()),
                extra_flags: vec![],
            })
        );
        assert_eq!(
            parse_cli_launch_args(to_args(&["beatoraja.exe", "--config"])),
            Some(CliLaunchPlan {
                mode: "config".to_string(),
                bms_file: None,
                extra_flags: vec![],
            })
        );
    }
}
