//! The window on a real Mac, past the edge of every display: what it draws
//! as the window server has it, and events handed to it. Nothing here reaches
//! the pointer, the keyboard or the clipboard of whoever is at the Mac.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod sample;
#[cfg(target_os = "macos")]
mod writing;

fn main() {
    #[cfg(target_os = "macos")]
    mac::main();
}
