#!/bin/sh
# The app sends this fixed script over the already authenticated admin SSH
# session. Each upload uses stdin and its expected release digest in argv.
set -eu
PATH=/usr/sbin:/usr/bin:/sbin:/bin
export PATH
umask 077
base=/usr/local/libexec/olo-armada
incoming=$base/.elevation-incoming
rule=/etc/sudoers.d/olo-armada-elevation

[ "$(id -u)" = 0 ] || { echo 'Elevation installation requires the host admin' >&2; exit 1; }
valid_digest() {
    [ "${#1}" -eq 64 ] && case "$1" in *[!0-9a-f]*) return 1;; esac
}
root_directory() {
    if [ ! -e "$1" ]; then mkdir -m "$2" -- "$1"; fi
    [ -d "$1" ] && [ ! -L "$1" ] && [ "$(stat -c '%u:%g:%a' -- "$1")" = "0:0:$2" ]
}
verify() {
    [ -f "$2" ] && [ ! -L "$2" ] && printf '%s  %s\n' "$1" "$2" | sha256sum -c --status
}

root_directory /usr 755
if [ -L /usr/local ]; then
    # Atomic Fedora keeps local installs under /var. The final dot keeps
    # command substitution from dropping a newline in a different target.
    root_directory / 755
    [ "$(stat -c '%u:%g' -- /usr/local)" = 0:0 ]
    [ "$(readlink -n -- /usr/local && printf .)" = ../var/usrlocal. ]
    [ -d /var ] && [ -d /var/usrlocal ] || exit 1
    root_directory /var 755
    root_directory /var/usrlocal 755
else
    root_directory /usr/local 755
fi
if [ ! -d /usr/local/libexec ]; then mkdir -m 755 /usr/local/libexec; fi
root_directory /usr/local/libexec 755
root_directory "$base" 755
root_directory "$incoming" 700
exec 3>"$incoming/lock"
flock -x 3

case "${1:-}" in
    helper|plugin)
        [ "$#" = 2 ] && valid_digest "$2" || exit 2
        stage=$(mktemp "$incoming/upload.XXXXXX")
        trap 'rm -f -- "$stage"' EXIT HUP INT TERM
        cat > "$stage"
        if ! verify "$2" "$stage"; then
            echo "Elevation release digest does not match the $1 upload" >&2
            exit 1
        fi
        mv -fT -- "$stage" "$incoming/$1"
        ;;
    activate)
        [ "$#" = 3 ] && valid_digest "$2" && valid_digest "$3" || exit 2
        verify "$2" "$incoming/helper" && verify "$3" "$incoming/plugin" || {
            echo 'Elevation release digests do not match the staged files' >&2; exit 1;
        }
        [ ! -e "$rule" ] || { echo 'End the current elevation before replacing its service' >&2; exit 1; }
        # Each replacement is atomic. The service starts only after both files
        # and the fixed unit are in place, and grants no rights at startup.
        if systemctl is-active --quiet olo-armada-elevation.service; then
            systemctl stop olo-armada-elevation.service
            [ ! -e "$rule" ] || { echo 'Elevation was started during installation' >&2; exit 1; }
        fi
        chmod 0755 "$incoming/helper"
        chmod 0644 "$incoming/plugin"
        mv -fT -- "$incoming/helper" "$base/elevationd"
        mv -fT -- "$incoming/plugin" "$base/elevation-group.so"
        unit=$(mktemp /etc/systemd/system/.olo-armada-elevation.XXXXXX)
        trap 'rm -f -- "$unit"' EXIT HUP INT TERM
        cat > "$unit" <<'UNIT'
[Unit]
Description=Olo Agent Armada temporary sudo authority

[Service]
Type=notify
ExecStart=/usr/local/libexec/olo-armada/elevationd serve
RuntimeDirectory=olo-armada-elevation
RuntimeDirectoryMode=0755
Restart=on-failure
UMask=0077

[Install]
WantedBy=multi-user.target
UNIT
        chmod 0644 "$unit"
        mv -fT -- "$unit" /etc/systemd/system/olo-armada-elevation.service
        systemctl daemon-reload
        systemctl enable --now olo-armada-elevation.service
        ;;
    *) echo 'Expected helper SHA256, plugin SHA256 or activate HELPER_SHA256 PLUGIN_SHA256' >&2; exit 2;;
esac
