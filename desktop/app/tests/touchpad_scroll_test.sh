#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
stage="$(mktemp -d -t g7link-touchpad-scroll-XXXXXX)"
trap 'rm -rf "${stage}"' EXIT

modules="Core Gui Qml Quick Test"
if [ -n "${QT_ROOT_DIR:-}" ]; then
    qt_cflags="-I${QT_ROOT_DIR}/include"
    qt_libs="-L${QT_ROOT_DIR}/lib -Wl,-rpath,${QT_ROOT_DIR}/lib"
    for module in ${modules}; do
        # pkg-config names the modules too: Qt Test leaves out what is for windows without it.
        qt_cflags="${qt_cflags} -I${QT_ROOT_DIR}/include/Qt${module} -DQT_${module^^}_LIB"
        qt_libs="${qt_libs} -lQt6${module}"
    done
    moc="${QT_ROOT_DIR}/libexec/moc"
else
    # shellcheck disable=SC2046,SC2086
    set -- $(printf 'Qt6%s ' ${modules})
    qt_cflags="$(pkg-config --cflags "$@")"
    qt_libs="$(pkg-config --libs "$@")"
    moc="$(pkg-config --variable=libexecdir Qt6Core)/moc"
fi

cp "${root}/qml/components/TouchpadGlide.qml" "${stage}/"
cat > "${stage}/Page.qml" <<'QML'
import QtQuick
Flickable {
    id: page
    width: 400; height: 400
    contentHeight: 8000
    boundsBehavior: Flickable.StopAtBounds
    flickDeceleration: 1500
    Rectangle { width: 400; height: 8000; color: "gray" }
    TouchpadGlide { view: page }
}
QML

"${moc}" "${root}/tests/touchpad_scroll_test.cpp" -o "${stage}/touchpad_scroll_test.moc"
# shellcheck disable=SC2086
g++ -std=c++17 -Wall -Wextra -Werror -fPIC -g ${qt_cflags} -I"${root}/cpp" -I"${stage}" \
    -DPAGE="\"${stage}/Page.qml\"" "${root}/tests/touchpad_scroll_test.cpp" "${root}/cpp/touchpad_scroll.cpp" \
    ${qt_libs} -o "${stage}/test"
QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software "${stage}/test"
