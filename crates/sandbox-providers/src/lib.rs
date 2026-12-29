//! The accounts and computers sandboxes run on, each behind one trait.

#![forbid(unsafe_code)]

mod base;
mod boat;
mod device;
mod e2b;
mod http;
mod sprites;

use std::time::Duration;

use async_trait::async_trait;
pub use boat::Boat;
pub use device::Device;
pub use e2b::E2b;
use sandbox_core::provider::{
    Account, CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef,
    ProviderError, RunOutput, SavedCopy, Since, Size, Usage,
};
pub use sprites::Sprites;

/// One connected account or computer. Each call is one plain request: nothing
/// here retries, waits for a state or remembers, because what decides does.
#[async_trait]
pub trait SandboxProvider: Send + Sync {
    fn facts(&self) -> Facts;

    /// Whether the key is good, and whose it is.
    async fn check(&self) -> Result<Account, ProviderError>;

    /// The sizes the account's plan has, smallest first.
    async fn sizes(&self) -> Result<Vec<Size>, ProviderError> {
        Ok(self.facts().sizes)
    }

    /// What was charged for amux's machines since each of those times, and what
    /// is left. Whatever goes wrong here says nothing of the machines.
    async fn usage(&self, _since: Since) -> Result<Usage, ProviderError> {
        Ok(Usage::default())
    }

    /// Where the provider shows the bills of the account it calls `label`.
    fn billing_page(&self, _label: &str) -> Option<String> {
        None
    }

    /// Every machine and copy whose name starts `amux-`, however many
    /// pages the provider answers in.
    async fn list(&self) -> Result<Listing, ProviderError>;

    /// Asks for a machine called `name`. Asked again with everything the
    /// same, it answers the machine that is there, and never makes a second.
    /// `repository` is noted there for whoever finds the machine and knows
    /// nothing else of it.
    async fn create(
        &self,
        name: &MachineName,
        from: &From,
        size: Size,
        repository: &str,
    ) -> Result<Machine, ProviderError>;

    /// Starts a sleeping machine, at `size` where one can change. Answers
    /// once the start is under way; one already running is left as it is.
    async fn start(&self, id: &MachineRef, size: Size) -> Result<(), ProviderError>;

    /// Puts a machine to sleep with everything written to its disk whole.
    /// Answers once that is under way.
    async fn stop(&self, id: &MachineRef) -> Result<(), ProviderError>;

    /// Says that somebody looks at the machine, for as long as it is polled.
    /// Only a computer that machines share the memory of makes anything of
    /// that.
    async fn watch(&self, _: &MachineName) {
        std::future::pending().await
    }

    /// Deletes a machine, in whatever state. One already gone is success, and
    /// so is one that has become a copy ([`Self::save_copy`]), which is left.
    async fn delete(&self, id: &MachineRef) -> Result<(), ProviderError>;

    /// Moves the time the provider stops the machine at to `from_now`.
    async fn set_deadline(&self, id: &MachineRef, from_now: Duration) -> Result<(), ProviderError>;

    /// Runs `script` as root with `input` on its standard input, and waits
    /// for it. `input` holds secrets, so it never appears in a command line,
    /// a log or a file others can read. A script that fails is an answer,
    /// not an error.
    async fn run(
        &self,
        id: &MachineRef,
        script: &str,
        input: &[u8],
    ) -> Result<RunOutput, ProviderError>;

    /// Saves the machine's disk as `name`. The machine may be stopped by it,
    /// and may be what the copy is kept in: it is not used again. Where
    /// disks left alone are cleared ([`Facts::touch_every`]) it always is, and
    /// the copy's id is a machine's, which starts and stops as others do.
    async fn save_copy(&self, id: &MachineRef, name: &CopyName)
    -> Result<SavedCopy, ProviderError>;

    /// Deletes a copy. One already gone is success. A provider that keeps one
    /// for as long as machines made from it are there is busy until then.
    async fn delete_copy(&self, copy: &CopyRef) -> Result<(), ProviderError>;
}
