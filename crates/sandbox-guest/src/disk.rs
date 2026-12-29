//! Looking through a whole disk for what may not be on it.
//!
//! A repository's setup runs with its person's GitHub sign-in and shared
//! files in place, and the disk it leaves is kept for later sandboxes. What
//! amux put there amux takes away; this finds what the setup itself wrote of
//! it somewhere else, in an `.npmrc` or a container's settings, say.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use prost::Message as _;
use wire::shared_sign_in::SignIn;
use wire::{SharedFile, SharedSignIn, SharedValue};

use crate::files::file_name;

/// Shorter ones are anywhere by chance.
const SHORTEST: usize = 8;
/// One read of a file.
const CHUNK: usize = 1 << 20;
/// How many places are told of.
const MOST: usize = 10;

/// Something of the person's, and what they would call it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Secret {
    pub name: String,
    pub value: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Found {
    /// What was found.
    pub name: String,
    pub at: PathBuf,
}

/// Every secret in what a sandbox was given for `repository`, but for the
/// files `is_absent` says were never put there. A file holds ordinary settings
/// too, which are on any disk: those that `is_public`, which the repository
/// itself says, are left out, and so are those nobody could tell from ordinary
/// words.
pub fn secrets(
    values: &[SharedValue],
    repository: &str,
    is_absent: impl Fn(&str) -> bool,
    is_public: impl Fn(&str) -> bool,
) -> Vec<Secret> {
    let mut secrets = Vec::new();
    for value in values {
        let Some(held) = value.value.as_deref() else {
            continue;
        };
        if let Some(program) = value.name.strip_prefix("sign-in/") {
            let Ok(sign_in) = SharedSignIn::decode(held) else {
                continue;
            };
            let each = match sign_in.sign_in {
                Some(SignIn::Token(one) | SignIn::ApiKey(one)) => vec![one.into_bytes()],
                Some(SignIn::Pass(file)) => vec![file],
                Some(SignIn::Variables(keys)) => {
                    keys.values.into_values().map(String::into_bytes).collect()
                }
                None => Vec::new(),
            };
            secrets.extend(each.into_iter().map(|value| Secret {
                name: format!("the sign-in for {program}"),
                value,
            }));
        }
        if let Some(path) = value.name.strip_prefix(&file_name(repository, ""))
            && !is_absent(path)
            && let Ok(file) = SharedFile::decode(held)
        {
            let text = String::from_utf8_lossy(&file.contents);
            let mut found = |name: String, value: &str| {
                if !is_public(value) {
                    let value = value.as_bytes().to_vec();
                    secrets.push(Secret { name, value });
                }
            };
            let (settings, is_all) = settings(&text);
            for (variable, value) in settings {
                for part in telling(&variable, &value) {
                    found(format!("`{variable}` of `{path}`"), part);
                }
            }
            if is_all {
                continue;
            }
            let whole = file.contents.trim_ascii();
            for part in made(&text) {
                // The one key of a file that is nothing else is that file.
                if part != text.trim().trim_end_matches('=') {
                    found(format!("part of `{path}`"), part);
                }
            }
            // A key may be no text at all. Git is asked of one line at a time.
            let line = std::str::from_utf8(whole).ok();
            let line = line.filter(|text| !text.contains('\n'));
            if !line.is_some_and(&is_public) {
                secrets.push(Secret {
                    name: format!("`{path}`"),
                    value: whole.to_vec(),
                });
            }
        }
    }
    secrets.retain(|secret| secret.value.len() >= SHORTEST);
    secrets
}

/// The variables a file like `.env` sets, and whether that is all there is in
/// it. A value in quotes may go over several lines.
fn settings(text: &str) -> (Vec<(String, String)>, bool) {
    let (mut found, mut is_all) = (Vec::new(), true);
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let setting = line.split_once('=').filter(|(name, value)| {
            let plain = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
            // A key in base64 may end in some of these.
            let is_key = value.trim_matches('=').is_empty() && is_random(name.trim());
            !name.trim().is_empty() && name.trim().chars().all(plain) && !is_key
        });
        let Some((name, value)) = setting else {
            is_all = false;
            continue;
        };
        let value = value.trim();
        let quote = value.chars().next().filter(|first| "\"'`".contains(*first));
        let value = match quote {
            None => value.split(" #").next().unwrap_or(value).trim().to_owned(),
            Some(quote) => {
                let mut whole = value[1..].to_owned();
                while !whole.contains(quote) {
                    let Some(more) = lines.next() else { break };
                    whole.push('\n');
                    whole.push_str(more);
                }
                whole.split(quote).next().unwrap_or_default().to_owned()
            }
        };
        found.push((name.trim().to_owned(), value));
    }
    (found, is_all)
}

/// The parts of a setting's value that would give something away wherever
/// they were found: the password in an address, each line of a key, a value
/// whose name says that it is secret or that nobody would pick by hand. One
/// that is secret by its name is so whole too: a password may be words none
/// of which says anything.
fn telling<'a>(name: &str, value: &'a str) -> Vec<&'a str> {
    const SAY_SO: [&str; 10] = [
        "KEY",
        "SECRET",
        "TOKEN",
        "PASS",
        "PWD",
        "CREDENTIAL",
        "PRIVATE",
        "AUTH",
        "SALT",
        "SIGNATURE",
    ];
    let name = name.to_uppercase();
    let says_so = SAY_SO.iter().any(|word| name.contains(word));
    let whole = [value].into_iter().filter(|_| says_so);
    let parts = value.split(['\n', '"', '\'', ' ', ',']);
    // A key's lines are often written as one, with `\n` between.
    let parts = parts.flat_map(|part| part.split("\\n"));
    parts
        .flat_map(|part| match part.split_once("://") {
            None => vec![(part, says_so)],
            Some((_, rest)) => {
                let (before, query) = rest.split_once('?').unwrap_or((rest, ""));
                let (user, place) = match before.rsplit_once('@') {
                    Some((user, place)) => (Some(user), place),
                    None => (None, before),
                };
                let password = user.and_then(|user| user.split_once(':'));
                let whole = says_so.then_some((part, true));
                password
                    .map(|(_, password)| (password, true))
                    .into_iter()
                    .chain(
                        user.filter(|_| password.is_none())
                            .map(|user| (user, false)),
                    )
                    .chain(query.split('&').filter_map(|pair| {
                        let (_, value) = pair.split_once('=')?;
                        Some((value, false))
                    }))
                    .chain(place.split('/').map(|part| (part, false)))
                    .chain(whole)
                    .collect()
            }
        })
        .filter(|(part, sure)| part.len() >= SHORTEST && (*sure || is_random(part)))
        .map(|(part, _)| part)
        .filter(|part| !says_so || *part != value)
        .chain(whole)
        .collect()
}

/// The parts of a file of any form that look made by a machine. Not its every
/// line: `adapter: postgresql` is on any disk.
fn made(text: &str) -> Vec<&str> {
    let words = text.split(|c: char| c.is_whitespace() || "\"'`,;<>".contains(c));
    words
        .flat_map(|word| word.split("\\n"))
        .flat_map(|word| match word.contains("://") {
            true => telling("", word),
            false => {
                let parts = word.split([':', '=']);
                parts.filter(|part| is_random(part)).collect()
            }
        })
        .collect()
}

/// Whether `text` looks made by a machine: a long run of letters and digits
/// mixed, or the shape of a UUID.
fn is_random(text: &str) -> bool {
    let is_mixed = |run: &str| {
        run.bytes().any(|byte| byte.is_ascii_digit())
            && run.bytes().any(|byte| byte.is_ascii_alphabetic())
    };
    let hex = |run: &str| run.bytes().all(|byte| byte.is_ascii_hexdigit());
    let uuid = text.split('-').map(str::len).eq([8, 4, 4, 4, 12]) && text.split('-').all(hex);
    let runs = text.split(|c: char| !(c.is_ascii_alphanumeric() || "+/=".contains(c)));
    uuid || runs.into_iter().any(|run| run.len() >= 16 && is_mixed(run))
}

/// `text` with every secret in it blotted out.
pub fn without(text: &str, secrets: &[Secret]) -> String {
    let mut text = text.to_owned();
    for secret in secrets {
        if let Ok(value) = std::str::from_utf8(&secret.value) {
            text = text.replace(value, &format!("[{}]", secret.name));
        }
    }
    text
}

/// How `value` may be written: as it is, or in base64 with anything before
/// and after it, as a registry's sign-in has it.
fn ways(value: &[u8]) -> BTreeSet<Vec<u8>> {
    let mut ways = BTreeSet::from([value.to_vec()]);
    for before in 0..3 {
        let mut padded = vec![0; before];
        padded.extend_from_slice(value);
        // Those at the ends hold bits of what is beside it.
        let from = (before * 8).div_ceil(6);
        let to = padded.len() * 8 / 6;
        for text in [
            STANDARD_NO_PAD.encode(&padded),
            URL_SAFE_NO_PAD.encode(&padded),
        ] {
            let part = &text.as_bytes()[from..to];
            if part.len() >= SHORTEST {
                ways.insert(part.to_vec());
            }
        }
    }
    ways
}

/// Finds any of several texts in one pass.
struct Finder {
    /// Each text, and which secret it is of.
    texts: Vec<(Vec<u8>, usize)>,
    /// A bit for each hash of a text's first bytes.
    begins: Vec<u64>,
    longest: usize,
}

/// Three bytes as one of 65,536.
fn begin(bytes: &[u8]) -> usize {
    let three = usize::from(bytes[0]) | usize::from(bytes[1]) << 8 | usize::from(bytes[2]) << 16;
    (three.wrapping_mul(0x9E37_79B1) >> 12) & 0xFFFF
}

impl Finder {
    fn new(secrets: &[Secret]) -> Self {
        let texts: Vec<(Vec<u8>, usize)> = secrets
            .iter()
            .enumerate()
            .flat_map(|(at, secret)| ways(&secret.value).into_iter().map(move |way| (way, at)))
            .collect();
        let mut begins = vec![0; 1 << 10];
        for (text, _) in &texts {
            let at = begin(text);
            begins[at / 64] |= 1 << (at % 64);
        }
        let longest = texts.iter().map(|(text, _)| text.len()).max().unwrap_or(0);
        Finder {
            texts,
            begins,
            longest,
        }
    }

    /// Which secrets are in `bytes`.
    fn find(&self, bytes: &[u8], found: &mut BTreeSet<usize>) {
        for (at, three) in bytes.windows(3).enumerate() {
            let begin = begin(three);
            if self.begins[begin / 64] & 1 << (begin % 64) != 0 {
                let rest = &bytes[at..];
                let here = self.texts.iter().filter(|(text, _)| rest.starts_with(text));
                found.extend(here.map(|(_, of)| *of));
            }
        }
    }

    fn find_in(&self, path: &Path) -> io::Result<BTreeSet<usize>> {
        let mut found = BTreeSet::new();
        let mut file = File::open(path)?;
        let mut held = vec![0; CHUNK + self.longest];
        // What the last read ended with may begin one that goes on.
        let mut kept = 0;
        loop {
            let read = file.read(&mut held[kept..])?;
            if read == 0 {
                return Ok(found);
            }
            let end = kept + read;
            self.find(&held[..end], &mut found);
            kept = end.min(self.longest);
            held.copy_within(end - kept..end, 0);
        }
    }
}

/// Folders under `disk` that are no part of what is kept of it: the
/// kernel's own, what is in memory, and what shows files of the disk's
/// again.
fn elsewhere(disk: &Path) -> BTreeSet<PathBuf> {
    const KEPT: [&str; 8] = [
        "ext2", "ext3", "ext4", "xfs", "btrfs", "zfs", "f2fs", "vfat",
    ];
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    mounts
        .lines()
        .filter_map(|line| {
            let mut words = line.split(' ').skip(1);
            let (at, kind) = (PathBuf::from(words.next()?), words.next()?);
            (at != disk && !KEPT.contains(&kind)).then_some(at)
        })
        .collect()
}

/// Every place on the disk at `disk` that has one of `secrets`, up to a few.
/// `but` is where they are known to be.
pub fn search(disk: &Path, secrets: &[Secret], but: &[PathBuf]) -> io::Result<Vec<Found>> {
    let finder = Finder::new(secrets);
    if finder.texts.is_empty() {
        return Ok(Vec::new());
    }
    let elsewhere = elsewhere(disk);
    let mut folders = vec![disk.to_owned()];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(at(&folder, error)),
        };
        for entry in entries {
            let entry = entry?;
            let (kind, path) = (entry.file_type()?, entry.path());
            if but.contains(&path) || elsewhere.contains(&path) {
                continue;
            }
            // A name can say it too, but nobody names a file so.
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file() {
                files.push(path);
            }
        }
    }
    let (next, enough) = (AtomicUsize::new(0), AtomicBool::new(false));
    let all = Mutex::new((BTreeSet::new(), None));
    let threads = std::thread::available_parallelism().map_or(2, |count| count.get().min(8));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed))
                    && !enough.load(Ordering::Relaxed)
                {
                    let found = finder.find_in(path);
                    let mut all = all.lock().unwrap();
                    match found {
                        Ok(found) => all.0.extend(found.into_iter().map(|of| Found {
                            name: secrets[of].name.clone(),
                            at: path.clone(),
                        })),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) => all.1 = Some(at(path, error)),
                    }
                    if all.0.len() >= MOST || all.1.is_some() {
                        enough.store(true, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    let (found, error) = all.into_inner().unwrap();
    match error {
        Some(error) if found.is_empty() => Err(error),
        _ => Ok(found.into_iter().take(MOST).collect()),
    }
}

fn at(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "gho_PlantedPlanted0123456789";

    fn secret(name: &str, value: &str) -> Secret {
        Secret {
            name: name.into(),
            value: value.as_bytes().to_vec(),
        }
    }

    /// However a setup keeps it, across two reads of a file or in base64
    /// beside a user's name, it is found; what looks like it is not.
    #[test]
    fn a_planted_secret_is_found_wherever_a_setup_would_leave_it() {
        let dir = tempfile::tempdir().unwrap();
        let disk = dir.path();
        let write = |path: &str, bytes: &[u8]| {
            let at = disk.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, bytes).unwrap();
        };
        write("clean", &TOKEN.as_bytes()[..TOKEN.len() - 1]);
        write("where/it/is/known", TOKEN.as_bytes());
        let known = [disk.join("where/it/is/known")];
        let secrets = [secret("the sign-in for github", TOKEN)];
        let search = || search(disk, &secrets, &known).unwrap();
        assert_eq!(search(), []);

        write(
            "home/.npmrc",
            format!("//npm.pkg.github.com/:_authToken={TOKEN}\n").as_bytes(),
        );
        let mut across = vec![b'x'; CHUNK + TOKEN.len() - 5];
        across.extend_from_slice(TOKEN.as_bytes());
        across.extend_from_slice(b"and more");
        write("var/lib/db/1", &across);
        for user in ["a", "ab", "abc"] {
            let both = STANDARD_NO_PAD.encode(format!("{user}:{TOKEN}!"));
            let text = format!("{{\"auth\":\"{both}\"}}");
            write(&format!("home/{user}.json"), text.as_bytes());
        }
        let found: Vec<String> = search()
            .into_iter()
            .map(|found| {
                assert_eq!(found.name, "the sign-in for github");
                let at = found.at.strip_prefix(disk).unwrap();
                at.display().to_string().replace('\\', "/")
            })
            .collect();
        let expected = [
            "home/.npmrc",
            "home/a.json",
            "home/ab.json",
            "home/abc.json",
            "var/lib/db/1",
        ];
        assert_eq!(found, expected);
    }

    fn found_in(path: &str, contents: &[u8]) -> Vec<Secret> {
        let file = SharedFile {
            contents: contents.to_vec(),
            ..SharedFile::default()
        };
        let value = SharedValue {
            name: format!("file/github.com/acme/shop//{path}"),
            stamp: None,
            value: Some(file.encode_to_vec()),
        };
        let is_absent = |path: &str| path == "in-git.json";
        secrets(&[value], "github.com/acme/shop", is_absent, |value| {
            value == "in-the-example-file"
        })
    }

    /// Ordinary settings are on any disk, and a copy kept only where none of
    /// them is would never be kept.
    #[test]
    fn what_is_secret_in_an_env_file_is_told_from_its_settings() {
        let text = r#"
# STRIPE_OLD=sk_live_000000000000000000000001
NODE_ENV=development
PORT=3000
APP_URL=http://localhost:3000/shop
AWS_REGION=us-east-1
MODEL=claude-sonnet-5-6
PUBLIC_KEY=in-the-example-file
export STRIPE=sk_live_51HabcDEF0123456789 # ours
ADMIN_PASSWORD='correct horse'
DB_PASSWORD="red fox over hill"
GREETING="red fox over there"
DATABASE_URL="postgres://shop:hunter2hunter2@db.example.com/shop?sslmode=require"
SENTRY=https://0123456789abcdef0123456789abcdef@o1.ingest.sentry.io/12
HEROKU=01234567-89ab-cdef-0123-456789abcdef
SIGNING="-----BEGIN KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEF
-----END KEY-----"
"#;
        let found = found_in(".env", text.as_bytes());
        let found: Vec<(String, String)> = found
            .into_iter()
            .map(|secret| (secret.name, String::from_utf8(secret.value).unwrap()))
            .collect();
        let expected = [
            ("STRIPE", "sk_live_51HabcDEF0123456789"),
            ("ADMIN_PASSWORD", "correct horse"),
            ("DB_PASSWORD", "red fox over hill"),
            ("DATABASE_URL", "hunter2hunter2"),
            ("SENTRY", "0123456789abcdef0123456789abcdef"),
            ("HEROKU", "01234567-89ab-cdef-0123-456789abcdef"),
            ("SIGNING", "MIIEvQIBADANBgkqhkiG9w0BAQEF"),
        ]
        .map(|(name, value)| (format!("`{name}` of `.env`"), value.to_owned()));
        assert_eq!(found, expected);
    }

    /// Such a file is looked for whole, and by what in it a machine made. A
    /// line that is on any disk would have every disk refused.
    #[test]
    fn what_is_secret_in_a_file_of_another_form_is_what_a_machine_made() {
        let of = |path: &str, contents: &str| {
            let found = found_in(path, contents.as_bytes()).into_iter();
            found
                .map(|secret| {
                    let value = String::from_utf8(secret.value).unwrap();
                    (secret.name, value)
                })
                .collect::<Vec<_>>()
        };
        let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());

        let key = "0123456789abcdef0123456789abcdef";
        let of_key = [pair("`config/master.key`", key)];
        assert_eq!(of("config/master.key", &format!("{key}\n")), of_key);
        // In base64 it can look like a setting with nothing in it.
        let padded = "c2VjcmV0MTIzNDU2Nzg5MA==";
        assert_eq!(of("a.key", padded), [pair("`a.key`", padded)]);
        assert_eq!(of("a.key", "in-the-example-file"), []);

        let ordinary = "default:\n  adapter: postgresql\n  encoding: unicode\n  pool: 5";
        assert_eq!(
            of("config/database.yml", &format!("{ordinary}\n")),
            [pair("`config/database.yml`", ordinary)]
        );
        assert_eq!(of("in-git.json", ordinary), []);

        let account = r#"{
  "type": "service_account",
  "id": "0a1b2c3d4e5f60718293",
  "private_key": "-----BEGIN KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEF\n-----END KEY-----\n",
  "db": "postgres://shop:hunter2hunter2@db.example.com/shop"
}"#;
        assert_eq!(
            of("account.json", account),
            [
                pair("part of `account.json`", "0a1b2c3d4e5f60718293"),
                pair("part of `account.json`", "MIIEvQIBADANBgkqhkiG9w0BAQEF"),
                pair("part of `account.json`", "hunter2hunter2"),
                pair("`account.json`", account),
            ]
        );

        // What is a setting is read as one all the same.
        let odd = "DB_PASSWORD=red fox over hill\nsource .env.shared";
        assert_eq!(
            of(".env", odd),
            [
                pair("`DB_PASSWORD` of `.env`", "red fox over hill"),
                pair("`.env`", odd),
            ]
        );

        let bytes = [0xff, 0x00, 0x0a, 0x9c, 0x31, 0x07, 0xd2, 0x55, 0x80, 0x42];
        let found = found_in("shop.p12", &bytes);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].value, bytes);
    }

    #[test]
    fn a_scripts_output_is_told_without_the_secrets_in_it() {
        let said = without(
            &format!("401 for {TOKEN}."),
            &[secret("the sign-in for github", TOKEN)],
        );
        assert_eq!(said, "401 for [the sign-in for github].");
    }
}
