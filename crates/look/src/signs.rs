//! The signs the app's own fonts lack, taken from the system as the app does.

use gui::ui::Ui;

#[cfg(target_os = "macos")]
pub fn from_system<A: Clone + PartialEq + 'static>(ui: &mut Ui<A>) {
    ui.fonts().from_system(gui_mac::Installed);
}

/// Drawn with the app's own fonts alone.
#[cfg(not(target_os = "macos"))]
pub fn from_system<A>(_: &mut Ui<A>) {}
