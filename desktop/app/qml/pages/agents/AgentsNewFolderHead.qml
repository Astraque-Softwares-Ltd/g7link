// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// The chosen folder over the new thread's task: its name, branch and path.
FocusScope {
    id: folderHead
    required property bool twoColumns
    required property var folderInfo
    required property string branchShown
    readonly property bool hasFolder: folderInfo !== null

    // Back to Where, in one column.
    signal backRequested()

    activeFocusOnTab: !folderHead.twoColumns
    Accessible.role: folderHead.twoColumns ? Accessible.StaticText : Accessible.Button
    Accessible.name: folderHead.hasFolder ? headName.text : qsTr("Choose a folder.")
    Accessible.onPressAction: if (!folderHead.twoColumns) folderHead.backRequested()
    Keys.onPressed: (event) => {
        if (!folderHead.twoColumns && (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space)) {
            folderHead.backRequested()
            event.accepted = true
        }
    }
    Rectangle {
        anchors.fill: parent
        anchors.margins: -4
        radius: Theme.rowRadius
        color: Theme.raised
        visible: !folderHead.twoColumns && headMouse.containsMouse
    }
    Rectangle {
        anchors.fill: parent
        anchors.margins: -4
        radius: Theme.rowRadius
        color: "transparent"
        border.width: 2
        border.color: Theme.focusRing
        visible: Theme.focusVisible(folderHead)
    }
    Icon {
        id: headIcon
        anchors.verticalCenter: parent.verticalCenter
        width: 20
        height: 20
        path: folderHead.twoColumns ? Icons.folder : Icons.chevronLeft
        color: folderHead.twoColumns ? Theme.tintAmber : Theme.surfaceContentVariant
    }
    Txt {
        id: headName
        anchors.left: headIcon.right
        anchors.leftMargin: 10
        anchors.right: parent.right
        y: folderHead.hasFolder ? 2 : (parent.height - height) / 2
        text: folderHead.hasFolder ? folderHead.folderInfo.label : qsTr("Choose a folder.")
        role: folderHead.hasFolder ? "title" : "body"
        muted: !folderHead.hasFolder
        maximumLineCount: 1
    }
    Row {
        visible: folderHead.hasFolder
        anchors.left: headName.left
        anchors.right: parent.right
        anchors.top: headName.bottom
        height: 18
        spacing: 4
        Icon {
            id: headBranchIcon
            visible: folderHead.branchShown.length > 0
            anchors.verticalCenter: parent.verticalCenter
            width: 12
            height: 12
            path: AgentGitGlyphs.branch
            color: Theme.surfaceContentVariant
        }
        Txt {
            width: parent.width - (headBranchIcon.visible ? headBranchIcon.width + parent.spacing : 0)
            anchors.verticalCenter: parent.verticalCenter
            text: [folderHead.branchShown, folderHead.folderInfo ? folderHead.folderInfo.shownPath : ""]
                .filter((s) => s.length > 0).join(" · ")
            role: "bodySmall"
            muted: true
            elide: Text.ElideMiddle
            maximumLineCount: 1
        }
    }
    MouseArea {
        id: headMouse
        anchors.fill: parent
        enabled: !folderHead.twoColumns
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: folderHead.backRequested()
    }
}
