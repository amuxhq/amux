"""amux's own icons: the ones that name something of amux's (a place, an
agent and its states, a kind of device, send, review). How they are drawn,
and when an icon is drawn here rather than borrowed from Lucide, is in
docs/ICONS.md. `just icons` regenerates the apps' code from this file, and
`just icons sheet --png` draws every icon to check a new one against.

Every icon is on a 24-unit grid, drawn with a 1.75 stroke, round caps and
round joins. Each is a list of operations, drawn in order:

  ("s", d)       stroke the path
  ("f", d)       fill the path
  ("sf", d)      fill and stroke it: a solid shape the size of its outline
  ("k", d, w)    erase along the path at width w, so a shape behind another
                 stops short of it
  ("kf", d)      erase the path's area

An icon has an "outline", and a "solid" form when it stands for a place you
can be on (a tab, a sidebar page): that one is drawn filled while you are
there. Paths are SVG path data in absolute commands; the helpers below make
the common shapes.
"""

import math
import re

W = 1.75
# An erase that leaves 1.5 units of air either side of a stroke.
GAP = W + 3


def circle(cx, cy, r):
    return f"M{cx - r} {cy}A{r} {r} 0 1 0 {cx + r} {cy}A{r} {r} 0 1 0 {cx - r} {cy}Z"


def rrect(x, y, w, h, r):
    return (
        f"M{x + r} {y}H{x + w - r}A{r} {r} 0 0 1 {x + w} {y + r}V{y + h - r}"
        f"A{r} {r} 0 0 1 {x + w - r} {y + h}H{x + r}A{r} {r} 0 0 1 {x} {y + h - r}"
        f"V{y + r}A{r} {r} 0 0 1 {x + r} {y}Z"
    )


def rot(d, deg, cx=12, cy=12):
    """`d` (absolute M L H V A C Z only) turned `deg` degrees clockwise about
    (cx, cy). Circular arcs stay arcs, so only their ends move."""
    c, s = math.cos(math.radians(deg)), math.sin(math.radians(deg))

    def p(x, y):
        x, y = x - cx, y - cy
        return f"{cx + x * c - y * s:.3f} {cy + x * s + y * c:.3f}"

    toks = re.findall(r"[MLHVACZ]|-?\d*\.?\d+", d)
    out, i, cur, cmd = [], 0, (0.0, 0.0), None
    while i < len(toks):
        t = toks[i]
        if t.isalpha():
            cmd = t
            i += 1
            if cmd == "Z":
                out.append("Z")
            continue

        def n(k):
            return float(toks[i + k])

        if cmd in "ML":
            cur = (n(0), n(1))
            out.append(f"{cmd}{p(*cur)}")
            i += 2
        elif cmd == "H":
            cur = (n(0), cur[1])
            out.append(f"L{p(*cur)}")
            i += 1
        elif cmd == "V":
            cur = (cur[0], n(0))
            out.append(f"L{p(*cur)}")
            i += 1
        elif cmd == "A":
            cur = (n(5), n(6))
            out.append(f"A{toks[i]} {toks[i + 1]} {toks[i + 2]} {toks[i + 3]} {toks[i + 4]} {p(*cur)}")
            i += 7
        elif cmd == "C":
            pts = [p(n(0), n(1)), p(n(2), n(3)), p(n(4), n(5))]
            cur = (n(4), n(5))
            out.append("C" + " ".join(pts))
            i += 6
    return "".join(out)


# The house: one chubby outline whose door is a notch in it, so filling it
# leaves the door open.
def house(door, spring):
    """The house, its door `door` wide and round-topped, its sides rising
    to `spring` before the arch."""
    left, right, r = 12 - door / 2, 12 + door / 2, door / 2
    return (
        f"M{left} 20.5H6.75A2.75 2.75 0 0 1 4 17.75V11.2A2.75 2.75 0 0 1 5.05 9.05L10.3 4.85"
        "A2.75 2.75 0 0 1 13.7 4.85L18.95 9.05A2.75 2.75 0 0 1 20 11.2V17.75A2.75 2.75 0 0 1 17.25 20.5"
        f"H{right}V{spring}A{r} {r} 0 0 0 {left} {spring}Z"
    )


HOUSE = house(4, 17)
# Filled, the stroke closes on the door from both sides and leaves a slit:
# the solid house's door is cut wider to read the same width as the
# outline's.
HOUSE_SOLID = house(5.75, 17.5)

SCREEN = rrect(3, 4.5, 14.5, 10.5, 3)
PHONE_SMALL = rot(rrect(14.75, 8.75, 6.5, 11.5, 2.25), 12, 18, 14.5)

BUBBLE_TILT = -7
BUBBLE = rot(
    "M8 4H16A5 5 0 0 1 21 9V12A5 5 0 0 1 16 17H11.5L7.25 20.25V16.9A5 5 0 0 1 3 12V9A5 5 0 0 1 8 4Z",
    BUBBLE_TILT,
)
BANG = rot("M12 7.75V10.5", BUBBLE_TILT)
BANG_DOT = rot(circle(12, 13.4, 1.2), BUBBLE_TILT)

HEAD = rrect(3.75, 8.25, 16.5, 12, 5)
ANTENNA = "M12 8.25L13.4 5.6"
EYES = circle(9.25, 14, 1.3) + circle(14.75, 14, 1.3)

CLOUD = (
    "M7.5 19H16.75A4 4 0 0 0 17.4 11.05A6 6 0 0 0 6.05 12.1A3.5 3.5 0 0 0 7.5 19Z"
)

PAGE = rrect(5, 3, 14, 18, 3.5)

# Three bars of no particular trend: rising ones read as signal strength.
BARS = rrect(3.5, 12.25, 3.5, 7.75, 1.75) + rrect(10.25, 4, 3.5, 16, 1.75) + rrect(17, 8.75, 3.5, 11.25, 1.75)

def rounded(corners, r):
    """The polygon with these corners, clockwise, each rounded by `r`."""
    out = ""
    for i, at in enumerate(corners):
        ways = [corners[i - 1], corners[(i + 1) % len(corners)]]
        far = [math.dist(at, to) for to in ways]
        (ux, uy), (vx, vy) = (
            ((to[0] - at[0]) / d, (to[1] - at[1]) / d) for to, d in zip(ways, far)
        )
        cut = r / math.tan(math.acos(ux * vx + uy * vy) / 2)
        out += f"{'L' if out else 'M'}{at[0] + ux * cut:.3f} {at[1] + uy * cut:.3f}"
        out += f"A{r} {r} 0 0 1 {at[0] + vx * cut:.3f} {at[1] + vy * cut:.3f}"
    return out + "Z"


def cube(r, tip, half, top, shoulder, middle=12.1):
    """A cube seen from above one edge, tipped `tip` degrees: its outline, and
    the three edges that meet at `middle` and end where the outline is. It is
    `half` as wide and `top` as tall either way, its side corners `shoulder`
    from the middle."""
    hull = rounded(
        [
            (12, 12 - top),
            (12 + half, 12 - shoulder),
            (12 + half, 12 + shoulder),
            (12, 12 + top),
            (12 - half, 12 + shoulder),
            (12 - half, 12 - shoulder),
        ],
        r,
    )
    # How far a rounded corner lies inside the sharp one.
    inside = r * (1 / math.sin(math.radians(60)) - 1)
    along = inside / math.hypot(half, shoulder)
    side, up = half - half * along, shoulder - shoulder * along
    edges = (
        f"M{12 + side:.3f} {12 - up:.3f}L12 {middle}L{12 - side:.3f} {12 - up:.3f}"
        f"M12 {middle}L12 {12 + top - inside:.3f}"
    )
    return rot(hull, tip), rot(edges, tip)


KEYHOLE = "M12 12.6V16"

CUBE, CUBE_EDGES = cube(4, 0, 8.25, 9.3, 4.7)

ICONS = {
    # Where you are: the rail and the tab bar.
    "home": {
        "outline": [("s", HOUSE)],
        "solid": [("sf", HOUSE_SOLID)],
    },
    "devices": {
        "outline": [
            ("s", SCREEN),
            ("s", "M1.75 18.25H14"),
            ("kf", PHONE_SMALL),
            ("k", PHONE_SMALL, GAP),
            ("s", PHONE_SMALL),
        ],
        "solid": [
            ("sf", SCREEN),
            ("s", "M1.75 18.25H14"),
            ("kf", PHONE_SMALL),
            ("k", PHONE_SMALL, GAP),
            ("sf", PHONE_SMALL),
        ],
    },
    # Filled, its three faces part along the edges between them.
    "sandbox": {
        "outline": [("s", CUBE), ("s", CUBE_EDGES)],
        "solid": [("sf", CUBE), ("k", CUBE_EDGES, W)],
    },
    "usage": {
        "outline": [("s", BARS)],
        "solid": [("sf", BARS)],
    },
    # A lock's face and not a key: a key stands for one secret, and this for
    # where they are kept.
    "secrets": {
        "outline": [("s", rrect(3.75, 3.75, 16.5, 16.5, 5)), ("s", circle(12, 10.4, 1.9)), ("s", KEYHOLE)],
        "solid": [
            ("sf", rrect(3.75, 3.75, 16.5, 16.5, 5)),
            ("kf", circle(12, 10.4, 2.2)),
            ("k", KEYHOLE, 2.3),
        ],
    },
    "settings": {
        "outline": [
            ("s", "M4 8H5.5M13.5 8H20"),
            ("s", circle(9.5, 8, 2.75)),
            ("s", "M4 16H10.5M18.5 16H20"),
            ("s", circle(14.5, 16, 2.75)),
        ],
        "solid": [
            ("s", "M4 8H5.5M13.5 8H20"),
            ("sf", circle(9.5, 8, 2.75)),
            ("s", "M4 16H10.5M18.5 16H20"),
            ("sf", circle(14.5, 16, 2.75)),
        ],
    },
    "new-agent": {
        "outline": [
            ("s", "M11 4.25H8.5A4.25 4.25 0 0 0 4.25 8.5V15.5A4.25 4.25 0 0 0 8.5 19.75"
                  "H15.5A4.25 4.25 0 0 0 19.75 15.5V13"),
            ("s", "M17.4 3.85A2.1 2.1 0 0 1 20.15 6.6L12.9 13.85L9.5 14.5L10.15 11.1Z"),
        ],
    },
    # Agents and what they are doing.
    "agent": {
        "outline": [
            ("s", HEAD),
            ("s", ANTENNA),
            ("f", circle(14.2, 4.1, 1.45)),
            ("f", EYES),
        ],
        "solid": [
            ("sf", HEAD),
            ("s", ANTENNA),
            ("f", circle(14.2, 4.1, 1.45)),
            ("kf", EYES),
        ],
    },
    "working": {
        "outline": [
            ("f", circle(5.6, 12, 1.75)),
            ("f", circle(12, 12, 1.75)),
            ("f", circle(18.4, 12, 1.75)),
        ],
    },
    # Finished, and not looked at yet.
    "done": {"outline": [("s", "M5 12.75L10 17.5L19.25 7")]},
    "needs-you": {
        "outline": [("s", BUBBLE), ("s", BANG), ("f", BANG_DOT)],
        "solid": [("sf", BUBBLE), ("k", BANG, W), ("kf", BANG_DOT)],
    },
    "settled": {
        "outline": [
            ("s", "M19.36 7.75A8.5 8.5 0 1 1 16.25 4.64"),
            ("s", "M7.75 11.75L10.75 14.75L20.5 5"),
        ],
    },
    # Something written to it and never sent: a scribbled word and the caret
    # still after it.
    "draft": {
        "outline": [
            ("s", "M3 13.75C4 10.25 6.25 9.75 7.25 12C8.25 14.25 10.5 14 11.75 10.75"),
            ("s", "M15 4.5A3 3 0 0 1 18 7.5V16.5A3 3 0 0 1 15 19.5"),
            ("s", "M21 4.5A3 3 0 0 0 18 7.5M18 16.5A3 3 0 0 0 21 19.5"),
        ],
    },
    "failed": {
        "outline": [
            ("s", circle(12, 12, 8.5)),
            ("s", "M12 7.75V12.25"),
            ("f", circle(12, 15.6, 1.2)),
        ],
    },
    "offline": {
        "outline": [
            ("s", CLOUD),
            ("k", "M3.5 3.5L20.5 20.5", GAP),
            ("s", "M3.5 3.5L20.5 20.5"),
        ],
    },
    # Kinds of device.
    "laptop": {
        "outline": [("s", rrect(4, 5, 16, 11, 3)), ("s", "M2.5 19.25H21.5")],
        "solid": [("sf", rrect(4, 5, 16, 11, 3)), ("s", "M2.5 19.25H21.5")],
    },
    "phone": {
        "outline": [("s", rrect(6.5, 2.75, 11, 18.5, 3.5)), ("s", "M11 17.5H13")],
        "solid": [("sf", rrect(6.5, 2.75, 11, 18.5, 3.5)), ("k", "M11 17.5H13", W)],
    },
    "desktop": {
        "outline": [("s", rrect(3, 3.5, 18, 13, 3)), ("s", "M12 16.5V20.25M8 20.25H16")],
        "solid": [("sf", rrect(3, 3.5, 18, 13, 3)), ("s", "M12 16.5V20.25M8 20.25H16")],
    },
    "server": {
        "outline": [
            ("s", rrect(3.5, 3.5, 17, 7.5, 3)),
            ("s", rrect(3.5, 13, 17, 7.5, 3)),
            ("f", circle(7.75, 7.25, 1.15)),
            ("f", circle(7.75, 16.75, 1.15)),
        ],
    },
    # Doing things.
    "send": {
        "outline": [
            ("s", "M12 19V5.75"),
            ("s", "M6.5 11.25L12 5.75L17.5 11.25"),
        ],
    },
    # Stopping what is running: always a solid square, as a media stop is.
    "stop": {
        "outline": [("sf", rrect(7, 7, 10, 10, 2.5))],
    },
    "review": {
        "outline": [
            ("s", PAGE),
            ("s", "M12 6.75V11.75M9.5 9.25H14.5"),
            ("s", "M9.5 15.75H14.5"),
        ],
    },
}
