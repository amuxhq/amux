//! Where every phone screen is made and written: a phone paired with the
//! computers agents run on, and the files the screens are written to.

use std::path::PathBuf;
use std::sync::Arc;

use app_core::accounts::AccountsAct;
use app_core::composer::ComposerAct;
use app_core::files::FileShows;
use app_core::kit::{
    Address, CallId, ChatId, Failure, FileBytes, Handed, HostNews, Input, LocalNetwork, Output,
    Request, Response,
};
use app_core::message::{MessageAct, Picked};
use app_core::{Act, AgentKey, FieldId, Offer, RowState, SectionKind};
use app_phone::{PhoneChanges, PhoneConfig, PhoneCore, PhoneIntent, PhoneScreen, UniFfiTag};
use app_test::TestApp;
use app_world::{Ask, Machine, Step, Tool, ToolClass, World};
use ui_format::AttachmentView;
use uniffi::Lower;
use wire::ByteKey;

pub(crate) const MINUTE: i64 = 60_000;
pub(crate) const HOUR: i64 = 60 * MINUTE;
pub(crate) const DAY: i64 = 24 * HOUR;

pub(crate) const MAC: &str = "Ada’s MacBook Pro";
pub(crate) const PHONE: &str = "Ada’s Phone";
pub(crate) const ADA: &str = "ada@example.com";

/// Somebody a screen is shown to, by its name, with the app that shows it and
/// the world around the app.
pub type See = Arc<dyn Fn(&str, &mut World, &mut TestApp<PhoneCore>) + Send + Sync>;

/// Makes some of the screens, one going on from another, and nobody else's.
pub type Scene = fn(&Screens);

/// Where the screens go as they are made.
#[derive(Clone)]
pub enum Screens {
    To(PathBuf),
    /// To somebody who looks at each while the app is still there.
    Each(See),
}

impl Screens {
    pub fn to(to: PathBuf) -> Self {
        std::fs::create_dir_all(&to).expect("the folder is made");
        Self::To(to)
    }

    /// What `app` shows, whole, under `name`; and beside it, under
    /// `name.held`, what the screen names but does not carry: the files it
    /// shows and the pictures it has the bytes of.
    pub fn write(&self, name: &str, w: &mut World, app: &mut TestApp<PhoneCore>) {
        match self {
            Self::To(to) => {
                let whole = [handed(None, app.screen())];
                std::fs::write(to.join(name), bytes(&whole)).expect("the screen is written");
                std::fs::write(to.join(format!("{name}.held")), held(app))
                    .expect("what it holds is written");
            }
            Self::Each(see) => see(name, w, app),
        }
    }
}

pub fn handed(was: Option<&PhoneScreen>, now: &PhoneScreen) -> PhoneChanges {
    PhoneChanges::new(now.since(was), Vec::new())
}

pub fn bytes(changes: &[PhoneChanges]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for one in changes {
        <PhoneChanges as Lower<UniFfiTag>>::write(one.clone(), &mut bytes);
    }
    bytes
}

/// The files a screen shows and the pictures it has, as `AmuxPhoneScreens`
/// and `PhoneScreens` read them: a count of files, then each file's key,
/// text, bytes, colours, prose and scopes; a count of pictures, then each
/// one's key and bytes. A key, text or bytes is its length, four bytes
/// big-endian, and then itself.
fn held(app: &TestApp<PhoneCore>) -> Vec<u8> {
    let screen = app.screen();
    let mut contents: Vec<ByteKey> = Vec::new();
    for files in screen.files.values() {
        for file in &files.parts.open {
            let key = match &file.shows {
                FileShows::Lines(key) | FileShows::Prose(key) => key.clone(),
                FileShows::Picture { content, .. } => content.clone(),
                _ => continue,
            };
            if !contents.contains(&key) {
                contents.push(key);
            }
        }
    }
    let mut pictures: Vec<Vec<u8>> = Vec::new();
    let page = screen.pages.new_agent.iter().flat_map(|page| &page.chips);
    let composers = screen
        .chats
        .values()
        .flat_map(|chat| &chat.parts.composer.chips);
    let chips = page.chain(composers).filter_map(|chip| match &chip.view {
        AttachmentView::Image(blob) | AttachmentView::File(blob) | AttachmentView::Video(blob) => {
            Some(blob.hash.clone())
        }
        _ => None,
    });
    let asked = screen
        .chats
        .values()
        .flat_map(|chat| &chat.parts.bytes)
        .map(|bytes| bytes.key.0.clone());
    for hash in asked.chain(chips) {
        if !pictures.contains(&hash) {
            pictures.push(hash);
        }
    }

    let mut out = Vec::new();
    let found: Vec<_> = contents
        .into_iter()
        .filter_map(|key| app.beside(|core| core.file(&key)).map(|file| (key, file)))
        .collect();
    out.extend((found.len() as u32).to_be_bytes());
    for (key, file) in found {
        counted(&mut out, &key.0);
        counted(&mut out, file.text().as_bytes());
        counted(&mut out, file.bytes());
        <ui_format::HighlightedCode as Lower<UniFfiTag>>::write(file.code(), &mut out);
        <ui_format::Markdown as Lower<UniFfiTag>>::write(file.prose(), &mut out);
        let scopes = file.scopes();
        out.extend((scopes.len() as u32).to_be_bytes());
        for scope in scopes {
            <ui_format::CodeScope as Lower<UniFfiTag>>::write(scope, &mut out);
        }
    }
    let found: Vec<_> = pictures
        .into_iter()
        .filter_map(|hash| {
            app.beside(|core| core.blob(&hash))
                .map(|bytes| (hash, bytes))
        })
        .collect();
    out.extend((found.len() as u32).to_be_bytes());
    for (hash, bytes) in found {
        counted(&mut out, &hash);
        counted(&mut out, &bytes);
    }
    out
}

fn counted(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u32).to_be_bytes());
    out.extend(bytes);
}

/// One person with a phone in a world, whatever machines are paired with it.
pub struct Pocket {
    pub w: World,
    pub phone: Machine,
    pub app: TestApp<PhoneCore>,
}

impl Pocket {
    /// Attaches the phone app to `phone` in `w` with `config`, switching to its
    /// profile and settling.
    pub fn at(mut w: World, phone: Machine, config: PhoneConfig) -> Self {
        let mut app = w.attach_with::<PhoneCore>(phone, config);
        let profile = ByteKey(phone.profile());
        app.press_stale(Act::Accounts(AccountsAct::Switch(profile)));
        app.host(HostNews::LocalNetwork(LocalNetwork::Allowed));
        w.settle();
        Self { w, phone, app }
    }

    /// A phone alone, paired with nothing.
    pub fn alone(config: PhoneConfig) -> Self {
        let mut w = World::new(1);
        let phone = w.phone(PHONE);
        Self::at(w, phone, config)
    }

    pub fn profile(&self) -> ByteKey {
        ByteKey(self.phone.profile())
    }

    pub fn go(&mut self, intent: impl Into<PhoneIntent>) {
        self.app.press_stale(intent.into());
        self.w.settle();
    }

    pub fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    pub fn host(&mut self, news: HostNews) {
        self.app.host(news);
        self.w.settle();
    }

    pub fn back(&mut self) {
        let back = self.app.screen().frame.back.clone();
        self.app.press(&back);
        self.w.settle();
    }

    pub fn write(&mut self, screens: &Screens, name: &str) {
        screens.write(name, &mut self.w, &mut self.app);
    }

    pub fn row_state(&self, agent: &AgentKey) -> RowState {
        let mut rows = self.app.screen().agents.iter();
        let row = rows.find(|row| row.row.card.agent == *agent);
        row.expect("the agent is listed").row.card.state.clone()
    }

    pub fn settled_names(&self) -> Vec<String> {
        self.app
            .screen()
            .agents
            .iter()
            .filter(|row| row.section == SectionKind::Closed)
            .map(|row| row.row.card.name.clone())
            .collect()
    }
}

/// A phone paired with one computer (`studio`) and one agent open or ready.
pub struct ChatPocket {
    pub p: Pocket,
    pub studio: Machine,
    pub agent: AgentKey,
    pub chat: ChatId,
}

impl ChatPocket {
    pub fn with(mut w: World, studio: Machine, phone: Machine, agent: AgentKey) -> Self {
        w.settle();
        let p = Pocket::at(w, phone, PhoneConfig::android());
        let chat = phone.chat(&agent);
        Self {
            p,
            studio,
            agent,
            chat,
        }
    }

    pub fn open(name: &str) -> Self {
        Self::open_of("claude", name)
    }

    /// The same, with an agent of `provider`.
    pub fn open_of(provider: &str, name: &str) -> Self {
        let mut w = World::new(1);
        let studio = w.machine("Studio");
        let phone = w.phone(PHONE);
        w.pair(phone, studio);
        let agent = studio.agent_of(provider, name, "~");
        let mut cp = Self::with(w, studio, phone, agent);
        cp.p.go(PhoneIntent::Open(app_phone::PhonePage::Chat(
            cp.chat.clone(),
        )));
        cp
    }

    pub fn go(&mut self, intent: impl Into<PhoneIntent>) {
        self.p.go(intent);
    }

    pub fn act(&mut self, act: ComposerAct) {
        let chat = self.chat.clone();
        self.go(Act::Composer(chat, act));
    }

    pub fn type_words(&mut self, text: &str) {
        let field = FieldId::Message(self.chat.clone());
        self.p.app.type_into(&field, text);
    }

    pub fn say(&mut self, text: &str) {
        self.type_words(text);
        self.act(ComposerAct::Send);
    }

    pub fn agent_does(&mut self, steps: &[Step]) {
        self.studio.agent_does(&self.agent, steps);
        self.p.w.settle();
    }

    pub fn pick_of(&mut self, source: u64, name: &str, mime: &str, size: u64) {
        let file = Picked {
            source,
            name: name.to_owned(),
            mime: mime.to_owned(),
            size,
        };
        let files = vec![file];
        self.act(ComposerAct::Write(MessageAct::Attach {
            files,
            at: None,
            over: 0,
        }));
    }

    pub fn file_is(&mut self, source: u64, bytes: &[u8]) {
        let read = Ok(FileBytes::of(bytes.to_vec()));
        self.p.app.step(Input::FileRead { source, read });
        self.p.w.settle();
    }

    pub fn write(&mut self, screens: &Screens, name: &str) {
        self.p.write(screens, name);
    }
}

/// An agent nobody named in `folder` under the person's home, titled as the
/// list shows it.
pub(crate) fn titled(at: Machine, provider: &str, folder: &str, title: &str) -> AgentKey {
    let agent = at.start_agent(wire::CreateAgentRequest {
        folder: format!("~/{folder}"),
        provider: provider.to_owned(),
        ..Default::default()
    });
    at.agent_titles(&agent, title);
    agent
}

pub(crate) fn said(words: &str) -> Step {
    Step::Text {
        chunks: vec![words.to_owned()],
    }
}

/// A shell tool call still running as the screen is made.
pub(crate) fn running() -> Step {
    Step::Tool(Tool {
        name: Some("Bash".to_owned()),
        class: ToolClass::Consequential,
        input: None,
        outcome: Default::default(),
        wait_for: Some(PathBuf::from("never")),
    })
}

/// A finished tool step of `name`.
pub(crate) fn ran_tool(name: &str) -> Step {
    let class = match name {
        "Read" | "Grep" | "Glob" => ToolClass::Exploration,
        _ => ToolClass::Consequential,
    };
    Step::Tool(Tool {
        name: Some(name.to_owned()),
        class,
        input: None,
        outcome: Default::default(),
        wait_for: None,
    })
}

/// The agent asks leave before running a command.
pub(crate) fn asks_to_run() -> Step {
    Step::Ask(Ask::Permission(Tool {
        name: Some("Bash".to_owned()),
        class: ToolClass::Consequential,
        input: None,
        outcome: Default::default(),
        wait_for: None,
    }))
}

pub(crate) fn works(at: Machine, agent: &AgentKey, task: &str) {
    at.say(agent, task);
    at.agent_does(agent, &[running()]);
}

pub(crate) fn finishes(at: Machine, agent: &AgentKey, task: &str, saying: &str) {
    at.say(agent, task);
    at.agent_does(agent, &[said(saying), Step::TurnEnd]);
}

pub(crate) fn repositories(at: Machine, folders: &[&str]) {
    for folder in folders {
        at.write(&format!("{folder}/README.md"), "# Read me\n");
        at.repo(folder);
    }
}

/// Encodes a `wire::ClaudeSnapshot` holding only `tasks` (field 2 = `TaskList`)
/// so stories can populate the overview's task list without a `prost` dependency.
pub(crate) fn encode_claude_tasks(entries: &[(&str, &str, wire::TaskListStatus)]) -> Vec<u8> {
    let mut list = Vec::new();
    // TaskList.known (tag 1, varint) = true
    write_tag(&mut list, 1, 0);
    write_varint(&mut list, 1);
    for (id, subject, status) in entries {
        let mut entry = Vec::new();
        write_str(&mut entry, 1, id);
        write_str(&mut entry, 2, subject);
        write_tag(&mut entry, 3, 0);
        write_varint(&mut entry, *status as u64);
        write_bytes(&mut list, 2, &entry);
    }
    let mut snapshot = Vec::new();
    // ClaudeSnapshot.tasks (tag 2, length-delimited)
    write_bytes(&mut snapshot, 2, &list);
    snapshot
}

fn write_tag(out: &mut Vec<u8>, field: u32, wire_type: u32) {
    write_varint(out, u64::from((field << 3) | wire_type));
}

fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn write_bytes(out: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    write_tag(out, field, 2);
    write_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn write_str(out: &mut Vec<u8>, field: u32, text: &str) {
    if !text.is_empty() {
        write_bytes(out, field, text.as_bytes());
    }
}

/// Drives a bare `PhoneCore` (no daemon) for states that need relay-only
/// candidates or pairing error reasons the in-memory world does not emit.
pub struct BarePhone {
    pub app: TestApp<PhoneCore>,
    pub profile: Vec<u8>,
    calls: Vec<(CallId, Request)>,
}

impl BarePhone {
    pub fn new(account: Option<(&str, wire::Tier)>, hosts: Vec<wire::HostEntry>) -> Self {
        let profile = vec![1; 16];
        let local_host = vec![1; 16];
        let mut app = TestApp::<PhoneCore>::bare(PhoneConfig::android());
        app.host(HostNews::LocalNetwork(LocalNetwork::Allowed));
        let mut bare = Self {
            app,
            profile: profile.clone(),
            calls: Vec::new(),
        };
        bare.drain();

        let (email, account_name, cloud) = match account {
            Some((email, tier)) => (
                email.to_owned(),
                "Ada Lovelace".to_owned(),
                Some(wire::CloudStanding {
                    standing: Some(wire::cloud_standing::Standing::SignedIn(wire::RelayLink {
                        state: Some(wire::relay_link::State::Connected(wire::RelayConnected {
                            tier: tier as i32,
                        })),
                    })),
                }),
            ),
            None => (
                String::new(),
                String::new(),
                Some(wire::CloudStanding {
                    standing: Some(wire::cloud_standing::Standing::Unbound(wire::Empty {})),
                }),
            ),
        };
        let prof = wire::Profile {
            id: profile.clone(),
            account_name,
            email,
            cloud,
            ..Default::default()
        };
        if let Some(call) = bare.find_open(|r| matches!(r, Request::Profiles(_))) {
            bare.app.step(Input::Event {
                call,
                event: Response::Profiles(Box::new(wire::SubscribeProfilesResponse {
                    profiles: vec![prof],
                })),
            });
            bare.drain();
        }
        bare.app
            .press_stale(Act::Accounts(AccountsAct::Switch(ByteKey(profile.clone()))));
        bare.drain();

        let mut all_hosts = vec![wire::HostEntry::trusted_host(
            local_host,
            PHONE,
            wire::trusted::Reach::Here(wire::Here {}),
        )];
        all_hosts.extend(hosts);

        if let Some(call) = bare.find_open(|r| matches!(r, Request::Inventory(_))) {
            for entry in all_hosts {
                bare.app.step(Input::Event {
                    call,
                    event: Response::Inventory(Box::new(wire::SubscribeInventoryResponse {
                        event: Some(wire::InventoryEvent {
                            of: Some(wire::inventory_event::Of::Host(entry)),
                        }),
                    })),
                });
            }
            bare.app.step(Input::Event {
                call,
                event: Response::Inventory(Box::new(wire::SubscribeInventoryResponse {
                    event: Some(wire::InventoryEvent {
                        of: Some(wire::inventory_event::Of::CaughtUp(wire::CaughtUp {
                            revision: 1,
                        })),
                    }),
                })),
            });
            bare.drain();
        }
        bare
    }

    pub fn drain(&mut self) {
        for out in self.app.take_asked() {
            if let Output::Open { call, request, .. } | Output::Call { call, request, .. } = out {
                self.calls.push((call, request));
            }
        }
    }

    pub fn find_open(&self, pred: impl Fn(&Request) -> bool) -> Option<CallId> {
        self.calls
            .iter()
            .rev()
            .find(|(_, req)| pred(req))
            .map(|(id, _)| *id)
    }

    pub fn go(&mut self, intent: impl Into<PhoneIntent>) {
        self.app.press_stale(intent.into());
        self.drain();
    }

    pub fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.drain();
    }

    pub fn fail_ask_to_pair(&mut self, reason: wire::pairing_error::Reason, detail: &str) {
        let call = self
            .find_open(|r| matches!(r, Request::AskToPair(_)))
            .expect("AskToPair stream is open");
        let err = wire::Error::new(wire::ErrorCode::FailedPrecondition, detail).with_detail(
            &wire::PairingError {
                reason: reason as i32,
                detail: detail.to_owned(),
                wait_ms: 0,
            },
        );
        self.app.step(Input::Ended {
            call,
            why: Some(Failure::Refused(err)),
        });
        self.drain();
    }

    /// It has no world: what answers it is written out by hand.
    pub fn write(&mut self, screens: &Screens, name: &str) {
        screens.write(name, &mut World::new(1), &mut self.app);
    }

    #[allow(dead_code)]
    pub fn address(&self) -> Address {
        Address::Profile(self.profile.clone())
    }
}

/// Builds a v2 QR pairing link naming `peer_name` so `DevicesAct::PairByLink`
/// displays the peer's name even when pairing fails before connecting.
pub(crate) fn qr_link_for(peer_name: &str) -> String {
    let mut raw = Vec::new();
    // Version (1) + host_id (16) + secret (32) + port (2) + name_len (1) + name
    raw.push(2u8);
    raw.extend_from_slice(&[9u8; 16]);
    raw.extend_from_slice(&[7u8; 32]);
    raw.extend_from_slice(&443u16.to_be_bytes());
    raw.push(peer_name.len() as u8);
    raw.extend_from_slice(peer_name.as_bytes());
    format!("https://amux.sh/p#{}", encode_base64url(&raw))
}

fn encode_base64url(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        }
    }
    out
}

/// One white pixel.
pub const PICTURE: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 0, 0, 0, 0, 0x3a, 0x7e, 0x9b, 0x55, 0, 0, 0, 0x0a, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9c, 0x63, 0xf8, 0x0f, 0, 1, 1, 1, 0, 0xb1, 0x38, 0xf6, 0x14, 0, 0, 0, 0, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];
