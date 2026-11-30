#!/bin/sh
set -eu

target=${1:?"pane ID is required"}
plugin_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
tmux_command=${TMUX_LEAP_TMUX_BIN:-tmux}
binary=${TMUX_LEAP_BIN:-"$plugin_dir/target/release/tmux-leap"}

if [ ! -x "$binary" ]; then
    printf 'tmux-leap: binary not found: %s; run cargo build --release\n' "$binary" >&2
    exit 1
fi

metadata=$("$tmux_command" display-message -p -t "$target" '#{pane_left} #{pane_top} #{pane_width} #{pane_height} #{status-position} #{status}')
set -- $metadata
if [ "$#" -ne 6 ]; then
    printf 'tmux-leap: invalid pane geometry: %s\n' "$metadata" >&2
    exit 1
fi

status_offset=0
if [ "$5" = "top" ]; then
    case $6 in
        on) status_offset=1 ;;
        off) status_offset=0 ;;
        *) status_offset=$6 ;;
    esac
fi
pane_top=$(($2 + status_offset))

shell_quote() {
    printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
}

command="$(shell_quote "$binary") --pane $(shell_quote "$target")"
popup_border=-B
legacy_popup=0
case $("$tmux_command" -V) in
    "tmux 3.2"*)
        popup_border=
        legacy_popup=1
        ;;
esac
set +e
"$tmux_command" display-popup $popup_border -E -t "$target" \
    -x "$1" -y "$pane_top" -w "$3" -h "$4" "$command"
popup_status=$?
set -e
if [ "$legacy_popup" -eq 1 ] && [ "$popup_status" -eq 129 ]; then
    exit 0
fi
exit "$popup_status"
