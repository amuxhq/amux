//! The Usage part of the window: what is left of each provider account,
//! what the agents used, and the glance beside the rail.

use app_core::kit::{HostNews, Kind, Zone};
use app_core::usage::{Summed, UsagePage};
use app_core::{ActivityRange, LimitStanding, Offer, Page};
use app_desk::{DeskIntent, Rail};
use app_world::{Machine, SESSION, WEEK, World};
use ui_state::AgentKey;

use crate::desk::{Scene, Screens};
use crate::fleet::{HOUR, MAC, MINUTE, Window, repositories, said, titled};

const DAY: i64 = 24 * HOUR;
const ADA: &str = "ada@example.com";

/// One agent's work: where, as which provider and model, and how many
/// millions of tokens it used on each day of the week, the oldest first;
/// a model with no price where `model` is none of those priced.
struct Work {
    on: usize,
    provider: &'static str,
    folder: &'static str,
    title: &'static str,
    model: &'static str,
    days: [u64; 7],
}

const WEEK_OF_WORK: [Work; 5] = [
    Work {
        on: 0,
        provider: "claude",
        folder: "src/amux",
        title: "Retry the relay handshake",
        model: "claude-opus-5-5",
        days: [21, 34, 12, 4, 41, 38, 26],
    },
    Work {
        on: 0,
        provider: "claude",
        folder: "src/website",
        title: "Rewrite the pricing page",
        model: "claude-haiku-5-5",
        days: [3, 5, 2, 0, 8, 9, 6],
    },
    Work {
        on: 0,
        provider: "codex",
        folder: "src/amux",
        title: "Split the scheduler",
        model: "gpt-6.2-sol",
        days: [9, 14, 0, 0, 19, 23, 11],
    },
    Work {
        on: 0,
        provider: "codex",
        folder: "src/infra",
        title: "Rotate the certificates",
        model: "gpt-reserve",
        days: [4, 0, 0, 0, 7, 6, 3],
    },
    Work {
        on: 1,
        provider: "claude",
        folder: "srv/infra",
        title: "Nightly triage",
        model: "claude-sonnet-5-5",
        days: [4, 5, 4, 4, 5, 5, 4],
    },
];

/// A Mac and a build box paired with it.
struct Using {
    window: Window,
    mac: Machine,
    build_box: Machine,
}

fn using() -> Using {
    with_sandboxes(false)
}

fn with_sandboxes(on: bool) -> Using {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let build_box = w.machine("build-box");
    w.pair(mac, build_box);
    repositories(mac, &["src/amux", "src/website", "src/infra"]);
    repositories(build_box, &["srv/infra"]);
    mac.sandboxes(|at| at.on = on);
    let window = Window::at(w, mac);
    Using {
        window,
        mac,
        build_box,
    }
}

impl Using {
    /// The agents do `work`, a day at a time, until today; returns them in
    /// its order.
    fn work(&mut self, work: &[Work]) -> Vec<AgentKey> {
        let machines = [self.mac, self.build_box];
        let at = |on: usize| machines[on];
        let agents: Vec<AgentKey> = (work.iter())
            .map(|one| titled(at(one.on), one.provider, one.folder, one.title))
            .collect();
        // Nobody looks meanwhile: in front of somebody it reads the limits
        // again twice a minute, all week.
        self.window.app.host(HostNews::Foreground(false));
        for day in 0..7 {
            if day > 0 {
                self.window.w.advance(DAY);
            }
            for (one, agent) in work.iter().zip(&agents) {
                let millions = one.days[day];
                if millions > 0 {
                    at(one.on).agent_uses(agent, one.model, millions * 1_000_000);
                    at(one.on).agent_does(agent, &[said("Done for today.")]);
                }
            }
            self.window.w.settle();
        }
        self.window.app.host(HostNews::Foreground(true));
        self.window.w.settle();
        agents
    }

    /// When it is, in milliseconds from `minutes` on.
    fn after(&self, minutes: i64) -> i64 {
        self.window.app.now() + minutes * MINUTE
    }

    fn open(&mut self) {
        self.window.go(DeskIntent::OpenPage(Page::Usage));
    }

    fn page(&self) -> &UsagePage {
        let page = self.window.app.screen().pages.usage.as_ref();
        page.expect("Usage is open")
    }

    fn pick(&mut self, range: ActivityRange) {
        let mut ranges = self.page().ranges.iter();
        let line = ranges.find(|line| line.range == range);
        let pick = line.expect("it is offered").pick.clone();
        self.window.press(&pick);
    }

    fn open_account(&mut self, provider: &str) {
        let mut accounts = self.page().accounts.iter();
        let line = accounts.find(|line| line.account.provider == provider);
        let open = line.expect("it is listed").open.clone();
        self.window.press(&open);
    }
}

/// Claude's Max account well within its windows, Opus counted apart.
fn claude_fine(u: &mut Using) {
    let (five_hours, week) = (u.after(96), u.after(3_240));
    u.window.w.at_provider("claude", ADA, |account| {
        account.plan = "Max".to_owned();
        account.uses(SESSION, 29.0, five_hours);
        account.uses(WEEK, 54.0, week);
        let opus = wire::LimitWindow {
            minutes: WEEK,
            scope: "Opus".to_owned(),
            used_percent: 42.0,
            resets_at_ms: Some(week),
            ..Default::default()
        };
        account.windows.push(opus);
    });
}

pub const SCENES: &[Scene] = &[nearly_out, sandboxes, today, no_limits, blocked];

/// Codex's week nearly out with two resets to redeem, a week of work on
/// both devices, and the build box not answering for its part.
fn nearly_out(screens: &Screens) {
    let mut u = using();
    u.mac.signs_in_to("claude", ADA);
    u.mac.signs_in_to("codex", ADA);
    u.build_box.signs_in_to("claude", ADA);
    let agents = u.work(&WEEK_OF_WORK);
    claude_fine(&mut u);
    let (five_hours, week) = (u.after(110), u.after(2_410));
    u.window.w.at_provider("codex", ADA, |account| {
        account.plan = "Pro".to_owned();
        account.uses(SESSION, 66.0, five_hours);
        account.uses(WEEK, 91.0, week);
        account.gives_reset("first");
        account.gives_reset("second");
    });
    // The certificates are rotated, and their agent is gone.
    u.mac.delete(&agents[3]);
    u.window.w.settle();

    // The build box is asked as the page opens, and again as limits come
    // in, and answers neither.
    let held = (u.window.w).hold_request(&u.window.app, Kind::GetActivity, u.build_box);
    u.open();
    u.window.w.until_held(&held);
    let again = (u.window.w).hold_request(&u.window.app, Kind::GetActivity, u.build_box);
    u.window.w.advance(5_000);
    let codex = u
        .page()
        .accounts
        .iter()
        .find(|line| line.account.provider == "codex");
    let codex = &codex.expect("Codex is listed").account;
    assert_eq!(codex.limits[1].standing, LimitStanding::NearlyOut);
    let activity = u.page().shown_activity().expect("it was answered");
    assert_eq!(activity.missing, ["build-box"]);
    assert!(activity.used.unpriced);
    u.window.show(screens, "usage.overview");

    u.window.go(DeskIntent::OpenPage(Page::Fleet));
    let frame = &u.window.app.screen().frame;
    assert_eq!(frame.rail, Rail::Agents);
    let left = frame.usage.as_ref().expect("what is left is known");
    assert_eq!(left.nearest().expect("one has limits").provider, "codex");
    u.window.show(screens, "usage.glance");

    u.window.w.release(held);
    u.window.w.release(again);
    u.open();
    u.open_account("codex");
    u.pick(ActivityRange::Month);
    let account = u.page().open.as_ref().expect("an account is open");
    assert_eq!(account.resets.len(), 2);
    assert!(matches!(account.resets[0].redeem, Offer::Ready(_)));
    let activity = u.page().shown_activity().expect("it was answered");
    assert_eq!(activity.range, ActivityRange::Month);
    assert!(activity.agents.iter().any(|line| line.used.deleted));
    u.window.show(screens, "usage.account");
}

/// Two subscriptions, the companies the sandboxes run at beside this Mac and
/// the person's server, and a week of work, some of it in sandboxes that are
/// gone.
fn sandboxes(screens: &Screens) {
    let mut u = with_sandboxes(true);
    let atlas = u.window.w.server("atlas");
    u.window.w.pair(u.mac, atlas);
    u.mac.signs_in_to("claude", ADA);
    u.mac.signs_in_to("codex", ADA);
    u.build_box.signs_in_to("claude", ADA);
    u.work(&WEEK_OF_WORK);
    for (sandbox, name, tokens) in [(1, "fix-totals", 48_000_000), (2, "cart-tests", 31_000_000)] {
        u.mac.sandbox_used(&[sandbox; 16], name, "shop", tokens);
    }
    let (claude, codex) = (u.after(3_240), u.after(2_410));
    u.window.w.at_provider("claude", ADA, |account| {
        account.plan = "Max".to_owned();
        account.uses(WEEK, 54.0, claude);
    });
    u.window.w.at_provider("codex", ADA, |account| {
        account.plan = "Pro".to_owned();
        account.uses(WEEK, 91.0, codex);
    });
    let (here, now) = (u.mac.host_id(), u.window.app.now());
    u.mac.sandboxes(|at| at.charged(here, atlas.host_id(), now));
    u.window.w.settle();
    u.open();
    let charged = u.page().sandboxes.as_ref().expect("three charge");
    assert_eq!(charged.companies.len(), 3);
    let activity = u.page().shown_activity().expect("it was answered");
    assert!(activity.sandboxes);
    u.window.show(screens, "usage.sandboxes");
}

/// Accounts well within their limits, and a working day's use by the hour.
fn today(screens: &Screens) {
    let mut u = using();
    // It is 11:13 in the morning there as the day's work starts.
    u.window
        .app
        .host(HostNews::Zone(Zone::named("Pacific/Auckland")));
    u.mac.signs_in_to("claude", ADA);
    u.mac.signs_in_to("codex", ADA);
    let relay = titled(u.mac, "claude", "src/amux", "Retry the relay handshake");
    let scheduler = titled(u.mac, "codex", "src/amux", "Split the scheduler");
    let hours = [(6, 2), (9, 0), (3, 4), (0, 5), (11, 3), (8, 1), (4, 0)];
    for (n, (claude, codex)) in hours.into_iter().enumerate() {
        if n > 0 {
            u.window.w.advance(HOUR);
        }
        for (agent, model, millions) in [
            (&relay, "claude-opus-5-5", claude),
            (&scheduler, "gpt-6.2-sol", codex),
        ] {
            if millions > 0 {
                u.mac.agent_uses(agent, model, millions * 1_000_000);
                u.mac.agent_does(agent, &[said("That part is done.")]);
            }
        }
        u.window.w.settle();
    }
    claude_fine(&mut u);
    let (five_hours, week) = (u.after(150), u.after(5_100));
    u.window.w.at_provider("codex", ADA, |account| {
        account.plan = "Pro".to_owned();
        account.uses(SESSION, 12.0, five_hours);
        account.uses(WEEK, 23.0, week);
    });
    u.open();
    u.pick(ActivityRange::Today);
    let activity = u.page().shown_activity().expect("it was answered");
    assert_eq!(
        (activity.range, activity.summed),
        (ActivityRange::Today, Summed::Some)
    );
    u.window.show(screens, "usage.today");
}

/// Accounts paid by use, which have no limits.
fn no_limits(screens: &Screens) {
    let mut u = using();
    u.window.w.at_provider("claude", ADA, |account| {
        account.plan = "API key".to_owned();
        account.windows.clear();
    });
    u.window
        .w
        .at_provider("codex", "ops@example.com", |account| {
            account.plan = "Amazon Bedrock".to_owned();
            account.windows.clear();
        });
    u.mac.signs_in_to("claude", ADA);
    u.build_box.signs_in_to("codex", "ops@example.com");
    let work = [
        Work {
            on: 0,
            provider: "claude",
            folder: "src/amux",
            title: "Retry the relay handshake",
            model: "claude-sonnet-5-5",
            days: [4, 6, 3, 0, 7, 5, 2],
        },
        Work {
            on: 1,
            provider: "codex",
            folder: "srv/infra",
            title: "Tidy the alerts",
            model: "gpt-6.1-terra",
            days: [1, 2, 0, 0, 2, 3, 1],
        },
    ];
    u.work(&work);
    u.open();
    let accounts = &u.page().accounts;
    assert_eq!(accounts.len(), 2);
    assert!(accounts.iter().all(|line| line.account.limits.is_empty()));
    u.window.show(screens, "usage.no-limits");
}

/// Claude's five hours used up, so it refuses work until they reset.
fn blocked(screens: &Screens) {
    let mut u = using();
    u.mac.signs_in_to("claude", ADA);
    u.mac.signs_in_to("codex", ADA);
    u.work(&WEEK_OF_WORK[..3]);
    let (five_hours, week) = (u.after(47), u.after(3_240));
    u.window.w.at_provider("claude", ADA, |account| {
        account.plan = "Max".to_owned();
        account.uses(SESSION, 100.0, five_hours);
        account.windows[0].blocked = true;
        account.uses(WEEK, 63.0, week);
    });
    let (five_hours, week) = (u.after(150), u.after(5_100));
    u.window.w.at_provider("codex", ADA, |account| {
        account.plan = "Pro".to_owned();
        account.uses(SESSION, 12.0, five_hours);
        account.uses(WEEK, 23.0, week);
    });
    u.open();
    let claude = u
        .page()
        .accounts
        .iter()
        .find(|line| line.account.provider == "claude");
    let limit = &claude.expect("Claude is listed").account.limits[0];
    assert_eq!(limit.standing, LimitStanding::Blocked);
    u.window.show(screens, "usage.blocked");
}
