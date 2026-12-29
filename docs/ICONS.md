# Icons

*For anyone adding or changing an icon in the iPhone, Mac or Android app.*

Every icon the apps draw comes from one set, `AmuxIcon`, generated from
`apps/icons/` into Swift (`AmuxWords/AmuxIconData.swift`), Kotlin
(`sh.amux.design.AmuxIconData.kt`) and Rust (`crates/ui-parts/src/icons.rs`). No app draws an SF Symbol or a Material
icon: `just premerge` runs `//:icons-check`, which fails on one, and on
generated code that is out of date.

The set has two parts:

- **Drawn**: amux's own icons, in `apps/icons/drawn.py`. These are the
  things that are amux's: the places (home, devices, sandboxes, secrets, settings),
  new agent, the agent and its states (working, done, needs you, unsent
  message, settled, failed, offline),
  the kinds of device (laptop, desktop, phone, server), send, stop and
  review.
- **Borrowed**: everything else (chevrons, close, copy, files, the steps of
  a transcript) is a [Lucide](https://lucide.dev/icons) icon, copied into
  `apps/icons/lucide/` at the version `icons.py` names. Lucide is under the
  ISC licence; `just icons` copies `apps/icons/lucide/LICENSE` into each app
  beside the fonts' licences. The agent programs' marks are no icons of this
  set, but their notice, `apps/icons/providers/NOTICE.txt`, travels the same
  way.

## Drawing or borrowing

Use an icon the set already has when one means the same thing. A new icon
is drawn when it names a place in the apps, an agent's state, a kind of
device, or one of amux's own actions: anything a person would point at and
call amux's. Everything else is borrowed from Lucide.

Never borrow an icon for something the set draws: a Lucide house for home,
a Lucide bot for an agent. Two styles for one idea is what the set exists
to prevent.

## How a drawn icon looks

Soft, friendly and quietly playful: drawn by someone who enjoyed it, never
a cartoon.

- **Grid.** 24 units, drawn inside the middle 20. One stroke, 1.75 wide,
  with round caps and round joins. Borrowed icons are drawn at the same
  stroke, so they sit with ours.
- **Chubby and round.** Corners are generous: 3 units on small shapes, up
  to 5 on large ones. Shapes are whole and simple: the house is one rounded
  outline with its door cut into it, not a roof on a box. Fewer details
  than you think.
- **One small imbalance.** Where an icon has character to spare, one part
  is a little off: the phone leans against the laptop, the speech bubble
  is tipped, the robot's antenna bends. Never more than one, and never more
  than about 12 degrees.
- **Gaps, not crossings.** Where one shape sits in front of another, the
  one behind stops 1.5 units short of it. Nothing crosses.
- **Outline at rest, solid where you are.** An icon for a place you can be
  on (a tab, a sidebar page) has a solid form, filled in the same ink, which
  the apps draw while you are there. No colour and no duotone, ever.

## Adding one

To borrow:

```sh
just icons borrow NAME      # Lucide's name, from lucide.dev/icons
just icons                  # write the Swift, Kotlin and Rust
```

To draw, add an entry to `ICONS` in `apps/icons/drawn.py`: an `outline`,
and a `solid` form if it is a place. Each is a list of steps on the grid,
drawn in order: stroke a path, fill it, fill and stroke it, or erase along
or inside a path to cut a gap. The file's own comments describe each step
and the helpers for circles, rounded rectangles and tilts. Then run
`just icons`.

Either way, look at it before using it:

```sh
just icons sheet --png      # every icon, in light and dark, at the apps' sizes
```

The sheet lands in `target/icons/`. A new drawn icon should read as one of
the family beside home, agent and needs you at 14 and 18 points.

In the apps the icon is a typed name: `Icon(.needsYou, size: 14)` on the
iPhone, `Icon(AmuxIcon.NeedsYou, contentDescription = null)` on
Android. Pass `solid` for the place you are on.
