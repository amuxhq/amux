//! A file off an agent's host, as the page every client shows it on.

use serde::Serialize;

use ui_format::{CodeScope, FileLink, Markdown};

use crate::{FileCrumb, Folders};

/// A file as it was when it was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FilePage {
    /// Where it really is on its host, absolute, with links followed.
    pub path: String,
    /// The last part of `path`.
    pub name: String,
    /// The path a message names it by: from the top of its repository, else
    /// `path`.
    pub place: String,
    /// The folders to it and its own name, from the top of its repository,
    /// its device's home or the disk.
    pub crumbs: Vec<FileCrumb>,
    /// How long the whole file is, in bytes.
    pub size: u64,
    /// The file is longer than what was read: `body` is its start.
    pub cut: bool,
    /// The lines the link named, which the page opens on.
    #[uniffi(default = None)]
    pub line: Option<u32>,
    #[uniffi(default = None)]
    pub last_line: Option<u32>,
    /// Where its lines sit in the code, for a page to say what is read.
    pub scopes: Vec<CodeScope>,
    pub body: FileBody,
}

/// What a page draws of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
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

/// What the start of a file says a page can draw of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawnAs {
    Picture,
    Text,
    Nothing,
}

/// What a page draws a file starting with `bytes` as, before the rest of it
/// is read.
pub fn drawn_as(bytes: &[u8]) -> DrawnAs {
    match attachments::native_image(bytes) {
        Some(_) => DrawnAs::Picture,
        None if bytes.contains(&0) => DrawnAs::Nothing,
        None => DrawnAs::Text,
    }
}

/// The page for what `link` named: what its host said of the file, and the
/// bytes read of it. `folders` is what is known of where it is.
pub fn file_page(
    link: &FileLink,
    read: wire::FileHead,
    bytes: Vec<u8>,
    cut: bool,
    folders: &Folders,
) -> FilePage {
    let name = folders.name(&read.path);
    let repository = read.repository.as_deref();
    // A message and a review name files from the top of the agent's
    // repository; one outside it has only its whole path.
    let top = folders.repository.as_deref().or(repository);
    let place = top
        .and_then(|top| crate::files::tree::below(top, &read.path))
        .unwrap_or_else(|| read.path.clone());
    let crumbs = folders.crumbs(&read.path, repository);
    let body = match attachments::native_image(&bytes) {
        Some(_) if cut => FileBody::Other,
        Some(mime) => FileBody::Image {
            mime: mime.to_owned(),
            bytes,
        },
        None => match file_text(bytes, cut) {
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
        place,
        crumbs,
        scopes: Vec::new(),
        size: read.size,
        cut,
        line: link.line,
        last_line: link.last_line,
        body,
    }
}

/// `bytes` as text, or None when they are something else. A cut can fall
/// inside a character, which goes with the rest of the file.
pub fn file_text(mut bytes: Vec<u8>, cut: bool) -> Option<String> {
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

/// Whether a file called this is prose, drawn as a reply is.
pub fn is_prose(name: &str) -> bool {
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
        let read = wire::FileHead {
            path: path.to_owned(),
            size: size as u64,
            ..wire::FileHead::default()
        };
        let cut = size > bytes.len();
        file_page(
            &FileLink::whole(path),
            read,
            bytes.to_vec(),
            cut,
            &Folders::default(),
        )
        .body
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
        let read = wire::FileHead {
            path: "C:\\app\\src\\main.rs".into(),
            size: 9,
            ..wire::FileHead::default()
        };
        let page = file_page(&link, read, b"a\nb".to_vec(), true, &Folders::default());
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
            let [ui_format::ProseBlock::Paragraph { text }] = &markdown.blocks[..] else {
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
