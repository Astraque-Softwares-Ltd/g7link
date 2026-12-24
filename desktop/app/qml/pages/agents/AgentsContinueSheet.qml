// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// Continue a session here: what that does, and what not to do meanwhile.
Sheet {
    id: continueSheet
    required property AgentsState view
    cardWidth: 460
    Column {
        width: parent.width
        spacing: 12
        Txt {
            width: parent.width
            text: qsTr("Continue this session in G7?")
            role: "headline"
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Txt {
            width: parent.width
            text: qsTr("G7 copies it into a new thread in %1, with %2. Nothing runs until you send a message.")
                .arg(continueSheet.view.info.folder || "").arg(continueSheet.view.agentName)
            role: "body"
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Row {
            width: parent.width
            spacing: 8
            Icon {
                width: 16
                height: 16
                path: Icons.shield
                color: Theme.surfaceContentVariant
            }
            Txt {
                width: parent.width - 24
                text: qsTr("It asks before it changes a file or runs a command that could change something.")
                role: "bodySmall"
                muted: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
        }
        Row {
            width: parent.width
            spacing: 8
            Icon {
                width: 16
                height: 16
                path: Icons.terminal
                color: Theme.surfaceContentVariant
            }
            Txt {
                width: parent.width - 24
                text: qsTr("Don't resume it in a terminal while it runs here.")
                role: "bodySmall"
                muted: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
        }
        Row {
            anchors.right: parent.right
            spacing: 10
            Button {
                variant: "text"
                text: qsTr("Cancel")
                onClicked: continueSheet.close()
            }
            Button {
                text: qsTr("Continue here")
                onClicked: {
                    Agents.continueSession(Agents.openId)
                    continueSheet.close()
                }
            }
        }
    }
}
