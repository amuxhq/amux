# The README's pictures and the launch film's takes

The images in `images/readme/` are taken from a running amux, not drawn. A
scene of scripted agents runs on a test network of three machines, the
terminal client, the Mac app and the iPhone app are photographed against it,
and the pictures are composed from those shots. Re-run it whenever the clients'
look changes.

## The scene

Ada's small team builds Tally, an invoicing app (`repo/`). Each machine
has a clone: `~/src/tally` on `studio`, the desktop the terminal client
runs on; `~/tally` on `build`, a build server; `~/code/tally` on `laptop`.

| Agent | Kind | Machine | Where it rests |
|---|---|---|---|
| `checkout-redesign` | Claude | studio | Working, after starting two subagents |
| `payment-tests` | Codex | build | Working; started by `checkout-redesign` |
| `copy-pass` | Gemini (Antigravity) | studio | Finished, its report delivered to `checkout-redesign` |
| `flaky-sync-test` | Codex | build | Asking to run `cargo test -p sync --release` |
| `db-migration` | Claude | laptop | Waiting on its plan |
| `api-docs` | Gemini (Antigravity) | laptop | Idle |
| `deps-bump` | Codex | build | Idle |

Every agent plays a script from `scripts/`, run by the fake Claude and Codex
providers, so the scene is the same on every start. The subagents are started
by `checkout-redesign` through amux's own `spawn` tool and play their
machine's script. The scripts pause where a model would think, so the fleet's
ages read as a morning's work; the scene takes about five minutes to come to
rest.

The clones live in your home folder (`~/src/tally`, `~/tally` and
`~/code/tally`), so both clients write them as a person's. Each carries a mark
in its `.git`: the scene refuses to start over a folder there that isn't one
of its clones, and `just scene down` removes only its own.

## Taking the pictures

```sh
just ios build                                          # once, for the phone
wt exec amux/<tree> -- scripts/with iphone -- just scene shots
just compose
```

`just scene shots` starts the scene afresh, waits for every agent to come to
rest, and photographs the terminal client (fleet, a chat and the review
page, dark and light), the Mac app (the same chat and review, and the
waiting request) and, under the simulator lease, the phone (fleet and the
waiting request). Without a lease it leaves out the phone. The shots land in
`~/.local/state/amux-marketing/<tree>/launch/images`.

The Mac app's pictures are its real window on `studio`'s amux, drawn past
the edge of every display, so nothing shows on the desktop and it needs no
permission (`apps/apple/Mac/Scene/Scene.swift`). `just scene mac` takes them
again from a scene already at rest. What to open and how large is `MAC_SHOTS`
in `scene.py`. For Mac pictures use this rather than the Mac storybook, whose
stories are made up to check layouts.

It also photographs checkout-redesign's chat in three other terminals'
colours, from `palettes/`: Gruvbox Dark, Solarized Light and Catppuccin Mocha.
The client takes its palette from each, as it would from yours.

`just compose` redraws the terminal frames at twice the renderer's size, puts
them in windows and the phone screens in a device outline, sets the phone in
front of the Mac app for the README's first picture, and writes the README's
light and dark images. The three themes and the agents' own
interfaces are one image each, for both of GitHub's pages.

It also writes two cards from the dark shots, drawn for their size rather
than cut from the hero: `social.png`, 1280x640, the repository's social
preview (Settings → General → Social preview), and `banner.png`, 1500x500,
an X profile's header, which keeps its words clear of the profile picture
in the bottom-left corner. Both set their words in Instrument Sans, the
launch film's face, from `fonts/` under its Open Font License.

## The App Store's screenshots

```sh
wt exec amux/<tree> -- scripts/with iphone -- just scene store
just store
```

`just scene store` starts the scene afresh and, under the simulator lease,
photographs the phone's screens the App Store frames are made from, dark:
the fleet, flaky-sync-test's request, checkout-redesign's chat with the run
that starts its subagents open, its review page with a comment, the
new-agent sheet and studio's page under Hosts. `just store` composes seven
portrait frames at 1320x2868, the 6.9-inch iPhone's size, into
`~/.local/state/amux-marketing/<tree>/store/`, with `preview.png` to look
them over side by side. `just ios screenshots` uploads them.

All seven are cut from one wide stage with one flight trail in the logo's
colours (`ribbon.py`, which Google Play's frames share), so the trail runs on
from each frame into the next. Search results show the first three, which
hold every colour. Each frame lifts the part that matters out of the phone, larger, so it reads at
the size of a search result. The lock screen on the second frame is drawn,
since a simulator cannot be given permission to show a notification; it is
set in the system's SF Pro, so `just store` runs on a Mac. Headlines share
one size, and the script refuses one too long for a frame.

## Google Play's screenshots, feature graphic and icon

```sh
just android build
just scene android-store
just play-store
```

`just scene android-store` boots the pinned Pixel 9 emulator (`amux-android-1`),
enables SystemUI Demo Mode (`9:41`, full signal and battery), drives the real
Android debug build against the same Tally launch scene, and saves the six
dark-mode screens into `~/.local/state/amux-marketing/<tree>/launch/images/`.
`just play-store` composes the matching seven 9:16 portrait frames (`1260x2240`,
24-bit RGB PNG), `feature-graphic.png` (`1024x500`), `app-icon-512.png`
(`512x512`), and `preview.png` with the frames side by side into
`~/.local/state/amux-marketing/<tree>/play-store/`. `just android screenshots`
uploads the frames and the feature graphic.

## Filming the takes

```sh
wt exec amux/<tree> -- scripts/with iphone -- just scene film
```

`just scene film` films the takes the launch film is cut from, all of them
real UI. It films three terminal panes with `ctl tui record`:

- the fleet, from the start of the scene;
- checkout-redesign's chat, as the agent starts its subagents and hears back;
- the review page, with a comment typed onto a line a key at a time.

It also uses the simulator's screen recording to film the phone opening
flaky-sync-test's request and allowing it. The fleet is filmed at the same
moment, so the film can show the terminal keeping up.

`takes/takes.json` puts every take and every scripted action on the scene's
one clock. The film itself lives in its own repository, `amux-film`.

`just scene up` starts the scene to look at
(`testnet ctl tui watch PANE` from its folder), and `just scene down` stops it
and removes its clones.
