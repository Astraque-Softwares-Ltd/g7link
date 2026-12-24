// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// Under the timeline: the plan, a server the thread started, the question or
// the request it waits on, then the reply box, or Continue here.
Column {
    id: bottomBar
    required property AgentsState view
    required property bool detailsVisible
    required property bool settling
    // The dock and the question take at most half of this.
    required property real paneHeight

    readonly property alias composer: composer
    readonly property var dockActions: dock.overflowActions

    signal sent()
    signal allowRequested(bool forThread)
    signal denyRequested()
    signal overflowRequested(real x, real y)
    signal attachRequested(real x, real y)
    signal pickerRequested(real x, real y)
    signal modeMenuRequested(real x, real y)
    signal addFolderRequested()
    signal folderRequested(string path, string session)
    signal continueRequested()

    // Points at what it waits on.
    function pulse() { bottomBar.view.questioning ? questionDock.pulse() : dock.pulse() }

    bottomPadding: 6
    spacing: 8

    // The agent's plan, pinned here while Details is closed.
    AgentsPlanLine {
        width: parent.width
        view: bottomBar.view
        detailsVisible: bottomBar.detailsVisible
    }

    // A usage window near its end: pinned, never a row of the timeline.
    Row {
        visible: bottomBar.view.isThread && bottomBar.view.limitText.length > 0
        width: parent.width
        spacing: 8
        Icon {
            anchors.verticalCenter: parent.verticalCenter
            width: 14
            height: 14
            path: bottomBar.view.limitTold ? Icons.bell : Icons.history
            color: AgentPalette.needsYou
        }
        Txt {
            width: parent.width - 22
            anchors.verticalCenter: parent.verticalCenter
            text: bottomBar.view.limitText
            role: "bodySmall"
            color: AgentPalette.needsYou
            maximumLineCount: 1
        }
    }

    AgentsServerLine {
        width: parent.width
        view: bottomBar.view
    }

    // The question it waits on: one ask at a time, at most half the column.
    AgentQuestionDock {
        id: questionDock
        function pulse() { questionPulse.restart() }
        visible: bottomBar.view.questioning
        width: parent.width
        height: visible ? Math.min(implicitHeight, bottomBar.paneHeight / 2) : 0
        question: bottomBar.view.question
        busy: Agents.busy
        onPicked: (index) => Agents.questionPick(index)
        onBack: Agents.questionStep(false)
        onNext: Agents.questionStep(true)
        onSend: Agents.questionSend()
        onSecretTyped: (text) => Agents.questionSecret(text)
        onOverflowRequested: (x, y) => bottomBar.overflowRequested(x, y)
        SequentialAnimation on opacity {
            id: questionPulse
            running: false
            NumberAnimation { to: 0.55; duration: Theme.reduceMotion ? 0 : 120 }
            NumberAnimation { to: 1; duration: Theme.reduceMotion ? 0 : 240 }
        }
    }

    // The request it waits on: one at a time, at most half the column,
    // but never so little that its buttons are squeezed out.
    AgentDock {
        id: dock
        function pulse() { pulseAnim.restart() }
        visible: bottomBar.view.asking
        width: parent.width
        height: visible ? Math.min(implicitHeight, Math.max(floorHeight, bottomBar.paneHeight / 2)) : 0
        ask: bottomBar.view.ask
        agentName: bottomBar.view.agentName
        folder: bottomBar.view.info.folder || ""
        // Pointless where the agent decides or nothing is asked.
        alwaysOffered: bottomBar.view.ask.can_allow_thread === true
            && !["accept_edits", "auto", "full"].includes(bottomBar.view.info.mode || "")
            && (bottomBar.view.ask.kind === "command" || bottomBar.view.ask.kind === "edit")
        composerHasText: composer.hasText
        busy: Agents.busy
        settling: bottomBar.settling
        now: bottomBar.view.now
        onAllow: bottomBar.allowRequested(false)
        onDeny: bottomBar.denyRequested()
        onAllowThread: bottomBar.allowRequested(true)
        onStop: Agents.stop()
        onOverflowRequested: (x, y) => bottomBar.overflowRequested(x, y)
        SequentialAnimation on opacity {
            id: pulseAnim
            running: false
            NumberAnimation { to: 0.55; duration: Theme.reduceMotion ? 0 : 120 }
            NumberAnimation { to: 1; duration: Theme.reduceMotion ? 0 : 240 }
        }
    }

    // Read only: its folder isn't one of your agent folders.
    Rectangle {
        visible: bottomBar.view.readOnly
        width: parent.width
        height: visible ? Math.max(readOnlyText.height, readOnlyButton.height) + 24 : 0
        radius: Theme.radiusMd
        color: "transparent"
        border.width: 1
        border.color: Theme.outlineVariant
        Icon {
            id: readOnlyIcon
            x: 12
            anchors.verticalCenter: parent.verticalCenter
            width: 16
            height: 16
            path: Icons.folder
            color: Theme.surfaceContentVariant
        }
        Txt {
            id: readOnlyText
            anchors.left: readOnlyIcon.right
            anchors.leftMargin: 12
            anchors.right: readOnlyButton.left
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("Add %1 to your agent folders to continue it.").arg(bottomBar.view.info.folder || "")
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Button {
            id: readOnlyButton
            anchors.right: parent.right
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            variant: "tonal"
            size: "sm"
            iconPath: Icons.plus
            text: qsTr("Add folder…")
            onClicked: bottomBar.addFolderRequested()
        }
    }

    // A session found on this PC, looked at before it's brought in.
    Item {
        visible: bottomBar.view.isPreview
        width: parent.width
        height: visible ? 52 : 0
        Txt {
            anchors.left: parent.left
            anchors.right: previewButton.left
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            text: bottomBar.view.info.brought_in === true ? qsTr("Brought in") : qsTr("A preview. Nothing is brought in yet.")
            role: "bodySmall"
            muted: true
            maximumLineCount: 1
        }
        Button {
            id: previewButton
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            iconPath: Icons.download
            text: qsTr("Bring in %n", "", 1)
            enabled: bottomBar.view.info.selectable === true && (bottomBar.view.importState.job || {}).total === undefined
            busy: Agents.busy
            onClicked: bottomBar.view.bringInPreview()
        }
    }

    AgentComposer {
        id: composer
        visible: bottomBar.view.isThread && !bottomBar.view.readOnly
        width: parent.width
        height: visible ? implicitHeight : 0
        ask: bottomBar.view.ask
        question: bottomBar.view.question
        controls: bottomBar.view.composerState
        popup: bottomBar.view.popup
        setText: bottomBar.view.composerSet
        canSayWhy: Agents.canSayWhy
        running: bottomBar.view.running
        busy: Agents.busy
        agentName: bottomBar.view.agentName
        agentId: bottomBar.view.info.agent || ""
        folder: bottomBar.view.info.folder || ""
        quotes: bottomBar.view.gitState.quotes || []
        // The message and what answers it show, however far up the transcript was.
        onSend: (text, other) => {
            Agents.send(text, other)
            bottomBar.sent()
        }
        onDenySend: (token, text) => Agents.denyWithMessage(token, text)
        onAllow: bottomBar.allowRequested(false)
        onStop: Agents.stop()
        onAttachRequested: (x, y) => bottomBar.attachRequested(x, y)
        onPickerRequested: (x, y) => bottomBar.pickerRequested(x, y)
        onModeMenuRequested: (x, y) => bottomBar.modeMenuRequested(x, y)
    }
    AgentsSessionBar {
        width: parent.width
        view: bottomBar.view
        onFolderRequested: (path, session) => bottomBar.folderRequested(path, session)
        onContinueRequested: bottomBar.continueRequested()
    }
}
