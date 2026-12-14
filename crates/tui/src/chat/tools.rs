//! The tools open over or beside the chat, and who has the keys: opening
//! and closing them, and carrying out what their keys and clicks ask.

use crossterm::event::KeyEvent;
use ui_state::SessionState;

use super::files::{FilesAction, FilesAsk, FilesPane};
use super::review::{self, ReviewAction};
use super::tool::Tool;
use super::{ChatEffect, ChatView, has_draft};
use crate::text;

impl ChatView {
    /// The tool on screen.
    pub fn tool(&self) -> Option<Tool> {
        self.tool
    }

    /// Whether the tool has the keys rather than the composer.
    pub fn tool_has_keys(&self) -> bool {
        self.tool.is_some() && (self.tool_keys || self.tool_covers)
    }

    /// Whether the tool is over the whole chat, rather than beside it.
    pub fn hidden_by_tool(&self) -> bool {
        self.tool_covers
    }

    fn open_tool(&mut self, tool: Tool, full: bool) {
        // One already open keeps the size the reader gave it.
        if self.tool.is_none() {
            self.tool_full = full;
        }
        if tool != Tool::Round {
            self.round = None;
        }
        self.tool = Some(tool);
        self.tool_keys = true;
    }

    /// Back to the chat; what the tool held stays for the next look.
    pub(super) fn close_tool(&mut self) {
        self.tool = None;
        self.tool_keys = false;
        self.tool_covers = false;
        self.round = None;
    }

    /// The tool is at full size, or beside the chat again.
    fn size_tool(&mut self) {
        self.tool_full = !self.tool_full;
        self.tool_keys = true;
    }

    /// One step out: from full size to beside the chat where that fits, and
    /// from there to the chat.
    fn back(&mut self) {
        if self.tool_full && self.tool_fits {
            self.tool_full = false;
        } else {
            self.close_tool();
        }
    }

    /// The agent's review page, made when first wanted, shown at a file,
    /// and a line of it, when one is named.
    pub fn open_review_page(&mut self, at: Option<(&str, Option<u32>)>) -> &mut review::Page {
        self.open_tool(Tool::Review, true);
        let page = self.review_page.get_or_insert_with(review::Page::new);
        if let Some((path, line)) = at {
            page.show_file(path, line);
        }
        page
    }

    /// A sent review's round over the chat, while it is read from the
    /// agent's host.
    pub fn open_round(&mut self, review: &ui_view::SentReviewRef) {
        self.open_tool(Tool::Round, true);
        self.round = Some((review.clone(), review::Page::round(review.round)));
    }

    /// Files, where the reader left it.
    pub fn open_files(&mut self) {
        self.open_tool(Tool::Files, false);
        self.files_pane();
    }

    fn files_pane(&mut self) -> &mut FilesPane {
        let device = match self.local {
            true => String::new(),
            false => self.host.clone().unwrap_or_default(),
        };
        let files = self.files.get_or_insert_with(FilesPane::new);
        files.device = device;
        files
    }

    /// Opens a file the chat named, with the keys.
    pub(crate) fn open_file(&mut self, link: ui_view::FileLink) -> Vec<ChatEffect> {
        self.open_tool(Tool::Files, false);
        let action = self.files_pane().open(link, true, false);
        self.files_effects(action)
    }

    /// What the review page or a sent round's answers to a key.
    pub(super) fn review_key(&mut self, key: KeyEvent) -> Vec<ChatEffect> {
        let Some(page) = self.shown_page() else {
            return vec![];
        };
        let action = page.key(key);
        self.review_effects(action)
    }

    /// The review page or the round on screen.
    pub(super) fn shown_page(&mut self) -> Option<&mut review::Page> {
        match self.tool? {
            Tool::Review => self.review_page.as_mut(),
            Tool::Round => self.round.as_mut().map(|(_, page)| page),
            Tool::Files => None,
        }
    }

    fn review_effects(&mut self, action: ReviewAction) -> Vec<ChatEffect> {
        match action {
            ReviewAction::None => vec![],
            ReviewAction::Close => {
                self.close_tool();
                vec![]
            }
            ReviewAction::Back => {
                self.back();
                vec![]
            }
            ReviewAction::Size => {
                self.size_tool();
                vec![]
            }
            ReviewAction::WholeFile { path, line } => {
                let link = ui_view::FileLink {
                    line,
                    ..ui_view::FileLink::whole(&path)
                };
                self.open_tool(Tool::Files, false);
                let action = self.files_pane().open(link, false, true);
                self.files_effects(action)
            }
            ReviewAction::Open { refresh } => vec![ChatEffect::ReviewOpen { refresh }],
            ReviewAction::Edit { edits, reopen } => {
                vec![ChatEffect::ReviewEdit { edits, reopen }]
            }
            ReviewAction::Mark { path, read } => vec![ChatEffect::ReviewMark { path, read }],
            ReviewAction::Context(asks) => {
                asks.into_iter().map(ChatEffect::ReviewContext).collect()
            }
            ReviewAction::Notice(words) => vec![ChatEffect::Notice(words.into())],
        }
    }

    pub(super) fn files_key(&mut self, key: KeyEvent) -> Vec<ChatEffect> {
        let action = self.files_pane().key(key);
        self.files_effects(action)
    }

    fn files_effects(&mut self, action: FilesAction) -> Vec<ChatEffect> {
        match action {
            FilesAction::None => vec![],
            FilesAction::Close => {
                self.close_tool();
                vec![]
            }
            FilesAction::Back => {
                self.back();
                vec![]
            }
            FilesAction::Size => {
                self.size_tool();
                vec![]
            }
            FilesAction::Ask(ask) => vec![ChatEffect::Files(ask)],
            FilesAction::Read { link, refresh } => {
                let from_top = self.files_pane().from_top();
                let read = ChatEffect::ReadFile { link, from_top };
                match refresh {
                    true => vec![ChatEffect::Files(FilesAsk::Refresh), read],
                    false => vec![read],
                }
            }
            FilesAction::Open { name, bytes } => vec![ChatEffect::OpenBytes { name, bytes }],
            FilesAction::OpenUrl(url) => vec![ChatEffect::OpenUrl(url)],
            FilesAction::Message(words) => vec![ChatEffect::AddToMessage(words)],
            FilesAction::Review(at) => match at {
                Some((path, line)) => vec![ChatEffect::ReviewAt { path, line }],
                None => {
                    self.open_tool(Tool::Review, true);
                    vec![]
                }
            },
        }
    }

    /// Puts a reference in the message, and leaves the person there to go
    /// on with it.
    pub fn add_to_message(&mut self, state: &SessionState, words: &str) -> Result<(), String> {
        if !has_draft(state) {
            return Err("this agent takes no messages now".into());
        }
        let before = self.editor.text().chars().take(self.editor.cursor_chars());
        let apart = before.last().is_none_or(char::is_whitespace);
        let gap = if apart { "" } else { " " };
        self.editor.insert_str(&format!("{gap}{words} "));
        self.not_sent = None;
        self.tool_keys = false;
        self.tool_full = false;
        if !self.tool_fits {
            self.close_tool();
        }
        Ok(())
    }

    /// Whether a screen cell is in the tool's list rather than its page,
    /// for the wheel.
    fn over_list(&self, x: u16, y: u16) -> bool {
        let at = ratatui::layout::Position::new(x, y);
        !self.tool_area().contains(at)
    }

    pub(super) fn tool_area(&self) -> ratatui::layout::Rect {
        match self.tool {
            Some(Tool::Files) => self.files.as_ref().map(FilesPane::stream_area),
            Some(Tool::Review) => self.review_page.as_ref().map(review::Page::stream_area),
            Some(Tool::Round) => self.round.as_ref().map(|(_, page)| page.stream_area()),
            None => None,
        }
        .unwrap_or_default()
    }

    pub(super) fn tool_gutters(&self) -> Vec<u16> {
        match self.tool {
            Some(Tool::Files) => self.files.as_ref().map(FilesPane::stream_gutters),
            Some(Tool::Review) => self.review_page.as_ref().map(review::Page::stream_gutters),
            Some(Tool::Round) => self.round.as_ref().map(|(_, page)| page.stream_gutters()),
            None => None,
        }
        .unwrap_or_default()
        .to_vec()
    }

    pub(super) fn tool_wheel(&mut self, (x, y): (u16, u16), by: isize) {
        let over_list = self.over_list(x, y);
        if self.tool == Some(Tool::Files) {
            self.files_pane().scroll_by(over_list, by);
        } else if let Some(page) = self.shown_page() {
            page.scroll_by(over_list, by);
        }
    }

    pub(super) fn tool_click(&mut self, (x, y): (u16, u16)) -> Vec<ChatEffect> {
        self.tool_keys = true;
        if self.tool == Some(Tool::Files) {
            let action = self.files_pane().click(x, y);
            return self.files_effects(action);
        }
        match self.shown_page() {
            Some(page) => {
                let action = page.click(x, y);
                self.review_effects(action)
            }
            None => vec![],
        }
    }

    /// The keys of the tool, for the hint line.
    pub(super) fn tool_hints(&self) -> super::Keys {
        let full = self.tool_full && self.tool_fits;
        let keys = match self.tool {
            Some(Tool::Files) => self.files.as_ref().map(|files| files.hints(full)),
            Some(Tool::Review) => self.review_page.as_ref().map(|page| page.hints(full)),
            Some(Tool::Round) => self.round.as_ref().map(|(_, page)| page.hints(full)),
            None => None,
        };
        // With no room beside the chat there is one size.
        let fits = self.tool_fits;
        keys.unwrap_or_default()
            .into_iter()
            .filter(|(key, _)| fits || *key != "f")
            .map(|(key, words)| (key.to_owned(), words))
            .collect()
    }

    /// Takes the keys the composer has away from the tool.
    pub(super) fn keys_to_composer(&mut self) {
        self.pane_keys = false;
        self.tool_keys = false;
    }

    /// The whole words of a line for a search, when one is being typed.
    pub(super) fn paste_to_tool(&mut self, words: &str) {
        if self.tool == Some(Tool::Files) {
            let action = self.files_pane().paste(text::first_line(words));
            self.owe(action);
        } else if let Some(page) = self.shown_page() {
            page.paste(words);
        }
    }

    pub(super) fn kill_in_tool(&mut self) -> bool {
        if self.tool == Some(Tool::Files) {
            let action = self.files_pane().kill_field();
            let killed = action != FilesAction::None;
            self.owe(action);
            return killed;
        }
        self.shown_page().is_some_and(review::Page::kill_field)
    }

    fn owe(&mut self, action: FilesAction) {
        if let FilesAction::Ask(ask) = action {
            self.owed_ask = Some(ask);
        }
    }

    /// What a paste or a cleared field asks of the files, for the app to
    /// ask after it.
    pub fn owed_ask(&mut self) -> Option<FilesAsk> {
        self.owed_ask.take()
    }
}
