//! Every integration suite of the `node` crate, one module each, in one
//! test binary: one link per crate instead of one per suite.

mod support;

mod addresses;
mod agent_names;
mod analytics;
mod approvals;
mod blobs;
mod carried;
mod catalogue;
mod changes;
mod dump;
mod files;
mod front_door;
mod host_acts;
mod host_acts_link;
mod host_acts_messages;
mod host_acts_usage;
mod host_acts_workspaces;
mod host_service;
mod hosts;
mod key_requests;
mod local_services;
mod messaging;
mod onboarding;
mod outside_chats;
mod peer_server;
mod push;
mod registry;
mod replication_calls;
mod resumption;
mod review_files;
mod reviews;
mod sandbox_accounts;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
mod sandbox_computers;
mod sandboxed;
mod secrets;
mod settings;
mod shared;
mod sign_ins;
mod signing_in;
mod single_daemon;
mod start_points;
mod subagents;
mod supervisor;
mod suspension;
mod terminals;
mod upgrade;
mod usage;
mod without_a_runtime;
mod workspaces;
mod worktree;
