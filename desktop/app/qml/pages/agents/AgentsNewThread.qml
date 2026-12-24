// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// A new thread: where it works (the folders), then what it should do, what it
// runs with and its mode.
FocusScope {
    id: newView
    required property AgentsState view
    // The mode's glyph, as its menu shows it.
    required property string modeIcon
    readonly property bool taskFocused: taskInput.activeFocus
    // Words in the folder filter, which Esc clears.
    readonly property bool filterInUse: whereView.filterInUse

    signal folderDialogRequested()
    signal menuRequested(real x, real y, var actions)
    signal modeMenuRequested(real x, real y, real controlHeight)

    function chooseQuickPick(index) { runWith.choose(index) }
    function openModeMenu() {
        const p = newView.view.mapFromItem(newModeChip, 0, newModeChip.height)
        newView.modeMenuRequested(p.x, p.y, newModeChip.height)
    }

    // The form's folder and agent are the relay's: the folder chosen
    // here, and the agent of the quick pick (for a folder, what its
    // newest thread ran).
    readonly property string folder: newView.view.newPicker.folder || ""
    readonly property string agent: newView.view.newPicker.agent || ""
    // The form's mode: the one the folder remembers for the agent
    // (never Plan; ask first in a new folder) until another is picked.
    readonly property string mode: newView.view.newPicker.mode || "ask"
    readonly property var folderInfo: newView.view.usableFolders.find((f) => f.id === newView.folder) || null
    readonly property bool hasFolder: folderInfo !== null
    readonly property bool hasAgent: agent.length > 0 && newView.view.readyAgents.some((a) => a.id === newView.agent)
    // Where and What side by side while both fit; else one at a time, Where first.
    readonly property bool twoColumns: width >= 700
    property string step: "what"
    readonly property bool whereShown: twoColumns || step === "where"
    readonly property bool whatShown: twoColumns || step === "what"
    readonly property real whereWidth: twoColumns ? Math.round(Math.min(320, Math.max(264, width * 0.34))) : width

    function chooseFolder(id) {
        Agents.newForm("", id)
        if (!twoColumns)
            step = "what"
    }
    // The form opens: the cards keep this order, the tree is read
    // afresh, and the folder used last is chosen when none is.
    function opened() {
        whereView.opened()
        const keep = hasFolder ? folder : (whereView.order.length > 0 ? whereView.order[0] : "")
        Agents.newForm("", keep)
        step = keep.length > 0 ? "what" : "where"
    }
    // Ctrl+N: the task box when a folder is chosen, else the filter.
    function focusFirst() {
        if (newView.view.reviewing)
            newView.forceActiveFocus()
        else if (hasFolder || whereView.order.length > 0)
            taskInput.forceActiveFocus()
        else
            whereView.focusFilter()
    }
    function start() {
        if (!hasAgent || !hasFolder)
            return
        // "Ask in a new thread…": the host writes the review message itself.
        if (newView.view.reviewing) {
            Agents.prReviewNewThread(newView.agent, newView.folder, newView.mode,
                                     newView.view.reviewChip.repo || "", newView.view.reviewChip.number || 0)
            return
        }
        const task = taskInput.text.trim()
        if (task.length === 0)
            return
        if (worktreeFields.worktree) {
            if (!worktreeFields.branchOk)
                return
            Agents.startWorktree(newView.agent, newView.folder, task, newView.mode,
                                 worktreeFields.branch, worktreeFields.base)
        } else {
            Agents.start(newView.agent, newView.folder, task, newView.mode)
        }
        taskInput.text = ""
    }
    readonly property bool canStart: hasAgent && hasFolder && (newView.view.reviewing || (taskInput.text.trim().length > 0
                                     && (!worktreeFields.worktree || worktreeFields.branchOk)))
    // The branch the header shows: the one being branched from while
    // a worktree is chosen, else the folder's as its newest thread saw it.
    readonly property string branchShown: {
        if (worktreeFields.worktree && worktreeFields.bases.length > 0)
            return (worktreeFields.bases.find((b) => b.current === true) || {}).name || ""
        return folderInfo && folderInfo.last ? (folderInfo.last.branch || "") : ""
    }

    // ---- Where ----
    AgentsNewFolders {
        id: whereView
        visible: newView.whereShown
        width: newView.whereWidth
        height: parent.height
        view: newView.view
        folder: newView.folder
        twoColumns: newView.twoColumns
        onFolderChosen: (id) => newView.chooseFolder(id)
        onTaskRequested: taskInput.forceActiveFocus()
        onFolderDialogRequested: newView.folderDialogRequested()
    }
    G7ScrollBar {
        visible: newView.whereShown
        flickable: whereView
        anchors.top: whereView.top
        anchors.bottom: whereView.bottom
        anchors.right: whereView.right
    }
    Rectangle {
        visible: newView.twoColumns
        x: newView.whereWidth
        width: 1
        height: parent.height
        color: Theme.line
    }

    // ---- What ----
    Flickable {
        id: whatView
        visible: newView.whatShown
        x: newView.twoColumns ? newView.whereWidth + 1 : 0
        width: parent.width - x
        height: parent.height
        contentHeight: form.height + 32
        boundsBehavior: Flickable.StopAtBounds
        clip: true
        layer.enabled: GraphicsInfo.api === GraphicsInfo.Software

        Column {
            id: form
            x: newView.twoColumns ? 24 : 16
            y: 16
            width: Math.min(720, whatView.width - x - 16)
            spacing: 16

            // The folder: its name, branch and path. In one column it goes back to Where.
            AgentsNewFolderHead {
                width: parent.width
                height: 44
                twoColumns: newView.twoColumns
                folderInfo: newView.folderInfo
                branchShown: newView.branchShown
                onBackRequested: newView.step = "where"
            }

            // In place of the prompt: the pull request this thread reviews.
            Row {
                visible: newView.view.reviewing
                spacing: 6
                Chip {
                    anchors.verticalCenter: parent.verticalCenter
                    iconPath: AgentGitGlyphs.pullRequest
                    text: qsTr("Review pull request #%1").arg(newView.view.reviewChip.number || 0)
                    selected: true
                }
                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    iconPath: Icons.close
                    iconSize: 14
                    label: qsTr("Remove")
                    onClicked: newView.view.reviewChip = ({})
                }
            }
            Rectangle {
                visible: !newView.view.reviewing
                width: parent.width
                height: Math.min(Math.max(taskInput.contentHeight + 24, 110), 260)
                radius: Theme.rowRadius
                color: Theme.raised
                border.width: taskInput.activeFocus ? 1 : 0
                border.color: Theme.focusRing
                Flickable {
                    id: taskScroll
                    anchors.fill: parent
                    anchors.margins: 12
                    contentHeight: taskInput.contentHeight
                    clip: true
                    boundsBehavior: Flickable.StopAtBounds
                    TextEdit {
                        id: taskInput
                        width: taskScroll.width
                        wrapMode: TextEdit.Wrap
                        textFormat: TextEdit.PlainText
                        font.family: Theme.fontUi
                        font.pixelSize: Theme.typography.body.size
                        color: Theme.surfaceContent
                        selectionColor: Theme.selection
                        selectedTextColor: Theme.surfaceContent
                        Accessible.name: qsTr("What should it do?")
                        // Ctrl+Enter starts it; Enter starts a new line.
                        Keys.onPressed: (event) => {
                            if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                                && (event.modifiers & Qt.ControlModifier)) {
                                newView.start()
                                event.accepted = true
                            }
                        }
                        onCursorRectangleChanged: {
                            if (cursorRectangle.y + cursorRectangle.height > taskScroll.contentY + taskScroll.height)
                                taskScroll.contentY = cursorRectangle.y + cursorRectangle.height - taskScroll.height
                        }
                        Txt {
                            visible: taskInput.text.length === 0
                            width: taskInput.width
                            text: qsTr("What should it do?")
                            muted: true
                        }
                    }
                }
            }

            // What it runs with: quick picks and Other…; no agent that can start: Setup.
            AgentRunWith {
                id: runWith
                visible: newView.view.readyAgents.length > 0
                width: parent.width
                picker: newView.view.newPicker
                pcName: AppController.deviceName
                onMenu: (x, y, actions) => {
                    const p = newView.view.mapFromItem(null, x, y)
                    newView.menuRequested(p.x, p.y, actions)
                }
            }
            Row {
                visible: newView.view.readyAgents.length === 0
                width: parent.width
                spacing: 12
                Txt {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Set up an agent first.")
                    role: "body"
                    muted: true
                }
                Button {
                    anchors.verticalCenter: parent.verticalCenter
                    variant: "tonal"
                    size: "sm"
                    iconPath: Icons.settings
                    text: qsTr("Setup")
                    onClicked: newView.view.openSetup()
                }
            }

            // The mode, in the agent's own words: the menu lists the ones it offers.
            Column {
                visible: newView.hasAgent && newView.view.newPicker.control === true
                width: parent.width
                spacing: 6
                Txt {
                    text: qsTr("Mode")
                    role: "label"
                    muted: true
                }
                Rectangle {
                    id: newModeChip
                    objectName: "newMode"
                    readonly property bool warn: newView.view.newPicker.modeWarn === true
                    width: newModeRow.implicitWidth + 20
                    height: 32
                    radius: Theme.radiusSm
                    color: warn ? Theme.wash(Theme.tintAmber)
                        : (newModeHover.hovered ? Theme.surfaceContainerHighest : Theme.surfaceContainerHigh)
                    Accessible.role: Accessible.ButtonMenu
                    Accessible.name: newModeText.text
                    Accessible.description: newView.view.newPicker.modeLine || ""
                    Accessible.onPressAction: newView.openModeMenu()
                    Row {
                        id: newModeRow
                        x: 10
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 6
                        Icon {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 15
                            height: 15
                            path: newView.modeIcon
                            color: newModeChip.warn ? Theme.tintAmber : Theme.surfaceContentVariant
                        }
                        Txt {
                            id: newModeText
                            anchors.verticalCenter: parent.verticalCenter
                            text: newView.view.newPicker.modeName || newView.mode
                            weight: 600
                            color: newModeChip.warn ? Theme.tintAmber : Theme.surfaceContent
                            maximumLineCount: 1
                        }
                        Icon {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 12
                            height: 12
                            path: Icons.chevronDown
                            color: newModeChip.warn ? Theme.tintAmber : Theme.surfaceContentVariant
                        }
                    }
                    HoverHandler {
                        id: newModeHover
                    }
                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: newView.openModeMenu()
                    }
                }
                Txt {
                    width: parent.width
                    text: newView.view.newPicker.modeLine || ""
                    role: "bodySmall"
                    muted: true
                    wrapMode: Text.WordWrap
                    elide: Text.ElideNone
                }
            }

            // Work in this folder, or in a new worktree on its own branch.
            AgentWorktreeFields {
                id: worktreeFields
                visible: worktreeFields.available && !newView.view.reviewing
                width: parent.width
                folderId: newView.folder
                gitSetup: newView.view.gitSetup
                words: taskInput.text
                onBasesMenu: (x, y, actions) => {
                    const p = newView.view.mapFromItem(null, x, y)
                    newView.menuRequested(p.x, p.y, actions)
                }
            }

            Item {
                width: parent.width
                height: startButton.height
                Txt {
                    visible: newView.hasAgent && !newView.hasFolder
                    anchors.left: parent.left
                    anchors.right: startButton.left
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Choose a folder.")
                    role: "bodySmall"
                    muted: true
                    maximumLineCount: 1
                }
                Button {
                    id: startButton
                    anchors.right: parent.right
                    text: qsTr("Start")
                    busy: Agents.busy || (newView.view.gitSetup.creating || {}).running === true
                    enabled: newView.canStart
                    onClicked: newView.start()
                }
            }
        }
        TouchpadGlide { view: whatView }
    }
    G7ScrollBar {
        visible: newView.whatShown
        flickable: whatView
        anchors.top: whatView.top
        anchors.bottom: whatView.bottom
        anchors.right: whatView.right
    }
}
