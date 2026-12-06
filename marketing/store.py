# /// script
# requires-python = ">=3.11"
# dependencies = ["pillow==11.3.0", "fonttools==4.59.0", "resvg-py==0.2.6"]
# ///
"""Compose the App Store's screenshots from the scene's phone shots.

Seven portrait frames at 1320x2868, the 6.9-inch iPhone's size, which the
App Store shrinks for every smaller phone. All seven are cut from one wide
stage with one flight trail, so they read as a single picture wherever they
sit side by side: search results show the first three. Each frame puts the phone's
real screen in a device outline and lifts the one part that matters out of
it, larger, so it still reads at the size of a search result.

    uv run marketing/store.py [SHOTS_FOLDER]

The words are the film's Instrument Sans; the drawn lock screen uses the
system's SF Pro, so this runs on a Mac.
"""

from __future__ import annotations

import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont

sys.path.insert(0, str(Path(__file__).resolve().parent))
from compose import INK, MUTED, ROOT, SHOTS, STAGE, fleet_window, phone, rounded, sans  # noqa: E402
from ribbon import THERE_AND_BACK, through_frames, trail  # noqa: E402

OUT = Path.home() / ".local/state/amux-marketing" / ROOT.name / "store"
W, H = 1320, 2868
# The phone's height on a frame; the device outline is the screenshot's
# 1206x2622 plus its bezel, so this shrinks it once to about 0.73.
PHONE_H = 1900
PHONE_TOP = 840
# A lifted part is drawn this much larger than it is inside the phone.
LIFT = 1.32
SF = "/System/Library/Fonts/SFNS.ttf"
# The fleet's rows lifted on the first frame: checkout-redesign and the
# subagent at work for it, on studio and build.
FLEET_LIFT = (24, 1166, 1182, 1674)
# The request card, opened from the notification.
# The two subagents checkout-redesign started, on build in Codex and here
# in Gemini.
CHAT_LIFT = (36, 1313, 1176, 1582)
# Frames 4 to 6: the comment on the review page, where the new agent runs,
# and what a paired machine's page says about the connection.
REVIEW_LIFT = (0, 953, 1206, 1338)
NEW_LIFT = (24, 512, 1182, 1186)
HOST_LIFT = (24, 1311, 1182, 1505)
ASK_LIFT = (37, 1660, 1169, 2485)


def sf(size: int, weight: int) -> ImageFont.FreeTypeFont:
    font = ImageFont.truetype(SF, size)
    font.set_variation_by_axes([100, min(max(size / 3, 17), 96), 400, weight])
    return font


def shot(shots: Path, name: str) -> Image.Image:
    return Image.open(shots / f"phone-{name}-dark.png").convert("RGBA")


def device(screen: Image.Image) -> tuple[Image.Image, float]:
    """The screen in its outline at the frame's phone height, and the scale
    from the screen's pixels to the frame's."""
    framed = phone(screen, "dark")
    scale = PHONE_H / framed.height
    framed = framed.resize((round(framed.width * scale), PHONE_H), Image.LANCZOS)
    return framed.filter(ImageFilter.UnsharpMask(radius=0.8, percent=50, threshold=0)), scale


def lifted(screen: Image.Image, box: tuple[int, int, int, int], scale: float, radius: int = 54,
           lift: float = LIFT) -> Image.Image:
    """A part of the screen, cut at `box` in the screen's pixels, drawn
    `lift` times larger than the phone shows it, with a hairline edge."""
    part = screen.crop(box)
    size = scale * lift
    part = part.resize((round(part.width * size), round(part.height * size)), Image.LANCZOS)
    part = rounded(part.convert("RGB"), round(radius * size))
    ImageDraw.Draw(part).rounded_rectangle(
        [0, 0, part.width - 1, part.height - 1], round(radius * size), outline=(255, 255, 255, 40), width=2)
    return part


def lay(canvas: Image.Image, layer: Image.Image, at: tuple[int, int], depth: int = 40) -> None:
    shadow = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    shadow.paste((0, 0, 0, 230), (at[0], at[1] + depth), layer.getchannel("A"))
    canvas.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(depth * 1.4)))
    canvas.alpha_composite(layer, at)


def ground(width: int, glows: list[tuple[int, int, int, tuple]]) -> Image.Image:
    canvas = Image.new("RGBA", (width, H), STAGE + (255,))
    light = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    draw = ImageDraw.Draw(light)
    for x, y, r, colour in glows:
        draw.ellipse([x - r, y - r, x + r, y + r], fill=colour)
    canvas.alpha_composite(light.filter(ImageFilter.GaussianBlur(260)))
    return canvas


def headline(canvas: Image.Image, lines: list[str], sub: str | list[str] | None) -> None:
    draw = ImageDraw.Draw(canvas)
    # One size for every frame, so the set reads as one voice; a headline
    # is written short enough to fit it.
    font = sans(110, 640)
    for line in lines:
        assert draw.textlength(line, font=font) <= W - 140, f"too long for a frame: {line!r}"
    y = 330
    for line in lines:
        draw.text((W // 2, y), line, font=font, fill=INK, anchor="ms")
        y += 122
    for i, words in enumerate([sub] if isinstance(sub, str) else sub or []):
        draw.text((W // 2, y + 14 + i * 64), words, font=sans(52, 470), fill=MUTED, anchor="ms")


def lock_screen(size: tuple[int, int], status: Image.Image) -> Image.Image:
    """A lock screen with amux's notification: drawn, since a simulator
    cannot be given permission to show one, in the system's own type."""
    width, height = size
    screen = Image.new("RGBA", size, (10, 12, 20, 255))
    light = Image.new("RGBA", size, (0, 0, 0, 0))
    draw = ImageDraw.Draw(light)
    draw.ellipse([-500, 1300, 1100, 2900], fill=(44, 135, 255, 120))
    draw.ellipse([300, 1700, 1700, 3100], fill=(151, 71, 255, 110))
    draw.ellipse([700, 2100, 1700, 3100], fill=(255, 115, 116, 70))
    screen.alpha_composite(light.filter(ImageFilter.GaussianBlur(300)))
    # The status bar's right half is the phone's own, from a real shot, kept
    # where it is lighter than the ground: its signal, Wi-Fi and battery.
    bar = status.crop((700, 0, width, 160)).convert("L")
    ink = status.crop((700, 0, width, 160))
    screen.paste(ink, (700, 0), bar.point(lambda v: min(255, v * 2)))
    draw = ImageDraw.Draw(screen)
    draw.text((width // 2, 330), "Sunday 25 October", font=sf(66, 560), fill=(235, 238, 245), anchor="ms")
    draw.text((width // 2, 640), "9:41", font=sf(330, 700), fill=(240, 243, 250), anchor="ms")
    # The notification.
    left, top, right = 40, 900, width - 40
    bottom = top + 300
    card = Image.new("RGBA", size, (0, 0, 0, 0))
    ImageDraw.Draw(card).rounded_rectangle([left, top, right, bottom], 72, fill=(60, 62, 74, 200))
    screen.alpha_composite(card)
    icon = Image.open(ROOT / "apps/apple/Amux/Assets.xcassets/AppIcon.appiconset/AppIcon.png").convert("RGBA")
    icon = rounded(icon.resize((126, 126), Image.LANCZOS).convert("RGB"), 30)
    screen.alpha_composite(icon, (left + 40, top + 87))
    text_x = left + 40 + 126 + 36
    draw.text((text_x, top + 118), "flaky-sync-test", font=sf(46, 650), fill=(250, 250, 252), anchor="ls")
    draw.text((right - 44, top + 118), "now", font=sf(40, 450), fill=(200, 202, 212), anchor="rs")
    draw.text((text_x, top + 178), "Wants to run", font=sf(46, 430), fill=(240, 240, 245), anchor="ls")
    draw.text((text_x, top + 236), "cargo test -p sync --release", font=sf(46, 430), fill=(240, 240, 245), anchor="ls")
    # The flashlight and camera.
    for cx in (190, width - 190):
        draw.ellipse([cx - 76, 2420 - 76, cx + 76, 2420 + 76], fill=(40, 42, 50, 255))
    draw.rounded_rectangle([width // 2 - 200, 2582, width // 2 + 200, 2596], 7, fill=(240, 240, 245))
    return screen


def held(canvas: Image.Image, screen: Image.Image, lift: tuple[int, int, int, int] | None = None,
         lift_from: Image.Image | None = None, radius: int = 54, nudge: tuple[int, int] = (0, 0),
         larger: float = LIFT) -> None:
    """The phone showing `screen`, centred on the frame, and the part of `lift_from` (the same screen unless another is named) at `lift`
    grown out of where it sits on the phone, kept inside the frame."""
    framed, scale = device(screen)
    x = (W - framed.width) // 2
    lay(canvas, framed, (x, PHONE_TOP))
    if lift is None:
        return
    part = lifted(lift_from or screen, lift, scale, radius, larger)
    # The screen sits inside the outline's bezel, which `phone` draws 40
    # pixels wide before the outline is shrunk.
    cx = x + (40 + (lift[0] + lift[2]) / 2) * scale
    cy = PHONE_TOP + (40 + (lift[1] + lift[3]) / 2) * scale
    left = round(cx - part.width / 2) + nudge[0]
    left = min(max(left, 48), W - 48 - part.width)
    lay(canvas, part, (left, round(cy - part.height / 2) + nudge[1]))


def stages() -> list[Image.Image]:
    """The seven frames' grounds: one wide stage under one trail, cut up."""
    blue, violet, coral = (44, 135, 255), (151, 71, 255), (255, 115, 116)
    canvas = ground(7 * W, [
        (300, 2300, 700, blue + (70,)),
        (W + 700, 1500, 800, violet + (60,)),
        (2 * W + 900, 900, 800, coral + (55,)),
        (3 * W + 900, 1500, 800, coral + (45,)),
        (4 * W + 700, 1900, 800, violet + (50,)),
        (5 * W + 600, 1500, 800, violet + (55,)),
        (6 * W + 700, 1700, 900, blue + (60,)),
    ])
    trail(canvas, through_frames(W, H), 74, THERE_AND_BACK, body=3)
    return [canvas.crop((i * W, 0, (i + 1) * W, H)) for i in range(7)]


def install(canvas: Image.Image, shots: Path) -> None:
    """The last frame: amux runs on your computer, and the phone is its
    client. The terminal app's fleet behind the phone's, and the one line
    that installs it."""
    headline(canvas, ["Set up with", "one command."], "Free to start. Runs on Mac and Linux.")
    draw = ImageDraw.Draw(canvas)
    command = "curl -fsSL https://amux.sh/install | sh"
    mono = ImageFont.truetype(str(ROOT / "crates/shot/assets/JetBrainsMono-Regular.ttf"), 40)
    width = draw.textlength(command, font=mono)
    pill = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    ImageDraw.Draw(pill).rounded_rectangle([W // 2 - width / 2 - 44, 720, W // 2 + width / 2 + 44, 820], 26,
                                           fill=(255, 255, 255, 14), outline=(255, 255, 255, 34), width=2)
    canvas.alpha_composite(pill)
    draw.text((W // 2, 784), command, font=mono, fill=(223, 227, 232), anchor="ms")
    terminal = fleet_window(shots, 64, 23)
    width = W - 120
    terminal = terminal.resize((width, round(terminal.height * width / terminal.width)), Image.LANCZOS)
    lay(canvas, terminal, (60, 960))
    framed, _ = device(shot(shots, "fleet"))
    framed = framed.resize((framed.width * 3 // 4, framed.height * 3 // 4), Image.LANCZOS)
    lay(canvas, framed, (W - framed.width - 70, 1300))


def main(arguments: list[str]) -> int:
    shots = Path(arguments[0]) if arguments else SHOTS
    OUT.mkdir(parents=True, exist_ok=True)
    frames = stages()
    fleet, ask, chat = (shot(shots, name) for name in ("fleet", "ask", "chat"))
    # 1: every agent on every machine.
    held(frames[0], fleet, FLEET_LIFT, radius=44)
    headline(frames[0], ["Every agent.", "Every machine."], "Claude, Codex and Gemini, in your pocket.")
    # 2: never leave an agent waiting, from the lock screen to the request.
    held(frames[1], lock_screen(fleet.size, fleet), ASK_LIFT, lift_from=ask, nudge=(0, 150))
    headline(frames[1], ["Never leave an", "agent waiting."], None)
    # 3: Claude and Codex, working together. Two short rows: lifted further
    # than the others, so they read at the size of a search result.
    held(frames[2], chat, CHAT_LIFT, radius=36, larger=1.5)
    headline(frames[2], ["One team: Claude,", "Codex and Gemini."], None)
    held(frames[3], shot(shots, "review"), REVIEW_LIFT, radius=36)
    headline(frames[3], ["Spot the bug.", "Send it back."], ["Comment on any line.", "Your agent takes it from there."])
    held(frames[4], shot(shots, "new"), NEW_LIFT, radius=36)
    headline(frames[4], ["Away from your desk?", "Start anyway."], "Any machine, any folder, any model.")
    held(frames[5], shot(shots, "host"), HOST_LIFT, radius=36)
    headline(frames[5], ["We can’t read", "your code."], ["End-to-end encrypted between", "your phone and your machines."])
    install(frames[6], shots)
    frames = [frame.convert("RGB") for frame in frames]
    for i, frame in enumerate(frames, 1):
        frame.save(OUT / f"{i}.png", optimize=True)
        print(f"store: {OUT / f'{i}.png'}")
    strip = Image.new("RGB", (7 * W + 6 * 60, H), (255, 255, 255))
    for i, frame in enumerate(frames):
        strip.paste(frame, (i * (W + 60), 0))
    strip.resize((strip.width // 4, strip.height // 4), Image.LANCZOS).save(OUT / "preview.png")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
