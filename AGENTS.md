# Agent Guide

## Project Purpose

`tmux-leap` is a Rust plugin for leap.nvim-like navigation in tmux copy mode. The user presses `s`, enters two Unicode graphemes, and jumps to a match in the visible contents of the active pane. After the jump, the pane remains in copy mode so the usual tmux keys continue to work.

The minimum supported tmux version is 3.2. Do not add cross-pane jumps, or other features beyond the agreed task.

## Required Invariants

- Use `display-popup`; never write directly to the original pane's TTY or replace the application running in it.
- Start searches only from copy mode through the `s` binding in `copy-mode-vi` and `copy-mode`.
- Search only the visible area of the active pane and preserve its scroll position.
- After the first grapheme, find potential pairs and show a selective preview. Hide targets inside ordinary words using the standard leap.nvim filter.
- Group preview targets by their second grapheme. Choose labels independently within each group. With autojump, leave the first target unlabeled and use `safe_labels` for the rest; without autojump, label every target with the full `labels` set.
- During the first phase, every subsequent character is the second search character, even when it matches a displayed label.
- Remove the preview filter once the query is complete. Autojump to the closest target only when the remaining targets fit `safe_labels`, or when the full label set is empty. An empty safe set disables autojump. With the defaults, a single match is selected automatically.
- `Enter` accepts the closest match with or without an autojump. Show the popup cursor at the autojump target while labels remain available, and hide it in other phases. After an autojump, a non-label printable or navigation key accepts the target, closes the popup, and is forwarded to the original pane. `Backspace` returns to the previous phase. `Esc` and `Ctrl-C` cancel the operation and restore the original cursor, including cancellation after an autojump.
- Preserve smart case: a lowercase query is case-insensitive, while a query containing an uppercase character is case-sensitive. Explicit `sensitive` and `insensitive` modes take precedence.
- Operate on Unicode graphemes rather than bytes or individual code points. Support combining characters, CJK, emoji, and terminal cell widths.
- Use ANSI/SGR sequences to render the pane's original colors, but exclude them from search text and position calculations.

## Project Structure

- `src/search.rs` - queries, matches, smart case, preview filtering, target grouping, and sorting.
- `src/labels.rs` - leap.nvim-compatible default label sets, the autojump threshold, and prefix-free label generation.
- `src/screen.rs` - lines, graphemes, ANSI styles, and screen coordinates.
- `src/cursor.rs` - cursor movement commands and tmux 3.2 compatibility.
- `src/tmux.rs` - safe tmux CLI calls, pane snapshots, and options.
- `src/ui.rs` - the two-phase state machine, input, autojump, and popup rendering.
- `src/main.rs` - entry point, terminal restoration, and application of the selected position.
- `scripts/run.sh` - popup geometry and tmux 3.2 workarounds.
- `tmux-leap.tmux` - bindings and TPM integration.
- `tests/tmux_integration.rs` - integration tests with real tmux.
- `tests/interactive.rs` - PTY/E2E scenarios using real keystrokes.
- `tests/common/mod.rs` - isolated test tmux servers.

Keep pure logic separate from the terminal and tmux CLI so it can be covered by unit tests. Do not add dependencies without a clear need; use the existing `crossterm`, `unicode-segmentation`, and `unicode-width` crates.

## tmux Integration

- Pass data and commands to tmux as separate `Command` arguments, without shell-interpolating search input.
- Capture the visible area according to `scroll_position`; use `capture-pane -p -e` to preserve colors.
- Verify coordinates for empty lines, wrapped lines, the last column, wide characters, splits, and zoom.
- Account for `status-position` and the geometry of the specific pane rather than the active window as a whole.
- Preserve tmux 3.2 workarounds for cursor steps, popup rendering, and popup PTY closure on resize.
- Do not clear regular frames with `Clear(ClearType::All)`; clearing is limited to the first frame and resize. Wrap rendering in synchronized updates.
- Guarantee restoration of raw mode, the cursor, and bracketed paste through a guard on every UI exit.

## Testing

Run these checks before completing changes:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

Use `cargo fmt` to format modified Rust code. Do not report work as complete while any check is failing.

Add unit tests for new search, label, and coordinate logic. Add PTY/E2E tests for changes to input phases, autojump, Backspace, cancellation, or rendering. Add real-tmux integration tests for changes to snapshots or cursor movement.

Test isolation rules:

- each test uses a dedicated `tmux -L <unique-socket>` server and temporary directory;
- test servers and clients are reliably terminated on both success and failure;
- never touch the user's default tmux server;
- do not use the external clipboard or `xclip`; `y` copies only to tmux's internal buffer;
- synchronize on pane state and output instead of introducing arbitrary delays;
- select another tmux executable through `TMUX_BIN`, and test binaries through `TMUX_LEAP_BIN` and `TMUX_LEAP_TMUX_BIN`.

CI runs the standard checks with the system tmux. The tmux 3.2 and 3.8 matrix runs on a schedule; when changing version-specific workarounds, run `cargo test --locked` locally with each available `TMUX_BIN`.

## Documentation and Git

- Update `README.md` when user-facing behavior or options change.
- Record major milestone status in `../notes/docs/tmux-leap/PLAN.md`.
- Add code comments only for non-obvious constraints and workarounds; do not repeat obvious logic.
- Commit, push, and publish releases only when explicitly requested by the user.
- Do not delete or overwrite someone else's uncommitted changes.
