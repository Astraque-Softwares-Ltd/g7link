// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// The open thread's or session's messages, with what comes before them and
// how it ended under them.
AgentTimelineView {
    id: transcript
    required property AgentsState view

    folder: transcript.view.info.folder || ""
    now: transcript.view.now
    animate: transcript.view.active && transcript.view.windowActive
    running: transcript.view.running
    agentName: transcript.view.agentName
    onEditFromHere: (turn) => Agents.editFromHere(turn)
    onRewindTo: (turn) => Agents.rewindOpen(turn)
    onForkFrom: (turn) => Agents.forkTurn(turn)
    onOpenChanges: (turn, path) => Agents.diffOpen(turn, path)
    onUndoRewind: Agents.undoRewind()
    onImplementPlan: (itemId, mode) => Agents.implement(itemId, mode)
    // Where a phone opens it when it's handed over: the first
    // message on screen, or the newest while it follows them.
    onReadingAt: (itemId) => Agents.readingAt(itemId)
    Connections {
        target: Agents
        function onOpenIdChanged() {
            transcript.follow = true
            transcript.hadEarlier = Agents.more
            transcript.filledFrom = ""
        }
        function onMoreChanged() { if (Agents.more) transcript.hadEarlier = true }
    }
    // There was more to load: its line's room stays, so what's under it does too.
    property bool hadEarlier: Agents.more

    // Near the top, what's before it comes in by itself, above the reader; and
    // so it does for a page that doesn't fill the view, or the rows on screen
    // would have to move down once it does. Once for each first row.
    property string filledFrom: ""
    readonly property bool nearTop: !follow && contentY - originY < height
    readonly property bool roomLeft: count > 0 && Agents.more && !Agents.loading && (nearTop || contentHeight < height)
    onRoomLeftChanged: Qt.callLater(fill)
    onCountChanged: Qt.callLater(fill)
    function fill() {
        const first = AgentTimeline.keyAt(0)
        if (!roomLeft || filledFrom === first)
            return
        filledFrom = first
        Agents.loadEarlier()
    }

    header: Column {
        width: transcript.width
        topPadding: 10
        bottomPadding: 6
        spacing: 8
        Rectangle {
            visible: transcript.view.isSession
            width: parent.width
            height: visible ? bannerRow.height + 16 : 0
            radius: Theme.radiusMd
            color: Theme.surfaceContainerLow
            Row {
                id: bannerRow
                x: 12
                y: 8
                width: parent.width - 24
                spacing: 8
                Icon {
                    width: 16
                    height: 16
                    path: Icons.info
                    color: Theme.surfaceContentVariant
                }
                Txt {
                    width: parent.width - 24
                    text: transcript.view.bannerText
                    role: "bodySmall"
                    muted: true
                    wrapMode: Text.WordWrap
                    elide: Text.ElideNone
                }
            }
        }
        // One line, whether it can be clicked or loads.
        Item {
            visible: transcript.hadEarlier || Agents.loading
            width: parent.width
            height: loadEarlier.height
            TextAction {
                id: loadEarlier
                visible: Agents.more && !Agents.loading
                text: qsTr("Load earlier")
                iconPath: Icons.history
                onClicked: Agents.loadEarlier()
            }
            Row {
                visible: Agents.loading
                anchors.verticalCenter: parent.verticalCenter
                spacing: 8
                Spinner {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 16
                    height: 16
                }
                Txt {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Loading…")
                    role: "bodySmall"
                    muted: true
                }
            }
        }
    }

    footer: Column {
        width: transcript.width
        topPadding: 8
        bottomPadding: 12
        spacing: 10
        // A failed thread: "Failed" (or the usage limit) and the CLI's own
        // message as it came.
        Column {
            id: failure
            readonly property bool limit: transcript.view.info.error_code === "usage_limit"
            visible: transcript.view.isThread && transcript.view.phase === "failed"
            width: parent.width
            spacing: 4
            Row {
                x: 20
                spacing: 8
                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 16
                    height: 16
                    path: failure.limit ? Icons.history : Icons.warning
                    color: failure.limit ? AgentPalette.needsYou : AgentPalette.failed
                }
                Txt {
                    anchors.verticalCenter: parent.verticalCenter
                    text: failure.limit ? qsTr("Usage limit reached") : qsTr("Failed")
                    role: "bodySmall"
                    weight: 600
                    color: failure.limit ? AgentPalette.needsYou : AgentPalette.failedText
                }
            }
            Txt {
                visible: (transcript.view.info.error || "").length > 0
                x: 44
                width: parent.width - x
                text: transcript.view.info.error || ""
                role: "code"
                muted: true
                wrapMode: Text.WrapAnywhere
                elide: Text.ElideNone
            }
        }
        // A session that waits in the app it runs in.
        Rectangle {
            visible: transcript.view.isSession && transcript.view.phase === "needs_you"
            width: parent.width
            height: visible ? waitColumn.height + 24 : 0
            radius: Theme.radiusMd
            color: Theme.surfaceContainerLow
            border.width: 1
            border.color: transcript.view.info.guess ? Theme.outlineVariant : AgentPalette.needsYou
            Column {
                id: waitColumn
                x: 12
                y: 12
                width: parent.width - 24
                spacing: 10
                Item {
                    width: parent.width
                    height: Math.max(waitTitle.height, 20)
                    Txt {
                        id: waitTitle
                        anchors.left: parent.left
                        anchors.right: askedAgo.left
                        anchors.rightMargin: 8
                        text: transcript.view.waitingText
                        weight: 500
                        wrapMode: Text.WordWrap
                        elide: Text.ElideNone
                    }
                    Txt {
                        id: askedAgo
                        anchors.right: parent.right
                        anchors.top: parent.top
                        text: qsTr("Asked %1 ago").arg(transcript.view.span(transcript.view.since))
                        role: "bodySmall"
                        muted: true
                    }
                }
                Rectangle {
                    visible: !!transcript.view.runningStep && (transcript.view.runningStep.detail || "").length > 0
                    width: parent.width
                    height: visible ? waitDetail.height + 16 : 0
                    radius: Theme.radiusSm
                    color: Theme.surfaceContainerHigh
                    Txt {
                        id: waitDetail
                        x: 10
                        y: 8
                        width: parent.width - 20
                        text: transcript.view.runningStep ? (transcript.view.runningStep.detail || "") : ""
                        role: "code"
                        wrapMode: Text.WrapAnywhere
                        elide: Text.ElideNone
                        maximumLineCount: 6
                    }
                }
                Txt {
                    width: parent.width
                    text: qsTr("G7 can't answer it from here.")
                    role: "bodySmall"
                    muted: true
                }
            }
        }
    }
}
