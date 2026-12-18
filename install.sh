#!/bin/sh

download() {
    curl -fsSL --proto '=https' --proto-redir '=https' "$@"
}

fail() {
    printf 'amtop: %s\n' "$1" >&2
    exit 1
}

# Keep the installer in a single command so an interrupted curl | sh cannot
# start it with just part of the script.
install_amtop() (
    set -eu

    [ "$(uname -s)" = Darwin ] || fail 'This installer requires macOS.'
    case "$(uname -m)" in
        arm64) arch=aarch64 ;;
        x86_64)
            arch=x86_64
            if [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || :)" = 1 ]; then
                arch=aarch64
            fi
            ;;
        *) fail 'This Mac has an unsupported CPU architecture.' ;;
    esac

    releases=https://github.com/Yunie9/amtop/releases
    latest_url=$(download -o /dev/null -w '%{url_effective}' "$releases/latest") ||
        fail 'Could not find the latest GitHub release.'
    tag=${latest_url#"$releases/tag/"}
    printf '%s\n' "$tag" | LC_ALL=C grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+$' ||
        fail 'The latest GitHub release does not have a supported version tag.'

    archive="amtop-$tag-macos-$arch.tar.gz"
    downloads="$releases/download/$tag"
    work=$(mktemp -d "${TMPDIR:-/tmp}/amtop-install.XXXXXXXX")
    staged=''
    trap 'rm -rf -- "$work"; [ -z "$staged" ] || rm -f -- "$staged"' EXIT
    trap 'exit 1' HUP INT TERM

    download -o "$work/$archive" "$downloads/$archive" || fail "Could not download $archive."
    download -o "$work/SHA256SUMS" "$downloads/SHA256SUMS" || fail 'Could not download SHA256SUMS.'
    expected=$(LC_ALL=C awk -v file="$archive" '
        $2 == file { print $1; matches++ }
        END { if (matches != 1) exit 1 }
    ' "$work/SHA256SUMS") || fail "Missing or ambiguous checksum for $archive."
    actual=$(shasum -a 256 "$work/$archive")
    [ "${actual%% *}" = "$expected" ] || fail "SHA-256 verification failed for $archive."

    destination=${AMTOP_INSTALL_DIR:-"$HOME/.local/bin"}
    mkdir -p -- "$destination"
    destination=$(CDPATH= cd -- "$destination" && pwd -P)
    binary="$destination/amtop"
    [ ! -d "$binary" ] || fail "The destination $binary is a directory."

    # Extract only the executable. Stage it beside the destination so renaming
    # replaces an existing installation only after verification and extraction.
    staged=$(mktemp "$destination/.amtop.XXXXXXXX")
    tar -xOzf "$work/$archive" amtop > "$staged" || fail 'Could not extract amtop.'
    [ -s "$staged" ] || fail 'The archive contains an empty amtop executable.'
    chmod 755 "$staged"
    mv -fh -- "$staged" "$binary"
    staged=''

    printf 'Installed amtop %s at %s\n' "$tag" "$binary"
    if [ "$(command -v amtop || :)" = "$binary" ]; then
        printf 'Run amtop to start.\n'
    else
        printf 'Run %s to start.\n' "$binary"
    fi
)

install_amtop
