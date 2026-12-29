# Secrets

A person saves the keys their agents need once, and each use of one takes their
yes: a face, a finger or the device's passcode.

A secret is locked to a **vault**, a key pair one of the person's devices made
([`secret-lock`](../crates/secret-lock/src/lib.rs)). The locked secret goes to
all their devices, with the shared list. What opens it, the vault's private
half, is only on the devices that were let in. No daemon ever has it: it is the
apps that open, and that lock.

## What one's own devices trust each other with

There are two levels. A person's own devices trust each other with all they
share, so somebody in one of them has the sign-ins, the provider keys and the
shared files. Saved keys have a lock beyond that: they open only on a device
that was let in, with the person's face, finger or passcode each time.

The first level costs the second something. Which device opens which vault is
in the shared list, and each device is believed. So somebody in one device
could have a key that is typed in later, on a device without a lock, go to a
vault of their own.

## How a device guards its copy

[`app-driver`](../crates/app-driver/src/vaults.rs) keeps the private halves in a
file for each profile, locked by what only this device's own key opens
(`Chip`). They are in the clear while they are used and wiped after. The app
tells its daemon which vaults still open and what the person shows for them, a
finger or only the passcode, as it starts, as the person comes back to it and
each time it uses them, and the daemon writes that in the shared list. One whose key is gone, as on a phone
restored from another's backup, isn't among them, and the person is asked to let
the device in again. What can't be looked at for now, as while a phone is
locked, isn't taken for gone. Nor is a file that can't be read yet taken for
one with no vaults, since it may be the person's only copy: the daemon is told
nothing, nothing is written, and it is read again the next time. One that reads
but holds no vaults is set aside before another is written.

| | The key | Asked |
|---|---|---|
| Mac, iPhone | In the Secure Enclave, used after Face ID, Touch ID or the passcode ([`guard-apple`](../crates/guard-apple/src/lib.rs)) | Once for each thing the person allows |
| Android | In the Android Keystore, made for each thing it locks, and used once for each fingerprint, face or screen lock (`AndroidSecretLock`) | Once for each thing opened, and once to lock one |
| Windows, Linux, the terminal | None. Windows Hello signs, but it unlocks nothing | Can save to a vault another device opens, and can't open any |

A device that guards vaults saves a new key to one it opens as it is saved, and
makes one where it opens none: on an Android phone whose screen lock was taken
off and set again, the vault it had yesterday is gone. A replaced key goes to that vault too, not to the one the old key was in.
The description is outside the lock, so every device can change it. The name and
the websites are inside it, since they say where the key may go: only a device
that opens the secret can change those and go on with the key there is. The rest save to the vault
most of the person's devices open.

On a Mac and an iPhone the key is in the keychain, in the group that is the
app's alone, so another program can't use it even if the person says yes to a
prompt it raised. A Mac's app is in such a group only when it is signed with a
provisioning profile. Without one, as in a development build, the key's bytes
lie beside what it locked, and any program of the person's could have them
asked. The two keep different folders, as neither opens what the other locked.

## When an agent asks

An agent's request waits on its row, so every device that follows the list has
it. Agents see the list of secrets: the name of each, its description and its
websites. For each secret a request takes, the agent says whether it is a saved
one, by its name in whatever capitals, or a new one
([`asked`](../crates/app-core/src/approvals/asked.rs)).

- A saved one is chosen on the card, and the person may choose another. Of two
  with one name they say which. One that is deleted while the card waits is
  asked for as a new one, with what the agent's host wrote down of it as it was
  asked for.
- A new one is pasted, with the agent's name and description filled in for the
  person to correct, and they may turn to the saved ones instead.

amux never picks one by a name that is only like the one asked for, or by the
site. "Stripe webhook secret" would find a live API key for the same site, and
one press would send it.

What waits for one site, by host and port, with the same secrets is one card.
The card is named by the requests on it, so another one that arrives makes it
another card: a press meant for the old one answers nothing. What was typed
stays.

The core says which saved secret each request may use, and
[`carry`](../crates/app-driver/src/carry.rs) opens them, all with one prompt. The
key goes into the answer there and to the agent's device, and the core never has
it. A pasted key is in the core only as the words of its field. With **Save in
Secrets** it is saved first, and answered with only once that worked: the other
way round, a key could be used and then lost. Where what is pasted isn't saved,
the card says so, and the answer does (`GivenSecret.unsaved`): the agent is told
to ask for that key as a new one the next time.

An answer names each request it is to. One that another device answered
meanwhile, or that the allowing of an earlier one did too, is no longer there,
and is counted as answered.

A site's name is shown as the request has it, with its port where that isn't
443, and the link to where a key is made as its bare host, since the agent chose
both.

## When a command asks

`amux secret run` asks by the names it was given, and nothing where it runs
checks them. The computer may be one nobody said is the person's, or a sandbox,
and neither has the list. The device that allows it finds the secret, whatever
its capitals, or takes a key that is pasted. In the terminal it says which
devices can allow it where the list is there to tell.

The Mac and Windows apps follow the devices of every profile, not only of the
one in front, and tell of such a command by a notification where its card isn't
on screen (`crates/app-desk/src/notices.rs`). The daemon doesn't open an app
that was quit for one, as it does for a device asking to pair. The Mac app asks
to be let notify once a secret is saved: nobody else has a command that waits.

## Letting another device in

A device that opens a vault offers to let in those that could guard one and
don't. The person says yes on the first. It seals each vault it opens to a key
the second made for this once, and both daemons carry that without being able to
read it. The second guards it and says so, and only then does the first say it
is let in. Where the first turns out to open none any more, both hear that, and
the list stops saying that it does.

## What is checked by hand

Nothing that runs by itself may ask a person, so no test opens a real lock.
[`Kept`'s own](../crates/app-driver/src/vaults.rs) run on a pretend one. What is
left takes a person: the prompt on each device, saying no to it, and a second
yes for a second use.
