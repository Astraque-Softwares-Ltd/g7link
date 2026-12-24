// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// The open thread or session: its transcript, and under it what it asks and
// the reply box, or Continue here.
Item {
    id: openView
    required property AgentsState view
    // The details show the plan, so the reply bar doesn't.
    required property bool detailsVisible
    // A request took another's place a moment ago.
    required property bool settling

    readonly property alias composer: bottomBar.composer
    readonly property alias dockActions: bottomBar.dockActions

    signal linkAsked(string key, int index)
    signal implementMenuRequested(string itemId, real x, real y)
    signal allowRequested(bool forThread)
    signal denyRequested()
    signal overflowRequested(real x, real y)
    signal attachRequested(real x, real y)
    signal pickerRequested(real x, real y)
    signal modeMenuRequested(real x, real y)
    signal addFolderRequested()
    signal folderRequested(string path, string session)
    signal continueRequested()

    readonly property var focusState: view.parse(Agents.focus, ({}))
    // The message a search hit opened, lit up for a moment.
    property string highlightItem: ""
    // Lights up the message a hit opened at, once its row is in the timeline.
    property int focusTries: 0
    function applyFocus() {
        const item = openView.focusState.item || ""
        if (item.length === 0)
            return
        const row = AgentTimeline.rowOfItem(item)
        if (row < 0) {
            if (openView.focusTries++ < 20)
                focusRetry.restart()
            return
        }
        transcript.follow = false
        transcript.positionViewAtIndex(row, ListView.Center)
        openView.highlightItem = item
        highlightTimer.restart()
    }
    onFocusStateChanged: {
        openView.focusTries = 0
        applyFocus()
    }
    Timer {
        id: focusRetry
        interval: 100
        onTriggered: openView.applyFocus()
    }
    Timer {
        id: highlightTimer
        interval: 1200
        onTriggered: openView.highlightItem = ""
    }
    onVisibleChanged: transcript.follow = true

    AgentsTranscript {
        id: transcript
        anchors.top: parent.top
        anchors.bottom: bottomBar.top
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.leftMargin: 16
        anchors.rightMargin: 16
        model: openView.visible ? AgentTimeline : null
        view: openView.view
        highlightItem: openView.highlightItem
        onLinkActivated: (key, index) => openView.linkAsked(key, index)
        onWaitingClicked: bottomBar.pulse()
        onImplementMenuRequested: (itemId, x, y) => openView.implementMenuRequested(itemId, x, y)
        onChangePlan: bottomBar.composer.focusInput()
    }

    // ---- Under the timeline: the plan, the request, the reply box; or Continue here ----
    AgentsReplyBar {
        id: bottomBar
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.leftMargin: 16
        anchors.rightMargin: 16
        view: openView.view
        detailsVisible: openView.detailsVisible
        settling: openView.settling
        paneHeight: openView.height
        onSent: transcript.jumpToLatest()
        onAllowRequested: (forThread) => openView.allowRequested(forThread)
        onDenyRequested: openView.denyRequested()
        onOverflowRequested: (x, y) => openView.overflowRequested(x, y)
        onAttachRequested: (x, y) => openView.attachRequested(x, y)
        onPickerRequested: (x, y) => openView.pickerRequested(x, y)
        onModeMenuRequested: (x, y) => openView.modeMenuRequested(x, y)
        onAddFolderRequested: openView.addFolderRequested()
        onFolderRequested: (path, session) => openView.folderRequested(path, session)
        onContinueRequested: openView.continueRequested()
    }
}
