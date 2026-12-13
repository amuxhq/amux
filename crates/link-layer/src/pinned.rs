//! Strings builds of different versions must agree on and no protobuf schema
//! holds, so `just proto-compat` cannot see them. Changing one breaks every
//! released build that reads it: an old peer stops pairing or stops being
//! found. A clean-up of these is the next protocol, `amux/2`, served beside
//! this one, as `docs/WIRE.md` says. `wire` holds its own the same way
//! (`crates/wire/src/pinned.rs`).

#[test]
fn the_strings_outside_protobuf_have_not_changed() {
    assert_eq!(crate::identity::QUIC_ALPN, b"amux/1");
    assert_eq!(
        crate::dispatcher::ASKS_NOT_TAKEN_HERE,
        b"this host takes no asks to pair from this address"
    );
    assert_eq!(crate::discovery::SERVICE_TYPE, "_amux._udp.local.");
}
