// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// The agent's plan in one line over the reply box; a click shows its steps.
Column {
    id: planLine
    required property AgentsState view
    required property bool detailsVisible
    readonly property var plan: planLine.view.info.plan || []
    readonly property int done: plan.filter((s) => s.status === "completed").length
    readonly property var current: plan.find((s) => s.status === "in_progress")
        || plan.find((s) => s.status !== "completed") || null
    property bool expanded: false
    visible: planLine.view.isThread && plan.length > 0 && !planLine.detailsVisible
    spacing: 2
    Repeater {
        model: planLine.expanded ? planLine.plan : []
        delegate: Item {
            id: pinnedStep
            required property var modelData
            width: planLine.width
            height: Math.max(22, pinnedText.height + 4)
            Icon {
                visible: pinnedStep.modelData.status === "completed"
                x: 4
                y: 4
                width: 14
                height: 14
                path: Icons.check
                color: AgentPalette.done
            }
            Rectangle {
                visible: pinnedStep.modelData.status !== "completed"
                x: 7
                y: 7
                width: 8
                height: 8
                radius: 4
                color: "transparent"
                // The current step: a blue ring.
                border.width: pinnedStep.modelData.status === "in_progress" ? 1.8 : 1.2
                border.color: pinnedStep.modelData.status === "in_progress" ? AgentPalette.working : Theme.outline
            }
            Txt {
                id: pinnedText
                x: 26
                y: 2
                width: parent.width - x
                text: pinnedStep.modelData.text
                role: "bodySmall"
                muted: pinnedStep.modelData.status === "completed"
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
        }
    }
    Item {
        width: parent.width
        height: 26
        Accessible.role: Accessible.Button
        Accessible.name: pinnedPlanText.text
        Accessible.onPressAction: planLine.expanded = !planLine.expanded
        Row {
            anchors.verticalCenter: parent.verticalCenter
            spacing: 6
            Icon {
                anchors.verticalCenter: parent.verticalCenter
                width: 14
                height: 14
                path: planLine.expanded ? Icons.chevronDown : Icons.chevronUp
                color: Theme.surfaceContentVariant
            }
            Icon {
                anchors.verticalCenter: parent.verticalCenter
                width: 15
                height: 15
                path: Icons.clipboardList
                color: Theme.surfaceContentVariant
            }
        }
        Txt {
            id: pinnedPlanText
            x: 42
            width: parent.width - x
            anchors.verticalCenter: parent.verticalCenter
            text: planLine.current
                ? qsTr("Tasks %1/%2 · %3").arg(planLine.done).arg(planLine.plan.length).arg(planLine.current.text)
                : qsTr("Tasks %1/%2").arg(planLine.done).arg(planLine.plan.length)
            role: "bodySmall"
            maximumLineCount: 1
        }
        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: planLine.expanded = !planLine.expanded
        }
    }
}
