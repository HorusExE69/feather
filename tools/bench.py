"""Run `feather --bench FILE` several times and print the median of each figure.

Usage: python3 tools/bench.py FEATHER_BINARY FILE [FILE...] [--runs N]

A single run is noisy (other processes, caches), so every figure is the
median over N runs (default 5). A window opens and closes on its own for
each run: don't touch it while it runs.
"""
import re
import statistics
import subprocess
import sys

args = sys.argv[1:]
runs = 5
if "--runs" in args:
    i = args.index("--runs")
    runs = int(args[i + 1])
    del args[i : i + 2]
binary, files = args[0], args[1:]

LINE = re.compile(r"^(OK|FAIL)\s+(.+?)\s{2,}([\d.]+)(?:/(\d+))?\s*(ms|MB|fps)?\s+\(target (.+)\)$")

for path in files:
    values, targets, units = {}, {}, {}
    for _ in range(runs):
        out = subprocess.run(
            [binary, "--bench", path], capture_output=True, text=True, timeout=180
        ).stdout
        for line in out.splitlines():
            m = LINE.match(line.strip())
            if m:
                _, label, value, _, unit, target = m.groups()
                values.setdefault(label, []).append(float(value))
                targets[label], units[label] = target, unit or ""
    print(f"\n{path}  (median of {runs} runs)")
    for label, vals in values.items():
        med = statistics.median(vals)
        print(f"  {label:<36} {med:>9.1f} {units[label]:<4} min {min(vals):>7.1f}  max {max(vals):>7.1f}   target {targets[label]}")
