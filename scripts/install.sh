#!/usr/bin/env bash
set -uo pipefail

plugin_dir=$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
binary=${TMUX_LEAP_BIN:-"$plugin_dir/bin/tmux-leap"}
version=$(sed -n 's/^version = "\([^"]*\)"$/\1/p' "$plugin_dir/Cargo.toml")
if [ -z "$version" ]; then
    printf 'tmux-leap: cannot determine plugin version\n' >&2
    exit 1
fi
release_base_url=${TMUX_LEAP_RELEASE_BASE_URL:-"https://github.com/swarthy/tmux-leap/releases/download"}
release_base_url=${release_base_url%/}
temporary_dir=

cleanup() {
    if [ -n "$temporary_dir" ]; then
        rm -rf -- "$temporary_dir"
    fi
}
trap cleanup EXIT

require_commands() {
    local command
    for command in "$@"; do
        if ! command -v "$command" >/dev/null 2>&1; then
            printf 'tmux-leap: required command not found: %s\n' "$command" >&2
            return 1
        fi
    done
}

prebuilt_available() {
    [ "$(uname -s)" = "Linux" ] || return 1
    case $(uname -m) in
        x86_64 | amd64) ;;
        *) return 1 ;;
    esac
    case $(getconf GNU_LIBC_VERSION 2>/dev/null) in
        glibc\ *) return 0 ;;
        *) return 1 ;;
    esac
}

install_binary() {
    local source=$1
    local temporary_binary="$binary.tmp.$$"
    local actual_version

    mkdir -p -- "$(dirname -- "$binary")" || return 1
    cp -- "$source" "$temporary_binary" || return 1
    chmod 755 "$temporary_binary" || return 1
    mv -f -- "$temporary_binary" "$binary" || return 1

    if ! actual_version=$("$binary" --version 2>/dev/null); then
        printf 'tmux-leap: installed binary cannot run on this system\n' >&2
        rm -f -- "$binary"
        return 1
    fi
    if [ "$actual_version" != "tmux-leap $version" ]; then
        printf 'tmux-leap: installed binary has wrong version: %s\n' "$actual_version" >&2
        rm -f -- "$binary"
        return 1
    fi
    printf 'Installed %s at %s\n' "$actual_version" "$binary"
}

download_binary() {
    local archive="tmux-leap-v${version}-x86_64-unknown-linux-gnu.tar.gz"
    local release_url="$release_base_url/v$version"

    if ! prebuilt_available; then
        printf 'tmux-leap: no prebuilt binary for this system; build from source instead\n' >&2
        return 1
    fi
    require_commands curl tar sha256sum || return 1
    temporary_dir=$(mktemp -d) || return 1

    curl -fsSL "$release_url/$archive" -o "$temporary_dir/$archive" || return 1
    curl -fsSL "$release_url/$archive.sha256" -o "$temporary_dir/$archive.sha256" || return 1
    (cd "$temporary_dir" && sha256sum -c "$archive.sha256") || return 1
    tar -xzf "$temporary_dir/$archive" -C "$temporary_dir" tmux-leap || return 1
    install_binary "$temporary_dir/tmux-leap"
}

build_binary() {
    local target_dir

    require_commands cargo || return 1
    (cd "$plugin_dir" && cargo build --release --locked) || return 1
    target_dir=${CARGO_TARGET_DIR:-"$plugin_dir/target"}
    case $target_dir in
        /*) ;;
        *) target_dir="$plugin_dir/$target_dir" ;;
    esac
    install_binary "$target_dir/release/tmux-leap"
}

pause() {
    local ignored
    printf '\nPress any key to return to the installation menu.'
    IFS= read -r -n 1 ignored
}

wizard() {
    local choice
    local installed_version=not\ installed

    if [ -x "$binary" ]; then
        installed_version=$("$binary" --version 2>/dev/null || printf 'incompatible')
    fi

    while true; do
        printf '\033[2J\033[H'
        printf 'tmux-leap %s setup\n' "$version"
        printf 'Installed: %s\n' "$installed_version"
        if prebuilt_available; then
            printf 'd  Download prebuilt (recommended)\n'
        else
            printf 'No prebuilt binary for this system.\n'
        fi
        printf 'b  Build from source (Rust required)\n'
        printf 'q  Cancel\nChoose an option: '

        if ! IFS= read -r -n 1 choice; then
            return 1
        fi
        printf '\n'
        case $choice in
            d | D)
                if prebuilt_available && download_binary; then
                    return 0
                fi
                pause || return 1
                ;;
            b | B)
                if build_binary; then
                    return 0
                fi
                pause || return 1
                ;;
            q | Q | c | C | $'\e')
                return 1
                ;;
        esac
    done
}

case ${1:-wizard} in
    download) download_binary ;;
    build) build_binary ;;
    wizard) wizard ;;
    *)
        printf 'Usage: %s [download|build|wizard]\n' "$0" >&2
        exit 2
        ;;
esac
