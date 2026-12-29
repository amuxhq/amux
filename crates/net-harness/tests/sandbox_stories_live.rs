//! The sandbox stories to run on a real provider's machines, one at a time
//! (docs/SANDBOXES.md): those `integration` tells on the pretend one, and with
//! the `live` feature those that only a real one can tell.

mod support;

mod spec_agents_sandboxes;
mod spec_key_requests;
mod spec_own_computer;
#[cfg(feature = "live")]
mod spec_real_agents;
mod spec_sandbox_messages;
mod spec_sandboxes;
mod spec_secrets;
mod spec_secrets_sandboxes;
mod spec_set_up;
mod spec_shared;
mod spec_ten_steps;
#[cfg(feature = "live")]
mod spec_this_computer;
