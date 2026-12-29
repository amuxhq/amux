//! Pretend sign-ins: those of `claude`, `gh`, `agy` and `grok`, and the
//! account half of Codex's server, which print what the real programs print;
//! and how those programs say their version and update themselves.
//!
//! A folder stands for the vendors. A test writes there what the person has
//! ([`Vendor`]), and approves a sign-in as they would on the vendor's page.

use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use serde_json::{Value, json};

/// The code a person copies from Claude's or Google's last page.
pub const PASTED_CODE: &str = "right#code";
/// The code GitHub's and OpenAI's pages ask for.
pub const DEVICE_CODE: &str = "ABCD-1234";
/// The token a new GitHub sign-in gets.
pub const NEW_GITHUB_TOKEN: &str = "gho_new";
/// What Antigravity and Grok keep of a sign-in made for sandboxes.
pub const ANTIGRAVITY_PASS: &str = "google's for sandboxes";
pub const GROK_PASS: &str = "xai's for sandboxes";
/// The version each program is at until it updates itself.
pub const VERSION: &str = "1.0.0";
/// The one it then is at.
pub const NEXT_VERSION: &str = "1.1.0";

/// How often an approval is looked for before giving up: a minute of it.
const MOST_LOOKS: usize = 12_000;
/// How many codes the pretend Claude reads.
const MOST_CODES: usize = 10;
const APPROVED: &str = "approved";
const PASS: &str = "pass";
const NEXT_PASS: &str = "next-pass";
const RENEWALS: &str = "renewals";
const CODES: &str = "codes";
const TOKEN: &str = "token";
const LOCKED: &str = "locked";
const HELD_BACK: &str = "held-back";
/// What an update says that leaves its program as it was.
pub const NO_NEWER: &str = "Already the newest on this channel.";

/// The token `claude setup-token` makes.
pub fn claude_token() -> String {
    format!("sk-ant-oat01-{}", "aB3_".repeat(24))
}

/// A Codex pass good from `issued_s` to `ends_s`.
pub fn codex_pass(issued_s: i64, ends_s: i64) -> String {
    codex_pass_of("account", issued_s, ends_s)
}

/// One for the ChatGPT account `account`.
pub fn codex_pass_of(account: &str, issued_s: i64, ends_s: i64) -> String {
    let claims = json!({
        "iat": issued_s,
        "exp": ends_s,
        "https://api.openai.com/auth": { "chatgpt_account_id": account },
    });
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(claims.to_string());
    format!("e30.{encoded}.c2lnbmF0dXJl")
}

/// The vendors and this computer's sign-ins, in a folder.
#[derive(Clone, Debug)]
pub struct Vendor(pub PathBuf);

impl Vendor {
    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).expect("the pretend vendor's folder");
    }

    /// This computer's `gh` is signed in with `token`.
    pub fn signed_in_to_github(&self, token: &str) {
        std::fs::create_dir_all(self.0.join("gh")).expect("a folder");
        self.write("gh/token", token);
    }

    /// This computer's Codex is signed in with `pass`.
    pub fn signed_in_to_codex(&self, pass: &str) {
        std::fs::create_dir_all(self.0.join("codex")).expect("a folder");
        self.write("codex/pass", pass);
    }

    /// The keychain of this Mac takes nothing until somebody unlocks it.
    pub fn keychain_is_locked(&self) {
        self.write(LOCKED, "");
    }

    /// Updates end well and change nothing, or no longer do.
    pub fn holds_updates_back(&self, does: bool) {
        match does {
            true => self.write(HELD_BACK, ""),
            false => std::fs::remove_file(self.0.join(HELD_BACK)).expect("it did"),
        }
    }

    /// What `program` keeps of its own sign-in on this computer.
    pub fn held_here(&self, program: &str) -> Option<String> {
        std::fs::read_to_string(self.0.join(program).join(TOKEN)).ok()
    }

    /// Keeps `program`'s own sign-in in this computer's keychain.
    fn keep_here(&self, program: &str, token: &str) -> i32 {
        if self.0.join(LOCKED).exists() {
            eprintln!("Couldn't write to the keychain: User interaction is not allowed.");
            eprintln!("Not signed in.");
            return 1;
        }
        keep(&self.0.join(program).join(TOKEN), token)
    }

    /// The pass Codex gets next, by a renewal or a new sign-in.
    pub fn next_codex_pass(&self, pass: &str) {
        self.write(NEXT_PASS, pass);
    }

    /// The person approves, on the page they were sent to.
    pub fn approve(&self) {
        self.write(APPROVED, "");
    }

    /// How many times this computer's Codex got its next pass.
    pub fn renewals(&self) -> usize {
        self.count(RENEWALS)
    }

    /// How many codes were given out for a person to type on a page.
    pub fn codes(&self) -> usize {
        self.count(CODES)
    }

    fn count(&self, name: &str) -> usize {
        std::fs::read_to_string(self.0.join(name)).map_or(0, |all| all.lines().count())
    }

    fn note(&self, name: &str) {
        let mut log = std::fs::OpenOptions::new();
        let log = log.create(true).append(true).open(self.0.join(name));
        let _ = writeln!(log.expect("the pretend vendor's folder"), "one");
    }

    fn wait_for_approval(&self) {
        self.note(CODES);
        for _ in 0..MOST_LOOKS {
            if self.0.join(APPROVED).exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        eprintln!("nobody approved the pretend sign-in");
        std::process::exit(1);
    }
}

/// Plays whichever program `args` belong to; its exit status.
pub fn main(dir: &Path, args: &[String]) -> i32 {
    let vendor = Vendor(dir.to_owned());
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["setup-token"] => claude(|| {
            println!("\x1b[2GYour\x1b[7GOAuth\x1b[13Gtoken\x1b[19G(valid for 1 year):\r");
            println!("\x1b[33m{}\x1b[39m\r", claude_token());
            0
        }),
        ["auth", "login"] => claude(|| {
            println!("Login successful.\r");
            vendor.keep_here("claude", "claude's own")
        }),
        ["login", "--no-browser"] => antigravity(&vendor),
        ["login", "--device-auth"] => grok(&vendor),
        ["--version"] => {
            println!("{} {}", called(), version(&vendor));
            0
        }
        ["update", "--check", "--json"] => {
            println!("{}", json!({ "latestVersion": NEXT_VERSION }));
            0
        }
        ["update" | "upgrade", ..] if vendor.0.join(HELD_BACK).exists() => {
            println!("{NO_NEWER}");
            0
        }
        ["update" | "upgrade", ..] => {
            println!("Fetching {NEXT_VERSION}");
            keep(&vendor.0.join("versions").join(called()), NEXT_VERSION)
        }
        ["config", "get", "user", ..] => {
            println!("ada");
            i32::from(!gh_home(&vendor).join(TOKEN).exists())
        }
        ["auth", "token", ..] => gh_token(&gh_home(&vendor)),
        ["auth", "login", ..] => gh_login(&vendor, &words),
        ["app-server", ..] => codex(&vendor),
        _ => {
            eprintln!("the pretend sign-in does not know {args:?}");
            2
        }
    }
}

/// The name this program was started by.
fn called() -> String {
    let path = std::env::args_os().next().map(PathBuf::from);
    let name = path.as_deref().and_then(Path::file_stem);
    name.unwrap_or_default().to_string_lossy().into_owned()
}

fn version(vendor: &Vendor) -> String {
    let kept = std::fs::read_to_string(vendor.0.join("versions").join(called()));
    kept.unwrap_or_else(|_| VERSION.to_owned())
}

/// Writes `text` to `path`; the exit status that says whether it could.
fn keep(path: &Path, text: &str) -> i32 {
    let made = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    i32::from(made.and_then(|()| std::fs::write(path, text)).is_err())
}

/// As `agy` 1.6.4 does, by the words in it.
fn antigravity(vendor: &Vendor) -> i32 {
    println!("Open this URL in your browser to sign in:\r");
    println!("https://accounts.google.com/o/oauth2/auth?abc\r");
    print!("Enter the authorization code: ");
    let _ = std::io::stdout().flush();
    let mut code = String::new();
    let read = std::io::stdin().lock().read_line(&mut code);
    if read.is_err() || code.trim() != PASTED_CODE {
        println!("Invalid code\r");
        return 1;
    }
    println!("Signed in as ada@example.com\r");
    if std::env::var_os("AGY_CLI_FORCE_FILE_TOKEN_STORAGE").is_none() {
        return vendor.keep_here("antigravity", "google's own");
    }
    let home = std::env::home_dir().unwrap_or_default();
    let file = home.join(".gemini/antigravity-cli/antigravity-oauth-token-unified");
    keep(&file, ANTIGRAVITY_PASS)
}

/// As Grok 1.0.122 does, by the words in it.
fn grok(vendor: &Vendor) -> i32 {
    println!("To sign in, open this URL in your browser:\r\n\r");
    println!("  \x1b[4mhttps://auth.x.ai/device?user_code={DEVICE_CODE}\x1b[0m\r\n\r");
    println!("Confirm this code in your browser:\r\n\r\n  \x1b[1m{DEVICE_CODE}\x1b[0m\r\n\r");
    println!("Waiting for authorization...\r");
    vendor.wait_for_approval();
    println!(" Signed in as ada@example.com\r");
    match std::env::var_os("GROK_HOME") {
        Some(home) => keep(&Path::new(&home).join("auth.json"), GROK_PASS),
        None => vendor.keep_here("grok", "xai's own"),
    }
}

/// Draws as Claude Code 2.1.358 does: words placed by the cursor rather than
/// spaced, and the link a hyperlink. Ends as `signed_in` does.
fn claude(signed_in: impl Fn() -> i32) -> i32 {
    let page = "https://claude.ai/oauth/authorize?abc";
    println!("\x1b[2G\x1b[1mThis\x1b[7Gwill\x1b[12Gguide\x1b[18Gyou\x1b[22m\r");
    println!("\x1b]8;id=1;{page}\x07\x1b[38;5;248m{page}\x1b[39m\x1b]8;;\x07\r");
    println!("\x1b[2GPaste\x1b[8Gcode\x1b[13Ghere\x1b[18Gif\x1b[21Gprompted\r");
    for line in std::io::stdin().lock().lines().take(MOST_CODES) {
        let Ok(line) = line else { break };
        if line.trim() == PASTED_CODE {
            return signed_in();
        }
        println!("\x1b[2GThat\x1b[7Gdoesn't\x1b[15Glook like the full code.\r");
    }
    1
}

fn gh_home(vendor: &Vendor) -> PathBuf {
    std::env::var_os("GH_CONFIG_DIR").map_or_else(|| vendor.0.join("gh"), PathBuf::from)
}

fn gh_token(home: &Path) -> i32 {
    match std::fs::read_to_string(home.join(TOKEN)) {
        Ok(token) => {
            println!("{token}");
            0
        }
        Err(_) => {
            eprintln!("no oauth token found for github.com");
            1
        }
    }
}

fn gh_login(vendor: &Vendor, words: &[&str]) -> i32 {
    // Without it the real one puts the token in the computer's keychain.
    let in_keychain = !words.contains(&"--insecure-storage");
    eprintln!("\n! First copy your one-time code: {DEVICE_CODE}");
    eprintln!("Open this URL to continue in your web browser: https://github.com/login/device");
    vendor.wait_for_approval();
    match in_keychain {
        true => vendor.keep_here("gh", NEW_GITHUB_TOKEN),
        false => keep(&gh_home(vendor).join(TOKEN), NEW_GITHUB_TOKEN),
    }
}

fn codex(vendor: &Vendor) -> i32 {
    let home = std::env::var_os("CODEX_HOME");
    let home = home.map_or_else(|| vendor.0.join("codex"), PathBuf::from);
    let pass = home.join(PASS);
    let next = || {
        std::fs::create_dir_all(&home).expect("Codex's folder");
        std::fs::copy(vendor.0.join(NEXT_PASS), &pass).expect("a next pass")
    };
    let say = |message: Value| {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{message}").and_then(|()| out.flush());
    };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let message: Value = serde_json::from_str(&line).expect("JSON from amux");
        let Some(id) = message.get("id") else {
            continue;
        };
        let params = &message["params"];
        let held = std::fs::read_to_string(&pass).ok();
        let mut then = None;
        let result = match message["method"].as_str().unwrap_or_default() {
            "initialize" => json!({ "userAgent": "amux/0.180.0", "codexHome": home }),
            "getAuthStatus" => json!({
                "authMethod": held.as_ref().map(|held| match held.starts_with("sk-") {
                    true => "apikey",
                    false => "chatgpt",
                }),
                "authToken": held,
                "requiresOpenaiAuth": true,
            }),
            "account/read" => {
                if held.is_some() && params["refreshToken"] == true {
                    next();
                    vendor.note(RENEWALS);
                }
                let account =
                    held.map(|_| json!({ "type": "chatgpt", "planType": "pro", "email": "a@b.c" }));
                json!({ "account": account, "requiresOpenaiAuth": true })
            }
            "model/list" | "skills/list" => json!({ "data": [], "nextCursor": null }),
            "account/login/start" => {
                then = Some("account/login/completed");
                json!({
                    "type": "chatgptDeviceCode",
                    "loginId": "login",
                    "verificationUrl": "https://auth.openai.com/codex/device",
                    "userCode": DEVICE_CODE,
                })
            }
            other => {
                let error =
                    json!({ "code": -32601, "message": format!("method not found: {other}") });
                say(json!({ "id": id, "error": error }));
                continue;
            }
        };
        say(json!({ "id": id, "result": result }));
        if let Some(method) = then {
            vendor.wait_for_approval();
            next();
            say(
                json!({ "method": method, "params": { "loginId": "login", "success": true, "error": null } }),
            );
        }
    }
    0
}
