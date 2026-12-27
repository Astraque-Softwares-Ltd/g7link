// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import app.g7link

// Click-through, always-on-top laser pointer dot controlled by a paired phone
// in presentation mode (docs/protocol/remote.md).
Window {
    id: overlay

    flags: Qt.Tool | Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint
        | Qt.WindowTransparentForInput | Qt.WindowDoesNotAcceptFocus
    color: "transparent"
    width: 56
    height: 56
    // On Wayland it would stay where the desktop put it.
    visible: dotRoot.opacity > 0.01 && Qt.platform.pluginName !== "wayland"
    // Without this it waits for a window around its Loader, and never shows.
    transientParent: null

    x: Math.round(Screen.virtualX + AppController.laserX * Math.max(1, Screen.width) - width / 2)
    y: Math.round(Screen.virtualY + AppController.laserY * Math.max(1, Screen.height) - height / 2)

    Item {
        id: dotRoot
        anchors.fill: parent
        opacity: AppController.laserActive ? 1.0 : 0.0
        Behavior on opacity {
            NumberAnimation {
                duration: Theme.reduceMotion ? 0 : 160
                easing.type: Easing.OutCubic
            }
        }

        Rectangle {
            anchors.centerIn: parent
            width: 48
            height: 48
            radius: 24
            color: Theme.accent
            opacity: 0.28
        }

        Rectangle {
            anchors.centerIn: parent
            width: 28
            height: 28
            radius: 14
            color: Theme.accent
            opacity: 0.58
        }

        Rectangle {
            anchors.centerIn: parent
            width: 14
            height: 14
            radius: 7
            color: Theme.accent
            border.width: 2
            border.color: "#FFFFFF"
        }
    }
}
