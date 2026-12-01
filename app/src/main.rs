// No console window for the app itself. Hook mode still reads stdin and writes stdout: Claude Code gives it pipes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod client;
mod gui;
mod platform;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        // `perchwin.exe hook claude PermissionRequest`: what the Claude Code hooks run.
        Some("hook") => std::process::exit(client::run(&args[2..])),
        Some("install-hooks") => std::process::exit(match gui::install_hooks() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("PerchWin: {e}");
                1
            }
        }),
        Some("uninstall-hooks") => std::process::exit(match gui::uninstall_hooks() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("PerchWin: {e}");
                1
            }
        }),
        _ => gui::run(),
    }
}
