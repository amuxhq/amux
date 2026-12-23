//! What a video is shown by: one of its frames, and its length.

use std::path::Path;
use std::sync::Arc;

use gui::paint::Pixels;
use objc2::rc::autoreleasepool;
use objc2_av_foundation::{AVAsset, AVAssetImageGenerator};
use objc2_core_foundation::CGSize;
use objc2_core_media::CMTime;
use objc2_foundation::{NSString, NSURL};

use crate::photograph::pixels_of;

/// A frame near the start of a video, no side longer than this, and how many
/// seconds the video lasts. None where the system cannot read it. It takes a
/// while.
pub fn still(file: &Path, longest: u32) -> Option<(Arc<Pixels>, f64)> {
    autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
        // SAFETY: a file of this process's, read on the thread that waits for
        // it.
        unsafe {
            let video = AVAsset::assetWithURL(&url);
            let seconds = video.duration().seconds();
            // It is no number for what is no video.
            if !seconds.is_finite() {
                return None;
            }
            let frames = AVAssetImageGenerator::assetImageGeneratorWithAsset(&video);
            frames.setAppliesPreferredTrackTransform(true);
            let longest = f64::from(longest);
            frames.setMaximumSize(CGSize::new(longest, longest));
            // Past a first frame that is often black, and then from the
            // middle: a recording can start with a stretch that has no
            // picture at all.
            [f64::min(1.0, seconds / 10.0), seconds / 2.0]
                .into_iter()
                .find_map(|at| {
                    let at = CMTime::with_seconds(at, 600);
                    #[expect(
                        deprecated,
                        reason = "the thread has nothing else to do than wait for it"
                    )]
                    let frame = frames.copyCGImageAtTime_actualTime_error(at, std::ptr::null_mut());
                    let frame = frame.ok()?;
                    let pixels = pixels_of(&frame)?;
                    Some((pixels, seconds))
                })
        }
    })
}
