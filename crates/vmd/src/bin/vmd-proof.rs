//! Tries the service on a real computer: `docs/SANDBOX_COMPUTERS.md` says how.
//! It is amux as far as the service's unit knows, so the service can be
//! tried without building all of amux.

fn main() -> anyhow::Result<()> {
    #[cfg(unix)] // out of scope on Windows: holding sandboxes
    return proof::main();
    #[allow(unreachable_code)]
    Ok(())
}

#[cfg(unix)] // out of scope on Windows: holding sandboxes
#[path = "proof/mod.rs"]
mod proof;
