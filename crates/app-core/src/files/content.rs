use ui_format::{CodeScope, FoundInFile, HighlightedCode, Markdown};

/// What was read of a file. As much as 64 MB, so a screen only names it,
/// and whoever draws it takes it from the core. Colouring and reading its
/// prose take time too, and are done by whoever draws it, away from the
/// thread the person is waiting for.
#[derive(Debug, PartialEq)]
pub struct FileContent {
    path: String,
    body: Body,
}

#[derive(Debug, PartialEq)]
enum Body {
    Text(String),
    Picture(Vec<u8>),
}

impl FileContent {
    pub(super) fn text_of(path: &str, text: String) -> Self {
        Self {
            path: path.to_owned(),
            body: Body::Text(text),
        }
    }

    pub(super) fn picture_of(path: &str, bytes: Vec<u8>) -> Self {
        Self {
            path: path.to_owned(),
            body: Body::Picture(bytes),
        }
    }

    pub fn bytes(&self) -> &[u8] {
        match &self.body {
            Body::Text(text) => text.as_bytes(),
            Body::Picture(bytes) => bytes,
        }
    }

    /// Empty for a picture.
    pub fn text(&self) -> &str {
        match &self.body {
            Body::Text(text) => text,
            Body::Picture(_) => "",
        }
    }

    /// Its lines' colours.
    pub fn code(&self) -> HighlightedCode {
        ui_code::highlight_file(&self.path, self.text())
    }

    /// It as prose.
    pub fn prose(&self) -> Markdown {
        Markdown::of_file(self.text(), &self.path)
    }

    /// Where its text holds `words`. It goes through all of it, so it is
    /// asked for away from the thread the person waits for.
    pub fn find(&self, words: &str) -> FoundInFile {
        ui_format::find_in_text(self.text(), words)
    }

    /// What function or type each stretch of it is in.
    pub fn scopes(&self) -> Vec<CodeScope> {
        let language = highlight::Language::from_path(&self.path);
        let definitions = highlight::Definitions::of(self.text(), language);
        ui_format::code_scopes(definitions.all().iter().map(|definition| {
            let lines = definition.lines;
            (lines.start, lines.end, definition.label.as_str())
        }))
    }

    /// Lines `first` to `last`, counted from 1, without what ends the last.
    pub(super) fn lines(&self, first: u32, last: u32) -> String {
        let text = self.text();
        let mut ends = text.match_indices('\n').map(|(at, _)| at);
        let start = match first {
            0 | 1 => 0,
            first => match ends.nth(first as usize - 2) {
                Some(at) => at + 1,
                None => return String::new(),
            },
        };
        let end = ends.nth(last.saturating_sub(first) as usize);
        let lines = &text[start..end.unwrap_or(text.len())];
        lines.strip_suffix('\r').unwrap_or(lines).to_owned()
    }
}
