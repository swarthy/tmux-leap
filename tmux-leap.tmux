#!/usr/bin/env bash
set -e

CURRENT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RUNNER="$CURRENT_DIR/scripts/run.sh"

if [ "$(tmux show-option -gqv @tmux-leap-no-default-binds)" != "on" ]; then
    for table in copy-mode-vi copy-mode; do
        tmux bind-key -T "$table" s run-shell -b "'$RUNNER' '#{pane_id}'"
    done
fi
