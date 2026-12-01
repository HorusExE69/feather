#!/bin/sh
# One-time setup of the Feather build environment on a 42 machine (no sudo).
# Everything goes to /goinfre/$USER, a disposable cache: run this script
# again if /goinfre was wiped or you moved to another machine.
#
# Usage: sh tools/setup-42.sh && . tools/env-42.sh && cargo run
set -eu

G="/goinfre/$USER"
D="$G/feather-deps"
SYS=/usr/lib/x86_64-linux-gnu
L="$D/root$SYS"

# 1. A recent Rust (the system one is too old), minimal profile.
if [ ! -x "$G/cargo/bin/cargo" ]; then
    mkdir -p "$G"
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs |
        RUSTUP_HOME="$G/rustup" CARGO_HOME="$G/cargo" \
        sh -s -- -y --no-modify-path --profile minimal --default-toolchain stable
fi

# 2. X11 headers missing from the 42 image. The runtime libraries are
#    installed; only the headers, the .pc files and the unversioned .so
#    links are not. Extract the official Ubuntu packages without sudo.
mkdir -p "$D/debs"
cd "$D/debs"
for pkg in libxkbcommon-x11-dev libx11-xcb-dev libxcb-xkb-dev; do
    ls "${pkg}"_*.deb >/dev/null 2>&1 || apt-get download "$pkg" 2>/dev/null
    dpkg -x "${pkg}"_*.deb "$D/root"
done

# The packaged links are relative and point to files that only exist in /usr.
ln -sfn "$SYS/libxkbcommon-x11.so.0" "$L/libxkbcommon-x11.so"
ln -sfn "$SYS/libX11-xcb.so.1" "$L/libX11-xcb.so"
ln -sfn "$SYS/libxcb-xkb.so.1" "$L/libxcb-xkb.so"
sed -i "s|^prefix=/usr\$|prefix=$D/root/usr|" "$L"/pkgconfig/*.pc

echo "Feather build environment ready. Next: . tools/env-42.sh && cargo run"
