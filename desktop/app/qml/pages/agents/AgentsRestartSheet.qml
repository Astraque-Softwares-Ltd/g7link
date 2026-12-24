// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// Restarting an outdated host now stops what runs on it.
Sheet {
    id: restartSheet
    required property AgentsState view
    cardWidth: 420
    Column {
        width: parent.width
        spacing: 12
        Txt {
            width: parent.width
            text: qsTr("Restart agents now?")
            role: "headline"
            wrapMode: Text.WordWrap
        }
        Txt {
            width: parent.width
            text: restartSheet.view.anyRunning
                ? qsTr("Threads running now will stop. You can reply to them afterwards to carry on.")
                : qsTr("The updated version starts in its place.")
            role: "body"
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Row {
            anchors.right: parent.right
            spacing: 10
            Button {
                variant: "text"
                text: qsTr("Not now")
                onClicked: restartSheet.close()
            }
            Button {
                iconPath: Icons.refresh
                text: qsTr("Restart")
                onClicked: {
                    Agents.restartHost()
                    restartSheet.close()
                }
            }
        }
    }
}
