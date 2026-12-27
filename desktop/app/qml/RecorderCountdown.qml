// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import app.g7link

// The seconds left before the screen is recorded, in the middle of it. It's
// gone before the first picture is taken. A click or Esc calls it off.
Window {
    id: win

    title: qsTr("Recording starts soon")
    flags: Qt.Tool | Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint
    color: "transparent"
    width: 176
    height: 176
    x: Screen.virtualX + Math.round((Screen.width - width) / 2)
    y: Screen.virtualY + Math.round((Screen.height - height) / 2)
    visible: true
    // Without this it waits for a window around its Loader, and never shows.
    transientParent: null

    onClosing: (close) => {
        // Alt+F4, or the desktop's own close: never "record anyway".
        close.accepted = false
        Recorder.cancel()
    }

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusXl
        color: Theme.surface
        border.width: 1
        border.color: Theme.line

        focus: true
        Accessible.role: Accessible.Button
        Accessible.name: qsTr("Recording in %1. Press Escape to cancel.").arg(Recorder.count)
        Accessible.onPressAction: Recorder.cancel()
        Keys.onEscapePressed: Recorder.cancel()

        Txt {
            objectName: "count"
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.verticalCenter: parent.verticalCenter
            anchors.verticalCenterOffset: -12
            role: "displayLarge"
            size: 72
            text: Recorder.count
        }
        Txt {
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 14
            width: Math.min(implicitWidth, parent.width - 16)
            role: "bodySmall"
            muted: true
            text: qsTr("Click to cancel")
        }
        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: Recorder.cancel()
        }
    }
}
