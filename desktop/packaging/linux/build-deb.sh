#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds a Debian/Ubuntu .deb package for G7 Link Desktop:
#   dist/g7link_<version>_<arch>.deb

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../../.." && pwd)"
DESKTOP_DIR="${REPO_ROOT}/desktop/app"

VERSION="${VERSION:-$(awk -F'"' '/^version[[:space:]]*=[[:space:]]*"/ { print $2; exit }' "${REPO_ROOT}/Cargo.toml")}"
if [[ -z "${VERSION}" ]]; then
    echo "error: could not determine version from ${REPO_ROOT}/Cargo.toml" >&2
    exit 1
fi
# Inside the package a nightly is 1.2.3~nightly.N: `~` sorts before the
# release, as `-` does in our versions, so apt and dnf take the release over
# its nightlies. File names keep the `-`.
PKG_VERSION="$(printf '%s' "${VERSION}" | sed 's/-/~/')"

ARCH="${ARCH:-$(dpkg --print-architecture 2>/dev/null || uname -m)}"
case "${ARCH}" in
    x86_64|amd64) DEB_ARCH="amd64" ;;
    aarch64|arm64) DEB_ARCH="arm64" ;;
    *) DEB_ARCH="${ARCH}" ;;
esac

# Locate Qt 6 qmake if available so we can bundle a private Qt 6.12+ runtime
# when built against a non-system Qt SDK (e.g. aqtinstall on Ubuntu 24.04).
if [[ -z "${QMAKE:-}" ]]; then
    if [[ -n "${QT_ROOT_DIR:-}" && -x "${QT_ROOT_DIR}/bin/qmake" ]]; then
        export QMAKE="${QT_ROOT_DIR}/bin/qmake"
    elif [[ -x "${REPO_ROOT}/.qt6-sysroot/6.12.0/gcc_64/bin/qmake" ]]; then
        export QMAKE="${REPO_ROOT}/.qt6-sysroot/6.12.0/gcc_64/bin/qmake"
    fi
fi

BIN_PATH="${BIN_PATH:-${REPO_ROOT}/target/release/g7link-desktop}"
if [[ ! -f "${BIN_PATH}" ]]; then
    echo "Building g7link-desktop (release)..."
    (cd "${REPO_ROOT}" && cargo build --release -p g7link-desktop)
fi
# The agent host (g7-agents), shipped when it was built.
AGENTS_BIN_PATH="${AGENTS_BIN_PATH:-$(dirname "${BIN_PATH}")/g7-agents}"

STAGE_DIR="$(mktemp -d -t g7link-deb-XXXXXX)"
trap 'rm -rf "${STAGE_DIR}"' EXIT

PKG_ROOT="${STAGE_DIR}/g7link_${VERSION}_${DEB_ARCH}"
mkdir -p \
    "${PKG_ROOT}/DEBIAN" \
    "${PKG_ROOT}/usr/bin" \
    "${PKG_ROOT}/usr/lib/g7link" \
    "${PKG_ROOT}/usr/share/g7link" \
    "${PKG_ROOT}/usr/share/applications" \
    "${PKG_ROOT}/usr/share/metainfo" \
    "${PKG_ROOT}/usr/share/icons/hicolor/256x256/apps" \
    "${PKG_ROOT}/usr/share/icons/hicolor/512x512/apps" \
    "${PKG_ROOT}/usr/share/icons/hicolor/scalable/apps"

install -m 0755 "${BIN_PATH}" "${PKG_ROOT}/usr/lib/g7link/g7link-desktop"
for adapter in "$(dirname "${BIN_PATH}")"/libg7link-video-ffmpeg*.so; do
    [[ ! -f "${adapter}" ]] || install -m 0755 "${adapter}" "${PKG_ROOT}/usr/lib/g7link/"
done
if [[ -f "${AGENTS_BIN_PATH}" ]]; then
    install -m 0755 "${AGENTS_BIN_PATH}" "${PKG_ROOT}/usr/lib/g7link/g7-agents"
    ln -s ../lib/g7link/g7-agents "${PKG_ROOT}/usr/bin/g7-agents"
fi
cat > "${PKG_ROOT}/usr/bin/g7link-desktop" <<'EOF'
#!/usr/bin/env sh
if [ -d /usr/lib/g7link/lib ]; then
    export LD_LIBRARY_PATH="/usr/lib/g7link/lib${LD_LIBRARY_PATH:+:${LD_LIBRARY_PATH}}"
    export QT_PLUGIN_PATH="/usr/lib/g7link/plugins${QT_PLUGIN_PATH:+:${QT_PLUGIN_PATH}}"
    export QML2_IMPORT_PATH="/usr/lib/g7link/qml${QML2_IMPORT_PATH:+:${QML2_IMPORT_PATH}}"
fi
exec /usr/lib/g7link/g7link-desktop "$@"
EOF
chmod 0755 "${PKG_ROOT}/usr/bin/g7link-desktop"

for qm in "$(dirname "${BIN_PATH}")"/g7link_*.qm; do
    if [[ -f "${qm}" ]]; then
        install -m 0644 "${qm}" "${PKG_ROOT}/usr/share/g7link/$(basename "${qm}")"
    fi
done

install -m 0644 "${SCRIPT_DIR}/g7link.desktop" "${PKG_ROOT}/usr/share/applications/g7link.desktop"
install -m 0644 "${SCRIPT_DIR}/org.g7link.desktop.metainfo.xml" "${PKG_ROOT}/usr/share/metainfo/org.g7link.desktop.metainfo.xml"

if [[ -f "${REPO_ROOT}/assets/brand/icon-512.png" ]]; then
    install -m 0644 "${REPO_ROOT}/assets/brand/icon-512.png" "${PKG_ROOT}/usr/share/icons/hicolor/512x512/apps/g7link.png"
    install -m 0644 "${REPO_ROOT}/assets/brand/icon-512.png" "${PKG_ROOT}/usr/share/icons/hicolor/256x256/apps/g7link.png"
fi
if [[ -f "${REPO_ROOT}/assets/brand/icon.svg" ]]; then
    install -m 0644 "${REPO_ROOT}/assets/brand/icon.svg" "${PKG_ROOT}/usr/share/icons/hicolor/scalable/apps/g7link.svg"
fi
# The licence, and the notices for the other companies' and projects' logos
# the app shows (Settings, About shows the same TRADEMARKS.md).
install -D -m 0644 "${REPO_ROOT}/LICENSE" "${PKG_ROOT}/usr/share/doc/g7link/LICENSE"
install -D -m 0644 "${REPO_ROOT}/TRADEMARKS.md" "${PKG_ROOT}/usr/share/doc/g7link/TRADEMARKS.md"

# With the apt source's public key, the package adds that source when it's installed,
# so apt upgrade brings new versions (postinst below).
APT_KEY="${APT_KEY:-${SCRIPT_DIR}/g7link-archive-keyring.asc}"
APT_URI="${APT_URI:-https://github.com/Astraque-Softwares-Ltd/g7link/releases/}"
if [[ -f "${APT_KEY}" ]]; then
    install -D -m 0644 "${APT_KEY}" "${PKG_ROOT}/usr/share/keyrings/g7link-archive-keyring.asc"
fi

QT_DEPENDS=""
bundle_private_qt_if_needed() {
    local qmake_bin="${QMAKE:-}"
    if [[ -z "${qmake_bin}" || ! -x "${qmake_bin}" ]]; then
        QT_DEPENDS=", libqt6core6t64 | libqt6core6, libqt6gui6, libqt6widgets6, libqt6qml6, libqt6quick6, libqt6network6, libqt6opengl6, libqt6dbus6, libqt6svg6, qml6-module-qtquick, qml6-module-qtquick-window, qml6-module-qtquick-controls, qml6-module-qtquick-layouts, qml6-module-qtqml-workerscript"
        return 0
    fi
    local qt_libs qt_plugins qt_qml
    qt_libs="$("${qmake_bin}" -query QT_INSTALL_LIBS 2>/dev/null || true)"
    qt_plugins="$("${qmake_bin}" -query QT_INSTALL_PLUGINS 2>/dev/null || true)"
    qt_qml="$("${qmake_bin}" -query QT_INSTALL_QML 2>/dev/null || true)"
    if [[ -z "${qt_libs}" || "${qt_libs}" == /usr/* ]]; then
        QT_DEPENDS=", libqt6core6t64 | libqt6core6, libqt6gui6, libqt6widgets6, libqt6qml6, libqt6quick6, libqt6network6, libqt6opengl6, libqt6dbus6, libqt6svg6, qml6-module-qtquick, qml6-module-qtquick-window, qml6-module-qtquick-controls, qml6-module-qtquick-layouts, qml6-module-qtqml-workerscript"
        return 0
    fi

    echo "Bundling private Qt runtime from ${qt_libs} into /usr/lib/g7link..."
    local dest="${PKG_ROOT}/usr/lib/g7link"
    mkdir -p "${dest}/lib" "${dest}/plugins" "${dest}/qml"

    local pattern
    for pattern in \
        "libQt6Core.so*" \
        "libQt6Gui.so*" \
        "libQt6Widgets.so*" \
        "libQt6Qml*.so*" \
        "libQt6Quick*.so*" \
        "libQt6Network.so*" \
        "libQt6OpenGL.so*" \
        "libQt6Svg.so*" \
        "libQt6DBus.so*" \
        "libQt6XcbQpa.so*" \
        "libQt6WaylandClient.so*" \
        "libQt6WaylandEglClientHwIntegration.so*" \
        "libQt6WlShellIntegration.so*" \
        "libQt6ShaderTools.so*" \
        "libQt6LabsFolderListModel.so*" \
        "libicui18n.so*" \
        "libicuuc.so*" \
        "libicudata.so*"
    do
        compgen -G "${qt_libs}/${pattern}" >/dev/null && cp -a "${qt_libs}"/${pattern} "${dest}/lib/" || true
    done
    # Caught by the patterns above but unused, and they need Qt modules that
    # aren't bundled (Sql, Test).
    rm -f "${dest}"/lib/libQt6QmlLocalStorage.so* "${dest}"/lib/libQt6QuickTest.so*

    if [[ -n "${qt_plugins}" && -d "${qt_plugins}" ]]; then
        local plug_dir
        for plug_dir in \
            platforms \
            platformthemes \
            wayland-decoration-client \
            wayland-graphics-integration-client \
            wayland-shell-integration \
            xcbglintegrations \
            imageformats \
            iconengines \
            tls
        do
            if [[ -d "${qt_plugins}/${plug_dir}" ]]; then
                cp -a "${qt_plugins}/${plug_dir}" "${dest}/plugins/"
            fi
        done
    fi

    if [[ -n "${qt_qml}" && -d "${qt_qml}" ]]; then
        local qml_dir
        for qml_dir in QtQuick QtQml QtCore Qt; do
            if [[ -d "${qt_qml}/${qml_dir}" ]]; then
                cp -a "${qt_qml}/${qml_dir}" "${dest}/qml/"
            fi
        done
    fi

    cat > "${dest}/qt.conf" <<'QTEOF'
[Paths]
Prefix = .
Libraries = lib
Plugins = plugins
Qml2Imports = qml
QTEOF
}

bundle_private_qt_if_needed

# The phone makers' and distributions' marks are SVG files: on the system's
# Qt they need its SVG image plugin, which Debian and Ubuntu package apart.
# A bundled Qt carries its own (plugins/imageformats).
QT_RECOMMENDS=""
if [[ -n "${QT_DEPENDS}" ]]; then
    QT_RECOMMENDS=", qt6-svg-plugins"
fi

# What the app and a bundled Qt load from the system: Qt itself needs EGL,
# GLib and Kerberos (Qt Network), its X11 plugin the xcb libraries, its
# Wayland plugin the Wayland ones. CI installs the .deb in a clean Ubuntu and
# checks the bundled libraries and these plugins find everything.
BASE_DEPENDS="libc6, libgcc-s1, libstdc++6, zlib1g, libzstd1, libbrotli1, libglib2.0-0t64 | libglib2.0-0, libgssapi-krb5-2, libdbus-1-3, libfontconfig1, libfreetype6, libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcb1, libxcb-cursor0, libxcb-glx0, libxcb-icccm4, libxcb-image0, libxcb-keysyms1, libxcb-randr0, libxcb-render0, libxcb-render-util0, libxcb-shape0, libxcb-shm0, libxcb-sync1, libxcb-util1, libxcb-xfixes0, libxcb-xkb1, libwayland-client0, libwayland-cursor0, libwayland-egl1"
if [[ -n "${QT_DEPENDS}" ]]; then
    # The system's Qt packages bring their own.
    BASE_DEPENDS="libc6, libgcc-s1, libstdc++6, libgl1, libx11-6, libxcb1, libxkbcommon0, libwayland-client0, libfontconfig1, libfreetype6, libdbus-1-3"
fi

INSTALLED_SIZE="$(du -sk "${PKG_ROOT}/usr" | awk '{print $1}')"

cat > "${PKG_ROOT}/DEBIAN/control" <<EOF
Package: g7link
Version: ${PKG_VERSION}
Section: net
Priority: optional
Architecture: ${DEB_ARCH}
Installed-Size: ${INSTALLED_SIZE}
Depends: ${BASE_DEPENDS}${QT_DEPENDS}
Recommends: fuse3, curl | wget, libavcodec62 | libavcodec61 | libavcodec60, libopenh264-8 | libopenh264-7 | libopenh264-6, va-driver-all | va-driver, gstreamer1.0-tools, gstreamer1.0-pipewire, gstreamer1.0-plugins-base, pulseaudio-utils, pipewire-bin, libpipewire-0.3-0t64 | libpipewire-0.3-0, libxtst6, libxext6, libxfixes3, libxcomposite1, libxrandr2, wl-clipboard, xclip, xdg-utils, bluez, pkexec | policykit-1${QT_RECOMMENDS}
Suggests: v4l2loopback-dkms, ffmpeg, network-manager
Maintainer: Astraque Softwares Ltd <https://github.com/Astraque-Softwares-Ltd/g7link>
Homepage: https://github.com/Astraque-Softwares-Ltd/g7link
Description: Connect your Android phone and Linux PC over LAN
 G7 Link links your Android phone and Linux desktop over your local
 network with end-to-end encryption, clipboard sync, notification
 mirroring, file transfer, screen/camera/audio streaming, and SMS/calls.
EOF

# The source is added once, by the first version that has its key. Whoever deletes or
# turns it off keeps it that way through later versions; removing the package removes it.
cat > "${PKG_ROOT}/DEBIAN/postinst" <<EOF
#!/bin/sh
set -e
key=/usr/share/keyrings/g7link-archive-keyring.asc
source=/etc/apt/sources.list.d/g7link.sources
added=/var/lib/g7link/apt-source-added
if [ "\$1" = configure ] && [ -f "\$key" ] && [ -d /etc/apt/sources.list.d ] && [ ! -e "\$added" ]; then
    if ! grep -rqsF "${APT_URI}" /etc/apt/sources.list /etc/apt/sources.list.d; then
        cat > "\$source.new" <<'SOURCE'
# G7 Link's new versions, with apt upgrade. Delete this file to stop that;
# it isn't added again.
Types: deb
URIs: ${APT_URI}
Suites: latest/download/
Architectures: ${DEB_ARCH}
Signed-By: /usr/share/keyrings/g7link-archive-keyring.asc
SOURCE
        chmod 0644 "\$source.new"
        mv "\$source.new" "\$source"
    fi
    mkdir -p /var/lib/g7link
    : > "\$added"
fi
EOF
cat >> "${PKG_ROOT}/DEBIAN/postinst" <<'EOF'
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
exit 0
EOF
chmod 0755 "${PKG_ROOT}/DEBIAN/postinst"

cat > "${PKG_ROOT}/DEBIAN/postrm" <<'EOF'
#!/bin/sh
set -e
if [ "$1" = remove ] || [ "$1" = purge ]; then
    rm -f /etc/apt/sources.list.d/g7link.sources /var/lib/g7link/apt-source-added
    rmdir /var/lib/g7link 2>/dev/null || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
exit 0
EOF
chmod 0755 "${PKG_ROOT}/DEBIAN/postrm"

OUT_DIR="${OUT_DIR:-${REPO_ROOT}/dist}"
mkdir -p "${OUT_DIR}"
OUT_DEB="${OUT_DIR}/g7link_${VERSION}_${DEB_ARCH}.deb"

dpkg-deb --root-owner-group --build "${PKG_ROOT}" "${OUT_DEB}"
echo "Built ${OUT_DEB}"
