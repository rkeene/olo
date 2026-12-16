#!/bin/sh
# Check the app's embedded elevation artifacts before packaging it.
set -eu
app=$1
helper=$2/olo-armada-elevation
plugin=$2/libolo_elevation_group.so
rc=0
advance=$("$helper" advance 1 2>&1) || rc=$?
if [ "$rc" -ne 1 ] || ! printf '%s\n' "$advance" | grep -Fq 'expected serve, grant PID START SPAWN MINUTES'; then
    echo 'release: the shipped Armada elevation helper must refuse advance' >&2
    exit 1
fi
expected=$(sha256sum "$helper" "$plugin" | cut -d ' ' -f 1)
carried=$("$app" --elevation-payload-digests)
if [ "$carried" != "$expected" ]; then
    echo 'release: Armada carries different elevation files than the release build' >&2
    exit 1
fi
