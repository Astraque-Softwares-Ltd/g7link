// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Shapes
import app.g7link

// ---- The drop zone, which becomes the 3-second "Sending… Undo" bar ----
Item {
    id: dropZone
    height: 60

    // Something is being dragged over the Shelf.
    required property bool containsDrag
    required property bool online
    required property string targetPhoneName
    required property bool justDropped
    required property bool undoPending
    required property bool undoCancelled
    required property real undoProgress
    required property string pendingLabel

    signal undoRequested()

    readonly property bool lit: dropZone.containsDrag || dropZone.undoPending

    Accessible.role: Accessible.StaticText
    Accessible.name: dropZone.undoPending ? undoText.text : dropLabel.text

    Rectangle {
        anchors.fill: parent
        radius: 10
        color: dropZone.lit ? Theme.raised : "transparent"
        Behavior on color { enabled: !Theme.reduceMotion; ColorAnimation { duration: Theme.fadeFast } }
    }
    Shape {
        anchors.fill: parent
        preferredRendererType: Shape.CurveRenderer
        ShapePath {
            strokeColor: dropZone.lit ? Theme.accent : Theme.outline
            strokeWidth: 1
            strokeStyle: dropZone.lit ? ShapePath.SolidLine : ShapePath.DashLine
            dashPattern: [4, 3]
            fillColor: "transparent"
            PathRectangle {
                x: 0.5; y: 0.5
                width: dropZone.width - 1
                height: dropZone.height - 1
                radius: 10
            }
        }
    }

    // Waiting to drop, just dropped, or cancelled.
    Column {
        anchors.centerIn: parent
        width: parent.width - 24
        visible: !dropZone.undoPending
        spacing: 2
        Txt {
            id: dropLabel
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            role: "bodySmall"
            color: dropZone.containsDrag || dropZone.justDropped ? Theme.surfaceContent : Theme.surfaceContentVariant
            text: dropZone.containsDrag
                ? qsTr("Release to send to %1").arg(dropZone.targetPhoneName)
                : (dropZone.justDropped
                    ? (dropZone.online
                        ? qsTr("Sent to %1").arg(dropZone.targetPhoneName)
                        : qsTr("Queued for %1").arg(dropZone.targetPhoneName))
                    : (dropZone.undoCancelled
                        ? qsTr("Send cancelled")
                        : qsTr("Drop files here to send them to the phone")))
        }
        Txt {
            width: parent.width
            visible: !dropZone.containsDrag && !dropZone.justDropped && !dropZone.undoCancelled
            horizontalAlignment: Text.AlignHCenter
            role: "caption"
            muted: true
            text: qsTr("Flick a card up to send it, or drag it out")
        }
    }

    // "Sending to <phone>…" with Undo, and the countdown along the bottom.
    Item {
        anchors.fill: parent
        anchors.leftMargin: 12
        anchors.rightMargin: 8
        visible: dropZone.undoPending

        Icon {
            id: undoGlyph
            anchors.verticalCenter: parent.verticalCenter
            width: 16; height: 16
            path: Icons.send
            color: Theme.tintAmber
        }
        Txt {
            id: undoText
            anchors.left: undoGlyph.right
            anchors.leftMargin: 10
            anchors.right: undoBtn.left
            anchors.rightMargin: 8
            anchors.verticalCenter: parent.verticalCenter
            role: "bodySmall"
            text: dropZone.pendingLabel.length > 0
                ? qsTr("Sending %1 to %2…").arg(dropZone.pendingLabel).arg(dropZone.targetPhoneName)
                : qsTr("Sending to %1…").arg(dropZone.targetPhoneName)
        }
        Button {
            id: undoBtn
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            variant: "tonal"
            size: "sm"
            text: qsTr("Undo")
            onClicked: dropZone.undoRequested()
        }
    }
    Rectangle {
        x: 10
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 3
        height: 2
        radius: 1
        width: (parent.width - 20) * Math.max(0, Math.min(1, dropZone.undoProgress))
        color: Theme.accent
        visible: dropZone.undoPending
    }
}
