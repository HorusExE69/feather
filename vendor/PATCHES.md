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

**Second change (2 December 2026):** in a code editor, a pointer that is not
over a visible character (past the end of a line, over blanks) opens no
hover nor diagnostic popover and closes the open ones
(`src/input/base/state.rs`, `on_mouse_move`).

**Why:** the pointer resolves to the nearest character, so with the mouse far
to the right of a line, the last word's popover opened from across the screen.

**Third change (2 December 2026):** replacing a search match moves on to
the first match after the replacement (`src/input/editor/search.rs`,
`replace_current_search_match`).

**Why:** the match index stayed the same, so when the replacement contains
the query (test → nouveau_test) the next replace hit the replacement itself
(nouveau_nouveau_test) instead of the next `test`.

**Fourth change (2 December 2026):** a mouse wheel's step scrolls the code
editor smoothly: the view glides to its target in 6 steps of 16 ms, easing
out, and steps that come fast add up to one target
(`src/input/base/state.rs`, `on_scroll_wheel`, field `smooth_scroll`). Off
when the app asks for reduced motion (`cx.reduce_motion()`, Feather's
`[ui] animations = false`); a touchpad's precise scroll is unchanged.

**Why:** gpui-kit jumps three lines per step, which reads as jerky next to
other editors.

**Fifth change (3 December 2026):** the code editor's caret glides to a
new place (90 ms, easing out) instead of jumping (`src/input/base/element.rs`,
caret painting; fields `caret_glide`, `caret_target`, `painted_caret` and
`painted_caret()` in `state.rs`). In content coordinates, so scrolling moves
it with the text at once; a jump of more than three quarters of the view and
several carets do not glide.

**Sixth change (3 December 2026):** a side dock's extent glides (180 ms,
easing out) when it opens, closes, or a panel moves in or out
(`src/dock/dock_area.rs`, `render_dock`; fields `dock_glides`, `drawn`,
`shown` and `shown_extent()`). While it glides, the content keeps its full
extent fastened to the moving edge, like a drawer, so nothing reflows per
frame; a dock that opens from 0 stays in the tree so its panel keeps the
focus. Not while the user drags the dock's edge.

Both use `crate::motion::TransitionState` and so stop under reduced motion.

**Why:** gpui-kit has no caret or panel animation; the editor felt abrupt
next to VSCode's smooth caret.

**Seventh change (3 December 2026):** a style filter: `StyleFilter` in
`src/input/editor/highlighting.rs`, `set_style_filter` and the field
`style_filter` in `state.rs`, applied to the highlighter's runs in
`highlight_lines` (`element.rs`).

**Why:** tree-sitter reads Python's `f"` as one token, colored as the
string; Feather's filter gives the prefix letters the keywords' color.
gpui-component's highlighter is not vendored, so the runs are reworked
after it.

**Eighth change (3 December 2026):** spaces and tabs shown only in the
selection: the field `whitespaces_in_selection` and the setters
`set_whitespaces_in_selection` / `set_whitespace_marks` in `state.rs`;
`LineLayout::with_whitespaces_in` in `text_wrapper.rs` marks only a byte
range of the line, which `layout_lines` (`element.rs`) takes from the
selection. A tab is drawn `⇥` instead of `→`, a space's dot at 3/4 of the
text size instead of half.

**Why:** Feather's `[editor] whitespace = "selection"` (like VSCode's
default): gpui-kit only had all or nothing.

**Ninth change (3 December 2026):** a hook told of each completion item
inserted: the field `completion_inserted` in `state.rs`,
`on_completion_inserted` and its call at the end of `insert_completion`
(`editor/lsp/overlay.rs`), with the byte range the item's text took.

**Why:** Feather puts its snippets in the completion menu; taking one must
unfold it (fields that Tab walks), which an LSP text edit cannot say.

**Tenth change (4 December 2026):** `replace_text_in_ranges` (`state.rs`)
is public instead of `pub(crate)`.

**Why:** a rename or a formatting from the language server is many edits;
applied as one batch they make one undo step, and their byte ranges all
refer to the text before the change.

**Eleventh change (4 December 2026):** rounded selections: the field
`selection_rounding` and `set_selection_rounding` in `state.rs`;
`layout_selections` (`element.rs`) builds the selection's outline with
`rounded_outline`, a curve at each corner, outer and inner, when the radius
is above 0. Search matches keep square corners.

**Why:** `[editor] rounded_selection` (on by default, like Zed).

**The diff:** `vendor/gpui-base.patch` (all eleven changes; the eighth to
the eleventh are appended after the others, for the same files).

**When updating gpui-kit:** copy the matching `gpui-base` from the cargo
registry (`$CARGO_HOME/registry/src/*/gpui-base-<version>`) over
`vendor/gpui-base`, re-apply the patch (`patch -p1 -d vendor/gpui-base <
vendor/gpui-base.patch`), and update the version in `Cargo.toml`. If gpui-kit
gains an option to skip the first guide, drop the copy and use it instead.
