"""The logo's flight trail, as the stores' graphics draw it.

A store's seven frames share one trail, drawn across all of them at once, so
it runs on from each frame into the next however many are on screen.
"""

from __future__ import annotations

from io import BytesIO
import math

from PIL import Image, ImageFilter
import resvg_py

# The logo's colours, blue to amber.
COLOURS = [(44, 135, 255), (151, 71, 255), (255, 115, 116), (255, 173, 96)]
# Out through the logo's colours and back: the first three frames, which a
# search result shows, hold them all.
THERE_AND_BACK = COLOURS + COLOURS[-2::-1]
# The trail through seven frames: across in frames, down in frame heights. It
# crosses from one frame to the next between the phones, clear of the
# headlines above them and of the parts lifted out of the phones.
ROUTE = [
    (-0.10, 0.87), (0.40, 0.68), (1.00, 0.575), (1.55, 0.74), (2.00, 0.56), (2.50, 0.40), (3.00, 0.375),
    (3.50, 0.52), (4.00, 0.70), (4.50, 0.66), (5.00, 0.46), (5.50, 0.50), (6.00, 0.71), (6.50, 0.62), (7.10, 0.36),
]


def through_frames(width: int, height: int) -> list[tuple[float, float]]:
    """The seven frames' route, for frames of this size laid side by side."""
    return [(x * width, y * height) for x, y in ROUTE]


def trail(canvas: Image.Image, points: list[tuple[float, float]], width: float,
          colours: list[tuple[int, int, int]] = COLOURS, body: float = 1.0) -> None:
    """A ribbon through `points` (a Catmull-Rom curve) over a soft glow,
    tapering at both ends and coloured along its way. It is at its full width
    only halfway along; a `body` above 1 brings it there that much sooner and
    holds it, for a long one. Drawn as a vector, so its edges stay smooth."""
    path: list[tuple[float, float]] = []
    steps = 120
    for i in range(len(points) - 1):
        p0 = points[max(i - 1, 0)]
        p1, p2 = points[i], points[i + 1]
        p3 = points[min(i + 2, len(points) - 1)]
        for s in range(steps):
            t = s / steps
            path.append(tuple(
                0.5 * (2 * b + (-a + c) * t + (2 * a - 5 * b + 4 * c - d) * t * t + (-a + 3 * b - 3 * c + d) * t ** 3)
                for a, b, c, d in zip(p0, p1, p2, p3)))
    path.append(points[-1])

    # Measured along its length, so the taper is even.
    lengths = [0.0]
    for (x0, y0), (x1, y1) in zip(path, path[1:]):
        lengths.append(lengths[-1] + math.hypot(x1 - x0, y1 - y0))
    left, right = [], []
    for i, (x, y) in enumerate(path):
        (xa, ya), (xb, yb) = path[max(i - 1, 0)], path[min(i + 1, len(path) - 1)]
        dx, dy = xb - xa, yb - ya
        size = math.hypot(dx, dy) or 1.0
        swell = min(1.0, body * math.sin(math.pi * lengths[i] / lengths[-1]))
        r = width / 2 * (0.25 + 0.75 * swell)
        left.append((x - dy / size * r, y + dx / size * r))
        right.append((x + dy / size * r, y - dx / size * r))

    d = "M " + " L ".join(f"{x:.2f} {y:.2f}" for x, y in left + right[::-1]) + " Z"
    stops = "".join(
        f'<stop offset="{i * 100 / (len(colours) - 1):.2f}%" stop-color="rgb({r},{g},{b})"/>'
        for i, (r, g, b) in enumerate(colours))
    (x1, y1), (x2, y2) = path[0], path[-1]
    w, h = canvas.size
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs>'
           f'<linearGradient id="g" gradientUnits="userSpaceOnUse" x1="{x1:.2f}" y1="{y1:.2f}" '
           f'x2="{x2:.2f}" y2="{y2:.2f}">{stops}</linearGradient></defs><path d="{d}" fill="url(#g)"/></svg>')
    layer = Image.open(BytesIO(resvg_py.svg_to_bytes(svg_string=svg, width=w, height=h))).convert("RGBA")
    glow = layer.filter(ImageFilter.GaussianBlur(max(18, round(width))))
    glow.putalpha(glow.getchannel("A").point(lambda a: a * 3 // 5))
    canvas.alpha_composite(glow)
    canvas.alpha_composite(layer)
