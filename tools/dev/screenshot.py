"""Capture one Feather window to PNG (X11 only): xwd plus a tiny XWD decoder.

Usage: python3 tools/dev/screenshot.py PID OUT.png

Only the window of process PID is captured (matched through _NET_WM_PID),
never another window on the screen. Needs xwininfo, xprop, xwd and Pillow.

A window not yet painted shows what is under it on the screen, so a process
started less than 3 seconds ago is refused: wait, then capture.
"""
import os
import struct
import subprocess
import sys

from PIL import Image

pid, out = sys.argv[1], sys.argv[2]
with open(f"/proc/{pid}/stat") as stat:
    started = int(stat.read().rsplit(")", 1)[1].split()[19])
with open("/proc/uptime") as uptime:
    age = float(uptime.read().split()[0]) - started / os.sysconf("SC_CLK_TCK")
if age < 3:
    sys.exit(f"process {pid} started {age:.1f} s ago: wait until its window is painted")
tree = subprocess.run(["xwininfo", "-root", "-tree"], capture_output=True, text=True).stdout
wid = None
for line in tree.splitlines():
    if '("feather"' not in line:
        continue
    candidate = line.split()[0]
    prop = subprocess.run(["xprop", "-id", candidate, "_NET_WM_PID"], capture_output=True, text=True).stdout
    if prop.strip().endswith(" " + pid):
        wid = candidate
        break
if not wid:
    sys.exit(f"no Feather window for process {pid}")

raw = subprocess.run(["xwd", "-id", wid, "-silent"], capture_output=True).stdout
h = struct.unpack(">25I", raw[:100])
header_size, width, height = h[0], h[4], h[5]
byte_order, bpp, bytes_per_line, ncolors = h[7], h[11], h[12], h[19]
if bpp != 32:
    sys.exit(f"unsupported {bpp} bits per pixel")
offset = header_size + ncolors * 12
mode = "BGRX" if byte_order == 0 else "XRGB"
image = Image.frombuffer("RGB", (width, height), raw[offset:offset + bytes_per_line * height], "raw", mode, bytes_per_line, 1)
image.save(out)
print(out, width, height)
