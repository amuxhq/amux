//! The sandboxes every app's storybook shows: boat is connected, and has
//! sandboxes of two repositories.

use wire::{SandboxPower, SandboxSize, SandboxStatus, SetUpProposal, SetUpScript};

use super::Sandboxes;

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
        copies: vec![wire::PreparedCopy::default()],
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

/// `agent` in this sandbox proposes how shop is set up.
pub fn proposes(sandbox: &mut SandboxStatus, agent: &[u8]) {
    let summary = "Installs Ruby and Node, runs Postgres and Redis, and fills the database. \
                   Paying at checkout won’t work without a Stripe key.";
    sandbox.proposal = Some(SetUpProposal {
        number: 1,
        agent_id: agent.to_vec(),
        script: Some(set_up("")),
        summary: summary.to_owned(),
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
    });
    sandbox.proposal_replaces = Some(set_up(""));
}

impl Sandboxes {
    /// Boat is connected, every program is signed in, and both repositories
    /// are set up.
    pub fn all_well(&mut self) {
        self.on = true;
        self.said.providers = vec![wire::SandboxProviderStatus {
            provider_id: BOAT.to_vec(),
            kind: wire::SandboxProviderKind::Boat as i32,
            label: "ada@example.com".to_owned(),
            sizes: vec![size(8, 4), size(16, 8), size(32, 16)],
            default_size: Some(size(8, 4)),
            resizes: true,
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

    /// One repository has a file of secrets and the other cannot be set up,
    /// sandboxes are awake and asleep, and Codex is signed out there.
    pub fn in_use(&mut self) {
        self.all_well();
        self.said.sign_ins[1].works = false;
        self.said.repositories[0].env_paths = vec![".env".to_owned()];
        let site = &mut self.said.repositories[1];
        (site.copies, site.set_up) = (Vec::new(), None);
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

    /// Nobody has said whose this device is, and boat has machines from
    /// another setup.
    pub fn left_over(&mut self, device: Vec<u8>) {
        self.all_well();
        let machine = |name: &str| wire::UnknownMachine {
            provider_id: BOAT.to_vec(),
            name: name.to_owned(),
        };
        self.said.unknown_machines = vec![machine("amux-1f"), machine("amux-2c")];
        self.said.ask_about_host_ids = vec![device];
    }

    /// Codex was never signed in, Claude's sign-in asks for a code its page
    /// shows, and GitHub's shows one for its page.
    pub fn signs_in(&mut self) {
        self.all_well();
        self.said.sign_ins.remove(1);
        let page = |url: &str, code: &str, wants_answer| wire::ProgramSignInPage {
            url: url.to_owned(),
            code: code.to_owned(),
            wants_answer,
            said: String::new(),
        };
        let claude = page("https://claude.ai/oauth", "", true);
        let github = page("https://github.com/login/device", "4F2A-91C7", false);
        self.sign_ins.insert("claude".to_owned(), vec![claude]);
        self.sign_ins.insert("github".to_owned(), vec![github]);
    }

    /// Neither repository has had a sandbox, and one has files git leaves
    /// out.
    pub fn first(&mut self) {
        self.all_well();
        self.said.repositories.clear();
        let file = |path: &str, picked| wire::FoundEnvFile {
            path: path.to_owned(),
            picked,
        };
        let found = wire::FindEnvFilesResponse {
            files: vec![file(".env", true), file(".env.production", false)],
            has_script: false,
        };
        self.env.insert(SHOP.to_owned(), found);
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
        let boat: String = BOAT.iter().map(|byte| format!("{byte:02x}")).collect();
        self.to_replace = vec![
            "sign-in/claude".to_owned(),
            "sign-in/github".to_owned(),
            format!("sandbox-provider/{boat}"),
            format!("env/{SHOP}/.env"),
        ];
    }
}

/// A sandbox of the shop on boat, awake.
pub fn one(sandbox_id: Vec<u8>) -> SandboxStatus {
    SandboxStatus {
        sandbox_id,
        provider_id: BOAT.to_vec(),
        repository: SHOP.to_owned(),
        power: SandboxPower::Awake as i32,
        size: Some(size(8, 4)),
        ..Default::default()
    }
}
