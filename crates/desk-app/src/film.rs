//! Stills of videos.

use std::sync::atomic::{AtomicU64, Ordering};

use desk_ui::Still;

use crate::system::video;

/// A still of this video. The systems read one from a file only, so it is
/// one for that long.
pub fn still(bytes: &[u8], ending: &str, longest: u32) -> Option<Still> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let (process, number) = (std::process::id(), NUMBER.fetch_add(1, Ordering::Relaxed));
    let name = format!("amux-video-{process}-{number}.{ending}");
    let file = std::env::temp_dir().join(name);
    let read = std::fs::write(&file, bytes)
        .ok()
        .and_then(|()| video::still(&file, longest));
    let _ = std::fs::remove_file(&file);
    let (pixels, seconds) = read?;
    Some(Still { pixels, seconds })
}
