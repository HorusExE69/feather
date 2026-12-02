"""Draw Feather's icon: a stylized green feather on a plum tile.

Usage: python3 tools/gen-icon.py   (writes crates/feather/assets/icon/)

feather.png (512 px, for the desktop file) and feather-64.rgba (64x64 raw
RGBA, built into the binary as the window icon).
"""
import math
from PIL import Image, ImageDraw, ImageFilter

S = 1024  # drawn large, then scaled down (smooth edges)
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(img)

# The tile: Verdant's plum, rounded.
d.rounded_rectangle((40, 40, S - 40, S - 40), radius=210, fill=(27, 23, 32, 255))

def rotate(points, angle, center):
    cx, cy = center
    c, s = math.cos(angle), math.sin(angle)
    return [(cx + (x - cx) * c - (y - cy) * s, cy + (x - cx) * s + (y - cy) * c) for x, y in points]

center = (S / 2, S / 2)
# Tip toward the top right, quill toward the bottom left, like a quill pen.
angle = math.radians(38)
TILE = (27, 23, 32, 255)
LENGTH = 760

def at(t, offset):
    """A point of the feather: t from the tip (0) to the base (1), offset
    across it; the feather bends a little."""
    y = center[1] - LENGTH / 2 + t * LENGTH
    x = center[0] + offset + 46 * math.sin(math.pi * t)
    return (x, y)

def half(width, side, steps=140):
    """One side of the vane: fullest a third of the way down, a fine tip,
    narrowing to the quill near the base."""
    pts = []
    for i in range(steps + 1):
        t = i / steps * 0.82
        w = width * math.sin(math.pi * min(t / 0.82, 1)) ** 0.75 * (1.2 - 0.6 * t)
        pts.append(at(t, side * w))
    return pts

right = half(150, 1)
left = half(105, -1)
d.polygon(rotate(right + left[::-1], angle, center), fill=(124, 201, 160, 255))   # sage
# The lighter, narrower right half.
d.polygon(rotate(half(150, 1)[:] + [at(t / 140 * 0.82, 0) for t in range(140, -1, -1)], angle, center), fill=(168, 220, 197, 255))

# Barb cuts: notches slanting toward the quill, on both sides.
def notch(t, side, depth, slant=0.07):
    a = at(t, side * 4)
    b = at(t - slant, side * depth)
    c = at(t - slant + 0.022, side * depth)
    return rotate([a, b, c], angle, center)

for t, depth in ((0.36, 190), (0.5, 180), (0.62, 160)):
    d.polygon(notch(t, 1, depth), fill=TILE)
for t, depth in ((0.43, 140), (0.58, 125)):
    d.polygon(notch(t, -1, depth), fill=TILE)

# The quill: along the vane, out past its base.
quill = rotate([at(0.03 + i / 40 * 1.01, 0) for i in range(41)], angle, center)
d.line(quill, fill=(242, 230, 238, 255), width=20, joint="curve")
end_x, end_y = quill[-1]
d.ellipse((end_x - 10, end_y - 10, end_x + 10, end_y + 10), fill=(242, 230, 238, 255))

img = img.filter(ImageFilter.SMOOTH)
big = img.resize((512, 512), Image.LANCZOS)
big.save("crates/feather/assets/icon/feather.png")
small = img.resize((64, 64), Image.LANCZOS)
open("crates/feather/assets/icon/feather-64.rgba", "wb").write(small.tobytes())
# Windows shortcuts and the macOS app bundle (written by install.ps1 and
# install.sh) need their own formats.
img.resize((256, 256), Image.LANCZOS).save(
    "crates/feather/assets/icon/feather.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
)
img.resize((1024, 1024), Image.LANCZOS).save("crates/feather/assets/icon/feather.icns")
print("icon written")
