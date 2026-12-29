//! Every integration suite of the `testnet` crate, one module each, in one
//! test binary: one link per crate instead of one per suite.

mod support;

mod harness;
mod spec_acp;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
mod spec_agents_sandboxes;
mod spec_analytics;
mod spec_carried;
mod spec_edge;
mod spec_families;
mod spec_inventory;
mod spec_key_cards;
mod spec_key_requests;
mod spec_links;
mod spec_network;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
mod spec_own_computer;
mod spec_pairing;
mod spec_replication;
mod spec_reports;
mod spec_reviews;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
mod spec_sandbox_messages;
mod spec_sandbox_tokens;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
mod spec_sandboxes;
mod spec_secrets;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
mod spec_secrets_sandboxes;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
mod spec_set_up;
mod spec_shared;
mod spec_sign_in_offers;
mod spec_subagents;
mod spec_suspension;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
mod spec_ten_steps;
mod spec_tunnels;
mod spec_workspaces;
