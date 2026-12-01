# Patched dependencies

Feather uses `[patch.crates-io]` (in the workspace `Cargo.toml`) to build a few
dependencies from a local, slightly modified copy. Each copy is the exact
published crate plus the change below, nothing else.

## gpui-base 0.11.0 (`vendor/gpui-base`)

**Change:** the code editor no longer draws an indent guide at column 0
(`src/input/editor/indent.rs`, the guide loop starts at the first tab stop).

**Why:** that guide sits right at the left edge of the code, next to Feather's
gutter separator. The two lines side by side read as a stray space before
every indented line.

**The diff:** `vendor/gpui-base.patch`.

**When updating gpui-kit:** copy the matching `gpui-base` from the cargo
registry (`$CARGO_HOME/registry/src/*/gpui-base-<version>`) over
`vendor/gpui-base`, re-apply the patch (`patch -p1 -d vendor/gpui-base <
vendor/gpui-base.patch`), and update the version in `Cargo.toml`. If gpui-kit
gains an option to skip the first guide, drop the copy and use it instead.
