// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// Several threads picked: what can be done to them all.
Rectangle {
    id: bulkBar
    required property AgentsState view

    signal snoozeRequested(var ids, real x, real y)
    signal deleteRequested(var ids)
    signal menuRequested(real x, real y)

    readonly property var rows: bulkBar.view.threads.concat(bulkBar.view.shelfRows || [])
        .filter((t) => bulkBar.view.picked.indexOf(t.id) >= 0)
    readonly property bool allPinned: rows.length > 0 && rows.every((t) => t.pinned === true)
    readonly property bool allArchived: rows.length > 0 && rows.every((t) => t.archived === true)
    readonly property bool allSnoozed: rows.length > 0 && rows.every((t) => (t.snoozedUntil || 0) > 0)
    anchors.bottomMargin: 8
    radius: Theme.rowRadius
    color: Theme.selection
    Txt {
        x: 10
        anchors.left: parent.left
        anchors.right: bulkButtons.left
        anchors.leftMargin: 10
        anchors.verticalCenter: parent.verticalCenter
        text: qsTr("%n selected", "", bulkBar.view.picked.length)
        role: "bodySmall"
        weight: 600
        maximumLineCount: 1
    }
    Row {
        id: bulkButtons
        anchors.right: parent.right
        anchors.rightMargin: 4
        anchors.verticalCenter: parent.verticalCenter
        IconButton {
            iconPath: Icons.pin
            label: bulkBar.allPinned ? qsTr("Unpin") : qsTr("Pin")
            onClicked: bulkBar.view.markThreads(bulkBar.view.picked, bulkBar.allPinned ? "unpin" : "pin")
        }
        IconButton {
            iconPath: Icons.tray
            label: bulkBar.allArchived ? qsTr("Unarchive") : qsTr("Archive")
            onClicked: {
                bulkBar.view.markThreads(bulkBar.view.picked, bulkBar.allArchived ? "unarchive" : "archive")
                bulkBar.view.picked = []
            }
        }
        IconButton {
            id: bulkSnooze
            iconPath: Icons.moon
            label: qsTr("Snooze")
            onClicked: {
                const p = bulkBar.view.mapFromItem(bulkSnooze, 0, 0)
                bulkBar.snoozeRequested(bulkBar.view.picked, p.x, p.y - 8)
            }
        }
        IconButton {
            iconPath: Icons.trash
            label: qsTr("Delete")
            onClicked: bulkBar.deleteRequested(bulkBar.view.picked)
        }
        IconButton {
            id: bulkMore
            iconPath: Icons.more
            label: qsTr("More")
            onClicked: {
                const p = bulkBar.view.mapFromItem(bulkMore, 0, 0)
                bulkBar.menuRequested(p.x, p.y)
            }
        }
        IconButton {
            iconPath: Icons.close
            label: qsTr("Clear")
            onClicked: bulkBar.view.picked = []
        }
    }
}
