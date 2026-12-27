// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// What something is, on a pill under it, or above it where there's no room.
// Always in the window's top layer: its position is worked out there before
// it shows (attached to `of` until visible, it came out at the window's
// top-left corner).
Rectangle {
    id: tip
    required property Item of
    property string text
    property bool shown: false
    // Held back without being taken away, as while its button is pressed.
    property bool allowed: true

    parent: of.Window.contentItem ? of.Window.contentItem : of
    onParentChanged: if (shown) reposition()
    z: 1000
    visible: opacity > 0 && text.length > 0
    opacity: shown && allowed ? 1 : 0
    Behavior on opacity { enabled: !Theme.reduceMotion; NumberAnimation { duration: Theme.fadeFast } }
    width: Math.min(tipText.implicitWidth + 18, 300)
    height: tipText.implicitHeight + 10
    radius: Theme.radiusSm
    color: Theme.surfaceContainerHighest
    border.width: 1
    border.color: Theme.outlineVariant
    onWidthChanged: if (shown) reposition()

    function show() {
        reposition()
        shown = true
        autoHide.restart()
    }
    function hide() {
        shown = false
        autoHide.stop()
    }
    function reposition() {
        const host = parent
        if (!host || host.width <= 0 || host.height <= 0)
            return
        const below = of.mapToItem(host, of.width / 2, of.height + 6)
        const above = of.mapToItem(host, of.width / 2, -height - 6)
        const maxX = Math.max(8, host.width - width - 8)
        x = Math.round(Math.max(8, Math.min(maxX, below.x - width / 2)))
        y = Math.round((below.y + height + 8 <= host.height) ? below.y : Math.max(8, above.y))
    }

    Timer {
        id: autoHide
        interval: 2400
        onTriggered: tip.shown = false
    }
    Txt {
        id: tipText
        anchors.centerIn: parent
        width: Math.min(implicitWidth, 282)
        elide: Text.ElideRight
        role: "caption"
        color: Theme.surfaceContent
        text: tip.text
    }
}
