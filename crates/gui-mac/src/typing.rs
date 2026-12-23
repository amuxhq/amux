//! Input methods: AppKit's questions about the field with the keyboard and
//! what it is to do with what they type, handed to [`Typing`]. Dead keys, the
//! accents under a held key, dictation and the emoji panel come this way too.

use std::ops::Range;
use std::rc::Rc;

use gui::geom::{Point, Rect};
use gui::window::{Key, KeyPress, Keyboard, Typing};
use objc2::DefinedClass;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSEvent;
use objc2_foundation::{NSAttributedString, NSNotFound, NSPoint, NSRange, NSRect, NSString};

use crate::surfaces::points;
use crate::view::View;
use crate::{app, keys};

const NOWHERE: NSRange = NSRange {
    location: NSNotFound as usize,
    length: 0,
};

impl View {
    fn field(&self) -> Option<Rc<dyn Typing>> {
        self.content().typing()
    }

    /// Lets the field's input method have a key first. False when it is still
    /// a key: nothing took it, or what took it looked up what the key does.
    pub(crate) fn type_with(&self, event: &NSEvent) -> bool {
        let (Some(field), Some(input)) = (self.field(), self.inputContext()) else {
            return false;
        };
        if field.raw() && field.composing().is_none() {
            let types = |press: KeyPress| {
                let held = press.modifiers;
                let letter = matches!(press.key, Key::Char(_) | Key::Space);
                letter && !held.control && !held.command
            };
            if !keys::press(event).is_none_or(types) {
                return false;
            }
            let held = event.characters().filter(|_| event.isARepeat());
            if let Some(held) = held.filter(|held| !held.is_empty()) {
                self.change(|field| field.replace(None, &held.to_string()));
                return true;
            }
        }
        self.ivars().commanded.set(false);
        input.handleEvent(event) && !self.ivars().commanded.get()
    }

    /// After the field, its words or its place changed: the input method is
    /// told of what it did not do itself.
    pub(crate) fn field_changed(&self, before: Keyboard, now: Keyboard) {
        let Some(input) = self.inputContext() else {
            return;
        };
        let same = match (before, now) {
            (Keyboard::Field(before), Keyboard::Field(now)) => {
                before.field == now.field && before.words == now.words
            }
            _ => false,
        };
        if !same && self.ivars().composing.replace(false) {
            input.discardMarkedText();
        }
        input.invalidateCharacterCoordinates();
    }

    /// Changes the field for the input method, which need not hear of it.
    fn change(&self, how: impl FnOnce(&dyn Typing)) {
        let Some(field) = self.field() else { return };
        how(&*field);
        let ivars = self.ivars();
        ivars
            .composing
            .set(field.composing().is_some_and(|it| !it.is_empty()));
        self.keyboard_known();
        app::look_round();
    }

    pub(crate) fn put(&self, words: &AnyObject, over: NSRange) {
        self.change(|field| field.replace(range(over), &string(words)));
    }

    pub(crate) fn compose(&self, words: &AnyObject, selected: NSRange, over: NSRange) {
        let words = string(words);
        let selected = range(selected).unwrap_or(0..0);
        self.change(|field| field.compose(range(over), &words, selected));
    }

    pub(crate) fn finish(&self) {
        self.change(|field| field.finish());
    }

    pub(crate) fn selected(&self) -> NSRange {
        self.field().map_or(NOWHERE, |field| {
            let selection = field.selection();
            let start = selection.from.min(selection.to);
            NSRange::new(start, selection.from.max(selection.to) - start)
        })
    }

    pub(crate) fn marked(&self) -> NSRange {
        let composing = self.field().and_then(|it| it.composing());
        composing.map_or(NOWHERE, NSRange::from)
    }

    pub(crate) fn words(
        &self,
        asked: NSRange,
        actual: *mut NSRange,
    ) -> Option<Retained<NSAttributedString>> {
        let field = self.field()?;
        let within = within(asked, field.len())?;
        say(actual, within.clone());
        let words = NSString::from_str(&field.words(within));
        Some(NSAttributedString::from_nsstring(&words))
    }

    pub(crate) fn words_at(&self, asked: NSRange, actual: *mut NSRange) -> NSRect {
        let (Some(field), Some(window)) = (self.field(), self.window()) else {
            return NSRect::ZERO;
        };
        let within = within(asked, field.len()).unwrap_or(0..0);
        say(actual, within.clone());
        let place: Rect = field.place(within);
        let place = self.convertRect_toView(points(place, self.scale()), None);
        window.convertRectToScreen(place)
    }

    pub(crate) fn word_under(&self, at: NSPoint) -> usize {
        let (Some(field), Some(window)) = (self.field(), self.window()) else {
            return NSNotFound as usize;
        };
        let at = self.convertPoint_fromView(window.convertPointFromScreen(at), None);
        let at: Point = self.pixels(at);
        field.nearest(at)
    }
}

/// AppKit gives words plain or dressed.
fn string(words: &AnyObject) -> String {
    if let Some(words) = words.downcast_ref::<NSAttributedString>() {
        return words.string().to_string();
    }
    let words = words.downcast_ref::<NSString>();
    words.map(ToString::to_string).unwrap_or_default()
}

fn range(range: NSRange) -> Option<Range<usize>> {
    (range.location != NSNotFound as usize).then(|| range.into())
}

fn within(asked: NSRange, len: usize) -> Option<Range<usize>> {
    let asked = range(asked)?;
    (asked.start <= len).then(|| asked.start..asked.end.min(len))
}

fn say(actual: *mut NSRange, range: Range<usize>) {
    if let Some(actual) = unsafe { actual.as_mut() } {
        *actual = range.into();
    }
}
