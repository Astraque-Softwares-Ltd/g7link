// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// In the main window's footer on every page while an agent uses an app on a
// phone: who and what, with a way there and a way to stop it.
Row {
    id: note
    // Its entry in Mirror.windows, or null.
    property var info: null
    // The width it may take.
    property real room: Infinity
    signal showRequested

    readonly property string agent: info ? info.agent : ""
    readonly property string app: info ? info.title : ""

    visible: info !== null
    spacing: 8

    AgentMark {
        id: mark
        anchors.verticalCenter: parent.verticalCenter
        width: 14
        height: 14
        agent: note.agent.toLowerCase()
    }
    Txt {
        objectName: "agentPhoneText"
        anchors.verticalCenter: parent.verticalCenter
        width: Math.min(implicitWidth, Math.max(0, note.room - mark.width - show.width - stop.width - 3 * note.spacing))
        elide: Text.ElideRight
        text: !note.info ? ""
            : note.info.yours ? qsTr("You're using %1 on %2").arg(note.app).arg(note.info.name)
            : qsTr("%1 is using %2 on %3").arg(note.agent).arg(note.app).arg(note.info.name)
        role: "bodySmall"
    }
    TextAction {
        id: show
        objectName: "agentPhoneShow"
        anchors.verticalCenter: parent.verticalCenter
        text: qsTr("Show")
        Accessible.name: qsTr("Show %1 on the phone").arg(note.app)
        onClicked: note.showRequested()
    }
    TextAction {
        id: stop
        objectName: "agentPhoneStop"
        anchors.verticalCenter: parent.verticalCenter
        text: qsTr("Stop")
        Accessible.name: qsTr("Stop %1 using the phone").arg(note.agent)
        onClicked: Mirror.stop(note.info.key)
    }
}
