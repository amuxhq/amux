//! A file off an agent's host, as the page every client shows it on.

use serde::{Deserialize, Serialize};

use crate::{FileLink, Markdown};

/// A file as it was when it was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct FilePage {
    /// Where it really is on its host, absolute, with links followed.
    pub path: String,
    /// The last part of `path`.
    pub name: String,
    /// How long the whole file is, in bytes.
    pub size: u64,
    /// The file is longer than what was read: `body` is its start.
    pub cut: bool,
    /// The lines the link named, which the page opens on.
    #[uniffi(default = None)]
    pub line: Option<u32>,
    #[uniffi(default = None)]
    pub last_line: Option<u32>,
    pub body: FileBody,
}

/// What a page draws of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum FileBody {
    /// Lines of text, which a client colours by the path.
    Text { text: String },
    /// Prose, drawn as a reply is; its source is the text itself.
    Prose { markdown: Markdown },
    /// A picture every client can draw.
    Image { mime: String, bytes: Vec<u8> },
    /// Nothing amux draws: an archive, a program, or a picture that was cut.
    Other,
}

/// The page for what `link` named and its host answered with.
pub fn file_page(link: &FileLink, read: wire::ReadFileResponse) -> FilePage {
    let cut = read.size > read.bytes.len() as u64;
    let name = read
        .path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_owned();
    let body = match attachments::native_image(&read.bytes) {
        Some(_) if cut => FileBody::Other,
        Some(mime) => FileBody::Image {
            mime: mime.to_owned(),
            bytes: read.bytes,
        },
        None => match text(read.bytes, cut) {
            None => FileBody::Other,
            Some(text) if is_prose(&name) => FileBody::Prose {
                markdown: Markdown::of_file(&text, &read.path),
            },
            Some(text) => FileBody::Text { text },
        },
    };
    FilePage {
        path: read.path,
        name,
        size: read.size,
        cut,
        line: link.line,
        last_line: link.last_line,
        body,
    }
}

/// `bytes` as text, or None when they are something else. A cut can fall
/// inside a character, which goes with the rest of the file.
fn text(mut bytes: Vec<u8>, cut: bool) -> Option<String> {
    if bytes.contains(&0) {
        return None;
    }
    if let Err(error) = std::str::from_utf8(&bytes) {
        if !cut || error.error_len().is_some() {
            return None;
        }
        bytes.truncate(error.valid_up_to());
    }
    String::from_utf8(bytes).ok()
}

fn is_prose(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        ["md", "markdown"]
            .iter()
            .any(|prose| extension.eq_ignore_ascii_case(prose))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(path: &str, bytes: &[u8], size: usize) -> FileBody {
        let read = wire::ReadFileResponse {
            path: path.to_owned(),
            bytes: bytes.to_vec(),
            size: size as u64,
        };
        file_page(&FileLink::whole(path), read).body
    }

    fn written(text: &str) -> FileBody {
        FileBody::Text { text: text.into() }
    }

    #[test]
    fn a_page_says_where_the_file_is_and_the_lines_named() {
        let link = FileLink {
            line: Some(2),
            ..FileLink::whole("src/main.rs")
        };
        let read = wire::ReadFileResponse {
            path: "C:\\app\\src\\main.rs".into(),
            bytes: b"a\nb".to_vec(),
            size: 9,
        };
        let page = file_page(&link, read);
        assert_eq!(page.name, "main.rs");
        assert_eq!((page.line, page.cut, page.size), (Some(2), true, 9));
    }

    #[test]
    fn a_file_is_drawn_by_what_it_holds() {
        assert_eq!(body("/a.rs", b"fn a", 4), written("fn a"));
        assert_eq!(body("/empty", b"", 0), written(""));
        assert_eq!(
            body("/A.MD", b"# Hi", 4),
            FileBody::Prose {
                markdown: Markdown::parse("# Hi", false)
            }
        );
        let png = b"\x89PNG\r\n\x1a\nrest";
        assert!(matches!(
            body("/a.txt", png, png.len()),
            FileBody::Image { mime, .. } if mime == "image/png"
        ));
        assert_eq!(body("/a.png", png, 99), FileBody::Other, "a cut picture");
        assert_eq!(body("/a.zip", b"PK\x03\x04\0", 5), FileBody::Other);
        assert_eq!(body("/a.txt", b"caf\xe9!", 5), FileBody::Other);
    }

    #[test]
    fn a_link_is_from_the_files_folder_and_a_path_in_code_from_the_agents() {
        let opens = |path: &str, text: &str| -> Vec<String> {
            let FileBody::Prose { markdown } = body(path, text.as_bytes(), text.len()) else {
                panic!("{path} is prose");
            };
            let [crate::ProseBlock::Paragraph { text }] = &markdown.blocks[..] else {
                panic!("one paragraph: {:?}", markdown.blocks);
            };
            text.iter()
                .filter_map(|run| run.file.as_ref().map(|file| file.path.clone()))
                .collect()
        };
        assert_eq!(
            opens(
                "/app/docs/README.md",
                "[wire](WIRE.md), [`up`](../a.rs), `src/main.rs` and [etc](/etc/a.conf)"
            ),
            [
                "/app/docs/WIRE.md",
                "/app/docs/../a.rs",
                "src/main.rs",
                "/etc/a.conf"
            ]
        );
        assert_eq!(
            opens("/README.md", "[wire](docs/WIRE.md)"),
            ["/docs/WIRE.md"]
        );
        assert_eq!(opens("C:\\app\\README.md", "[a](a.md)"), ["C:\\app\\a.md"]);
    }

    #[test]
    fn a_character_the_cut_split_is_left_out() {
        assert_eq!(body("/a.txt", b"caf\xc3", 9), written("caf"));
        assert_eq!(body("/a.txt", b"caf\xc3", 4), FileBody::Other, "whole");
    }
}
