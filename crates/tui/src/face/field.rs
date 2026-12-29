//! A text field with readline editing, files among its words as single
//! marks.
//!
//! The field holds what is being typed, its caret and its kill buffer; the
//! core holds the words it was last told and gives new ones only when it
//! changes them itself. A file's mark is one caret position and one
//! backspace removes it. Every kill lands in a single-slot kill buffer, so
//! no clearing key loses what it cleared.

use app_core::kit::{FILE as PLACEHOLDER, FileId, Words};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation as _;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Editor {
    text: String,
    files: Vec<FileId>,
    /// A byte offset at a grapheme boundary: the cursor steps, and
    /// Backspace removes, whole characters as the person sees them (an
    /// accented letter, an emoji with its skin tone).
    cursor: usize,
    kill: Option<(String, Vec<FileId>)>,
    /// Typed characters show as bullets: a secret answer.
    pub secret: bool,
}

impl Editor {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn files(&self) -> &[FileId] {
        &self.files
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.files.is_empty()
    }

    /// The cursor as a count of characters before it, a placeholder one.
    pub fn cursor_chars(&self) -> usize {
        self.text[..self.cursor].chars().count()
    }

    /// Puts the cursor after `chars` characters, or at the end; a count
    /// that falls inside a grapheme puts it before that grapheme.
    pub fn set_cursor_chars(&mut self, chars: usize) {
        let at = self
            .text
            .char_indices()
            .nth(chars)
            .map_or(self.text.len(), |(at, _)| at);
        self.cursor = if at == self.text.len() {
            at
        } else {
            self.text
                .grapheme_indices(true)
                .map(|(start, _)| start)
                .take_while(|start| *start <= at)
                .last()
                .unwrap_or(0)
        };
    }

    /// Takes out characters `from..to`, the caret where they were.
    pub fn remove_chars(&mut self, from: usize, to: usize) {
        let byte = |chars: usize| {
            self.text
                .char_indices()
                .nth(chars)
                .map_or(self.text.len(), |(at, _)| at)
        };
        let (from, to) = (byte(from), byte(to));
        let first = self.index_at(from);
        let gone = self.text[from..to].matches(PLACEHOLDER).count();
        self.files.drain(first..first + gone);
        self.text.replace_range(from..to, "");
        self.cursor = from;
    }

    /// Replaces the whole draft and puts the cursor at its end.
    pub fn set(&mut self, text: &str, files: Vec<FileId>) {
        self.text = text.to_owned();
        self.files = files;
        self.cursor = self.text.len();
    }

    /// Clears the whole draft as one kill, so Ctrl+Y brings it back.
    pub fn kill_all(&mut self) -> bool {
        if self.is_empty() {
            return false;
        }
        self.cursor = 0;
        let taken = (
            std::mem::take(&mut self.text),
            std::mem::take(&mut self.files),
        );
        self.kill = Some(taken);
        true
    }

    /// What the field holds, as the core takes it.
    pub fn words(&self) -> Words {
        Words::placed(&self.text, self.files.iter().copied())
    }

    /// Replaces what the field holds with words the core gave, the caret
    /// at their end.
    pub fn give(&mut self, words: &Words) {
        self.set(&words.text, words.files.clone());
    }

    /// Text pasted: a terminal sends a paste's line breaks as carriage
    /// returns.
    pub fn paste(&mut self, text: &str) {
        self.insert_str(text);
    }

    /// The caret, in the UTF-16 units the core counts a place in words by.
    pub fn caret(&self) -> u32 {
        self.text[..self.cursor].encode_utf16().count() as u32
    }

    pub fn at_end(&self) -> bool {
        self.cursor == self.text.len()
    }

    /// The line the caret is on, in bytes.
    pub fn line(&self) -> std::ops::Range<usize> {
        self.line_start(self.cursor)..self.line_end(self.cursor)
    }

    /// The caret, in bytes.
    pub fn at(&self) -> usize {
        self.cursor
    }

    /// Whether the caret is on the last line: Down there leaves the field.
    pub fn on_last_line(&self) -> bool {
        self.line_end(self.cursor) == self.text.len()
    }

    pub fn insert_str(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let clean: String = text.chars().filter(|c| *c != PLACEHOLDER).collect();
        self.text.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
    }

    /// An file at the cursor.
    pub fn insert_file(&mut self, file: FileId) {
        let index = self.index_at(self.cursor);
        self.files.insert(index, file);
        self.text.insert(self.cursor, PLACEHOLDER);
        self.cursor += PLACEHOLDER.len_utf8();
    }

    /// How many files sit before byte offset `at`.
    fn index_at(&self, at: usize) -> usize {
        self.text[..at].matches(PLACEHOLDER).count()
    }

    /// Removes `[from, to)` and returns it with its files.
    fn cut(&mut self, from: usize, to: usize) -> (String, Vec<FileId>) {
        let first = self.index_at(from);
        let count = self.text[from..to].matches(PLACEHOLDER).count();
        let removed: Vec<FileId> = self.files.drain(first..first + count).collect();
        let text: String = self.text.drain(from..to).collect();
        self.cursor = from;
        (text, removed)
    }

    fn kill_range(&mut self, from: usize, to: usize) -> bool {
        if from == to {
            return false;
        }
        let killed = self.cut(from, to);
        self.kill = Some(killed);
        true
    }

    fn yank(&mut self) -> bool {
        let Some((text, files)) = self.kill.clone() else {
            return false;
        };
        let mut files = files.into_iter();
        for c in text.chars() {
            if c == PLACEHOLDER {
                if let Some(file) = files.next() {
                    self.insert_file(file);
                }
            } else {
                self.text.insert(self.cursor, c);
                self.cursor += c.len_utf8();
            }
        }
        true
    }

    fn prev(&self, at: usize) -> usize {
        self.text[..at]
            .graphemes(true)
            .next_back()
            .map_or(0, |grapheme| at - grapheme.len())
    }

    fn next(&self, at: usize) -> usize {
        self.text[at..]
            .graphemes(true)
            .next()
            .map_or(at, |grapheme| at + grapheme.len())
    }

    fn line_start(&self, at: usize) -> usize {
        self.text[..at].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, at: usize) -> usize {
        self.text[at..]
            .find('\n')
            .map_or(self.text.len(), |i| at + i)
    }

    fn word_left(&self, at: usize) -> usize {
        let before = &self.text[..at];
        let trimmed = before.trim_end_matches(|c: char| c.is_whitespace());
        trimmed.rfind(|c: char| c.is_whitespace()).map_or(0, |i| {
            i + trimmed[i..].chars().next().map_or(1, char::len_utf8)
        })
    }

    fn word_right(&self, at: usize) -> usize {
        let after = &self.text[at..];
        let skipped = after.len() - after.trim_start().len();
        let rest = &after[skipped..];
        at + skipped + rest.find(char::is_whitespace).unwrap_or(rest.len())
    }

    /// Moves a line up or down, keeping the column in characters.
    fn vertical(&mut self, down: bool) -> bool {
        let start = self.line_start(self.cursor);
        let column = self.text[start..self.cursor].chars().count();
        let target = if down {
            let end = self.line_end(self.cursor);
            if end >= self.text.len() {
                return false;
            }
            end + 1
        } else {
            if start == 0 {
                return false;
            }
            self.line_start(start - 1)
        };
        let end = self.line_end(target);
        let mut at = target;
        for _ in 0..column {
            if at >= end {
                break;
            }
            at = self.next(at);
        }
        self.cursor = at;
        false
    }

    /// Whether the cursor is on the draft's first line: Up there leaves
    /// the field.
    pub fn on_first_line(&self) -> bool {
        self.line_start(self.cursor) == 0
    }

    /// Applies one key, and says whether it changed the text. Enter is
    /// never the editor's: the caller decides whether it sends, submits or
    /// advances.
    pub fn key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('j') if ctrl => {
                self.insert_str("\n");
                true
            }
            KeyCode::Enter if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.insert_str("\n");
                true
            }
            KeyCode::Char('b') if ctrl => self.move_to(self.prev(self.cursor)),
            KeyCode::Char('f') if ctrl => self.move_to(self.next(self.cursor)),
            KeyCode::Char('p') if ctrl => self.vertical(false),
            KeyCode::Char('n') if ctrl => self.vertical(true),
            KeyCode::Char('e') if ctrl => self.move_to(self.line_end(self.cursor)),
            KeyCode::Char('w') if ctrl => self.kill_range(self.word_left(self.cursor), self.cursor),
            KeyCode::Char('u') if ctrl => {
                self.kill_range(self.line_start(self.cursor), self.cursor)
            }
            KeyCode::Char('k') if ctrl => self.kill_range(self.cursor, self.line_end(self.cursor)),
            KeyCode::Char('d') if ctrl => {
                let next = self.next(self.cursor);
                if next == self.cursor {
                    return false;
                }
                self.cut(self.cursor, next);
                true
            }
            KeyCode::Char('y') if ctrl => self.yank(),
            KeyCode::Char(_) if ctrl => false,
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::ALT) => {
                let mut buf = [0u8; 4];
                self.insert_str(c.encode_utf8(&mut buf));
                true
            }
            KeyCode::Backspace => {
                if self.cursor == 0 {
                    return false;
                }
                let prev = self.prev(self.cursor);
                self.cut(prev, self.cursor);
                true
            }
            KeyCode::Delete => {
                let next = self.next(self.cursor);
                if next == self.cursor {
                    return false;
                }
                self.cut(self.cursor, next);
                true
            }
            KeyCode::Left if ctrl => self.move_to(self.word_left(self.cursor)),
            KeyCode::Right if ctrl => self.move_to(self.word_right(self.cursor)),
            KeyCode::Left => self.move_to(self.prev(self.cursor)),
            KeyCode::Right => self.move_to(self.next(self.cursor)),
            KeyCode::Up => self.vertical(false),
            KeyCode::Down => self.vertical(true),
            KeyCode::Home => self.move_to(self.line_start(self.cursor)),
            KeyCode::End => self.move_to(self.line_end(self.cursor)),
            _ => false,
        }
    }

    fn move_to(&mut self, at: usize) -> bool {
        if at == self.cursor {
            return false;
        }
        self.cursor = at;
        false
    }
}

#[cfg(test)]
mod tests {
    use app_core::kit::FileId;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::{Editor, PLACEHOLDER};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn typed(text: &str) -> Editor {
        let mut editor = Editor::default();
        editor.insert_str(text);
        editor
    }

    #[test]
    fn a_file_is_one_position_and_one_backspace() {
        let mut editor = typed("see ");
        editor.insert_file(FileId(1));
        editor.insert_str(" here");
        for _ in 0..5 {
            editor.key(key(KeyCode::Left));
        }
        assert!(editor.key(key(KeyCode::Backspace)));
        assert!(editor.files().is_empty());
        assert_eq!(editor.text(), "see  here");
    }

    #[test]
    fn files_keep_their_order_when_put_between_others() {
        let mut editor = Editor::default();
        editor.insert_file(FileId(1));
        editor.insert_file(FileId(3));
        editor.key(key(KeyCode::Left));
        editor.insert_file(FileId(2));
        assert_eq!(editor.files(), [FileId(1), FileId(2), FileId(3)]);
    }

    #[test]
    fn every_kill_can_be_yanked_back_with_its_files() {
        let mut editor = typed("keep ");
        editor.insert_file(FileId(1));
        editor.insert_str(" words");
        assert!(editor.kill_all());
        assert!(editor.is_empty());
        assert!(editor.key(ctrl('y')));
        assert_eq!(editor.text(), format!("keep {PLACEHOLDER} words"));
        assert_eq!(editor.files().len(), 1);
        editor.key(ctrl('w'));
        assert_eq!(editor.text(), format!("keep {PLACEHOLDER} "));
        editor.key(ctrl('u'));
        assert!(editor.is_empty());
        editor.key(ctrl('y'));
        assert_eq!(editor.files().len(), 1);
    }

    #[test]
    fn ctrl_j_is_the_newline_and_up_moves_between_lines() {
        let mut editor = typed("first");
        editor.key(ctrl('j'));
        editor.insert_str("second");
        assert!(!editor.on_first_line());
        editor.key(key(KeyCode::Up));
        assert!(editor.on_first_line());
        assert_eq!(editor.text(), "first\nsecond");
    }
}
