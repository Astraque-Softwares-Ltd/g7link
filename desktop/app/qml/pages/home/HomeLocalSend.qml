// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Nearby devices running LocalSend on the local Wi-Fi network.
Column {
    id: localSend

    required property var peers

    signal sendRequested(string deviceId)

    spacing: 2
    Item {
        width: parent.width
        height: 30
        Row {
            x: Theme.rowPadding
            anchors.verticalCenter: parent.verticalCenter
            spacing: 8
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                role: "label"
                muted: true
                text: qsTr("LocalSend nearby")
            }
            StatusDot {
                anchors.verticalCenter: parent.verticalCenter
                online: AppController.localsendReceiving
            }
        }
        TextAction {
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("Refresh")
            onClicked: AppController.refreshLocalsend()
        }
    }
    Txt {
        x: Theme.rowPadding
        width: parent.width - 2 * Theme.rowPadding
        visible: localSend.peers.length === 0
        role: "bodySmall"
        muted: true
        wrapMode: Text.WordWrap
        text: AppController.localsendReceiving
            ? qsTr("Listening on Wi‑Fi")
            : qsTr("Port 53317 is busy (another LocalSend app?)")
    }
    Repeater {
        model: localSend.peers
        delegate: ActionRow {
            id: peerRow
            required property var modelData
            width: parent ? parent.width : 0
            iconPath: modelData.deviceType === "mobile" || modelData.deviceType === "tablet"
                ? Icons.phone : Icons.laptop
            tint: Theme.tintBlue
            title: modelData.alias || qsTr("Nearby device")
            detail: [modelData.deviceModel, modelData.ip].filter(s => s && s.length > 0).join(" · ")
            onClicked: localSend.sendRequested(peerRow.modelData.id)
            TextAction {
                text: qsTr("Send files")
                onClicked: localSend.sendRequested(peerRow.modelData.id)
            }
        }
    }
}
