//! The sandboxes every app's storybook shows: boat is connected, and has
//! sandboxes of two repositories.

use ui_state::AgentKey;
use wire::program_sign_in_card::State;
use wire::sandboxes_on_host::Standing;
use wire::shared_file_name::Name;
use wire::to_replace::What;
use wire::{
    SandboxPower, SandboxSize, SandboxStatus, SandboxStep, SandboxTrouble, SetUpProposal,
    SetUpScript,
};

use super::Sandboxes;
use crate::secrets::{VAULT, secret};
use crate::{Machine, Step, World};

pub const SHOP: &str = "github.com/acme/shop";
pub const SITE: &str = "github.com/acme/website";
const BOAT: &[u8] = b"boat";

fn size(memory_gb: u32, cpus: u32) -> SandboxSize {
    SandboxSize { cpus, memory_gb }
}

fn signed_in(program: &str) -> wire::ProgramSignInStatus {
    wire::ProgramSignInStatus {
        program: program.to_owned(),
        works: true,
        ..Default::default()
    }
}

fn repository(address: &str) -> wire::SandboxRepositoryStatus {
    wire::SandboxRepositoryStatus {
        address: address.to_owned(),
        at: vec![wire::RepositoryAtProvider {
            sandbox_provider_id: BOAT.to_vec(),
            copy_made_at_ms: Some(0),
            ..wire::RepositoryAtProvider::default()
        }],
        set_up: Some(wire::SharedSetUpScript {
            script: Some(set_up("")),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// How shop is set up, with a `line` more than it once was.
fn set_up(line: &str) -> SetUpScript {
    SetUpScript {
        setup: format!(
            "set -e\nmise install\ndocker compose up -d --wait postgres redis\n{line}bundle \
             install\nyarn install --immutable\nbin/rails db:prepare\n"
        ),
        resume: String::new(),
    }
}

/// `agent` in this sandbox proposes how shop is set up, which it is not
/// ([`Sandboxes::shop_is_not_set_up`]).
pub fn proposes(sandbox: &mut SandboxStatus, agent: &[u8]) {
    let summary = "Installs Ruby and Node, runs Postgres and Redis, and fills the database. \
                   Paying at checkout won’t work without a Stripe key.";
    sandbox.proposal = Some(SetUpProposal {
        number: 1,
        agent_id: agent.to_vec(),
        script: Some(set_up("")),
        summary: summary.to_owned(),
        ..SetUpProposal::default()
    });
}

/// `agent` in this sandbox proposes another line for how shop is set up.
pub fn proposes_a_change(sandbox: &mut SandboxStatus, agent: &[u8]) {
    let summary = "Product photos are resized with libvips now, and new sandboxes don’t have it.";
    sandbox.proposal = Some(SetUpProposal {
        number: 1,
        agent_id: agent.to_vec(),
        script: Some(set_up("sudo apt-get install -y libvips\n")),
        summary: summary.to_owned(),
        ..SetUpProposal::default()
    });
}

/// `agent` in this sandbox added a key that later sandboxes need.
pub fn proposes_a_key(sandbox: &mut SandboxStatus, agent: &[u8]) {
    let summary = "Checkout pays with Stripe now, and new sandboxes don’t have its key.";
    sandbox.proposal = Some(SetUpProposal {
        number: 1,
        agent_id: agent.to_vec(),
        summary: summary.to_owned(),
        ..SetUpProposal::default()
    });
    sandbox.proposal_adds = vec![wire::AddedNames {
        path: ".env".to_owned(),
        names: vec!["STRIPE_KEY".to_owned()],
    }];
}

/// What the person tells every agent.
pub const TOLD: &str = "# How I work\n\n\
     Keep answers short. Say what you changed and what you did not check.\n\n\
     - Run the tests of what you touched, not all of them.\n\
     - Never force-push.\n\
     - Commits say why, in a sentence.\n";

/// The shop's own `.env`, with keys that open nothing.
pub const ENV: &str = "# Ask Ada before changing these\n\
     PORT=3000\n\
     RAILS_ENV=development\n\
     DATABASE_URL=postgres://shop:kfw83nx02@localhost/shop\n\
     STRIPE_KEY=sk_test_4eC39HqLyjWDarjtT1zdp7dc\n\
     RESEND_API_KEY=re_8XyQ2vLmN4pRsTuV\n\
     FEATURE_NEW_CART=true\n";

/// So long ago, by the clock on the wall, which says when a file was changed.
fn ago(hours: i64) -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |now| now.as_millis() as i64) - hours * 60 * 60 * 1000
}

impl Sandboxes {
    /// The person has instructions and skills in amux.
    pub fn told(&mut self) {
        let skill = |name: &str, description: &str, scripts| wire::SharedSkill {
            name: name.to_owned(),
            description: description.to_owned(),
            files: scripts + 1,
            scripts,
        };
        self.said.personal = Some(wire::PersonalStatus {
            has_instructions: true,
            changed_at_ms: ago(30),
            skills: vec![
                skill("handoff", "Sums up a chat for the next one", 0),
                skill("release", "Cuts a release and says what is in it", 2),
                skill("review", "Reviews a branch before it is merged", 1),
            ],
        });
        let instructions = Name::Instructions(wire::Instructions {});
        self.texts.push((instructions, TOLD.to_owned()));
        let release = Name::Skill(wire::SkillFile {
            skill: "release".to_owned(),
            path: "SKILL.md".to_owned(),
        });
        let text = "---\nname: release\ndescription: Cuts a release and says what is in it\n---\n\n\
                    Run `scripts/check` first. It must say nothing.\n";
        self.texts.push((release, text.to_owned()));
    }

    /// The agents of the device in hand are told two different things, and
    /// have skills, one of them too large.
    pub fn to_import(&mut self) {
        let text = |path: &str, contents: &str| wire::FoundText {
            path: path.to_owned(),
            contents: contents.to_owned(),
            refused_because: String::new(),
        };
        let skill = |name: &str, description: &str, refused: &str| wire::FoundSkill {
            name: name.to_owned(),
            description: description.to_owned(),
            bytes: 2_000,
            refused_because: refused.to_owned(),
        };
        self.personal = wire::FindPersonalResponse {
            texts: vec![
                text(".claude/CLAUDE.md", TOLD),
                text(
                    ".codex/AGENTS.md",
                    "# For Codex\n\nAsk before you install.\n",
                ),
            ],
            skills: vec![
                skill("handoff", "Sums up a chat for the next one", ""),
                skill("release", "Cuts a release and says what is in it", ""),
                skill("screenshots", "", "It is larger than 1 MB"),
            ],
        };
    }

    /// Boat is connected, every program is signed in, and both repositories
    /// are set up.
    pub fn all_well(&mut self) {
        self.on = true;
        self.said.providers = vec![wire::SandboxProviderStatus {
            sandbox_provider_id: BOAT.to_vec(),
            kind: wire::SandboxProviderKind::Boat as i32,
            label: "ada@example.com".to_owned(),
            sizes: vec![size(8, 4), size(16, 8), size(32, 16)],
            default_size: Some(size(8, 4)),
            resizes: true,
            usage: Some(wire::SandboxProviderUsage {
                billing_url: "https://boat.dev/dashboard?tab=billing".to_owned(),
                ..Default::default()
            }),
            ..Default::default()
        }];
        self.said.sign_ins = ["claude", "codex", "github"].map(signed_in).into();
        self.said.repositories = vec![repository(SHOP), repository(SITE)];
        let pull = |number, title: &str, branch: &str, from_outside| wire::StartPullRequest {
            number,
            title: title.to_owned(),
            branch: branch.to_owned(),
            from_outside,
            comments: 2,
            checks_failing: number == 482,
            author: if from_outside { "pat-dev" } else { "ada" }.to_owned(),
        };
        let branch = |name: &str, unpushed_commits| wire::StartBranch {
            name: name.to_owned(),
            checked_out: unpushed_commits > 0,
            unpushed_commits,
            only_here: false,
        };
        let from = wire::ListStartPointsResponse {
            default_branch: "main".to_owned(),
            branches: vec![branch("rails-8-1", 3), branch("checkout-copy", 0)],
            pull_requests: vec![
                pull(482, "Round the cart totals once", "cart-totals", false),
                pull(490, "Add a dark theme", "dark-theme", true),
            ],
            no_pull_requests: None,
        };
        self.start_points.insert(SHOP.to_owned(), from);
    }

    /// Nobody has said yes to a script for shop.
    pub fn shop_is_set_up(&mut self) {
        self.said.repositories[0] = repository(SHOP);
    }

    pub fn shop_is_not_set_up(&mut self) {
        let shop = &mut self.said.repositories[0];
        (shop.at, shop.set_up) = (Vec::new(), None);
    }

    /// One repository has two shared files, one of them in Git on a branch, and the other cannot be set up,
    /// sandboxes are awake and asleep, and Codex is signed out there.
    pub fn in_use(&mut self) {
        self.all_well();
        self.said.sign_ins[1].works = false;
        let settings = "config/settings.json".to_owned();
        let file = |path: &str, in_git, hours| wire::SharedFileStatus {
            path: path.to_owned(),
            in_git,
            changed_at_ms: ago(hours),
            from_agent: !in_git,
        };
        self.said.repositories[0].files = vec![file(".env", false, 2), file(&settings, true, 30)];
        let env = Name::File(wire::RepositoryFile {
            repository: SHOP.to_owned(),
            path: ".env".to_owned(),
        });
        self.texts.push((env, ENV.to_owned()));
        let site = &mut self.said.repositories[1];
        (site.at, site.set_up) = (Vec::new(), None);
        site.not_set_up = "The database needs a file only your team has.".to_owned();
        let each = [(SHOP, true), (SHOP, false), (SHOP, false), (SITE, false)];
        let each = each.into_iter().zip(0u8..);
        let each = each.map(|((repository, awake), n)| SandboxStatus {
            repository: repository.to_owned(),
            power: match awake {
                true => SandboxPower::Awake as i32,
                false => SandboxPower::Asleep as i32,
            },
            ..one(vec![n; 32])
        });
        self.said.sandboxes = each.collect();
    }

    /// They run on this computer too, and three of them are there.
    pub fn on_a_computer(&mut self, host: Vec<u8>, name: &str) {
        self.all_well();
        self.said.sandboxes = [1, 2, 3]
            .map(|n| SandboxStatus {
                sandbox_provider_id: host.clone(),
                ..one(vec![n; 32])
            })
            .into();
        self.said.providers.push(runs_on(host, name));
    }

    /// They run here, on `computer` and at three companies, which said at `now`
    /// what they charged.
    pub fn charged(&mut self, here: Vec<u8>, computer: Vec<u8>, now: i64) {
        use wire::SandboxProviderKind::{Boat, E2b, Sprites};
        self.all_well();
        let company = |id: &[u8], kind: wire::SandboxProviderKind, label: &str, usage| {
            wire::SandboxProviderStatus {
                sandbox_provider_id: id.to_vec(),
                kind: kind as i32,
                label: label.to_owned(),
                usage: Some(wire::SandboxProviderUsage {
                    read_at_ms: now,
                    billing_url: format!("https://{label}.invalid/billing"),
                    ..usage
                }),
                ..Default::default()
            }
        };
        let reckoned = |today, week, month| wire::SandboxProviderUsage {
            spent_today_micros: Some(today),
            spent_week_micros: Some(week),
            spent_month_micros: month,
            is_reckoned: true,
            ..Default::default()
        };
        const DAY: i64 = 24 * 60 * 60_000;
        let plan = wire::SandboxProviderUsage {
            plan: "$20 plan".to_owned(),
            spent_today_micros: Some(120_000),
            allowance: Some(wire::SandboxAllowance {
                hours_left: 212.4,
                hours: 555.56,
                renews_at_ms: now + 5 * DAY + DAY / 3,
            }),
            ..Default::default()
        };
        self.said.providers = vec![
            company(BOAT, Boat, "ada@example.com", plan),
            company(
                b"fly",
                Sprites,
                "acme",
                reckoned(600_000, 4_100_000, Some(9_720_000)),
            ),
            company(b"e2b", E2b, "team", reckoned(0, 1_350_000, None)),
            runs_on(here, ""),
            runs_on(computer, ""),
        ];
    }

    /// Boat has machines none of the person's devices knows.
    pub fn left_over(&mut self) {
        self.all_well();
        let machine = |name: &str, repository: &str, days: i64| wire::UnknownMachine {
            sandbox_provider_id: BOAT.to_vec(),
            name: name.to_owned(),
            repository: repository.to_owned(),
            made_at_ms: (days > 0).then(|| ago(24 * days)),
        };
        self.said.unknown_machines = vec![
            machine("amux-1f", SHOP, 23),
            machine("amux-2c", SITE, 1),
            machine("amux-9d", "", 0),
        ];
    }

    /// Codex was never signed in, Claude's sign-in asks for a code its page
    /// shows, and GitHub's shows one for its page.
    pub fn signs_in(&mut self) {
        self.all_well();
        self.said.sign_ins.remove(1);
        self.signs_in_pages();
    }

    /// Claude's sign-in asks for a code its page shows, and Codex's and
    /// GitHub's show one for theirs.
    pub fn signs_in_pages(&mut self) {
        let page = |url: &str, code: &str, wants_answer| {
            vec![State::Page(wire::ProgramSignInPage {
                url: url.to_owned(),
                code: code.to_owned(),
                wants_answer,
                ..Default::default()
            })]
        };
        let claude = page("https://claude.ai/oauth", "", true);
        let codex = page("https://auth.openai.com/codex/device", "7KQM-49TD", false);
        let github = page("https://github.com/login/device", "4F2A-91C7", false);
        self.sign_ins.insert("claude".to_owned(), claude);
        self.sign_ins.insert("codex".to_owned(), codex);
        self.sign_ins.insert("github".to_owned(), github);
    }

    /// Neither repository has had a sandbox, one has files git leaves out,
    /// and there are instructions and skills to copy.
    pub fn first(&mut self) {
        self.all_well();
        self.to_import();
        self.said.repositories.clear();
        self.checkout(&[(".env", ""), (".env.production", "Looks like production")]);
    }

    /// Nothing but an account for them and a sign-in of Claude's, as on a phone
    /// with no computer; and what is on their GitHub once that is signed in to.
    pub fn alone(&mut self) {
        self.first();
        self.files.clear();
        self.said.sign_ins.retain(|at| at.program == "claude");
        self.to_choose();
    }

    pub fn signed_in_to_github(&mut self) {
        self.said.sign_ins.push(signed_in("github"));
    }

    /// What their GitHub account opens.
    pub fn to_choose(&mut self) {
        let days = |days: i64| ago(24 * days);
        self.on_github = [
            (SHOP, ago(0)),
            (SITE, days(3)),
            ("github.com/ada/infra", days(75)),
            ("github.com/ada/dotfiles", days(200)),
        ]
        .map(|(address, pushed)| wire::GitHubRepository {
            address: address.to_owned(),
            pushed_at_ms: Some(pushed),
            is_private: true,
        })
        .into();
    }

    /// There is a file to tick, and one that says why it is not ticked.
    pub fn to_share(&mut self) {
        self.all_well();
        self.checkout(&[
            (".dev.vars", ""),
            ("config/master.key", "Can open production credentials"),
        ]);
    }

    /// This device's checkout of the shop has these files Git does not, each
    /// with why it starts unticked.
    pub fn checkout(&mut self, files: &[(&str, &str)]) {
        let files = files.iter().map(|(path, because)| wire::FoundFile {
            path: (*path).to_owned(),
            unpicked_because: (*because).to_owned(),
        });
        let found = wire::FindFilesResponse {
            files: files.collect(),
            root: "/Users/ada/src/shop".to_owned(),
        };
        self.files.insert(SHOP.to_owned(), found);
    }

    /// This sandbox has work that is nowhere else.
    pub fn holds_work(&mut self, sandbox: Vec<u8>) {
        let shop = wire::UnpushedWork {
            folder: "/work/shop".to_owned(),
            changed_files: 3,
            stashes: 0,
            branches: vec![wire::UnpushedBranch {
                name: "cart-totals".to_owned(),
                commits: 2,
            }],
            ..Default::default()
        };
        let holds = wire::PreviewDeleteSandboxResponse {
            unpushed: vec![shop],
            unreachable: None,
        };
        self.holds.insert(sandbox, holds);
    }

    /// A device unpaired everywhere had something of every kind.
    pub fn had_everything(&mut self) {
        self.all_well();
        self.to_replace = vec![
            What::SignIn("claude".to_owned()),
            What::SignIn("github".to_owned()),
            What::SandboxProviderId(BOAT.to_vec()),
            What::File(wire::RepositoryFile {
                repository: SHOP.to_owned(),
                path: ".env".to_owned(),
            }),
            What::SecretId(secret("Hetzner", "", &[], VAULT).id),
        ];
    }
}

/// A sandbox of the shop on boat, awake.
pub fn one(sandbox_id: Vec<u8>) -> SandboxStatus {
    SandboxStatus {
        sandbox_id,
        sandbox_provider_id: BOAT.to_vec(),
        repository: SHOP.to_owned(),
        power: SandboxPower::Awake as i32,
        size: Some(size(8, 4)),
        ..Default::default()
    }
}

/// What a daemon says of a sandbox whose start was asked for at some time.
pub type Says = fn(&mut SandboxStatus, i64);

/// What a chat says of its sandbox after a message to it, in the order of a
/// story: its name, how long that is after the one before, and what its daemon
/// says then of a start asked for at some time.
pub const STARTS: [(&str, i64, Says); 8] = [
    ("sandboxes.chat-starting", 14_000, |_, _| {}),
    ("sandboxes.chat-getting", 24_000, |at, _| {
        at.step = SandboxStep::Cloning as i32;
    }),
    ("sandboxes.chat-setting-up", 42_000, |at, _| {
        at.step = SandboxStep::SettingUp as i32;
    }),
    ("sandboxes.chat-long", 0, |at, asked| {
        at.starting_since_ms = Some(asked);
    }),
    ("sandboxes.chat-starts-used", 0, |at, asked| {
        at.trouble = SandboxTrouble::StartsUsed as i32;
        at.starts_from_ms = Some(asked + 40 * 60_000);
    }),
    ("sandboxes.chat-full", 0, |at, _| {
        at.trouble = SandboxTrouble::Busy as i32;
        at.said = "No capacity right now. Try again shortly.".to_owned();
    }),
    ("sandboxes.chat-refused", 0, |at, _| {
        at.trouble = SandboxTrouble::Plan as i32;
        at.said = "Your account has run out of credit.".to_owned();
    }),
    // Of a repository no device here has.
    ("sandboxes.chat-no-env", 0, |at, _| {
        at.step = SandboxStep::SettingUp as i32;
        at.repository = "github.com/ada/infra".to_owned();
    }),
];

/// What stands in place of the files, a terminal, the changes and a page of an
/// agent whose sandbox is not up, as [`STARTS`] is told.
pub const TOOLS: [(&str, i64, Says); 4] = [
    ("sandboxes.tool-files", 14_000, |_, _| {}),
    ("sandboxes.tool-terminal", 14_000, |at, _| {
        at.trouble = SandboxTrouble::TooManyAwake as i32;
    }),
    ("sandboxes.tool-changes", 14_000, |at, _| {
        at.trouble = SandboxTrouble::Plan as i32;
        at.said = "Your account has run out of credit.".to_owned();
    }),
    ("sandboxes.tool-page", 74_000, |at, asked| {
        at.starting_since_ms = Some(asked);
    }),
];

/// Agents of `of` in sandboxes that cannot start, each for a reason of its
/// own, and one in a sandbox on its way up, at `now`: what is said of them in
/// a list.
pub fn cannot_start(w: &mut World, of: Machine, now: i64) {
    use wire::SandboxProviderKind::{E2b, Sprites};
    let account = |id: &[u8], kind: wire::SandboxProviderKind| wire::SandboxProviderStatus {
        sandbox_provider_id: id.to_vec(),
        kind: kind as i32,
        ..Default::default()
    };
    let nova = runs_on(b"nova".to_vec(), "nova");
    let others = [account(b"fly sprites", Sprites), account(b"e2b", E2b), nova];
    let starts_from = now + 40 * 60_000;
    // Each is called what its provider is. No two machines here have one
    // name, but one that ends as a Mac's does is shown without that.
    let agents: [(&str, &str, &str, SandboxTrouble); 6] = [
        ("E2B.local", SITE, "Update the footer", SandboxTrouble::Gone),
        (
            "nova",
            SHOP,
            "Try the new parser",
            SandboxTrouble::DeviceOffline,
        ),
        (
            "E2B",
            SHOP,
            "Speed up checkout",
            SandboxTrouble::TooManyAwake,
        ),
        (
            "boat.local",
            SHOP,
            "Fix the cart totals",
            SandboxTrouble::StartsUsed,
        ),
        (
            "Fly Sprites",
            SITE,
            "Shorten the sign-up form",
            SandboxTrouble::SignIn,
        ),
        (
            "Fly Sprites.local",
            SITE,
            "Translate the footer",
            SandboxTrouble::Unspecified,
        ),
    ];
    let mut sandboxes = Vec::new();
    for (name, address, title, trouble) in agents {
        let provider = name.trim_end_matches(".local").to_lowercase();
        let (sandbox, _) = with_a_chat(w, of, name, address, title);
        let from = (trouble == SandboxTrouble::StartsUsed).then_some(starts_from);
        sandboxes.push(SandboxStatus {
            sandbox_provider_id: provider.into_bytes(),
            repository: address.to_owned(),
            power: SandboxPower::Starting as i32,
            trouble: trouble as i32,
            starts_from_ms: from,
            ..one(sandbox.host_id())
        });
    }
    of.sandboxes(|at| {
        at.said.providers.extend(others);
        at.said.sandboxes = sandboxes;
    });
    w.settle();
}

/// A sandbox of `of`, with one agent at work in it.
fn with_a_chat(
    w: &mut World,
    of: Machine,
    name: &str,
    address: &str,
    title: &str,
) -> (Machine, AgentKey) {
    let sandbox = w.machine(name);
    w.pair(of, sandbox);
    let folder = format!("work/{}", address.rsplit('/').next().unwrap_or(address));
    sandbox.write(&format!("{folder}/README.md"), "# Read me\n");
    sandbox.repo(&folder);
    let url = format!("https://{address}.git");
    sandbox.git(&folder, &["remote", "add", "origin", &url]);
    of.has_as_a_sandbox(sandbox, false);
    let agent = sandbox.start_agent(wire::CreateAgentRequest {
        folder: format!("~/{folder}"),
        provider: "claude".to_owned(),
        ..Default::default()
    });
    sandbox.agent_titles(&agent, title);
    sandbox.say(&agent, title);
    (sandbox, agent)
}

/// The message such a start is for.
pub const ASKS: &str = "Add a test for carts with a gift card.";

/// A sandbox on its way up, since `asked`, as `change` has it.
pub fn starts(sandbox_id: Vec<u8>, change: Says, asked: i64) -> SandboxStatus {
    let mut at = SandboxStatus {
        power: SandboxPower::Starting as i32,
        ..one(sandbox_id)
    };
    change(&mut at, asked);
    at
}

// --- the computer in front --------------------------------------------------------

/// Nothing is connected. This Mac could run them, and so could a computer.
pub fn offered_here(w: &mut World, here: Machine) {
    let can = |root, memory_gb, disk_gb, most_memory_gb, free_disk_gb| wire::SandboxesOnHost {
        most_memory_gb,
        free_disk_gb,
        ..computer(
            "ada",
            Standing::Offered(wire::SandboxesOffered {
                root: root as i32,
                memory_gb,
                disk_gb,
                failed: String::new(),
            }),
        )
    };
    let atlas = w.server("atlas");
    w.pair(here, atlas);
    let password = can(wire::RootAccess::Password, 40, 150, 62, 310);
    atlas.says_of_sandboxes(Some(password));
    let free = can(wire::RootAccess::Free, 16, 100, 28, 412);
    here.says_of_sandboxes(Some(free));
    here.sandboxes(|at| {
        at.on = true;
        at.said.providers.clear();
    });
    w.settle();
}

/// This Mac runs seven, six of them awake, and Fly Sprites one. Two on the
/// Mac have work that isn't pushed.
pub fn held_here(w: &mut World, here: Machine) {
    offered_here(w, here);
    let mac = here.host_id();
    let named = [("Upgrade to Next 17", 1, 0), ("Tax rules for Norway", 3, 2)];
    let named = named.map(|(title, commits, changed_files)| {
        let (sandbox, _) = with_a_chat(w, here, title, SHOP, title);
        SandboxStatus {
            unpushed: not_pushed(commits, changed_files),
            ..one(sandbox.host_id())
        }
    });
    let others = (1..=5).map(|n| one(vec![n; 32]));
    let mut there: Vec<_> = named
        .into_iter()
        .chain(others)
        .map(|at| SandboxStatus {
            sandbox_provider_id: mac.clone(),
            ..at
        })
        .collect();
    there[1].power = SandboxPower::Asleep as i32;
    there.push(SandboxStatus {
        sandbox_provider_id: b"fly".to_vec(),
        ..one(vec![9; 32])
    });
    runs_there(w, here, here, there);
}

/// The Mac, which may be the one in front, has these, and Fly Sprites.
fn runs_there(w: &mut World, here: Machine, mac: Machine, sandboxes: Vec<SandboxStatus>) {
    let id = mac.host_id();
    let fly = wire::SandboxProviderStatus {
        sandbox_provider_id: b"fly".to_vec(),
        kind: wire::SandboxProviderKind::Sprites as i32,
        label: "ada@example.com".to_owned(),
        ..Default::default()
    };
    here.sandboxes(|at| {
        at.all_well();
        for repository in &mut at.said.repositories {
            for there in &mut repository.at {
                there.sandbox_provider_id = id.clone();
            }
        }
        at.said.providers = vec![runs_on(id, "laptop"), fly];
        at.said.sandboxes = sandboxes;
    });
    let held = held(|held| {
        (held.memory_gb, held.disk_gb) = (16, 100);
        (held.used_memory_gb, held.used_disk_gb, held.awake) = (9, 38, 6);
    });
    mac.says_of_sandboxes(Some(wire::SandboxesOnHost {
        most_memory_gb: 28,
        free_disk_gb: 374,
        ..held
    }));
    w.settle();
}

fn not_pushed(commits: u32, changed_files: u32) -> Vec<wire::UnpushedCount> {
    vec![wire::UnpushedCount {
        folder: "/work/shop".to_owned(),
        changed_files,
        commits,
        ..Default::default()
    }]
}

/// Sandboxes of shop on a Mac, which may be the one in front, and at Fly
/// Sprites: awake, asleep, and settled, one of which has work that isn't
/// pushed. The Mac has a copy for the next.
pub fn sandboxes_of_shop(w: &mut World, here: Machine, on: Machine) {
    let mac = on.host_id();
    here.sandboxes(|at| at.on = true);
    let day = 24;
    // Its title, how many hours ago it was last at work, and whether it is
    // settled.
    let all = [
        ("Fix the refund rounding", 0, false),
        ("Try the new checkout", 0, false),
        ("Resize the product photos", day, false),
        ("Upgrade to Next 17", 21 * day, false),
        ("Find the slow query", 23 * day, true),
        ("Tax rules for Norway", 63 * day, true),
    ];
    let mut rested = Vec::new();
    let mut said: Vec<_> = all
        .into_iter()
        .map(|(title, hours, is_settled)| {
            let (sandbox, agent) = with_a_chat(w, here, title, SHOP, title);
            if hours > 0 {
                here.has_as_a_sandbox(sandbox, true);
                w.cut(here, sandbox);
                rested.push((agent, ago(hours), is_settled));
            }
            SandboxStatus {
                sandbox_provider_id: mac.clone(),
                disk_bytes: Some(3 << 30),
                ..one(sandbox.host_id())
            }
        })
        .collect();
    here.were_last_at_work(&rested);
    said[0].held_memory_mib = Some(2150);
    said[1].sandbox_provider_id = b"fly".to_vec();
    said[1].disk_bytes = None;
    for asleep in &mut said[2..] {
        asleep.power = SandboxPower::Asleep as i32;
    }
    said[4].deletes_at_ms = Some(ago(-5 * day));
    said[5].unpushed = not_pushed(3, 0);
    let tax = said[5].sandbox_id.clone();
    runs_there(w, here, on, said);
    here.sandboxes(|at| {
        at.holds_work(tax);
        let shop = &mut at.said.repositories[0];
        shop.at = vec![wire::RepositoryAtProvider {
            sandbox_provider_id: mac,
            copy_made_at_ms: Some(ago(2 * day)),
            copy_disk_bytes: Some(4300 << 20),
            ..Default::default()
        }];
    });
    w.settle();
}

// --- the person's own computers -----------------------------------------------------

/// A computer that can run them, where the account gets root by `root`.
pub fn offered(account: &str, root: wire::RootAccess, failed: &str) -> wire::SandboxesOnHost {
    computer(
        account,
        Standing::Offered(wire::SandboxesOffered {
            root: root as i32,
            memory_gb: 40,
            disk_gb: 150,
            failed: failed.to_owned(),
        }),
    )
}

/// One that runs them for this account, with two awake.
pub fn held(change: impl FnOnce(&mut wire::SandboxesHeld)) -> wire::SandboxesOnHost {
    let mut held = wire::SandboxesHeld {
        memory_gb: 40,
        disk_gb: 150,
        used_memory_gb: 9,
        used_disk_gb: 96,
        awake: 2,
        ..Default::default()
    };
    change(&mut held);
    wire::SandboxesOnHost {
        free_disk_gb: 160,
        ..computer("ada", Standing::Held(held))
    }
}

pub fn computer(account: &str, standing: Standing) -> wire::SandboxesOnHost {
    wire::SandboxesOnHost {
        account: account.to_owned(),
        standing: Some(standing),
        most_memory_gb: 62,
        free_disk_gb: 310,
    }
}

/// The coding tools of a computer nobody sits at: Claude is signed in to
/// this account, a newer Codex is out, and the rest never were.
pub fn tools(of: Machine, email: &str) {
    of.signs_in_to("claude", email);
    of.signs_out_of("codex");
    for known in &wire::agents::PROVIDERS {
        let said = of.provider(known.id).unwrap_or(wire::ProviderOnHost {
            provider: known.id.to_owned(),
            descriptor: Some(wire::ProviderDescriptor {
                name: known.name.to_owned(),
                ..Default::default()
            }),
            ..Default::default()
        });
        of.says_of_provider(wire::ProviderOnHost {
            installed: known.id != "grok",
            signed_in: Some(known.id == "claude"),
            newest_version: match known.id {
                "codex" => "0.144.0".to_owned(),
                _ => String::new(),
            },
            ..said
        });
    }
    of.says_of_github(wire::GitHubOnHost {
        installed: true,
        version: "2.108.0".to_owned(),
        ..Default::default()
    });
    of.sandboxes(Sandboxes::signs_in_pages);
}

/// The devices of this person's know this computer as one that runs them.
pub fn runs_on(host: Vec<u8>, name: &str) -> wire::SandboxProviderStatus {
    wire::SandboxProviderStatus {
        sandbox_provider_id: host,
        kind: wire::SandboxProviderKind::Device as i32,
        label: name.to_owned(),
        ..Default::default()
    }
}

/// What is said of the sandbox while the computer it runs on is offline.
pub fn on_an_offline_computer(of: Machine, sandbox: Vec<u8>) -> SandboxStatus {
    let laptop = b"laptop".to_vec();
    of.sandboxes(|at| {
        at.said.providers.push(wire::SandboxProviderStatus {
            trouble: SandboxTrouble::DeviceOffline as i32,
            ..runs_on(laptop.clone(), "Ada’s MacBook Pro")
        });
    });
    SandboxStatus {
        sandbox_provider_id: laptop,
        power: SandboxPower::Asleep as i32,
        ..one(sandbox)
    }
}

/// A computer paired with `of` that is still getting ready, and what is said of
/// the sandbox a task there waits for.
pub fn waits_for_a_computer(w: &mut World, of: Machine, sandbox: Vec<u8>) -> SandboxStatus {
    let vega = w.server("vega");
    w.pair(of, vega);
    vega.says_of_sandboxes(Some(held(|held| {
        held.getting_ready = true;
        held.downloaded_percent = Some(40);
        held.awake = 0;
    })));
    let trouble = SandboxTrouble::DeviceGettingReady as i32;
    of.sandboxes(|at| {
        at.said.providers.push(wire::SandboxProviderStatus {
            trouble,
            ..runs_on(vega.host_id(), "vega")
        });
    });
    SandboxStatus {
        sandbox_provider_id: vega.host_id(),
        power: SandboxPower::Starting as i32,
        trouble,
        ..one(sandbox)
    }
}

/// A task that starts on a computer of the person's once another sandbox there
/// sleeps: what is said of it, and of the one that does nothing.
pub fn waits_for_memory(w: &mut World, of: Machine, sandbox: Vec<u8>) -> Vec<SandboxStatus> {
    let atlas = w.server("atlas");
    w.pair(of, atlas);
    atlas.says_of_sandboxes(Some(held(|_| {})));
    of.sandboxes(|at| {
        let runs = runs_on(atlas.host_id(), "atlas");
        at.said.providers.push(runs);
    });
    let (idle, agent) = with_a_chat(w, of, "photos", SHOP, "Resize the product photos");
    idle.agent_does(&agent, &[Step::TurnEnd]);
    let there = |sandbox| SandboxStatus {
        sandbox_provider_id: atlas.host_id(),
        ..one(sandbox)
    };
    let waits = SandboxStatus {
        power: SandboxPower::Starting as i32,
        trouble: SandboxTrouble::TooManyAwake as i32,
        is_unmade: true,
        ..there(sandbox)
    };
    w.settle();
    vec![waits, there(idle.host_id())]
}

/// A computer of each kind, paired with `of`: ready, getting ready, one that
/// could not be set up, one that can be, one that can't, and one that is
/// somebody else's to use.
pub fn computers(w: &mut World, of: Machine) {
    use wire::RootAccess::Password;
    let halfway = |held: &mut wire::SandboxesHeld| {
        held.getting_ready = true;
        held.downloaded_percent = Some(40);
        held.awake = 0;
    };
    let failed = "the disk filled up while it was downloading";
    let cannot = "It needs an x86-64 processor for now".to_owned();
    let all = [
        ("atlas", held(|_| {})),
        ("vega", held(halfway)),
        ("lyra", offered("ada", Password, failed)),
        ("nova", offered("ada", Password, "")),
        ("pi", computer("ada", Standing::Cannot(cannot))),
        (
            "orion",
            computer("ada", Standing::HeldFor("sam".to_owned())),
        ),
    ];
    for (name, says) in all {
        let runs = matches!(says.standing, Some(Standing::Held(_)));
        let machine = w.server(name);
        w.pair(of, machine);
        machine.says_of_sandboxes(Some(says));
        if runs {
            let at = runs_on(machine.host_id(), name);
            of.sandboxes(|it| it.said.providers.push(at));
        }
    }
}
