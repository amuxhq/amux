//! What the device list, and pairing, show.

use wire::{ByteKey, Platform};

use super::DevicesAct;
use crate::kit::Given;
use crate::{Act, Button, DeviceLine, DevicePlace, NotTaken, Offer, PairEnd, Reach};

/// The device list of the profile in front, with what is being done to it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DevicesView {
    pub profile: ByteKey,
    /// In the order every client lists them.
    pub rows: Vec<DeviceRow>,
    /// The device whose page is open, by its id; none is the way to add
    /// one.
    pub open: Option<ByteKey>,
    /// Puts the way to add a device in the device page's place.
    pub add_device: Offer,
    /// Whether the ignored ones are to be listed now, and the other way
    /// round; hidden while there are none.
    pub ignored_shown: bool,
    pub show_ignored: Offer,
    /// The list is not read yet: nothing can be said to be paired or not.
    pub loading: bool,
    pub pairing: Option<PairingView>,
    pub code: Option<CodeView>,
    pub show_code: Offer,
    /// The machines this person reaches over SSH that could be added.
    pub ssh: Vec<SshOffer>,
    /// They are being read for the first time, so how many there are is not
    /// known: what stands under them would move.
    pub ssh_looking: bool,
    /// One typed by hand, `user@host` or a name ssh knows.
    pub ssh_typed: Given,
    /// Asks how to add the one typed.
    pub add_typed: Offer,
    /// How a machine is to be added, asked before it is.
    pub choosing: Option<AddChoices>,
    pub adding: Option<AddingView>,
    pub unpair: Option<UnpairQuestion>,
    /// What a device just unpaired had, each to be replaced where it came
    /// from.
    pub replace: Option<ReplaceView>,
    pub problem: Option<DevicesProblem>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DeviceRow {
    pub host: ByteKey,
    pub name: String,
    pub platform: Platform,
    pub place: DevicePlace,
    pub line: DeviceLine,
    /// When it was last connected, where somebody kept it.
    pub last_seen_ms: Option<i64>,
    /// The paired device that introduced it, while it is new.
    pub introduced_by: Option<String>,
    /// New on the list, and marked as such until the person leaves it.
    pub new: bool,
    /// The amux it runs, as it said.
    pub version: Option<String>,
    /// Whether it is signed in to an amux account; None until it said.
    pub signed_in: Option<bool>,
    /// When this device paired with it, where that was kept.
    pub paired_at_ms: Option<i64>,
    pub reach: Reach,
    /// Why the last try to reach it failed, while it cannot be reached.
    pub last_error: Option<String>,
    /// Where it was found nearby; what pairing dials.
    pub addresses: Vec<String>,
    /// The coding tools it has that said whether they are signed in, and `gh`;
    /// with none of the tools there, the ones to install.
    pub tools: Vec<DeviceTool>,
    /// It can run sandboxes and doesn't: what turns them on there.
    pub sandboxes: Option<crate::sandboxes::CanRun>,
    /// Opens its page.
    pub open: Offer,
    /// Looks through its own files.
    pub files: Offer,
    /// Opens New Agent to start one there.
    pub new_agent: Offer,
    /// Gets Pro, while only the relay reaches it: the free plan carries no
    /// connection between devices.
    pub get_pro: Offer,
    /// Asking it to pair, or to pair again once it unpaired this one.
    pub pair: Offer,
    pub ignore: Offer,
    pub restore: Offer,
    pub unpair: Offer,
    /// Takes it off the list with no question: it already unpaired this one.
    pub remove: Offer,
}

/// A program on a device: a coding tool, or `gh`. Drawn as given.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DeviceTool {
    /// Which it is: "claude", "codex", "github".
    pub program: String,
    pub name: String,
    /// How it stands there; code is between backticks.
    pub line: String,
    pub signed_in: bool,
    pub buttons: Vec<Button>,
    /// What is rarely wanted.
    pub menu: Vec<Button>,
}

/// A pairing this device has on screen.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PairingView {
    /// The other device, as it was named when this began.
    pub name: String,
    /// What kind of device it is; unspecified until it is known.
    pub platform: Platform,
    pub stage: PairingStage,
    /// It is paired now, and this device or another paired one has its
    /// name: renaming one would tell them apart. Nothing has to be done.
    pub name_taken: bool,
    pub put_away: Offer,
}

#[expect(clippy::large_enum_variant, reason = "one on screen at a time")]
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PairingStage {
    /// Waiting for the other device to answer.
    Asking,
    /// Both screens show `number`; a code needs none.
    Compare {
        number: Option<String>,
        others: Others,
        yes: Offer,
        no: Offer,
    },
    /// This person said they match, and the other has not yet. The number
    /// stays up for the other person to compare; a code has none.
    Waiting {
        number: Option<String>,
    },
    /// The question a device asked here, opened from the list.
    Asked(AskView),
    Paired,
    Ended {
        why: PairEnd,
        /// Where a second go could end differently.
        try_again: Offer,
        /// Where only the plan stands in the way.
        get_pro: Offer,
        /// Where nobody answered, and SSH reaches a machine of its name.
        add_over_ssh: Offer,
    },
}

/// This device's other paired devices, which the new one can be paired with
/// too.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Others {
    /// Empty when there is none to offer.
    pub names: Vec<String>,
    pub on: bool,
    pub turn_on: Offer,
    pub turn_off: Offer,
}

/// What is said wherever the person is.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct DevicesAround {
    /// Devices asking to pair with any profile here.
    pub asks: Vec<AskView>,
    /// A yes to one of them that did not pair.
    pub failed: Vec<AskFailed>,
    /// The device list of the profile in front has one not looked at yet.
    pub new: bool,
    /// Every paired remote device of the profile in front is caught up
    /// (false when there are none).
    pub all_current: bool,
}

/// A device asking to pair with a profile here.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AskView {
    pub token: ByteKey,
    pub profile: ByteKey,
    /// The profile asked, when it is not the one in front.
    pub other_profile: Option<String>,
    pub name: String,
    pub platform: Platform,
    pub number: String,
    pub others: Others,
    /// Somebody here said yes, and the other device has not yet.
    pub waiting: bool,
    pub yes: Offer,
    pub no: Offer,
    pub ignore: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AskFailed {
    pub name: String,
    pub why: PairEnd,
    /// Puts away every one of the profile's.
    pub put_away: Offer,
}

/// A code another device scans to pair, open while it is on screen.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CodeView {
    /// What the code shows; absent until the daemon made one.
    pub link: Option<String>,
    /// Who holds it and is confirming.
    pub joining: Option<String>,
    /// Who paired by it.
    pub paired: Option<String>,
    /// As a [`PairingView`]'s.
    pub name_taken: bool,
    pub others: Others,
    pub close: Offer,
}

/// A machine SSH reaches that amux could be put on.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SshOffer {
    pub target: String,
    pub name: String,
    pub user: String,
    pub platform: Platform,
    pub on_tailnet: bool,
    pub add: Offer,
}

/// A machine being added over SSH.
/// How a machine is to be added over SSH.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AddChoices {
    /// What it was offered as: a name ssh knows, or what was typed.
    pub target: String,
    pub platform: Platform,
    /// What ssh is given; left alone, the machine as offered.
    pub connects_as: Given,
    /// What the person's devices are to call it; empty for the name it
    /// has.
    pub name: Given,
    /// Signing it in to the profile's account; absent where there is none.
    pub sign_in: Option<AddTick>,
    pub account: Option<String>,
    /// Pairing it with this device's other devices too; absent where there
    /// are none.
    pub introduce: Option<AddTick>,
    pub others: Vec<String>,
    pub start_at_boot: AddTick,
    pub add: Offer,
    pub cancel: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AddTick {
    pub on: bool,
    pub turn: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AddingView {
    pub name: String,
    /// Who SSH signs in as there; empty when only SSH knows.
    pub user: String,
    /// The account it is being signed in to; none where that was not
    /// chosen, or it has one of its own.
    pub account: Option<String>,
    pub steps: Vec<AddStepView>,
    /// The amux found there, and whether it was put there just now.
    pub found: Option<FoundThere>,
    /// The account it is signed in to, which is left alone.
    pub own_account: Option<String>,
    pub question: Option<SshQuestionView>,
    pub end: Option<AddEnd>,
    /// What turns sandboxes on there, once it was added and can run them.
    pub sandboxes: Option<crate::sandboxes::CanRun>,
    /// The name it has, which may not be the one it was added by, where this
    /// device or another paired one has it too: see [`PairingView`]'s.
    pub name_taken: Option<String>,
    pub stop: Offer,
    pub again: Offer,
    pub put_away: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AddStepView {
    pub step: AddStep,
    pub state: crate::AddStepState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum AddStep {
    Connect,
    Install,
    Start,
    Pair,
    SignIn,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FoundThere {
    pub version: String,
    pub installed: bool,
}

/// What ssh asks, in its own words.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SshQuestionView {
    pub text: String,
    /// Not to be shown as it is typed.
    pub secret: bool,
    pub reply: Given,
    pub send: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum AddEnd {
    Added {
        /// For the person to run there, before it starts by itself when the
        /// machine restarts; empty when it does.
        run_there: String,
        /// This device's other devices, which it pairs with too.
        others: Vec<String>,
    },
    Failed {
        step: AddStep,
        why: AddFailed,
    },
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum AddFailed {
    /// The amux there is too old to be added.
    TooOld,
    ThisDevice,
    /// What ssh or the machine said.
    Said(String),
}

/// Unpairing a device, asked first. It holds the device it asks about.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct UnpairQuestion {
    pub host: ByteKey,
    pub name: String,
    pub platform: Platform,
    /// The other paired devices that can forget it too.
    pub others: Vec<String>,
    pub others_too: bool,
    /// What becomes of the sandboxes there.
    pub sandboxes: Option<String>,
    /// That no other device opens some of the person's secrets.
    pub secrets: Option<String>,
    pub turn_on: Offer,
    pub turn_off: Offer,
    /// Why the last try left it paired.
    pub failed: Option<NotTaken>,
    pub unpair: Offer,
    pub cancel: Offer,
}

/// What a lost device held of the person's sign-ins, keys and files. It was
/// taken off their other devices, but only replacing each where it came from
/// takes it back from whoever has the device.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReplaceView {
    pub title: String,
    pub detail: String,
    pub things: Vec<ReplaceRow>,
    pub done: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReplaceRow {
    pub name: String,
    pub detail: String,
    /// Opens the page it is replaced on; hidden where there is no one page.
    pub open: Offer,
}

/// Something done to the list that was not done.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DevicesProblem {
    pub change: ListChange,
    pub name: String,
    pub why: NotTaken,
    pub put_away: Offer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ListChange {
    Ignore,
    Restore,
    /// Taking off the list a device that unpaired this one.
    Remove,
}

pub(super) fn offer(act: DevicesAct, profile: &[u8]) -> Offer {
    Offer::Ready(Act::Devices(ByteKey(profile.to_vec()), act))
}
