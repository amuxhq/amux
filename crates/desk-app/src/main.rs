#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(any(target_os = "macos", windows))]
    desk_app::main();
}
