// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// A folder in the list (AgentProjects' group): its glyph and name, then
// what's in it. Open, its counts, then its branch, changes and pull
// request, and a script running in it; closed, what needs you or runs in
// it and when it last moved. A click opens or closes it.
Item {
    id: head
    property var group: ({})
    property bool open: false
    property bool interactive: true
    property real now: Date.now()
    signal toggled
    readonly property string name: (group.folder || "").length > 0 ? group.folder : qsTr("No folder")
    readonly property string counts: {
        const threads = group.threads || 0
        const sessions = group.sessions || 0
        const parts = []
        if (threads > 0)
            parts.push(threads === 1 ? qsTr("1 thread") : qsTr("%1 threads").arg(threads))
        if (sessions > 0)
            parts.push(sessions === 1 ? qsTr("1 session") : qsTr("%1 sessions").arg(sessions))
        return parts.join(" · ")
    }
    readonly property string needsText: (group.needsYou || 0) === 0 ? ""
        : group.needsYou === 1 ? qsTr("1 needs you") : qsTr("%1 need you").arg(group.needsYou)
    readonly property string runningText: (group.running || 0) === 0 ? ""
        : group.running === 1 ? qsTr("1 running") : qsTr("%1 running").arg(group.running)
    readonly property var strip: group.strip || ({})
    readonly property bool stripShown: AgentProjects.stripShown(strip)
    readonly property string where: (strip.branch || "").length > 0 ? strip.branch
        : qsTr("Detached at %1").arg(strip.detached || "")
    readonly property int changedFiles: strip.changed || 0
    readonly property var pr: strip.pr || ({})
    readonly property int prNumber: pr.number || 0
    readonly property string changedText: changedFiles > 0 ? qsTr("%n changed", "", changedFiles) : ""
    readonly property string scriptText: (group.script || "").length > 0 ? qsTr("%1 is running").arg(group.script) : ""
    // "2 min", "1 h", "3 d".
    function ago(ms) {
        const minutes = Math.max(0, Math.floor((head.now - ms) / 60000))
        if (minutes < 1)
            return qsTr("now")
        if (minutes < 60)
            return qsTr("%1 min").arg(minutes)
        const hours = Math.floor(minutes / 60)
        return hours < 24 ? qsTr("%1 h").arg(hours) : qsTr("%1 d").arg(Math.floor(hours / 24))
    }
    readonly property string summary: open
        ? counts
        : [needsText, runningText, needsText.length + runningText.length > 0 ? "" : counts, ago(group.lastMs || 0)]
            .filter((s) => s.length > 0).join(" · ")

    implicitHeight: headTexts.implicitHeight + 16
    activeFocusOnTab: interactive
    Accessible.role: Accessible.Button
    Accessible.name: head.name
    Accessible.description: [head.summary,
        head.open && head.stripShown ? [head.where, head.changedText, head.prNumber > 0 ? "#" + head.prNumber : ""]
            .filter((s) => s.length > 0).join(", ") : "",
        head.open ? head.scriptText : ""].filter((s) => s.length > 0).join(". ")
    Accessible.onPressAction: if (head.interactive) head.toggled()
    Keys.onPressed: (event) => {
        if (head.interactive && (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space)) {
            head.toggled()
            event.accepted = true
        }
    }

    StateFill {
        anchors.fill: parent
        radius: Theme.rowRadius
        color: Theme.raised
        on: head.interactive && headMouse.containsMouse
    }
    Rectangle {
        anchors.fill: parent
        radius: Theme.rowRadius
        color: "transparent"
        visible: Theme.focusVisible(head)
        border.width: 2
        border.color: Theme.focusRing
    }
    MouseArea {
        id: headMouse
        anchors.fill: parent
        enabled: head.interactive
        hoverEnabled: true
        cursorShape: head.interactive ? Qt.PointingHandCursor : Qt.ArrowCursor
        onClicked: head.toggled()
    }
    Icon {
        id: folderGlyph
        x: Theme.rowPadding - 2
        y: 8 + Math.round((nameText.lineHeight - height) / 2)
        width: 16
        height: 16
        path: Icons.folder
        color: Theme.tintAmber
    }
    Column {
        id: headTexts
        anchors.left: folderGlyph.right
        anchors.leftMargin: 8
        anchors.right: chevron.left
        anchors.rightMargin: 8
        y: 8
        spacing: 1
        Txt {
            id: nameText
            width: parent.width
            text: head.name
            weight: 600
            maximumLineCount: 1
        }
        // Closed, what needs you and what runs come first, in their colours.
        Row {
            id: summaryLine
            width: parent.width
            readonly property bool needsShown: !head.open && head.needsText.length > 0
            readonly property bool runningShown: !head.open && head.runningText.length > 0
            Txt {
                visible: summaryLine.needsShown
                text: head.needsText
                role: "bodySmall"
                color: AgentPalette.needsYou
            }
            Txt {
                visible: summaryLine.runningShown
                text: (summaryLine.needsShown ? " · " : "") + head.runningText
                role: "bodySmall"
                color: AgentPalette.working
            }
            Txt {
                readonly property string rest: head.open ? head.summary
                    : (summaryLine.needsShown || summaryLine.runningShown ? "" : head.counts + " · ") + head.ago(head.group.lastMs || 0)
                width: Math.max(0, summaryLine.width - x)
                text: (summaryLine.needsShown || summaryLine.runningShown ? " · " : "") + rest
                role: "bodySmall"
                muted: true
                maximumLineCount: 1
            }
        }
        // Open, where it is: the branch (or where HEAD is detached), what
        // changed and its pull request, as its newest thread last said.
        Row {
            id: stripLine
            visible: head.open && head.stripShown
            width: parent.width
            topPadding: 3
            spacing: 6
            Icon {
                anchors.verticalCenter: parent.verticalCenter
                width: 12
                height: 12
                path: AgentGitGlyphs.branch
                color: Theme.surfaceContentVariant
            }
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, Math.max(0, stripLine.width - 18 - stripTail.width))
                text: head.where
                role: "code"
                size: Theme.typography.bodySmall.size
                muted: true
                maximumLineCount: 1
            }
            Row {
                id: stripTail
                anchors.verticalCenter: parent.verticalCenter
                spacing: 6
                Txt {
                    visible: head.changedFiles > 0
                    anchors.verticalCenter: parent.verticalCenter
                    text: head.changedText
                    role: "bodySmall"
                    muted: true
                }
                Icon {
                    visible: head.prNumber > 0
                    anchors.verticalCenter: parent.verticalCenter
                    width: 12
                    height: 12
                    path: head.pr.state === "merged" ? AgentGitGlyphs.merged : AgentGitGlyphs.pullRequest
                    color: Theme.surfaceContentVariant
                }
                Txt {
                    visible: head.prNumber > 0
                    anchors.verticalCenter: parent.verticalCenter
                    text: "#" + head.prNumber
                    role: "bodySmall"
                    muted: true
                }
            }
        }
        // Open, a script running for one of its threads.
        Row {
            id: scriptLine
            visible: head.open && head.scriptText.length > 0
            width: parent.width
            topPadding: 2
            spacing: 6
            Icon {
                anchors.verticalCenter: parent.verticalCenter
                width: 12
                height: 12
                path: Icons.play
                color: Theme.tintTeal
            }
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.max(0, scriptLine.width - 18)
                text: head.scriptText
                role: "bodySmall"
                muted: true
                maximumLineCount: 1
            }
        }
    }
    Icon {
        id: chevron
        anchors.right: parent.right
        anchors.rightMargin: Theme.rowPadding
        y: 8 + Math.round((nameText.lineHeight - height) / 2)
        width: 14
        height: 14
        path: head.open ? Icons.chevronUp : Icons.chevronDown
        color: Theme.surfaceContentVariant
    }
}
