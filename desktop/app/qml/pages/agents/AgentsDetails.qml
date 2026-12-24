// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// The details beside an open thread or session: the plan, the changes, how
// full its context is and where it runs.
Rectangle {
    id: inspector
    required property AgentsState view
    required property string modeIcon
    readonly property bool overlay: inspector.view.detailsOpen && !inspector.view.inspectorFits
    visible: (inspector.view.isThread || inspector.view.isSession) && !inspector.view.diffShown && !inspector.view.gitShown && !inspector.view.runsShown && !inspector.view.phoneShown
             && !inspector.view.prDetailShown
             && (inspector.view.inspectorWidth > 0 || overlay)
    color: Theme.surface
    clip: true
    z: 2
    Rectangle {
        width: 1
        height: parent.height
        color: Theme.line
    }
    Flickable {
        id: inspectorFlick
        // Its content keeps its width while the panel opens and closes.
        x: 1
        width: (inspector.overlay ? inspector.width : 250) - 1
        height: parent.height
        contentHeight: inspectorColumn.height + 16
        boundsBehavior: Flickable.StopAtBounds
        clip: true
        Column {
            id: inspectorColumn
            x: 8
            y: 8
            width: inspectorFlick.width - 16
            spacing: 14

            // The agent's own plan, when it made one.
            Column {
                id: planSection
                readonly property var plan: inspector.view.info.plan || []
                visible: plan.length > 0
                width: parent.width
                Item {
                    width: parent.width
                    height: 28
                    Txt {
                        x: Theme.rowPadding
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Plan")
                        role: "label"
                        muted: true
                    }
                    Txt {
                        anchors.right: parent.right
                        anchors.rightMargin: Theme.rowPadding
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("%1 of %2 done").arg(planSection.plan.filter((s) => s.status === "completed").length)
                            .arg(planSection.plan.length)
                        role: "bodySmall"
                        muted: true
                    }
                }
                Repeater {
                    model: planSection.plan
                    delegate: Item {
                        id: planStep
                        required property var modelData
                        width: inspectorColumn.width
                        height: Math.max(26, planText.height + 8)
                        Icon {
                            visible: planStep.modelData.status === "completed"
                            x: Theme.rowPadding
                            y: 5
                            width: 15
                            height: 15
                            path: Icons.check
                            color: AgentPalette.done
                        }
                        Rectangle {
                            visible: planStep.modelData.status !== "completed"
                            x: Theme.rowPadding + 3
                            y: 8
                            width: 9
                            height: 9
                            radius: 4.5
                            color: "transparent"
                            // The current step: a blue ring.
                            border.width: planStep.modelData.status === "in_progress" ? 1.8 : 1.2
                            border.color: planStep.modelData.status === "in_progress" ? AgentPalette.working : Theme.outline
                        }
                        Txt {
                            id: planText
                            x: Theme.rowPadding + 24
                            y: 4
                            width: parent.width - x - Theme.rowPadding
                            text: planStep.modelData.text
                            role: "bodySmall"
                            muted: planStep.modelData.status === "completed"
                            wrapMode: Text.WordWrap
                            elide: Text.ElideNone
                        }
                    }
                }
            }

            // The files its edits changed.
            Column {
                visible: inspector.view.changes.length > 0
                width: parent.width
                Item {
                    width: parent.width
                    height: 28
                    Txt {
                        x: Theme.rowPadding
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Changes")
                        role: "label"
                        muted: true
                    }
                    Txt {
                        anchors.right: parent.right
                        anchors.rightMargin: Theme.rowPadding
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("%n file(s)", "", inspector.view.changes.length)
                        role: "bodySmall"
                        muted: true
                    }
                }
                Repeater {
                    model: inspector.view.changes
                    delegate: Item {
                        id: changeRow
                        required property var modelData
                        width: inspectorColumn.width
                        height: 26
                        Icon {
                            x: Theme.rowPadding
                            anchors.verticalCenter: parent.verticalCenter
                            width: 14
                            height: 14
                            path: Icons.edit
                            color: Theme.surfaceContentVariant
                        }
                        Txt {
                            anchors.left: parent.left
                            anchors.leftMargin: Theme.rowPadding + 22
                            anchors.right: counts.left
                            anchors.rightMargin: 8
                            anchors.verticalCenter: parent.verticalCenter
                            text: changeRow.modelData.path
                            role: "code"
                            elide: Text.ElideMiddle
                        }
                        Row {
                            id: counts
                            anchors.right: parent.right
                            anchors.rightMargin: Theme.rowPadding
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 6
                            Txt {
                                text: "+" + changeRow.modelData.added
                                role: "bodySmall"
                                color: AgentPalette.inserted
                            }
                            Txt {
                                text: "−" + changeRow.modelData.removed
                                role: "bodySmall"
                                color: AgentPalette.deleted
                            }
                        }
                    }
                }
            }

            // How full its context is, as the CLI last reported.
            Column {
                visible: inspector.view.isThread && inspector.view.context.max !== undefined
                width: parent.width
                spacing: 4
                Item {
                    width: parent.width
                    height: 28
                    Txt {
                        x: Theme.rowPadding
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Context")
                        role: "label"
                        muted: true
                    }
                }
                Txt {
                    x: Theme.rowPadding
                    text: qsTr("Context %1% of %2").arg(inspector.view.context.pct || 0).arg(inspector.view.context.max || "")
                    role: "bodySmall"
                }
                Rectangle {
                    x: Theme.rowPadding
                    width: parent.width - 2 * Theme.rowPadding
                    height: 4
                    radius: 2
                    color: Theme.surfaceContainerHigh
                    Rectangle {
                        width: parent.width * Math.min(1, (inspector.view.context.pct || 0) / 100)
                        height: parent.height
                        radius: 2
                        color: (inspector.view.context.pct || 0) >= 80 ? AgentPalette.needsYou : Theme.surfaceContentVariant
                    }
                }
            }

            // Where it runs and since when.
            Column {
                width: parent.width
                Item {
                    width: parent.width
                    height: 28
                    Txt {
                        x: Theme.rowPadding
                        anchors.verticalCenter: parent.verticalCenter
                        text: inspector.view.isSession ? qsTr("Session") : qsTr("Thread")
                        role: "label"
                        muted: true
                    }
                }
                Repeater {
                    model: [
                        { icon: Icons.folder, text: inspector.view.isSession ? (inspector.view.info.shown_cwd || "") : (inspector.view.info.folder || "") },
                        { icon: inspector.view.isSession || inspector.view.info.from === "cli" ? Icons.terminal
                              : (inspector.view.info.from === "phone" ? Icons.phone : Icons.laptop),
                          text: inspector.view.originLine },
                        { icon: inspector.modeIcon, text: inspector.view.isSession ? ""
                              : ((inspector.view.composerState.picker || {}).modeName || inspector.view.info.mode || "") },
                        { icon: Icons.sparkle, text: inspector.view.isThread && inspector.view.composerState.control === true
                              ? inspector.view.modelLine : "" },
                        { icon: Icons.sparkle, text: inspector.view.isThread && (inspector.view.info.answered_model || "").length > 0
                              && (inspector.view.info.model || "").length > 0 && inspector.view.info.answered_model !== inspector.view.info.model
                              ? qsTr("Answered by %1").arg(inspector.view.info.answered_model) : "" },
                        { icon: Icons.history, text: inspector.view.clockText },
                        { icon: inspector.view.plugIcon, text: inspector.view.isThread && inspector.view.mcp.on === true && (inspector.view.mcp.names || []).length > 0
                              ? qsTr("%n MCP server(s)", "", inspector.view.mcp.names.length) + ": " + inspector.view.mcp.names.join(", ") : "" },
                        { icon: Icons.warning, text: inspector.view.isThread && (inspector.view.mcp.needLogin || 0) > 0
                              ? qsTr("%n need(s) sign-in. Sign in with %1 in a terminal.", "", inspector.view.mcp.needLogin).arg(inspector.view.agentName) : "" }
                    ].filter((r) => r.text.length > 0)
                    delegate: Item {
                        id: detailRow
                        required property var modelData
                        width: inspectorColumn.width
                        height: Math.max(26, detailText.height + 8)
                        Icon {
                            x: Theme.rowPadding
                            y: 5
                            width: 15
                            height: 15
                            path: detailRow.modelData.icon
                            color: Theme.surfaceContentVariant
                        }
                        Txt {
                            id: detailText
                            x: Theme.rowPadding + 24
                            y: 4
                            width: parent.width - x - Theme.rowPadding
                            text: detailRow.modelData.text
                            role: "bodySmall"
                            wrapMode: Text.WordWrap
                            elide: Text.ElideNone
                        }
                    }
                }
            }
        }
        TouchpadGlide { view: inspectorFlick }
    }
    G7ScrollBar {
        flickable: inspectorFlick
        anchors.top: inspectorFlick.top
        anchors.bottom: inspectorFlick.bottom
        anchors.right: inspectorFlick.right
    }
}
