// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// A dev server the thread started: open it here, or on a phone
// when it answers on the network (§V9.2).
Rectangle {
    id: serverLine
    required property AgentsState view

    visible: serverLine.view.serverPort > 0
    height: visible ? serverColumn.implicitHeight + 16 : 0
    radius: Theme.radiusMd
    color: Theme.raised
    Column {
        id: serverColumn
        x: 12
        y: 8
        width: parent.width - 24
        spacing: 2
        Item {
            width: parent.width
            height: Math.max(serverText.implicitHeight, serverActions.implicitHeight)
            Icon {
                id: serverGlyph
                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                width: 15
                height: 15
                path: serverLine.view.serverIcon
                color: Theme.surfaceContentVariant
            }
            Txt {
                id: serverText
                anchors.left: serverGlyph.right
                anchors.leftMargin: 8
                anchors.right: serverActions.left
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("A server is listening on port %1").arg(serverLine.view.serverPort)
                role: "bodySmall"
                maximumLineCount: 1
            }
            Row {
                id: serverActions
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                spacing: 2
                Button {
                    variant: "text"
                    size: "sm"
                    text: qsTr("Open in browser")
                    onClicked: Agents.openServer(serverLine.view.serverPort)
                }
                Repeater {
                    model: serverLine.view.server.lan === true ? (serverLine.view.server.phones || []) : []
                    delegate: Button {
                        required property var modelData
                        variant: "text"
                        size: "sm"
                        text: qsTr("Open on %1").arg(modelData.name || "")
                        onClicked: Agents.openServerOn(serverLine.view.serverPort, modelData.id || "")
                    }
                }
            }
        }
        // Bound to this PC's loopback: said, not tunnelled.
        Txt {
            visible: serverLine.view.server.lan === false
            x: 23
            width: parent.width - x
            text: qsTr("It only answers on this PC. Start it with --host to open it on a phone.")
            role: "bodySmall"
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
}
