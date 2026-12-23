//! The panel an agent's model, effort, permission and mode are picked from.

use app_core::Act;
use app_core::card::{AgentSetting, CardAct};
use app_core::kit::{Edit, Words};
use app_desk::{Beside, NoModels, PickerAct, PickerRow, PickerView, PickerWay};
use wire::OfferedModel;
use wire::claude_input::Of as Asked;

use crate::card::{offers, with_offers};
use crate::support::{Desk, at_the_desk};

/// As the card's tests have it, with three models of one line, so that two
/// are older ones.
fn to_pick_from() -> Desk {
    let desk = with_offers(at_the_desk());
    let mut all = offers();
    let sonnets = ["5", "4", "3"].map(|version| OfferedModel {
        value: format!("sonnet-{version}"),
        display_name: format!("Sonnet {version}"),
        efforts: vec!["low".to_owned()],
        ..Default::default()
    });
    all.models.extend(sonnets);
    desk.studio.agent_offers(&desk.agent, &all);
    desk
}

impl Desk {
    fn picker(&self) -> &PickerView {
        let picker = self.app.screen().frame.picker.as_ref();
        picker.expect("the panel is open")
    }

    fn on_picker(&mut self, act: PickerAct) {
        self.app.press_stale(app_desk::DeskIntent::Picker(act));
        self.w.settle();
    }

    fn open_picker(&mut self, setting: AgentSetting) {
        let act = Act::Card(self.chat.clone(), CardAct::PickFrom(setting));
        self.app.press_stale(act);
        self.w.settle();
    }

    fn look_for(&mut self, text: &str) {
        let given = self.picker().words.clone();
        self.on_picker(PickerAct::Typed(Edit {
            rev: given.rev,
            start: 0,
            end: given.words.text.encode_utf16().count() as u32,
            words: Words::plain(text),
        }));
    }

    fn moves(&mut self, ways: &[PickerWay]) {
        for way in ways {
            self.on_picker(PickerAct::Move(*way));
        }
    }

    /// The names of the models, the one that is lit in brackets.
    fn models_listed(&self) -> String {
        let models = self.picker().models.iter();
        let mut said: Vec<String> = models
            .map(|it| match it.lit {
                true => format!("[{}]", it.choice.value),
                false => it.choice.value.clone(),
            })
            .collect();
        said.extend(self.picker().older.as_ref().map(|older| match older.lit {
            true => format!("[{} older]", older.count),
            false => format!("{} older", older.count),
        }));
        said.join(" ")
    }

    /// The same of what is beside them, what is in force with a star.
    fn beside(&self) -> String {
        let said = self.picker().beside.iter().map(|it| {
            let value = match &it.what {
                Beside::Effort(it) => &it.value,
                Beside::Permission(it) => &it.value,
                Beside::Mode(it) => &it.value,
            };
            let star = if it.chosen { "*" } else { "" };
            match it.lit {
                true => format!("[{value}{star}]"),
                false => format!("{value}{star}"),
            }
        });
        said.collect::<Vec<_>>().join(" ")
    }
}

const REST: &str = "default* acceptEdits bypassPermissions default* plan";

use PickerWay::{Down, Left, Right, Up};

#[test]
fn it_opens_at_what_it_was_opened_to_pick_and_afresh_each_time() {
    let mut desk = to_pick_from();
    assert!(desk.app.screen().frame.picker.is_none());
    desk.open_picker(AgentSetting::Model);
    assert_eq!(desk.models_listed(), "opus haiku sonnet-5 2 older");
    assert_eq!(desk.beside(), format!("low high* {REST}"));
    assert!(desk.picker().models[0].chosen);
    desk.look_for("haiku");
    desk.on_picker(PickerAct::Close);
    assert!(desk.app.screen().frame.picker.is_none());
    desk.open_picker(AgentSetting::Effort);
    assert_eq!(desk.models_listed(), "opus haiku sonnet-5 2 older");
    assert_eq!(desk.beside(), format!("low [high*] {REST}"));
    desk.moves(&[Up]);
    assert_eq!(desk.beside(), format!("[low] high* {REST}"));
}

#[test]
fn a_model_that_is_lit_shows_its_own_efforts_and_one_picked_there_picks_both() {
    let mut desk = to_pick_from();
    desk.open_picker(AgentSetting::Model);
    desk.on_picker(PickerAct::Point(PickerRow::Model("haiku".to_owned())));
    assert_eq!(desk.models_listed(), "opus [haiku] sonnet-5 2 older");
    assert_eq!(desk.beside(), format!("low {REST}"));
    let pick = desk.picker().beside[0].pick.clone();
    desk.app.press(&pick);
    desk.w.settle();
    let asked = desk.studio.asked_of(&desk.agent);
    assert!(
        matches!(&asked[..], [Asked::Model(_), Asked::Effort(_)]),
        "{asked:?}"
    );
    assert!(desk.app.screen().frame.picker.is_none());
}

#[test]
fn a_search_finds_older_models_too_and_return_picks_the_first() {
    let mut desk = to_pick_from();
    desk.open_picker(AgentSetting::Model);
    desk.look_for("  ");
    assert_eq!(desk.models_listed(), "opus haiku sonnet-5 2 older");
    desk.look_for(" Sonnet");
    assert_eq!(desk.models_listed(), "[sonnet-5] sonnet-4 sonnet-3");
    desk.look_for("gemini");
    assert_eq!(desk.models_listed(), "");
    assert_eq!(desk.picker().none, Some(NoModels::NoneFound));
    desk.on_picker(PickerAct::Enter);
    assert_eq!(desk.studio.asked_of(&desk.agent), []);
    desk.look_for("haiku");
    desk.on_picker(PickerAct::Enter);
    assert_eq!(desk.studio.asked_of(&desk.agent).len(), 1);
    assert!(desk.app.screen().frame.picker.is_none());
}

#[test]
fn the_arrows_go_down_a_column_and_across_and_stop_at_its_ends() {
    let mut desk = to_pick_from();
    desk.open_picker(AgentSetting::Model);
    desk.moves(&[Up]);
    assert_eq!(desk.models_listed(), "[opus] haiku sonnet-5 2 older");
    desk.moves(&[Down, Down, Down, Down]);
    assert_eq!(desk.models_listed(), "opus haiku sonnet-5 [2 older]");
    desk.on_picker(PickerAct::Enter);
    assert_eq!(
        desk.models_listed(),
        "opus haiku sonnet-5 sonnet-4 sonnet-3 [2 older]"
    );
    desk.moves(&[Up, Up, Up, Up, Up, Up, Right]);
    assert_eq!(desk.beside(), format!("low [high*] {REST}"));
    desk.moves(&[Down, Left, Left]);
    assert_eq!(
        desk.models_listed(),
        "[opus] haiku sonnet-5 sonnet-4 sonnet-3 2 older"
    );
}

#[test]
fn an_agent_that_offers_nothing_lists_no_model() {
    let mut desk = at_the_desk();
    desk.open_picker(AgentSetting::Model);
    assert_eq!(desk.picker().none, Some(NoModels::NoneListed));
    desk.moves(&[Down, Right, Left]);
    desk.on_picker(PickerAct::Enter);
    assert_eq!(desk.studio.asked_of(&desk.agent), []);
}
