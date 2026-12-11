//! The Usage screen as the storybook and the tests draw it: accounts and
//! activity set around one afternoon, the same ones the apps' storybooks
//! show.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ui_state::{AgentKey, FleetState};
use ui_view::{
    AccountActivity, AccountOn, ActivityBar, ActivityRange, ActivitySummary, ActivityView,
    AgentUse, LimitStanding, LimitView, ModelUse, PaceView, ProviderPart, Repository,
    RepositoryUse, ResetView, UsageAccount, UsageRing, UsageView, UsedView,
};
use wire::ByteKey;

use crate::Theme;
use crate::chat::feed::local_time;
use crate::usage_screen::{UsageEffect, UsageScreen};

/// When every scene is drawn: Thursday 10 December 2026, 16:05 UTC.
pub const NOW: i64 = 1_796_918_700_000;

const MINUTE: i64 = 60_000;
const CLAUDE: u8 = 1;
const CODEX: u8 = 2;
const ANTIGRAVITY: u8 = 3;
const KEY: u8 = 4;
const BEDROCK: u8 = 5;

/// The Usage screen, over a fleet that still has none of its agents.
pub struct UsageScene {
    pub screen: UsageScreen,
    pub fleet: FleetState,
}

impl UsageScene {
    fn new(usage: UsageView, missing: &[&str]) -> UsageScene {
        let mut screen = UsageScreen::new(usage.clone());
        for range in [
            ActivityRange::Today,
            ActivityRange::Week,
            ActivityRange::Month,
        ] {
            screen.answered(activity(&usage, range, missing));
        }
        UsageScene {
            screen,
            fleet: FleetState::new(),
        }
    }

    pub fn draw(&mut self, frame: &mut Frame<'_>, area: Rect, theme: Theme) {
        self.screen.draw(frame, area, &self.fleet, None, NOW, theme);
    }

    /// A key pressed on the screen, as the person would press it.
    pub fn key(&mut self, key: impl Into<KeyEvent>) -> Vec<UsageEffect> {
        self.screen.key(key.into(), &self.fleet)
    }
}

/// Every account, Codex's week nearly out, with one device that did not
/// answer.
pub fn overview() -> UsageScene {
    UsageScene::new(nearly_out(), &["build-box"])
}

/// Codex's own page over the last thirty days, with two resets to redeem.
pub fn account() -> UsageScene {
    let mut scene = UsageScene::new(nearly_out(), &[]);
    for key in [KeyCode::Down, KeyCode::Enter, KeyCode::Right] {
        scene.key(key);
    }
    scene
}

/// Everyone well within their limits, and today by the hour.
pub fn today() -> UsageScene {
    let mut scene = UsageScene::new(
        view(vec![claude(), antigravity()], 0, LimitStanding::Fine),
        &[],
    );
    scene.key(KeyCode::Left);
    scene
}

/// Paid by use alone, so there is no level to show.
pub fn no_limits() -> UsageScene {
    UsageScene::new(
        UsageView {
            ring: None,
            accounts: vec![api_key(), bedrock()],
            activity_mark: 1,
        },
        &[],
    )
}

/// Claude's five hours used up, so it refuses work until they reset.
pub fn blocked() -> UsageScene {
    let mut spent = claude();
    spent.limits[0] = limit(300, "", 0, LimitStanding::Blocked, Some(47), None, None);
    spent.tightest = Some(0);
    UsageScene::new(
        view(vec![spent, antigravity()], 0, LimitStanding::Blocked),
        &[],
    )
}

/// Codex's week nearly out, with two resets to redeem.
pub fn nearly_out() -> UsageView {
    view(
        vec![claude(), codex(), antigravity(), api_key()],
        1,
        LimitStanding::NearlyOut,
    )
}

fn view(accounts: Vec<UsageAccount>, ring: usize, standing: LimitStanding) -> UsageView {
    let left = accounts[ring].tightest().map(|limit| limit.left_percent);
    UsageView {
        ring: Some(UsageRing {
            account: ring as u32,
            left_percent: left.unwrap_or_default(),
            next_left_percent: None,
            standing,
        }),
        accounts,
        activity_mark: 1,
    }
}

fn claude() -> UsageAccount {
    use LimitStanding::Fine;
    UsageAccount {
        limits: vec![
            limit(300, "", 71, Fine, Some(96), Some(32), None),
            limit(10_080, "", 46, Fine, Some(3_240), Some(32), None),
            limit(10_080, "Opus", 58, Fine, Some(3_240), Some(32), None),
        ],
        tightest: Some(1),
        ..signed_in(CLAUDE, "claude", "Claude", "Max")
    }
}

fn codex() -> UsageAccount {
    use LimitStanding::{Fine, NearlyOut};
    let reset = |id: &str, days: i64| ResetView {
        id: id.to_owned(),
        kind: "Full reset (Weekly + 5 hr)".to_owned(),
        expires_at_ms: Some(NOW + days * 1_440 * MINUTE),
    };
    UsageAccount {
        limits: vec![
            limit(300, "", 34, Fine, Some(110), Some(37), Some(62)),
            limit(10_080, "", 9, NearlyOut, Some(2_410), Some(24), Some(780)),
        ],
        tightest: Some(1),
        resets: vec![reset("first", 12), reset("second", 26)],
        ..signed_in(CODEX, "codex", "Codex", "Pro")
    }
}

fn antigravity() -> UsageAccount {
    use LimitStanding::Fine;
    UsageAccount {
        limits: vec![
            limit(300, "", 100, Fine, None, None, None),
            limit(10_080, "", 88, Fine, Some(7_900), Some(78), None),
        ],
        tightest: Some(1),
        ..signed_in(ANTIGRAVITY, "antigravity", "Antigravity", "Google AI Pro")
    }
}

fn api_key() -> UsageAccount {
    UsageAccount {
        email: String::new(),
        on: AccountOn::Device {
            name: "build-box".to_owned(),
        },
        ..signed_in(KEY, "claude", "Claude", "API key")
    }
}

fn bedrock() -> UsageAccount {
    UsageAccount {
        email: String::new(),
        on: AccountOn::ThisDevice,
        ..signed_in(BEDROCK, "codex", "Codex", "Amazon Bedrock")
    }
}

fn signed_in(key: u8, provider: &str, name: &str, plan: &str) -> UsageAccount {
    UsageAccount {
        key: ByteKey(vec![key]),
        provider: provider.to_owned(),
        provider_name: name.to_owned(),
        email: "ada@example.com".to_owned(),
        workspace: None,
        plan: plan.to_owned(),
        on: AccountOn::AnyDevice,
        signed_in: true,
        limits: Vec::new(),
        tightest: None,
        read_at_ms: Some(NOW - 2 * MINUTE),
        resets: Vec::new(),
        redeem_on: Some(ByteKey(b"desk".to_vec())),
        tokens_7d: 0,
    }
}

/// `resets`, `empties`: minutes from now.
fn limit(
    minutes: u32,
    scope: &str,
    left: u8,
    standing: LimitStanding,
    resets: Option<i64>,
    even: Option<u8>,
    empties: Option<i64>,
) -> LimitView {
    let after = |minutes: i64| NOW + minutes * MINUTE;
    LimitView {
        minutes,
        scope: scope.to_owned(),
        left_percent: left,
        standing,
        resets_at_ms: resets.map(after),
        pace: even.map(|even_left_percent| PaceView {
            even_left_percent,
            empties_at_ms: empties.map(after),
        }),
    }
}

/// One agent's work, which every way the page folds it adds up from.
struct Work {
    account: u8,
    provider: (&'static str, &'static str, u32),
    model: &'static str,
    repository: (&'static str, u32),
    agent: &'static str,
    device: Option<&'static str>,
    deleted: bool,
    /// Dollars a million tokens, all in; None for a model with no price.
    price: Option<f64>,
    /// Millions of tokens in each bar, over and over.
    shape: [u64; 7],
}

const WORK: [Work; 7] = {
    const CLAUDE_CODE: (&str, &str, u32) = ("claude", "Claude", 0xD97757);
    const CODEX_CLI: (&str, &str, u32) = ("codex", "Codex", 0x338CF0);
    const AMUX: (&str, u32) = ("amux", 0x4F6BD8);
    const INFRA: (&str, u32) = ("infra", 0x2E8B74);
    const SITE: (&str, u32) = ("site", 0xB4508C);
    [
        Work {
            account: CLAUDE,
            provider: CLAUDE_CODE,
            model: "Opus 5.5",
            repository: AMUX,
            agent: "Retry the relay handshake",
            device: None,
            deleted: false,
            price: Some(1.4),
            shape: [21, 34, 12, 4, 41, 38, 26],
        },
        Work {
            account: CLAUDE,
            provider: CLAUDE_CODE,
            model: "Haiku 5.5",
            repository: SITE,
            agent: "Rewrite the pricing page",
            device: None,
            deleted: false,
            price: Some(0.2),
            shape: [3, 5, 2, 0, 8, 9, 6],
        },
        Work {
            account: CODEX,
            provider: CODEX_CLI,
            model: "GPT-6.2 Sol",
            repository: AMUX,
            agent: "Split the scheduler",
            device: None,
            deleted: false,
            price: Some(1.1),
            shape: [9, 14, 0, 0, 19, 23, 11],
        },
        Work {
            account: CODEX,
            provider: CODEX_CLI,
            model: "GPT Reserve",
            repository: INFRA,
            agent: "Rotate the certificates",
            device: Some("build-box"),
            deleted: true,
            price: None,
            shape: [4, 0, 0, 0, 7, 6, 3],
        },
        Work {
            account: ANTIGRAVITY,
            provider: ("antigravity", "Antigravity", 0x00A380),
            model: "Gemini 3.5 Pro",
            repository: SITE,
            agent: "Check the copy",
            device: None,
            deleted: false,
            price: Some(0.8),
            shape: [0, 1, 0, 0, 2, 1, 0],
        },
        Work {
            account: KEY,
            provider: CLAUDE_CODE,
            model: "Sonnet 5.5",
            repository: INFRA,
            agent: "Nightly triage",
            device: Some("build-box"),
            deleted: false,
            price: Some(0.6),
            shape: [4, 5, 4, 4, 5, 5, 4],
        },
        Work {
            account: BEDROCK,
            provider: CODEX_CLI,
            model: "openai.gpt-6",
            repository: INFRA,
            agent: "Tidy the alerts",
            device: None,
            deleted: false,
            price: None,
            shape: [1, 2, 0, 0, 2, 3, 1],
        },
    ]
};

impl Work {
    fn tokens(&self, range: ActivityRange, bar: usize, bars: usize) -> u64 {
        let shape = |at: usize| self.shape[at % self.shape.len()] * 1_000_000;
        match range {
            // Work from eight until the hour it is.
            ActivityRange::Today if (8..=16).contains(&bar) => shape(bar) / 7,
            ActivityRange::Today => 0,
            ActivityRange::Week | ActivityRange::Month => shape(bar + 35 - bars),
        }
    }
}

fn used<'a>(work: impl Iterator<Item = (&'a Work, u64)>) -> UsedView {
    let (mut tokens, mut dollars, mut priced, mut unpriced) = (0, 0.0, false, false);
    for (work, millions) in work.filter(|(_, tokens)| *tokens > 0) {
        tokens += millions;
        dollars += millions as f64 * work.price.unwrap_or_default();
        match work.price {
            Some(_) => priced = true,
            None => unpriced = true,
        }
    }
    UsedView {
        tokens,
        output_tokens: tokens / 80,
        cached_percent: (tokens > 0).then_some(91),
        cost_micros: priced.then_some(dollars as u64),
        unpriced,
        work_ms: tokens * 36 / 100,
    }
}

fn starts(range: ActivityRange) -> Vec<i64> {
    use jiff::ToSpan as _;
    let midnight = local_time(NOW)
        .and_then(|now| now.start_of_day().ok())
        .expect("the scenes' day has a start");
    let spans: Vec<jiff::Span> = match range {
        ActivityRange::Today => (0..24).map(|hour| hour.hours()).collect(),
        ActivityRange::Week => (-6..=0).map(|day| day.days()).collect(),
        ActivityRange::Month => (-29..=0).map(|day| day.days()).collect(),
    };
    spans
        .into_iter()
        .filter_map(|span| midnight.checked_add(span).ok())
        .map(|at| at.timestamp().as_millisecond())
        .collect()
}

fn summary(work: &[&Work], range: ActivityRange) -> ActivitySummary {
    let starts = starts(range);
    let bars = starts.len();
    let over = |work: &[&Work], at: std::ops::Range<usize>| {
        used(work.iter().map(|work| {
            (
                *work,
                at.clone().map(|bar| work.tokens(range, bar, bars)).sum(),
            )
        }))
    };
    let parts = |at: std::ops::Range<usize>| {
        let mut parts: Vec<ProviderPart> = Vec::new();
        for (provider, name, colour) in work.iter().map(|work| work.provider) {
            if parts.iter().any(|part| part.provider == provider) {
                continue;
            }
            let its: Vec<&Work> = work
                .iter()
                .copied()
                .filter(|work| work.provider.0 == provider)
                .collect();
            parts.push(ProviderPart {
                provider: provider.to_owned(),
                provider_name: name.to_owned(),
                colour,
                used: over(&its, at.clone()),
            });
        }
        parts.retain(|part| part.used.tokens > 0);
        parts
    };
    let repository = |(name, colour): (&str, u32)| Repository {
        key: format!("github.com/ada/{name}"),
        name: name.to_owned(),
        mark: name[..2].to_owned(),
        tint: 0,
        colour,
    };
    let mut models: Vec<ModelUse> = work
        .iter()
        .map(|work| ModelUse {
            provider: work.provider.0.to_owned(),
            name: work.model.to_owned(),
            used: over(&[work], 0..bars),
        })
        .collect();
    let mut repositories: Vec<RepositoryUse> = Vec::new();
    for at in work.iter().map(|work| work.repository) {
        let its: Vec<&Work> = work
            .iter()
            .copied()
            .filter(|work| work.repository == at)
            .collect();
        let of = RepositoryUse {
            repository: repository(at),
            agents: its.len() as u32,
            used: over(&its, 0..bars),
        };
        if !repositories.contains(&of) {
            repositories.push(of);
        }
    }
    let mut agents: Vec<AgentUse> = work
        .iter()
        .map(|work| AgentUse {
            agent: AgentKey {
                host: b"desk".to_vec(),
                agent: work.agent.as_bytes().to_vec(),
            },
            provider: work.provider.0.to_owned(),
            name: work.agent.to_owned(),
            repository: Some(repository(work.repository)),
            device: work.device.map(str::to_owned),
            deleted: work.deleted,
            used: over(&[work], 0..bars),
        })
        .collect();
    models.sort_by_key(|of| std::cmp::Reverse(of.used.tokens));
    repositories.sort_by_key(|of| std::cmp::Reverse(of.used.tokens));
    agents.sort_by_key(|of| std::cmp::Reverse(of.used.tokens));
    ActivitySummary {
        used: over(work, 0..bars),
        bars: starts
            .iter()
            .enumerate()
            .map(|(at, starts_at_ms)| ActivityBar {
                starts_at_ms: *starts_at_ms,
                parts: parts(at..at + 1),
            })
            .collect(),
        providers: parts(0..bars),
        models,
        repositories,
        agents,
    }
}

fn activity(usage: &UsageView, range: ActivityRange, missing: &[&str]) -> ActivityView {
    let of = |keys: &[ByteKey]| -> Vec<&Work> {
        WORK.iter()
            .filter(|work| keys.iter().any(|key| key.0 == [work.account]))
            .collect()
    };
    let keys: Vec<ByteKey> = usage
        .accounts
        .iter()
        .map(|account| account.key.clone())
        .collect();
    ActivityView {
        range,
        all: summary(&of(&keys), range),
        accounts: keys
            .iter()
            .map(|key| AccountActivity {
                key: key.clone(),
                activity: summary(&of(std::slice::from_ref(key)), range),
            })
            .collect(),
        devices: 3,
        missing: missing.iter().map(|name| (*name).to_owned()).collect(),
    }
}
