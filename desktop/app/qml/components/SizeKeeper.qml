// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window

// Keeps a window that's as large as what's in it at that size. On Wayland the
// desktop's word on an older size can come in after the window took this one,
// which undoes it.
Item {
    id: keeper

    required property Window window
    required property int wide
    required property int tall
    // A desktop that gives every window its place has the last word.
    property int tries: 0

    visible: false
    onWideChanged: tries = 0
    onTallChanged: tries = 0

    Connections {
        target: keeper.window
        function onWidthChanged() { check.restart() }
        function onHeightChanged() { check.restart() }
    }
    Timer {
        id: check
        interval: 50
        onTriggered: {
            if (keeper.tries >= 3 || (keeper.window.width === keeper.wide && keeper.window.height === keeper.tall))
                return
            keeper.tries += 1
            keeper.window.width = Qt.binding(() => keeper.wide)
            keeper.window.height = Qt.binding(() => keeper.tall)
        }
    }
}
