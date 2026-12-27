// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import app.g7link

// What a recording can do while it runs, on a small bar. Only for one it can't
// get into: of a window, or of the camera (`Recorder.apart`).
Window {
    id: win

    readonly property bool paused: Recorder.phase === "paused"
    // The button the pointer or the keyboard is on says what it does in the
    // time's place: there's no room for a tip in a window this small.
    readonly property Item told: buttons.children.find((b) => b.visible && b.told === true) || null

    title: qsTr("Recording")
    flags: Qt.Tool | Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint
    color: "transparent"
    readonly property int wide: row.width + 20
    width: wide
    height: 48
    minimumWidth: wide
    maximumWidth: wide
    minimumHeight: 48
    maximumHeight: 48
    // Where the desktop lets an app choose.
    x: Screen.virtualX + Math.round((Screen.width - width) / 2)
    y: Screen.virtualY + Screen.desktopAvailableHeight - height - 24
    visible: true
    // Without this it waits for a window around its Loader, and never shows.
    transientParent: null

    function time(seconds) {
        const two = (n) => String(n).padStart(2, "0")
        const hours = Math.floor(seconds / 3600)
        const rest = two(Math.floor(seconds / 60) % 60) + ":" + two(seconds % 60)
        return hours > 0 ? hours + ":" + rest : rest
    }

    onClosing: (close) => {
        // Alt+F4, or the desktop's own close: the recording goes on, or it
        // would be lost or in the way without a word.
        close.accepted = false
        Recorder.open()
    }

    SizeKeeper { window: win; wide: win.wide; tall: 48 }

    component Act: IconButton {
        readonly property bool told: hovered || Theme.focusVisible(this)
        tips: false
    }

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusXl
        color: Theme.surface
        border.width: 1
        border.color: Theme.line

        DragHandler {
            target: null
            onActiveChanged: if (active) win.startSystemMove()
        }

        Row {
            id: row
            x: 10
            height: parent.height
            spacing: 6

            Item {
                width: 146
                height: parent.height
                Rectangle {
                    id: dot
                    objectName: "dot"
                    x: 6
                    anchors.verticalCenter: parent.verticalCenter
                    width: 10; height: 10; radius: 5
                    color: win.paused ? Theme.tintAmber : Theme.tintRed
                }
                Txt {
                    objectName: "says"
                    anchors.left: dot.right
                    anchors.leftMargin: 10
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    font.features: ({ "tnum": 1 })
                    weight: win.told ? 400 : 500
                    role: win.told ? "bodySmall" : "body"
                    text: win.told ? win.told.label
                        : win.paused ? qsTr("%1 · paused").arg(win.time(Recorder.seconds)) : win.time(Recorder.seconds)
                    color: Recorder.trouble.length > 0 && !win.told ? Theme.tintAmber : Theme.surfaceContent
                    Accessible.role: Accessible.StaticText
                    Accessible.name: Recorder.trouble.length > 0 ? text + ". " + Recorder.trouble : text
                }
            }
            Row {
                id: buttons
                anchors.verticalCenter: parent.verticalCenter
                spacing: 2
                Act {
                    objectName: "barStop"
                    iconPath: Icons.stopSquare
                    iconColor: Theme.tintRed
                    label: qsTr("Stop and save")
                    onClicked: Recorder.stop()
                }
                Act {
                    objectName: "barPause"
                    iconPath: win.paused ? Icons.play : Icons.pause
                    label: win.paused ? qsTr("Resume") : qsTr("Pause")
                    onClicked: win.paused ? Recorder.resume() : Recorder.pause()
                }
                Act {
                    objectName: "barMute"
                    visible: Recorder.hears
                    iconPath: Recorder.muted ? Icons.micOff : Icons.mic
                    iconColor: Recorder.muted ? Theme.tintAmber : Theme.surfaceContentVariant
                    label: Recorder.muted ? qsTr("Microphone on") : qsTr("Microphone off")
                    onClicked: Recorder.mute(!Recorder.muted)
                }
                Act {
                    objectName: "barCamera"
                    visible: Recorder.camera.length > 0
                    iconPath: Recorder.camera === "nothing" ? Icons.camera : Icons.person
                    label: Recorder.camera === "bubble" ? qsTr("Only the camera")
                        : Recorder.camera === "whole" ? qsTr("Hide the camera") : qsTr("Show the camera")
                    onClicked: Recorder.nextCamera()
                }
                Act {
                    objectName: "barMore"
                    iconPath: Icons.more
                    label: qsTr("More")
                    onClicked: Recorder.open()
                }
            }
        }
    }
}
