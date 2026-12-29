// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// "Show earlier steps": a long turn comes with its newest ones, and the ones
// before them are read here.
Item {
    id: more
    required property string key
    required property int depth
    required property bool loading

    function open() {
        // They go in above what's shown, which stays where it is: no motion.
        if (!more.loading)
            Agents.toggle(more.key)
    }

    width: ListView.view ? ListView.view.width : 0
    height: 28

    Accessible.role: Accessible.Button
    Accessible.name: label.text
    Accessible.onPressAction: more.open()

    Row {
        x: more.depth * 18 + 20
        anchors.verticalCenter: parent.verticalCenter
        spacing: 8
        Item {
            anchors.verticalCenter: parent.verticalCenter
            width: 16
            height: 16
            Icon {
                visible: !more.loading
                anchors.fill: parent
                path: Icons.history
                color: Theme.surfaceContentVariant
            }
            Spinner {
                visible: more.loading
                anchors.fill: parent
            }
        }
        Txt {
            id: label
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("Show earlier steps")
            role: "bodySmall"
            muted: !hover.hovered
        }
    }
    HoverHandler {
        id: hover
        enabled: !more.loading
    }
    MouseArea {
        anchors.fill: parent
        enabled: !more.loading
        cursorShape: Qt.PointingHandCursor
        onClicked: more.open()
    }
    // The hairline of an opened group or fold: the only nesting mark.
    Rectangle {
        visible: more.depth > 0
        x: (more.depth - 1) * 18 + 8
        width: 1
        height: parent.height
        color: Theme.line
    }
}
