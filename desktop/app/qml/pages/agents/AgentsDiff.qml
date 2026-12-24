// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// What a turn, the whole thread or a pull request changed: its files, and the
// picked one's lines.
Item {
    id: diffView
    required property AgentsState view

    // The list of files, on a narrow page.
    signal filesRequested(real x, real y)

    readonly property var files: diffView.view.diffState.files || []
    readonly property var file: files[diffView.view.diffState.selected || 0] || ({})
    readonly property var patch: diffView.view.diffState.patch || ({})
    readonly property bool narrowList: width < 720

    AgentDiffFiles {
        id: diffFiles
        visible: !diffView.narrowList && diffView.files.length > 0
        width: visible ? 250 : 0
        height: parent.height
        files: diffView.files
        selected: diffView.view.diffState.selected || 0
        more: diffView.view.diffState.more || 0
        onPicked: (index) => Agents.diffSelect(index)
    }
    Rectangle {
        visible: diffFiles.visible
        x: diffFiles.width - 1
        width: 1
        height: parent.height
        color: Theme.line
    }
    Item {
        id: diffBody
        anchors.left: diffFiles.right
        anchors.right: parent.right
        height: parent.height
        // The file's name and its lines added and removed; on a narrow
        // page the name opens the list of files.
        Item {
            id: fileHead
            visible: diffView.files.length > 0
            width: parent.width
            height: visible ? 36 : 0
            Item {
                id: filePicker
                x: 12
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(fileName.implicitWidth + (diffView.narrowList ? 24 : 0), fileHead.width - 120)
                height: 28
                Txt {
                    id: fileName
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, parent.width - (diffView.narrowList ? 24 : 0))
                    text: (diffView.file.from || "").length > 0
                        ? diffView.file.from + " → " + diffView.file.path : (diffView.file.path || "")
                    role: "code"
                    size: Theme.typography.bodySmall.size
                    elide: Text.ElideLeft
                }
                Icon {
                    visible: diffView.narrowList
                    anchors.left: fileName.right
                    anchors.leftMargin: 6
                    anchors.verticalCenter: parent.verticalCenter
                    width: 13
                    height: 13
                    path: Icons.chevronDown
                    color: Theme.surfaceContentVariant
                }
                MouseArea {
                    anchors.fill: parent
                    enabled: diffView.narrowList
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        const p = diffView.view.mapFromItem(filePicker, 0, filePicker.height)
                        diffView.filesRequested(p.x, p.y)
                    }
                }
            }
            Row {
                visible: !diffView.file.binary && diffView.file.status !== "unrecorded"
                anchors.right: parent.right
                anchors.rightMargin: 12
                anchors.verticalCenter: parent.verticalCenter
                spacing: 6
                Txt {
                    text: "+" + (diffView.file.adds || 0)
                    role: "bodySmall"
                    color: AgentPalette.inserted
                }
                Txt {
                    text: "−" + (diffView.file.dels || 0)
                    role: "bodySmall"
                    color: AgentPalette.deleted
                }
            }
            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }
        AgentDiffView {
            id: diffLines
            visible: (diffView.patch.doc || "").length > 0 && !diffView.patch.loading && !diffView.patch.binary
                     && !diffView.patch.unrecorded && !diffView.view.diffState.loading
            anchors.top: fileHead.bottom
            anchors.topMargin: 6
            anchors.bottom: cutLine.top
            width: parent.width
            paged: true
            showPaths: false
            diff: diffView.patch.doc || ""
            // Lines picked here become a quote chip in the composer.
            selectable: diffView.view.gitOn
            onComment: (first, last) => Agents.quoteAdd(first, last)
        }
        // Loading, binary, not recorded, nothing to show.
        Column {
            visible: !diffLines.visible
            anchors.centerIn: parent
            spacing: 8
            Spinner {
                visible: diffView.view.diffState.loading === true || diffView.patch.loading === true
                anchors.horizontalCenter: parent.horizontalCenter
                width: 18
                height: 18
            }
            Icon {
                visible: diffView.patch.binary === true
                anchors.horizontalCenter: parent.horizontalCenter
                width: 20
                height: 20
                path: Icons.photo
                color: Theme.surfaceContentVariant
            }
            Txt {
                anchors.horizontalCenter: parent.horizontalCenter
                text: diffView.view.diffState.loading === true || diffView.patch.loading === true ? qsTr("Loading…")
                    : diffView.patch.binary === true ? qsTr("Binary file")
                    : diffView.patch.unrecorded === true ? qsTr("%n files weren't recorded (too large).", "", 1)
                    : diffView.view.diffState.unavailable === true ? qsTr("Changes weren't recorded for this turn.")
                    : diffView.patch.failed === true ? qsTr("Something went wrong. Try again.") : ""
                role: "bodySmall"
                muted: true
            }
        }
        Item {
            id: cutLine
            anchors.bottom: parent.bottom
            width: parent.width
            height: diffView.patch.truncated === true && diffLines.visible ? 32 : 0
            visible: height > 0
            Rectangle {
                width: parent.width
                height: 1
                color: Theme.line
            }
            Row {
                x: 12
                anchors.verticalCenter: parent.verticalCenter
                spacing: 8
                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 14
                    height: 14
                    path: Icons.info
                    color: Theme.surfaceContentVariant
                }
                Txt {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Showing the first 1 MB")
                    role: "bodySmall"
                    muted: true
                }
            }
        }
    }
}
