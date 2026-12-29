//! The Usage page: what is left of each provider account and what the agents
//! used, across overview, single account, today, no limits, and blocked.

use app_core::kit::{HostNews, Kind, Zone};
use app_core::usage::{Summed, UsagePage};
use app_core::{ActivityRange, AgentKey, LimitStanding, Offer};
use app_phone::{PhoneConfig, PhoneIntent, PhonePage};
use app_world::{Machine, SESSION, WEEK, World};

use crate::pocket::{
    ADA, DAY, HOUR, MAC, MINUTE, PHONE, Pocket, Scene, Screens, repositories, said, titled,
};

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

struct Using {
    p: Pocket,
    mac: Machine,
    build_box: Machine,
}

fn using() -> Using {
    with_sandboxes(false)
}

fn with_sandboxes(on: bool) -> Using {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    let build_box = w.machine("build-box");
    phone.sign_in(ADA);
    w.at_account(ADA, |a| a.pays = true);
    w.pair(phone, mac);
    w.pair(phone, build_box);
    repositories(mac, &["src/amux", "src/website", "src/infra"]);
    repositories(build_box, &["srv/infra"]);
    phone.sandboxes(|at| at.on = on);
    let p = Pocket::at(w, phone, PhoneConfig::android());
    Using { p, mac, build_box }
}

impl Using {
    fn work(&mut self, work: &[Work]) -> Vec<AgentKey> {
        let machines = [self.mac, self.build_box];
        let at = |on: usize| machines[on];
        let agents: Vec<AgentKey> = work
            .iter()
            .map(|one| titled(at(one.on), one.provider, one.folder, one.title))
            .collect();
        for day in 0..7 {
            if day > 0 {
                self.p.w.advance(DAY);
            }
            for (one, agent) in work.iter().zip(&agents) {
                let millions = one.days[day];
                if millions > 0 {
                    at(one.on).agent_uses(agent, one.model, millions * 1_000_000);
                    at(one.on).agent_does(agent, &[said("Done for today.")]);
                }
            }
            self.p.w.settle();
        }
        agents
    }

    fn after(&self, minutes: i64) -> i64 {
        self.p.app.now() + minutes * MINUTE
    }

    fn open(&mut self) {
        self.p.go(PhoneIntent::Open(PhonePage::Usage));
    }

    fn page(&self) -> &UsagePage {
        self.p
            .app
            .screen()
            .pages
            .usage
            .as_ref()
            .expect("Usage is open")
    }

    fn pick(&mut self, range: ActivityRange) {
        let pick = self
            .page()
            .ranges
            .iter()
            .find(|line| line.range == range)
            .expect("it is offered")
            .pick
            .clone();
        self.p.press(&pick);
    }

    fn open_account(&mut self, provider: &str) {
        let open = self
            .page()
            .accounts
            .iter()
            .find(|line| line.account.provider == provider)
            .expect("it is listed")
            .open
            .clone();
        self.p.press(&open);
    }
}

fn claude_fine(u: &mut Using) {
    let (five_hours, week) = (u.after(96), u.after(3_240));
    u.p.w.at_provider("claude", ADA, |account| {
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

fn nearly_out(screens: &Screens) {
    let mut u = using();
    u.mac.signs_in_to("claude", ADA);
    u.mac.signs_in_to("codex", ADA);
    u.build_box.signs_in_to("claude", ADA);
    let agents = u.work(&WEEK_OF_WORK);
    claude_fine(&mut u);
    let (five_hours, week) = (u.after(110), u.after(2_410));
    u.p.w.at_provider("codex", ADA, |account| {
        account.plan = "Pro".to_owned();
        account.uses(SESSION, 66.0, five_hours);
        account.uses(WEEK, 91.0, week);
        account.gives_reset("first");
        account.gives_reset("second");
    });
    u.mac.delete(&agents[3]);
    u.p.w.settle();

    let held = u.p.w.hold_request(&u.p.app, Kind::GetActivity, u.build_box);
    u.open();
    u.p.w.until_held(&held);
    let again = u.p.w.hold_request(&u.p.app, Kind::GetActivity, u.build_box);
    u.p.w.advance(5_000);
    let codex = &u
        .page()
        .accounts
        .iter()
        .find(|line| line.account.provider == "codex")
        .expect("Codex is listed")
        .account;
    assert_eq!(codex.limits[1].standing, LimitStanding::NearlyOut);
    let activity = u.page().shown_activity().expect("it was answered");
    assert_eq!(activity.missing, ["build-box"]);
    assert!(activity.used.unpriced);
    u.p.write(screens, "usage.overview");

    u.p.w.release(held);
    u.p.w.release(again);
    u.p.w.settle();
    u.open_account("codex");
    u.pick(ActivityRange::Month);
    let account = u.page().open.as_ref().expect("an account is open");
    assert_eq!(account.resets.len(), 2);
    assert!(matches!(account.resets[0].redeem, Offer::Ready(_)));
    let activity = u.page().shown_activity().expect("it was answered");
    assert_eq!(activity.range, ActivityRange::Month);
    assert!(activity.agents.iter().any(|line| line.used.deleted));
    u.p.write(screens, "usage.account");
}

/// Two subscriptions, the companies the sandboxes run at beside the person's
/// Mac and server, and a week of work, some of it in sandboxes that are gone.
fn sandboxes(screens: &Screens) {
    let mut u = with_sandboxes(true);
    let atlas = u.p.w.server("atlas");
    u.p.w.pair(u.p.phone, atlas);
    u.mac.signs_in_to("claude", ADA);
    u.mac.signs_in_to("codex", ADA);
    u.build_box.signs_in_to("claude", ADA);
    u.work(&WEEK_OF_WORK);
    for (sandbox, name, tokens) in [(1, "fix-totals", 48_000_000), (2, "cart-tests", 31_000_000)] {
        u.p.phone.sandbox_used(&[sandbox; 16], name, "shop", tokens);
    }
    let (claude, codex) = (u.after(3_240), u.after(2_410));
    u.p.w.at_provider("claude", ADA, |account| {
        account.plan = "Max".to_owned();
        account.uses(WEEK, 54.0, claude);
    });
    u.p.w.at_provider("codex", ADA, |account| {
        account.plan = "Pro".to_owned();
        account.uses(WEEK, 91.0, codex);
    });
    let (here, now) = (u.mac.host_id(), u.p.app.now());
    u.p.phone
        .sandboxes(|at| at.charged(here, atlas.host_id(), now));
    u.p.w.settle();
    u.open();
    let charged = u.page().sandboxes.as_ref().expect("three charge");
    assert_eq!(charged.companies.len(), 3);
    let activity = u.page().shown_activity().expect("it was answered");
    assert!(activity.sandboxes);
    u.p.write(screens, "usage.sandboxes");
}

fn today(screens: &Screens) {
    let mut u = using();
    u.p.app
        .host(HostNews::Zone(Zone::named("Pacific/Auckland")));
    u.mac.signs_in_to("claude", ADA);
    u.mac.signs_in_to("codex", ADA);
    let relay = titled(u.mac, "claude", "src/amux", "Retry the relay handshake");
    let scheduler = titled(u.mac, "codex", "src/amux", "Split the scheduler");
    let hours = [(6, 2), (9, 0), (3, 4), (0, 5), (11, 3), (8, 1), (4, 0)];
    for (n, (claude, codex)) in hours.into_iter().enumerate() {
        if n > 0 {
            u.p.w.advance(HOUR);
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
        u.p.w.settle();
    }
    claude_fine(&mut u);
    let (five_hours, week) = (u.after(150), u.after(5_100));
    u.p.w.at_provider("codex", ADA, |account| {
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
    u.p.write(screens, "usage.today");
}

fn no_limits(screens: &Screens) {
    let mut u = using();
    u.p.w.at_provider("claude", ADA, |account| {
        account.plan = "API key".to_owned();
        account.windows.clear();
    });
    u.p.w.at_provider("codex", "ops@example.com", |account| {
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
    u.p.write(screens, "usage.no-limits");
}

fn blocked(screens: &Screens) {
    let mut u = using();
    u.mac.signs_in_to("claude", ADA);
    u.mac.signs_in_to("codex", ADA);
    u.work(&WEEK_OF_WORK[..3]);
    let (five_hours, week) = (u.after(47), u.after(3_240));
    u.p.w.at_provider("claude", ADA, |account| {
        account.plan = "Max".to_owned();
        account.uses(SESSION, 100.0, five_hours);
        account.windows[0].blocked = true;
        account.uses(WEEK, 63.0, week);
    });
    let (five_hours, week) = (u.after(150), u.after(5_100));
    u.p.w.at_provider("codex", ADA, |account| {
        account.plan = "Pro".to_owned();
        account.uses(SESSION, 12.0, five_hours);
        account.uses(WEEK, 23.0, week);
    });
    u.open();
    let claude = u
        .page()
        .accounts
        .iter()
        .find(|line| line.account.provider == "claude")
        .expect("Claude is listed");
    assert_eq!(claude.account.limits[0].standing, LimitStanding::Blocked);
    u.p.write(screens, "usage.blocked");
}
