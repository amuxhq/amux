//! Starting an agent with its first message, as every client does it.
//!
//! A first message of words alone goes with the create, so the agent and
//! its first prompt arrive together and nothing can come between them. One
//! that carries files cannot: an agent's files are stored in its own
//! directory, which exists only once the create has answered. So the agent
//! is made first, then its files are stored, then the message is sent.
//!
//! Whatever of the message did not plainly reach the agent is kept as the
//! agent's draft with this machine's daemon before the start returns, so a
//! chat opened on it afterwards finds the message in its composer, whether
//! or not the screen that started it is still there.

use client::RpcError;
use ui_state::Refusal;
use wire::{Agent, Attachment, BlobRef, CreateAgentRequest, ErrorCode, SendInputResponse};

use crate::{Fleet, inputs};

/// A file put into a first message, held by the client until the agent
/// exists to store it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldFile {
    pub blob: BlobRef,
    pub bytes: Vec<u8>,
}

/// An agent's first message: its words, each attachment marked among them
/// by [`ui_view::PLACEHOLDER`], and the bytes of those not stored yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FirstMessage {
    /// The id the message goes under, chosen by the caller so a chat can
    /// draw it before the agent exists; empty, a fresh one.
    pub input_id: Vec<u8>,
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub files: Vec<HeldFile>,
}

impl FirstMessage {
    fn is_blank(&self) -> bool {
        self.text.trim().is_empty() && self.attachments.is_empty()
    }
}

/// Why a first message did not plainly reach its agent, which runs anyway.
/// What was not sent waits in the agent's composer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FirstTrouble {
    /// A file could not be stored, so the message waits without it.
    NotStored { name: String, why: String },
    /// The agent or its host refused the message.
    Rejected(Refusal),
    /// The reply was lost: the message may have reached the agent.
    NotConfirmed,
    /// The message did not reach the agent.
    Failed(String),
}

/// An agent started, and what kept its first message from going, if
/// anything did.
#[derive(Clone, Debug)]
pub struct Started {
    pub agent: Agent,
    pub trouble: Option<FirstTrouble>,
}

impl Fleet {
    /// Creates an agent on `host` from `request` with `first` as its first
    /// message. Fails only when the agent was not made; once it is, what
    /// goes wrong with the message is in [`Started::trouble`], and the
    /// message, less any file that was not stored, is kept as the agent's
    /// draft.
    pub async fn start(
        &self,
        host: &[u8],
        mut request: CreateAgentRequest,
        first: FirstMessage,
    ) -> Result<Started, RpcError> {
        let client = self.client();
        let mut first = first;
        if first.input_id.is_empty() {
            first.input_id = inputs::input_id();
        }
        if first.files.is_empty() {
            if !first.is_blank() {
                request.initial_prompt = Some(wire::PromptSubmission {
                    input_id: first.input_id.clone(),
                    ..inputs::submission(&first.text, first.attachments)
                });
            }
            let agent = client.host(host).agents().create(request).await?;
            return Ok(Started {
                agent,
                trouble: None,
            });
        }
        let agent = client.host(host).agents().create(request).await?;
        let trouble = self.first_message(&agent, first).await;
        Ok(Started { agent, trouble })
    }

    /// Stores the first message's files with the agent and sends it; what
    /// did not go is kept as its draft.
    async fn first_message(&self, agent: &Agent, first: FirstMessage) -> Option<FirstTrouble> {
        let client = self.client();
        let mut failed: Vec<(Vec<u8>, String, String)> = Vec::new();
        for file in first.files {
            let (hash, name) = (file.blob.hash.clone(), file.blob.name.clone());
            let stored = client
                .agent(agent)
                .put_blob(&file.blob.name, &file.blob.mime, file.bytes)
                .await;
            if let Err(error) = stored {
                failed.push((hash, name, error.to_string()));
            }
        }
        let key = ui_state::agent_key(agent);
        if let Some((_, name, why)) = failed.first() {
            let hashes: Vec<&[u8]> = failed.iter().map(|(hash, ..)| hash.as_slice()).collect();
            let kept = without_files(&first.text, first.attachments, &hashes);
            self.keep_draft(&key, kept);
            return Some(FirstTrouble::NotStored {
                name: name.clone(),
                why: why.clone(),
            });
        }
        let kept = wire::Draft {
            text: first.text.clone(),
            attachments: first.attachments.clone(),
        };
        let trouble = match inputs::prompt(agent.kind(), &first.text, first.attachments) {
            Some(mut input) => {
                input.input_id = first.input_id;
                trouble(client.agent(agent).send_input(input).await)
            }
            None => Some(FirstTrouble::Rejected(Refusal::of(
                wire::Refusal::Unsupported,
            ))),
        };
        if trouble.is_some() {
            self.keep_draft(&key, kept);
        }
        trouble
    }
}

/// What kept a sent first message from plainly landing, if anything. A
/// reply lost on the way may mean it arrived.
fn trouble(outcome: Result<SendInputResponse, RpcError>) -> Option<FirstTrouble> {
    match outcome {
        Ok(reply) => match reply.of {
            Some(wire::send_input_response::Of::Accepted(_)) => None,
            Some(wire::send_input_response::Of::Rejected(rejected)) => {
                Some(FirstTrouble::Rejected(ui_state::refusal(&rejected)))
            }
            None => Some(FirstTrouble::NotConfirmed),
        },
        Err(RpcError::Transport(_)) => Some(FirstTrouble::NotConfirmed),
        Err(error) if error.code() == Some(ErrorCode::Aborted) => Some(FirstTrouble::NotConfirmed),
        Err(error) => Some(FirstTrouble::Failed(error.to_string())),
    }
}

/// A draft less the attachments holding one of `hashes`, each with its
/// place in the text.
fn without_files(text: &str, attachments: Vec<Attachment>, hashes: &[&[u8]]) -> wire::Draft {
    let mut remaining = attachments.into_iter();
    let mut draft = wire::Draft::default();
    for c in text.chars() {
        if c != ui_view::PLACEHOLDER {
            draft.text.push(c);
            continue;
        }
        let Some(attachment) = remaining.next() else {
            continue;
        };
        let lost = matches!(
            &attachment.of,
            Some(wire::attachment::Of::Image(blob) | wire::attachment::Of::File(blob))
                if hashes.contains(&blob.hash.as_slice())
        );
        if !lost {
            draft.text.push(c);
            draft.attachments.push(attachment);
        }
    }
    draft
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_message_is_kept_unless_the_agent_accepted_it() {
        use wire::send_input_response::Of;

        let reply = |of| Ok(SendInputResponse { of: Some(of) });
        assert_eq!(trouble(reply(Of::Accepted(Default::default()))), None);
        let refused = trouble(reply(Of::Rejected(wire::Rejected {
            detail: Some("the agent has exited".into()),
            ..Default::default()
        })));
        assert!(
            matches!(&refused, Some(FirstTrouble::Rejected(refusal))
                if refusal.detail.as_deref() == Some("the agent has exited")),
            "{refused:?}"
        );
        assert_eq!(
            trouble(Err(RpcError::Transport("reset".into()))),
            Some(FirstTrouble::NotConfirmed)
        );
        assert_eq!(
            trouble(Ok(SendInputResponse { of: None })),
            Some(FirstTrouble::NotConfirmed)
        );
    }

    #[test]
    fn a_file_that_was_not_stored_leaves_the_draft_with_its_mark() {
        let blob = |hash: u8, name: &str| BlobRef {
            hash: vec![hash],
            name: name.into(),
            mime: "image/png".into(),
            ..Default::default()
        };
        let image = |hash, name| Attachment {
            of: Some(wire::attachment::Of::Image(blob(hash, name))),
            ..Default::default()
        };
        let p = ui_view::PLACEHOLDER;
        let draft = without_files(
            &format!("a{p}b{p}c"),
            vec![image(1, "kept.png"), image(2, "lost.png")],
            &[&[2]],
        );
        assert_eq!(draft.text, format!("a{p}bc"));
        assert_eq!(draft.attachments, vec![image(1, "kept.png")]);
    }
}
