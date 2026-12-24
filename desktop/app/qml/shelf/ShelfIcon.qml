// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// A small bare-glyph button on a card or row.
Rectangle {
    id: si
    property string iconPath
    property string label
    readonly property bool hovered: siMouse.containsMouse
    signal activated
    anchors.verticalCenter: parent ? parent.verticalCenter : undefined
    width: 24; height: 24
    radius: Theme.radiusSm
    color: siMouse.containsMouse ? Theme.selection : Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.72)
    Accessible.role: Accessible.Button
    Accessible.name: label
    Icon {
        anchors.centerIn: parent
        width: 14; height: 14
        path: si.iconPath
        color: Theme.surfaceContent
    }
    MouseArea {
        id: siMouse
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: si.activated()
    }
}
