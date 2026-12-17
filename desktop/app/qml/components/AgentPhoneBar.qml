// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Over the picture of an app an agent uses on a phone: who has it now, Stop,
// and Give it back once the user took it over.
Rectangle {
    id: bar
    property string mirrorKey
    // "Claude".
    property string agent
    property bool yours: false

    implicitHeight: 36
    color: Theme.surfaceContainerHigh

    AgentMark {
        id: mark
        x: 12
        anchors.verticalCenter: parent.verticalCenter
        agent: bar.agent.toLowerCase()
        opacity: bar.yours ? 0 : 1
    }
    Icon {
        anchors.centerIn: mark
        visible: bar.yours
        width: 14
        height: 14
        path: Icons.pause
        color: Theme.surfaceContentVariant
    }
    Txt {
        objectName: "agentUsing"
        anchors.left: mark.right
        anchors.leftMargin: 8
        anchors.right: buttons.left
        anchors.rightMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        elide: Text.ElideRight
        role: "bodySmall"
        weight: 500
        text: bar.yours ? qsTr("You're using it") : qsTr("%1 is using it").arg(bar.agent)
    }
    Row {
        id: buttons
        anchors.right: parent.right
        anchors.rightMargin: 6
        anchors.verticalCenter: parent.verticalCenter
        spacing: 6
        Button {
            objectName: "agentStop"
            variant: "outline"
            size: "sm"
            text: qsTr("Stop")
            onClicked: Mirror.stop(bar.mirrorKey)
        }
        Button {
            objectName: "agentGiveBack"
            visible: bar.yours
            size: "sm"
            text: qsTr("Give it back")
            onClicked: Mirror.setYours(bar.mirrorKey, false)
        }
    }
}
