//! Tries the service on a real server: `docs/SANDBOX_SERVERS.md` says how.
//! It is amux as far as the service's unit knows, so the service can be
//! tried without building all of amux.

fn main() -> anyhow::Result<()> {
    #[cfg(unix)]
    return proof::main();
    #[cfg(not(unix))]
    Ok(())
}

#[cfg(unix)]
#[path = "proof/mod.rs"]
mod proof;
