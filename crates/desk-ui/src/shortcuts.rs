//! Every shortcut there is, read from the menu bar, for whoever has none in
//! sight.

use app_desk::{DeskScreen, Window};
use gui::el::{Align, El, Item, Offer, column, row, scroll, space, words};
use gui::text::span;
use gui::window::Shortcut;

use crate::controls::{dismiss, sheet};
use crate::screen::FromApp;
use crate::theme::*;
use crate::{Do, menus};

const TITLE: &str = "Keyboard Shortcuts";
const LINE_TALL: f32 = 26.0;
const APART: f32 = 28.0;
const COLUMN: f32 = 272.0;

/// The items of one menu that have a shortcut, under its name.
type Group = (String, Vec<(String, Shortcut)>);

/// With what putting them away does, while they are asked for.
pub fn shortcuts(desk: &DeskScreen, app: &FromApp) -> Option<(Option<Do>, El<Do>)> {
    let FromApp { around, opens, .. } = *app;
    if !app.shortcuts {
        return None;
    }
    let groups = groups(menus::all(desk, Window::Main, "amux", opens));
    let [width, height] = [around.width, around.height].map(|it| it as f32 / around.scale);
    // Clear of the title row, whose end has the window's own cross. A window
    // that small has none.
    let clear = if height < 360.0 { 16.0 } else { TITLE_ROW };
    let both = 2.0 * (COLUMN + APART) + APART;
    let shown = match width >= both {
        true => {
            let (left, right) = halves(groups);
            vec![left, right]
        }
        false => vec![groups],
    };
    let shown = shown.into_iter().map(|groups| {
        let groups = groups.into_iter().map(|it| group(it, opens.mac));
        column(groups.collect::<Vec<_>>())
            .gap(18.0)
            .width(COLUMN)
            .stiff()
    });
    let title = words(span(TITLE, READING.weight(SEMIBOLD), TEXT));
    let top = row([title, space(), dismiss(Offer::Ready(Do::Shortcuts))]).pad_xy(APART, 0.0);
    let all = row(shown.collect::<Vec<_>>())
        .gap(APART)
        .cross(Align::Start)
        .pad_xy(APART, 0.0);
    let shown = sheet(
        TITLE,
        column([top, scroll("shortcuts", column([all])).fades(RAISED)])
            .gap(16.0)
            .pad_xy(0.0, 20.0)
            .most_height(height - 2.0 * clear),
    );
    Some((Some(Do::Shortcuts), shown))
}

fn groups(bar: Vec<Item<Do>>) -> Vec<Group> {
    let keyed = |item| match item {
        Item::Do(it) => it
            .shortcut
            .map(|keys| (it.name.trim_end_matches('…').to_owned(), keys)),
        Item::Edit {
            name,
            shortcut: Some(keys),
            ..
        }
        | Item::Words {
            name,
            shortcut: Some(keys),
            ..
        } => Some((name.trim_end_matches('…').to_owned(), keys)),
        _ => None,
    };
    let under = bar.into_iter().filter_map(|item| match item {
        Item::Under(name, items) => Some((
            name,
            items.into_iter().filter_map(keyed).collect::<Vec<_>>(),
        )),
        _ => None,
    });
    under.filter(|(_, items)| !items.is_empty()).collect()
}

/// Side by side, about as tall as each other.
fn halves(mut groups: Vec<Group>) -> (Vec<Group>, Vec<Group>) {
    let tall = |groups: &[Group]| {
        groups
            .iter()
            .map(|(_, items)| items.len() + 2)
            .sum::<usize>()
    };
    let uneven = |at: &usize| tall(&groups[..*at]).abs_diff(tall(&groups[*at..]));
    let at = (0..=groups.len()).min_by_key(uneven).unwrap_or(0);
    let right = groups.split_off(at);
    (groups, right)
}

fn group((name, items): Group, mac: bool) -> El<Do> {
    let heading = words(span(name, SMALL.weight(MEDIUM), SECONDARY)).lines(1);
    let items = items.into_iter().map(|(name, keys)| {
        row([
            words(span(name, BODY, TEXT)).lines(1).grow(),
            words(span(keys.said(mac), BODY, SECONDARY))
                .lines(1)
                .stiff(),
        ])
        .gap(12.0)
        .height(LINE_TALL)
    });
    let items = column(items.collect::<Vec<_>>());
    column([heading, items]).gap(4.0)
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::title::OpensIn;

    #[test]
    fn it_lists_the_way_to_the_next_agent_as_the_system_writes_it() {
        for (mac, keys) in [(true, "⌥⌘↓"), (false, "Alt+Down")] {
            let opens = OpensIn {
                editors: Rc::default(),
                picked: None,
                mac,
            };
            let all = groups(menus::all(
                &DeskScreen::default(),
                Window::Main,
                "amux",
                &opens,
            ));
            let mut all = all.into_iter().flat_map(|(_, items)| items);
            let next = all.find(|(name, _)| name == "Next Agent");
            assert_eq!(next.map(|(_, its)| its.said(mac)).as_deref(), Some(keys));
        }
    }
}
