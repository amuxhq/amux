//! Hosting an agent that speaks the Agent Client Protocol: JSON-RPC over
//! the program's stdin and stdout, on every platform. The agent process
//! sends `initialize` and fills a prompt's attachments from the agent's
//! blob folder; the interpreter decides and writes everything else. The
//! process itself is started by the provider module, the way Claude's is.
//!
//! amux offers the agent no files and no terminals, so the agent does its
//! own I/O; it does offer elicitation forms and links, which the
//! interpreter turns into asks.

use std::io;
use std::path::Path;

use acp_protocol::client::{InitializeRequest, PROTOCOL_VERSION};
use acp_protocol::content::{
    BlobResourceContents, EmbeddedResource, EmbeddedResourceResource, ImageContent,
    TextResourceContents,
};
use acp_protocol::session::{ClientCapabilities, ElicitationCapabilities, Implementation};
use acp_protocol::{ClientMessage, ClientRequest, ContentBlock, Empty, Extra, RequestId};
use base64::Engine as _;
use interpret::acp::Takes;
use wire::Attachment;

/// The `initialize` request under `id`: ACP's version, amux by name, and
/// forms and links as the only things amux does for the agent.
pub fn initialize(id: &str) -> Vec<u8> {
    let request = InitializeRequest {
        protocol_version: PROTOCOL_VERSION,
        client_capabilities: Some(ClientCapabilities {
            elicitation: Some(Some(ElicitationCapabilities {
                form: Some(Some(Empty::default())),
                url: Some(Some(Empty::default())),
                ..Default::default()
            })),
            ..Default::default()
        }),
        client_info: Some(Some(Implementation {
            name: "amux".to_owned(),
            title: Some(Some("amux".to_owned())),
            version: crate::VERSION.to_owned(),
            meta: None,
            extra: Extra::new(),
        })),
        meta: None,
        extra: Extra::new(),
    };
    acp_protocol::encode(&ClientMessage::request(
        RequestId::String(id.to_owned()),
        ClientRequest::Initialize(request),
    ))
}

/// A `session/prompt` request with its attachments put into its prompt.
/// The text carries each attachment's element at its place, which names
/// the file where the agent can open it itself; after the element come the
/// attachment's contents where the agent takes them: an image's bytes as
/// an image block, a file's as an embedded resource. What the agent does
/// not take reaches it as the element alone.
pub fn prompt_with_attachments(
    request: &[u8],
    attachments: &[Attachment],
    blobs: &Path,
    takes: Takes,
) -> io::Result<Vec<u8>> {
    let mut message = acp_protocol::decode_client(request)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let ClientMessage::Request {
        request: ClientRequest::SessionPrompt(prompt),
        ..
    } = &mut message
    else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "an ACP prompt effect that is not a session/prompt request",
        ));
    };
    let text: String = prompt
        .prompt
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) => Some(text.text.as_str()),
            _ => None,
        })
        .collect();
    prompt.prompt = blocks(&text, attachments, blobs, takes);
    Ok(acp_protocol::encode(&message))
}

fn blocks(text: &str, attachments: &[Attachment], blobs: &Path, takes: Takes) -> Vec<ContentBlock> {
    use attachments::Piece;
    use wire::attachment::Of;

    let positioned = attachments::Positioned {
        text: text.to_owned(),
        attachments: attachments.to_vec(),
    };
    let mut blocks = Vec::new();
    let mut prose = String::new();
    let flush = |prose: &mut String, blocks: &mut Vec<ContentBlock>| {
        if !prose.is_empty() {
            blocks.push(ContentBlock::text(std::mem::take(prose)));
        }
    };
    for piece in attachments::pieces(&positioned, blobs) {
        let (element, attachment) = match piece {
            Piece::Text(text) => {
                prose.push_str(text);
                continue;
            }
            Piece::Element {
                element,
                attachment,
                ..
            } => (element, attachment),
        };
        prose.push_str(&element);
        let mut sent_as_image = false;
        if takes.images {
            for image in attachments::images(attachment) {
                let Some(block) = image_block(&blobs.join(interpret::to_hex(&image.hash))) else {
                    continue;
                };
                flush(&mut prose, &mut blocks);
                blocks.push(block);
                sent_as_image = matches!(attachment.of, Some(Of::Image(_)));
            }
        }
        // A file, or an image the agent cannot see as one (an SVG, say),
        // embedded where the agent takes it.
        let file = match &attachment.of {
            Some(Of::File(blob)) => Some(blob),
            Some(Of::Image(blob)) if !sent_as_image => Some(blob),
            _ => None,
        };
        if takes.embedded
            && let Some(blob) = file
            && let Some(block) =
                resource_block(&blobs.join(interpret::to_hex(&blob.hash)), &blob.mime)
        {
            flush(&mut prose, &mut blocks);
            blocks.push(block);
        }
    }
    flush(&mut prose, &mut blocks);
    blocks
}

/// An image block for the file at `path`, for bytes that are an image
/// every model reads (the agents' own image recordings sent PNG); None for
/// anything else, which goes as its element.
fn image_block(path: &Path) -> Option<ContentBlock> {
    let bytes = std::fs::read(path).ok()?;
    let mime = attachments::native_image(&bytes)?;
    Some(ContentBlock::Image(ImageContent {
        annotations: None,
        data: base64::engine::general_purpose::STANDARD.encode(&bytes),
        mime_type: mime.to_owned(),
        uri: None,
        meta: None,
        extra: Extra::new(),
    }))
}

/// A file's contents as an embedded resource, named by its path: text
/// where it is UTF-8, else its bytes.
fn resource_block(path: &Path, mime: &str) -> Option<ContentBlock> {
    let bytes = std::fs::read(path).ok()?;
    let uri = file_uri(path)?;
    let mime_type = (!mime.is_empty()).then(|| Some(mime.to_owned()));
    let resource = match String::from_utf8(bytes) {
        Ok(text) => EmbeddedResourceResource::Text(TextResourceContents {
            mime_type,
            text,
            uri,
            meta: None,
            extra: Extra::new(),
        }),
        Err(bytes) => EmbeddedResourceResource::Blob(BlobResourceContents {
            blob: base64::engine::general_purpose::STANDARD.encode(bytes.as_bytes()),
            mime_type,
            uri,
            meta: None,
            extra: Extra::new(),
        }),
    };
    Some(ContentBlock::Resource(EmbeddedResource {
        annotations: None,
        resource,
        meta: None,
        extra: Extra::new(),
    }))
}

/// A `file:` URL for a path: percent-encoded, so a space, `#` or `%` in a
/// folder's name is not read as the URL's own, and with Windows' drive and
/// separators written as URLs write them. None for a path that cannot be
/// made absolute.
fn file_uri(path: &Path) -> Option<String> {
    let path = std::path::absolute(path).ok()?;
    url::Url::from_file_path(&path).ok().map(String::from)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use interpret::acp::Takes;

    fn blob(hash: u8, name: &str, mime: &str) -> wire::BlobRef {
        wire::BlobRef {
            hash: vec![hash; 32],
            name: name.into(),
            mime: mime.into(),
            size: 3,
            ..Default::default()
        }
    }

    fn prompt(text: &str) -> Vec<u8> {
        acp_protocol::encode(&acp_protocol::ClientMessage::request(
            acp_protocol::RequestId::String("amux-prompt-01".into()),
            acp_protocol::ClientRequest::SessionPrompt(acp_protocol::client::PromptRequest {
                session_id: "s1".into(),
                prompt: vec![acp_protocol::ContentBlock::text(text)],
                meta: None,
                extra: Default::default(),
            }),
        ))
    }

    fn written(request: &[u8]) -> Vec<serde_json::Value> {
        let line: serde_json::Value = serde_json::from_slice(request).unwrap();
        line["params"]["prompt"].as_array().unwrap().clone()
    }

    /// An image goes as its element and then its bytes, the way the
    /// agents' own image recordings sent one (`agy-image`); a file goes as
    /// its element and then its contents, embedded and named by its path.
    #[test]
    fn an_image_and_a_file_go_as_blocks_after_their_elements() {
        let blobs = tempfile::tempdir().unwrap();
        std::fs::write(blobs.path().join("ab".repeat(32)), b"\x89PNG\r\n\x1a\nrest").unwrap();
        std::fs::write(blobs.path().join("cd".repeat(32)), "kiwi\n").unwrap();
        let attachments = [
            wire::Attachment {
                of: Some(wire::attachment::Of::Image(blob(
                    0xab,
                    "red.png",
                    "image/png",
                ))),
                ..Default::default()
            },
            wire::Attachment {
                of: Some(wire::attachment::Of::File(blob(
                    0xcd,
                    "notes.txt",
                    "text/plain",
                ))),
                ..Default::default()
            },
        ];
        let text = format!(
            "look {} and {} please",
            attachments::PLACEHOLDER,
            attachments::PLACEHOLDER
        );
        let takes = Takes {
            images: true,
            embedded: true,
        };
        let request =
            super::prompt_with_attachments(&prompt(&text), &attachments, blobs.path(), takes)
                .unwrap();
        let blocks = written(&request);
        let kinds: Vec<&str> = blocks
            .iter()
            .map(|block| block["type"].as_str().unwrap())
            .collect();
        assert_eq!(
            kinds,
            ["text", "image", "text", "resource", "text"],
            "{blocks:?}"
        );
        assert!(
            blocks[0]["text"]
                .as_str()
                .unwrap()
                .starts_with("look <amux-attachment kind=\"image\"")
        );
        assert_eq!(blocks[1]["mimeType"], "image/png");
        assert_eq!(blocks[3]["resource"]["text"], "kiwi\n");
        assert_eq!(blocks[3]["resource"]["mimeType"], "text/plain");
        let path = blobs.path().join("cd".repeat(32));
        assert_eq!(
            blocks[3]["resource"]["uri"].as_str(),
            super::file_uri(&path).as_deref(),
            "{blocks:?}"
        );
        assert_eq!(blocks[4]["text"], " please");
        // What goes is a request the protocol crate reads back whole.
        acp_protocol::strict_client(&request).unwrap();
    }

    /// An agent that takes neither images nor embedded files gets the
    /// elements alone, which name where each file is for it to open.
    #[test]
    fn an_agent_that_takes_neither_reads_the_elements() {
        let blobs = tempfile::tempdir().unwrap();
        std::fs::write(blobs.path().join("ab".repeat(32)), b"\x89PNG\r\n\x1a\nrest").unwrap();
        std::fs::write(blobs.path().join("cd".repeat(32)), "kiwi\n").unwrap();
        let attachments = [
            wire::Attachment {
                of: Some(wire::attachment::Of::Image(blob(
                    0xab,
                    "red.png",
                    "image/png",
                ))),
                ..Default::default()
            },
            wire::Attachment {
                of: Some(wire::attachment::Of::File(blob(
                    0xcd,
                    "notes.txt",
                    "text/plain",
                ))),
                ..Default::default()
            },
        ];
        let text = format!("{}{}", attachments::PLACEHOLDER, attachments::PLACEHOLDER);
        let request = super::prompt_with_attachments(
            &prompt(&text),
            &attachments,
            blobs.path(),
            Takes::default(),
        )
        .unwrap();
        let blocks = written(&request);
        assert_eq!(blocks.len(), 1, "{blocks:?}");
        let text = blocks[0]["text"].as_str().unwrap();
        assert!(
            text.contains(&blobs.path().join("cd".repeat(32)).display().to_string()),
            "{text}"
        );
    }

    /// A file's URL percent-encodes what a URL would read as its own: a
    /// space, a `#` that would start a fragment, and a `%` itself.
    #[test]
    fn a_files_url_is_percent_encoded() {
        let (path, url) = if cfg!(windows) {
            (
                r"C:\Users\a b#c%d\notes.txt",
                "file:///C:/Users/a%20b%23c%25d/notes.txt",
            )
        } else {
            (
                "/tmp/a b#c%d/notes.txt",
                "file:///tmp/a%20b%23c%25d/notes.txt",
            )
        };
        assert_eq!(super::file_uri(Path::new(path)).as_deref(), Some(url));
    }

    /// An SVG is no image a model reads: it goes as a file, embedded.
    #[test]
    fn an_image_no_model_reads_goes_as_a_file() {
        let blobs = tempfile::tempdir().unwrap();
        std::fs::write(blobs.path().join("ab".repeat(32)), "<svg/>").unwrap();
        let attachments = [wire::Attachment {
            of: Some(wire::attachment::Of::Image(blob(
                0xab,
                "logo.svg",
                "image/svg+xml",
            ))),
            ..Default::default()
        }];
        let request = super::prompt_with_attachments(
            &prompt(&attachments::PLACEHOLDER.to_string()),
            &attachments,
            blobs.path(),
            Takes {
                images: true,
                embedded: true,
            },
        )
        .unwrap();
        let kinds: Vec<String> = written(&request)
            .iter()
            .map(|block| block["type"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(kinds, ["text", "resource"]);
    }
}
