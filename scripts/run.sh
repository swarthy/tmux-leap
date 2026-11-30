#!/bin/sh
set -eu

target=${1:?"pane ID is required"}
plugin_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
tmux_command=${TMUX_LEAP_TMUX_BIN:-tmux}
version=$(sed -n 's/^version = "\([^"]*\)"$/\1/p' "$plugin_dir/Cargo.toml")
if [ -z "$version" ]; then
    printf 'tmux-leap: cannot determine plugin version\n' >&2
    exit 1
fi

shell_quote() {
    printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
}

binary_is_current() {
    [ -x "$1" ] || return 1
    actual_version=$("$1" --version 2>/dev/null) || return 1
    [ "$actual_version" = "tmux-leap $version" ]
}

binary=${TMUX_LEAP_BIN:-}
if [ -z "$binary" ]; then
    binary="$plugin_dir/bin/tmux-leap"
    if ! binary_is_current "$binary" && binary_is_current "$plugin_dir/target/release/tmux-leap"; then
        binary="$plugin_dir/target/release/tmux-leap"
    fi
fi

popup_border=-B
legacy_popup=0
case $("$tmux_command" -V) in
    "tmux 3.2"*)
        popup_border=
        legacy_popup=1
        ;;
esac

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

if ! binary_is_current "$binary"; then
    installer="$plugin_dir/scripts/install.sh"
    set +e
    "$tmux_command" display-popup $popup_border -E -t "$target" \
        -x "$1" -y "$pane_top" -w "$3" -h "$4" "$(shell_quote "$installer")"
    popup_status=$?
    set -e
    if [ "$popup_status" -eq 0 ]; then
        exec "$0" "$target"
    fi
    if [ "$legacy_popup" -eq 1 ] && [ "$popup_status" -eq 129 ]; then
        exit 0
    fi
    exit "$popup_status"
fi

command="$(shell_quote "$binary") --pane $(shell_quote "$target")"
set +e
"$tmux_command" display-popup $popup_border -E -t "$target" \
    -x "$1" -y "$pane_top" -w "$3" -h "$4" "$command"
popup_status=$?
set -e
if [ "$legacy_popup" -eq 1 ] && [ "$popup_status" -eq 129 ]; then
    exit 0
fi
exit "$popup_status"
