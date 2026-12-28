//! Strings builds of different versions must agree on and no protobuf schema
//! holds, so `just proto-compat` cannot see them. Changing one breaks every
//! released build that reads it: an old peer stops pairing, or an old phone
//! stops opening its notifications. A clean-up of these is the next
//! protocol, `amux/2`, served beside this one, as `docs/WIRE.md` says.
//!
//! This holds the ones this crate defines. The others are held the same
//! way beside their definitions: the ALPN, the pairing refusal and the
//! discovery service type in `link-layer`, the pairing labels in
//! `daemon-core`, and the label a push is sealed under in `node`.

#[test]
fn the_strings_outside_protobuf_have_not_changed() {
    assert_eq!(crate::error::DOMAIN, "amux.sh");
    assert_eq!(crate::error::REASON_PREFIX, "ERROR_REASON_");
    assert_eq!(crate::SURFACE_HEADER, "amux-surface");
    assert_eq!(crate::CALLER_HEADER, "amux-caller-bin");
    assert_eq!(crate::REPEATABLE_HEADER, "amux-repeatable");
    assert_eq!(crate::WORKING_ON_TOOL, "set_working_on");
    assert_eq!(crate::MESSAGE_TOOL, "message_agent");
    assert_eq!(crate::PROPOSE_SETUP_TOOL, "propose_setup");
    assert_eq!(crate::LIST_SECRETS_TOOL, "list_secrets");
    assert_eq!(crate::REQUEST_WITH_SECRET_TOOL, "request_with_secret");
    assert_eq!(crate::RUN_WITH_SECRET_TOOL, "run_with_secret");
    assert_eq!(crate::ATTACH_TOOL, "attach_file");
    assert_eq!(crate::START_TOOL, "start_subagent");
    assert_eq!(crate::START_TOP_LEVEL_TOOL, "start_agent");
    assert_eq!(crate::STOP_TOOL, "stop_subagent");
    assert_eq!(crate::AGENTS_TOOL, "list_agents");
    assert_eq!(crate::HOSTS_TOOL, "list_hosts");
}
