// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// Under a session's transcript: Continue here, or why it can't be yet.
Column {
    id: sessionBar
    required property AgentsState view

    signal folderRequested(string path, string session)
    signal continueRequested()

    visible: sessionBar.view.isSession
    spacing: 8
    readonly property bool ended: sessionBar.view.phase === "ended"
    readonly property string blocked: sessionBar.view.info.blocked || ""

    // Ended: it can become a thread here.
    Rectangle {
        visible: sessionBar.ended
        width: parent.width
        height: visible ? endedColumn.height + 24 : 0
        radius: Theme.radiusMd
        color: Theme.surfaceContainerLow
        border.width: 1
        border.color: Theme.outlineVariant
        Column {
            id: endedColumn
            x: 12
            y: 12
            width: parent.width - 24
            spacing: 8
            Txt {
                width: parent.width
                text: qsTr("This session ended %1 ago.").arg(sessionBar.view.span(sessionBar.view.info.updated_ms || 0))
                weight: 500
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Txt {
                width: parent.width
                text: sessionBar.blocked === "folder"
                    ? qsTr("Add %1 to your agent folders to continue it here.").arg(sessionBar.view.info.folder || "")
                    : sessionBar.blocked === "agent"
                        ? qsTr("%1 isn't ready on this PC. Check it in Setup.").arg(sessionBar.view.agentName)
                        : qsTr("Continue it here and it becomes a G7 thread in %1. Your phone can then follow it and answer it.").arg(sessionBar.view.info.folder || "")
                role: "bodySmall"
                muted: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Flow {
                width: parent.width
                spacing: 8
                layoutDirection: Qt.RightToLeft
                Button {
                    visible: sessionBar.blocked !== "folder" && sessionBar.blocked !== "agent"
                    text: qsTr("Continue here")
                    busy: Agents.busy
                    enabled: sessionBar.view.info.can_continue === true
                    onClicked: sessionBar.continueRequested()
                }
                Button {
                    visible: sessionBar.blocked === "folder" && (sessionBar.view.info.cwd || "").length > 0
                    iconPath: Icons.plus
                    text: qsTr("Add folder…")
                    onClicked: sessionBar.folderRequested(sessionBar.view.info.cwd, sessionBar.view.info.id)
                }
                Button {
                    visible: sessionBar.blocked === "agent"
                    variant: "tonal"
                    iconPath: Icons.settings
                    text: qsTr("Setup")
                    onClicked: sessionBar.view.openSetup()
                }
            }
        }
    }

    // Still open somewhere: why it can't continue yet.
    Item {
        visible: !sessionBar.ended
        width: parent.width
        height: visible ? Math.max(openReason.height, continueLater.height) : 0
        Txt {
            id: openReason
            anchors.left: parent.left
            anchors.right: continueLater.left
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            text: sessionBar.blocked === "folder"
                ? qsTr("Add %1 to your agent folders to continue it here.").arg(sessionBar.view.info.folder || "")
                : sessionBar.view.stillOpenText
            role: "bodySmall"
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Button {
            id: continueLater
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            variant: "tonal"
            size: "sm"
            text: qsTr("Continue here")
            enabled: sessionBar.view.info.can_continue === true
            onClicked: sessionBar.continueRequested()
        }
    }

    Row {
        visible: !sessionBar.ended
        width: parent.width
        spacing: 8
        Icon {
            anchors.verticalCenter: parent.verticalCenter
            width: 14
            height: 14
            path: Icons.info
            color: Theme.surfaceContentVariant
        }
        Txt {
            width: parent.width - 22
            text: sessionBar.view.followingText
            role: "caption"
            muted: true
            maximumLineCount: 2
            wrapMode: Text.WordWrap
        }
    }
}
