//! The amux binary: the terminal app, the commands a person or a script
//! runs, and the hidden entries the rest of amux runs. Those are the
//! service manager's (`supervise`, `daemon`, `relay`) and amux's own
//! (`internal …`: the agent process, the tool server its provider
//! launches, the provider catalogue, both ends of an SSH link, and
//! the bridge a browser starts for the amux extension). Every hidden name is
//! called by another amux build — an agent's provider started by the last
//! one, the far host of an SSH pairing, a service unit, a browser's host
//! manifest — so it changes only with all of its callers.

// First: its macros stand in for std's in every module after it.
#[macro_use]
mod out;

mod browser;
mod browser_host;
mod config;
mod connect;
mod held_here;
mod in_sandboxes;
mod mac_app;
mod machine;
mod pairing;
mod panics;
mod profiles;
mod relaunch;
mod relay;
mod sandbox;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
mod sandboxes;
mod secrets;
mod server;
mod setup;
mod ssh_add;
mod status;
mod supervise;
mod tunnels;
// out of scope on Windows: tui, the terminal client; `amux` and `amux
// attach` say so there (`no_terminal_client`).
#[cfg(unix)]
mod ui;
mod verbs;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};
use tonic::Code;
use wire::start_from::At;

use crate::verbs::CliAgent;

#[derive(Debug, Parser)]
#[command(
    name = "amux",
    version = node::version(),
    about = "Every coding agent on your machines, in one place",
    long_about = "Every coding agent on your machines, in one place.\n\n\
                  With no command, the terminal app opens (not on Windows)."
)]
struct Cli {
    /// The installation config file.
    #[arg(long, global = true, env = "AMUX_CONFIG", hide = true)]
    config: Option<PathBuf>,

    /// The profile to act in, by label or id; the first one otherwise.
    #[arg(long, global = true)]
    profile: Option<String>,

    /// The account service a sign-in from the terminal client goes to.
    #[arg(long, default_value = settings::DEFAULT_CLOUD_URL, hide = true)]
    cloud_url: String,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Open an agent's chat in this terminal.
    ///
    /// The terminal client opens on the agent's chat, wherever the agent
    /// runs; <leader> s goes to the fleet and <leader> d quits to the shell.
    Attach {
        /// The agent's name or id.
        agent: String,
    },
    /// List the agents, children beneath their parent.
    Ls,
    /// Start a new agent in this directory.
    New {
        /// The agent: claude, codex, or another the computer offers, by its
        /// id: antigravity, opencode, grok, or one added to its config.
        agent: CliAgent,
        /// Its name, and with --worktree its branch's; amux picks one
        /// otherwise.
        #[arg(long)]
        name: Option<String>,
        /// Its working directory; the current one otherwise.
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// Start it in a new worktree of the directory's repository, on a
        /// new branch named after it, so it works without touching your
        /// checkout. The worktree goes when its last agent is deleted.
        #[arg(long, group = "apart")]
        worktree: bool,
        /// Start it in a sandbox: a machine of its own in the cloud or on
        /// your computer, with a clone of the directory's repository. It goes
        /// on working when this device is off.
        #[arg(
            long,
            group = "apart",
            requires = "prompt",
            conflicts_with_all = ["resume", "continue_newest"]
        )]
        sandbox: bool,
        /// What the sandbox runs on: boat, sprites, e2b, or your computer's
        /// name. What this repository used last otherwise.
        #[arg(long, value_name = "WHERE", requires = "sandbox")]
        on: Option<String>,
        /// Start the worktree or sandbox from this branch.
        #[arg(long, requires = "apart", conflicts_with = "pr")]
        branch: Option<String>,
        /// Start the worktree or sandbox from this pull request.
        #[arg(long, value_name = "NUMBER", requires = "apart")]
        pr: Option<u32>,
        /// Its model; the device's default otherwise.
        #[arg(long)]
        model: Option<String>,
        /// Its reasoning effort; the device's default otherwise.
        #[arg(long)]
        effort: Option<String>,
        /// Its permission, by the provider's own value (Claude's acceptEdits,
        /// Antigravity's accept-edits); the provider's own default otherwise.
        #[arg(long)]
        permission: Option<String>,
        /// Its mode, by the provider's own value: plan starts it planning;
        /// the provider's own default otherwise.
        #[arg(long)]
        mode: Option<String>,
        /// Its first prompt.
        #[arg(long)]
        prompt: Option<String>,
        /// Continue a copy of a chat you had outside amux, by the agent's own
        /// session id (Claude's session, Codex's thread). The chat itself is
        /// left as it is; the agent's chat opens with its earlier turns.
        #[arg(long, value_name = "SESSION_ID", conflicts_with = "continue_newest")]
        resume: Option<String>,
        /// Continue a copy of the newest chat you had outside amux in the
        /// working directory with this agent.
        #[arg(long = "continue")]
        continue_newest: bool,
        /// Extra arguments for Claude, after `--`.
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Send an agent a prompt.
    Send {
        /// The agent's name or id.
        agent: String,
        #[arg(required = true, num_args = 1..)]
        text: Vec<String>,
    },
    /// Settle an agent, done with it: a live one's turn is cancelled and it
    /// exits, resumable, its children settled with it.
    Settle { agent: String },
    /// Start an exited or settled agent again, with an optional first prompt.
    Resume { agent: String, text: Vec<String> },
    /// Rename an agent.
    Rename { agent: String, name: String },
    /// Delete an agent, its history and its children.
    ///
    /// When it is the last agent in a worktree amux made, the worktree goes
    /// too. One with uncommitted changes stays on disk unless
    /// --discard-changes says they may be lost.
    Rm {
        agent: String,
        /// Remove the worktree that goes with the agent even if it has
        /// uncommitted changes, losing them.
        #[arg(long)]
        discard_changes: bool,
    },
    /// Connect what sandboxes run on, and list them.
    Sandbox {
        #[command(subcommand)]
        command: SandboxCommand,
    },
    /// The keys and passwords your agents can ask to use.
    ///
    /// An agent asks you each time, and never sees the key.
    Secret {
        #[command(subcommand)]
        command: SecretCommand,
    },
    /// Save a report of this device into one directory: the records of
    /// amux's core, its agents and the chats on screen, and our own logs,
    /// with nothing anybody wrote.
    Dump {
        /// What looks wrong, kept with the report.
        #[arg(long)]
        reason: Option<String>,
        /// Also send it to the amux account this profile is signed in to.
        #[arg(long)]
        send: bool,
    },
    /// Pair with another device.
    ///
    /// With a target (a device `amux devices` lists, an address, the link
    /// behind another device's QR code, or user@host over SSH) this device
    /// asks it, and both show the same number to compare. With none, this
    /// answers a device that is asking, and shows a QR code for a phone to
    /// scan.
    ///
    /// This device's other devices pair with the new one too, each when it
    /// is next connected, unless the new one is a computer that is not on
    /// the account this profile is signed in to.
    Pair {
        target: Option<String>,
        /// Pair it with this device only.
        #[arg(long)]
        alone: bool,
        /// Print the QR code's link too.
        #[arg(long, conflicts_with = "target")]
        link: bool,
        /// Show a code that goes on working, the same each time, made from
        /// the 64 hex digits in this file. Every device that scans it pairs
        /// with this one only, for as long as the command runs.
        #[arg(long, value_name = "FILE", conflicts_with = "target")]
        secret_file: Option<PathBuf>,
    },
    /// List the paired devices, the ones ready to pair and the ignored
    /// ones.
    Devices,
    /// Join stdin and stdout to a TCP port on a paired device's loopback,
    /// for `ssh -o ProxyCommand='amux tunnel desk 22' desk`.
    Tunnel {
        /// The device, by name or id, or an agent that is on it.
        device: String,
        /// The port on the device.
        port: u16,
    },
    /// Forward a port on this machine to a port on a paired device's
    /// loopback, or with --socks, run a SOCKS5 proxy that reaches every
    /// port there.
    Forward {
        /// The device, by name or id, or an agent that is on it.
        device: String,
        /// The port on the device; not with --socks.
        #[arg(required_unless_present = "socks", conflicts_with = "socks")]
        port: Option<u16>,
        /// The port on this machine: the device's port when it is free,
        /// else one the system picks, when not given.
        #[arg(long)]
        local_port: Option<u16>,
        /// Run a SOCKS5 proxy instead, for a browser told to proxy names
        /// under .localhost through it.
        #[arg(long)]
        socks: bool,
    },
    /// Stop offering to pair with a device, by name or id.
    Ignore {
        device: String,
        /// Offer it again.
        #[arg(long)]
        undo: bool,
    },
    /// Unpair a paired device, by name or id, from this device and from this
    /// device's other devices, each when it is next connected.
    Unpair {
        host: String,
        /// Unpair it from this device only.
        #[arg(long)]
        alone: bool,
        /// Unpair without asking.
        #[arg(long)]
        force: bool,
    },
    /// Sign the profile in to an amux account, so its devices can reach each
    /// other through amux's relay.
    Login {
        /// The account service.
        #[arg(long, default_value = settings::DEFAULT_CLOUD_URL, hide = true)]
        cloud_url: String,
    },
    /// Sign the profile out; its agents and paired devices stay.
    Logout,
    /// List or change the installation's profiles.
    Profile {
        #[command(subcommand)]
        command: ProfileCommand,
    },
    /// Say whether amux is running, which version, and each profile's
    /// account.
    Status,
    /// Install the channel's release now.
    Update {
        /// Install it even if it was rolled back here.
        #[arg(long)]
        retry: bool,
    },
    /// Stop amux and remove it from this device.
    Uninstall {
        /// Stop running agents without asking.
        #[arg(long)]
        yes: bool,
        /// Delete the installation's data and config file too.
        #[arg(long)]
        delete_data: bool,
    },
    /// Read or change a setting in the config file.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Start or stop amux on this device.
    Server {
        #[command(subcommand)]
        command: ServerCommand,
    },
    /// Set up what this device needs for devices nearby to reach amux.
    Setup {
        #[command(subcommand)]
        command: SetupCommand,
    },
    /// Run the daemon under a supervisor that restarts it and, under
    /// `updates = "auto"`, installs releases: what the login item runs.
    #[command(hide = true)]
    Supervise {
        /// The state a supervisor hands the binary it execs after an update.
        #[arg(long, hide = true)]
        inherit: Option<String>,
    },
    /// Run the daemon in the foreground: what a service manager runs on a
    /// host with `supervisor = false`.
    #[command(hide = true)]
    Daemon,
    /// Run amux's relay in the foreground, from the relay configuration
    /// `--config` names.
    #[command(hide = true)]
    Relay,
    /// Hold this computer's virtual machines for sandboxes, as root: what the
    /// unit `amux setup sandboxes` installs runs.
    #[cfg(unix)] // out of scope on Windows: holding sandboxes
    #[command(hide = true)]
    Vmd,
    /// What amux runs on itself.
    #[command(hide = true)]
    Internal {
        #[command(subcommand)]
        command: Internal,
    },
}

#[derive(Debug, Subcommand)]
enum SandboxCommand {
    /// Connect something for sandboxes to run on.
    ///
    /// An account is opened with a key: this prints the page to make one on
    /// and reads it. Your own computer needs no connecting: it is there
    /// once `amux setup sandboxes` has run on it.
    Connect {
        /// boat, sprites or e2b.
        to: String,
    },
    /// Disconnect an account sandboxes run on.
    ///
    /// Its sandboxes stay there, and are the same ones once it is connected
    /// again. Your own computer stops with `amux setup sandboxes --off`.
    Disconnect {
        /// boat, sprites or e2b.
        from: String,
        /// Don't ask.
        #[arg(long)]
        yes: bool,
    },
    /// Your sandboxes: the chat each is for, what it runs on and how it is.
    #[command(visible_alias = "ls")]
    List,
}

#[derive(Debug, Subcommand)]
enum SecretCommand {
    /// Save a key or a password, which this asks for without showing it.
    ///
    /// A key in a file is read from it with `amux secret add NAME < FILE`,
    /// which one of a thousand characters or more needs: a terminal takes no
    /// longer line.
    Add {
        name: String,
        /// What the key is and can do. Agents can see it, as they can the name
        /// and the websites.
        #[arg(long, default_value = "", hide_default_value = true)]
        description: String,
        /// A website it may be sent to, such as api.example.com. Give it
        /// again for another. With none, only commands can use the key.
        #[arg(long)]
        website: Vec<String>,
    },
    /// What is saved, and which of your devices can open each.
    #[command(visible_alias = "ls")]
    List,
    /// Run a command with your keys, once you allow it on one of your devices.
    ///
    /// Your devices show the exact command. The program gets each key in the
    /// environment variable you name, and nothing hides it in what the
    /// program prints.
    #[command(after_help = "Example: amux secret run --env FLY_API_TOKEN=Fly -- fly deploy")]
    Run {
        /// A variable the program reads, and the secret that goes in it. Give
        /// it again for another.
        #[arg(long, value_name = "VARIABLE=SECRET", required = true)]
        env: Vec<String>,
        /// The program, and what it is started with.
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Delete a secret, by name or id.
    Rm {
        secret: String,
        /// Delete it without asking.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
enum ProfileCommand {
    Ls,
    New { label: Option<String> },
    Rename { profile: String, name: String },
    Rm { profile: String },
}

#[derive(Debug, Subcommand)]
enum ServerCommand {
    /// Start amux, detached from this terminal: the supervisor where the
    /// install has one, the daemon otherwise.
    Start,
    /// Stop amux cleanly: the supervisor first where one runs. Agents keep
    /// running.
    Stop,
}

#[derive(Debug, Subcommand)]
enum SetupCommand {
    /// Let devices nearby reach amux through Windows' firewall: a rule
    /// allowing amux on private and domain networks, added after Windows asks
    /// for administrator approval once.
    Firewall {
        /// This is the run Windows approved, as an administrator.
        #[arg(long, hide = true)]
        as_administrator: bool,
        /// Changes nothing, and ends with 3 where nearby devices are kept
        /// from reaching amux: what the desktop app asks.
        #[arg(long, hide = true)]
        check: bool,
    },
    /// Let your devices run sandboxes on this computer, each in a virtual
    /// machine of its own. On Linux it asks for root.
    #[cfg(unix)] // out of scope on Windows: holding sandboxes
    Sandboxes(sandboxes::Options),
}

#[derive(Debug, Subcommand)]
enum ConfigCommand {
    /// Print a setting's value, the default when the file does not set it.
    Get { key: String },
    /// Set a setting, keeping the rest of the file as it is.
    Set { key: String, value: String },
    /// Remove a setting from the file, so its default applies.
    Unset { key: String },
    /// Open the config file in $VISUAL or $EDITOR, and check it after.
    Edit,
    /// Print where the config file is.
    Path,
}

#[derive(Debug, Subcommand)]
enum InSandbox {
    /// Make this machine what the config on standard input says.
    Apply,
    /// Say whose this machine is, for a device that never heard of it.
    Whose,
    /// Have it sleep now if nothing goes on in it: the computer it is on is
    /// short of memory.
    Rest,
    /// Take everything of a person's off this machine, which only set their
    /// repository up, so that its disk can be kept.
    Clean,
}

#[derive(Debug, Subcommand)]
enum Internal {
    /// Host one agent: the directory holds its lock, specs and sockets.
    Agent { dir: PathBuf },
    /// Ask a provider what it offers on this device and whether it is signed
    /// in, and write the answer to a file.
    Catalogue {
        /// The provider: claude, codex, or an ACP agent's id.
        provider: String,
        /// How the provider is started.
        #[arg(long)]
        command: String,
        /// One of an ACP agent's arguments, in order; repeated.
        #[arg(long = "arg", value_name = "ARG", allow_hyphen_values = true)]
        args: Vec<String>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Redeem a reset of the account a provider is signed in to, and write
    /// what came of it to a file.
    Redeem {
        provider: String,
        /// How the provider is started.
        #[arg(long)]
        command: String,
        /// The account's key, in hex.
        #[arg(long)]
        account: String,
        /// The id of the host that made the key, in hex.
        #[arg(long)]
        host: String,
        /// The provider's id for the reset.
        #[arg(long)]
        credit: String,
        /// The same for every try of one redemption.
        #[arg(long)]
        idempotency_key: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Sign a program in, on this computer or for sandboxes, or read the
    /// sign-in this computer has: cards out, answers in, for the daemon.
    SignIn {
        /// claude, codex, antigravity, grok or github.
        program: String,
        /// How the program is started.
        #[arg(long)]
        command: String,
        /// Only what this computer has; ask its person nothing.
        #[arg(long, conflicts_with = "only_new")]
        only_held: bool,
        /// Only a new one: what this computer has is a sandbox's share.
        #[arg(long)]
        only_new: bool,
        /// This computer's own, which stays where the program keeps it.
        #[arg(long, conflicts_with_all = ["only_held", "only_new"])]
        here: bool,
        /// The person is at this computer, and its browser may be opened.
        #[arg(long)]
        in_front: bool,
    },
    /// List the chats a person had with a provider outside amux, and write
    /// them to a file.
    Chats {
        /// The provider: claude, codex, or an ACP agent's id.
        provider: String,
        /// How the provider is started.
        #[arg(long)]
        command: String,
        /// One of an ACP agent's arguments, in order; repeated.
        #[arg(long = "arg", value_name = "ARG", allow_hyphen_values = true)]
        args: Vec<String>,
        /// Only chats in this folder, however old.
        #[arg(long)]
        folder: Option<String>,
        /// A folder to ask an ACP agent of by name, as well as for all its
        /// chats; repeated.
        #[arg(long, conflicts_with = "folder")]
        also: Vec<String>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Serve amux's tools over stdio to the agent in the directory.
    Mcp { dir: PathBuf },
    /// On a sandbox, for the device that runs it.
    Sandbox {
        #[command(subcommand)]
        command: InSandbox,
    },
    /// Host one virtual machine: the folder says what it is made of. With
    /// `--asleep` it waits to be told what to load.
    #[cfg(target_os = "macos")] // out of scope on Windows: holding sandboxes
    Machine {
        dir: PathBuf,
        #[arg(long)]
        asleep: bool,
    },
    /// In a virtual machine on a Mac: have the Mac open its connections.
    #[cfg(target_os = "linux")] // out of scope on Windows: holding sandboxes
    Network,
    /// Host one terminal: the directory holds its spec, lock and socket.
    Terminal { dir: PathBuf },
    /// The far end of adding this machine over SSH, over stdin and stdout.
    SshAdd {
        /// The same session installed amux here.
        #[arg(long)]
        installed: bool,
    },
    /// Puts a question of ssh's to the person adding a machine.
    SshAsk { socket: PathBuf, question: String },
    /// A peer's link over SSH, joined to the profile's link socket.
    SshLink,
    /// The browser extension's calls, over native messaging on stdin and
    /// stdout. A browser starts it, naming the extension's origin.
    Browser {
        /// What the browser passes: the extension's origin, and on
        /// Windows its window handle. Ignored.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        from: Vec<String>,
    },
}

fn main() -> ExitCode {
    panics::record();
    // First, before anything can start a child: the supervisor, daemon and
    // agents this process starts must not inherit its standard handles, or
    // a caller reading this process's output to its end waits on them.
    os::process::harden_start();
    // Before any thread starts: a launcher that blocks signals (the Mac
    // app starts amux from a Grand Central Dispatch worker) would leave
    // this process, and everything it starts, deaf to SIGTERM and SIGINT.
    os::process::unblock_signals();
    // Every one of amux's own processes stands between a person and an
    // agent, and most show no window.
    os::process::answer_promptly();
    let cli = Cli::parse();
    let command = match cli.command {
        Some(command) => command,
        #[cfg(unix)] // out of scope on Windows: tui, the terminal client
        None => return report(ui::main(cli.config, cli.profile, cli.cloud_url)),
        // Where the terminal client is built the arm above answers, and
        // this one is never reached.
        #[allow(unreachable_patterns)]
        None => return report(Err(no_terminal_client())),
    };
    match command {
        Command::Internal {
            command: Internal::Agent { dir },
        } => {
            panics::directory(&dir);
            ExitCode::from(agent::main(dir, agent::Websites::default()).clamp(0, 255) as u8)
        }
        #[cfg(target_os = "macos")] // out of scope on Windows: holding sandboxes
        Command::Internal {
            command: Internal::Machine { dir, asleep },
        } => report(machine::run(&dir, asleep)),
        #[cfg(target_os = "linux")] // out of scope on Windows: holding sandboxes
        Command::Internal {
            command: Internal::Network,
        } => report(block_on(vm_net::serve(machine::say_ready))),
        Command::Internal {
            command: Internal::Terminal { dir },
        } => {
            panics::directory(&dir);
            ExitCode::from(terminal::main(dir).clamp(0, 255) as u8)
        }
        Command::Internal {
            command:
                Internal::Catalogue {
                    provider,
                    command,
                    args,
                    out,
                },
        } => ExitCode::from(
            agent::catalogue::main(&provider, &command, &args, &out).clamp(0, 255) as u8,
        ),
        Command::Internal {
            command:
                Internal::Redeem {
                    provider,
                    command,
                    account,
                    host,
                    credit,
                    idempotency_key,
                    out,
                },
        } => {
            let reset = agent::catalogue::Redemption {
                account: &account,
                host: &host,
                credit: &credit,
                idempotency_key: &idempotency_key,
            };
            ExitCode::from(
                agent::catalogue::redeem(&provider, &command, &reset, &out).clamp(0, 255) as u8,
            )
        }
        Command::Internal {
            command:
                Internal::SignIn {
                    program,
                    command,
                    only_held,
                    only_new,
                    here,
                    in_front,
                },
        } => {
            let from = match (only_held, only_new, here) {
                (true, ..) => agent::sign_in::From::Held,
                (_, true, _) => agent::sign_in::From::New,
                (.., true) => agent::sign_in::From::Here,
                _ => agent::sign_in::From::Either,
            };
            let ended = agent::sign_in::main(&program, &command, from, in_front);
            ExitCode::from(ended.clamp(0, 255) as u8)
        }
        Command::Internal {
            command:
                Internal::Chats {
                    provider,
                    command,
                    args,
                    folder,
                    also,
                    out,
                },
        } => ExitCode::from(
            agent::chats::main(&provider, &command, &args, folder.as_deref(), &also, &out)
                .clamp(0, 255) as u8,
        ),
        Command::Daemon => {
            // SAFETY: no other thread exists yet.
            let pipe = unsafe { node::InheritedPipe::take() };
            report(
                pipe.map_err(anyhow::Error::from)
                    .and_then(|pipe| Ok((pipe, connect::load_config(cli.config.as_deref())?)))
                    .and_then(|(pipe, config)| {
                        server::run_daemon(&config, cli.config.as_deref(), pipe)
                    }),
            )
        }
        Command::Relay => report(relay::run(cli.config.as_deref())),
        #[cfg(unix)] // out of scope on Windows: holding sandboxes
        Command::Vmd => {
            tracing_subscriber::fmt()
                .with_env_filter("warn,vmd=info")
                .with_ansi(false)
                .without_time()
                .with_writer(std::io::stderr)
                .init();
            report(sandboxes::version().and_then(|version| block_on(vmd::serve(version))))
        }
        Command::Supervise { inherit } => report(
            connect::load_config(cli.config.as_deref()).and_then(|config| {
                supervise::run(&config, cli.config.as_deref(), inherit.as_deref())
            }),
        ),
        Command::Status => match block_on(status::run(cli.config.as_deref())) {
            // Not running is an answer, not a failure to give one; the exit
            // code carries it for scripts that ask, as `systemctl status`
            // does.
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(3),
            Err(error) => report(Err(error)),
        },
        // The firewall is the machine's, not the installation's: no config
        // is read, and amux needn't be running.
        #[cfg(unix)] // out of scope on Windows: holding sandboxes
        Command::Setup {
            command: SetupCommand::Sandboxes(options),
        } => report(block_on(sandboxes::run(options, cli.config.as_deref()))),
        Command::Setup {
            command: SetupCommand::Firewall { check: true, .. },
        } => match node::firewall::may_listen() {
            true => ExitCode::SUCCESS,
            false => ExitCode::from(3),
        },
        Command::Setup {
            command: SetupCommand::Firewall {
                as_administrator, ..
            },
        } => report(setup::firewall(as_administrator)),
        command => report(run(command, cli.config, cli.profile)),
    }
}

fn report(result: Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("amux: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn block_on<T>(future: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(future)
}

/// What `amux` with no command and `amux attach` answer on Windows, where
/// the terminal client is not built. Every other command works there as it
/// does elsewhere, so the answer points at them.
fn no_terminal_client() -> anyhow::Error {
    anyhow::anyhow!(
        "the terminal app is not available on Windows; use the commands `amux help` lists"
    )
}

fn run(command: Command, config_path: Option<PathBuf>, profile: Option<String>) -> Result<()> {
    block_on(async move {
        match command {
            Command::Internal {
                command: Internal::Mcp { dir },
            } => return agent::serve_tools(dir).await.map_err(anyhow::Error::from),
            Command::Internal {
                command: Internal::SshAsk { socket, question },
            } => return ssh_add::ask(&socket, question).await,
            // The config verbs read and write the file alone: they work with
            // amux stopped, and on a file that does not read yet.
            Command::Config { command } => {
                let path = config_path
                    .clone()
                    .unwrap_or_else(settings::InstallationConfig::default_path);
                return match command {
                    ConfigCommand::Get { key } => config::get(&path, &key),
                    ConfigCommand::Set { key, value } => config::set(&path, &key, &value),
                    ConfigCommand::Unset { key } => config::unset(&path, &key),
                    ConfigCommand::Edit => config::edit(&path),
                    ConfigCommand::Path => {
                        println!("{}", path.display());
                        Ok(())
                    }
                };
            }
            _ => {}
        }
        let config = connect::load_config(config_path.as_deref())?;
        let profile = profile.as_deref();
        match command {
            Command::Update { retry } => setup::update(&config, retry).await,
            Command::Uninstall { yes, delete_data } => {
                setup::uninstall(&config, config_path.as_deref(), yes, delete_data).await
            }
            Command::Server {
                command: ServerCommand::Start,
            } => server::start(&config, config_path.as_deref()).await,
            Command::Server {
                command: ServerCommand::Stop,
            } => server::stop(&config).await,
            Command::Profile { command } => {
                let door = connect::front_door(&config).await?;
                match command {
                    ProfileCommand::Ls => profiles::list(&door).await,
                    ProfileCommand::New { label } => profiles::create(&door, label).await,
                    ProfileCommand::Rename { profile, name } => {
                        profiles::rename(&door, &profile, &name).await
                    }
                    ProfileCommand::Rm { profile } => profiles::delete(&door, &profile).await,
                }
            }
            #[cfg(unix)] // out of scope on Windows: tui, the terminal client
            Command::Attach { agent } => ui::attach(&config, profile, &agent).await,
            // Where the terminal client is built the arm above answers, and
            // this one is never reached.
            #[allow(unreachable_patterns)]
            Command::Attach { .. } => Err(no_terminal_client()),
            Command::Pair {
                target,
                alone,
                link,
                secret_file,
            } => {
                let door = connect::front_door(&config).await?;
                let selected = connect::select(&door, profile).await?;
                let client = connect::client_of(&selected).await?;
                if let Some(target) = target {
                    let target = pairing::Target::parse(&target)?;
                    pairing::pair(&door, &selected, &client, target, alone).await
                } else {
                    let secret = secret_file
                        .as_deref()
                        .map(pairing::read_secret)
                        .transpose()?;
                    let showing = pairing::Showing {
                        link,
                        secret,
                        alone,
                    };
                    pairing::wait(&door, &selected, &client.admin(), showing).await
                }
            }
            Command::Devices => {
                let selected = connect::profile(&config, profile).await?;
                let client = connect::client_of(&selected).await?;
                pairing::hosts(&client).await
            }
            Command::Tunnel { device, port } => {
                let selected = connect::profile(&config, profile).await?;
                let client = connect::client_of(&selected).await?;
                tunnels::tunnel(&client, &device, port).await
            }
            Command::Forward {
                device,
                port,
                local_port,
                socks,
            } => {
                let selected = connect::profile(&config, profile).await?;
                let client = connect::client_of(&selected).await?;
                match port {
                    Some(port) if !socks => {
                        tunnels::forward(&client, &device, port, local_port).await
                    }
                    _ => tunnels::socks(&client, &device, local_port).await,
                }
            }
            Command::Ignore { device, undo } => {
                let selected = connect::profile(&config, profile).await?;
                let client = connect::client_of(&selected).await?;
                pairing::ignore(&client, &device, undo).await
            }
            Command::Unpair { host, alone, force } => {
                let selected = connect::profile(&config, profile).await?;
                let client = connect::client_of(&selected).await?;
                pairing::unpair(&client, &host, force, alone).await
            }
            Command::Login { cloud_url } => {
                let door = connect::front_door(&config).await?;
                // Without --profile the daemon chooses: the profile already
                // bound to this account, or the unbound one.
                let selected = match profile {
                    Some(wanted) => Some(connect::select(&door, Some(wanted)).await?),
                    None => None,
                };
                pairing::login(&door, selected.as_ref(), &cloud_url).await
            }
            Command::Logout => {
                let selected = connect::profile(&config, profile).await?;
                let admin = connect::client_of(&selected).await?.admin();
                pairing::logout(admin, &selected).await
            }
            Command::Internal {
                command: Internal::Browser { .. },
            } => {
                browser::run(browser::Sockets {
                    front_door: config.front_door(),
                })
                .await
            }
            Command::Internal {
                command:
                    Internal::Sandbox {
                        command: InSandbox::Apply,
                    },
            } => sandbox::apply(&config, config_path.as_deref()).await,
            Command::Internal {
                command:
                    Internal::Sandbox {
                        command: InSandbox::Whose,
                    },
            } => sandbox::whose(&config),
            Command::Internal {
                command:
                    Internal::Sandbox {
                        command: InSandbox::Rest,
                    },
            } => Ok(node::sandboxed::sleep_early(&config.root)?),
            Command::Internal {
                command:
                    Internal::Sandbox {
                        command: InSandbox::Clean,
                    },
            } => sandbox::clean(&config).await,
            #[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
            Command::Internal {
                command: Internal::SshAdd { installed },
            } => ssh_add::add(&config, config_path.as_deref(), profile, installed).await,
            #[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
            Command::Internal {
                command: Internal::SshLink,
            } => pairing::relay(&connect::profile(&config, profile).await?).await,
            // Where SSH's far end is in scope the two arms above answer,
            // and this one is never reached.
            #[allow(unreachable_patterns)]
            Command::Internal {
                command: Internal::SshAdd { .. } | Internal::SshLink,
            } => {
                anyhow::bail!("only a Mac or a Linux machine can be added over SSH")
            }
            command => {
                let client = connect::client(&config, profile).await?;
                match command {
                    Command::Ls => verbs::ls(&client).await,
                    Command::New {
                        agent,
                        name,
                        cwd,
                        worktree,
                        sandbox,
                        on,
                        branch,
                        pr,
                        model,
                        effort,
                        permission,
                        mode,
                        prompt,
                        resume,
                        continue_newest,
                        args,
                    } => {
                        let host = connect::profile(&config, profile).await?.id;
                        let create = verbs::Create {
                            agent,
                            name,
                            cwd,
                            model,
                            effort,
                            permission,
                            mode,
                            prompt,
                            resume,
                            continue_newest,
                            args,
                        };
                        let from = (branch.map(At::Branch)).or(pr.map(At::PullRequest));
                        let start_from = from.map(|at| wire::StartFrom { at: Some(at) });
                        if sandbox {
                            let on = on.as_deref();
                            in_sandboxes::start(&client, &host, create, start_from, on).await
                        } else {
                            let new_worktree = worktree.then_some(wire::NewWorktree { start_from });
                            verbs::create(&client, &host, create, new_worktree).await
                        }
                    }
                    Command::Sandbox { command } => match command {
                        SandboxCommand::Connect { to } => in_sandboxes::connect(&client, &to).await,
                        SandboxCommand::Disconnect { from, yes } => {
                            in_sandboxes::disconnect(&client, &from, yes).await
                        }
                        SandboxCommand::List => in_sandboxes::list(&client).await,
                    },
                    Command::Secret { command } => match command {
                        SecretCommand::Add {
                            name,
                            description,
                            website,
                        } => secrets::add(&client, &name, description, &website).await,
                        SecretCommand::List => secrets::list(&client).await,
                        SecretCommand::Run { env, command } => {
                            secrets::run(&client, &env, command).await
                        }
                        SecretCommand::Rm { secret, force } => {
                            secrets::rm(&client, &secret, force).await
                        }
                    },
                    Command::Send { agent, text } => {
                        verbs::send(&client, &agent, &text.join(" ")).await
                    }
                    Command::Settle { agent } => verbs::settle(&client, &agent).await,
                    Command::Resume { agent, text } => {
                        let text = text.join(" ");
                        let text = Some(text.as_str()).filter(|text| !text.is_empty());
                        verbs::resume(&client, &agent, text).await
                    }
                    Command::Rename { agent, name } => verbs::rename(&client, &agent, &name).await,
                    Command::Rm {
                        agent,
                        discard_changes,
                    } => verbs::delete(&client, &agent, discard_changes).await,
                    Command::Dump { reason, send } => {
                        verbs::dump(&client.admin(), reason, send).await
                    }
                    _ => unreachable!("dispatched above"),
                }
            }
        }
    })
}

/// A refusal from the node, or from the host it carried the call to, as a
/// person reads it: the refusal's own words, or what a lost connection
/// means.
pub(crate) fn refused(error: client::RpcError) -> anyhow::Error {
    match error {
        client::RpcError::Transport(words) | client::RpcError::NoConnection(words)
            if words.is_empty() =>
        {
            anyhow::anyhow!("the amux daemon went away")
        }
        client::RpcError::Transport(words) | client::RpcError::NoConnection(words) => {
            anyhow::anyhow!("the amux daemon went away: {words}")
        }
        client::RpcError::Refused(error) if error.message.is_empty() => {
            anyhow::anyhow!("{}", Code::from_i32(error.code).description())
        }
        client::RpcError::Refused(error) => anyhow::anyhow!("{}", error.message),
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory as _;

    use super::*;

    /// The catalogue helper takes an ACP agent's arguments in order, a
    /// flag among them, and none for Claude or Codex.
    #[test]
    fn the_catalogue_helper_takes_an_acp_agents_arguments_in_order() {
        let parsed = |args: &[&str]| match Cli::try_parse_from(args).unwrap().command {
            Some(Command::Internal {
                command: Internal::Catalogue { provider, args, .. },
            }) => (provider, args),
            other => panic!("not the catalogue helper: {other:?}"),
        };
        let (provider, args) = parsed(&[
            "amux",
            "internal",
            "catalogue",
            "mine",
            "--command",
            "/opt/mine",
            "--arg",
            "serve",
            "--arg",
            "--stdio",
            "--out",
            "o",
        ]);
        assert_eq!(provider, "mine");
        assert_eq!(args, ["serve", "--stdio"]);
        let (_, args) = parsed(&[
            "amux",
            "internal",
            "catalogue",
            "claude",
            "--command",
            "claude",
            "--out",
            "o",
        ]);
        assert!(args.is_empty());
    }

    /// These names are a contract between builds: a peer over SSH runs
    /// whichever `amux` it finds, an agent's tool server names the build
    /// that launched it, and an agent outlives a daemon update.
    #[test]
    fn amux_internal_keeps_the_names_other_builds_call() {
        for args in [
            &["amux", "internal", "agent", "dir"][..],
            &[
                "amux",
                "internal",
                "catalogue",
                "claude",
                "--command",
                "c",
                "--out",
                "o",
            ],
            &[
                "amux",
                "internal",
                "catalogue",
                "grok",
                "--command",
                "grok",
                "--arg",
                "agent",
                "--arg",
                "stdio",
                "--out",
                "o",
            ],
            &[
                "amux",
                "internal",
                "redeem",
                "codex",
                "--command=c",
                "--account=00",
                "--host=00",
                "--credit=r",
                "--idempotency-key=k",
                "--out",
                "o",
            ],
            &["amux", "internal", "mcp", "dir"],
            &["amux", "internal", "sandbox", "apply"],
            &["amux", "internal", "sandbox", "whose"],
            &["amux", "internal", "sandbox", "clean"],
            &["amux", "internal", "terminal", "dir"],
            &["amux", "internal", "ssh-add"],
            &["amux", "internal", "ssh-add", "--installed"],
            &["amux", "internal", "ssh-ask", "socket", "--", "-question?"],
            &["amux", "internal", "ssh-link"],
            &["amux", "internal", "browser"],
            &["amux", "internal", "browser", "chrome-extension://abc/"],
            &[
                "amux",
                "internal",
                "browser",
                "chrome-extension://abc/",
                "--parent-window=0",
            ],
        ] {
            Cli::try_parse_from(args).unwrap_or_else(|error| panic!("{args:?}: {error}"));
        }
    }

    /// A computer's amux and root's part of it are updated apart, and each runs
    /// the other; the service's unit is as an earlier version installed it.
    #[cfg(unix)] // out of scope on Windows: holding sandboxes
    #[test]
    fn a_computer_keeps_the_commands_its_two_parts_run_of_each_other() {
        assert_eq!(node::held_here::GRANTED, "granted");
        for args in [
            &["amux", "vmd"][..],
            &["amux", "setup", "sandboxes", "--update", "--yes"],
            &["amux", "setup", "sandboxes", "--off", "--yes"],
            &[
                "amux",
                "setup",
                "sandboxes",
                "--begin",
                "--memory=8",
                "--disk=40",
                "--channel=stable",
            ],
        ] {
            Cli::try_parse_from(args).unwrap_or_else(|error| panic!("{args:?}: {error}"));
        }
    }

    #[test]
    fn rm_keeps_a_worktrees_changes_unless_told_to_discard_them() {
        let parsed = |args: &[&str]| match Cli::try_parse_from(args).unwrap().command {
            Some(Command::Rm {
                agent,
                discard_changes,
            }) => (agent, discard_changes),
            other => panic!("{other:?}"),
        };
        assert_eq!(parsed(&["amux", "rm", "fix"]), ("fix".to_owned(), false));
        assert_eq!(
            parsed(&["amux", "rm", "fix", "--discard-changes"]),
            ("fix".to_owned(), true)
        );
    }

    #[test]
    fn new_starts_in_a_new_worktree_only_when_asked() {
        let parsed = |args: &[&str]| match Cli::try_parse_from(args).unwrap().command {
            Some(Command::New { name, worktree, .. }) => (name, worktree),
            other => panic!("{other:?}"),
        };
        assert_eq!(parsed(&["amux", "new", "claude"]), (None, false));
        assert_eq!(
            parsed(&["amux", "new", "codex", "--worktree", "--name", "fix-scroll"]),
            (Some("fix-scroll".to_owned()), true)
        );
        assert_eq!(
            parsed(&["amux", "new", "claude", "--worktree"]),
            (None, true)
        );
    }

    /// What a person is told to type once sandboxes are on can be typed.
    #[test]
    #[cfg(unix)] // out of scope on Windows: holding sandboxes
    fn the_first_sandbox_is_started_as_setting_them_up_says() {
        let (_, command) = sandboxes::START_ONE.split_once(": ").unwrap();
        let (words, prompt) = command.split_once('"').unwrap();
        let args = words.split_whitespace().chain(prompt.strip_suffix('"'));
        assert!(matches!(
            Cli::try_parse_from(args).unwrap().command,
            Some(Command::New { sandbox: true, .. })
        ));
    }

    /// A sandbox is told what to do as it is asked for, and work starts from
    /// a branch or a pull request only where it has a copy of its own.
    #[test]
    fn new_starts_from_somewhere_only_apart_from_the_checkout() {
        let new = |rest: &[&str]| {
            let args = ["amux", "new", "claude"].iter().chain(rest);
            Cli::try_parse_from(args).is_ok()
        };
        for taken in [
            &["--sandbox", "--prompt", "fix it"][..],
            &[
                "--sandbox",
                "--prompt",
                "fix it",
                "--on",
                "boat",
                "--pr",
                "482",
            ],
            &["--sandbox", "--prompt", "fix it", "--branch", "main"],
            &["--worktree", "--pr", "482"],
            &["--worktree", "--branch", "main"],
        ] {
            assert!(new(taken), "{taken:?}");
        }
        for refused in [
            &["--sandbox"][..],
            &["--sandbox", "--prompt", "fix it", "--worktree"],
            &["--sandbox", "--prompt", "fix it", "--continue"],
            &[
                "--sandbox",
                "--prompt",
                "fix it",
                "--pr",
                "1",
                "--branch",
                "b",
            ],
            &["--on", "boat"],
            &["--worktree", "--on", "boat"],
            &["--pr", "482"],
            &["--branch", "main"],
        ] {
            assert!(!new(refused), "{refused:?}");
        }
    }

    /// `amux new` takes the permission and the mode apart.
    #[test]
    fn new_takes_a_permission_and_a_mode() {
        let parsed = |args: &[&str]| match Cli::try_parse_from(args).unwrap().command {
            Some(Command::New {
                permission, mode, ..
            }) => (permission, mode),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            parsed(&[
                "amux",
                "new",
                "antigravity",
                "--permission",
                "accept-edits",
                "--mode",
                "plan"
            ]),
            (Some("accept-edits".to_owned()), Some("plan".to_owned()))
        );
        assert_eq!(parsed(&["amux", "new", "claude"]), (None, None));
    }

    /// The help a person sees lists the commands they run and nothing amux
    /// runs on itself; the hidden entries still parse.
    #[test]
    fn help_lists_only_what_people_run() {
        let help = Cli::command().render_help().to_string();
        let listed: Vec<&str> = help
            .lines()
            .skip_while(|line| !line.starts_with("Commands:"))
            .skip(1)
            .take_while(|line| !line.is_empty())
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        assert_eq!(
            listed,
            [
                "attach",
                "ls",
                "new",
                "send",
                "settle",
                "resume",
                "rename",
                "rm",
                "sandbox",
                "secret",
                "dump",
                "pair",
                "devices",
                "tunnel",
                "forward",
                "ignore",
                "unpair",
                "login",
                "logout",
                "profile",
                "status",
                "update",
                "uninstall",
                "config",
                "server",
                "setup",
                "help",
            ]
        );
        // Every line here but `internal agent`, `internal catalogue` and
        // `internal chats` is run by something an earlier build wrote or a host at another
        // version: a login item or service unit, a supervisor handing over to
        // the release it installed, a running agent's provider, a paired
        // host over SSH. Those lines keep parsing in every later build; a
        // line is added here, never changed. Windows' login item runs
        // `amux-launch supervise --config <path>`, which runs amux with the
        // same words, and `amux supervise` honours the launcher's pipe named
        // in AMUX_LAUNCH_LINEAGE (keeps it, hands it to its successor, and
        // writes `0` to it before a deliberate exit) and AMUX_LAUNCH_RESTART
        // (a restart that finds a stop asked for exits without a daemon).
        assert_eq!(node::supervisor::LINEAGE_ENV, "AMUX_LAUNCH_LINEAGE");
        assert_eq!(node::supervisor::RESTART_ENV, "AMUX_LAUNCH_RESTART");
        for hidden in [
            &["amux", "supervise"][..],
            &["amux", "--config", "/config.toml", "supervise"],
            &["amux", "supervise", "--config", "/config.toml"],
            &["amux", "supervise", "--inherit", "state"],
            &["amux", "daemon"],
            &["amux", "relay"],
            #[cfg(unix)] // out of scope on Windows: holding sandboxes
            &["amux", "vmd"],
            &["amux", "internal", "agent", "/dir"],
            &[
                "amux",
                "internal",
                "chats",
                "grok",
                "--command=/bin/grok",
                "--arg=--stdio",
                "--folder=/code",
                "--out=/out",
            ],
            &["amux", "internal", "mcp", "/dir"],
            &["amux", "internal", "ssh-add", "--installed"],
            &[
                "amux",
                "internal",
                "ssh-ask",
                "/ask.sock",
                "--",
                "Password:",
            ],
            &["amux", "internal", "ssh-link", "--profile", "abc"],
            &["amux", "internal", "browser", "chrome-extension://abc/"],
            &[
                "amux",
                "internal",
                "browser",
                "chrome-extension://abc/",
                "--parent-window=0",
            ],
            &[
                "amux",
                "internal",
                "catalogue",
                "claude",
                "--command",
                "claude",
                "--out",
                "/out",
            ],
        ] {
            assert!(Cli::try_parse_from(hidden).is_ok(), "{hidden:?}");
        }
    }

    #[test]
    fn the_clap_definition_is_consistent() {
        Cli::command().debug_assert();
    }
}
