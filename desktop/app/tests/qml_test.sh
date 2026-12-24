#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs the desktop app's QML component tests off screen: the ones named, or
# every tests/qml/tst_*.qml. They import a module made of the app's QML and
# the stand-ins in tests/qml/stubs, and see the resources the app compiles
# in: its fonts, the phone makers' and distributions' marks, TRADEMARKS.md.
# With G7LINK_QML_SHOTS set to a folder, tests that take pictures save them
# there.
#
#   desktop/app/tests/qml_test.sh desktop/app/tests/qml/tst_devicemark.qml
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
repo="$(cd "${root}/../.." && pwd)"
stage="$(mktemp -d -t g7link-qml-test-XXXXXX)"
trap 'rm -rf "${stage}"' EXIT

if [ -n "${QT_ROOT_DIR:-}" ]; then
    qt_cflags="-I${QT_ROOT_DIR}/include"
    for module in QtCore QtGui QtQml QtQuick QtQuickTest; do
        qt_cflags="${qt_cflags} -I${QT_ROOT_DIR}/include/${module}"
    done
    qt_libs="-L${QT_ROOT_DIR}/lib -Wl,-rpath,${QT_ROOT_DIR}/lib -lQt6QuickTest -lQt6Test -lQt6Quick -lQt6Qml -lQt6Gui -lQt6Core"
    qt_tools="${QT_ROOT_DIR}/libexec"
else
    qt_cflags="$(pkg-config --cflags Qt6QuickTest Qt6Quick Qt6Qml Qt6Gui Qt6Core)"
    qt_libs="$(pkg-config --libs Qt6QuickTest Qt6Quick Qt6Qml Qt6Gui Qt6Core)"
    qt_tools="$(pkg-config --variable=libexecdir Qt6Core)"
fi

# The module app.g7link: the app's QML files and the stubs side by side.
module="${stage}/qml/app/g7link"
mkdir -p "${module}"
cp "${root}"/qml/*.qml "${root}"/qml/components/*.qml "${root}"/qml/pages/*.qml \
    "${root}"/qml/pages/*/*.qml "${root}"/qml/shelf/*.qml "${root}"/qml/main/*.qml \
    "${root}"/tests/qml/stubs/*.qml "${module}/"
{
    echo "module app.g7link"
    for file in "${module}"/*.qml; do
        name="$(basename "${file}" .qml)"
        if grep -q '^pragma Singleton' "${file}"; then
            echo "singleton ${name} 1.0 ${name}.qml"
        else
            echo "${name} 1.0 ${name}.qml"
        fi
    done
} > "${module}/qmldir"

# The resources, under the paths the app gives them (build.rs).
{
    echo "<RCC>"
    echo "  <qresource prefix=\"/fonts\">"
    for font in "${repo}"/assets/fonts/*.ttf; do
        echo "    <file alias=\"$(basename "${font}")\">${font}</file>"
    done
    echo "  </qresource>"
    for kind in makers distros; do
        echo "  <qresource prefix=\"/marks/${kind}\">"
        for mark in "${repo}/assets/marks/${kind}"/*.svg "${repo}/assets/marks/${kind}"/*.png; do
            [ -f "${mark}" ] && echo "    <file alias=\"$(basename "${mark}")\">${mark}</file>"
        done
        echo "  </qresource>"
    done
    echo "  <qresource prefix=\"/docs\">"
    echo "    <file alias=\"TRADEMARKS.md\">${repo}/TRADEMARKS.md</file>"
    echo "  </qresource>"
    echo "</RCC>"
} > "${stage}/resources.qrc"

"${qt_tools}/moc" "${root}/tests/qml_test.cpp" -o "${stage}/qml_test.moc"
"${qt_tools}/rcc" "${stage}/resources.qrc" -o "${stage}/qrc_resources.cpp"
# shellcheck disable=SC2086
g++ -std=c++17 -Wall -Wextra -Werror -fPIC ${qt_cflags} -I"${stage}" \
    "${root}/tests/qml_test.cpp" "${stage}/qrc_resources.cpp" ${qt_libs} -o "${stage}/test"

if [ "$#" -eq 0 ]; then
    set -- "${root}"/tests/qml/tst_*.qml
fi
status=0
for test in "$@"; do
    QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
        "${stage}/test" -import "${stage}/qml" -input "${test}" || status=1
done
exit "${status}"
