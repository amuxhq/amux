use ui_format::ProsePart;
use ui_state::{Composer as Mode, InputId, SessionState};

use super::{Around, Composer, ComposerAct, Dictation, Notice, rules};
use crate::act::Gone;
use crate::asks::{AsksAct, AsksView};
use crate::kit::{ChatId, Given, Shared, Told};
use crate::message::{Chip, MessageAct};
use crate::sandboxes::{Sandboxes, SignedOut};
use crate::{
    Act, AwayReason, CommandMatch, ComposerWait, LimitReached, Offer, QueuedRow, ReviewChip,
    SentPrompt, Underway, Why,
};

/// How many commands are offered at once.
const COMMANDS: usize = 5;

/// The composer as every client draws it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ComposerView {
    /// What stands here, as the agent is: a field, or why there is none.
    pub mode: Mode,
    /// Why nothing sends yet, the words written being kept meanwhile: the
    /// agent's device out of reach and why, as the chat's problem says, or
    /// the chat reconnecting or catching up.
    pub wait: Option<ComposerWait>,
    pub activity: Option<ui_state::Activity>,
    pub sign_in: Option<crate::Notice>,
    /// The usage limit that stopped the last turn. The composer still
    /// sends.
    pub limit: Option<LimitReached>,
    /// Absent where there is nowhere to write. Where it is there, words
    /// picked elsewhere are taken in as a quote or a reference, and files
    /// as attachments; where it is absent, none of them are.
    pub field: Option<Given>,
    /// The files among the words, in order.
    pub chips: Vec<Chip>,
    /// Whether there are words or files: what a client shows in place of
    /// its prompt to write.
    pub blank: bool,
    pub send: Offer,
    /// For a client that takes Return while a file is being attached;
    /// disabled while it waits for one.
    pub send_once_attached: Offer,
    /// Starts an exited agent again with nothing to say.
    pub restart: Offer,
    /// Ends the turn under way, whatever is written meanwhile; in the chat of
    /// a subagent its parent runs, asks whether to stop the subagent.
    pub stop: Offer,
    /// For a client with one button for both.
    pub button: SendOrStop,
    /// With nothing written, writes the chat's last message again.
    pub recall: Offer,
    /// The agent's commands that match what is being written, and what is
    /// written once one is picked. None while the caret is away from the
    /// end: the person is changing what they wrote, not finishing a name.
    pub commands: Vec<CommandOffer>,
    /// What the core was last told by [`ComposerAct::CaretAway`].
    pub caret_away: bool,
    pub keys: ComposerKeys,
    /// The review comments that go with the next message.
    pub comments: Option<ReviewChip>,
    /// Messages the agent holds until its turn ends.
    pub queue: Shared<Vec<QueuedView>>,
    /// This client's messages on their way.
    pub underway: Shared<Vec<UnderwayView>>,
    pub dictation: Dictation,
    pub dictate: Offer,
    pub notice: Option<Notice>,
    pub put_away_notice: Offer,
    /// This device could not store what is written, so quitting now would
    /// lose it. It goes on trying.
    pub at_risk: bool,
}

/// What the lists are built from.
#[derive(Debug, PartialEq)]
pub(super) struct From {
    revision: u64,
    taking_back: Vec<InputId>,
    gone: Option<Gone>,
    restarting: bool,
}

/// What is built again only when the session says something, or a message is
/// taken back.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lists {
    queue: Shared<Vec<QueuedView>>,
    underway: Shared<Vec<UnderwayView>>,
    recalls: bool,
}

/// The one button of a composer.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SendOrStop {
    Send(Offer),
    /// Sends, for the agent to read once its turn has ended.
    Queue(Offer),
    /// The agent works and there is nothing to send.
    Stop(Offer),
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CommandOffer {
    pub command: crate::CommandView,
    /// The one the keys pick.
    pub lit: bool,
    pub pick: Offer,
}

/// What a keyboard's keys do while the message has them. One that is hidden
/// is the field's own.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ComposerKeys {
    pub up: Offer,
    pub down: Offer,
    pub tab: Offer,
    pub enter: Offer,
    pub escape: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QueuedView {
    pub row: QueuedRow,
    pub withdraw: Offer,
    pub send_now: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct UnderwayView {
    pub prompt: SentPrompt,
    /// Both only for one that may not have arrived, and none to send again
    /// where nothing can be sent.
    pub resend: Offer,
    pub discard: Offer,
}

impl ComposerView {
    /// Whether there is anything to send: words, files or review comments.
    pub fn has_message(&self) -> bool {
        !self.blank || self.comments.is_some()
    }
}

impl UnderwayView {
    pub fn words(&self) -> String {
        self.prompt
            .text
            .iter()
            .filter_map(ProsePart::source)
            .collect()
    }
}

impl Composer {
    /// That its agent is signed out, until it was signed in from here: then
    /// the message can be sent.
    fn sign_in(
        &self,
        chat: &ChatId,
        state: &SessionState,
        sandboxes: &Sandboxes,
        told: &Told,
    ) -> Option<crate::Notice> {
        if !self.takes_words(chat, told) {
            return None;
        }
        let out = crate::sign_in(state)?;
        if self.signed_in_after == Some(super::newest_turn(state)) {
            return None;
        }
        let said = [out.account.as_str(), out.message.as_str()];
        let out = SignedOut {
            profile: &chat.profile,
            program: &state.agent().provider,
            name: &out.provider_name,
            on: state.host(),
            fleet: told.fleet_so_far(&chat.profile),
            said: &said,
            hint: &out.hint,
            then: "send a message to try again",
        };
        Some(out.notice(sandboxes))
    }

    /// What its keys do while the agent asks something beside it. With
    /// nothing written they are the ask's; with words in it only Tab is, and
    /// turns to the ask.
    pub fn keys_beside(
        &self,
        chat: &ChatId,
        around: &Around,
        asks: &AsksView,
        keys: ComposerKeys,
    ) -> ComposerKeys {
        let of = |act| Offer::Ready(Act::Asks(chat.clone(), act));
        let ask = || asks.card.key.clone();
        let arrow = |back| {
            of(AsksAct::Arrow {
                ask: ask(),
                question: None,
                back,
            })
        };
        // Tab picks the command listed first.
        if keys.tab != Offer::Hidden {
            return keys;
        }
        let tab = of(AsksAct::TurnTo { ask: ask() });
        if self.has_message(around) {
            return ComposerKeys { tab, ..keys };
        }
        ComposerKeys {
            up: arrow(true),
            down: arrow(false),
            tab,
            enter: match &asks.by_return {
                Offer::Hidden => keys.enter,
                answers => answers.clone(),
            },
            escape: asks.by_escape.clone(),
        }
    }

    /// Absent until the chat's own agent is known.
    pub fn view(
        &self,
        chat: &ChatId,
        around: &Around,
        sandboxes: &Sandboxes,
        told: &Told,
    ) -> Option<ComposerView> {
        let session = told.session(chat)?;
        let state = session.state();
        let of = |act: ComposerAct| Act::Composer(chat.clone(), act);
        let mode = state.composer();
        let writes = self.takes_words(chat, told);
        let here = around.gone.is_none();
        let send = self
            .send_offer(chat, around, told)
            .map(|()| of(ComposerAct::Send));
        let from = From {
            revision: state.revision(),
            taking_back: self.taking_back(),
            gone: around.gone,
            restarting: self.restarting.is_some(),
        };
        let lists = self.lists.get(from, || Lists {
            queue: Shared::new(queue(state, &self.taking_back(), around.gone, &of)),
            underway: Shared::new(self.underway(state, &mode, around.gone, &of)),
            recalls: rules::last_message(state).is_some(),
        });
        let shown = crate::composer(state);
        let commands = if writes && !self.caret_away {
            self.commands(state, &of)
        } else {
            Vec::new()
        };
        let stop = match state.native() {
            _ if !here => Offer::Hidden,
            true => crate::card::stop_agent(chat, state),
            false if rules::turn_to_stop(state) => Offer::Ready(of(ComposerAct::Stop)),
            false => Offer::Hidden,
        };
        let recall = match writes && here && lists.recalls && self.message.words().is_empty() {
            true => Offer::Ready(of(ComposerAct::Recall)),
            false => Offer::Hidden,
        };
        let reach = crate::feed::reach(chat, told);
        let reach = reach.unwrap_or(crate::Reach::Offline(crate::Offline::Plain));
        let fleet = told.fleet_so_far(&chat.profile)?;
        let host = state.host().map(|host| fleet.device_name(host));
        Some(ComposerView {
            wait: match &around.offline {
                // A person knows the computer, and not what it goes by itself.
                Some(computer) => Some(ComposerWait::HostAway {
                    host: Some(computer.clone()),
                    away: AwayReason::Offline,
                }),
                None => crate::composer_wait(&mode, reach, host.as_deref()),
            }
            .filter(|_| here),
            activity: shown.activity,
            sign_in: self.sign_in(chat, state, sandboxes, told),
            limit: crate::limit_reached(state),
            field: writes.then(|| self.message.field().given()),
            chips: if writes {
                self.message.chips()
            } else {
                Vec::new()
            },
            blank: self.message.words().is_empty(),
            send_once_attached: match &send {
                Offer::Disabled(Why::StillAttaching) if self.waits_for_files() => send.clone(),
                Offer::Disabled(Why::StillAttaching) => {
                    Offer::Ready(of(ComposerAct::SendOnceAttached))
                }
                offer => offer.clone(),
            },
            button: match &stop {
                Offer::Hidden => SendOrStop::Send(send.clone()),
                _ if self.has_message(around) => SendOrStop::Queue(send.clone()),
                _ => SendOrStop::Stop(stop.clone()),
            },
            keys: keys(&commands, &recall, &send, &of),
            send,
            restart: match (&mode, &self.restarting) {
                _ if !here => Offer::Hidden,
                (Mode::Resume, None) => Offer::Ready(of(ComposerAct::Restart)),
                (Mode::Resume, Some(_)) => Offer::Disabled(Why::Starting),
                _ => Offer::Hidden,
            },
            stop,
            recall,
            commands,
            caret_away: self.caret_away,
            comments: self.comments(around).map(|waiting| waiting.chip.clone()),
            queue: lists.queue.clone(),
            underway: lists.underway.clone(),
            dictation: self.dictation.clone(),
            dictate: match (writes && here, self.dictating()) {
                (false, _) => Offer::Hidden,
                (true, true) => Offer::Ready(of(ComposerAct::StopDictating)),
                (true, false) => Offer::Ready(of(ComposerAct::Dictate)),
            },
            put_away_notice: match &self.notice {
                Some(_) => Offer::Ready(of(ComposerAct::PutAwayNotice)),
                None => Offer::Hidden,
            },
            notice: self.notice.clone(),
            at_risk: self.draft.failed,
            mode,
        })
    }

    fn commands(
        &self,
        state: &ui_state::SessionState,
        of: &impl Fn(ComposerAct) -> Act,
    ) -> Vec<CommandOffer> {
        let written = &self.message.words().text;
        // Most words are not commands, and cost nothing here.
        if !written.contains(['/', '$']) {
            return Vec::new();
        }
        let matches = crate::command_matches(&crate::settings(state).commands, written);
        offered(matches, self.lit.as_deref(), of)
    }

    fn underway(
        &self,
        state: &ui_state::SessionState,
        mode: &Mode,
        gone: Option<Gone>,
        of: &impl Fn(ComposerAct) -> Act,
    ) -> Vec<UnderwayView> {
        let restarting = self.restarting.is_some();
        let prompts = crate::prompts_underway(state).into_iter();
        prompts
            .map(|prompt| {
                let id = prompt.input_id.clone();
                let lost = prompt.underway == Underway::MayNotHaveArrived;
                UnderwayView {
                    resend: match lost && gone.is_none() {
                        false => Offer::Hidden,
                        true if rules::may_resend(Some(mode), restarting) => {
                            Offer::Ready(of(ComposerAct::Resend(id.clone())))
                        }
                        true if restarting => Offer::Disabled(Why::Starting),
                        true => Offer::Hidden,
                    },
                    discard: match lost {
                        true => Offer::Ready(of(ComposerAct::Discard(id))),
                        false => Offer::Hidden,
                    },
                    prompt,
                }
            })
            .collect()
    }

    fn taking_back(&self) -> Vec<InputId> {
        let asked = self.withdrawing.iter().filter(|one| !one.unsure);
        asked.map(|one| one.target.clone()).collect()
    }
}

fn queue(
    state: &ui_state::SessionState,
    taking_back: &[InputId],
    gone: Option<Gone>,
    of: &impl Fn(ComposerAct) -> Act,
) -> Vec<QueuedView> {
    let rows = crate::queue_rows(state).into_iter();
    rows.map(|row| {
        let id = &row.input_id;
        let offer = |may: bool, act: ComposerAct| match may {
            _ if gone.is_some() => Offer::Hidden,
            true if taking_back.contains(&id.0) => Offer::Disabled(Why::Working),
            true => Offer::Ready(of(act)),
            false => Offer::Hidden,
        };
        QueuedView {
            withdraw: offer(row.can_withdraw, ComposerAct::Withdraw(id.clone())),
            send_now: offer(row.can_send_now, ComposerAct::SendNow(id.clone())),
            row,
        }
    })
    .collect()
}

/// The commands listed, the one the arrows went to last lit while it is
/// among them, and else the first.
fn offered(
    mut matches: Vec<CommandMatch>,
    lit: Option<&str>,
    of: &impl Fn(ComposerAct) -> Act,
) -> Vec<CommandOffer> {
    matches.truncate(COMMANDS);
    let on = |one: &CommandMatch| lit == Some(one.command.name.as_str());
    let lit = matches.iter().position(on).unwrap_or_default();
    let matches = matches.into_iter().enumerate();
    matches
        .map(|(at, CommandMatch { command, picked })| CommandOffer {
            command,
            lit: at == lit,
            pick: Offer::Ready(of(ComposerAct::Write(MessageAct::Fill(picked)))),
        })
        .collect()
}

/// The arrows move among the commands listed, and Tab and Return pick the one
/// they are on. With none listed the up arrow brings the last message back.
fn keys(
    commands: &[CommandOffer],
    recall: &Offer,
    send: &Offer,
    of: &impl Fn(ComposerAct) -> Act,
) -> ComposerKeys {
    let Some(at) = commands.iter().position(|one| one.lit) else {
        return ComposerKeys {
            up: recall.clone(),
            down: Offer::Hidden,
            tab: Offer::Hidden,
            enter: send.clone(),
            escape: Offer::Hidden,
        };
    };
    let to = |one: &CommandOffer| Offer::Ready(of(ComposerAct::Light(one.command.name.clone())));
    let pick = &commands[at].pick;
    ComposerKeys {
        up: to(&commands[at.saturating_sub(1)]),
        down: to(commands.get(at + 1).unwrap_or(&commands[at])),
        tab: pick.clone(),
        enter: pick.clone(),
        escape: Offer::Hidden,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the keys do, pressed one after another with these listed.
    struct Listed(Vec<CommandMatch>, Option<String>);

    impl Listed {
        fn keys(&self) -> (Vec<CommandOffer>, ComposerKeys) {
            let chat = ChatId {
                profile: vec![1],
                agent: ui_state::AgentKey {
                    host: vec![2],
                    agent: vec![3],
                },
            };
            let of = |act| Act::Composer(chat.clone(), act);
            let offers = offered(self.0.clone(), self.1.as_deref(), &of);
            let keys = keys(
                &offers,
                &Offer::Hidden,
                &Offer::Disabled(Why::NothingWritten),
                &of,
            );
            (offers, keys)
        }

        fn press(&mut self, key: fn(&ComposerKeys) -> &Offer) -> String {
            if let Some(Act::Composer(_, ComposerAct::Light(name))) = key(&self.keys().1).ready() {
                self.1 = Some(name.clone());
            }
            let offers = self.keys().0.into_iter();
            let lit: Vec<_> = offers.filter(|one| one.lit).collect();
            assert_eq!(lit.len(), 1);
            lit[0].command.name.clone()
        }
    }

    fn command(name: &str) -> CommandMatch {
        CommandMatch {
            command: crate::CommandView {
                name: name.to_owned(),
                description: String::new(),
                argument_hint: String::new(),
                source: String::new(),
                sigil: "/".to_owned(),
                anywhere: false,
            },
            picked: format!("/{name} "),
        }
    }

    #[test]
    fn the_arrows_move_among_the_commands_and_return_picks_the_one_they_are_on() {
        let mut listed = Listed(["model", "effort", "rename"].map(command).to_vec(), None);
        assert_eq!(listed.press(|keys| &keys.up), "model", "no further up");
        assert_eq!(listed.press(|keys| &keys.down), "effort");
        // Another letter: it stays the one while it still matches.
        listed.0.remove(0);
        let (offers, keys) = listed.keys();
        assert!(offers[0].lit);
        assert_eq!((&keys.enter, &keys.tab), (&offers[0].pick, &offers[0].pick));
        assert_eq!(listed.press(|keys| &keys.down), "rename");
        assert_eq!(listed.press(|keys| &keys.down), "rename", "nor down");
        listed.0.pop();
        assert_eq!(listed.press(|keys| &keys.up), "effort");
    }

    #[test]
    fn with_no_command_listed_the_arrows_are_the_fields_and_return_sends() {
        let (_, keys) = Listed(Vec::new(), None).keys();
        let own = [&keys.up, &keys.down, &keys.tab];
        assert_eq!(own, [&Offer::Hidden; 3]);
        assert_eq!(keys.enter, Offer::Disabled(Why::NothingWritten));
    }
}
