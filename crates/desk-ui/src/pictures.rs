//! Pictures sent in chats: the room each takes, which is known before it is
//! here, and the picture once it is.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Cursor;
use std::sync::Arc;

use app_core::feed::FeedAct;
use app_core::kit::ChatId;
use app_core::{Act, ByteKey};
use app_desk::DeskScreen;
use gui::el::{Align, El, Offer, layers, mark, maybe, picture};
use gui::paint::{Data, Pixels};
use image::{DynamicImage, ImageDecoder, ImageReader};
use ui_format::{AttachmentView, THUMBNAIL_SIZE_LIMIT};
use ui_state::BlobStatus;
use wire::BlobRef;

use crate::does::Do;
use crate::icons;
use crate::theme::*;
use crate::words::chip_words;

/// The longest side a picture is kept at: the largest one is drawn, where
/// two pixels make a point.
pub const LONGEST: u32 = 840;
/// How many bytes of pictures are kept for chats that are not open.
const KEPT: usize = 96 << 20;

/// A picture as far as this device could read it.
#[derive(Clone, Debug, PartialEq)]
pub enum Read {
    Picture(Arc<Pixels>),
    /// Of a kind it does not know, a video among them.
    Not,
}

/// Every picture that was read, by its hash. A chat that is left and come
/// back to, or a message that moves from being written to being sent, finds
/// its pictures here rather than showing their places again.
#[derive(Default)]
pub struct Pictures {
    read: HashMap<ByteKey, Read>,
    /// In the order they were read.
    order: VecDeque<ByteKey>,
    held: usize,
    reading: HashSet<ByteKey>,
}

impl Pictures {
    /// What is here and has still to be read, each said once, with its bytes
    /// as the core has them by their hash.
    pub fn unread(
        &mut self,
        desk: &DeskScreen,
        bytes: impl Fn(&[u8]) -> Option<Arc<[u8]>>,
    ) -> Vec<(ByteKey, Arc<[u8]>)> {
        let of = |key: ByteKey| Some((key.clone(), bytes(&key.0)?));
        let new = shown(desk).filter(|key| !self.read.contains_key(key));
        let new: Vec<_> = new.filter(|key| !self.reading.contains(key)).collect();
        let new: Vec<_> = new.into_iter().filter_map(of).collect();
        self.reading.extend(new.iter().map(|(key, _)| key.clone()));
        new
    }

    pub fn put(&mut self, key: ByteKey, read: Read, desk: &DeskScreen) {
        self.reading.remove(&key);
        self.held += size(&read);
        self.read.insert(key.clone(), read);
        self.order.push_back(key);
        let shown: HashSet<_> = shown(desk).collect();
        while self.held > KEPT
            && let Some(at) = self.order.iter().position(|key| !shown.contains(key))
            && let Some(old) = self.order.remove(at)
        {
            self.held -= self.read.remove(&old).as_ref().map_or(0, size);
        }
    }

    pub fn get(&self, hash: &[u8]) -> Option<&Read> {
        self.read.get(&ByteKey(hash.to_vec()))
    }

    /// Those of these files that were read, for a row to be drawn from.
    pub fn among<'a>(&self, files: impl IntoIterator<Item = &'a BlobRef>) -> Here {
        let read = files.into_iter().filter_map(|file| {
            let read = self.get(&file.hash)?;
            Some((ByteKey(file.hash.clone()), read.clone()))
        });
        Here(read.collect())
    }
}

/// The pictures chats have here, and those in messages being written.
fn shown(desk: &DeskScreen) -> impl Iterator<Item = ByteKey> {
    let sent = desk.chats.values().flat_map(|chat| &chat.bytes);
    let sent = sent.filter(|it| it.status == BlobStatus::Ready);
    let written = desk.chats.values().flat_map(|chat| &chat.composer.chips);
    let new = desk.pages.new_agent.iter().flat_map(|page| &page.chips);
    let written = written.chain(new).filter_map(|chip| pictured(&chip.view));
    // One still being read off the disk has no hash yet.
    let written = written.filter(|file| !file.hash.is_empty());
    let written = written.filter(|file| file.size <= THUMBNAIL_SIZE_LIMIT);
    let written = written.map(|file| ByteKey(file.hash.clone()));
    sent.map(|it| it.key.clone()).chain(written)
}

/// The picture an attachment is, or shows.
pub fn pictured(view: &AttachmentView) -> Option<&BlobRef> {
    match view {
        AttachmentView::Image(file) | AttachmentView::Video(file) => Some(file),
        _ => None,
    }
}

fn size(read: &Read) -> usize {
    match read {
        Read::Picture(pixels) => pixels.width as usize * pixels.height as usize * 4,
        Read::Not => 0,
    }
}

/// The pictures one row shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Here(Vec<(ByteKey, Read)>);

impl Here {
    pub fn get(&self, file: &BlobRef) -> Option<&Read> {
        let found = self.0.iter().find(|(key, _)| key.0 == file.hash);
        found.map(|(_, read)| read)
    }

    /// Only those of these files.
    pub fn only(&self, files: Vec<&BlobRef>) -> Self {
        let found = files.into_iter().filter_map(|file| {
            let found = self.0.iter().find(|(key, _)| key.0 == file.hash);
            found.cloned()
        });
        Self(found.collect())
    }

    pub fn pixels(&self, file: &BlobRef) -> Option<&Arc<Pixels>> {
        match self.get(file)? {
            Read::Picture(pixels) => Some(pixels),
            Read::Not => None,
        }
    }
}

/// Reads a picture, with no side longer than it is drawn at. It takes a
/// while.
pub fn read(bytes: &[u8], longest: u32) -> Read {
    let read = || {
        let reader = ImageReader::new(Cursor::new(bytes));
        let mut decoder = reader.with_guessed_format().ok()?.into_decoder().ok()?;
        let turned = decoder.orientation().ok()?;
        let mut image = DynamicImage::from_decoder(decoder).ok()?;
        image.apply_orientation(turned);
        if image.width().max(image.height()) > longest {
            image = image.thumbnail(longest, longest);
        }
        let mut image = image.into_rgba8();
        for pixel in image.pixels_mut() {
            let [r, g, b, a] = pixel.0;
            let faded = |it: u8| ((u16::from(it) * u16::from(a) + 127) / 255) as u8;
            pixel.0 = [faded(r), faded(g), faded(b), a];
        }
        let (width, height) = image.dimensions();
        Some(Pixels::new(width, height, Data::Colour(image.into_raw())))
    };
    read().map_or(Read::Not, Read::Picture)
}

/// The picture or video an attachment is, where it is drawn as itself. One
/// too large to read for a glance at it stands as a file.
pub fn drawn(view: &AttachmentView) -> Option<&BlobRef> {
    match view {
        AttachmentView::Image(file) if file.width == 0 || file.height == 0 => None,
        AttachmentView::Image(file) | AttachmentView::Video(file) => {
            Some(file).filter(|file| file.size <= THUMBNAIL_SIZE_LIMIT)
        }
        _ => None,
    }
}

/// What a picture is drawn for: its chat, and what of it is here.
#[derive(Clone, Debug, PartialEq)]
pub struct Of {
    pub chat: ChatId,
    pub here: Here,
}

/// All of a picture in a box no larger than this. One smaller stands at its
/// own size, two of its pixels to a point as a screenshot has them.
pub fn whole(of: &Of, file: &BlobRef, width: f32, height: f32) -> El<Do> {
    let (wide, tall) = (file.width as f32 / 2.0, file.height as f32 / 2.0);
    if wide == 0.0 || tall == 0.0 {
        return framed(of, file, width, height, CONTROL);
    }
    let scale = (width / wide).min(height / tall).min(1.0);
    // A sliver keeps enough of a side to be pressed.
    let side = |length: f32, most: f32| (length * scale).round().max(40.0).min(most);
    framed(of, file, side(wide, width), side(tall, height), CONTROL)
}

/// A picture that fills this room, its middle in the middle.
pub fn framed(of: &Of, file: &BlobRef, width: f32, height: f32, round: f32) -> El<Do> {
    let pixels = of.here.pixels(file);
    let video = file.mime.starts_with("video/");
    let middle = |what: El<Do>| what.side(Align::Middle).level(Align::Middle);
    let image = maybe(pixels, |pixels| {
        let (wide, tall) = (pixels.width as f32, pixels.height as f32);
        let scale = (width / wide).max(height / tall);
        middle(picture(pixels.clone()).size(wide * scale, tall * scale))
    });
    let sign = match (video, pixels) {
        (true, _) => Some(icons::PLAY),
        (false, None) => Some(icons::IMAGE),
        (false, Some(_)) => None,
    };
    let sign = maybe(sign, |icon| middle(mark(icon, 18.0, TERTIARY)));
    let act = |act| Do::from(Act::Feed(of.chat.clone(), act));
    let (name, detail) = chip_words(&AttachmentView::Image(file.clone()));
    let frame = layers([image, sign])
        .size(width, height)
        .stiff()
        .fill(CHIP)
        .border(1.0, LINE)
        .round(round)
        .clip()
        .name(name.clone())
        .help(crate::words::facts([name, detail]))
        .press(Offer::Ready(act(FeedAct::Open(file.clone()))));
    match of.here.get(file) {
        None if !video => frame.appears(act(FeedAct::Fetch(ByteKey(file.hash.clone())))),
        _ => frame,
    }
}

#[cfg(test)]
mod tests {
    use image::{ImageFormat, Rgba, RgbaImage};

    use super::*;

    #[test]
    fn a_large_picture_is_kept_no_larger_than_it_is_drawn_and_clear_ink_is_none() {
        let image = RgbaImage::from_pixel(2000, 1000, Rgba([200, 100, 50, 0]));
        let mut file = Cursor::new(Vec::new());
        image
            .write_to(&mut file, ImageFormat::Png)
            .expect("written");
        let Read::Picture(pixels) = read(file.get_ref(), LONGEST) else {
            panic!("it is a picture");
        };
        assert_eq!((pixels.width, pixels.height), (840, 420));
        let Data::Colour(colours) = &pixels.data else {
            panic!("in colour");
        };
        assert!(colours.iter().all(|it| *it == 0));
        assert_eq!(read(b"no picture", LONGEST), Read::Not);
    }
}
