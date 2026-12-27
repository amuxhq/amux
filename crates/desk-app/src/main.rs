#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    // Asked of a release as it is packed: macOS ends an app signed for more
    // than its profile allows before this.
    #[cfg(target_os = "macos")]
    if std::env::args().nth(1).as_deref() == Some("--version") {
        return println!("{}", desk_app::version());
    }
    #[cfg(any(target_os = "macos", windows))]
    desk_app::main();
}
