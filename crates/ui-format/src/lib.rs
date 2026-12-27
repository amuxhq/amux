//! Feature-free formatting values shared across all amux clients:
//! parsed prose, syntax-highlighted code lines and patch hunks, changed-word
//! ranges, file links, terminal cells, message segments, draft markdown runs,
//! in-file search hits, code scopes and filename sanitisation.
//!
//! Nothing here knows about sessions, fleets, accounts or any app feature.

uniffi::setup_scaffolding!("amux_ui_format");

pub mod changed_words;
pub mod code;
pub mod draft;
pub mod file_link;
pub mod find;
pub mod markdown;
pub mod saved_file;
pub mod scopes;
pub mod segments;
pub mod terminal;
pub mod text;

/// The character that marks an attachment's place in text.
pub use attachments::PLACEHOLDER;
pub use attachments::sent_review;
pub use changed_words::*;
pub use code::{
    CodeRun, HighlightedCode, HunkStart, LineKind, PatchHunk, PatchLine, TokenKind, line_hash,
};
pub use draft::{
    DraftInk, DraftRun, PASTE_CHARS, PASTE_LINES, draft_inks, draft_runs, pastes_as_attachment,
    quote_block, quoted,
};
pub use file_link::{FileLink, file_path};
pub use find::{
    FoundInFile, FoundName, FoundPlace, FoundRun, MOST_NAMES, Names, find_in_text, found_line,
};
pub use markdown::{
    GALLERY, InlineRun, Markdown, ProseBlock, ProseItem, TableAlign, gallery, inline_runs,
    runs_text,
};
pub use preview::{
    acp_command, acp_subject, plain_words, said_line, web_subject, without_direction_controls,
};
pub use saved_file::saved_file_name;
pub use scopes::{CodeScope, code_scopes, scope_at};
pub use segments::{
    AttachmentView, ProsePart, Segment, SentReviewRef, THUMBNAIL_SIZE_LIMIT, prose_parts, segments,
};
pub use terminal::{TerminalCard, TerminalInk, TerminalSpan, TerminalUnderlineStyle, stopped};
pub use text::{terminal_line, terminal_text, within};
