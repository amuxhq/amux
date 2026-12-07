// Included by the token verifier's tests and by amux's relay test, which
// stands in for the cloud: one key signs every test connection token.

/// The seed of the ML-DSA-65 key that test connection tokens are signed with.
const CLOUD_SIGNING_SEED: [u8; 32] = *b"a key for tests and nowhere else";
