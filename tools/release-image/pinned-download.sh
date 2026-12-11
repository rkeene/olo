#!/bin/sh
# The upstream release files used in Olo's release images and AppImage.
set -eu

if [ "$#" -ne 3 ]; then
    echo "usage: pinned-download.sh fetch|check NAME FILE" >&2
    exit 2
fi

action=$1
name=$2
file=$3
rustup_version=1.28.2
appimage_version=20251108
case "$name" in
    rustup-init)
        url="https://static.rust-lang.org/rustup/archive/$rustup_version/x86_64-unknown-linux-gnu/rustup-init"
        sha256=20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c
        ;;
    runtime-*)
        url="https://github.com/AppImage/type2-runtime/releases/download/$appimage_version/$name"
        case "$name" in
            runtime-x86_64) sha256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
            runtime-aarch64) sha256=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
            runtime-armhf) sha256=e9060d37577b8a29914ec12d8740add24e19ff29012fb1fa0f60daf62db0688d ;;
            runtime-i686) sha256=e72ea0b140a0a16e680713238a6f30aad278b62c4ca17919c554864124515498 ;;
            *) echo "pinned-download.sh: no AppImage runtime pin for $name" >&2; exit 2 ;;
        esac
        ;;
    *) echo "pinned-download.sh: no download pin for $name" >&2; exit 2 ;;
esac

check() {
    actual=$(sha256sum < "$1") || return 1
    actual=${actual%% *}
    if [ "$actual" != "$sha256" ]; then
        printf 'pinned-download.sh: %s: SHA-256 mismatch (expected %s, got %s)\n' "$name" "$sha256" "$actual" >&2
        return 1
    fi
}

case "$action" in
    check) check "$file" ;;
    fetch)
        part=$(mktemp -- "$file.part.XXXXXX")
        trap 'rm -f -- "$part"' EXIT
        curl -q -fsSL --proto '=https' --proto-redir '=https' --retry 3 -o "$part" "$url"
        check "$part"
        chmod 0755 "$part"
        mv -fT -- "$part" "$file"
        ;;
    *) echo "usage: pinned-download.sh fetch|check NAME FILE" >&2; exit 2 ;;
esac
