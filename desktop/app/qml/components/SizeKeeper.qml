// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window

// Gives a window the size of what's in it, and no other. The window itself
// says nothing about its size.
Item {
    id: keeper

    required property Window window
    required property int wide
    required property int tall
    // A desktop that gives every window its place has the last word.
    property int tries: 0
    // It was seen at the size it has.
    property bool drawn: false

    visible: false
    onWideChanged: changed()
    onTallChanged: changed()
    Component.onCompleted: fit()

    // What's in it is laid out while a frame is drawn. A window that changes
    // its size then shows that frame shifted by the difference. The first one
    // can't wait: the desktop places the window by its size.
    function changed() {
        tries = 0
        if (drawn)
            Qt.callLater(keeper.fit)
        else if (window)
            fit()
    }
    // The limits make way first: it takes the new size in one step.
    function fit() {
        window.maximumWidth = Math.max(window.maximumWidth, wide)
        window.maximumHeight = Math.max(window.maximumHeight, tall)
        window.minimumWidth = Math.min(window.minimumWidth, wide)
        window.minimumHeight = Math.min(window.minimumHeight, tall)
        window.width = wide
        window.height = tall
        window.minimumWidth = window.maximumWidth = wide
        window.minimumHeight = window.maximumHeight = tall
    }

    Connections {
        target: keeper.window
        function onWidthChanged() { check.restart() }
        function onHeightChanged() { check.restart() }
        function onFrameSwapped() { keeper.drawn = true }
        function onVisibleChanged() { keeper.drawn = false }
    }
    // On Wayland the desktop's word on an older size can come in after the
    // window took this one, which undoes it.
    Timer {
        id: check
        interval: 50
        onTriggered: {
            if (keeper.tries >= 3 || (keeper.window.width === keeper.wide && keeper.window.height === keeper.tall))
                return
            keeper.tries += 1
            keeper.fit()
        }
    }
}
