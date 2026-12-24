// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// The Agents page's menus, over the page: the request's, the reply box's, the
// open thread's, a row's and those for a mode.
Item {
    id: menus
    required property AgentsState view
    // The request's "…", as its dock offers it.
    required property var dockActions
    // Every picked thread is snoozed.
    required property bool pickedSnoozed

    readonly property alias dockMenu: dockMenu
    readonly property alias attachMenu: attachMenu
    readonly property alias headMenu: headMenu
    readonly property alias besideMenu: besideMenu
    readonly property alias runMenu: runMenu
    readonly property alias rowMenu: rowMenu
    readonly property alias snoozeMenu: snoozeMenu
    readonly property alias bulkMenu: bulkMenu
    readonly property alias diffMenu: diffMenu
    readonly property alias planMenu: planMenu
    readonly property alias modeMenu: modeMenu
    readonly property alias newModeMenu: newModeMenu

    signal imageRequested()
    signal editScriptsRequested(string folderId)
    signal deleteRequested(var ids)
    signal composerFocusRequested()

    // The thread the row menu is about.
    property var menuRow: ({})
    function openRowMenu(row, x, y) {
        menus.menuRow = row
        const p = menus.view.mapFromItem(null, x, y)
        rowMenu.openAt(p.x, p.y, false, true)
    }
    // The snooze times for `ids`, at (x, y) on the menus.view.
    function snooze(ids, x, y, agentName, resets) {
        snoozeMenu.ids = ids
        snoozeMenu.agentName = agentName
        snoozeMenu.limitResets = resets
        snoozeMenu.show(x, y, y > menus.view.height / 2)
    }

    // The dock's "…": always allow (on this PC only) and Stop; for a
    // question, Dismiss and Stop.
    PopupMenu {
        id: dockMenu
        actions: menus.view.questioning
            ? [{ label: qsTr("Dismiss"), icon: Icons.close, run: () => Agents.questionDismiss() },
               { label: qsTr("Stop"), icon: Icons.stopSquare, tint: Theme.tintRed, run: () => Agents.stop() }]
            : menus.dockActions
        panelWidth: 360
        wrapLabels: true
        z: 20
    }

    // Add image: a file, the clipboard, or a photo from a phone (§V8.4).
    // Lucide's file (ISC, as AgentGitGlyphs.qml credits).
    readonly property string fileIcon: "M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7zM14 2v4a2 2 0 0 0 2 2h4"
    PopupMenu {
        id: attachMenu
        actions: [
            { label: qsTr("Choose a file…"), icon: menus.fileIcon, run: () => menus.imageRequested() },
            { label: qsTr("Paste"), icon: Icons.clipboard, keys: "Ctrl V", run: () => Agents.pasteFromMenu() }
        ].concat((menus.view.composerState.cameras || []).map((phone) => ({
            label: qsTr("Take a photo with %1").arg(phone.name), icon: Icons.camera,
            run: () => Agents.takePhoto(phone.id)
        })))
        panelWidth: 280
        z: 20
    }

    // The open thread's More: continue it on a phone (§V8.5), and its marks.
    PopupMenu {
        id: headMenu
        readonly property var row: menus.view.info
        actions: (menus.view.isThread ? (menus.view.info.handoff || []) : []).map((phone) => ({
            label: qsTr("Continue on %1").arg(phone.name), icon: Icons.phone,
            run: () => Agents.handoff(phone.id)
        })).concat(menus.view.isThread && menus.view.historyOn ? [
            { label: qsTr("Rename"), icon: Icons.edit, keys: "F2", run: () => menus.view.renamingId = Agents.openId },
            { label: qsTr("Snooze"), icon: Icons.moon, enabled: row.archived !== true,
              run: () => menus.snooze([Agents.openId], headMenu.anchorX, headMenu.anchorY, menus.view.agentName,
                                     headMenu.row.limitResets || 0) },
            { label: row.archived === true ? qsTr("Unarchive") : qsTr("Archive"), icon: Icons.tray,
              run: () => menus.view.markThreads([Agents.openId], headMenu.row.archived === true ? "unarchive" : "archive") }
        ] : [])
        panelWidth: 260
        z: 20
    }

    // What the phone beside this PC shows of the open thread (§V9.1).
    PopupMenu {
        id: besideMenu
        actions: menus.view.besidePanes.map((word) => ({
            label: menus.view.paneName(word), icon: menus.view.paneIcon(word), checked: menus.view.beside.pane === word,
            run: () => Agents.beside(menus.view.beside.device || "", word)
        }))
        panelWidth: 240
        z: 20
    }

    // The open thread's Run menu (§X5.1).
    AgentRunMenu {
        id: runMenu
        scripts: menus.view.runsState.scripts || []
        z: 20
        onEditRequested: menus.editScriptsRequested(menus.view.runsState.folder || "")
    }

    // A thread's menu: its marks, rename and delete.
    PopupMenu {
        id: rowMenu
        readonly property var row: menus.menuRow
        // A snoozed thread can come back now.
        readonly property bool snoozed: (row.snoozedUntil || 0) > 0
        actions: [
            { label: row.pinned === true ? qsTr("Unpin") : qsTr("Pin"), icon: Icons.pin,
              run: () => menus.view.markThreads([rowMenu.row.id], rowMenu.row.pinned === true ? "unpin" : "pin") },
            { label: row.unread === true ? qsTr("Mark read") : qsTr("Mark unread"), icon: Icons.check,
              run: () => menus.view.markThreads([rowMenu.row.id], rowMenu.row.unread === true ? "read" : "unread") },
            { label: qsTr("Snooze"), icon: Icons.moon, enabled: row.archived !== true,
              run: () => menus.snooze([rowMenu.row.id], rowMenu.anchorX, rowMenu.anchorY, rowMenu.row.agent_name || "",
                                     rowMenu.row.limitResets || 0) },
            { label: qsTr("Unsnooze"), icon: Icons.moon, hidden: !snoozed,
              run: () => menus.view.markThreads([rowMenu.row.id], "unsnooze") },
            { label: row.archived === true ? qsTr("Unarchive") : qsTr("Archive"), icon: Icons.tray,
              run: () => menus.view.markThreads([rowMenu.row.id], rowMenu.row.archived === true ? "unarchive" : "archive") },
            { label: qsTr("Rename"), icon: Icons.edit, keys: "F2", run: () => menus.view.renamingId = rowMenu.row.id },
            { label: qsTr("Delete"), icon: Icons.trash, tint: Theme.tintRed,
              enabled: rowMenu.row.state !== "working" && rowMenu.row.state !== "waiting",
              run: () => menus.deleteRequested([rowMenu.row.id]) }
        ].filter((a) => a.hidden !== true)
        panelWidth: 240
        z: 20
    }
    AgentSnoozeMenu {
        id: snoozeMenu
        z: 21
        onSnoozed: (ids, until) => {
            Agents.mark(JSON.stringify(ids), "snooze", until)
            menus.view.picked = []
        }
    }
    // The bulk bar's More.
    PopupMenu {
        id: bulkMenu
        actions: [
            { label: qsTr("Mark unread"), run: () => menus.view.markThreads(menus.view.picked, "unread") },
            { label: qsTr("Mark read"), run: () => menus.view.markThreads(menus.view.picked, "read") },
            // Every thread picked is snoozed: they can all come back now.
            { label: qsTr("Unsnooze"), hidden: !menus.pickedSnoozed, run: () => {
                menus.view.markThreads(menus.view.picked, "unsnooze")
                menus.view.picked = []
            } }
        ].filter((a) => a.hidden !== true)
        panelWidth: 220
        z: 20
    }
    // The diff's files, as a menu on a narrow menus.view.
    PopupMenu {
        id: diffMenu
        actions: (menus.view.diffState.files || []).map((f, i) => ({
            label: f.path, keys: f.binary ? "" : "+" + f.adds + " −" + f.dels,
            checked: i === (menus.view.diffState.selected || 0), run: () => Agents.diffSelect(i)
        }))
        panelWidth: 360
        z: 20
    }

    // A plan's Implement: in the mode the folder remembers for the agent
    // (checked), or another of the agent's modes but Plan.
    property string planItem: ""
    AgentModeMenu {
        id: planMenu
        modes: (menus.view.composerState.picker || {}).implementModes || []
        heading: qsTr("Implement in")
        z: 20
        onPicked: (mode) => Agents.implement(menus.planItem, mode)
    }

    // The open thread's mode (the chip, Ctrl+Shift+M): the agent's own modes.
    AgentModeMenu {
        id: modeMenu
        modes: (menus.view.composerState.picker || {}).modes || []
        footnote: qsTr("Applies to the next message.")
        z: 20
        onPicked: (mode) => Agents.pick(false, "mode", mode)
        onOpenedChanged: if (!opened) menus.composerFocusRequested()
    }

    // The new-thread form's mode: the chosen agent's modes.
    AgentModeMenu {
        id: newModeMenu
        modes: menus.view.newPicker.modes || []
        z: 20
        onPicked: (mode) => Agents.pick(true, "mode", mode)
    }

}
