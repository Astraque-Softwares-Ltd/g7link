// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import QtQml
import QtQuick.Dialogs
import app.g7link

// Agents: Claude and Codex threads on this PC, and the sessions started here
// outside G7, on the left (what needs you, then a group per project with its
// threads and sessions, as the phone has them); on the right the open one
// (its transcript, what it asks, the reply box or Continue here, and its
// details), a new thread, or the setup. It doesn't need a paired phone.
AgentsState {
    id: page

    // The request took another's place a moment ago: a second click or a key held down
    // was meant for that one, so Allow waits.
    readonly property string dockToken: asking ? ask.token : isThread ? question.token || "" : ""
    property string settledToken: ""
    readonly property bool askSettling: dockToken.length > 0 && settledToken.length > 0 && dockToken !== settledToken
    onDockTokenChanged: {
        // What the menu offers was for the one before.
        menus.dockMenu.close()
        if (settledToken.length === 0)
            settledToken = dockToken
        else if (dockToken !== settledToken)
            settle.restart()
        else
            settle.stop()
    }
    Timer {
        id: settle
        interval: 400
        onTriggered: page.settledToken = page.dockToken
    }
    readonly property bool canAllow: canDeny && !askSettling
    function allowShown(forThread) {
        if (canAllow)
            Agents.answer(ask.token, forThread === true ? "allow_thread" : "allow")
    }
    // Ctrl+Shift+X, far from Allow so a slip never lands on it.
    function denyShown() {
        if (canDeny)
            Agents.answer(ask.token, "deny")
    }
    // "Edit scripts…": Setup, scrolled to the folder's card.
    function editScripts(folderId) {
        page.openSetup()
        Qt.callLater(() => {
            const y = setupArea.folderY(folderId)
            if (y >= 0)
                setupView.contentY = Math.max(0, Math.min(setupArea.y + y - 8, setupView.contentHeight - setupView.height))
        })
    }
    function askInNewThread(repo, number, folderId) {
        Agents.prDetailClose()
        Agents.prsClose()
        page.reviewChip = { repo: repo, number: number, folderId: folderId }
        page.openNew()
        if (folderId.length > 0 && page.usableFolders.some((f) => f.id === folderId))
            newView.chooseFolder(folderId)
    }
    function toggleList() {
        if (narrow)
            return
        // The list's search field doesn't keep the keyboard once it's hidden.
        if (listShown && listPane.searchFocused)
            page.forceActiveFocus()
        Agents.hideList(!Agents.listHidden)
    }

    // ---- What the page does ----
    function startNew() {
        page.reviewChip = ({})
        openNew()
    }
    function openNew() {
        Agents.close()
        page.pane = "new"
        Qt.callLater(() => newView.focusFirst())
    }
    function addFolder(sessionId) {
        page.continueAfterAdd = sessionId
        folderPicker.open()
    }

    onActiveChanged: Agents.pageVisible(active)
    // Setup's History line: what the host keeps, read when it shows.
    onShownChanged: {
        if (shown === "setup") {
            Agents.storeInfo()
            Agents.gitSetupRead(false)
        }
        // The review chip belongs to the form it was put in.
        if (shown !== "new")
            reviewChip = ({})
        else
            newView.opened()
    }
    // While the form shows: a folder that went (or an agent that can't
    // start any more) is replaced by what the form would open on.
    onUsableFoldersChanged: {
        if (shown === "new" && newView.folder.length > 0 && !newView.hasFolder)
            Agents.newForm("", usableFolders.length > 0 ? usableFolders[0].id : "")
    }
    onReadyAgentsChanged: if (shown === "new") Agents.newForm("", newView.folder)
    onWindowActiveChanged: Agents.windowActive(windowActive)
    // Code, tool targets, outputs and diff words, coloured by the agent
    // palette (plans/agent-colour.md §2).
    readonly property string codeColors: AgentPalette.bridgeJson
    onCodeColorsChanged: Agents.setCodeColors(codeColors)
    Component.onCompleted: {
        Agents.setCodeColors(codeColors)
        Agents.windowActive(windowActive)
        Agents.pageVisible(active)
        if (shown === "new")
            newView.opened()
    }
    Component.onDestruction: Agents.pageVisible(false)

    Timer {
        interval: page.anyRunning || page.running || (page.runsState.running || 0) > 0 ? 1000 : 30000
        repeat: true
        running: page.active
        onTriggered: page.now = Date.now()
    }

    // ---- Footer and Actions (Ctrl B) ----
    readonly property string footerLabel: shown === "setup" ? qsTr("Agents · Setup")
        : Agents.needsYou === 1 ? qsTr("Agents · 1 needs you")
        : Agents.needsYou > 1 ? qsTr("Agents · %1 need you").arg(Agents.needsYou) : qsTr("Agents")
    readonly property var primaryAction: {
        if (shown === "setup")
            return { label: qsTr("Add folder…"), keys: "Ctrl O", run: () => folderPicker.open() }
        if (diffShown)
            return { label: qsTr("Next file"), keys: "Ctrl J", run: () => Agents.diffStep(1) }
        if (isPreview)
            return { label: qsTr("Bring in %n", "", 1), keys: "", run: () => page.bringInPreview() }
        if (shown === "import" && (importState.selected || 0) > 0)
            return { label: qsTr("Bring in %n", "", importState.selected), keys: "", run: () => Agents.importStart("") }
        // With words in the composer, Ctrl+Enter never allows.
        if (canDeny && openView.composer.sayWhy && openView.composer.hasText)
            return { label: qsTr("Deny and send"), keys: "Enter", run: () => openView.composer.submit(false) }
        if (canAllow && !openView.composer.hasText)
            return { label: qsTr("Allow"), keys: "Ctrl Enter", run: () => page.allowShown() }
        // While a question waits only the dock answers it.
        if (questioning) {
            const last = (question.ask || {}).last === true
            return { label: last ? qsTr("Send answers") : qsTr("Next"), keys: "",
                     run: () => last ? Agents.questionSend() : Agents.questionStep(true) }
        }
        if (isThread && (!running || composerState.control === true))
            return { label: qsTr("Send"), keys: "Enter", run: () => openView.composer.submit(false) }
        if (isSession && info.can_continue === true)
            return { label: qsTr("Continue here"), keys: "Ctrl Enter", run: () => continueSheet.open() }
        return { label: qsTr("New thread"), keys: "Ctrl N", run: () => page.startNew() }
    }
    readonly property var screenActions: [
        { label: qsTr("New thread"), icon: Icons.plus, tint: Theme.accent, keys: "Ctrl N", run: () => page.startNew() },
        { label: qsTr("Search threads"), icon: Icons.search, keys: "Ctrl F", run: () => listPane.focusSearch() },
        { label: qsTr("Stop"), icon: Icons.stopSquare, tint: Theme.tintRed, keys: "Ctrl .", enabled: page.running,
          run: () => Agents.stop() },
        { label: qsTr("Deny"), icon: Icons.close, keys: "Ctrl Shift X", enabled: page.canDeny && !openView.composer.hasText,
          run: () => page.denyShown() },
        { label: qsTr("Next thread"), icon: Icons.chevronDown, keys: "Alt ↓", enabled: listPane.shownRows.length > 0,
          run: () => listPane.stepRow(1) },
        { label: qsTr("Previous thread"), icon: Icons.chevronUp, keys: "Alt ↑", enabled: listPane.shownRows.length > 0,
          run: () => listPane.stepRow(-1) },
        { label: qsTr("Model and effort"), icon: Icons.settings, keys: "Ctrl M", enabled: page.isThread && openView.composer.settingsOpen,
          run: () => openView.composer.openPicker() },
        { label: qsTr("Mode"), icon: Icons.shield, keys: "Ctrl Shift M", enabled: page.isThread && openView.composer.settingsOpen,
          run: () => openView.composer.openModeMenu() },
        { label: qsTr("Show changes"), icon: Icons.edit, keys: "Ctrl D", checked: page.diffShown,
          enabled: page.diffShown || page.lastChangedTurn > 0, run: () => page.toggleDiff() },
        { label: qsTr("Run panel"), icon: Icons.play, keys: "Ctrl Shift R", checked: page.runsShown,
          enabled: page.runsOn, run: () => page.toggleRuns() },
        { label: qsTr("Continue here"), icon: Icons.send, tint: Theme.accent, keys: "Ctrl Enter",
          enabled: page.isSession && page.info.can_continue === true, run: () => continueSheet.open() },
        { label: qsTr("Open in a terminal"), icon: Icons.terminal, enabled: page.isThread && !page.running,
          run: () => Agents.openInTerminal() },
        { label: qsTr("Copy as Markdown"), icon: Icons.copy, enabled: page.isThread || page.isSession,
          run: () => Agents.copyMarkdown() },
        { label: qsTr("Export…"), icon: Icons.download, enabled: page.isThread || page.isSession,
          run: () => Agents.exportMarkdown() },
        { label: qsTr("Load earlier"), icon: Icons.history, enabled: Agents.more && !Agents.loading,
          run: () => Agents.loadEarlier() },
        { label: Agents.navHidden ? qsTr("Show the sidebar") : qsTr("Hide the sidebar"), icon: page.navIcon,
          keys: "Ctrl Shift [", checked: !Agents.navHidden, run: () => page.toggleNav() },
        { label: page.listShown ? qsTr("Hide the thread list") : qsTr("Show the thread list"), icon: page.listIcon,
          keys: "Ctrl [", checked: page.listShown, enabled: !page.narrow, run: () => page.toggleList() },
        { label: qsTr("Details"), icon: page.detailsIcon, keys: "Ctrl ]", checked: page.detailsShown,
          enabled: page.isThread || page.isSession, run: () => page.toggleDetails() },
        { label: qsTr("Delete thread"), icon: Icons.trash, tint: Theme.tintRed, enabled: page.isThread && !page.running,
          run: () => deleteSheet.ask([Agents.openId]) },
        { label: qsTr("Bring in earlier sessions"), icon: Icons.download, checked: page.shown === "import",
          enabled: page.historyOn, run: () => page.openImport() },
        { label: qsTr("Rename"), icon: Icons.edit, keys: "F2", enabled: page.historyOn && page.isThread,
          run: () => page.renamingId = Agents.openId },
        { label: qsTr("Setup"), icon: Icons.settings, checked: page.shown === "setup", run: () => page.openSetup() },
        { label: qsTr("Add folder…"), icon: Icons.folder, tint: Theme.tintAmber, run: () => folderPicker.open() },
        { label: qsTr("Refresh"), icon: Icons.refresh, run: () => Agents.refresh() },
        { label: qsTr("Close"), icon: Icons.close, keys: "Esc", enabled: page.openKind.length > 0 || page.pane.length > 0,
          run: () => page.back() }
    ]

    Shortcut {
        sequences: [StandardKey.New]
        enabled: page.active
        onActivated: page.startNew()
    }
    // The source-control panel.
    Shortcut {
        sequence: "Ctrl+Shift+G"
        enabled: page.active && page.gitOn
        onActivated: page.toggleGit()
    }
    Shortcut {
        sequence: "Ctrl+["
        enabled: page.active && !page.narrow
        onActivated: page.toggleList()
    }
    // One step out from the list's: the app's sidebar. A US keyboard reports
    // Ctrl+Shift+[ as Ctrl+{ too, and a press both names match comes ambiguous.
    Shortcut {
        sequences: ["Ctrl+Shift+[", "Ctrl+{"]
        enabled: page.active
        onActivated: page.toggleNav()
        onActivatedAmbiguously: page.toggleNav()
    }
    Shortcut {
        sequence: "Ctrl+]"
        enabled: page.active && (page.isThread || page.isSession)
        onActivated: page.toggleDetails()
    }
    Shortcut {
        sequences: [StandardKey.Find]
        enabled: page.active
        onActivated: listPane.focusSearch()
    }
    Shortcut {
        sequences: [StandardKey.Open]
        enabled: page.active && page.shown === "setup" && page.connected
        onActivated: folderPicker.open()
    }
    Shortcut {
        sequence: "Ctrl+Return"
        enabled: page.active && page.isSession && page.info.can_continue === true && !continueSheet.opened
        onActivated: continueSheet.open()
    }
    // The new thread starts from anywhere in its form (the task box takes its own).
    Shortcut {
        sequences: ["Ctrl+Return", "Ctrl+Enter"]
        enabled: page.active && page.shown === "new" && !newView.taskFocused && page.keysFree
        onActivated: newView.start()
    }
    // Alt+1..3: a quick pick.
    Instantiator {
        model: 3
        delegate: Shortcut {
            required property int index
            sequence: "Alt+" + (index + 1)
            enabled: page.active && page.shown === "new" && page.keysFree
            onActivated: newView.chooseQuickPick(index)
        }
    }
    // Allow the shown request: only while the composer is empty, so a habit
    // of Ctrl+Enter to send can never allow a command.
    Shortcut {
        sequences: ["Ctrl+Return", "Ctrl+Enter"]
        autoRepeat: false
        enabled: page.active && page.canAllow && !openView.composer.hasText && !linkSheet.opened && !menus.dockMenu.opened
                 && !menus.attachMenu.opened && !menus.headMenu.opened && !AppController.commandPaletteOpen
        onActivated: page.allowShown()
    }
    // 1–9 pick a question's answers while the keyboard isn't in a text field.
    Instantiator {
        model: 9
        delegate: Shortcut {
            required property int index
            sequence: String(index + 1)
            enabled: page.active && page.questioning && page.question.held !== true && !openView.composer.inputFocused
                     && !linkSheet.opened && !menus.dockMenu.opened && !menus.attachMenu.opened && !menus.headMenu.opened
                     && !AppController.commandPaletteOpen
            onActivated: Agents.questionPick(index)
        }
    }
    Shortcut {
        sequence: "Esc"
        enabled: page.active && (page.openKind.length > 0 || page.pane.length > 0)
                 && !continueSheet.opened && !folderSheet.opened && !deleteSheet.opened && !restartSheet.opened
                 && !linkSheet.opened && !menus.dockMenu.opened && !menus.planMenu.opened && !threadPicker.opened
                 && !menus.modeMenu.opened && !menus.newModeMenu.opened
                 && !openView.composer.popupOpen && !AppController.commandPaletteOpen
                 && !newView.filterInUse
                 && !rewindDialog.opened && !menus.rowMenu.opened && !menus.snoozeMenu.opened && !menus.bulkMenu.opened
                 && !menus.attachMenu.opened && !menus.headMenu.opened && page.renamingId.length === 0
        onActivated: page.back()
    }
    // Phase 6's keys (§X8), each only while no menu, sheet or palette is open.
    readonly property bool keysFree: !AppController.commandPaletteOpen && !openView.composer.popupOpen
        && !continueSheet.opened && !folderSheet.opened && !deleteSheet.opened && !restartSheet.opened
        && !linkSheet.opened && !menus.dockMenu.opened && !menus.attachMenu.opened && !menus.headMenu.opened && !menus.besideMenu.opened
        && !menus.rowMenu.opened && !menus.snoozeMenu.opened && !menus.bulkMenu.opened && !menus.diffMenu.opened && !menus.planMenu.opened
        && !gitMenu.opened && !menus.modeMenu.opened && !menus.newModeMenu.opened && !menus.runMenu.opened && !rewindDialog.opened && !branchMenu.opened
        && !switchDialog.opened && !worktreeDialog.opened && !mergeDialog.opened && !prDialog.opened
        && !threadPicker.opened && page.renamingId.length === 0
    // Deny the shown request: only while the composer is empty (with words
    // in it, Enter denies and says why).
    Shortcut {
        sequence: "Ctrl+Shift+X"
        autoRepeat: false
        enabled: page.active && page.canDeny && !openView.composer.hasText && page.keysFree
        onActivated: page.denyShown()
    }
    Shortcut {
        sequence: "Ctrl+."
        enabled: page.active && page.running && page.keysFree
        onActivated: Agents.stop()
    }
    Shortcut {
        sequence: "Alt+Down"
        enabled: page.active && page.keysFree
        onActivated: listPane.stepRow(1)
    }
    Shortcut {
        sequence: "Alt+Up"
        enabled: page.active && page.keysFree
        onActivated: listPane.stepRow(-1)
    }
    Shortcut {
        sequence: "Ctrl+M"
        enabled: page.active && page.isThread && openView.composer.settingsOpen && page.keysFree
        onActivated: openView.composer.openPicker()
    }
    Shortcut {
        sequence: "Ctrl+Shift+M"
        enabled: page.active && page.isThread && openView.composer.settingsOpen && page.keysFree
        onActivated: openView.composer.openModeMenu()
    }
    Shortcut {
        sequence: "Ctrl+Shift+D"
        enabled: page.active && page.keysFree && (page.diffShown || page.lastChangedTurn > 0)
        onActivated: page.toggleDiff()
    }
    // The run panel (§X5.1).
    Shortcut {
        sequence: "Ctrl+Shift+R"
        enabled: page.active && page.runsOn && page.keysFree
        onActivated: page.toggleRuns()
    }
    // The diff's files, one after another.
    Shortcut {
        sequence: "Ctrl+J"
        enabled: page.active && page.diffShown
        onActivated: Agents.diffStep(1)
    }
    Shortcut {
        sequence: "Ctrl+K"
        enabled: page.active && page.diffShown
        onActivated: Agents.diffStep(-1)
    }
    Shortcut {
        sequence: "F2"
        enabled: page.active && page.historyOn && page.isThread && page.renamingId.length === 0
                 && !openView.composer.inputFocused
        onActivated: page.renamingId = Agents.openId
    }

    FileDialog {
        id: imagePicker
        title: qsTr("Add image")
        fileMode: FileDialog.OpenFiles
        nameFilters: [qsTr("Images (*.png *.jpg *.jpeg *.webp *.gif)")]
        onAccepted: Agents.addImages(JSON.stringify(Array.from(selectedFiles, (u) => String(u))))
    }

    FolderDialog {
        id: folderPicker
        title: qsTr("Add a folder for agents")
        onAccepted: folderSheet.ask(Preferences.localFolder(selectedFolder.toString()))
    }
    // The new thread's "Open the folder dialog…": added at once and chosen
    // (the form's note says what that allows).
    FolderDialog {
        id: newFolderPicker
        title: qsTr("Add a folder for agents")
        onAccepted: {
            const path = Preferences.localFolder(selectedFolder.toString())
            if (path.length > 0)
                Agents.addFolderForNewThread(path)
        }
    }

    // Export…: opens once the Markdown is here, on the name the host suggests.
    FileDialog {
        id: exportDialog
        title: qsTr("Export as Markdown")
        fileMode: FileDialog.SaveFile
        defaultSuffix: "md"
        nameFilters: [qsTr("Markdown (*.md)"), qsTr("All files (*)")]
        onAccepted: Agents.saveExport(selectedFile.toString())
        onRejected: Agents.dropExport()
    }
    Connections {
        target: Agents
        function onExportFileChanged() {
            const file = Agents.exportFile
            if (file.length === 0 || exportDialog.visible)
                return
            exportDialog.currentFolder = file.slice(0, file.lastIndexOf("/"))
            exportDialog.selectedFile = file
            exportDialog.open()
        }
    }

    // ---- The list ----
    AgentsList {
        id: listPane
        visible: page.narrow ? page.listOnly : page.listWidth > 0
        width: page.narrow ? page.width : page.listWidth
        height: page.height
        clip: true
        view: page
        onNewThreadRequested: page.startNew()
        onRestartRequested: restartSheet.open()
        onRowMenuRequested: (row, x, y) => menus.openRowMenu(row, x, y)
        onBulkMenuRequested: (x, y) => menus.bulkMenu.openAt(x, y, true, false)
        onSnoozeRequested: (ids, x, y) => menus.snooze(ids, x, y, "", 0)
        onDeleteRequested: (ids) => deleteSheet.ask(ids)
    }

    // ---- The right side ----
    Item {
        id: mainPane
        visible: !page.listOnly
        x: page.narrow ? 0 : page.listWidth
        width: page.width - x
        height: page.height
        clip: true

        // Header: the title and where it stands, then Details and Stop.
        AgentsHeader {
            id: head
            width: parent.width
            height: 56
            view: page
            runMenuOpened: menus.runMenu.opened
            besideMenuOpened: menus.besideMenu.opened
            moreOffered: menus.headMenu.actions.length > 0
            onListToggleRequested: page.toggleList()
            onRunMenuRequested: (x, y) => menus.runMenu.openAt(x, y)
            onBesideMenuRequested: (x, y) => menus.besideMenu.openAt(x, y, false, true)
            onMoreRequested: (x, y) => menus.headMenu.openAt(x, y, false, true)
        }
        Rectangle {
            id: headLine
            y: head.height
            width: parent.width
            height: 1
            color: Theme.line
        }

        // ---- A thread or a session ----
        AgentsThread {
            id: openView
            visible: (page.isThread || page.isSession || page.isPreview) && !page.diffShown && !page.prDetailShown
            anchors.top: headLine.bottom
            anchors.bottom: parent.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.rightMargin: page.inspectorWidth + page.gitWidth
            view: page
            detailsVisible: inspector.visible
            settling: page.askSettling
            onLinkAsked: (key, index) => linkSheet.ask(key, index)
            onImplementMenuRequested: (itemId, x, y) => {
                menus.planItem = itemId
                const p = page.mapFromItem(null, x, y)
                menus.planMenu.openAt(p.x, p.y - 30, true, true)
            }
            onAllowRequested: (forThread) => page.allowShown(forThread)
            onDenyRequested: page.denyShown()
            onOverflowRequested: (x, y) => {
                const p = page.mapFromItem(null, x, y)
                menus.dockMenu.openAt(p.x, p.y - 30, true, true)
            }
            onAttachRequested: (x, y) => {
                const p = page.mapFromItem(null, x, y)
                menus.attachMenu.openAt(p.x, p.y, true, false)
            }
            onPickerRequested: (x, y) => {
                const p = page.mapFromItem(null, x, y)
                threadPicker.openAt(p.x, p.y)
            }
            onModeMenuRequested: (x, y) => {
                const p = page.mapFromItem(null, x, y)
                menus.modeMenu.openAt(p.x, p.y, true, false)
            }
            onAddFolderRequested: page.addFolder("")
            onFolderRequested: (path, session) => folderSheet.ask(path, session)
            onContinueRequested: continueSheet.open()
        }

        // ---- Details: the plan, the changes, where it runs ----
        AgentsDetails {
            id: inspector
            anchors.top: headLine.bottom
            anchors.bottom: parent.bottom
            anchors.right: parent.right
            width: overlay ? Math.min(280, mainPane.width - 40) : page.inspectorWidth
            view: page
            modeIcon: openView.composer.modeIcon
        }

        // ---- Source control, beside the transcript or over it ----
        Rectangle {
            id: gitPane
            readonly property bool overlay: !page.gitInline
            visible: page.gitShown
            anchors.top: headLine.bottom
            anchors.bottom: parent.bottom
            anchors.right: parent.right
            width: overlay ? Math.min(360, mainPane.width - 40) : page.gitWidth
            color: Theme.surface
            clip: true
            z: 3
            Rectangle {
                width: 1
                height: parent.height
                color: Theme.line
            }
            AgentGitPanel {
                x: 1
                width: parent.width - 1
                height: parent.height
                git: page.gitState
                now: page.now
                onClosed: Agents.gitPanel(false)
                onBranchMenuAt: (x, y) => {
                    const p = page.mapFromItem(null, x, y)
                    branchMenu.anchorX = p.x
                    branchMenu.anchorY = p.y
                    Agents.gitBranchMenu(true)
                }
                onSwitchAsked: (branch, files) => switchDialog.ask(branch, files)
                onPushMenuAt: (x, y, actions) => {
                    const p = page.mapFromItem(null, x, y)
                    gitMenu.actions = actions
                    gitMenu.openAt(p.x, p.y, false, false)
                }
                onRemoveWorktree: (branch, unpushed, dirty) => worktreeDialog.ask("", branch, unpushed, dirty)
                onOpenFile: (path) => Agents.diffUncommitted(path)
            }
        }

        // ---- The run panel, in the same slot (§X5.1) ----
        Rectangle {
            id: runPane
            readonly property bool overlay: !page.gitInline
            visible: page.runsShown
            anchors.top: headLine.bottom
            anchors.bottom: parent.bottom
            anchors.right: parent.right
            width: overlay ? Math.min(360, mainPane.width - 40) : page.gitWidth
            color: Theme.surface
            clip: true
            z: 3
            Rectangle {
                width: 1
                height: parent.height
                color: Theme.line
            }
            AgentRunPanel {
                x: 1
                width: parent.width - 1
                height: parent.height
                runs: page.runsState
                now: page.now
                onClosed: Agents.runPanel(false)
            }
        }

        // ---- The app the agent uses on a phone, in the same slot ----
        Rectangle {
            id: phonePane
            readonly property bool overlay: !page.gitInline
            visible: page.phoneShown
            anchors.top: headLine.bottom
            anchors.bottom: parent.bottom
            anchors.right: parent.right
            width: overlay ? Math.min(360, mainPane.width - 40) : page.gitWidth
            color: Theme.surface
            clip: true
            z: 3
            Rectangle {
                width: 1
                height: parent.height
                color: Theme.line
            }
            // Its picture is only drawn while it shows.
            Loader {
                x: 1
                width: parent.width - 1
                height: parent.height
                active: page.phoneShown
                sourceComponent: AgentPhonePanel {
                    info: page.phoneApp
                    onClosed: {
                        if (page.phoneApp.phase === "ended")
                            Mirror.stop(page.phoneApp.key)
                        else
                            page.togglePhone()
                    }
                }
            }
        }

        // ---- Pull requests ----
        AgentPrList {
            visible: page.shown === "prs" && !page.prDetailShown && !page.diffShown
            anchors.top: headLine.bottom
            anchors.bottom: parent.bottom
            width: parent.width
            prs: page.prsState
            folders: page.setup.folders || []
            now: page.now
            onOpenThread: (id) => page.openRow("thread", id)
            onOpenDetail: (repo, number) => Agents.prDetailOpen(repo, number)
        }

        // ---- A pull request, read-only (§X6.6) ----
        AgentPrDetail {
            visible: page.prDetailShown
            anchors.top: headLine.bottom
            anchors.bottom: parent.bottom
            width: parent.width
            z: 4
            detail: page.prDetailState
            now: page.now
            onLinkActivated: (key, index) => linkSheet.ask(key, index)
            onAskInNewThread: (repo, number, folderId) => page.askInNewThread(repo, number, folderId)
        }

        // ---- A new thread: where first, then what (direction C) ----
        AgentsNewThread {
            id: newView
            visible: page.shown === "new"
            anchors.top: headLine.bottom
            anchors.bottom: parent.bottom
            width: parent.width
            view: page
            modeIcon: menus.newModeMenu.iconFor(newView.mode)
            onFolderDialogRequested: newFolderPicker.open()
            onMenuRequested: (x, y, actions) => {
                const p = page.mapFromItem(null, x, y)
                gitMenu.actions = actions
                gitMenu.openAt(p.x, p.y, false, false)
            }
            onModeMenuRequested: (x, y, height) => menus.newModeMenu.openAt(x, y, false, false, height)
        }

        // ---- What a turn, or the whole thread, changed ----
        AgentsDiff {
            visible: page.diffShown
            anchors.top: headLine.bottom
            anchors.bottom: parent.bottom
            width: parent.width
            view: page
            onFilesRequested: (x, y) => menus.diffMenu.openAt(x, y, false, false)
        }

        // ---- Bring in earlier sessions ----
        AgentImport {
            id: importView
            visible: page.shown === "import"
            anchors.top: headLine.bottom
            anchors.bottom: parent.bottom
            width: parent.width
            importState: page.importState
            busy: Agents.busy
            onPreviewed: (id) => Agents.previewOpen(id)
            onVisibleChanged: if (visible) Qt.callLater(() => importView.focusSearch())
        }

        // ---- Setup ----
        Flickable {
            id: setupView
            visible: page.shown === "setup"
            anchors.top: headLine.bottom
            anchors.bottom: parent.bottom
            width: parent.width
            contentHeight: setupArea.height + 32
            boundsBehavior: Flickable.StopAtBounds
            clip: true
            AgentSetup {
                id: setupArea
                x: Theme.rowPadding
                y: 12
                width: Math.min(960, setupView.width - 2 * Theme.rowPadding)
                setup: page.setup
                gitSetup: page.gitSetup
                onAddFolderRequested: page.addFolder("")
                onImportRequested: page.openImport()
                onRemoveWorktree: (id, branch, unpushed) => worktreeDialog.ask(id, branch, unpushed, 0)
            }
            TouchpadGlide { view: setupView }
        }
        G7ScrollBar {
            flickable: setupView
            anchors.top: setupView.top
            anchors.bottom: setupView.bottom
            anchors.right: setupView.right
        }
    }

    // ---- Sheets ----

    AgentsFolderSheet {
        id: folderSheet
        view: page
    }
    AgentsContinueSheet {
        id: continueSheet
        view: page
    }
    AgentsRestartSheet {
        id: restartSheet
        view: page
    }
    AgentsLinkSheet {
        id: linkSheet
        view: page
    }

    AgentsMenus {
        id: menus
        anchors.fill: parent
        z: 20
        view: page
        dockActions: openView.dockActions
        pickedSnoozed: listPane.pickedSnoozed
        onImageRequested: imagePicker.open()
        onEditScriptsRequested: (folderId) => page.editScripts(folderId)
        onDeleteRequested: (ids) => deleteSheet.ask(ids)
        onComposerFocusRequested: openView.composer.focusInput()
    }
    AgentRewindDialog {
        id: rewindDialog
        rewind: page.rewindState
    }

    // ---- Source control's menus and dialogs ----
    AgentBranchMenu {
        id: branchMenu
        branches: page.gitState.branches || ({})
        agentName: page.agentName
        locked: page.running ? "running" : ((page.gitState.status || {}).worktree || {}).id !== undefined ? "worktree" : ""
        changed: ((page.gitState.status || {}).files || []).length
        onSwitchAsked: (branch) => {
            Agents.gitBranchMenu(false)
            switchDialog.ask(branch, branchMenu.changed)
        }
    }
    AgentSwitchDialog {
        id: switchDialog
    }
    AgentWorktreeDialog {
        id: worktreeDialog
    }
    AgentMergeDialog {
        id: mergeDialog
        merge: page.gitState.merge || ({})
        pr: (page.gitState.pr || {}).pr || ({})
    }
    AgentPrDialog {
        id: prDialog
        form: page.gitState.form || ({})
        agentName: page.agentName
        defaultBranch: (page.gitState.status || {}).defaultBranch || ""
        pushed: ((page.gitState.status || {}).upstream || "").length > 0 && ((page.gitState.status || {}).ahead || 0) <= 0
        busy: ((page.gitState.job || {}).running === true)
        canAsk: !page.running
        problem: {
            const r = (page.gitState.refused || {}).reason || ""
            return r === "pr_exists" ? qsTr("This branch already has a pull request.")
                : r === "not_pushed" ? qsTr("Push this branch to open a pull request.")
                : r === "not_github" ? qsTr("This folder's remote isn't on GitHub.")
                : ""
        }
    }
    PopupMenu {
        id: gitMenu
        panelWidth: 240
    }

    // The model control's panels: the open thread's, and the new-thread form's.
    AgentModelPicker {
        id: threadPicker
        picker: page.composerState.picker || ({})
        pcName: AppController.deviceName
        onOpenedChanged: if (!opened) openView.composer.focusInput()
    }

    AgentsDeleteSheet {
        id: deleteSheet
        view: page
    }
}
