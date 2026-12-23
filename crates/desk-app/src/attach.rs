//! Reaching amux on this device, and installing it where there is none.

use std::path::Path;

use client::{Installation, Surface};

/// An installation that was named is a checkout's or a test's, run by its
/// own build: it is reached or it is down, and the usual amux is never
/// installed for it.
pub async fn attach(config: Option<&Path>) -> Result<Installation, String> {
    if config.is_none() {
        let how = installer::Options::default();
        let installed = installer::ensure(&how, |_| {}).await;
        installed.map_err(|error| error.to_string())?;
    }
    let door = installer::front_door(config).map_err(|error| error.to_string())?;
    let connected = Installation::connect(&door, SURFACE).await;
    connected.map_err(|error| format!("amux is not answering on {}: {error}", door.display()))
}

const SURFACE: Surface = if cfg!(windows) {
    Surface::Windows
} else {
    Surface::Mac
};
