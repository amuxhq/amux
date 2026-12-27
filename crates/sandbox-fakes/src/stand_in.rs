//! What the stand-ins for providers' HTTP APIs have in common: each is the
//! pretend provider's machines, asked for and spoken of in the provider's
//! own words. What one says is what the real one was seen or is documented
//! to say, and it stops the test where the real one would do harm.

use std::path::Path;
use std::time::Duration;

use sandbox_core::provider::{Machine, MachineRef, Power, ProviderError, RunOutput};
use sandbox_providers::SandboxProvider;

use crate::checks::{Bench, check, check_refused};
use crate::folders::{Folders, Inside};
use crate::rules::Traits;

/// The machines a stand-in has, as quick as a test wants them.
pub fn machines(dir: &Path, traits: Traits) -> Folders {
    let inside = Inside {
        amux: "/nowhere/amux".into(),
        programs: dir.join("bin"),
        environment: Vec::new(),
    };
    let traits = Traits {
        stopping: Duration::from_millis(300),
        ..traits
    };
    Folders::new(dir.join("p"), traits, inside).unwrap()
}

/// The machine `id`, once it is no longer on its way to sleep.
pub async fn settled(machines: &Folders, id: &str) -> Option<Machine> {
    for _ in 0..500 {
        let listed = machines.list().await.unwrap().machines;
        let found = listed.into_iter().find(|machine| machine.id.0 == id)?;
        if found.power != Power::Stopping {
            return Some(found);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{id} never came to sleep");
}

pub async fn stopped(machines: &Folders, id: &str) {
    machines.stop(&MachineRef(id.into())).await.unwrap();
    settled(machines, id).await;
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Runs what an adapter wraps scripts in, with `script` and a file that holds
/// `input` for its two arguments.
pub async fn with_input(
    machines: &Folders,
    id: &MachineRef,
    wrapper: &str,
    script: &str,
    input: &[u8],
) -> RunOutput {
    let file = machines.folder(id).join("input");
    std::fs::write(&file, input).unwrap();
    let args = [script, file.to_str().unwrap()].map(quoted).join(" ");
    let ran = machines
        .run(id, &format!("set -- {args}\n{wrapper}"), b"")
        .await;
    assert!(!file.exists(), "the script's input outlived its start");
    ran.unwrap()
}

/// What `provider` makes of a key that has ended, whichever call it is told
/// that at: the person connects it again, and pays nothing.
pub async fn takes_an_ended_key_for_one(provider: &dyn SandboxProvider) {
    let checked = provider.check().await.map(drop);
    let listed = provider.list().await.map(drop);
    for refused in [checked, listed] {
        let is_the_key =
            matches!(&refused, Err(ProviderError::SignIn { said }) if !said.is_empty());
        assert!(is_the_key, "{refused:?}");
    }
}

/// Every check there is on an adapter that asks a stand-in: with a key it
/// knows, and one it does not.
pub async fn holds(good: &dyn SandboxProvider, other: &dyn SandboxProvider) {
    let refused = check_refused(other).await;
    assert_eq!(refused.wrong(), 0, "{refused}");
    let bench = Bench {
        mark: "test-0".into(),
        patience: Duration::from_secs(10),
        look: Duration::from_millis(50),
        real: false,
    };
    let found = check(good, &bench).await;
    assert_eq!(found.wrong(), 0, "{found}");
}
