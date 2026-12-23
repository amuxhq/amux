//! Text with attachments at their positions, for rows and the composer.

use attachments::{PLACEHOLDER, sent_review};
use serde::{Deserialize, Serialize};
use wire::{Attachment, BlobRef};

use crate::markdown::Markdown;
use crate::terminal::TerminalCard;
use crate::text::without_direction_controls;

/// A run of text or one attachment, in reading order. Each placeholder in
/// the text is the next attachment, so attachments keep their positions.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Enum)]
#[expect(
    clippy::large_enum_variant,
    reason = "a message has few, and each is drawn once"
)]
pub enum Segment {
    Text(String),
    Attachment(AttachmentView),
}

/// A row's words read as markdown, or one attachment, in reading order:
/// [`Segment`]s as a chat row carries them, parsed once for every client.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Enum)]
pub enum ProsePart {
    Text(Markdown),
    Attachment(AttachmentView),
}

impl ProsePart {
    /// The words as written, or None for an attachment.
    pub fn source(&self) -> Option<&str> {
        match self {
            ProsePart::Text(markdown) => Some(&markdown.source),
            ProsePart::Attachment(_) => None,
        }
    }
}

/// `segments` with their words parsed. `streaming` is for a message still
/// being written, whose last words are the ones still arriving.
pub fn prose_parts(segments: Vec<Segment>, streaming: bool) -> Vec<ProsePart> {
    let last = segments.len().saturating_sub(1);
    segments
        .into_iter()
        .enumerate()
        .map(|(at, segment)| match segment {
            Segment::Text(text) => ProsePart::Text(Markdown::parse(&text, streaming && at == last)),
            Segment::Attachment(view) => ProsePart::Attachment(view),
        })
        .collect()
}

/// What a chip or placeholder shows before any bytes arrive: the
/// reference's name, type and size.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Enum)]
pub enum AttachmentView {
    Image(BlobRef),
    /// A file that holds a video. Its type always starts `video/`, whatever
    /// the host that stored it knew of it.
    Video(BlobRef),
    File(BlobRef),
    /// Pasted text: its name, its length in lines, and the text itself,
    /// which a sent message shows in place of the chip.
    Text {
        name: String,
        lines: u32,
        text: String,
    },
    /// A review sent into the chat: the comments it sent, the review and
    /// the input it was sent in, and the text the agent read, which is what
    /// opening it shows when no round of the review was closed by that
    /// input, or the agent's host no longer has it.
    SentReview {
        comments: u32,
        review: SentReviewRef,
        text: String,
    },
    /// Comments on a web page: the page's title, or its address when it
    /// has none, the comment count, and the screenshots of the regions the
    /// comments were made on.
    Page {
        title: String,
        comments: u32,
        images: Vec<BlobRef>,
    },
    /// A terminal's output, drawn as a card.
    Terminal(TerminalCard),
    Empty,
}

impl AttachmentView {
    /// The attachment as a chip shows it, held by the input `input_id`
    /// (empty for one not yet sent). Its name is drawn without direction
    /// controls, which would make `invoice\u{202E}fdp.exe` read as a PDF.
    pub fn of(attachment: &Attachment, input_id: &[u8]) -> AttachmentView {
        use wire::attachment::Of;
        let named = |blob: &BlobRef| BlobRef {
            name: without_direction_controls(&blob.name),
            ..blob.clone()
        };
        let capture = || attachment.terminal_capture.clone();
        match &attachment.of {
            Some(Of::File(blob)) if let Some(capture) = capture() => AttachmentView::Terminal(
                TerminalCard::of(capture, &blob.name, None, Some(named(blob))),
            ),
            Some(Of::Text(text)) if let Some(capture) = capture() => AttachmentView::Terminal(
                TerminalCard::of(capture, &text.name, Some(text.text.clone()), None),
            ),
            Some(Of::Image(blob)) => AttachmentView::Image(named(blob)),
            Some(Of::File(blob)) => {
                let blob = named(blob);
                match attachments::video_type(&blob.name, &blob.mime) {
                    Some(mime) => AttachmentView::Video(BlobRef { mime, ..blob }),
                    None => AttachmentView::File(blob),
                }
            }
            Some(Of::Text(text)) if let Some(sent) = sent_review::entry(attachment) => {
                AttachmentView::SentReview {
                    comments: sent.comments.len() as u32,
                    review: SentReviewRef {
                        review_id: wire::ByteKey(sent.review_id),
                        round: sent.round,
                        input_id: wire::ByteKey(input_id.to_vec()),
                    },
                    text: text.text.clone(),
                }
            }
            Some(Of::Text(text)) => AttachmentView::Text {
                name: without_direction_controls(&text.name),
                lines: text.text.lines().count() as u32,
                text: text.text.clone(),
            },
            Some(Of::Page(page)) => AttachmentView::Page {
                title: without_direction_controls(if page.title.is_empty() {
                    &page.url
                } else {
                    &page.title
                }),
                comments: page.comments.len() as u32,
                images: page
                    .comments
                    .iter()
                    .filter_map(|comment| comment.image.as_ref().map(named))
                    .collect(),
            },
            None => AttachmentView::Empty,
        }
    }
}

/// The review a sent review's attachment names, for opening its round.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SentReviewRef {
    pub review_id: wire::ByteKey,
    /// The round the sending client expected it to be, shown while the
    /// round is read; the agent's host numbers rounds as the agent takes
    /// the messages.
    pub round: u32,
    /// The input the message holding it was: the round this message closed
    /// is the one the host recorded with this input, and a message that
    /// closed none names none.
    pub input_id: wire::ByteKey,
}

/// The largest image or video a client downloads by itself to draw its
/// thumbnail. A chat full of big ones should not spend someone's mobile data before
/// they ask; a larger one stays a chip until it is opened. The phone keeps
/// this number too, in `Thumbnail.sizeLimit`.
pub const THUMBNAIL_SIZE_LIMIT: u64 = 16 * 1024 * 1024;

/// Splits text at its placeholders, the text of the input `input_id`
/// (empty for one not yet sent). A placeholder with no attachment left is
/// dropped; attachments with no placeholder follow the text.
pub fn segments(text: &str, attachments: &[Attachment], input_id: &[u8]) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut attachments = attachments.iter();
    for (index, prose) in text.split(PLACEHOLDER).enumerate() {
        if index > 0
            && let Some(attachment) = attachments.next()
        {
            out.push(Segment::Attachment(AttachmentView::of(
                attachment, input_id,
            )));
        }
        if !prose.is_empty() {
            out.push(Segment::Text(prose.to_owned()));
        }
    }
    out.extend(
        attachments.map(|attachment| Segment::Attachment(AttachmentView::of(attachment, input_id))),
    );
    out
}
