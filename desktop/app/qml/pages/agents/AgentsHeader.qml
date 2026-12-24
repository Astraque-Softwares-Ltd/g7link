// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// Over the Agents page's right side: the sidebar's and the list's toggles,
// the title and where it stands, and what can be done with what's open.
Item {
    id: head
    required property AgentsState view
    required property bool runMenuOpened
    required property bool besideMenuOpened
    // The thread's menu has something in it.
    required property bool moreOffered

    signal listToggleRequested()
    signal runMenuRequested(real x, real y)
    signal besideMenuRequested(real x, real y)
    signal moreRequested(real x, real y)

    // Hides or shows the app's sidebar (Ctrl+Shift+[), from every view of the head.view.
    IconButton {
        id: navToggle
        objectName: "navToggle"
        x: 8
        anchors.verticalCenter: parent.verticalCenter
        iconPath: head.view.navIcon
        checked: !Agents.navHidden
        label: Agents.navHidden ? qsTr("Show the sidebar") : qsTr("Hide the sidebar")
        onClicked: head.view.toggleNav()
    }
    IconButton {
        id: backButton
        visible: head.view.narrow || head.view.diffShown || head.view.prDetailShown || head.view.isPreview || head.view.shown === "import"
                 || head.view.shown === "prs"
        anchors.left: navToggle.right
        anchors.leftMargin: 4
        anchors.verticalCenter: parent.verticalCenter
        iconPath: Icons.back
        label: head.view.diffShown && head.view.diffState.scope === "pr" ? qsTr("Back to the pull request")
            : (head.view.diffShown || head.view.prDetailShown) && head.view.isThread ? qsTr("Back to the thread")
            : qsTr("Back to the list")
        onClicked: head.view.back()
    }
    // Hides or shows the thread list (Ctrl+[).
    IconButton {
        id: listToggle
        visible: !head.view.narrow && !backButton.visible
        anchors.left: navToggle.right
        anchors.leftMargin: 4
        anchors.verticalCenter: parent.verticalCenter
        iconPath: head.view.listIcon
        checked: head.view.listShown
        label: head.view.listShown ? qsTr("Hide the thread list") : qsTr("Show the thread list")
        onClicked: head.listToggleRequested()
    }
    Column {
        anchors.left: backButton.visible ? backButton.right : listToggle.right
        anchors.leftMargin: 8
        anchors.right: headButtons.left
        anchors.rightMargin: 12
        anchors.verticalCenter: parent.verticalCenter
        spacing: 1
        Txt {
            width: parent.width
            text: head.view.diffShown ? qsTr("Changes")
                : head.view.prDetailShown ? qsTr("Pull request #%1").arg(head.view.prDetailState.number || 0)
                : head.view.shown === "setup" ? qsTr("Setup")
                : head.view.shown === "import" ? qsTr("Bring in earlier sessions")
                : head.view.shown === "prs" ? qsTr("Pull requests")
                : head.view.shown === "new" ? qsTr("New thread") : (head.view.info.title || "")
            role: "title"
            maximumLineCount: 1
        }
        Txt {
            visible: head.view.diffShown || head.view.prDetailShown || head.view.isPreview || head.view.shown === "import"
            width: parent.width
            text: head.view.diffShown && head.view.diffState.scope === "pr" ? ((head.view.prDetailState.pr || {}).title || "")
                : head.view.prDetailShown ? [head.view.prDetailState.repo || "", (head.view.prDetailState.pr || {}).title || ""]
                                       .filter((x) => x.length > 0).join(" · ")
                : head.view.diffShown ? (head.view.info.title || "")
                : head.view.isPreview ? [head.view.info.agent_name, head.view.info.shown_cwd,
                                    new Date(head.view.info.updated_ms || 0).toLocaleDateString(Qt.locale(), Locale.ShortFormat)]
                                   .filter((x) => (x || "").length > 0).join(" · ")
                : (head.view.importState.total || 0) > 0
                    ? qsTr("%n sessions on this PC", "", head.view.importState.total) : ""
            role: "bodySmall"
            muted: true
            maximumLineCount: 1
        }
        Row {
            width: parent.width
            spacing: 6
            visible: (head.view.isThread || head.view.isSession) && !head.view.diffShown && !head.view.prDetailShown
            AgentStateMark {
                anchors.verticalCenter: parent.verticalCenter
                phase: head.view.phase
                guess: head.view.isSession && head.view.info.guess === true && head.view.phase === "needs_you"
            }
            Txt {
                id: stateLine
                width: Math.min(implicitWidth, parent.width - 18 - (forkLink.visible ? forkLink.width + 6 : 0))
                anchors.verticalCenter: parent.verticalCenter
                text: [head.view.stateWord, head.view.agentName, head.view.isSession ? head.view.info.shown_cwd
                       : (head.view.info.worktree || "").length > 0 ? head.view.info.folder + " · " + qsTr("worktree") : head.view.info.folder,
                       head.view.info.found === true ? qsTr("Brought in") : head.view.originText, head.view.openOnText]
                    .filter((s) => (s || "").length > 0).join(" · ")
                role: "bodySmall"
                muted: true
                maximumLineCount: 1
            }
            // A fork links back to the thread it came from.
            Txt {
                id: forkLink
                readonly property var from: head.view.info.forkOf || ({})
                visible: head.view.isThread && (from.title || "").length > 0
                width: Math.min(implicitWidth, parent.width / 2)
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Fork of %1").arg(from.title || "")
                role: "bodySmall"
                color: Theme.accent
                maximumLineCount: 1
                Accessible.role: Accessible.Link
                Accessible.name: text
                Accessible.onPressAction: head.view.openRow("thread", forkLink.from.id)
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: head.view.openRow("thread", forkLink.from.id)
                }
            }
        }
        Txt {
            visible: head.view.shown === "setup" || head.view.shown === "new"
            width: parent.width
            text: head.view.shown === "new"
                ? qsTr("It runs on this PC, in the folder you choose.")
                : (head.view.narrow ? qsTr("Agents, folders and phones")
                               : qsTr("Agents, the folders they may work in, and your phones"))
            role: "bodySmall"
            muted: true
            maximumLineCount: 1
        }
    }
    Row {
        id: headButtons
        anchors.right: parent.right
        anchors.rightMargin: 12
        anchors.verticalCenter: parent.verticalCenter
        spacing: 8
        // The diff's scope: this turn, or the whole thread.
        Segmented {
            visible: head.view.diffShown && (head.view.diffState.canWhole === true || head.view.diffState.scope === "uncommitted"
                                        || head.view.diffState.scope === "pr")
            options: head.view.diffState.scope === "pr" ? [{ value: "pr", label: qsTr("Pull request") }]
                : (head.view.gitOn ? [{ value: "uncommitted", label: qsTr("Uncommitted") }] : [])
                .concat(head.view.diffState.canTurn === true ? [{ value: "turn", label: qsTr("This turn") }] : [])
                .concat(head.view.diffState.canWhole === true ? [{ value: "thread", label: qsTr("Whole thread") }] : [])
            value: head.view.diffState.scope || "turn"
            onPicked: (value) => Agents.diffScope(value)
        }
        AgentGitStrip {
            id: headStrip
            visible: head.view.gitOn && !head.view.diffShown && !head.view.prDetailShown && headStrip.repo
            anchors.verticalCenter: parent.verticalCenter
            info: head.view.gitState.strip || ({})
            open: head.view.gitShown
            onClicked: head.view.toggleGit()
        }
        // The Run menu: the folder's scripts (§X5.1); a ring while one runs.
        Item {
            visible: head.view.runsOn && !head.view.diffShown && !head.view.prDetailShown
            anchors.verticalCenter: parent.verticalCenter
            width: runButton.width
            height: runButton.height
            IconButton {
                id: runButton
                iconPath: Icons.play
                checked: head.runMenuOpened || head.view.runsShown
                label: qsTr("Run")
                onClicked: {
                    const p = head.view.mapFromItem(runButton, runButton.width, runButton.height)
                    head.runMenuRequested(p.x, p.y)
                }
            }
            Spinner {
                visible: (head.view.runsState.running || 0) > 0
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                width: 10
                height: 10
            }
        }
        // The app the agent uses on a phone, beside the chat.
        IconButton {
            objectName: "phoneApp"
            visible: head.view.phoneOn && !head.view.diffShown && !head.view.prDetailShown
            anchors.verticalCenter: parent.verticalCenter
            iconPath: Icons.phone
            checked: head.view.phoneShown
            label: qsTr("%1 on the phone").arg(head.view.phoneApp.title || "")
            onClicked: head.view.togglePhone()
        }
        // The phone beside this PC and the pane it shows: the menu switches it (§V9.1).
        Rectangle {
            id: besidePill
            function openMenu() {
                const p = head.view.mapFromItem(besidePill, besidePill.width, besidePill.height)
                head.besideMenuRequested(p.x, p.y)
            }
            visible: head.view.besideShown && !head.view.diffShown && !head.view.prDetailShown
            anchors.verticalCenter: parent.verticalCenter
            width: besideRow.implicitWidth + 20
            height: 28
            radius: Theme.radiusSm
            color: head.besideMenuOpened ? Theme.activeFill : besideHover.hovered ? Theme.selection : Theme.raised
            border.width: besidePill.activeFocus ? 1 : 0
            border.color: Theme.focusRing
            activeFocusOnTab: true
            Accessible.role: Accessible.ButtonMenu
            Accessible.name: besideText.text
            Accessible.onPressAction: besidePill.openMenu()
            Keys.onPressed: (event) => {
                if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
                    besidePill.openMenu()
                    event.accepted = true
                }
            }
            Row {
                id: besideRow
                x: 10
                anchors.verticalCenter: parent.verticalCenter
                spacing: 6
                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 14
                    height: 14
                    path: head.view.besideIcon
                    color: Theme.surfaceContentVariant
                }
                Txt {
                    id: besideText
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, head.view.narrow ? 140 : 240)
                    text: qsTr("%1 shows %2").arg(head.view.beside.name || "").arg(head.view.paneName(head.view.beside.pane || ""))
                    role: "bodySmall"
                    weight: 500
                    maximumLineCount: 1
                }
                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 12
                    height: 12
                    path: Icons.chevronDown
                    color: Theme.surfaceContentVariant
                }
            }
            HoverHandler {
                id: besideHover
                cursorShape: Qt.PointingHandCursor
            }
            TapHandler {
                onTapped: besidePill.openMenu()
            }
        }
        // The thread's menu: continue it on a phone, and its marks.
        IconButton {
            id: headMore
            visible: head.view.isThread && !head.view.diffShown && !head.view.prDetailShown && head.moreOffered
            anchors.verticalCenter: parent.verticalCenter
            iconPath: Icons.more
            label: qsTr("More")
            onClicked: {
                const p = head.view.mapFromItem(headMore, headMore.width, headMore.height)
                head.moreRequested(p.x, p.y)
            }
        }
        // Hides or shows the details beside the thread (Ctrl+]), mirroring the list's toggle.
        IconButton {
            visible: (head.view.isThread || head.view.isSession) && !head.view.diffShown && !head.view.prDetailShown
            anchors.verticalCenter: parent.verticalCenter
            iconPath: head.view.detailsIcon
            checked: head.view.detailsShown
            label: qsTr("Details")
            onClicked: head.view.toggleDetails()
        }
    }
}
