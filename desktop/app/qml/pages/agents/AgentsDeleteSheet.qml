// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// Deleting a thread: it can't be brought back.
Sheet {
    id: deleteSheet
    required property AgentsState view
    cardWidth: 420
    // The threads it deletes.
    property var ids: []
    // "Also remove its worktree", for threads that work in one.
    property bool withWorktree: false
    readonly property bool hasWorktree: deleteSheet.ids.some((id) =>
        (((deleteSheet.view.shelfRows || deleteSheet.view.threads).find((t) => t.id === id) || deleteSheet.view.threads.find((t) => t.id === id) || {}).worktree || "").length > 0)
    function ask(ids) {
        deleteSheet.ids = ids
        deleteSheet.withWorktree = false
        open()
    }
    Column {
        width: parent.width
        spacing: 12
        Txt {
            width: parent.width
            text: deleteSheet.ids.length > 1 ? qsTr("Delete %n threads?", "", deleteSheet.ids.length)
                                             : qsTr("Delete this thread?")
            role: "headline"
            wrapMode: Text.WordWrap
        }
        Txt {
            width: parent.width
            text: qsTr("Its conversation is removed from this PC and your phones. The changes it made to your files stay.")
            role: "body"
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Row {
            visible: deleteSheet.hasWorktree
            spacing: 8
            Toggle {
                anchors.verticalCenter: parent.verticalCenter
                label: qsTr("Also remove its worktree")
                checked: deleteSheet.withWorktree
                onToggled: (on) => deleteSheet.withWorktree = on
            }
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Also remove its worktree")
                role: "body"
            }
        }
        Row {
            anchors.right: parent.right
            spacing: 10
            Button {
                variant: "text"
                text: qsTr("Cancel")
                onClicked: deleteSheet.close()
            }
            Button {
                iconPath: Icons.trash
                text: qsTr("Delete")
                onClicked: {
                    for (const id of deleteSheet.ids)
                        Agents.deleteThreadWith(id, deleteSheet.hasWorktree && deleteSheet.withWorktree)
                    deleteSheet.view.picked = deleteSheet.view.picked.filter((x) => deleteSheet.ids.indexOf(x) < 0)
                    deleteSheet.close()
                }
            }
        }
    }
}
