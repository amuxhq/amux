use std::sync::Arc;

use node::own_server::Places;
use settings::InstallationConfig;
use vmd::mac::{Inside, Parts};

/// For whoever works on sandboxes on a Mac (docs/MAC_SANDBOXES.md): a folder
/// with the `disk` and `kernel` machines start from, in place of the published
/// ones, and the file that is amux inside them, in place of a release's.
const SANDBOX_IMAGE_ENV: &str = "AMUX_SANDBOX_IMAGE";
const SANDBOX_AMUX_ENV: &str = "AMUX_SANDBOX_AMUX";

/// This daemon holds its sandboxes itself, from here on.
pub fn places(config: &InstallationConfig) -> Option<Places> {
    let root = config.root.join("sandboxes");
    let image = std::env::var(SANDBOX_IMAGE_ENV).ok();
    let image = image.or_else(|| vm_core::mac_image().map(str::to_owned));
    let changed = Arc::new(tokio::sync::Notify::new());
    let amux = std::env::current_exe().ok()?;
    let inside = match std::env::var_os(SANDBOX_AMUX_ENV) {
        Some(file) => Inside::File(file.into()),
        None => Inside::Releases {
            channel: config.channel_name().to_owned(),
            manifest_url: config.manifest_url(),
            kept: node::release::manifest(&amux),
        },
    };
    let parts = Parts {
        amux,
        version: node::version().parse().ok()?,
        inside,
        image: image.clone(),
    };
    tokio::spawn(vmd::mac::hold(root.clone(), parts, changed.clone()));
    let has_image = image.is_some();
    let turn_on = {
        let root = root.clone();
        Arc::new(move |amounts| {
            let image = image.as_deref().unwrap_or_default();
            vmd::mac::turn_on(&root, amounts, image).map_err(std::io::Error::other)?;
            changed.notify_one();
            Ok(())
        })
    };
    let socket = vmd::mac::socket(&root).ok()?;
    Places::own(root, socket, has_image, turn_on)
        .inspect_err(|error| tracing::warn!(%error, "sandboxes can’t be on this Mac"))
        .ok()
}
