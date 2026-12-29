# Releasing amux

*For maintainers cutting a release of the iPhone app, the Android app, the browser extension or `amux` and its Mac app, and developers working on how installed daemons find and verify new builds.*

Each product that ships from this repository has its own `just` module and
the same two commands, on its own schedule:

- `just <product> release` makes a version exist: it builds and signs it,
  tags it and stores what it built. Nobody runs it yet.
- `just <product> deploy <version>` puts a version that exists in front of
  people. It can be repeated for the same version, to reach more of them.

| Product | `release` | `deploy` | Tags |
| --- | --- | --- | --- |
| The iPhone app | `just ios release`: build, sign, audit, validate, upload to App Store Connect | `just ios deploy <version>`: submit it for review, or give it to TestFlight's external testers | `ios-v<version>-b<build>` |
| The Android app | `just android release`: audit, build and sign `.aab`, upload to Google Play internal testing | `just android deploy <version>`: promote the build to closed testing, open testing, or production | `android-v<version>-b<build>` |
| `amux` and the Mac app | CI, twice a day: a [nightly](#nightly-builds), whole and tried by the machines that asked for it. By hand on the release Mac, for a fix that can't wait: `just amux release <version>` | `just amux deploy <version>`: make a nightly's files the stable release of the same version, sign the channel manifest and have amux.sh serve it, with the download links | `v<version>`; nightlies `nightly-v<version>` |
| The browser extension | `just browser release <version>`: raise the manifest's version, build, zip, and keep the zip as the tag's GitHub Release asset | `just browser deploy <version>`: upload that zip to the Chrome Web Store and submit it for review | `browser-v<version>` |

CI runs the Linux gate on every push (`ci.yml`) and daily platform verification
on main (`verify.yml`, [CI](CI.md#platform-verify)), so `just amux release`,
`just amux deploy` of a nightly and `just ios release` first verify that the
commit they ship has passing runs for its required lanes: `linux` (`ci.yml`) plus `mac` and `windows` (`verify.yml`)
for `amux`, and `iphone` (`verify.yml`) for the phone. A job that was skipped
or cancelled passed nothing. When any lane is missing, the release refuses and
names the command (`gh workflow run verify.yml --ref <main or the nightly's tag>
-f jobs=...`) to run it. A rehearsal ships nothing and does not check CI.

An extension version can meet an `amux` of any version, and needs nothing of
it beyond `amux.v1` and the bridge
([Browser extension](BROWSER.md#how-it-connects)).

## Credentials

The keys and passwords the recipes sign in with come from a command the
operator names once per machine:

```sh
git config amux.credentials <command>
```

Asked for one credential by name, `<command> <name>` prints its value and
exits 0, or exits non-zero when it holds none. Where the values are kept is
the operator's choice; a password manager's CLI behind a small script is
typical. A recipe reads a credential at the moment it uses it and never
prints it. A tool that needs one as a file gets it in a directory only the
operator can read, removed when the tool is done
(`scripts/credentials.py`, `crates/xtask/src/credentials.rs`).

| Name | What it is | Used by |
| --- | --- | --- |
| `appstoreconnect/key-id` | The App Store Connect API key's Key ID | `just ios`, `just amux release` |
| `appstoreconnect/issuer-id` | The team's Issuer ID | `just ios`, `just amux release` |
| `appstoreconnect/private-key` | The key's `.p8` file | `just ios`, `just amux release` |
| `macapp/provisioning-profile` | The Mac app's Developer ID provisioning profile, for `sh.amux.desktop` ([Signing for macOS](#signing-the-macos-binary)) | `just amux release` |
| `googleplay/upload-keystore` | The Android upload keystore (`.jks`) | `just android release` |
| `googleplay/key-alias` | Its key alias | `just android release` |
| `googleplay/store-password` | Its store password | `just android release` |
| `googleplay/key-password` | Its key password | `just android release` |
| `googleplay/service-account` | The Google Play service account's JSON key | `just android` |
| `firebase/android-config` | Firebase's `google-services.json` for the Android app, used when the checkout has none | `just android release` |
| `chromewebstore/service-account` | The Chrome Web Store service account's JSON key | `just browser` |
| `amuxcloud-qa/<address>` | A QA account's password ([CLOUD](CLOUD.md)) | the QA recipes |

The release key that signs amux's manifests is not one of these; [The
release key](#the-release-key) says where it lives. Nor are the nightly
key and the certificates and keys CI makes nightlies with: they are
secrets of the repository's `nightly` environment ([Nightly
builds](#nightly-builds)).

## The iPhone app

The app ships from this repository, built by Buck2 on the release Mac and
signed there ([the iPhone app](IOS.md#builds)) — there is no Xcode project,
no Expo, no EAS and no hosted build service in the path.
One command, `just ios release`, takes a clean checkout to a signed `.ipa` that
Apple has validated, and delivers it to App Store Connect, where TestFlight
shows it once Apple has processed it; the commit and its tag are pushed after
that. It stops there and submits nothing for review: that is
`just ios deploy`, run on purpose afterwards
([Deploying](#deploying)). A rehearsal, `--no-upload` and `--no-push` each
stop short; see [Where it stops](#where-it-stops).

The app's privacy manifest, `apps/apple/Amux/Resources/PrivacyInfo.xcprivacy`,
declares what the app collects and why it calls the APIs Apple asks reasons
for (UserDefaults, file timestamps, disk space). An upload that uses one of
those APIs without a declared reason is refused. The manifest and the App
Privacy answers in App Store Connect describe the same collection, so a change
to what the app or [analytics](guide/understand/what-amux-sends.md) sends updates both, and the App
Store Connect answers before the version that starts sending is submitted.

The app is the next version of the listing already on the App Store, not a
new one. Its bundle identifier, `sh.amux.app`, is what signing and the App
Store record agree on, and it is committed in `apps/apple/BUCK`, which the
build writes into the bundle's Info.plist. The listing's numeric
Apple ID is not recorded here: nothing this recipe runs asks for it, the
upload included — altool finds the listing from the bundle identifier inside
the package. Read it back from the App Store Connect record when it is wanted:
`xcrun altool --list-apps --api-key <key id> --api-issuer <issuer id>`.

The recipe is `release` in [`apps/apple/justfile`](../apps/apple/justfile);
the work is done by [`scripts/release.py`](../scripts/release.py).

### The two numbers

A build carries two numbers, and they are not interchangeable.

**The marketing version** (`CFBundleShortVersionString`) is what a person
sees in the App Store: `1.0.32`. It lives in one place —
`MARKETING_VERSION` in `apps/apple/version.bzl` — and the committed
`apps/apple/Amux/Info.plist` reads it as `$(MARKETING_VERSION)`. The build
reads it as configuration a command can override
(`-c apple.marketing_version=...`), which is what lets a rehearsal build the
version a release *would* cut without editing a tracked file.

`just ios release` derives the next version by bumping the patch component of
the highest version it knows — the one in the project, or a higher one in the
tags; `--version X.Y.Z` names a different one instead. The only version it
refuses is one *below* the highest it knows, because a version can never move
backwards.

`--version` may name the version already here, and that is not a mistake: the
App Store rejects a version string that is not above the version it last
**released**, and it rejects a build number that has been used before. It does
not object to several builds carrying one marketing version while that version
is unreleased — which is exactly what happens when the first attempt at a
version is rejected in review, or when a validation finds something to fix. So
`--version 1.0.32 --build 37` is a legitimate second attempt at 1.0.32; what
is spent by each attempt is the build number, never the version.

The project carries `1.0.32`, build `36`, and the tag `ios-v1.0.32-b36`
records them, so the next release is `1.0.33` with build `37` unless flags say
otherwise.

**The build number** (`CFBundleVersion`) is a single integer that identifies
one binary forever. It lives beside the marketing version as `BUILD_NUMBER`
(`-c apple.build_number=...`), read by the bundle as
`$(CURRENT_PROJECT_VERSION)`, and comes from one place only: one above the
highest number the `ios-v*` tags record. `--build N` raises it deliberately.
The recipe refuses to reuse a number and refuses to go backwards, and — when
no tag records a number at all — refuses to invent the first one.

That rule is not tidiness. A build number, once an upload has used it, is
consumed permanently for this app: App Store Connect binds it to that binary
and will not accept it again even if the build is rejected, expired or
deleted, and an upload whose build number is not greater than the highest
already in its version train is rejected outright. Numbers only ever go up,
and a mistake costs a number that can never be recovered. Locally, the same
rule keeps diagnosis honest — a debug report names its build as
`amux-ios/<marketing version>`, and two different binaries claiming one
identity make every report that mentions it ambiguous.

App Store Connect also holds build numbers this repository never issued,
from the app's earlier Expo builds, and the tags know nothing about them. So
in a checkout with no `ios-v*` tag — a clone that did not fetch tags, say —
`just ios release` refuses rather than counting from the project:

```
no ios-v* tag records a build number, so there is nothing to count from and a
first number will not be guessed. Read the highest build App Store Connect
holds for this app (xcrun altool --list-builds, or the TestFlight tab) and
pass --build N above it; every later release counts from the tags
```

Fetch the tags first (`git fetch --tags`). Only if the tags really are gone,
read the highest build number App Store Connect holds for `sh.amux.app` and
pass `--build N` above it. A rehearsal is the one exception — it issues no
number, spends none and records none, so with no tag it builds under the
build number in the project and says so, rather than stopping a signing check
that proves nothing about numbering.

### The tag

`ios-v<marketing version>-b<build number>` — for example
`ios-v1.0.32-b36`. Its own namespace, because plain `vX.Y.Z` tags in this
repository belong to [amux and the Mac app](#amux-and-the-mac-app), and
`nightly-vX.Y.Z` to their nightlies, which version separately and move on
their own schedule.

Putting the build number in the tag name is what makes the tags the record of issued numbers:
the highest number ever issued can be read from `git tag` alone, with no
network and no state file to lose.

The tag is annotated and cut on the release commit — the commit that writes
the two numbers, titled `Version <version> (build <build>)` — and both come
*last*, after Apple has validated and received the signed build. The numbers
are written into the working tree before the build, so the binary carries
them and the commit records exactly the tree that was built; nothing is
recorded until Apple has answered. See
[When a release stops partway](#when-a-release-stops-partway).

A full release then pushes both: `git push origin HEAD:main`, then the tag.
Cut releases from a checkout whose `HEAD` fast-forwards `main`, or the push
fails and leaves the commit and tag at home.

### Release notes

The notes are the annotated tag's message. The recipe drafts them from the
commit subjects since the previous `ios-v*` tag (the last twenty commits when
there is none), and `--notes-file <path>` replaces the draft with prose
written by hand. The same text is written beside the signed `.ipa` as
`ReleaseNotes.txt`, so the release directory carries what the build claims
to contain.

The upload does not send them to Apple, and they are written for the
repository, not for the App Store: `just ios deploy --notes-file` sets the
App Store's What's New, or TestFlight's What to Test, from prose written for
the people who read it.

### Signing

Two things sign this app, and they belong in different places.

**Committed, in the build rules:** a build for the simulator or the Mac is
signed ad hoc, and a build for a phone comes out unsigned
(`build/apple.bzl`). Every routine build in this repository is a simulator
build, so the default is the one that needs no identity at all; a signature
for a phone is made afterwards, outside the build, by
`build/apple/sign.py`.

**Untracked, `apps/apple/Signing.local.xcconfig`:** the Team ID, and nothing
else.

```
// The Apple Developer team this Mac signs as.
DEVELOPMENT_TEAM = ABCDE12345
```

`.gitignore` covers it. A Team ID is not a secret, but it is not this
repository's either: a committed one would build somebody else's app under
their team, and every fork would inherit it. The bundle identifier is *not*
in this file — it is committed, because the app's identity is the same
everywhere and a local override is a way to sign the wrong app.

The recipe *reads* this file rather than sourcing it or handing it to a
build as settings: an untracked file that a recipe executed, or that could
set any build setting it liked, is a way to run anything. It takes the
one assignment it expects and passes it on the command line. When the file is
absent or the assignment is missing, the recipe says exactly which piece is
missing and exits non-zero.

**The Team ID is the certificate's `OU`, not the name in its parentheses.**
An identity reads `Apple Distribution: <person> (<ten characters>)`, and the
string in the parentheses is *usually* the Team ID but is the individual's
identifier on a personal Development certificate — a different value, ten
characters long, that looks exactly as plausible. Writing that one into
`apps/apple/Signing.local.xcconfig` costs an afternoon: every credential is
valid, every flag is right, and signing finds no identity or profile for
the team, which reads like a missing certificate rather than a wrong ten
characters. Take the Team ID from
developer.apple.com under **Membership details**, or read the `OU` field of
any certificate in the account:

```
security find-certificate -c "Apple Distribution" -p | \
  openssl x509 -noout -subject
```

**The release signs by hand.** `scripts/release.py` names the certificate
type (`Apple Distribution`) and a profile for each bundle: `amux App Store`
for `sh.amux.app`, and `amux Notifications App Store` for its notification
extension, `sh.amux.app.notifications`. `build/apple/sign.py` finds each
installed profile by name and team, embeds it, and signs each bundle inside
out with the entitlements its source file asks for, the team's prefix filled
in, under the values the profile decides (the push environment, whether a
debugger may attach). Xcode's automatic signing could not do this from a
script: it answered *Cloud signing permission error* and then *No profiles
for `sh.amux.app` were found*, with an active matching profile sitting
installed. Signing by hand means **the certificate and the profiles must
already exist on the Mac before a release** — nothing creates them mid-run.
It also means the names are pinned: rename a profile in Apple's portal and
the release stops. The certificate type is named rather than one
certificate's full name, because a full name ends in the Team ID and the
script is committed. A signature that takes more than two minutes is taken
to be waiting on a keychain dialog, and the release stops saying so.

**The certificate expires.** The one on the release Mac runs to **10
September 2027**. When it does, signing fails to find an identity: make a
new Apple Distribution certificate, install it, and make new `amux App
Store` and `amux Notifications App Store` profiles tied to it — a profile is
bound to the certificate and does not survive it. Keeping the same names means
nothing in this repository changes.

So: **a simulator build needs nothing** — no team, no certificate, no
profile. **A distribution build needs** the Team ID above, an Apple
Distribution certificate in the login keychain, App Store provisioning
profiles named `amux App Store` for `sh.amux.app` and `amux Notifications App
Store` for `sh.amux.app.notifications`, and the App Store Connect
API key. The last three are produced once and then reused; the
[checklist](#one-time-operator-setup) at the end is how they come to exist.

### The commands

Build, with the two numbers passed as configuration: a full release has
already written them into `apps/apple/version.bzl`, and a rehearsal has not
written them anywhere, so passing them is what makes both runs build the
same app:

```
scripts/buck2 build //apps/apple:Amux \
  --target-platforms //build/platforms:ios-shipping-release \
  -c apple.marketing_version=<version> -c apple.build_number=<build> \
  --show-full-simple-output
```

That is the Release app for a phone with its notification extension, the
bridge built under the `release` profile, unsigned. Sign it and package the
`.ipa`:

```
scripts/py -B build/apple/sign.py <the app Buck2 named> target/ios/release/<tag> \
  --identity "Apple Distribution" --team <from apps/apple/Signing.local.xcconfig> \
  --profile sh.amux.app="amux App Store" \
  --profile sh.amux.app.notifications="amux Notifications App Store" \
  --entitlements sh.amux.app=apps/apple/Amux/Amux.entitlements \
  --entitlements sh.amux.app.notifications=apps/apple/AmuxNotifications/AmuxNotifications.entitlements \
  --revision <HEAD> --ipa target/ios/release/<tag>/Amux.ipa
```

`--revision` stamps the commit into the app's Info.plist (`AmuxGitSHA`),
which a report sent from the build names. Then the scope audit runs on the
signed bundle, so what it inspects is exactly what is uploaded, and a bundle
carrying a debug surface or an excluded platform stops the release before
Apple sees it:

```
scripts/py -B apps/apple/Tools/ios-scope-audit.py --app target/ios/release/<tag>/Amux.app
```

The Release build writes a dSYM for the app and for the extension
(`//apps/apple:Amux[dsyms]`), and `--symbols` packs their symbols into the
`.ipa` beside the app, as Xcode's export did with `uploadSymbols`, so App
Store Connect can symbolicate the build's crash reports. Apple reads back only
the crashes it collects, so the release also publishes the symbols as
`Amux-ios.dSYM.zip` on a GitHub pre-release of its tag, where `just crash`
finds them for a crash sent to amux
([Debugging](DEBUGGING.md#reading-a-crash)). That comes last, after the push;
when it fails the run prints the command that publishes them.

Validate:

```
xcrun altool --validate-app -f target/ios/release/<tag>/Amux.ipa -t ios \
  --api-key <key id> --api-issuer <issuer id> --p8-file-path <the .p8>
```

The recipe writes the `.p8` from the credential command to a private
directory for the length of the call ([Credentials](#credentials)).

Validation asks Apple to check the binary exactly as an upload would — the
signature, the entitlements, the icons, the Info.plist, the deployment
target — and answers. It consumes no build number, creates no TestFlight
build, and is visible to nobody.

Upload, the last step that reaches Apple:

```
xcrun altool --upload-app -f target/ios/release/<tag>/Amux.ipa -t ios \
  --api-key <key id> --api-issuer <issuer id>
```

### One command

```
just ios release              # bump, build, sign, audit, validate, upload,
                               # commit, tag, push, publish the symbols
just ios release --no-upload   # all of that except the upload
just ios release --no-push     # all of that except the push
just ios release --preflight   # check every input, do nothing
just ios release --rehearse    # build, sign, audit and validate with the
                                # would-be numbers; write nothing, tag nothing
```

Validation is where a rehearsal ends and where a release goes on to deliver,
so `just ios release` is the whole release and there is no `altool` command to
remember afterwards. A rehearsal reaching that point is what makes it a real
proof rather than a dry run: Apple answers on the actual signed binary, and
answers the same way it will when the build is delivered.

`--preflight` checks what the run needs — the signing file, the key and both
identifiers in the keychain, the private key on disk, the Apple
Distribution certificate in the login keychain, an unexpired profile under
each name the release signs with, and a derivable version and build
number — names anything missing and exits non-zero if anything is. It reports
the tree's state too, but does not fail on it: an uncommitted file is not
something a person produces once, and a rehearsal does not care. A real
release does, and refuses.

`--rehearse` goes all the way to a validated `.ipa` using the numbers the next
release *would* use, but writes nothing to the tree and cuts no tag, so it can
be run as often as you like — validation spends no build number, so running it
a hundred times costs nothing but the wait. It proves the "writes nothing"
half rather than promising it: `git status --porcelain` is read before the run
and again after it, and a rehearsal that left any path changed names those
paths and fails instead of printing the claim. A rehearsal never uploads and
never pushes.

### When a release stops partway

A release does the reversible work first and the permanent work last, so
each place it can stop has one recovery.

**The numbers are written but nothing is committed.** Anything that fails in
the build, the signing, the audit, the validation or the upload leaves this.
`just ios release` says so and stops; `git status` shows the modified
version file and no new commit, and `git tag --list 'ios-v*'` is unchanged.
Undo the numbers:

```
git checkout apps/apple/version.bzl
```

Then fix what failed and run the release again. If the failure came before
the upload, nothing was spent: the build number was never tagged and Apple
never accepted a binary carrying it, so the same number is still free. If the
upload itself failed, look in TestFlight before running again: a build that
reached Apple has spent its number, and the next run needs `--build` above it.

**The commit was made but the tag is missing.** Only a failing `git tag`
leaves this — the name already exists, most often, because a previous attempt
tagged it. The commit is on the branch and is not pushed. Either tag that
commit by hand, taking the message from the notes the run wrote beside the
`.ipa`:

```
git tag -a ios-v<version>-b<build> -F target/ios/release/ios-v<version>-b<build>/ReleaseNotes.txt
```

or undo the commit and run the release again with a build number above the
one already tagged:

```
git reset --hard HEAD~1        # nothing was pushed
just ios release --build <N>
```

**The commit and tag exist but the push failed.** Push them by hand:
`git push origin HEAD:main`, then `git push origin ios-v<version>-b<build>`.

Never delete an existing `ios-v*` tag to make room. A tag is the record of a
number that may already have reached Apple, and removing it is how a number
gets issued twice.

### Where it stops

The recipe ends at the push. It does not submit for review.

Uploading is the one step here that cannot be taken back. The build number is
spent permanently whether or not anything is ever submitted, and the build is
visible to everyone on the team the moment Apple finishes processing it.
Everything before it is local and undone with one `git checkout`. That is why
it runs after the validation, on the same package Apple has just accepted, and
before the commit and the tag: a build Apple would refuse never reaches the
upload, and the tag records a build that actually arrived.

The commit and the tag are pushed after it, because the tag is the record. A
build number is spent permanently the moment the upload lands, and the next
release counts from the tags — so a tag left in the tree that cut it is a
record of a spent number that disappears with that tree, and the release after
it would refuse to guess and send somebody back to App Store Connect to look
up what this run already knew.

Three ways to stop short. A rehearsal never delivers — that is what makes it
free to run as often as you like, since validation spends no build number.
`--no-upload` runs a full release, tag and push and all, stopping before the
delivery. `--no-push` keeps the commit and tag at home, which leaves the
record unreadable to every other checkout.

Submitting for review is the next command, `just ios deploy`.

### Deploying

```sh
just ios deploy 1.0.34 --dry-run                       # say what would change
just ios deploy 1.0.34 --notes-file whats-new.txt      # submit it for review
just ios deploy 1.0.34 --channel preview               # external TestFlight testers
```

`just ios deploy <version>` takes the build the tags record for that
version (the highest `ios-v<version>-b<build>`, or `--build N`) to the
people a channel names, through the App Store Connect API with the release's
key ([`apps/apple/Tools/ios-deploy.py`](../apps/apple/Tools/ios-deploy.py)).
It refuses a build Apple has not finished processing.

- **stable** (the default): the version's App Store listing, created if it
  is new. The build is attached, the version is released as soon as review
  approves it, any phased release is removed, and the version is submitted
  for review. What's New comes from `--notes-file`, else what the listing
  already holds; a listing with none is refused before anything changes. A
  version already submitted, in review or live is refused.
- **preview**: the app's external TestFlight group (`--group NAME` when
  there are several), with What to Test from `--notes-file`. A build that
  needs Apple's beta review, a version's first, is submitted for it; testers
  get it once Apple approves.

Screenshots go on the version beforehand ([Screenshots](#screenshots)).

### Screenshots

The listing's iPhone screenshots belong to an App Store version, and a
version's listing is fixed once it is live: new screenshots go on the next
version, before it is submitted.

```sh
just store                          # compose the seven frames (marketing/README.md)
just ios screenshots --dry-run      # say what would change
just ios screenshots                # or --version X.Y.Z for a version not made yet
```

`just ios screenshots` signs in with the same App Store Connect key as a
release, finds the version that can still change (not yet submitted, or sent
back by review), and replaces its en-US 6.9-inch screenshots with the seven
frames, in order. Apple shrinks that set for every smaller iPhone, so it is
the only one uploaded, and the listing's other iPhone sets are removed once
it is whole: an older 6.5-inch set left in place would go on showing on
6.5-inch phones. iPad sets are left alone. The API calls the 6.9-inch set
`APP_IPHONE_67`, the largest iPhone type its reference lists;
`--display-type` names another if Apple adds one. It attaches no build and
submits nothing; `just ios deploy` does both.

### One-time operator setup

Everything here is done once, in a browser, by a person. Afterwards releases
need no Apple Account, no password and no 2FA prompt. Follow it to set up a
Mac that cuts releases.

**1. Create the App Store Connect API key.**

- Sign in to App Store Connect (appstoreconnect.apple.com) as an Account
  Holder or Admin — a Developer cannot create keys.
- Go to **Users and Access**, then the **Integrations** tab, then
  **App Store Connect API**, and stay on the **Team Keys** list.
- Do not use the **In-App Purchase** key offered in the same area. That is a
  different credential with a different purpose; it cannot build, upload or
  read builds, and using it produces an authentication failure that does not
  explain itself.
- Generate a key with the **App Manager** role. App Manager is what builds,
  TestFlight and app metadata require. **Developer is not enough** — it can
  read, and the release will fail partway through with an authorization
  error.
- Enable **Access to Certificates, Identifiers & Profiles** on the key. This
  is a separate grant from the role, and it is what lets the key create the
  distribution certificate and the provisioning profile in step 5 instead of
  a person clicking through the portal. A key that already exists without the
  access cannot be changed; make another one. Confirm a key has it by asking
  for the list it gates: `GET /v1/certificates` answers 200 with the access
  and 403 without.
- **Download the `.p8` file now.** It can be downloaded exactly once. Apple
  never shows it again, and there is no recovery: a lost key is replaced by
  revoking it and creating another. This is the only irreversible step in the
  list.
- Copy the two identifiers shown beside the key in the same list: the
  **Key ID** (also the `<key id>` in the downloaded file's
  `AuthKey_<key id>.p8` name, by Apple's convention) and the **Issuer ID**
  (one per team, above the list).

**2. Give the key to the credential command.** Store the `.p8`, the Key ID
and the Issuer ID where the command answers `appstoreconnect/private-key`,
`appstoreconnect/key-id` and `appstoreconnect/issuer-id`
([Credentials](#credentials)), then delete the download. Never copy it into
this repository. Check with `just ios release --preflight`.

**3. Find the Team ID.** It is on developer.apple.com under **Membership
details** — and see the warning in [Signing](#signing) before copying one out
of a certificate name, because the string in an identity's parentheses is not
always it.

**4. Write the local signing file.**

```
printf 'DEVELOPMENT_TEAM = %s\n' '<Team ID>' > apps/apple/Signing.local.xcconfig
```

`.gitignore` already covers it. Confirm with
`git check-ignore -q apps/apple/Signing.local.xcconfig`.

**5. Make the distribution certificate and the App Store profiles.** All of
them, once. The release signs by hand, so neither appears on its own during a run —
a Mac that has only an Apple Development identity is the normal starting
point and this is the step that fills the gap.

On developer.apple.com: **Certificates, Identifiers & Profiles →
Certificates → +**, choose **Apple Distribution**, and upload a certificate
signing request produced by **Keychain Access → Certificate Assistant →
Request a Certificate From a Certificate Authority** (saved to disk).
Download the resulting `.cer` and double-click it to install it, with its
private key, into the login keychain. Then **Profiles → +**, choose **App
Store Connect** distribution, select `sh.amux.app` and that certificate, and
name the profile exactly **`amux App Store`** — `scripts/release.py` asks for
that name. The App ID needs **Push Notifications** and **Associated
Domains** on (the app opens `amux.sh` pairing links), and a profile made
before either was turned on has to be made again: **Edit** it, **Save**, and
install the new download. Make a second profile the
same way for `sh.amux.app.notifications`, which needs no capabilities, named
exactly **`amux Notifications App Store`**. Download each and double-click it
to install it into `~/Library/Developer/Xcode/UserData/Provisioning Profiles`.

The same two things can be created through the App Store Connect API with the
key from step 1; the private key still has to be generated locally and the
signed certificate imported by hand, so the browser is not much slower.

A team may hold a limited number of distribution certificates at a time.
Revoking an old one whose private key you can no longer find is normal and
breaks nothing already on the App Store — Apple re-signs submitted builds
during processing, so a shipped app does not depend on the certificate that
signed it staying valid.

Confirm both landed:

```
security find-identity -v -p codesigning        # names an Apple Distribution identity
ls ~/Library/Developer/Xcode/UserData/Provisioning\ Profiles/
```

**6. Check it.** `just ios release --preflight` reports every input —
including the certificate and the profiles from step 5, by name — and says
which one is missing. Nothing in this step reaches Apple beyond
authenticating. Then `just ios release --rehearse` builds, signs and
validates for real, writing nothing to the tree and cutting no tag, which is the proof that
the arrangement works end to end.

None of the values above — the key, its id, the issuer id or the Team ID —
appear in any committed file, and none of them should be pasted into one.

## The Android app

The Android app ships from this repository as a signed Android App Bundle
(`.aab`, application ID `sh.amux.android`) that Buck2 builds from
`apps/android/` on a Linux worker (`//apps/android/app:bundle`) with the
shipping Rust JNI library (`libamux_app.so`, built without `debug-tools`).

```sh
just android release --preflight                       # check keystore, keychain & service account
just android release --rehearse                        # audit, build & sign .aab without touching git or Play
just android release --version 1.0.0                   # audit, build, sign, upload to internal testing, tag & push
just android release --draft                           # same, leaving the internal release in draft state
just android status                                    # show what every Google Play track holds
just android deploy 1.0.0 --channel preview --dry-run  # preview promotion to beta (open testing)
just android deploy 1.0.0 --channel closed             # promote to alpha (closed testing)
just android deploy 1.0.0 --rollout 10                 # 10% staged rollout to production
just android deploy 1.0.0 --notes-file whats-new.txt   # 100% production release with en-US notes
```

`just android release` runs `just android scope-audit` first, then writes
`VERSION_NAME` and `VERSION_CODE` in `apps/android/app/version.bzl`, has
Buck2 build the unsigned bundle (fetched from the cache), signs it on this
Mac with the upload key and `jarsigner` (the key never enters the build),
verifies the signature with `jarsigner -verify`, copies the
bundle, `mapping.txt` and `ReleaseNotes.txt` under
`target/android/release/android-v<version>-b<build>/`, uploads the `.aab` to
Google Play's `internal` track through the Google Play Android Publisher API v3
([`apps/android/tools/googleplay.py`](../apps/android/tools/googleplay.py)),
and only then commits, cuts the annotated `android-v<version>-b<build>` tag,
and pushes `HEAD:main` and the tag.

- `--rehearse` passes the would-be numbers to Buck2
  (`-c amux.android_version_name=… -c amux.android_version_code=…`) so it
  signs and verifies the exact would-be bundle without editing `version.bzl`,
  cutting a tag, or uploading anything.
- `--no-upload` and `--no-push` each stop short of their step.
- `--draft` creates the track release in `draft` status (required on a
  brand-new Play Console app before its first release has been published), and
  `--changes-not-sent-for-review` passes `changesNotSentForReview=true` when
  committing the edit (useful when Managed Publishing is enabled or Play asks
  you to click **Send for review** in the UI).

`just android deploy <version>` promotes the `versionCode` recorded by the
highest `android-v<version>-b<build>` tag (or `--build N`) to a Play track:
`stable` (`production`, the default), `preview` (`beta`), `closed` (`alpha`),
`internal` (`internal`), or any custom closed-testing track via `--track NAME`.

The listing's pictures belong to the app and not to a version, so they go up
at any time:

```sh
just play-store                       # compose the frames and the feature graphic (marketing/README.md)
just android screenshots --dry-run    # check them and say what would change
just android screenshots              # replace the en-US listing's, and send them for Google's review
```

The frames and the feature graphic are replaced in one edit, so a run that
fails partway leaves the listing as it was. Its words and icon are left alone.

### One-time Android operator setup

None of these credentials are ever committed. Keep the upload keystore backed
up safely outside this repository — Google Play App Signing uses it to verify
every upload, and losing it requires a Play Console key reset.

**1. Generate the upload keystore and give it to the credential command.**

```sh
keytool -genkeypair -v \
  -storetype PKCS12 \
  -keystore upload-keystore.jks \
  -alias amux-upload \
  -keyalg RSA -keysize 4096 -validity 10000 \
  -dname "CN=amux, O=amux, C=US"
```

Store the keystore, the alias (`amux-upload`) and the password where the
credential command answers `googleplay/upload-keystore`, `googleplay/key-alias`,
`googleplay/store-password` and `googleplay/key-password`
([Credentials](#credentials)); for a PKCS12 keystore the store password and
the key password are the same. Then delete `upload-keystore.jks`.

*(On a machine without a credential command, `AMUX_ANDROID_KEYSTORE`, `AMUX_ANDROID_KEY_ALIAS`,
`AMUX_ANDROID_STORE_PASSWORD`, `AMUX_ANDROID_KEY_PASSWORD`, and
`AMUX_GOOGLEPLAY_KEY_FILE` override the credential command.)*

**2. Create the Google Cloud service account.**

1. In [Google Cloud Console](https://console.cloud.google.com/), pick your
   existing amux project (or create one) and enable the **Google Play Android
   Developer API** (`androidpublisher.googleapis.com`) under **APIs & Services
   → Library**.
2. Under **IAM & Admin → Service Accounts**, create a service account (e.g.
   `amux-play-release`). It needs no GCP IAM roles.
3. On its **Keys** tab, **Add key → Create new key → JSON**. Store the
   download where the credential command answers
   `googleplay/service-account`, then delete it.

**3. Link the service account in Google Play Console.**

1. Once your app (`sh.amux.android`) exists in Play Console, go to **Users and
   permissions → Invite new users**.
2. Paste the service account email (`<name>@<project>.iam.gserviceaccount.com`).
3. Under **App permissions**, add `amux` (`sh.amux.android`) and grant:
   - **View app information and download bulk reports (read-only)**
   - **Release to production, exclude devices, and use Play App Signing**
   - **Release apps to testing tracks**
   - **Manage store presence** *(optional, for listing/screenshot updates)*
4. Click **Invite user** → **Send invite**. *(Play Console permissions can take
   a few minutes to propagate to the API.)*

**4. Check it.**

```sh
just android release --preflight   # verifies keystore, its passwords, tools and JSON key
just android release --rehearse    # audits, builds, signs and verifies a real .aab
just android status                # reads live tracks once the app & service account are linked
```

## The browser extension

The extension is listed on the Chrome Web Store as item
`omnhphmiepghpgpbfgjebeaajfppkhie`, which is also its extension ID: the ID
the host manifests amux writes allow. The ID comes from the public key in
the manifest. The first upload carried the matching private key, so the
store took that ID and now holds the key itself. Store builds therefore
leave the manifest's `key` out (the store refuses a package with one), and
development builds keep it, so an unpacked copy has the same ID.

```sh
just browser release 0.2.0           # version, build, zip, commit, tag, push, GitHub Release
just browser deploy 0.2.0 --dry-run  # what the store holds and what deploying would do
just browser deploy 0.2.0            # upload and submit; published once review approves
just browser deploy 0.2.0 --staged   # held after approval ...
just browser deploy 0.2.0            # ... until this publishes it
just browser status                  # the published and submitted versions
```

`release` refuses a tree with changes, a version not above the manifest's
(the store refuses one not above what it holds), and a Mac without the
service account's key, since a release nobody can deploy is a tag for
nothing. It commits only the manifest, and pushes the branch and the
`browser-v<version>` tag, which starts no workflow. The zip goes up as the
tag's GitHub Release, marked not latest so the `amux` binary's release stays
the repository's latest. `deploy` downloads that zip rather than building
again, so the store gets the bytes the tag recorded. It refuses a zip whose
manifest has another version or a key.

Before uploading, `deploy` reads what the store holds:

- A version the store already publishes, or a later one, is refused.
- A submission waiting for review, or approved and staged, is refused. A new
  upload would replace it, so cancel it in the dashboard first if that is
  what you want.
- The same version approved and staged is published without uploading again.
- A rejected or cancelled submission is replaced.

Review usually takes from a few hours to a few days. Browsers then update on
their own schedule, within a few hours. The listing's visibility, regions,
description and images are set in the dashboard. A deploy publishes with
whatever visibility the listing has, and once someone changes visibility in
the dashboard the store refuses API publishes until a person publishes once
there.

The listing has no beta channel through the API. A preview would be a second
listing with its own ID, which every host manifest would have to allow.

### One-time setup

The store API cannot create a listing. The first version was uploaded, and
the listing and privacy tabs filled in, by hand in the
[developer dashboard](https://chrome.google.com/webstore/devconsole). After
that the API needs a service account:

1. In the [Google Cloud console](https://console.cloud.google.com/), pick
   or create a project and enable the **Chrome Web Store API** (search for it
   under **APIs & Services → Library**).
2. Under [**IAM & Admin → Service
   Accounts**](https://console.cloud.google.com/iam-admin/serviceaccounts),
   create a service account. It needs no roles.
3. On the account's **Keys** tab, **Add key → Create new key → JSON**.
   Store the download where the credential command answers
   `chromewebstore/service-account` ([Credentials](#credentials)), then
   delete it. Never put it in this repository.

4. In the developer dashboard's **Account** page, add the service account's
   email (`<name>@<project>.iam.gserviceaccount.com`). A publisher can have
   only one service account.
5. Run `just browser status`. It answers with the published version, or an
   error that names what is missing.

The key gives access to this publisher's listings and nothing
else. If it leaks, delete it on the service account's **Keys** tab and make
another one.

## amux and the Mac app

amux and the Mac app are one release: one version, one tag and one signed
manifest per channel, which names every platform's `amux` and the Mac app.
The app is a client of the daemon beside it, so shipping them together
means a Mac never runs an app ahead of or behind its amux by more than an
update's wait.

The desktop binary's version is decoupled from `Cargo.toml` (both `crates/amux`
and `crates/node` stay at `0.1.0`, so version numbers never invalidate Buck2's
build cache or add version-bump commits to `main`). Instead, `node::version()`
reads a fixed-size volatile version stamp (`crates/release/src/version_stamp.rs`),
and Windows PE binaries reserve fixed-width `VS_VERSIONINFO` slots
(`crates/exe-resource`), so built release binaries are restamped in place to
the chosen `<version>` without recompiling or relinking. The Mac app is built
at version 0.0.0 and the release writes its version into a copy's
`Info.plist`, as both `CFBundleShortVersionString` and `CFBundleVersion`,
before signing it, for the same reason.

CI makes a release from main twice a day, a nightly, and stable takes one that
has been tried, file for file ([`crates/xtask/src/release.rs`](../crates/xtask/src/release.rs)):

```
just amux deploy 0.10.45 --rollout 10      # nightly 0.10.45 becomes stable, for a tenth of the machines
just amux deploy 0.10.45                   # all of stable
just amux deploy 0.10.44                   # stop a bad one spreading: offer the one before again
```

For a fix that can't wait for a nightly, the release Mac cuts one by hand:

```
just amux release 0.10.50 --rehearse       # build, stamp, sign and check every platform and the app; tag/upload nothing
just amux release 0.10.50                  # the same, then tag v0.10.50 (recording digests) and create the GitHub Release
just amux deploy 0.10.50 --channel nightly # machines on nightly take it
just amux deploy 0.10.50                   # and all of stable
```

After a stable release that changed what a profile holds on disk (a store
migration, or a field or file in the `account` or `profile` files or an
agent's spec, journal or facts), run `just upgrade-fixture <version>` at its
tag and commit what it writes under `crates/node/tests/fixtures/upgrade/`: a
profile as that build leaves it, which every later build's tests open. The
newest `v*` tag behind HEAD is what `just proto-compat` compares against; the
newest `v*` or `nightly-v*` tag is what `just store-check` compares against,
since a machine on nightly has run a nightly's migrations and must keep its
store through a move to stable or a rollback.

**Promoting** a nightly is what a deploy to stable does when `v<version>` does
not exist yet. Nothing is built: stable gets the bytes machines on nightly ran,
under the version they ran them as. The deploy reads the nightly's `nightly.json`,
checks that the nightly key signed it, and refuses any file that is not the one
it names. It refuses too when the manifest leaves out something stable ships, when
the nightly's commit is not on main or does not hold the newest stable release,
when the version is not above it, or when CI has not passed `linux`, `mac` and
`windows` there. Then it tags the same commit `v<version>`, with every file's
SHA-256 digest in the tag's message, and gives the files a GitHub Release of
their own. The symbols stay on the nightly's. A deploy that stops partway is
finished by running it again.

This trusts CI with more than a release built on the release Mac did: whoever
controls the repository's workflows and its `nightly` environment decides what a
nightly is, and so what stable is offered. What they can't do is put it there,
which takes the release key. Rebuilding the nightly's commit on the release Mac
under a higher version, as releases were made before, was dropped: it shipped
bytes no machine had run, and tied a release to that Mac.

**Cutting** makes a version exist by hand. `just amux release <version>` builds
`HEAD` on the release Mac and the build host. It refuses an uncommitted tree, a
version not above the highest release tag (stable or nightly), a commit that does
not descend from that release, a Mac without the Developer ID certificate or
credential command, or an unreachable Linux build host. Versions only grow, so a
machine that moves between channels never meets a higher version with less in it.
It builds all four targets and the desktop apps through Buck2 + `forge` under the
`release` profile (thin LTO, 16 codegen units, line tables on workspace crates),
as a nightly does, with GitHub's Mac in the release Mac's place:

| Target | Built on | Artifacts |
| --- | --- | --- |
| `x86_64-unknown-linux-gnu` | Build host (`nix/linux-release.nix`, Zig Clang/LLD targeting glibc 2.31) | `amux-linux-x86_64`, `amux-linux-x86_64.debug` |
| `aarch64-unknown-linux-gnu` | The same, compiled on x86-64 for ARM | `amux-linux-arm64`, `amux-linux-arm64.debug` |
| `x86_64-pc-windows-msvc` | Build host (`nix/windows.nix`, `clang-cl` + `lld-link` + Windows SDK) | `amux-windows-x86_64.exe`, `amux-windows-x86_64.pdb`, `amux-launch-windows-x86_64.exe`, `amux-launch-windows-x86_64.pdb` |
| `aarch64-apple-darwin` | Release Mac (dependencies cached in `forge` and shared with the Mac app, final link local to keep `amux.dSYM`) | `amux-macos-arm64`, `amux-macos-arm64.dSYM.zip` |
| The Windows app, x64 and Arm64 | Build host (`//crates/desk-app:desk-app-bin` for `windows-shipping-release` and `windows-arm64-shipping-release`) | `Amux-<version>-x64.exe`, `Amux-<version>-arm64.exe`, a `.pdb` for each |
| The Mac app | Release Mac (`//crates/desk-app:mac-app` for `macos-shipping-release`) | `Amux-<version>.zip`, `Amux-<version>.dmg` (notarized), `Amux-<version>.dSYM.zip` |

The Mac app ([DESKTOP_UI](DESKTOP_UI.md)) is linked on the Mac that packs it, as
amux's program is, because its symbols are left beside it there. One signed app
is packed two ways (`crates/xtask/src/mac.rs`):

- `Amux-<version>.zip` is the update, which an installed app downloads itself.
  Nothing marks that download for Gatekeeper.
- `Amux-<version>.dmg` is the install, the app beside a link to Applications to
  drag it onto. A browser downloads it, so it is notarized and stapled, which
  covers the app inside and so the zip's copy too. A nightly has one as well, since
  stable takes a nightly's files as they are. Checking the ticket takes Apple's
  `stapler`, which only a Mac has, so it is checked where the image is made and a
  deploy can run anywhere. Only a rehearsal may skip notarizing.

The landing queue on `nova` (`scripts/land_queue.py`) warms the Linux and
Windows release targets in `forge` while idle after each landing, so cutting
a release downloads cache hits from `nova` rather than waiting on compiles.
Neither `nova` nor the release Mac ever reads from the CI S3 bucket.

Each binary is restamped in place with `<version>`, verified for bundled SQLite
linkage (`scripts/sqlite_linkage.py`) and reported version (`--version` on
macOS, embedded `VS_VERSIONINFO` on Windows), and `amux-macos-arm64` is
stripped and signed with Developer ID (`sh.amux.cli`, hardened runtime, secure
timestamp). The app is signed the same way, zipped, and put in a disk image
beside a link to Applications, which is signed, notarized and stapled
(`--rehearse --no-notarize` skips Apple). `just amux release` then writes
`checksums.txt`, and `unstamped.txt`, the digest of each program as Buck2
built it, before its version was stamped in, which tells the next nightly
whether anything changed ([Nightly builds](#nightly-builds)). It cuts the
annotated tag `v<version>` directly on `HEAD` with every shipped file's
SHA-256 digest in the tag message, pushes the tag, and uploads the
binaries, the app's two files, the symbols and both lists to the GitHub
Release.

**Deploying** puts a release in front of machines, and is the act that
chooses who: a channel, and how much of it (below, [Deploying a
release](#deploying-a-release)). It repeats against the same release: a wider
rollout, or a stable release put on nightly too, is another deploy of the same
version. A deploy to stable also makes the release what a browser downloads
([Download links](#download-links)).

Every build carries every experiment it implements, dormant until a person
switches it on ([the wire](WIRE.md#experiments)). Compiling experiments only
into nightly builds, behind a Cargo feature, was rejected: one version would
exist as two binaries, and stable would ship builds nightly never ran.

The Windows build also ships `amux-launch.exe`, the login item's windowless
launcher ([Supervisor](SUPERVISOR.md#the-launcher-windows)), which an
install puts beside `amux.exe`. It is restamped, checksummed and recorded in
the tag like the main binaries, and a deploy names it in the manifest beside
the Windows binary.

Each binary's symbols are published beside it: `amux-linux-x86_64.debug` and
`amux-linux-arm64.debug` (found through the binary's GNU debuglink), `amux-macos-arm64.dSYM.zip`
(matched by Mach-O UUID), `amux-windows-x86_64.pdb` (and
`amux-launch-windows-x86_64.pdb`) and the Mac app's `Amux-<version>.dSYM.zip`,
about 50 MB that no install downloads. `just crash` reads a crash report back
through them ([Debugging](DEBUGGING.md#reading-a-crash)). Restamping only overwrites fixed-size data
slots, so code addresses, GNU debuglink CRCs, Mach-O UUIDs and PDB GUIDs remain
unchanged.

### The Windows app

The Windows app ([DESKTOP_UI](DESKTOP_UI.md)) is one program for each kind of PC,
packed by [`crates/xtask/src/windows_app.rs`](../crates/xtask/src/windows_app.rs)
and named in the manifest as `x86_64-pc-windows-msvc/amux-desk` and
`aarch64-pc-windows-msvc/amux-desk`. The x64 one is what a person downloads, on
any PC, and it installs itself. The Arm64 one reaches an Arm PC as its first
update. Neither is signed. To try one that is in no release, this makes both on
the release Mac or the build host:

```sh
just amux windows-app 0.90.0 <folder>
```

### Download links

`https://amux.sh/releases/Amux.dmg` and `https://amux.sh/releases/Amux.exe` are
what the site and the guide link to. amux.sh sends both on to the same name in
this repository's latest GitHub Release. A deploy to stable uploads the release's
disk image and x64 Windows app under those names and makes the release the latest.
`release cut` does not, and a nightly is a prerelease, so neither is offered to
anybody new before it is deployed.

amux.sh serving the files itself was rejected: it is one machine in one place, and
every other download comes from the release already. The links stay amux.sh's so
that where the files are can change without a page or an old link breaking.

## Nightly builds

A nightly is a release CI cuts by itself: [`nightly-release.yml`](../.github/workflows/nightly-release.yml)
([CI](CI.md#nightly-builds)) runs twice daily on `main`, gates on the Linux
gate (`just premerge`) plus macOS build/sign/smoke check, tags
`nightly-v<version>`, and signs `nightly.json` over it. Machines whose
installation chose the nightly channel take it; nothing else does.

- **Its version** is the patch after the newest release, stable or nightly
  (`scripts/ci_green.py plan-nightly`), or the one a manual dispatch names. It
  keeps that version when it becomes stable.
- **Its build** is the stable release's, in two jobs side by side: Linux
  and Windows on the build host, and the Mac's amux and the Mac app on a
  macOS runner, signed with a Developer ID certificate imported into a
  keychain made for the job. Apple notarizes the app's disk image, which
  nobody downloads from a nightly, so that stable can take the nightly whole.
  When Apple doesn't answer within an hour there is no nightly, and the next
  run tries again. The phone apps
  go to their own testers ([Phone nightlies](#phone-nightlies)).
- **Nothing is published** when every program is the one the newest
  release shipped: the run compares the digests of what Buck2 built, before
  any version was stamped in, with that release's `unstamped.txt`, so a
  change to docs or tests alone makes no machine restart. The Mac's
  programs are the same bytes wherever they are built, a runner or the
  release Mac. Nothing is published either when a stable release that holds
  the commit was cut while the nightly built.
- **A stable release cut behind the commit** while the nightly built takes
  the version the nightly chose, so the run fails at its last job, and the
  next full run publishes the commit at the version above.
- **Otherwise** `publish-nightly` signs `nightly.json` with the nightly
  key, tags `nightly-v<version>` on the commit, and creates its GitHub
  Release, manifest included, as a prerelease that is never marked latest.

The build host serves it. `just amux pull-nightly FILE` reads the
repository's releases from GitHub, takes the newest that carries a
`nightly.json` (a nightly, or a stable release deployed to nightly with
`just amux deploy <version> --channel nightly`), and writes it to `FILE` only once its signature
is a key the checkout trusts for nightlies, every entry is that release's
file at that release's version, and every file hashes to its entry; when a
check fails, the file served stays the last good one. A systemd timer on
the build host runs it from a checkout of main every fifteen minutes,
writing where amux.sh serves `/releases/nightly.json`:

```ini
# ~/.config/systemd/user/amux-nightly-pull.service
[Unit]
Description=Serve amux's newest nightly manifest

[Service]
Type=oneshot
Environment=GITHUB_REPOSITORY=<owner>/<repository>
WorkingDirectory=<checkout of main>
ExecStartPre=/usr/bin/git pull --ff-only
ExecStart=/usr/bin/env just amux pull-nightly <served folder>/releases/nightly.json

# ~/.config/systemd/user/amux-nightly-pull.timer
[Unit]
Description=Serve amux's newest nightly manifest every fifteen minutes

[Timer]
OnBootSec=5min
OnUnitActiveSec=15min

[Install]
WantedBy=timers.target
```

`systemctl --user enable --now amux-nightly-pull.timer` starts it; `loginctl
enable-linger` keeps it running without a session.

Sending usage counts and reports is a condition of the channel: an
installation on nightly has `telemetry` and `auto_reports` on, and neither
can be turned off while it stays there (`amux config` and every client's
settings refuse; [What amux sends](guide/understand/what-amux-sends.md#nightly-builds)).
Nightlies exist to find what breaks before stable does, which only works
when what breaks is heard about.

### The nightly key

CI signs nightly manifests with a key of their own, never the release key,
which stays on the release Mac behind a prompt. Its seed is a secret of the
repository's `nightly` environment, which only main's runs reach, so a pull
request's workflow cannot read it. Its fingerprint is listed in
`NIGHTLY_KEY_FINGERPRINTS` in [`build/release.bzl`](../build/release.bzl),
and a build trusts it for the nightly channel alone (`release::channel_keys`):
whoever takes the seed can sign a nightly and nothing else, and a machine on
stable never runs it. The release keys sign nightly manifests too, which is
how `just amux deploy <version> --channel nightly` puts a stable release on
nightly.

`just amux release-key generate --file PATH` makes it, as it makes the
release key. The environment holds:

| Secret | What it is |
| --- | --- |
| `NIGHTLY_SEED` | The nightly key's seed, 64 hex digits |
| `MACAPP_PROVISIONING_PROFILE` | The Mac app's Developer ID provisioning profile, base64, made for the certificate below |
| `MACOS_CERTIFICATE_P12` | The Developer ID Application certificate and its private key, exported as `.p12` with its chain, base64 |
| `MACOS_CERTIFICATE_PASSWORD` | The `.p12`'s password |

Notarizing signs in with the phone nightlies' App Store Connect key
([below](#the-phone-nightlies-keys)).

Rotating it is replacing the secret and the fingerprint in one change.
Builds from before the change refuse nightlies signed with the new key, so
machines on nightly wait for a release signed with the release key and
deployed to nightly (`just amux deploy <version> --channel nightly`), which
brings them a build that trusts it.

### Phone nightlies

The same run gives the iPhone app to TestFlight's internal testers and the
Android app to Google Play's internal testing
([`scripts/phone_nightly.py`](../scripts/phone_nightly.py)). The steps are the
releases' own: build, sign, audit, validate, upload. Neither job holds up
amux's nightly, nor the other phone's.

- **Its version** is amux's: nightly 0.10.42 is 0.10.42 on Android and 1.10.42
  on the iPhone, whose app was already 1.0 in the App Store, where a version
  only goes up. When amux itself reaches 1.x it keeps counting its middle
  number (1.20.0 after 0.19.x, never 1.0.0), and every platform is the same
  from then on. **Its build number** is 1000 plus the
  workflow's run number, so it only rises and no commit records it. A nightly
  whose upload already went through can't be uploaded again by re-running the
  job: start a new run.
- **An app that hasn't changed** is not built or uploaded by a scheduled run.
  The plan hashes everything Buck2 would build each app from and compares it
  with what the last uploaded nightly was made from, which that run records
  for 90 days, as long as TestFlight offers a build. A change to docs or
  another platform's app uploads nothing; one to a shared crate uploads both,
  even when the app comes out the same. A run started by hand always uploads.
- **The iPhone app** is linked and signed on GitHub's Mac runner. The
  certificate is imported only once everything is built. The `.ipa` carries
  its symbols to Apple, and the run keeps a copy for 90 days, as long as
  TestFlight offers a build.
- **The Android app** is built and audited on the build host, which never
  holds the upload key, and signed and uploaded from a hosted runner.
- **Testers** get it with no review, from the TestFlight group that has
  automatic distribution on, and from Play's internal testing list.

#### The phone nightlies' keys

Also in the `nightly` environment. The two that reach a store are made for
this alone and can give a build to testers, not release one: App Store
Connect's Developer role uploads builds and submits nothing
([Apple's table](https://developer.apple.com/support/roles/)), and Play's
"Release apps to testing tracks" excludes production
([Google's](https://support.google.com/googleplay/android-developer/answer/9844686)).

| Secret | What it is |
| --- | --- |
| `IOS_CERTIFICATE_P12`, `IOS_CERTIFICATE_PASSWORD` | The Apple Distribution certificate and its private key, as `.p12`, base64, and its password |
| `APPLE_TEAM_ID` | The Team ID |
| `IOS_PROFILE`, `IOS_NOTIFICATIONS_PROFILE` | The `amux App Store` and `amux Notifications App Store` profiles, base64 |
| `APPSTORECONNECT_KEY_ID`, `APPSTORECONNECT_ISSUER_ID`, `APPSTORECONNECT_PRIVATE_KEY` | An App Store Connect team key with the Developer role |
| `GOOGLEPLAY_UPLOAD_KEYSTORE`, `GOOGLEPLAY_KEY_ALIAS`, `GOOGLEPLAY_STORE_PASSWORD`, `GOOGLEPLAY_KEY_PASSWORD` | The Android upload keystore, base64, its alias and passwords |
| `GOOGLEPLAY_SERVICE_ACCOUNT` | The JSON key of a Google service account whose one Play permission, for this app, is releasing to testing tracks |
| `FIREBASE_ANDROID_CONFIG` | Firebase's `google-services.json` |

## The daemon's release feed

A machine running [`amux supervise`](SUPERVISOR.md) finds new builds in a
channel manifest and installs them itself. The format and the checks live in
[`crates/node/src/release.rs`](../crates/node/src/release.rs); which build
to install, when, and when to roll back in
[`crates/supervisor-core`](../crates/supervisor-core/src/lib.rs); the
download and its checks in
[`crates/installer/src/fetch.rs`](../crates/installer/src/fetch.rs), the one
fetch a client's first install and the Mac app's update use too; staging and
file moves in
[`crates/node/src/supervisor/mod.rs`](../crates/node/src/supervisor/mod.rs).

### Channels

There are two channels, `stable` and `nightly`. An install follows `stable`
unless someone chose otherwise (`amux config set channel nightly`, or
Nightly builds in a client's settings): nightly is for people who asked for
builds ahead of stable, and it is never picked by chance
([Nightly builds](#nightly-builds)). Each channel is one manifest at a fixed
address, which the Mac app reads too:

```
<releases_url>/<channel>.json      # releases_url defaults to https://amux.sh/releases
https://amux.sh/releases/stable.json
https://amux.sh/releases/nightly.json
```

`releases_url` in the installation config points an install, or a test, at
another server.

### The manifest

A manifest is JSON: the channel it is for, an optional rollout percentage,
one entry per target triple, and one signature over all of it.

```json
{
  "channel": "stable",
  "rollout": 10,
  "targets": {
    "aarch64-apple-darwin": {
      "version": "0.8.0",
      "url": "https://example.com/amux-macos-arm64",
      "sha256": "<hex SHA-256 of the file at url>",
      "size": 31457280
    }
  },
  "signature": {
    "key": "<base64 ML-DSA-87 public key>",
    "value": "<base64 ML-DSA-87 signature>"
  }
}
```

- A supervisor on the stable channel refuses a manifest whose `channel` is
  `nightly`, however well it is signed: a build deployed to nightly cannot
  be served to stable by whoever holds the manifest's URL.
- A binary looks itself up by the triple it was built for, which
  `crates/release/build.rs` compiles in as `AMUX_TARGET`.
- What a release ships beside a target's binary is an entry of its own,
  keyed `<triple>/<program>`: `x86_64-pc-windows-msvc/amux-launch` is the
  launcher, and `aarch64-apple-darwin/amux-mac` the Mac app's zip, which
  the app downloads to update itself ([DESKTOP_UI](DESKTOP_UI.md)) and no
  supervisor reads. A supervisor that installs the triple's entry downloads and
  verifies the launcher's too when it names the same version (a bad one
  fails the update), and installs it beside the binary in the same swap.
  A build reads only the keys
  it knows, so an older one ignores the launcher's while the signature
  covers it like any other.
- `url` is fetched as-is; the file there is the whole `amux` binary, and
  `size` is its length. The supervisor writes no more than `size` bytes
  of it, and installs it only when its length and hash are the entry's.
- `rollout`, when present and below 100, admits a host when SHA-256 of its
  host id, mod 100, is under the number. A host's place is fixed across every
  rollout and nothing is stored. Publishing at 10, watching, then raising to
  100 is a staged rollout; lowering the number stops further adoption.
- The supervisor installs an entry only if its version is newer than the
  running one, so a manifest cannot move a machine backwards. A bad release
  that has already activated is fixed by publishing a higher version — the
  previous code under a new number when the bad release changed no data
  shape, a forward fix otherwise.
- A nightly promoted to stable keeps its version, so a machine on nightly that
  runs it already has nothing to install when it moves to stable.
- A Mac reads the ARM Linux entry too: it is the amux that goes into the
  sandboxes it holds ([Sandboxes on a Mac](MAC_SANDBOXES.md#amux-in-new-machines)).
- Three kinds of entry are for no machine: the disk image
  (`aarch64-apple-darwin/amux-mac-dmg`) and the install scripts (`install.sh`,
  `install.ps1`). They are named so that the signature covers everything a
  release puts in front of people, which is what promoting it and serving it
  check.

### Signing and verification

The signature is ML-DSA-87 over the whole manifest, as exactly these bytes:
the channel, the rollout (`100` when absent), then for each target in name
order its version, url, hash in lowercase hex, and size:

```
amux manifest
<channel>
<rollout>
<target>
<version>
<url>
<sha256>
<size>
...
```

One signature covers everything the server could otherwise change: which
channel a build is on, how many hosts take it, and what each build is. A
tampered manifest cannot relabel an old signed binary as a newer release,
move a nightly build onto stable, or widen a staged rollout. The
supervisor verifies the manifest before reading anything from it, then
downloads to `amux.staged` beside the installed binary, writing no more
than the entry's size and computing the SHA-256 as it goes, and installs
only if the length and the hash are the entry's. `release::sign` is the
publishing half of that check. A manifest is at most 1 MiB and an
artifact's signed size at most 512 MiB, room for the Mac app's zip, which
the same fetch downloads ([Parameters](PARAMETERS.md)); more is refused
unread.

An ML-DSA-87 public key is 2,592 bytes, so a build names the keys it trusts by
their SHA-256 and the manifest carries the key that signed it. The
fingerprints are compiled into every shipping release build automatically
from `RELEASE_KEY_FINGERPRINTS` and `NIGHTLY_KEY_FINGERPRINTS` in
[`build/release.bzl`](../build/release.bzl) (or from
`AMUX_RELEASE_KEY_FINGERPRINTS` and `AMUX_NIGHTLY_KEY_FINGERPRINTS` under
Cargo), comma-separated, 64 hex digits each. A manifest is accepted when its
key's fingerprint is one of the release keys, or on the nightly channel one
of the nightly keys too, and its signature verifies against that key:

| Build | Keys it trusts |
| --- | --- |
| Shipping release build (`build/release.bzl`) or `AMUX_RELEASE_KEY_FINGERPRINTS` set | Those keys |
| Debug build without it | `TEST_RELEASE_KEY`, whose private half lives in the test suites, and only for a feed on the loopback; from amux.sh or any other host, none |
| Cargo release build without it | None. It restarts its daemon but installs nothing, and `amux update` says so. |

The supervisor tests sign releases with the test key and serve manifests
from a local server
([`crates/node/tests/supervisor.rs`](../crates/node/tests/supervisor.rs),
[`crates/amux/tests/supervise_cli.rs`](../crates/amux/tests/supervise_cli.rs)).

### The release key

The private key is a 32-byte seed, written as 64 hex digits, that the
operator's credential command holds as `amux/release-key`
([Credentials](#credentials)). It is never in this repository, never on
GitHub and never on amux.sh. That is the point of
signing at all: the machines that install a release verify it against a key
compiled into the binary they already run, so the server that hands out
manifests cannot make them install something else. A compromised amux.sh can
serve a stale manifest or none, and nothing worse. A GitHub token stolen
after a deploy can tag and build what it likes and re-upload any asset, and
none of it reaches a machine either: a manifest needs the key, and a swapped
asset fails the hash the key signed.

Unlike the other credentials, this one must make the command ask for the
operator on every read, not once per session: a process running as the
operator, such as a dependency's build script during `just amux deploy`, can
run the command too, and must not get the seed without a prompt someone
answers. A store that unlocks for a while after one prompt does not meet
that; a key held by the machine's secure hardware that asks for each
decryption does.

Before it signs, a deploy checks every file against what was recorded when the
release was made: for a nightly its own manifest, which the nightly key signed,
and for a release cut by hand the digests in the annotated tag `v<version>`,
written before anything was uploaded. Someone who can edit the GitHub Release
and swap a file gets nothing signed. The keys the nightly's manifest is checked
against are main's, not those at the commit its tag names, since whoever can move
the tag could list their own there. A checkout that holds a release's tag refuses
to deploy when GitHub's has moved.

`just amux release-key generate --file PATH` makes a seed from the system's
randomness in a new file only its owner can read, and prints its
fingerprint; it refuses a path that exists. Move the seed into the credential
command as `amux/release-key` and delete the file.

**The backup key.** A second seed, made the same way. It does not stay on
the Mac: it is moved somewhere offline and
the file deleted. Its fingerprint is listed in
`RELEASE_KEY_FINGERPRINTS` beside the release key's, so every binary trusts
it already. If the release key leaks or the Mac is lost, the backup signs the
release that drops the old key and adds a new one
(`just amux deploy VERSION --key-file PATH`), and installed machines take it
without anyone reinstalling.

Both fingerprints are committed in
[`build/release.bzl`](../build/release.bzl). The release tool refuses to cut
or deploy when it lists fewer than two keys, and refuses to sign with a seed
whose fingerprint it does not list, because the binaries would refuse the
result.

Rotating the key without the backup means every installed binary stops
trusting new manifests until it has been replaced by hand with one built
under the new key: publish the last release under the old key with the new
fingerprint compiled in, then switch.

### Deploying a release

```
just amux deploy 0.10.5                    # stable, every machine
just amux deploy 0.10.5 --channel nightly  # the nightly channel
just amux deploy 0.10.5 --rollout 10       # stable, a tenth of the machines; later --rollout 100
```

The recipe runs from a fresh clone of main
([`scripts/from-main`](../scripts/from-main)), never the checkout it is typed in:
what handles the release key is code that has landed, in a folder nothing else has
written to.

The deploy [promotes](#amux-and-the-mac-app) the version if it is so far only a
nightly. It downloads every file the manifest will name and refuses any that is
not what was recorded, takes the install scripts from the release's commit, signs
the manifest with the operator's seed (or the backup's, with `--key-file PATH`),
and checks the signature against the keys that commit trusts. It uploads the
scripts and then `<channel>.json` to the release. Then it waits for amux.sh to
serve exactly that manifest ([What amux.sh serves](#what-amuxsh-serves)) and fails
if it doesn't within twenty minutes, since until then nothing has reached a
machine. So:

- A staged rollout is the same command with a higher `--rollout`, which
  replaces the manifest on the release.
- Every manifest ever deployed stays on the release that carried it. Stable's
  current one is on GitHub's latest release, and nightly's on the newest release
  that carries one.

It needs `git` and `gh` signed in to push a tag and write releases, and the
release key. It needs no Mac and no access to amux.sh.

### Signing the macOS binary

`just amux release` signs `amux-macos-arm64` on the release Mac with the
Developer ID Application certificate in the login keychain, under the hardened
runtime and a secure timestamp, with the stable identifier `sh.amux.cli` and
the entitlement in `crates/mac-vm/hypervisor.plist`, without which macOS runs
no virtual machine for it, before recording its digest in the tag and uploading
it to the GitHub Release.
A nightly is signed the same way in CI, with the same certificate from the
`nightly` environment ([The nightly key](#the-nightly-key)).

What it buys: one code identity across releases, so the privacy grants
macOS keys to it (an agent reading Documents, say) survive updates, and
amux's login item is named for its developer. Updates are trusted through
the release key either way.

The binary is not notarized. Notarization matters only to a file a browser
downloaded and marked as such, and neither the install script nor the
supervisor downloads that way; a binary taken from the release page in a
browser asks for "Open Anyway" once.

The release Mac needs, beside the release key, a Developer ID Application
certificate with its private key in the login keychain. It is chosen by its
type, never by its full name, which carries the Team ID. The first
`codesign` use asks for the key; answer Allow, never Always Allow.

The Mac app is signed with that certificate and a provisioning profile, which
gives it a keychain group no other program is in. The key that locks a person's
secrets is there ([Secrets](SECRETS.md)). Packing stops before it builds when
there is no profile, or one that is not for `sh.amux.desktop` or not for the
certificate that signs. macOS ends an app signed for more than its profile
allows as it starts, so the signed app is started once, to say its version. The
amux binary and the disk image have no entitlements.

To make the profile, at developer.apple.com under **Certificates, Identifiers &
Profiles**: register the App ID `sh.amux.desktop` for macOS, then **Profiles →
+ → Developer ID**, with that App ID and the certificate. A profile names
certificates, so another certificate needs another profile, and the nightly's
secret holds one for the certificate CI signs with.

### What amux.sh serves

A machine reads `https://amux.sh/releases/<channel>.json`. Those are static files
that the host behind amux.sh fetches from GitHub on a timer, each by a recipe run
from a checkout of main, so nobody signs in to that host to deploy:

```sh
just amux pull-nightly <folder>/nightly.json   # the newest release carrying one (Nightly builds)
just amux pull-stable <folder>                 # GitHub's latest release's
```

`pull-stable` writes `stable.json` and the two install scripts it names. It
refuses a manifest no release key signed, one naming files of another release, or
one whose files don't download as their entries say, and then writes nothing, so
the last good one stays. The scripts go in place before the manifest. What it
costs is a wait of up to the timer's interval, which a deploy sits out.

Copying the files over from the release Mac, as deploys once did, was dropped: it
took an administrator's login on the host, and so the Mac that login is kept on.

amux.sh never holds the key and cannot alter a manifest without the signature
failing; the worst it can do is serve a stale one or none, in which case a
supervised machine's hourly check finds nothing and `amux update` reports it.
Someone who can edit GitHub's releases can do as much, by making an older release
the latest. Neither moves a machine backwards.

### Installing

`https://amux.sh/install` is the same arrangement. The scripts are
[`scripts/install/install.sh`](../scripts/install/install.sh) and
[`install.ps1`](../scripts/install/install.ps1); every stable deploy uploads
them beside the manifest, which names them, as the release's commit holds them,
and amux.sh serves the ones the manifest names, answering `/install` with the one for the caller's shell:

```sh
curl -fsSL https://amux.sh/install | sh      # macOS, Linux
irm https://amux.sh/install | iex            # Windows PowerShell
```

A script reads the stable manifest, takes the entry for the machine's target,
downloads the binary the entry names, and installs it to `~/.amux/bin` only
when the download's size and sha256 are the entry's. So the manifest is the
one statement of what a new machine runs, as it is for a running one: a
release that was cut but never deployed to stable is not installed, and a
release pulled from stable stops being installed at once. The rollout
percentage is ignored: it protects machines that already run something, and
a new machine has nothing to protect.

On Windows, `install.ps1` also:

- installs the x64 build on Windows on Arm, which runs it emulated, since
  only x64 ships;
- puts `amux-launch.exe` beside `amux.exe`, from the manifest's
  `<target>/amux-launch` entry, checked by size and sha256 as amux is; a
  launcher that isn't the entry's installs nothing, amux included. A
  manifest naming no launcher of amux's version predates it, and amux is
  installed alone;
- stops a running amux with `amux server stop` first, then moves whatever
  still holds an installed file (an agent runs `amux.exe` too) aside to a
  fresh `amux.exe.old.<n>`, since Windows renames a running program but
  never deletes or replaces one, and deletes such copies left from before
  (only `<program>.old.<n>`: any other name there is the person's). A stop
  that exits nonzero, which Windows PowerShell doesn't throw on, ends the
  script with nothing installed and says the old supervisor may still be
  running;
- puts `~\.amux\bin` first in the user's `Path` (`HKCU\Environment`) once,
  read and written as stored, `%VARIABLES%` as written, and of the kind
  it was: a `REG_EXPAND_SZ` (a new value's kind), whose entries are
  compared expanded, or a `REG_SZ`, whose entries are literal. It then
  broadcasts `WM_SETTINGCHANGE` so what Explorer starts next sees it.
  `AMUX_TEST_ENVIRONMENT_KEY` points it at a test's key instead;
- sets `$ProgressPreference` (Windows PowerShell's progress bar slows a
  download many times over) and TLS 1.2 on PowerShell 5.1.

Each Windows program the release ships carries an application manifest
(`asInvoker`, `supportedOS` Windows 10 and 11, `longPathAware`, UTF-8 as
its `activeCodePage`) and VERSIONINFO with its crate's version, embedded
when it is linked: [`crates/exe-resource`](../crates/exe-resource/src/lib.rs)
writes them as a `.res` file both linkers take as an input, from Cargo's
build script and from Buck2's resource step alike (`windows_resource` in
`build/rust.bzl`), and the CLI's integration tests read them back out of the
built programs. A signature, when releases are signed, goes on after both,
before hashing and attesting.

A script does not check the manifest's signature. It and the manifest come
from the same server, so a check there would trust the server it was
checking; the first install trusts amux.sh over TLS, and every update after
it is verified by the installed binary with the key it was built with.

The scripts parse the manifest by hand, so
[`crates/xtask/tests/install_scripts.rs`](../crates/xtask/tests/install_scripts.rs)
runs them against a manifest the release crate serialized, served from a
loopback stand-in for amux.sh: a change to the manifest's shape that would
break an installer breaks that test first.
