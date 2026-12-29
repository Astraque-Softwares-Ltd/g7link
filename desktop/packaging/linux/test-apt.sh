#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Tests the apt source the .deb adds, with real apt in clean containers and a throwaway
# key: a new release comes with apt upgrade, one signed by someone else doesn't, a deleted
# source stays deleted, and removing the package leaves nothing behind. The releases are
# folders laid out as GitHub's addresses are.
#
# Needs dpkg-deb, gpg and docker (or podman: DOCKER=podman). About half a minute.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SCRIPTS="${SCRIPT_DIR}/../../../.github/scripts"
DOCKER="${DOCKER:-docker}"
WORK="$(mktemp -d -t g7link-test-apt-XXXXXX)"
trap 'rm -rf "${WORK}"' EXIT
REPO="${WORK}/repo"
mkdir -p "${WORK}/qt"/{lib,plugins,qml} "${REPO}/download"

new_key() {
    local home="${WORK}/$1"
    mkdir -m 700 "${home}"
    GNUPGHOME="${home}" gpg --batch --quiet --passphrase '' --quick-generate-key "$1" ed25519 sign never 2>/dev/null
    GNUPGHOME="${home}" gpg --batch --armor --export > "${WORK}/$1.asc"
    GNUPGHOME="${home}" gpg --batch --armor --export-secret-keys > "${WORK}/$1.secret"
    GNUPGHOME="${home}" gpgconf --kill all
}
new_key ours
new_key theirs

# The package around a stand-in program and an empty private Qt, without what it depends
# on, so that the containers need no network.
cp /bin/true "${WORK}/g7link-desktop"
# shellcheck disable=SC2016 # for the stand-in qmake
printf '#!/bin/sh\ncase "$2" in *LIBS) echo "%s/lib";; *PLUGINS) echo "%s/plugins";; *QML) echo "%s/qml";; esac\n' \
    "${WORK}/qt" "${WORK}/qt" "${WORK}/qt" > "${WORK}/qmake"
chmod +x "${WORK}/qmake"
release() {
    local version="$1" key="$2" folder="${REPO}/download/v$1"
    mkdir -p "${folder}" "${WORK}/built"
    BIN_PATH="${WORK}/g7link-desktop" QMAKE="${WORK}/qmake" OUT_DIR="${WORK}/built" VERSION="${version}" ARCH=amd64 \
        APT_KEY="${WORK}/ours.asc" APT_URI="file:/repo/" "${SCRIPT_DIR}/build-deb.sh" > /dev/null
    rm -rf "${WORK}/open"
    dpkg-deb -R "${WORK}/built/g7link_${version}_amd64.deb" "${WORK}/open"
    sed -i '/^Depends:/d; /^Recommends:/d; /^Suggests:/d' "${WORK}/open/DEBIAN/control"
    dpkg-deb --root-owner-group -b "${WORK}/open" "${folder}/g7link_${version}_amd64.deb" > /dev/null
    python3 "${SCRIPTS}/write-apt-index.py" "v${version}" "${folder}" "${folder}"
    APT_SIGNING_KEY="$(cat "${WORK}/${key}.secret")" \
        "${SCRIPTS}/sign-apt-index.sh" "${folder}" "${WORK}/${key}.asc" 2> /dev/null
}
release 9.9.7 ours
release 9.9.8 ours
release 9.9.9 theirs
chmod -R a+rX "${WORK}"

# shellcheck disable=SC2016 # for the container's shell
CHECKS='
    export DEBIAN_FRONTEND=noninteractive
    rm -rf /etc/apt/sources.list /etc/apt/sources.list.d/*
    source=/etc/apt/sources.list.d/g7link.sources
    latest() { rm -rf /repo/latest; mkdir -p /repo/latest; ln -s "/repo/download/v$1" /repo/latest/download; }
    has() { [ "$(dpkg-query -W -f "\${Version}" g7link)" = "$1" ] || { echo "not $1"; exit 1; }; }
    upgrade() { apt-get update 2>&1 | tee /tmp/update; apt-get upgrade -y 2>&1; }
    mkdir -p /repo; ln -s /releases/download /repo/download

    echo "== installing adds the source; the next release comes with apt upgrade"
    latest 9.9.7
    apt-get install -y /repo/download/v9.9.7/*.deb
    test -f "$source"
    upgrade; has 9.9.7
    if grep -E "^(W|E|N|Warning|Error|Notice):" /tmp/update; then echo "apt complains"; exit 1; fi
    latest 9.9.8
    # Listed, then superseded before it is fetched: its own address is still good.
    apt-get update; latest 9.9.7; apt-get upgrade -y; has 9.9.8; latest 9.9.8

    echo "== one signed by someone else is refused"
    latest 9.9.9
    upgrade || true; has 9.9.8
    grep -qE "NO_PUBKEY|not signed|Missing key" /tmp/update
    latest 9.9.8

    echo "== a deleted source stays deleted"
    rm "$source"
    dpkg -i /repo/download/v9.9.9/*.deb; has 9.9.9
    test ! -e "$source"

    echo "== removing leaves nothing; installing again adds it again"
    apt-get remove -y g7link
    test ! -e /var/lib/g7link
    apt-get install -y /repo/download/v9.9.7/*.deb
    test -f "$source"
    apt-get remove -y g7link
    test ! -e "$source"
    test ! -e /usr/share/keyrings/g7link-archive-keyring.asc
    test ! -e /var/lib/g7link
'

check() {
    local image="$1" log="${WORK}/${1//[:\/]/-}.log"
    if "${DOCKER}" run --rm --network none -v "${REPO}:/releases:ro" "${image}" bash -euo pipefail -c "${CHECKS}" \
        > "${log}" 2>&1; then
        echo "--- ${image}: passed"
    else
        cat "${log}"
        echo "--- ${image}: FAILED" >&2
        return 1
    fi
}
# The oldest and the newest apt it's for, unless others are named.
images=("$@")
[[ ${#images[@]} -gt 0 ]] || images=(ubuntu:22.04 debian:12 ubuntu:24.04 debian:13)
for image in "${images[@]}"; do check "${image}"; done
