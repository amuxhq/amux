//! Pretend sign-ins: `claude setup-token`, `gh auth`, and the account half
//! of Codex's server, which print what the real programs print.
//!
//! A folder stands for the vendors. A test writes there what the person has
//! ([`Vendor`]), and approves a sign-in as they would on the vendor's page.

use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use serde_json::{Value, json};

/// The code a person copies from Claude's last page.
pub const CLAUDE_CODE: &str = "right#code";
/// The code GitHub's and OpenAI's pages ask for.
pub const DEVICE_CODE: &str = "ABCD-1234";
/// The token a new GitHub sign-in gets.
pub const NEW_GITHUB_TOKEN: &str = "gho_new";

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
        ["setup-token"] => claude(),
        ["auth", "token", ..] => gh_token(&gh_home(&vendor)),
        ["auth", "login", ..] => gh_login(&vendor, &words),
        ["app-server", ..] => codex(&vendor),
        _ => {
            eprintln!("the pretend sign-in does not know {args:?}");
            2
        }
    }
}

/// Draws as Claude Code 2.1.358 does: words placed by the cursor rather than
/// spaced, and the link a hyperlink.
fn claude() -> i32 {
    let page = "https://claude.ai/oauth/authorize?abc";
    println!("\x1b[2G\x1b[1mThis\x1b[7Gwill\x1b[12Gguide\x1b[18Gyou\x1b[22m\r");
    println!("\x1b]8;id=1;{page}\x07\x1b[38;5;248m{page}\x1b[39m\x1b]8;;\x07\r");
    println!("\x1b[2GPaste\x1b[8Gcode\x1b[13Ghere\x1b[18Gif\x1b[21Gprompted\r");
    for line in std::io::stdin().lock().lines().take(MOST_CODES) {
        let Ok(line) = line else { break };
        if line.trim() == CLAUDE_CODE {
            println!("\x1b[2GYour\x1b[7GOAuth\x1b[13Gtoken\x1b[19G(valid for 1 year):\r");
            println!("\x1b[33m{}\x1b[39m\r", claude_token());
            return 0;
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
    if !words.contains(&"--insecure-storage") {
        eprintln!("the pretend gh has no keychain");
        return 1;
    }
    eprintln!("\n! First copy your one-time code: {DEVICE_CODE}");
    eprintln!("Open this URL to continue in your web browser: https://github.com/login/device");
    vendor.wait_for_approval();
    let kept = std::fs::write(gh_home(vendor).join(TOKEN), NEW_GITHUB_TOKEN);
    i32::from(kept.is_err())
}

fn codex(vendor: &Vendor) -> i32 {
    let home = std::env::var_os("CODEX_HOME");
    let home = home.map_or_else(|| vendor.0.join("codex"), PathBuf::from);
    let pass = home.join(PASS);
    let next = || std::fs::copy(vendor.0.join(NEXT_PASS), &pass).expect("a next pass");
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
