#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds tools/marks/render.cpp against QtGui (once, into target/marks-render) and runs it.
#
#   tools/marks/render.sh --size <file>
#   tools/marks/render.sh --render <file> <out> <box> [<background>]
#
# The SVG and WebP image plugins must be installed (Debian and Ubuntu: qt6-svg-plugins,
# qt6-image-formats-plugins). Run the first call through the shared build wrapper: it compiles.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "${here}/../.." && pwd)"
stage="${root}/target/marks-render"
bin="${stage}/render"

if [ ! -x "${bin}" ] || [ "${here}/render.cpp" -nt "${bin}" ]; then
    if [ -n "${QT_ROOT_DIR:-}" ]; then
        qt_cflags="-I${QT_ROOT_DIR}/include -I${QT_ROOT_DIR}/include/QtCore -I${QT_ROOT_DIR}/include/QtGui"
        qt_libs="-L${QT_ROOT_DIR}/lib -Wl,-rpath,${QT_ROOT_DIR}/lib -lQt6Gui -lQt6Core"
    else
        qt_cflags="$(pkg-config --cflags Qt6Gui)"
        qt_libs="$(pkg-config --libs Qt6Gui)"
    fi
    mkdir -p "${stage}"
    # shellcheck disable=SC2086
    g++ -std=c++17 -O2 -Wall -Wextra -Werror -fPIC \
        ${qt_cflags} "${here}/render.cpp" ${qt_libs} -o "${bin}.new"
    mv "${bin}.new" "${bin}"
fi

QT_QPA_PLATFORM=offscreen exec "${bin}" "$@"
