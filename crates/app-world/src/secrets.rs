//! A daemon's secrets as a test scripts them: what it says of them is what the
//! test makes it say, and what is saved or deleted changes that, as a real
//! one's would.

use std::task::Poll;

use app_core::kit::{Request, Response};
use futures_util::stream::poll_fn;
use prost::Message as _;
use wire::shared_secret::About;
use wire::{LostSecrets, SavedSecret, SecretDevice, SharedSecret, SubscribeSecretsResponse};

use crate::answer::one;
use crate::carry::Answering;
use crate::here::Here;
use crate::sandboxes::{no_such_service, refused};

/// The vault of the pretend devices that share one.
pub const VAULT: &[u8] = &[7; 32];

/// What a test makes of one device's secrets.
#[derive(Default)]
pub struct Secrets {
    /// Whether the daemon keeps any at all.
    pub on: bool,
    pub said: SubscribeSecretsResponse,
    /// Why the next change is not made, once.
    pub refuses: Option<String>,
    /// Every key saved, which the real one never has.
    pub keys: Vec<String>,
    pub(crate) version: u64,
}

impl Secrets {
    /// These secrets, which each of these devices can open.
    pub fn of(&mut self, secrets: Vec<SavedSecret>, opens: &[SecretDevice]) {
        self.on = true;
        self.said.secrets = secrets;
        self.saves_to(VAULT, opens);
    }

    /// Each of these devices can open `vault` and no other, and it is what
    /// secrets are saved to from now on; none are where no device can.
    pub fn saves_to(&mut self, vault: &[u8], opens: &[SecretDevice]) {
        let opens = opens.iter().map(|device| SecretDevice {
            opens_vaults: vec![vault.to_vec()],
            ..device.clone()
        });
        self.said.devices = opens.collect();
        self.said.save_to = (!self.said.devices.is_empty()).then(|| vault.to_vec());
    }

    /// What there is in [`Secrets::in_use`], which the first of these devices
    /// opens. amux is open on the others, which open none.
    pub fn one_opens(&mut self, devices: &[SecretDevice]) {
        let (first, others) = devices.split_at(1);
        self.in_use(first);
        self.said
            .devices
            .extend(others.iter().map(|it| SecretDevice {
                can_be_let_in: true,
                ..it.clone()
            }));
    }

    /// Nothing is saved, and nothing opens any: amux is open on all of these.
    pub fn none_opens(&mut self, devices: &[SecretDevice]) {
        self.of(Vec::new(), &[]);
        self.said.devices = devices.to_vec();
        for device in &mut self.said.devices {
            device.can_be_let_in = true;
        }
    }

    /// One that was locked to a vault nothing opens any more, by devices that
    /// have another now.
    pub fn stranded(&mut self, opens: &[SecretDevice]) {
        let old = secret("Hetzner", "Read-only", &["api.hetzner.cloud"], &[8; 32]);
        self.of(vec![old], opens);
    }

    /// The person removed two devices, one of which could open all there was.
    pub fn after_removing(&mut self, opens: &[SecretDevice]) {
        self.in_use(opens);
        self.said.lost = [
            ("Old iPhone", &["Hetzner", "Release key", "Sentry"][..]),
            ("laptop", &["Sentry"]),
        ]
        .map(|(name, had)| LostSecrets {
            host_id: id_of(name),
            name: name.to_owned(),
            secret_ids: had.iter().map(|&name| id_of(name)).collect(),
        })
        .into();
    }

    /// Those in [`Secrets::in_use`], and another that is called as one of them.
    pub fn two_of_one_name(&mut self, opens: &[SecretDevice]) {
        self.in_use(opens);
        let site = "api.hetzner.cloud";
        let mut other = secret("Hetzner", "Can change things", &[site], VAULT);
        other.id = id_of("Hetzner, another");
        self.said.secrets.push(other);
    }

    /// Those in [`Secrets::in_use`], the first of which can do more than read.
    pub fn can_change(&mut self, opens: &[SecretDevice]) {
        self.in_use(opens);
        let site = "api.hetzner.cloud";
        self.said.secrets[0] = secret("Hetzner", "Can change servers", &[site], VAULT);
    }

    /// Two that go to a website and one that only commands use.
    pub fn in_use(&mut self, opens: &[SecretDevice]) {
        let secrets = [
            ("Hetzner", "Read-only", &["api.hetzner.cloud"][..]),
            ("Sentry", "The shop’s errors", &["sentry.io"]),
            ("Release key", "Signs the Android app", &[]),
        ];
        let secrets =
            secrets.map(|(name, description, websites)| secret(name, description, websites, VAULT));
        self.of(secrets.into(), opens);
    }
}

/// A secret of the made-up kind, locked to `vault`.
pub fn secret(name: &str, description: &str, websites: &[&str], vault: &[u8]) -> SavedSecret {
    let about = About {
        name: name.to_owned(),
        websites: websites.iter().map(|&at| at.to_owned()).collect(),
        key_saved_at_ms: 1,
    };
    SavedSecret {
        id: id_of(name),
        secret: Some(SharedSecret {
            vault: vault.to_vec(),
            about: about.encode_to_vec(),
            locked: b"locked".to_vec(),
            description: description.to_owned(),
        }),
    }
}

/// What the devices' shared list calls this one.
pub fn in_the_list(held: &SavedSecret) -> String {
    let id = held.id.iter().map(|byte| format!("{byte:02x}"));
    format!("secret/{}", id.collect::<String>())
}

fn id_of(name: &str) -> Vec<u8> {
    let mut id = name.as_bytes().to_vec();
    id.resize(16, 0);
    id
}

/// Answers a call about secrets; None for any other.
pub(crate) fn answer(here: &Here, request: Request) -> Result<Answering, Request> {
    if !matches!(
        request,
        Request::Secrets(_)
            | Request::SaveSecret(_)
            | Request::DescribeSecret(_)
            | Request::DeleteSecret(_)
    ) {
        return Err(request);
    }
    let kept = here.shell.secrets.clone();
    if !kept.borrow().on {
        return Ok(one(async { Err(no_such_service()) }));
    }
    let refuses = match request {
        Request::Secrets(_) => None,
        _ => kept.borrow_mut().refuses.take(),
    };
    if let Some(words) = refuses {
        return Ok(one(async move { Err(refused(words)) }));
    }
    Ok(match request {
        Request::Secrets(_) => {
            let mut told = None;
            Box::pin(poll_fn(move |_| {
                let kept = kept.borrow();
                if told == Some(kept.version) {
                    return Poll::Pending;
                }
                told = Some(kept.version);
                let said = Response::Secrets(Box::new(kept.said.clone()));
                Poll::Ready(Some(Ok(said)))
            }))
        }
        Request::SaveSecret(save) => {
            let websites: Vec<_> = save.websites.iter().map(String::as_str).collect();
            let mut kept = kept.borrow_mut();
            kept.version += 1;
            // The app made one, and guards it.
            let vault = save.vault.unwrap_or_else(|| {
                kept.said.save_to = Some(VAULT.to_vec());
                let own = here.shell.id.0.to_vec();
                let mut devices = kept.said.devices.iter_mut();
                if let Some(own) = devices.find(|it| it.host_id == own) {
                    own.opens_vaults.push(VAULT.to_vec());
                }
                VAULT.to_vec()
            });
            let mut held = secret(&save.name, &save.description, &websites, &vault);
            // Another one, even where it has the name of the one it replaces.
            held.id[15] = kept.version as u8;
            let replaced = save.replaces.clone();
            let secrets = &mut kept.said.secrets;
            secrets.retain(|one| Some(&one.id) != replaced.as_ref());
            let secret_id = held.id.clone();
            secrets.push(held);
            kept.keys.extend(save.key);
            let saved = wire::SaveSecretResponse { secret_id };
            one(async move { Ok(Response::SaveSecret(Box::new(saved))) })
        }
        Request::DescribeSecret(describe) => {
            let mut kept = kept.borrow_mut();
            kept.version += 1;
            let mut secrets = kept.said.secrets.iter_mut();
            if let Some(one) = secrets.find(|one| one.id == describe.secret_id) {
                one.secret = describe.secret;
            }
            one(async move { Ok(Response::DescribeSecret(Box::default())) })
        }
        Request::DeleteSecret(delete) => {
            let mut kept = kept.borrow_mut();
            kept.version += 1;
            let secrets = &mut kept.said.secrets;
            secrets.retain(|one| one.id != delete.secret_id);
            one(async move { Ok(Response::DeleteSecret(Box::default())) })
        }
        other => unreachable!("{:?} is not about secrets", other.kind()),
    })
}
