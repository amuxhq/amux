//! What an agent runs on, to be picked from: the inside of a sheet. A pick is
//! sent at once, and its mark moves when the agent says it has changed.

use app_core::kit::ChatId;
use app_phone::PhoneScreen;
use gui::el::{El, Offer, column, maybe, nothing};
use ui_parts::said::offer;
use ui_parts::writing;

use crate::FromApp;
use crate::controls::segmented;
use crate::does::Do;
use crate::look::*;
use crate::rows::{AFTER_LEAD, action, choice, group, margin, page, said, section};

/// What an agent says of something no list of its provider's has.
const REPORTED: &str = "Reported by the agent";

/// One thing that can be picked.
struct Choice<'a> {
    name: String,
    under: &'a str,
    warns: bool,
    picked: bool,
    older: bool,
    does: Offer<Do>,
}

pub fn settings(screen: &PhoneScreen, id: &ChatId, app: &FromApp) -> El<Do> {
    let chat = screen.chats.get(id);
    let Some((chat, view)) = chat.and_then(|chat| Some((chat, chat.card.as_ref()?))) else {
        return nothing();
    };
    let look = app.look;
    let runs = &view.runs_on;
    let under = |unlisted: bool, said| if unlisted { REPORTED } else { said };
    let models = runs.models.iter().map(|it| Choice {
        name: it.choice.display_name.clone(),
        under: under(it.choice.unlisted, &it.choice.description),
        warns: false,
        picked: it.choice.current,
        older: it.choice.older,
        does: offer(&it.pick),
    });
    let permissions = runs.permissions.iter().map(|it| Choice {
        name: writing::permission(&it.choice).to_owned(),
        under: writing::permission_detail(&it.choice),
        warns: it.choice.never_asks,
        picked: it.choice.current,
        older: false,
        does: offer(&it.pick),
    });
    let modes = runs.modes.iter().map(|it| Choice {
        name: it.choice.display_name.clone(),
        under: under(it.choice.unlisted, ""),
        warns: false,
        picked: it.choice.current,
        older: false,
        does: offer(&it.pick),
    });
    let efforts = runs.efforts.iter().map(|it| Choice {
        name: writing::effort(&it.choice.value),
        under: "",
        warns: false,
        picked: it.choice.current,
        older: false,
        does: offer(&it.pick),
    });
    let provider = chat.agent.card.as_ref().map(|it| &*it.provider_name);
    let provider = provider.filter(|it| !it.is_empty());
    let asks = provider.map_or("Permissions".to_owned(), |it| format!("{it} permissions"));
    page(
        app,
        "agent settings",
        [
            list(app, "Model", models.collect()),
            effort(look, app, efforts.collect()),
            list(app, &asks, permissions.collect()),
            list(app, "Mode", modes.collect()),
        ],
    )
}

fn list(app: &FromApp, title: &str, all: Vec<Choice>) -> El<Do> {
    let look = app.look;
    // Where nothing else can be picked now, what it runs on is only said.
    if !all.iter().any(|it| it.does != Offer::Hidden) {
        let now = all.into_iter().find(|it| it.picked);
        return maybe(now, |now| {
            let now = said(look, &now.name, look.body, INK, Some(now.under));
            column([section(look, title, None), margin([now])]).gap(8.0)
        });
    }
    let (older, newest): (Vec<_>, Vec<_>) = all.into_iter().partition(|it| it.older);
    let open = app.unfolded.contains("older models");
    let fold = (!older.is_empty()).then(|| {
        action(look, None, "Older models", MUTED)
            .held(HELD)
            .on(open)
            .press(Offer::Ready(Do::Fold("older models".to_owned())))
    });
    let older = older.into_iter().filter(|_| open);
    let rows = newest.into_iter().map(|it| one(look, it));
    let rows = rows.chain(fold).chain(older.map(|it| one(look, it)));
    column([
        section(look, title, None),
        group(look, AFTER_LEAD, rows.collect::<Vec<_>>()),
    ])
    .gap(8.0)
}

fn one(look: &Look, it: Choice) -> El<Do> {
    let ink = if it.warns { REMOVED } else { INK };
    let under = Some(it.under).filter(|it| !it.is_empty());
    choice(look, &it.name, under, ink, it.picked, stays(it.does))
}

/// The one picked is on screen, though there is nothing for it to do.
fn stays(does: Offer<Do>) -> Offer<Do> {
    match does {
        Offer::Hidden => Offer::Off("It is this now".to_owned()),
        does => does,
    }
}

fn effort(look: &Look, app: &FromApp, all: Vec<Choice>) -> El<Do> {
    if all.is_empty() {
        return nothing();
    }
    if look.stacks() || all.len() > 5 || !all.iter().any(|it| it.does != Offer::Hidden) {
        return list(app, "Effort", all);
    }
    let each = all.iter();
    let each = each.map(|it| (&*it.name, it.picked, stays(it.does.clone())));
    column([
        section(look, "Effort", None),
        margin([segmented(look, "Effort", each)]),
    ])
    .gap(8.0)
}
