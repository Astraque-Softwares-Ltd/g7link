// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// The Agents page's list: search, what needs you, a group per project with
// its threads and sessions, the shelves under them, and Setup or the bar for
// several picked threads at the foot.
Item {
    id: listPane
    required property AgentsState view
    readonly property bool searchFocused: search.input.activeFocus
    // Every picked thread is snoozed.
    readonly property bool pickedSnoozed: bulkBar.allSnoozed

    signal newThreadRequested()
    signal restartRequested()
    signal rowMenuRequested(var row, real x, real y)
    signal bulkMenuRequested(real x, real y)
    signal snoozeRequested(var ids, real x, real y)
    signal deleteRequested(var ids)

    function focusSearch() { search.input.forceActiveFocus() }

    // "all", "archived" or "snoozed".
    property string shelf: "all"
    // Searching messages: the host's search replaces the sections.
    readonly property string searchText: search.text
    readonly property bool searching: view.historyOn && searchText.trim().length > 0

    // ---- The list, with the search applied ----
    readonly property string query: search.text.trim().toLocaleLowerCase()
    function matches(row) {
        return query.length === 0
            || (row.title + " " + row.folder + " " + row.agent_name).toLocaleLowerCase().indexOf(query) >= 0
    }
    // As the phone has it (AgentProjects): what needs you, then a group per
    // folder holding its threads and the sessions started in it, the busiest first.
    readonly property var listedThreads: view.threads.filter((t) => matches(t))
    readonly property var listedSessions: view.sessions.filter((s) => matches(s))
    readonly property var needsItems: AgentProjects.needsYou(listedThreads, listedSessions)
    readonly property var groups: AgentProjects.groups(listedThreads, listedSessions)
    readonly property string newestFolder: AgentProjects.newest(groups)
    // Folders the user opened or closed ([[folder, open], ...]), kept in
    // Preferences across restarts, and those showing every row; a filter
    // opens them all.
    property var folderChoices: AgentProjects.decode(Preferences.agentFolders)
    property var foldersShowingAll: []
    readonly property bool filtering: query.length > 0
    function folderOpen(group) {
        return filtering || AgentProjects.isOpen(group, newestFolder, folderChoices)
    }
    function toggleFolder(group) {
        listPane.folderChoices = AgentProjects.chose(listPane.folderChoices, group.folder, !folderOpen(group))
        Preferences.agentFolders = AgentProjects.encode(listPane.folderChoices)
    }
    function folderRows(group) {
        return folderOpen(group) ? AgentProjects.shown(group, filtering || foldersShowingAll.indexOf(group.folder) >= 0) : []
    }
    function showAllOf(group) {
        if (listPane.foldersShowingAll.indexOf(group.folder) < 0)
            listPane.foldersShowingAll = listPane.foldersShowingAll.concat([group.folder])
    }
    readonly property var shelfShown: (view.shelfRows || []).filter((t) => matches(t))
    function showShelf(value) {
        listPane.shelf = value
        listPane.view.picked = []
        Agents.showShelf(value === "all" ? "main" : value)
    }
    // The list's rows in the order it shows them, for Alt+Up and Alt+Down; a
    // row that needs you is also in its folder, and counts once.
    readonly property var shownRows: {
        const thread = (t) => ({ kind: "thread", id: t.id })
        if (searching)
            return (view.searchState.groups || []).map((g) => ({ kind: "thread", id: g.thread }))
        if (shelf !== "all")
            return shelfShown.map(thread)
        const seen = new Set()
        const rows = []
        for (const i of needsItems.concat(...groups.map((g) => folderRows(g)))) {
            const key = i.kind + ":" + i.id
            if (!seen.has(key)) {
                seen.add(key)
                rows.push({ kind: i.kind, id: i.id })
            }
        }
        return rows
    }
    // Opens the row `by` away from the open one, stopping at the ends.
    function stepRow(by) {
        const rows = listPane.shownRows
        if (rows.length === 0)
            return
        const at = rows.findIndex((r) => r.kind === listPane.view.openKind && r.id === Agents.openId)
        const next = at < 0 ? (by > 0 ? 0 : rows.length - 1) : at + by
        if (next >= 0 && next < rows.length && next !== at)
            listPane.view.openRow(rows[next].kind, rows[next].id)
    }
    readonly property string setupSummary: {
        const folders = (view.setup.folders || []).length
        let phones = 0
        AppController.togglesRevision
        for (let i = 0; i < DeviceList.count; ++i) {
            const t = AppController.deviceToggles(DeviceList.deviceIdAt(i)).find((x) => x.name === "agents")
            if (t && t.on)
                phones++
        }
        const f = qsTr("%n folder(s)", "", folders)
        return phones > 0 ? f + " · " + qsTr("%n phone(s)", "", phones) : f
    }

    // Its content keeps its width while the pane opens and closes.
    readonly property real contentWidth: listPane.view.narrow ? width : 300

    Column {
        id: listTop
        x: 8
        y: 8
        width: listPane.contentWidth - 16
        spacing: 8
        Rectangle {
            width: parent.width
            height: Theme.rowHeight
            radius: Theme.rowRadius
            color: Theme.raised
            ActionRow {
                anchors.fill: parent
                iconPath: Icons.plus
                tint: Theme.accent
                title: qsTr("New thread")
                keys: "Ctrl N"
                selected: listPane.view.shown === "new" && !listPane.view.listOnly
                onClicked: listPane.newThreadRequested()
            }
        }
        // The Pull Requests list, read through the GitHub CLI.
        ActionRow {
            visible: listPane.view.gitSetup.available === true
            width: parent.width
            height: visible ? Theme.rowHeight : 0
            iconPath: AgentGitGlyphs.pullRequest
            title: qsTr("Pull requests")
            selected: listPane.view.shown === "prs" && !listPane.view.listOnly
            onClicked: listPane.view.openPrs()
        }
        Field {
            id: search
            width: parent.width
            placeholder: qsTr("Search threads")
            iconPath: Icons.search
            Keys.onEscapePressed: (event) => {
                if (search.text.length > 0) {
                    search.text = ""
                    event.accepted = true
                }
            }
            onTextChanged: if (listPane.view.historyOn) Agents.searchThreads(search.text, listPane.view.searchState.archived === true)
            // Enter opens the first thread found, at its first message.
            onAccepted: {
                const group = (listPane.view.searchState.groups || [])[0]
                if (listPane.searching && group)
                    listPane.view.openHit(group.thread, ((group.hits || [])[0] || {}).seq || "0")
            }
        }
        // The agent host is still the version from before an update, kept
        // because threads run on it.
        Rectangle {
            visible: Agents.outdated
            width: parent.width
            height: visible ? updateColumn.height + 20 : 0
            radius: Theme.radiusMd
            color: Theme.surfaceContainerLow
            border.width: 1
            border.color: Theme.tintAmber
            Column {
                id: updateColumn
                x: 10
                y: 10
                width: parent.width - 20
                spacing: 8
                Txt {
                    width: parent.width
                    text: qsTr("Restart agents to finish the update")
                    weight: 500
                    wrapMode: Text.WordWrap
                    elide: Text.ElideNone
                }
                Txt {
                    width: parent.width
                    text: listPane.view.anyRunning
                        ? qsTr("Threads are still running on the previous version. It updates by itself once they finish.")
                        : qsTr("The previous version is still running.")
                    role: "bodySmall"
                    muted: true
                    wrapMode: Text.WordWrap
                    elide: Text.ElideNone
                }
                Button {
                    variant: "tonal"
                    size: "sm"
                    text: qsTr("Restart agents")
                    busy: Agents.status === "connecting"
                    onClicked: listPane.restartRequested()
                }
            }
        }
    }

    Flickable {
        id: listFlick
        x: 8
        width: listPane.contentWidth - 16
        anchors.top: listTop.bottom
        anchors.topMargin: 4
        anchors.bottom: searchFoot.top
        anchors.bottomMargin: 4
        contentHeight: listColumn.height
        boundsBehavior: Flickable.StopAtBounds
        clip: true
        Column {
            id: listColumn
            width: listFlick.width
            bottomPadding: 8
            // Search: the messages that match, grouped by thread.
            AgentSearch {
                visible: listPane.searching
                width: parent.width
                search: listPane.view.searchState
                now: listPane.view.now
                openId: listPane.view.isThread ? Agents.openId : ""
                onOpen: (thread, seq) => listPane.view.openHit(thread, seq)
                onArchivedToggled: (on) => Agents.searchThreads(listPane.searchText, on)
            }
            Column {
                visible: !listPane.searching && listPane.shelf === "all"
                width: parent.width
                AgentsListSection {
                    width: parent.width
                    title: qsTr("Needs you")
                    items: listPane.needsItems
                    now: listPane.view.now
                    marks: listPane.view.historyOn
                    pickedIds: listPane.view.picked
                    renamingId: listPane.view.renamingId
                    onPicked: (kind, id) => kind === "thread" && listPane.view.picked.length > 0 ? listPane.view.togglePick(id) : listPane.view.openRow(kind, id)
                    onPickToggled: (id) => listPane.view.togglePick(id)
                    onMarkRequested: (id, what) => listPane.view.markThreads([id], what)
                    onMenuRequested: (row, x, y) => listPane.rowMenuRequested(row, x, y)
                    onRenameRequested: (id) => listPane.view.renamingId = id
                    onRenamed: (id, title) => {
                        Agents.rename(id, title)
                        listPane.view.renamingId = ""
                    }
                    onRenameCancelled: listPane.view.renamingId = ""
                }
                Item {
                    visible: listPane.groups.length > 0
                    width: parent.width
                    height: visible ? 34 : 0
                    Txt {
                        x: Theme.rowPadding
                        anchors.bottom: parent.bottom
                        anchors.bottomMargin: 6
                        text: qsTr("Projects")
                        role: "label"
                        muted: true
                    }
                }
                // A folder: its header, then its rows (those that need
                // you or run, then three more) and "n more".
                Repeater {
                    model: listPane.groups
                    delegate: Item {
                        id: folderBlock
                        required property var modelData
                        readonly property bool open: listPane.folderOpen(modelData)
                        readonly property var rows: listPane.folderRows(modelData)
                        readonly property int hidden: open ? modelData.items.length - rows.length : 0
                        width: listColumn.width
                        height: folderColumn.height + 6
                        // One card per folder, as the phone has them: an outline,
                        // so its rows keep their hover and selection fills.
                        Rectangle {
                            width: parent.width
                            height: folderColumn.height
                            radius: Theme.radiusMd
                            color: "transparent"
                            border.width: 1
                            border.color: Theme.outlineVariant
                        }
                        Column {
                            id: folderColumn
                            width: parent.width
                            AgentsFolderHeader {
                                width: parent.width
                                group: folderBlock.modelData
                                open: folderBlock.open
                                interactive: !listPane.filtering
                                now: listPane.view.now
                                onToggled: listPane.toggleFolder(folderBlock.modelData)
                            }
                            AgentsListSection {
                                width: parent.width
                                titled: false
                                items: folderBlock.rows
                                now: listPane.view.now
                                marks: listPane.view.historyOn
                                pickedIds: listPane.view.picked
                                renamingId: listPane.view.renamingId
                                onPicked: (kind, id) => kind === "thread" && listPane.view.picked.length > 0 ? listPane.view.togglePick(id) : listPane.view.openRow(kind, id)
                                onPickToggled: (id) => listPane.view.togglePick(id)
                                onMarkRequested: (id, what) => listPane.view.markThreads([id], what)
                                onMenuRequested: (row, x, y) => listPane.rowMenuRequested(row, x, y)
                                onRenameRequested: (id) => listPane.view.renamingId = id
                                onRenamed: (id, title) => {
                                    Agents.rename(id, title)
                                    listPane.view.renamingId = ""
                                }
                                onRenameCancelled: listPane.view.renamingId = ""
                            }
                            ActionRow {
                                visible: folderBlock.hidden > 0
                                width: parent.width
                                height: visible ? Theme.rowHeight : 0
                                iconPath: Icons.chevronDown
                                title: qsTr("%1 more").arg(folderBlock.hidden)
                                titleColor: Theme.surfaceContentVariant
                                onClicked: listPane.showAllOf(folderBlock.modelData)
                            }
                        }
                    }
                }
                // The shelves, under the folders.
                Column {
                    visible: listPane.view.historyOn
                    width: parent.width
                    topPadding: 8
                    ActionRow {
                        width: parent.width
                        iconPath: Icons.tray
                        title: qsTr("Archived")
                        onClicked: listPane.showShelf("archived")
                        Icon {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 14
                            height: 14
                            path: Icons.chevronRight
                            color: Theme.surfaceContentVariant
                        }
                    }
                    ActionRow {
                        width: parent.width
                        iconPath: Icons.moon
                        title: qsTr("Snoozed")
                        onClicked: listPane.showShelf("snoozed")
                        Icon {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 14
                            height: 14
                            path: Icons.chevronRight
                            color: Theme.surfaceContentVariant
                        }
                    }
                }
            }
            // The Archived or Snoozed shelf, and the way back.
            Column {
                visible: !listPane.searching && listPane.shelf !== "all"
                width: parent.width
                ActionRow {
                    width: parent.width
                    iconPath: Icons.back
                    title: qsTr("Back to projects")
                    onClicked: listPane.showShelf("all")
                }
                AgentsListSection {
                    width: parent.width
                    title: listPane.shelf === "archived" ? qsTr("Archived") : qsTr("Snoozed")
                    items: AgentProjects.items(listPane.shelfShown, [])
                    now: listPane.view.now
                    marks: listPane.view.historyOn
                    pickedIds: listPane.view.picked
                    renamingId: listPane.view.renamingId
                    onPicked: (kind, id) => kind === "thread" && listPane.view.picked.length > 0 ? listPane.view.togglePick(id) : listPane.view.openRow(kind, id)
                    onPickToggled: (id) => listPane.view.togglePick(id)
                    onMarkRequested: (id, what) => listPane.view.markThreads([id], what)
                    onMenuRequested: (row, x, y) => listPane.rowMenuRequested(row, x, y)
                    onRenameRequested: (id) => listPane.view.renamingId = id
                    onRenamed: (id, title) => {
                        Agents.rename(id, title)
                        listPane.view.renamingId = ""
                    }
                    onRenameCancelled: listPane.view.renamingId = ""
                }

                Txt {
                    visible: listPane.view.shelfRows !== null && listPane.shelfShown.length === 0 && listPane.query.length === 0
                    x: Theme.rowPadding
                    topPadding: 12
                    text: listPane.shelf === "archived" ? qsTr("Nothing archived.") : qsTr("Nothing snoozed.")
                    role: "bodySmall"
                    muted: true
                }
            }
            Txt {
                visible: Agents.sessionsUnsupported && listPane.view.connected
                x: Theme.rowPadding
                width: parent.width - 2 * Theme.rowPadding
                topPadding: 12
                text: qsTr("Restart agents to see the sessions started on this PC.")
                role: "bodySmall"
                muted: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Txt {
                visible: listPane.view.threads.length === 0 && listPane.view.sessions.length === 0 && listPane.view.connected
                         && listPane.shelf === "all" && !listPane.searching
                x: Theme.rowPadding
                width: parent.width - 2 * Theme.rowPadding
                topPadding: 12
                text: qsTr("No threads yet. Start one with New thread.")
                role: "bodySmall"
                muted: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            TextAction {
                visible: listPane.view.threads.length === 0 && listPane.view.connected && listPane.view.historyOn
                         && listPane.shelf === "all" && !listPane.searching
                x: Theme.rowPadding
                text: qsTr("Bring in earlier sessions")
                iconPath: Icons.download
                onClicked: listPane.view.openImport()
            }
            Txt {
                visible: listPane.query.length > 0 && !listPane.searching && listPane.shelf === "all"
                         && listPane.groups.length === 0
                         && listPane.view.threads.length + listPane.view.sessions.length > 0
                x: Theme.rowPadding
                width: parent.width - 2 * Theme.rowPadding
                topPadding: 12
                text: qsTr("Nothing matches.")
                role: "bodySmall"
                muted: true
            }
        }
        TouchpadGlide { view: listFlick }
    }
    G7ScrollBar {
        flickable: listFlick
        anchors.top: listFlick.top
        anchors.bottom: listFlick.bottom
        anchors.right: listFlick.right
        anchors.rightMargin: -6
    }

    // What search covers.
    Txt {
        id: searchFoot
        visible: listPane.searching
        x: 8 + Theme.rowPadding
        width: listPane.contentWidth - 16 - 2 * Theme.rowPadding
        height: visible ? implicitHeight : 0
        anchors.bottom: setupRow.top
        anchors.bottomMargin: visible ? 8 : 0
        text: qsTr("Searches threads in G7. Bring in earlier sessions to search them.")
        role: "bodySmall"
        muted: true
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }

    ActionRow {
        id: setupRow
        visible: listPane.view.picked.length === 0
        x: 8
        width: listPane.contentWidth - 16
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 8
        iconPath: Icons.settings
        tint: Theme.surfaceContentVariant
        title: qsTr("Setup")
        meta: listPane.view.connected ? listPane.setupSummary : ""
        selected: listPane.view.shown === "setup" && !listPane.view.listOnly
        onClicked: listPane.view.openSetup()
    }

    AgentsBulkBar {
        id: bulkBar
        visible: listPane.view.picked.length > 0
        x: 8
        width: listPane.contentWidth - 16
        height: setupRow.height
        anchors.bottom: parent.bottom
        view: listPane.view
        onSnoozeRequested: (ids, x, y) => listPane.snoozeRequested(ids, x, y)
        onDeleteRequested: (ids) => listPane.deleteRequested(ids)
        onMenuRequested: (x, y) => listPane.bulkMenuRequested(x, y)
    }

    Rectangle {
        visible: !listPane.view.narrow
        x: listPane.view.listWidth - 1
        width: 1
        height: parent.height
        color: Theme.line
    }
}
