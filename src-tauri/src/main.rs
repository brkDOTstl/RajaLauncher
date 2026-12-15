#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Some(code) = raja_launcher_lib::try_run_cli_launch() {
        std::process::exit(code);
    }
    raja_launcher_lib::run()
}
