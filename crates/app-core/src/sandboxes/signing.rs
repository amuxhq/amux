//! Signing a program in: a page to open, sometimes with a code to give it,
//! and sometimes with one to bring back. It is for every sandbox, or for one
//! device, whose own program signs in there and keeps the sign-in.

use ui_state::FleetState;
use wire::agents::SandboxSignIn;
use wire::program_sign_in_card::State;
use wire::sign_in_program_request::{Begin, Step};
use wire::{ByteKey, HostEntry, ProgramSignInPage, SignInFor, SignInProgramRequest as Say};

use super::view::SheetField;
use super::{SandboxSheet, Sandboxes, SandboxesAct, words};
use crate::kit::{Cx, Edit, Effect, Failure, Field, ProfileId, Talking};
use crate::{Button, Notice, Offer, Why};

/// What is signed in to a program.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum For {
    Sandboxes,
    /// By the API key this device has.
    SandboxesWithKey,
    /// A device by its id; a sandbox is one that signs in by itself.
    Device(Vec<u8>),
}

#[derive(Debug)]
pub(super) struct Signing {
    pub(super) program: String,
    pub(super) to: For,
    /// The device that is asked, which may be out of reach a while.
    asked: Vec<u8>,
    /// Pages open in the app a person leaves, where nothing beside them is
    /// seen: a code is copied before they go.
    on_phone: bool,
    talk: Option<Talking<Say>>,
    page: Option<ProgramSignInPage>,
    /// The page was opened from here, which never tells the program that
    /// it is done: it ends in a code.
    opened_here: bool,
    answer: Field,
    /// What was typed is being tried.
    checking: bool,
    failed: Option<Failed>,
}

#[derive(Clone, Debug, PartialEq)]
enum Failed {
    Said(String),
    /// The Mac's keychain takes nothing until somebody unlocks it.
    Locked,
}

impl Signing {
    /// None where this device is not known yet.
    pub(super) fn begin(
        profile: &ProfileId,
        program: String,
        to: For,
        cx: &mut Cx<'_>,
    ) -> Option<Self> {
        let here = cx.told().fleet_so_far(profile)?.here()?;
        let on_phone = here.platform().is_phone();
        let asked = match &to {
            For::Device(device) => device.clone(),
            For::Sandboxes | For::SandboxesWithKey => here.host_id().to_vec(),
        };
        let mut signing = Self {
            program,
            to,
            asked,
            on_phone,
            talk: None,
            page: None,
            opened_here: false,
            answer: Field::default(),
            checking: false,
            failed: None,
        };
        signing.ask(profile, cx);
        Some(signing)
    }

    /// Begins it there, or goes on with it: it outlives the call.
    fn ask(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let step = Some(Step::Begin(Begin {
            program: self.program.clone(),
            what_for: match self.to {
                For::Device(_) => SignInFor::ThisHost,
                _ => SignInFor::Sandboxes,
            } as i32,
            with_key: self.to == For::SandboxesWithKey,
        }));
        self.talk = Some(cx.host(profile, &self.asked).converse(Say { step }));
    }

    /// The device it is for; none for sandboxes.
    pub(super) fn device(&self) -> Option<&[u8]> {
        match &self.to {
            For::Device(device) => Some(device),
            _ => None,
        }
    }

    pub(super) fn typed(&mut self, edit: Edit) {
        self.answer.edit(edit);
    }

    /// Whether a sandbox it is made on may still have to start.
    pub(super) fn waits_to_start(&self) -> bool {
        self.to == For::Sandboxes && self.page.is_none() && self.failed.is_none()
    }

    /// Whether there may be a code to bring back: not while the program
    /// itself hears from the page it opened.
    fn takes_answer(&self) -> bool {
        let page = self.page.as_ref();
        page.is_some_and(|page| page.wants_answer && (self.opened_here || !page.opened))
    }

    pub(super) fn open_page(&mut self, cx: &mut Cx<'_>) {
        if let Some(page) = &self.page {
            if !page.code.is_empty() {
                cx.effect(Effect::Copy(page.code.clone()));
            }
            cx.effect(Effect::OpenUrl(page.url.clone()));
            self.opened_here = true;
        }
    }

    pub(super) fn send(&mut self, cx: &mut Cx<'_>) {
        let typed = self.answer.words().text.trim().to_owned();
        if typed.is_empty() || self.checking || !self.takes_answer() {
            return;
        }
        if let Some(talk) = &mut self.talk {
            let step = Some(Step::Typed(typed));
            cx.say(talk, Say { step });
            self.checking = true;
        }
    }

    /// Whether it is signed in.
    pub(super) fn settle(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) -> bool {
        let Some(talk) = &mut self.talk else {
            // The connection went, as a phone's does while its person is at
            // the page; the sign-in is where it was.
            let fleet = cx.told().fleet_so_far(profile);
            let device = fleet.and_then(|fleet| fleet.host(&self.asked));
            if self.failed.is_none() && device.is_some_and(|device| device.reachable()) {
                self.ask(profile, cx);
            }
            return false;
        };
        let mut page_opens = None;
        while let Some(said) = cx.next_of(talk) {
            match said.card.and_then(|card| card.state) {
                Some(State::Page(page)) => {
                    self.checking = false;
                    if !page.said.is_empty() {
                        self.answer.clear();
                    }
                    let is_new = self.page.as_ref().is_none_or(|held| held.url != page.url);
                    let reads_first = self.on_phone && !page.code.is_empty();
                    if is_new && !page.opened && !reads_first {
                        page_opens = Some(page.url.clone());
                    }
                    self.page = Some(page);
                }
                Some(State::Done(_)) => {
                    self.answer.clear();
                    return true;
                }
                Some(State::Failed(words)) => self.failed = Some(Failed::Said(words)),
                Some(State::Locked(_)) => self.failed = Some(Failed::Locked),
                None => {}
            }
        }
        let ended = cx.ended_of(talk);
        if let Some(url) = page_opens {
            cx.effect(Effect::OpenUrl(url));
            self.opened_here = true;
        }
        if let Some(why) = ended {
            self.talk = None;
            self.checking = false;
            let goes_on = matches!(self.to, For::Device(_))
                && self.page.is_some()
                && !matches!(why, Some(Failure::Refused(_)));
            if !goes_on {
                self.answer.clear();
                let words = super::connect::ended(why);
                self.failed.get_or_insert(Failed::Said(words));
            }
        }
        false
    }
}

impl Sandboxes {
    /// Draws a sign-in on `sheet`. There is one of it, wherever it is asked
    /// for.
    pub(super) fn sign_in_sheet(
        &self,
        profile: &ProfileId,
        it: &Signing,
        fleet: Option<&FleetState>,
        sheet: &mut SandboxSheet,
    ) {
        let button = |label: &str, act| self.button(profile, label, act);
        let name = words::program(&it.program);
        let device = match &it.to {
            For::Device(id) => Some(device_of(id, fleet)),
            _ => None,
        };
        sheet.title = match &device {
            Some(Some(there)) => format!("Sign In to {name} on {there}"),
            _ => format!("Sign In to {name}"),
        };
        // In the middle of a sentence and at its start.
        let there = device.as_ref().map(|there| match there {
            Some(there) => (there.clone(), there.clone()),
            None => ("this device".to_owned(), "This device".to_owned()),
        });
        if let Some(failed) = &it.failed {
            sheet.problem = Some(match failed {
                Failed::Said(words) => words.clone(),
                Failed::Locked => {
                    let (mac, _) = there.unwrap_or_else(|| ("this Mac".to_owned(), String::new()));
                    words::unlock(&mac, name)
                }
            });
            let again = match &it.to {
                For::Sandboxes => SandboxesAct::SignIn(it.program.clone()),
                For::SandboxesWithKey => SandboxesAct::ShareKey(it.program.clone()),
                For::Device(device) => SandboxesAct::SignInOn {
                    device: ByteKey(device.clone()),
                    program: it.program.clone(),
                },
            };
            sheet.buttons.push(button("Try Again", again));
            return;
        }
        let Some(page) = &it.page else {
            sheet.working = Some("Starting the sign-in…".to_owned());
            return;
        };
        let mut said = Vec::new();
        let asks_code = !page.code.is_empty();
        if asks_code {
            let enter = match it.on_phone {
                true => "Enter this code on the page.",
                false => "Enter this code on the page that opened.",
            };
            said.push(enter.to_owned());
            sheet.code = Some(page.code.clone());
        } else if it.takes_answer() {
            let paste = "Your browser is open. If it shows you a code at the end, paste it here.";
            said.push(paste.to_owned());
        } else {
            said.push("Your browser is open.".to_owned());
            said.extend(words::on_page(&it.program).map(str::to_owned));
        }
        if let Some((_, there)) = &there
            && asks_code
        {
            said.push(format!(
                "{there} signs in by itself, and the sign-in stays there."
            ));
        }
        sheet.words.push(said.join(" "));
        if there.is_none() {
            sheet
                .words
                .push(words::sandboxes_get(&it.program).to_owned());
        }
        if asks_code {
            sheet.working = Some(match it.on_phone {
                true => "Waiting for you to finish".to_owned(),
                false => "Waiting for you to finish on the page".to_owned(),
            });
            let open = button("Copy Code and Open Page", SandboxesAct::OpenSignInPage);
            sheet.buttons.push(open);
        } else if it.takes_answer() {
            sheet.field = Some(SheetField {
                label: "Code from the page".to_owned(),
                given: it.answer.given(),
                secret: false,
                note: None,
                hint: None,
            });
            let nothing = it.answer.words().text.trim().is_empty();
            sheet.working = it.checking.then(|| "Checking the code…".to_owned());
            sheet.buttons.push(Button {
                label: "Sign In".to_owned(),
                act: match (it.checking, nothing) {
                    (true, _) => Offer::Disabled(Why::Working),
                    (_, true) => Offer::Disabled(Why::NothingWritten),
                    _ => super::ready(profile, SandboxesAct::SendAnswer),
                },
            });
        } else {
            sheet.working = Some("Waiting for your browser".to_owned());
            let open = button("Open Again", SandboxesAct::OpenSignInPage);
            sheet.buttons.push(open);
        }
        sheet.problem = Some(page.said.clone()).filter(|said| !said.is_empty());
    }
}

/// What a device is called in a sentence; none for the one in front of the
/// person.
fn device_of(id: &[u8], fleet: Option<&FleetState>) -> Option<String> {
    let host = fleet?.host(id)?;
    match host {
        host if host.here() => None,
        host if host.is_sandbox() => Some("this sandbox".to_owned()),
        host => Some(fleet?.device_name(host)),
    }
}

/// What signs `program` in where an agent on the device `on` would use it;
/// none where only its own command does.
pub(crate) fn sign_in_act(program: &str, on: &HostEntry) -> Option<SandboxesAct> {
    let on_device = || SandboxesAct::SignInOn {
        device: ByteKey(on.host_id().to_vec()),
        program: program.to_owned(),
    };
    if !on.is_sandbox() {
        return words::signs_in(program).then(on_device);
    }
    match wire::agents::provider(program)?.in_sandboxes {
        SandboxSignIn::Shared | SandboxSignIn::Renewed => {
            Some(SandboxesAct::SignIn(program.to_owned()))
        }
        SandboxSignIn::Each => Some(on_device()),
        SandboxSignIn::Keys => None,
    }
}

/// An agent of the program `program`, called `name`, that is signed out on
/// the device `on`.
pub(crate) struct SignedOut<'a> {
    pub(crate) profile: &'a ProfileId,
    pub(crate) program: &'a str,
    pub(crate) name: &'a str,
    pub(crate) on: Option<&'a HostEntry>,
    pub(crate) fleet: Option<&'a FleetState>,
    /// What is known of why.
    pub(crate) said: &'a [&'a str],
    /// How a person signs in to it there.
    pub(crate) hint: &'a str,
    /// What they do after that, where amux can't do it for them.
    pub(crate) then: &'a str,
}

impl SignedOut<'_> {
    /// Said where the person would write to it or start one.
    pub(crate) fn notice(self, sandboxes: &Sandboxes) -> Notice {
        let Self {
            profile,
            program,
            name,
            on,
            fleet,
            said,
            hint,
            then,
        } = self;
        let in_sandbox = on.is_some_and(HostEntry::is_sandbox);
        let there = on.and_then(|on| device_of(on.host_id(), fleet));
        let title = match there {
            _ if in_sandbox => format!("This sandbox isn’t signed in to {name}."),
            Some(there) => format!("{name} isn’t signed in on {there}."),
            None => format!("{name} isn’t signed in."),
        };
        let act = on.and_then(|on| sign_in_act(program, on));
        let button = act.map(|act| sandboxes.button(profile, "Sign In", act));
        let steps = match hint.trim().trim_end_matches('.') {
            "" => "Sign in to it there".to_owned(),
            steps => steps.to_owned(),
        };
        let steps = format!("{steps}, then {then}.");
        let steps = button.is_none().then_some(steps.as_str());
        let lines = said.iter().copied().chain(steps);
        let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
        Notice {
            title,
            detail: Some(lines.join("\n")).filter(|detail| !detail.is_empty()),
            buttons: button.into_iter().collect(),
            ..Notice::default()
        }
    }
}
