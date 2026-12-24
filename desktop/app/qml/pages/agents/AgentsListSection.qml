// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// A list section: its title and count (or neither, under a folder's
// header), then its rows: threads and sessions as AgentProjects lists
// them ({ kind, id, row }).
Column {
    id: section
    property string title
    property var items: []
    property bool titled: true
    property bool counted: true
    property real now: Date.now()
    // Marks offered (the host keeps them), threads picked, the one being renamed.
    property bool marks: false
    property var pickedIds: []
    property string renamingId: ""
    signal picked(string kind, string id)
    signal pickToggled(string id)
    signal markRequested(string id, string what)
    signal menuRequested(var row, real x, real y)
    signal renameRequested(string id)
    signal renamed(string id, string title)
    signal renameCancelled
    visible: items.length > 0
    topPadding: titled ? 6 : 0
    Item {
        visible: section.titled
        width: section.width
        height: visible ? 28 : 0
        Txt {
            x: Theme.rowPadding
            anchors.verticalCenter: parent.verticalCenter
            text: section.title
            role: "label"
            muted: true
        }
        Txt {
            visible: section.counted
            anchors.right: parent.right
            anchors.rightMargin: Theme.rowPadding
            anchors.verticalCenter: parent.verticalCenter
            text: String(section.items.length)
            role: "bodySmall"
            muted: true
        }
    }
    Repeater {
        model: section.items
        delegate: AgentRow {
            id: listRow
            required property var modelData
            readonly property bool isThread: modelData.kind === "thread"
            width: section.width
            item: modelData.row
            session: !isThread
            now: section.now
            marks: section.marks
            picking: isThread && section.pickedIds.length > 0
            picked: isThread && section.pickedIds.indexOf(modelData.id) >= 0
            renaming: isThread && section.renamingId === modelData.id
            selected: Agents.openKind === modelData.kind && Agents.openId === modelData.id
            onClicked: section.picked(listRow.modelData.kind, listRow.modelData.id)
            onPickToggled: section.pickToggled(listRow.modelData.id)
            onPinRequested: section.markRequested(listRow.modelData.id, listRow.modelData.row.pinned ? "unpin" : "pin")
            onArchiveRequested: section.markRequested(listRow.modelData.id,
                                                      listRow.modelData.row.archived ? "unarchive" : "archive")
            onMenuRequested: (x, y) => section.menuRequested(listRow.modelData.row, x, y)
            onRenameRequested: section.renameRequested(listRow.modelData.id)
            onRenamed: (title) => section.renamed(listRow.modelData.id, title)
            onRenameCancelled: section.renameCancelled()
        }
    }
}
