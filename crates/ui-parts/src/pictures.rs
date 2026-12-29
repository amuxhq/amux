//! Pictures sent in chats: the room each takes, which is known before it is
//! here, and the picture once it is.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Cursor;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use app_core::feed::FeedAct;
use app_core::kit::ChatId;
use app_core::{Act, ByteKey, Screen};
use gui::brush::{Drawing, Step};
use gui::color::Shade;
use gui::el::{
    Align, El, Offer, by_hand_wide, column, layers, mark, maybe, nothing, picture, row, words,
};
use gui::geom::rect;
use gui::paint::{Data, Pixels};
use gui::text::span;
use image::{DynamicImage, ImageDecoder, ImageReader};
use ui_format::{AttachmentView, THUMBNAIL_SIZE_LIMIT};
use ui_state::BlobStatus;
use wire::BlobRef;

use crate::does::Does;
use crate::icons;
use crate::look::{Look, MEDIUM};
use crate::said::{chip_words, facts};

/// The app's icon, as a PNG file.
pub const ICON_FILE: &[u8] = include_bytes!("../icon/128@2x.png");

pub fn app_icon() -> Arc<Pixels> {
    static ICON: LazyLock<Arc<Pixels>> =
        LazyLock::new(|| read(ICON_FILE, 256).expect("the app's own icon is a picture"));
    ICON.clone()
}

/// The longest side a picture is kept at: the largest one is drawn, where
/// two pixels make a point.
pub const LONGEST: u32 = 840;
/// How many bytes of pictures are kept beside those being drawn.
const KEPT: usize = 96 << 20;

/// A picture as far as this device could read it.
#[derive(Clone, Debug, PartialEq)]
pub enum Read {
    Picture(Arc<Pixels>),
    Video(Still),
    /// Of a kind it does not know.
    Not,
}

/// What a video is shown by.
#[derive(Clone, Debug, PartialEq)]
pub struct Still {
    /// One of its frames.
    pub pixels: Arc<Pixels>,
    /// How long it lasts.
    pub seconds: f64,
}

/// Reads a video's still, with no side longer than this. Its file's name
/// would have this ending, which the system goes by.
pub type Film = fn(&[u8], ending: &str, longest: u32) -> Option<Still>;

/// What is said over a picture, and the shade that shows it on any.
const OVER: Shade = Shade::hex(0xFFFFFF, 0xFFFFFF);
const SHADE: Shade = Shade::hex(0x000000, 0x000000).alpha(140, 140);

/// Every picture that was read, by its hash. A chat that is left and come
/// back to, or a message that moves from being written to being sent, finds
/// its pictures here rather than showing their places again.
///
/// [`Pictures::all`] is for a row to look up its own as it is drawn.
#[derive(Default)]
pub struct Pictures {
    read: All,
    /// In the order they were read.
    order: VecDeque<ByteKey>,
    held: usize,
    /// To be read once they are here.
    wanted: HashSet<ByteKey>,
    reading: HashSet<ByteKey>,
}

/// What was read, as it is whenever it is looked in.
#[derive(Clone, Default)]
pub struct All(Rc<RefCell<HashMap<ByteKey, Read>>>);

impl Pictures {
    /// Has one read once it is here, if it was not.
    pub fn wants(&mut self, key: ByteKey) {
        if !self.read.0.borrow().contains_key(&key) && !self.reading.contains(&key) {
            self.wanted.insert(key);
        }
    }

    /// Those wanted that are here, each said once, with its bytes as the core
    /// has them by their hash.
    pub fn unread(
        &mut self,
        bytes: impl Fn(&[u8]) -> Option<Arc<[u8]>>,
    ) -> Vec<(ByteKey, Arc<[u8]>)> {
        let here = self.wanted.iter();
        let here = here.filter_map(|key| Some((key.clone(), bytes(&key.0)?)));
        let here: Vec<_> = here.collect();
        for (key, _) in &here {
            self.wanted.remove(key);
            self.reading.insert(key.clone());
        }
        here
    }

    /// Those read longest ago make room for it, but for what a row is drawn
    /// with and what `stays`.
    pub fn put(&mut self, key: ByteKey, read: Read, stays: impl Fn(&ByteKey) -> bool) {
        self.reading.remove(&key);
        let kept = &mut *self.read.0.borrow_mut();
        self.held += size(&read);
        let goes = |old: &ByteKey| !stays(old) && kept.get(old).is_none_or(|it| !is_drawn(it));
        let mut over = self.held.saturating_sub(KEPT);
        let mut left = VecDeque::new();
        let mut gone = Vec::new();
        for old in self.order.drain(..) {
            match over > 0 && goes(&old) {
                true => {
                    over = over.saturating_sub(kept.get(&old).map_or(0, size));
                    gone.push(old);
                }
                false => left.push_back(old),
            }
        }
        for old in gone {
            self.held -= kept.remove(&old).as_ref().map_or(0, size);
        }
        left.push_back(key.clone());
        self.order = left;
        kept.insert(key, read);
    }

    pub fn all(&self) -> All {
        self.read.clone()
    }
}

impl All {
    /// Those of these files that were read, for a row to be drawn from.
    pub fn among<'a>(&self, files: impl IntoIterator<Item = &'a BlobRef>) -> Here {
        let read = files.into_iter().filter_map(|file| {
            let key = ByteKey(file.hash.clone());
            let read = self.0.borrow().get(&key)?.clone();
            Some((key, read))
        });
        Here(read.collect())
    }
}

/// The pictures chats have here, and those in messages being written.
pub fn shown<F>(screen: &Screen<F>) -> impl Iterator<Item = ByteKey> {
    let sent = screen.chats.values().flat_map(|chat| &chat.bytes);
    let sent = sent.filter(|it| it.status == BlobStatus::Ready);
    let written = screen.chats.values().flat_map(|chat| &chat.composer.chips);
    let new = screen.pages.new_agent.iter().flat_map(|page| &page.chips);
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
        Read::Picture(pixels) | Read::Video(Still { pixels, .. }) => {
            pixels.width as usize * pixels.height as usize * 4
        }
        Read::Not => 0,
    }
}

/// Something beside the store has it, as a row does while it is laid out.
fn is_drawn(read: &Read) -> bool {
    match read {
        Read::Picture(pixels) | Read::Video(Still { pixels, .. }) => Arc::strong_count(pixels) > 1,
        Read::Not => false,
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

    pub fn pixels(&self, file: &BlobRef) -> Option<&Arc<Pixels>> {
        match self.get(file)? {
            Read::Picture(pixels) | Read::Video(Still { pixels, .. }) => Some(pixels),
            Read::Not => None,
        }
    }

    /// How large it is in its own pixels. A video's file is all that says
    /// it, so of one nothing is known until it is read.
    fn size(&self, file: &BlobRef) -> Option<(f32, f32)> {
        let (wide, tall) = match self.get(file) {
            Some(Read::Video(still)) => (still.pixels.width, still.pixels.height),
            _ => (file.width, file.height),
        };
        (wide > 0 && tall > 0).then_some((wide as f32, tall as f32))
    }

    /// How wide a picture this high is, as the middle of a line of words has
    /// it.
    pub fn wide(&self, file: &BlobRef, high: f32) -> f32 {
        let size = self.size(file);
        size.map_or(high * 1.5, |(wide, tall)| (high * wide / tall).round())
    }
}

/// Reads a picture, or a still of a video.
pub fn read_any(bytes: &[u8], longest: u32, film: Film) -> Read {
    if let Some(pixels) = read(bytes, longest) {
        return Read::Picture(pixels);
    }
    let still = video_ending(bytes).and_then(|ending| film(bytes, ending, longest));
    still.map_or(Read::Not, Read::Video)
}

/// The ending of a file that starts like a video, or nothing.
fn video_ending(bytes: &[u8]) -> Option<&'static str> {
    match (bytes.get(..4)?, bytes.get(4..8)?, bytes.get(8..12)?) {
        (_, b"ftyp", b"qt  ") => Some("mov"),
        (_, b"ftyp", _) => Some("mp4"),
        // The oldest QuickTime files do not say what they are.
        (_, b"moov" | b"mdat" | b"wide" | b"free", _) => Some("mov"),
        ([0x1a, 0x45, 0xdf, 0xa3], ..) => Some("webm"),
        _ => None,
    }
}

/// Stands for a still where there is no system to read one: evening, over
/// hills.
pub fn made_up(_: &[u8], _: &str, _: u32) -> Option<Still> {
    let (width, height) = (480, 270);
    let colours = (0..width * height).flat_map(|at| {
        let (x, y) = ((at % width) as f32, (at / width) as f32);
        let hill = 170.0 + 26.0 * (x / 70.0).sin() + 14.0 * (x / 31.0).cos();
        match y > hill {
            true => [38, 52, 66, 255],
            false => [(110.0 + y * 0.7) as u8, (120.0 + y * 0.3) as u8, 160, 255],
        }
    });
    Some(Still {
        pixels: Pixels::new(width, height, Data::Colour(colours.collect())),
        seconds: 42.0,
    })
}

/// Reads a picture, with no side longer than it is drawn at. It takes a
/// while.
pub fn read(bytes: &[u8], longest: u32) -> Option<Arc<Pixels>> {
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

/// All of a picture in a box no larger than this, and no wider than the room
/// it has, its shape kept. One smaller stands at its own size, two of its
/// pixels to a point as a screenshot has them.
pub fn whole<A: Does>(look: &Look, of: &Of, file: &BlobRef, [width, height]: [f32; 2]) -> El<A> {
    let Some((wide, tall)) = of.here.size(file) else {
        return fitted(look, of, file, [width, height]);
    };
    let (wide, tall) = (wide / 2.0, tall / 2.0);
    let scale = (width / wide).min(height / tall).min(1.0);
    // A sliver keeps enough of a side to be pressed.
    let side = |length: f32, most: f32| (length * scale).round().max(40.0).min(most);
    fitted(look, of, file, [side(wide, width), side(tall, height)])
}

/// A frame of this size where there is room for it, and smaller in the same
/// shape where there is not.
fn fitted<A: Does>(look: &Look, of: &Of, file: &BlobRef, [width, height]: [f32; 2]) -> El<A> {
    let pixels = of.here.pixels(file);
    let image = maybe(pixels, |pixels| picture(pixels.clone()));
    let size = pixels.map(|pixels| (pixels.width as f32, pixels.height as f32));
    let room = by_hand_wide(
        [image],
        move |_| (width.min(40.0), width),
        move |room| {
            let wide = room.width.min(width);
            let tall = (wide * height / width).round();
            if let Some((across, down)) = size {
                // Filling the frame, its middle in the middle.
                let scale = (wide / across).max(tall / down);
                let (across, down) = (across * scale, down * scale);
                let at = [(wide - across) / 2.0, (tall - down) / 2.0];
                room.put(0, rect(at[0], at[1], across, down));
            }
            tall
        },
    );
    frame(look, of, file, room, width.min(height), look.round).most_width(width)
}

/// A picture that fills this room, its middle in the middle.
pub fn framed<A: Does>(
    look: &Look,
    of: &Of,
    file: &BlobRef,
    [width, height]: [f32; 2],
    round: f32,
) -> El<A> {
    let image = maybe(of.here.pixels(file), |pixels| {
        let (wide, tall) = (pixels.width as f32, pixels.height as f32);
        let scale = (width / wide).max(height / tall);
        middle(picture(pixels.clone()).size(wide * scale, tall * scale))
    });
    frame(look, of, file, image, width.min(height), round)
        .size(width, height)
        .stiff()
}

fn middle<A>(what: El<A>) -> El<A> {
    what.side(Align::Middle).level(Align::Middle)
}

/// `image` as the picture of `file`: what stands in for it until it is here,
/// and what pressing it does. `short` is the frame's shorter side.
fn frame<A: Does>(
    look: &Look,
    of: &Of,
    file: &BlobRef,
    image: El<A>,
    short: f32,
    round: f32,
) -> El<A> {
    let pixels = of.here.pixels(file);
    let video = file.mime.starts_with("video/");
    let sign = match (video, pixels) {
        (true, _) => middle(plays(short)),
        (false, None) => middle(mark(icons::IMAGE, 18.0, look.tertiary)),
        (false, Some(_)) => nothing(),
    };
    let seconds = match of.here.get(file) {
        // Where there is room to read it.
        Some(Read::Video(still)) if short >= 80.0 => Some(still.seconds),
        _ => None,
    };
    let lasts = maybe(seconds, |seconds| {
        let said = span(length(seconds), look.caption.weight(MEDIUM), OVER);
        let tag = row([words(said)]).pad_xy(6.0, 2.0);
        let tag = tag.fill(SHADE).round(look.small_round);
        column([tag]).pad(6.0).side(Align::End).level(Align::End)
    });
    let act = |act| A::from(Act::Feed(of.chat.clone(), act));
    let (name, detail) = chip_words(&AttachmentView::Image(file.clone()));
    let frame = layers([image, sign, lasts])
        .fill(look.waiting)
        .border(1.0, look.line)
        .round(round)
        .clip()
        .name(name.clone())
        .help(facts([name, detail]))
        .press(Offer::Ready(act(FeedAct::Open(file.clone()))));
    match of.here.get(file) {
        None => frame.appears(act(FeedAct::Fetch(ByteKey(file.hash.clone())))),
        _ => frame,
    }
}

/// [`icons::PLAY`], filled in.
const PLAY: Drawing = Drawing {
    steps: &[Step::Solid(
        "M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z",
    )],
    ..icons::PLAY
};

/// What says that it plays, on a picture whose shorter side is this long.
fn plays<A: Does>(side: f32) -> El<A> {
    let side = (side * 0.36).clamp(18.0, 52.0).round();
    let sign = mark(PLAY, (side * 0.5).round(), OVER);
    // The shade shows the white on any frame.
    layers([sign.side(Align::Middle).level(Align::Middle)])
        .size(side, side)
        .stiff()
        .fill(SHADE)
        .round(side / 2.0)
}

/// As a player says it: `0:04`, `1:02:30`.
fn length(seconds: f64) -> String {
    let whole = seconds.round() as u64;
    let (hours, minutes, rest) = (whole / 3600, whole / 60 % 60, whole % 60);
    match hours {
        0 => format!("{minutes}:{rest:02}"),
        hours => format!("{hours}:{minutes:02}:{rest:02}"),
    }
}

#[cfg(test)]
mod tests {
    use image::{ImageFormat, Rgba, RgbaImage};

    use super::*;

    fn key(it: u8) -> ByteKey {
        ByteKey(vec![it])
    }

    #[test]
    fn a_picture_wanted_twice_is_read_once_and_not_before_it_is_here() {
        let mut pictures = Pictures::default();
        for it in [1, 2, 1] {
            pictures.wants(key(it));
        }
        let only = |it: u8| move |hash: &[u8]| (hash == [it]).then(|| Arc::from(hash));
        let mut read = |it| {
            let new = pictures.unread(only(it)).into_iter();
            new.map(|(key, _)| key).collect::<Vec<_>>()
        };
        assert_eq!(read(1), [key(1)]);
        assert!(read(1).is_empty());
        assert_eq!(read(2), [key(2)]);
    }

    #[test]
    fn pictures_stay_within_their_room_but_for_those_drawn() {
        // Five of these fill it.
        let side = 2243;
        assert_eq!(KEPT / (side * side * 4), 5);
        let mut pictures = Pictures::default();
        let file = |it: u8| BlobRef {
            hash: vec![it],
            ..BlobRef::default()
        };
        let all = pictures.all();
        let here = |it| all.among([&file(it)]).get(&file(it)).is_some();
        let put = |pictures: &mut Pictures, it| {
            let colours = Data::Colour(vec![0; side * side * 4]);
            let pixels = Pixels::new(side as u32, side as u32, colours);
            pictures.put(key(it), Read::Picture(pixels), |_| false);
        };
        put(&mut pictures, 0);
        let drawn = all.among([&file(0)]);
        for it in 1..12 {
            put(&mut pictures, it);
        }
        let left: Vec<_> = (0..12).filter(|it| here(*it)).collect();
        assert_eq!(left, [0, 8, 9, 10, 11]);
        assert!(pictures.held <= KEPT);

        // Once nothing draws it, it goes too, and can be asked for again.
        drop(drawn);
        put(&mut pictures, 12);
        assert!(!here(0));
        pictures.wants(key(0));
        assert_eq!(pictures.unread(|hash| Some(hash.into())).len(), 1);
    }

    #[test]
    fn a_large_picture_is_kept_no_larger_than_it_is_drawn_and_clear_ink_is_none() {
        let image = RgbaImage::from_pixel(2000, 1000, Rgba([200, 100, 50, 0]));
        let mut file = Cursor::new(Vec::new());
        image
            .write_to(&mut file, ImageFormat::Png)
            .expect("written");
        let pixels = read(file.get_ref(), LONGEST).expect("it is a picture");
        assert_eq!((pixels.width, pixels.height), (840, 420));
        let Data::Colour(colours) = &pixels.data else {
            panic!("in colour");
        };
        assert!(colours.iter().all(|it| *it == 0));
        assert_eq!(read(b"no picture", LONGEST), None);
    }
}
