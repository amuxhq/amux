# secret-lock

The lock on the keys and passwords a person saves for their agents to use. It
knows no files, no links and no platform. How a device guards what it has, and
how two of them talk, is theirs.

- A `Vault` is an X25519 key pair. Its public half locks, and is also its name,
  `VaultName`. Its private half opens.
- `VaultName::lock` locks a `Key` in a record, and `Vault::open` opens it. A
  device that can't open secrets can still save one.
- `Vault::hand_over` seals the private half for one other device, which made an
  `Opener` for it, and `Opener::open` takes it there and checks that it is the
  vault it was said to be.

A `Vault`, an `Opener` and a `Key` wipe themselves when they are let go of.
They can't be cloned, and print only what kind of thing they are.

## The two seals

HPKE (RFC 9180) in base mode, with DHKEM(X25519, HKDF-SHA256), HKDF-SHA256 and
ChaCha20-Poly1305: the 32 bytes of the encapsulated key, then the ciphertext
with its tag.

| | `info` | Associated data |
| --- | --- | --- |
| A secret | `amux secret 1` | The record's id (16 bytes), the vault's name (32), and the exact bytes of what the record says about it |
| A hand-over | `amux vault 1` | The vault's name (32), the id of the device it is from (16) and of the one it is for (16) |

Both stay as they are: saved secrets are kept for years. The tests open one of
each, sealed by another implementation.

Base mode proves nothing about who sealed something. Anybody who knows a
vault's name can lock a secret to it. A device therefore takes a hand-over,
and the name of a vault to save to, only from one of its person's own devices
over a link that proves it is that device.
