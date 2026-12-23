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

// Windows reads one through whatever is installed to play it.
#[cfg(all(test, target_os = "macos"))]
mod tests {
    use gui::paint::Data;

    use super::*;

    #[test]
    fn a_video_is_shown_upright_by_a_frame_that_has_a_picture() {
        // Three seconds of red, 96 by 64, filmed with the camera on its side.
        let turned = still(include_bytes!("film/turned.mov"), "mov", 840).unwrap();
        assert_eq!((turned.pixels.width, turned.pixels.height), (64, 96));
        assert_eq!(turned.seconds.round(), 3.0);
        // The same after a second and a half of nothing.
        let late = still(include_bytes!("film/late.mp4"), "mp4", 840).unwrap();
        assert_eq!((late.pixels.width, late.pixels.height), (96, 64));
        let Data::Colour(colours) = &late.pixels.data else {
            panic!("in colour");
        };
        assert!(colours[0] > 200 && colours[1] < 60, "{:?}", &colours[..4]);
        assert_eq!(still(b"no video", "mp4", 840), None);
    }
}
