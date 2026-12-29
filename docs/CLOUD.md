# The phone and amux.sh

*For developers changing how the phone apps or a daemon talk to the account service.*

amux.sh is the account service: sign-in, what an account is entitled to,
relay credentials, purchases, account deletion and report uploads. It is a
separate service with its own repository; nothing in this repository runs it.
This page is the contract as the code here calls it. It is not a general
description of the API.

Two things in this repository call amux.sh:

- **The phone apps**, the iPhone's and Android's, through one client in
  Rust: [`app-bridge`'s `account` module](../crates/app-bridge/src/account.rs),
  which each app reaches as `StatelessRequest::Account` over the bridge. It
  makes the browser sign-in's page and exchanges its code for a session,
  reads the entitlement, hands over purchases, registers devices for notifications and
  deletes accounts. Its requests and answers are typed values (`AccountRequest`,
  `AccountReply`) generated into Swift and Kotlin like every other bridge value,
  and a failure is an `AccountFailure` each app words. One client means the
  two apps cannot ask or decide differently. It lives in the bridge rather than beside the daemon's own calls in
  `link-layer` because only the apps make these calls, and the bridge already
  links the HTTP and TLS stack the profile runtime uses. What stays in each app
  is what only the platform can do: the system's web sign-in sheet, the
  store's purchase flow, opening a page, and holding a sign-in's session token
  until the runtime keeps it, which every call takes as an argument.
- **A profile's runtime** keeps the account's session token and makes every
  call that speaks for the profile: the device sign-in, sign-in tickets and
  sign-out (`link_layer::auth::session`), relay credentials
  (`link_layer::auth::cloud`), and reports, notifications and usage events. On
  a desktop that runtime is the daemon; on the phone it is the same code
  running in the app's process (see [the embedded runtime](EMBEDDED.md)).

Two rules run through all of it:

- **The phone holds no secret.** There is no client secret, no App Store
  shared secret and no payment-provider key in this repository or in the
  shipped binary. The phone's sign-in is an authorization code with PKCE, and
  the only thing the app ever holds is the session token issued to it.
- **amux.sh decides what an account may do.** The App Store can say an Apple
  Account paid; only amux.sh can say an amux account is entitled. Every
  screen reads the entitlement back from amux.sh rather than inferring it
  from a purchase.

## Endpoints

The base is `https://amux.sh`. A client says what kind it is and the service
derives the rest from that, its redirect included: the phone is `mobile` and
comes back on `amux://callback`, and a computer's daemon is `cli`. Nothing
sends a client secret or asks for scopes.

| Path | Method | Called by | For |
| --- | --- | --- | --- |
| `/sign-in/app` | browser | app | The phone's sign-in in the system browser: `client=mobile`, `challenge` (the PKCE challenge, the verifier's SHA-256 in base64url), `state` and `prompt=select_account`, plus `login_hint=<its address>` when signing back into a listed account. It comes back to `amux://callback` with `code` and `state`, or with `error` and `error_description`. |
| `/api/auth/exchange` | POST | app | `{"code", "code_verifier"}` for a session: `token`, `expires_at`, `session_id` and `user` (`id`, `email`, `name`, `picture`). `user.id` is the account's subject. |
| `/api/auth/device` | POST | daemon | Starts the device sign-in a client asks the daemon for (`SignIn`; `amux login` is one such client). Sends `device_name`, the machine's host name, which the approval page shows, and `host_id`, the profile's id, when the sign-in names a profile. Answers `device_code`, `user_code`, `verification_uri`, `verification_uri_complete`, `expires_in` and `interval`, in RFC 8628's shape. |
| `/api/auth/device/poll` | POST | daemon | `{"device_code"}`, every `interval` seconds (five when none is named) until the code expires. `authorization_pending` waits, `slow_down` waits five seconds longer each time, and any other error ends the sign-in. Approval answers the same session as `/api/auth/exchange`. |
| `/api/auth/tickets` | POST | profile runtime | A one-time sign-in ticket for a paired device whose person accepted this profile's offer of its account: `{"host_id": "<that device's host id, lowercase hex>"}` answers `{"ticket": "..."}`, bound to the account and that host id, good once. The ticket goes to the device over the paired link and nowhere else ([signing in a paired device](guide/understand/security-and-privacy.md#signing-in-a-paired-device)). |
| `/api/auth/tickets/redeem` | POST | profile runtime | The device the ticket was minted for redeems it: `ticket`, `host_id`, `client` (`cli` on a computer, `mobile` on the phone) and `device_name`, for a session of its own. A used, expired or other host's ticket is `invalid_grant`. |
| `/api/auth/web-links` | POST | profile runtime | A one-time link that signs a browser in to the account and opens one of amux.sh's own pages: `{"path": "/offer"}` (relative, same site) answers `{"url": "https://amux.sh/..."}`, good once for five minutes. A computer signed in from its phone opens the after-sign-in offer page through it (`InstallationService.WebSignInLink`), so the browser needs no sign-in of its own. |
| `/api/auth/logout` | POST | app, profile runtime | Revokes the session the bearer names, at once and for every endpoint. A profile's sign-out calls it first, waiting at most ten seconds; a failure is logged and the sign-out goes ahead. The app calls it for a session no profile kept. |
| `/api/me` | GET | app, profile runtime | Who the session belongs to: `sub`, `email`, `name`, `picture`. `sub` is the account identifier everything else is keyed by. The runtime reads it when a profile is bound, where a `401` refuses the sign-in, and again after every relay credential it fetches, so a renamed account or a new picture reaches clients within the hour. The app reads it before deleting an account. |
| `/api/graphql` | POST | app | The access read, below: what the account has bought, for the screens that show it. A daemon does not make it. |
| `/api/connect` | GET, POST | profile runtime | A relay credential, below. A sandbox's own token is taken by the GET too. The POST settles which relay the account's devices meet at. |
| `/api/sandboxes` | POST | profile runtime | A token for one sandbox: `{"host_id": "<uuid>"}` answers `{"token": "amuxsbx_..."}`. `403` without Pro. Asking again gives another, and the earlier ones stay good. See [A sandbox's token](#a-sandboxs-token). |
| `/api/sandboxes/{host_id}` | DELETE | profile runtime | Ends every token that sandbox has. `204`, with or without Pro, and when it had none. |
| `/api/purchases` | POST | app | A purchase the App Store signed, below. |
| `/api/account` | DELETE | app | Deletes the account. `409` while a subscription is still set to renew. |
| `/api/billing/stripe/portal` | POST | app | A one-time link to stop a web subscription, asked for only when a deletion is blocked, because the link expires. |
| `/api/reports` | POST | profile runtime | A report bundle, below. |
| `/api/push` | POST | profile runtime | A push to the account's phones, below. A sandbox's own token is taken here too. |
| `/api/events` | POST | profile runtime | Usage events, batched per host, with the account's bearer when the profile is signed in to this service and none otherwise. `202` on success; the runtime retries `408`, `429` and `5xx` twice and drops anything else. The body and every event are in [what amux sends](guide/understand/what-amux-sends.md); the events are the `Event` type in [`crates/analytics`](../crates/analytics/src/lib.rs), whose test fails when that page misses one. A development build sends nowhere unless `AMUX_ANALYTICS_URL` names a base URL, for trying the uploader against a server of your own; `DO_NOT_TRACK` and the setting still turn it off. |
| `/.well-known/openid-configuration/jwks` | GET | relay | The keys relay credentials are signed with. |

A session token is opaque (`amux_...`), and every call after sign-in carries
it as `Authorization: Bearer <token>`. That token is the whole credential: the
app has no browser session with amux.sh and sends no cookie, and
`/api/graphql` and `/api/connect` accept the same token, so the read and the
relay gate answer for the same principal. A session is never refreshed and
nothing here knows when it ends: a `401` is the service saying it has, and
only signing in again mends it (a profile's relay link reports
`sign_in_again`).

Every other URL the app offers (support, the account page) is derived from
the same base, so a build pointed at another service cannot offer the
production one's pages.

## Sign-in and who holds the token

The phone runs the browser sign-in itself (`WebSignIn`, a non-ephemeral
`ASWebAuthenticationSession`, or Custom Tabs on Android) and exchanges the
code at `/api/auth/exchange`, whose answer says who signed in. That session
is held in memory only. When the person keeps the account, the app hands the
session token and the base URL to the account's profile (the runtime's `Bind`
act), which reads `/api/me` with it and binds; from then on the profile holds
the token. The app borrows it back as a bearer for its own calls (the
runtime's `AccessToken` act). A session the person turned down is revoked at
`/api/auth/logout` and forgotten.

The Mac app and every other desktop client never hold a token. They ask the
daemon to sign in (`InstallationService.SignIn`), which runs the device
sign-in, streams the code and the page to open, and binds the profile once
the person approves; the Mac app opens that page in the default browser. The
daemon reads who the account is and publishes it on the profile
(`Profile.account_name`, `email` and `picture_url`), which
`InstallationService.SubscribeProfiles` streams to every client as it
changes.

A profile keeps its session in its `account` file. A file written before
sessions, holding a `refresh_token` and `client_id` instead, opens as signed
out of its account, and signing in again replaces it.

The daemon says one thing about the plan: the `tier` of its relay credential,
published as the relay link's `RelayConnected.tier` while the link is up. That
is what the relay enforces, so it is what a client reads to say whether the
relay carries this machine's connections. The daemon does not read what the
account bought, where, or when it renews: that is the access read, which the
client that shows a subscription makes itself.

## A sandbox's token

A sandbox runs agents with nobody watching, and an agent there can read
whatever its daemon holds. So a sandbox is never signed in: a session token in
it would let an agent act as the person, up to deleting the account. A
signed-in device asks amux.sh for a token of the sandbox's own
(`Edge::new_sandbox_token`) and hands it over as a `CloudToken`, which also
names the service it is for.

`/api/connect` and `/api/push` take that token, and nothing else does: a new
endpoint refuses it unless it says otherwise. The sandbox's daemon uses it for
those two (`Edge::use_cloud_token`) wherever a computer uses its session.
What else wants a session, such as reports, usage events and tickets for other
devices, finds none.

The daemon holds the token in memory, and whoever starts it hands the token
over each time. The relay credential the token gets is kept in the profile
like any other.

A token does not expire. It ends when a device ends it
(`Edge::end_sandbox_tokens`), when the person changes their password or signs
out everywhere, or with the account. A sandbox whose token ended can't mend
that itself, so a device asks for a new one and hands it over; the running
daemon then links afresh with it. Ending a token does not call back a relay
credential already fetched with it, which is good until it expires, within a
week.

## The access read

One query, against `/api/graphql`:

```graphql
{ me { access {
    pro
    until
    grant {
      __typename
      ... on Purchased { provider willRenew entitledUntil }
    }
} } }
```

`pro` is the only thing anything gates on, and it is never null. `until` is
when access runs out, or ran out for a lapsed subscription, and is absent when
access does not run out. `grant` explains where the access came from. An
account can be entitled without ever buying anything (a gift, a beta, an
employee, a referral, an administrator's grant), so the explanation is a
choice between two shapes rather than a subscription that might be missing.

Only the purchase's own fields are asked for. `provider` is the one thing a
screen shows about the source (`APP_STORE` is the App Store, `GOOGLE_PLAY`
is Google Play, anything else, `STRIPE` among them, is the web),
`entitledUntil` is when the paid period runs out, and
`willRenew` is whether it will be charged again. The one date the app derives
is the renewal date it warns about before deleting an account: a subscription
with `willRenew` false renews on no date, because the person has paid for the
period they are in, and one that does renew does so on `entitledUntil` where
there is one and on `until` otherwise. Somebody both paying and holding an
open-ended grant keeps access after the billing stops, so the two dates answer
two different questions.

`__typename` says which member of the union arrived, so a member the app does
not know, or a grant, whose fields the app asks for none of, reads as a grant
rather than a purchase with everything missing.

A purchase can be accepted before the access behind it is projected. In those
seconds the read still answers `pro: false`. The app knows it has just handed
over a purchase amux.sh accepted, so the paywall says *Your subscription is
still switching on* and offers Retry, which reads again. Nothing is offered
for sale a second time: the read, not the store, turns the screen over.

`pro` and `/api/connect` are answered from the same place in the account
service, so the phone and the relay cannot disagree about one account. How
somebody pays lives inside `grant`, underneath the answer, so nothing gates on
it by mistake. A subscription bought on the web, one bought in the App Store
and access given by hand all arrive through the same `pro`.

## Which read answers which question

*May this account act?* is `pro`, and only `pro`. Not the `tier` in a relay
credential, which is a copy of the same answer that goes stale between
issues; not the presence of a billing record, which many entitled accounts do
not have; and not a date compared with the phone's clock.

*Why does it have access, and where would somebody change it?* is `grant`,
and only `grant`. The paywall and the settings row read it to name the store a
subscription was bought in and offer to manage it. An account whose access was
given is a case those screens handle in words of their own: they name no store
and offer to manage no subscription.

## Relay credentials

A signed-in profile asks `GET /api/connect` for a relay credential. The answer
is `host`, `port`, `token`, `expires_at` and `tier` (`free` or `pro`).

Every device of an account meets at one relay, its home, so that no two relays
ever have to pass traffic between them. The account's first device chooses it.
While an account has no home the answer also carries `relays`, each an `id`,
`host` and `port`, and its credential is for the first of them. The profile
times a TCP connection to each, leaving out any that takes over two seconds,
and sends `POST /api/connect` with `{"relays": [{"id": "...", "ms": 12.5}]}`.
The account service makes the fastest the home, unless another device settled
it first, and answers with a credential for the home and no `relays`. When the
POST fails the profile uses the credential it was first given, and the next
one it fetches tries again.

The profile dials that relay over QUIC, with TLS over TCP started 300 ms later
as the fallback (or TLS alone for an hour after QUIC failed where TCP did
not), and presents the token. A link lost or a dial failed is tried again
after a second doubling to five minutes, jittered.

The token is a JWT the account service signs with ML-DSA-65
(RFC 9964: `alg` `ML-DSA-65`, and `AKP` keys in the key set). The relay accepts
that algorithm only, whatever the token's header names, and validates the
signature against the keys at `/.well-known/openid-configuration/jwks`,
fetched with a ten-second timeout and kept for an hour. It requires the
audience `amux_token`, the account service's URL as the issuer, and an expiry,
and checks that the `host` and `port` claims name the relay it arrived at. Its other claims are `sub` (the account), `client_id`
(the kind of client whose session asked for it) and `tier`.

A credential fetched with a sandbox's token has one more, `host_id`: the relay
refuses it from any other host, when the link opens and at each renewal. It
goes by the id the host says it has and asks for no proof, so this keeps a
sandbox to its own place in the list; what it can reach there is still decided
by the keys its peers pinned. The relay also marks the link's host as a
sandbox to the account's others, whatever the host says of itself, and none
of them offers it for pairing.

The tier decides what the relay carries:

- **Pro.** The relay lists the account's machines and carries streams between
  them.
- **Free.** The relay still lists the account's machines, so a client shows a
  paired one as away and an unpaired one as on the account, with Pro as what
  pairs it, but refuses to carry any stream to or from a free link, pairing's
  included, with
  `payment_required`. A link that renews as free also ends the streams it
  was already carrying, so a lapsed account's calls stop at once rather than
  riding a connection opened while it was Pro. Machines on the same local
  network reach each other directly either way.

Relay credentials last a week. A profile keeps its credential, with the relay
it names, its expiry, its tier and when it was fetched, in
`profiles/<id>/relay-token`, and a launch that finds it more than five minutes
from expiry dials that relay and presents it without asking the account
service first. A credential within five minutes of expiry is never presented;
the launch fetches a fresh one. If the relay refuses a kept credential, the
profile forgets it and fetches a fresh one at once; only a refusal of that
fresh one asks for a sign-in. Signing in or out forgets the kept credential.

A kept credential can name a relay that is gone or that the account has moved
from. After three dials in a row that reach no relay, the profile asks the
account service for a fresh one before the fourth; if that does not answer
either, it dials the kept one again.

The plan a credential carries is only as fresh as its fetch, so a profile
renews it once it is an hour old (at once, after the link comes up, for a kept
one older than that) and hourly while connected, sending each renewal to the
relay as `Reauth`. A lapse therefore reaches the relay within the hour, and so
does a purchase no link has presented yet, on whatever plan. After a purchase
the app does not wait for that: it asks the profile to refresh at once
(the runtime's `RefreshEntitlement` act). Nor do the account's
other machines: when a link presents a paid credential, the relay sends
`RefreshCredential` to each of the account's links still on the free plan,
and those profiles refresh at once, so a purchase made on the phone reaches
the desktops it connects to within a round trip. A free link that connects
beside a paid one on its account is asked the same way, since a credential
kept from an earlier launch can name a plan the account has since left. The
hourly renewal covers a purchase no link has presented yet. Every
renewal is kept for the next launch. One the account service does not answer
leaves the link up on the credential it presented last, and is tried again
five minutes later; the relay ends the link only when that credential expires.
One that names another relay closes the link, and the profile dials the new
relay.

## A purchase reaching amux.sh

`POST /api/purchases`, `application/json`. From the iPhone, one field:

```json
{"signed_transaction": "<the App Store's JWS>"}
```

From Android, Google Play's purchase token and the product it bought:

```json
{"purchase_token": "<Google Play's token>", "product_id": "amux_pro_monthly"}
```

The signed transaction is carried whole and unread. The app does not parse
it, does not trust its contents, and does not know which billing system
reconciles it; that is the account service's business. `200` and `202` both
mean taken (`202`: the service has the transaction and will reconcile it).
Nothing is read back from the answer: what the account may now do is the
access read's answer.

The order is the point of the whole path:

1. The App Store signs a purchase. The transaction is **not** finished.
2. The signed transaction is posted here.
3. Only once amux.sh has taken it is the transaction finished with the App
   Store.
4. The entitlement is read back from `/api/graphql`, and the profile is asked
   to refresh its relay credential.

A transaction finished before step 2 succeeds is one the App Store never
offers this app again, and a subscription somebody paid for would exist
nowhere but on their bank statement. Because the transaction survives, an
unconfirmed purchase is temporary: the paywall offers Retry, and every launch
sends whatever the store is still holding. Purchases approved later (Ask to
Buy, a bank's second factor, a renewal) arrive on StoreKit's updates and take
the same road.

| Answer | What the person sees |
| --- | --- |
| `200`, `202` | The entitlement is read back; the paywall says subscribed. |
| `401` | Not confirmed, and treated as unreachable: the purchase is kept and sent again. |
| `403 payment_required` | Not confirmed and refused, in the words the gate uses. |
| any other refusal (`422`, `502`, ...) | Not confirmed and refused, in the service's own `error_description`. |
| no answer | Not confirmed and unreachable: paid for, kept, and tried again. |

## The `payment_required` rule

`403` with `{"error":"payment_required"}` means the account has nothing
bought. It is not a failure to report: it is the gate the home screen already
draws, so the app says *this account has no subscription* wherever it comes
back. Any other `403` carries the service's own `error_description` and is
shown as it is.

## Deleting an account

The person types the account's address, and the client checks it, ignoring
letter case and the spaces around it, against the `email` that `GET /api/me`
answers before sending `DELETE /api/account`, which is authenticated by the
token alone. Nothing typed is refused before anything is sent, even for an
account the service knows no address for. A `409` means money is still moving
and names the provider billing it, and both apps send the person to where it
was bought, whichever phone they are deleting from: `app_store` to the App
Store's subscriptions page, `google_play` to Google Play's, and anything else,
`stripe` among them, to a one-time link from `/api/billing/stripe/portal`,
falling back to the account page on amux.sh when no link comes back.

## Uploading a report

Reporting is in every build. A profile's runtime (the daemon, or the app's
embedded runtime) uploads every report: a person's from the terminal or the
phone, `amux dump --send`, a check's report when automatic reports are on, and a
crash when they are or when its person says so
(see [sending reports](DEBUGGING.md#sending-reports)). The bearer is optional:
with none the report is filed under nobody, and a bearer that does not
authenticate is `401`, never taken as signed out. An address may send 10 reports
an hour, and the service takes 200 a day from everybody who is signed out; past
either it answers `429`. `POST /api/reports`
takes `multipart/form-data`, one section per file, each section's `name` and
`filename` being the file it carries: `report.json`, the frame (`frame.png`,
or `frame.txt` and `frame.json`), `trace.jsonl`, and `dump.pb.zst`, the
report's bundle of this host's records and our logs, the same whatever
asked for it, packed as one `wire.DumpPart` and compressed with zstd.

`report.json` is required and uses `schema_version: 1`. Its `kind` is
`report` for one a person sent and `automatic` for a check's, which
names the check's id in `check` (two or more dot-separated lowercase words)
and carries no frame. A third kind, `crash`, names the program that stopped the
same way (`mac.crash`, `ios.crash`, `windows.crash`, `amux.crash`) and carries `crash.json` and
nothing else. Its `parts` declares the frame, trace and dump as
present or absent with a reason. Present parts are sent as their sections;
absent ones are left out, with their reasons in `report.json`. The
declaration and the uploaded files must agree, or the service refuses the
bundle. The service keeps each report's kind, check and build beside it, so
reports group by check and build.

A successful upload returns `201` with a JSON receipt, `id` and
`received_at`. The runtime retries `408`, `5xx` and an unanswered
request twice; any other refusal (`401`, `429`, `413` for a bundle over the 25 MiB
limit, `422` for a `report.json` that fails validation, with its `reason`)
leaves the report in `reports/` and is said to the client in the service's
words.

## Push notifications

A push tells a person's phone what an agent wants of them, and the service
carries it without being able to read it.

The phone registers its device token under its account with `PUT
/api/devices/{hostId}`, one row per profile, and removes it with `DELETE` when
notifications go off. A daemon with something to say posts `POST /api/push`
with the profile's session token, or a sandbox's own:

```json
{ "id": "<32 hex chars>", "recipients": [ { "host_id": "<uuid>", "sealed": "<base64>" } ] }
```

The service checks the account is `pro`, finds each recipient's device under
that account, skipping any it has none for, and sends each one through the
device's platform: an alert saying only "An agent needs you", with `sealed`
beside it under `amux`. `id` is the same on a retry, and is the push's collapse
id, so a retry replaces rather than repeats. The daemon retries a `5xx` or an
unanswered request, and takes any other refusal as final. One that says a
sandbox can't start has an id made of what it is about instead of the agent, so
two devices that say it leave one notification
([when](SANDBOXES.md#how-a-device-looks-after-one)).

`sealed` is HPKE (X25519, HKDF-SHA256, ChaCha20-Poly1305, base mode, info `amux
push 1`): the 32-byte encapsulated key, then the ciphertext, then base64. Inside
is JSON naming the host, the agent, its name and the notice. The key it is sealed
to never passes through the service: the phone says it on its own inventory
entry, over the pinned link. So the service can neither read a push nor make one
up, and the phone's notification extension writes the alert from what it opens.
If it can't open one, as before the first unlock after a restart, the plain alert
shows, and a tap opens the fleet. Tapping one that opened brings up the chat it
names (see [the iPhone page](IOS.md#foreground-background-and-pushes)).

## Running the relay

The relay is `amux relay`, a hidden command run by a service
manager. Its machine should let a socket have an 8 MiB receive buffer
(`net.core.rmem_max`): the relay asks for one, and Linux gives no more than
that setting. It reads one TOML file, named by `--config` or `AMUX_CONFIG`. A key
it does not know is logged and ignored, so the same file serves the relay
versions either side of a deploy or a rollback:

```toml
host_name = "eu-central-1.amux.sh"   # the name credentials are minted for
tcp_port = 443              # the TLS listener; credentials name this port
udp_port = 443              # the QUIC listener; the TCP port when absent
cloud_url = "https://amux.sh"
tls_cert = "/etc/amux-relay/tls/fullchain.pem"
tls_key = "/etc/amux-relay/tls/privkey.pem"
state_dir = "/var/lib/amux-relay"
```

Relative paths are resolved beside the file. `state_dir` holds the session
tickets the relay issues (`tickets/`), so a restarted relay still resumes the
hosts that held them, and the dumps its core asks for (`reports/`). It
defaults to the directory systemd names in `STATE_DIRECTORY` (a unit with
`StateDirectory=`), else the file's own directory. The relay logs to
standard error for its service manager to keep and rotate (`journalctl -u`
under systemd); `AMUX_LOG` names a file instead, and `RUST_LOG` sets the
level. It keeps no host id between runs.

## Where each value lives

**In this repository, committed and public.** None of it is a secret, and all
of it is visible in any copy of the app anyway:

- The App Store and Play product identifiers, `amux_pro_monthly` and
  `amux_pro_yearly`, in `apps/apple/Packages/AmuxCore/Sources/AmuxCore/AppStoreFront.swift`
  and `apps/android/app/src/main/kotlin/sh/amux/android/PhoneStore.kt`.
- The base URL, in `PhoneHost.productionCloud` (`apps/apple/Amux/Sources/PhoneHost.swift`)
  and `PhoneHost.CLOUD_PRODUCTION` (`apps/android/app/src/main/kotlin/sh/amux/android/PhoneHost.kt`).
  The phone's client kind `mobile`, the scheme `amux` its sign-in comes back on,
  and the subscription pages of the two stores, in
  [`crates/app-bridge/src/account.rs`](../crates/app-bridge/src/account.rs).
- No entitlement identifier. What an account may do is `pro`, and nothing in
  the app is matched against a constant to decide it.

**In the account service's repository, encrypted.** The App Store server
credentials and the payment provider's keys and webhook secrets. The app has
no use for them: it carries a signature Apple made and nothing else. The QA
allowlist is configuration there too; it is not a secret, but it names
people.

**Nowhere in this repository.** The addresses of the QA accounts: not in a
script, a document, a fixture, a golden, a journey record or a transcript. A
recipe that needs one is given it when it runs, from the environment or an
operator's untracked file.

## QA recipes

These are evidence a person runs on a Mac. They are not tests, they never run
in CI, and nothing gates on them: they reach the production account service
with a real account, and a red one is a conversation rather than a build
failure. `crates/ios-tools/src/ios_verify.rs` leaves them out of every
verification list on purpose.

- **`just ios qa-cloud-signin`** signs a QA account into `https://amux.sh`
  with no app, then asks what the app asks: who the account is, what it is
  entitled to, and whether the relay will issue it a credential. It signs in
  the way the phone does, through `/sign-in/app` and `/api/auth/exchange`,
  filling in the password form the browser would show.

- **`just ios qa-sandbox-purchase`** carries a real App Store sandbox purchase
  from a physical iPhone to the account service and reads back what the
  account may then do. A sandbox transaction exists only on a phone signed
  into a sandbox Apple Account running a development-signed build; the
  Simulator does not support sandbox sign-in, and
  `apps/apple/Amux/Amux.storekit` is a StoreKit Testing configuration whose
  transactions are not sandbox transactions. So this never runs on a
  simulator and never invents a transaction.

  `--preflight` reports what is present and missing on this Mac and touches
  neither StoreKit nor amux.sh. It checks the account's address, its keychain
  password, a phone reachable over `xcrun devicectl`, and a Team ID in
  `apps/apple/Signing.local.xcconfig`, an untracked file (the repository
  builds simulator-only and holds no signing identity; [the release
  page](RELEASE.md) owns that file). Two facts cannot be checked from a Mac
  and are printed to confirm: that the bundle id carries both subscription
  products in App Store Connect and is known to the billing provider, and that
  the phone's sandbox Apple Account is this account. `--confirmed` says they
  hold. A full run builds and installs a development-signed build on the
  phone, names the purchase to make, then watches the access read and
  `/api/connect` as that account until a credential is issued or a bound
  elapses. `--transaction-file PATH` posts a transaction a phone already
  signed instead; that file is never committed.

  It uses the device QA account only, named by `AMUX_QA_DEVICE_EMAIL`; the
  sign-in account is refused because it is not a sandbox account. Run it
  before each release and read what it printed: until somebody does, the App
  Store route to an entitlement is unproven on this build's products, bundle
  id and provider configuration.

**The accounts.** `AMUX_QA_EMAIL` names the account for the sign-in, and
`AMUX_QA_DEVICE_EMAIL` the sandbox account. A variable already set in the
environment wins; otherwise the recipes read `.autopilot/qa-account.env` at
the repository root, an untracked, operator-written file that sets those
variables and nothing else. There is no built-in address.

**The password.** The credential `amuxcloud-qa/<the address>`, read from the
operator's credential command when it is needed
([RELEASE](RELEASE.md#credentials)) and never printed, logged or written down.

**What is never printed.** An address appears only masked; the password, the
authorization code and every token are used and dropped; the account
identifier is not printed at all. When the address, the password or the
login form is missing, a recipe names which and exits non-zero.

## Checking a relay

A relay can run, listen and still refuse everyone: its `host_name` or port may
differ from the ones credentials name, or it may not reach the account service's
keys. `relay-check` links to it as a host does, over QUIC and then over TCP, and
fails unless the relay admits the credential on both:

```sh
printf %s "$TOKEN" | scripts/buck2 run //crates/qualification:relay-check -- eu-central-1.amux.sh 443
```

The credential must name that relay. The account service prints one for an
account that does not exist, good for five minutes (`relay-token <relay>`), so a
check needs nobody's account and reaches nobody's devices.

## Which cloud a pairing invitation names

An invitation (`https://<cloud>/p#<invitation>`), the link a QR code holds,
carries the inviting machine's host id, a one-shot secret, and the addresses it
can be dialled at directly; the cloud is the link's own origin, the profile's
configured cloud or amux.sh. The cloud is the account service, normally
`https://amux.sh`, which assigns a relay through `/api/connect`; the relay
address is only where traffic goes and is never written into configuration.

An invitation never changes the receiving device's configuration or relay.
Scanning a code and asking a device both go through the same route check: a
cloud cannot route to a host on another cloud or another account, and knowing a
host's identity and secret does not supply that route. When the host cannot be
reached both end the same way, with the `UNREACHABLE` reason, and what each
address answered goes to the asker's log. A secret that is wrong, used or no
longer shown reads the same, and neither way writes trust before the person confirms.
