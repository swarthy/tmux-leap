# tmux-leap

Navigation inspired by [leap.nvim](https://codeberg.org/andyg/leap.nvim) for tmux copy mode. Search the visible pane with two Unicode graphemes, select a label, and continue using the usual copy-mode keys.

The original application and pane are left running. A borderless tmux popup shows a temporary text snapshot and the labels.

## Requirements

- tmux 3.2 or newer;
- a Rust toolchain with Cargo for building from source.

On tmux 3.2, resizing the attached terminal cancels an active Leap popup because tmux closes the popup PTY. Newer tmux versions redraw the popup at its new size.

## Installation

### Manual

```sh
git clone https://github.com/swarthy/tmux-leap.git ~/.tmux/plugins/tmux-leap
```

Add this to `.tmux.conf` and reload it:

```tmux
run-shell ~/.tmux/plugins/tmux-leap/tmux-leap.tmux
```

### TPM

Add the plugin to `.tmux.conf`:

```tmux
set -g @plugin 'swarthy/tmux-leap'
```

Install it with `prefix + I` and reload `.tmux.conf`.

On the first search, the setup wizard offers to download a prebuilt binary or build it from source. Prebuilt binaries are available for Linux x86_64 with glibc; building from source requires Rust and Cargo. The wizard also appears when an update leaves an incompatible or outdated binary. To run the installer explicitly, use `scripts/install.sh` from the plugin directory.

## Usage

Enter copy mode and use:

- `s`, then two graphemes, to search in both directions;
- a displayed label to jump to its match;
- `Enter` to accept the closest match;
- `Backspace` to correct the search or label;
- `Esc` or `Ctrl-C` to cancel without moving the cursor.

After the first grapheme, previews appear only at line and delimiter boundaries, as in leap.nvim. Preview labels are not selectable yet: the next grapheme always completes the search.

When the remaining targets fit the safe label set (17 labels by default), the closest target is selected immediately. The popup stays open and shows a visible cursor at that target. Press `Enter` to accept it and return to copy mode, or type a safe label to jump to another target. Any other printable or navigation key accepts the current target, closes the popup, and is forwarded to the original pane, so keys such as `v`, `y` and the movement keys work immediately after an automatic jump. With the default settings, a single exact match is selected automatically and the popup closes immediately.

If the remaining targets exceed the safe set, there is no automatic jump. Every target, including the closest one, uses the full label set; type a label or press `Enter` to select the closest target.

`Backspace`, `Esc` and `Ctrl-C` restore the original cursor position after an automatic jump.

After a jump the pane stays in copy mode, so keys such as `v`, `y` and the normal movement keys continue to work. Searches cover only the visible contents of the active pane and preserve its scroll position.

Lowercase searches ignore case by default. A search containing an uppercase character is case-sensitive. Latin, Cyrillic, combining characters, CJK and emoji are supported.

## Configuration

Set options before loading the plugin:

```tmux
set -g @tmux-leap-labels 'sfnjklhodweimbuyvrgtaqpcxz/SFNJKLHODWEIMBUYVRGTAQPCXZ?'
set -g @tmux-leap-safe-labels 'sfnut/SFNLHMUGTZ?'
set -g @tmux-leap-case 'smart'
set -g @tmux-leap-label-style 'fg=black,bg=yellow,bold'
set -g @tmux-leap-match-style 'fg=black,bg=cyan'
set -g @tmux-leap-status-style 'fg=yellow'
```

`@tmux-leap-safe-labels` is used after an automatic jump; `@tmux-leap-labels` is used when the remaining targets exceed the safe set. Setting the safe set to empty disables automatic jumps, while setting the full set to empty forces them. Both default sets and their order match leap.nvim.

`@tmux-leap-case` accepts `smart`, `sensitive` and `insensitive`. Styles support `fg=...`, `bg=...`, `bold`, named terminal colors, `colour0` through `colour255`, and `#RRGGBB`.

Set `@tmux-leap-no-default-binds` to `on` to skip all built-in bindings.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

Unit tests cover search, labels, terminal cells and cursor commands. Integration tests use isolated tmux servers; interactive tests attach real tmux clients through PTYs. Set `TMUX_BIN` to test another tmux executable. Tests never use the user's default tmux server or an external clipboard.

## Releases

Release-plz tracks changes on `main` and opens a release PR with the next version and changelog. Use [Conventional Commits](https://www.conventionalcommits.org/) such as `feat: ...` and `fix: ...` to determine the version bump.

Merging the release PR creates a `vX.Y.Z` tag and GitHub Release. The release workflow builds a Linux x86_64 binary and attaches it with a SHA-256 checksum. The project is not published to crates.io.

## License

tmux-leap is available under the [MIT License](LICENSE).
