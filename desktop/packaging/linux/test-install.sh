#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Tests install.sh and the package scripts without building the app: makes
# the .deb, .rpm and tarball around a stand-in program (/bin/true), then has
# install.sh install and remove them in clean containers, as root on Ubuntu
# 24.04, Fedora 40 and Arch, and as a user without sudo.
#
# Needs dpkg-deb, rpmbuild, readelf and docker (or podman: DOCKER=podman).

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DOCKER="${DOCKER:-docker}"
WORK="$(mktemp -d -t g7link-test-install-XXXXXX)"
trap 'rm -rf "${WORK}"' EXIT
DIST="${WORK}/dist"
mkdir -p "${DIST}" "${WORK}/qt"/{lib,plugins,qml}

# A private Qt that's empty, so the packages need no Qt from the system.
cp /bin/true "${WORK}/g7link-desktop"
# The agent host ships beside the app (AGENTS_BIN_PATH defaults to it).
cp /bin/true "${WORK}/g7-agents"
cat > "${WORK}/qmake" <<EOF
#!/bin/sh
case "\$2" in
    QT_INSTALL_LIBS) echo "${WORK}/qt/lib" ;;
    QT_INSTALL_PLUGINS) echo "${WORK}/qt/plugins" ;;
    QT_INSTALL_QML) echo "${WORK}/qt/qml" ;;
esac
EOF
chmod +x "${WORK}/qmake"

export BIN_PATH="${WORK}/g7link-desktop" QMAKE="${WORK}/qmake" OUT_DIR="${DIST}" VERSION=9.9.9
"${SCRIPT_DIR}/build-deb.sh" >/dev/null
"${SCRIPT_DIR}/build-rpm.sh" >/dev/null
"${SCRIPT_DIR}/build-tarball.sh" >/dev/null
cp "${SCRIPT_DIR}/install.sh" "${DIST}/install.sh"
(cd "${DIST}" && sha256sum ./*.deb ./*.rpm ./*.tar.gz | sed 's| \./| |' > SHA256SUMS.txt)
chmod -R a+rX "${WORK}"

check() {
    local name="$1" image="$2" script="$3"
    echo "--- ${name} (${image})"
    if "${DOCKER}" run --rm -v "${DIST}:/dist:ro" -e G7LINK_ASSETS_DIR=/dist "${image}" sh -euc "${script}" \
        > "${WORK}/${name}.log" 2>&1; then
        grep -E '^(\[|      [A-Z])' "${WORK}/${name}.log" || true
        echo "--- ${name}: passed"
    else
        cat "${WORK}/${name}.log"
        echo "--- ${name}: FAILED" >&2
        exit 1
    fi
}

ROOT_ROUND_TRIP='
    sh /dist/install.sh
    g7link-desktop --version >/dev/null
    g7-agents --version >/dev/null
    test -f /etc/udev/rules.d/70-g7link-uinput.rules
    mkdir -p /etc/sysctl.d
    touch /etc/sysctl.d/90-g7link-eth0.conf
    sh /dist/install.sh --uninstall
    hash -r
    ! command -v g7link-desktop
    ! command -v g7-agents
    ! test -e /etc/udev/rules.d/70-g7link-uinput.rules
    ! test -e /etc/sysctl.d/90-g7link-eth0.conf'

check deb docker.io/library/ubuntu:24.04 "${ROOT_ROUND_TRIP}"
check rpm registry.fedoraproject.org/fedora:40 "${ROOT_ROUND_TRIP}"
check tarball docker.io/library/archlinux:latest "${ROOT_ROUND_TRIP}"
check home-folder docker.io/library/ubuntu:24.04 '
    useradd -m user
    su user -c "G7LINK_ASSETS_DIR=/dist sh /dist/install.sh"
    su user -c "~/.local/bin/g7link-desktop --version" >/dev/null
    su user -c "~/.local/bin/g7-agents --version" >/dev/null
    test -f /home/user/.local/share/applications/g7link.desktop
    su user -c "G7LINK_ASSETS_DIR=/dist sh /dist/install.sh --uninstall"
    ! test -e /home/user/.local/bin/g7link-desktop
    ! test -e /home/user/.local/bin/g7-agents'
check bad-checksum docker.io/library/ubuntu:24.04 '
    mkdir /tampered && cp /dist/* /tampered/
    echo tampered >> /tampered/g7link_9.9.9_amd64.deb
    ! G7LINK_ASSETS_DIR=/tampered sh /tampered/install.sh
    ! command -v g7link-desktop'
echo "All install.sh checks passed."
