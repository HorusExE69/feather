# Feather build environment for 42 machines (no sudo, small home).
# Usage: source tools/env-42.sh
#
# Rust, the build cache and the extracted X11 headers live in /goinfre,
# which is a disposable cache: run tools/setup-42.sh again if it gets wiped.
# The installed Feather binary never depends on /goinfre.

G="/goinfre/$USER"
export RUSTUP_HOME="$G/rustup"
export CARGO_HOME="$G/cargo"
export CARGO_TARGET_DIR="$G/feather-target"
export PATH="$CARGO_HOME/bin:$PATH"
DEPS_LIB="$G/feather-deps/root/usr/lib/x86_64-linux-gnu"
export PKG_CONFIG_PATH="$DEPS_LIB/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
# Some crates link X11 libraries by name without pkg-config: the C compiler
# driver passes LIBRARY_PATH to the linker (and Cargo does not track it, so
# changing it never triggers a full rebuild).
export LIBRARY_PATH="$DEPS_LIB${LIBRARY_PATH:+:$LIBRARY_PATH}"
