# Licensing

amux is source-available under the [Functional Source License](../LICENSE)
(`FSL-1.1-ALv2`). Each version becomes available under Apache 2.0 two years
after publication.

## Building on amux

You're welcome to [build your own client](guide/build/build-a-client.md)
and share it for free. You can also use and modify amux at work, including
building internal tools for your team.

We welcome paid integrations that complement amux. For example, you can sell
an editor extension that lets developers approve commands from their existing
amux sessions.

If you redistribute amux code, including modified copies or derivatives,
keep the copyright notices and include a copy of or a link to the
[licence terms](../LICENSE).

## Commercial competition

The main restriction is using our software to **compete commercially with us**.
For example, selling a rebranded build of amux or using our relay code to
offer a competing paid relay would require a separate licence.

The FSL calls this a *Competing Use*. It applies when you make our software
available to others in a commercial product or service that meets any of
these conditions.

- It replaces amux.
- It replaces another product or service we offered using amux when we
  published the version you're using.
- It offers the same or substantially similar functionality as amux.

The FSL explicitly permits internal use, non-commercial education and research,
and professional services for customers who use amux under its terms.

Planning to sell a product built on amux or unsure where your idea fits?
Email [support@amux.sh](mailto:support@amux.sh) to discuss licensing opportunities.

## Which licence applies to a file

Every file is under `FSL-1.1-ALv2` — the multiplexer, the daemon, the
protocols, the transport, the terminal client, the libraries, the tooling and
the iPhone app alike. The only exception is third-party material vendored
into the repository, which keeps its own licence (see
[What this does not cover](#what-this-does-not-cover)).

Older commits carry the grants they were published with, and those grants
stand: anyone may keep using code from those commits under those terms.

| Commits dated | Licence |
| --- | --- |
| Before 2026-09-13 | MIT |
| 2026-09-13 to 2026-09-21 | MIT or Apache-2.0, at your option, for everything outside the iPhone app's directory; the app under `FSL-1.1-ALv2` |
| From 2026-09-22 | `FSL-1.1-ALv2` for everything |

## When code becomes Apache-2.0

Two years after it is made available, version by version.

The licence's own words are that the future licence is "effective on the
second anniversary of the date we make the Software available", and the FSL's
authors are explicit that publishing includes pushing a commit. This
repository is public, so **the clock starts when a commit is pushed**, not
when a release ships.

Three consequences worth being clear about:

- Nothing needs maintaining. There is no change date to nominate, no table to
  keep, and no renewal. A commit carries its own date, and that date is the
  whole mechanism.
- Components with different release schedules cost nothing extra. Each commit
  dates itself, so no two components need a shared calendar.
- Holding code back does not delay the clock, and shipping late does not start
  it. Pushed is published.

To find code you may use under Apache-2.0, check out any commit older than
two years. Tags are a convenience for finding those points, not part of how
the licence works.

## Contributing

A contribution is licensed to us under the FSL's terms, and converts to
Apache-2.0 on the same two-year clock as the version it lands in.

## Describing amux

amux may not be described as open source: the FSL is not an OSI-approved
licence, and calling it open source would be wrong even though the source is
published. "Source-available" is the accurate phrase, and the two-year
conversion is worth stating alongside it, because it is the part that makes
the restriction temporary.

## What this does not cover

Third-party material vendored into the repository keeps its own licence,
recorded beside it. Fonts, the icons borrowed from Lucide and three protobuf
files are the only such material:

| Files | Licence |
| --- | --- |
| `crates/shot/assets/DejaVuSans.ttf` | [`crates/shot/assets/DejaVu-LICENSE.txt`](../crates/shot/assets/DejaVu-LICENSE.txt) |
| `crates/shot/assets/JetBrainsMono-*.ttf` | SIL Open Font License 1.1, [`crates/shot/assets/OFL.txt`](../crates/shot/assets/OFL.txt) |
| `apps/apple/Packages/AmuxDesign/Sources/AmuxDesign/Resources/Fonts/Geist*.ttf` | SIL Open Font License 1.1, [`OFL-Geist.txt`](../apps/apple/Packages/AmuxDesign/Sources/AmuxDesign/Resources/Fonts/OFL-Geist.txt) beside them |
| `apps/apple/Packages/AmuxDesign/Sources/AmuxDesign/Resources/Fonts/JetBrainsMono*.ttf` | SIL Open Font License 1.1, [`OFL-JetBrainsMono.txt`](../apps/apple/Packages/AmuxDesign/Sources/AmuxDesign/Resources/Fonts/OFL-JetBrainsMono.txt) beside them |
| `apps/apple/Packages/AmuxMacScreens/Sources/AmuxMacScreens/Resources/Fonts/Geist*.ttf` | SIL Open Font License 1.1, [`OFL-Geist.txt`](../apps/apple/Packages/AmuxMacScreens/Sources/AmuxMacScreens/Resources/Fonts/OFL-Geist.txt) beside them |
| `apps/apple/Packages/AmuxMacScreens/Sources/AmuxMacScreens/Resources/Fonts/JetBrainsMono*.ttf` | SIL Open Font License 1.1, [`OFL-JetBrainsMono.txt`](../apps/apple/Packages/AmuxMacScreens/Sources/AmuxMacScreens/Resources/Fonts/OFL-JetBrainsMono.txt) beside them |
| `apps/android/design/src/main/res/font/geist*.ttf` | SIL Open Font License 1.1, [`OFL-Geist.txt`](../apps/android/design/src/main/assets/licenses/OFL-Geist.txt) |
| `apps/android/design/src/main/res/font/jetbrains_mono*.ttf` | SIL Open Font License 1.1, [`OFL-JetBrainsMono.txt`](../apps/android/design/src/main/assets/licenses/OFL-JetBrainsMono.txt) |
| `apps/icons/lucide/*.svg`, and the paths generated from them into `AmuxIconData.swift` and `AmuxIconData.kt` | ISC License, [`apps/icons/lucide/LICENSE`](../apps/icons/lucide/LICENSE), copied into each app beside the fonts' licences |
| `proto/google/rpc/*.proto`, and the Rust generated from them in `crates/wire/src/generated/google.rpc.rs` | Apache License 2.0, in each file's header; where they come from is in [`proto/google/README.md`](../proto/google/README.md) |

Dependencies fetched by Cargo, Swift Package Manager or other tools are not
part of the repository and carry their own licences.

Trademarks are not licensed. The FSL says so explicitly.
