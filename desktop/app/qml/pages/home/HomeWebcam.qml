// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import app.g7link

// The phone's camera on Home while this PC uses it as a webcam.
Column {
    id: webcamHomeCard

    required property HomeDevice phone

    spacing: 8
    readonly property bool previewWanted: webcamHomeCard.phone.webcamHere && visible && webcamHomeCard.phone.visible
        && webcamHomeCard.Window.window !== null && webcamHomeCard.Window.window.visible
        && webcamHomeCard.Window.window.visibility !== Window.Minimized
    onPreviewWantedChanged: Webcam.setPreviewVisible("home", previewWanted)
    Component.onCompleted: Webcam.setPreviewVisible("home", previewWanted)
    Component.onDestruction: Webcam.setPreviewVisible("home", false)
    Item {
        width: parent.width
        height: 24
        Txt {
            anchors.left: parent.left
            anchors.right: webcamStop.left
            anchors.verticalCenter: parent.verticalCenter
            role: "label"
            muted: true
            text: Webcam.statusText.length > 0 ? Webcam.statusText : qsTr("Webcam")
        }
        TextAction {
            id: webcamStop
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("Stop")
            onClicked: Webcam.stop()
        }
    }
    Rectangle {
        width: parent.width
        height: Math.round(width * 9 / 16)
        radius: Theme.rowRadius
        color: "#0e0e10"
        clip: true
        VideoView {
            anchors.fill: parent
            stream: "webcam"
        }
    }
    Flow {
        width: parent.width
        spacing: 4
        Segmented {
            options: [
                { value: "back", label: qsTr("Back") },
                { value: "front", label: qsTr("Front") }
            ]
            value: Webcam.camera
            onPicked: (v) => Webcam.setCamera(v)
        }
        Segmented {
            // 4K only when the phone's camera in use can stream it.
            options: [
                { value: "720", label: "720p" },
                { value: "1080", label: "1080p" }
            ].concat(Webcam.uhd ? [{ value: "2160", label: "4K" }] : [])
            value: String(Webcam.height)
            onPicked: (v) => Webcam.setResolution(Number(v))
        }
        TextAction {
            text: qsTr("Mirror")
            selected: Webcam.mirror
            onClicked: Webcam.setMirrorImage(!Webcam.mirror)
        }
    }
}
