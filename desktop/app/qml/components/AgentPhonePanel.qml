// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The app the open thread's agent uses on a phone, live beside the chat, in
// the slot the source-control panel uses. A click on the picture takes it
// over: the agent waits, and sees nothing, until it's given back.
Item {
    id: panel
    // Its entry in Mirror.windows.
    property var info: ({})
    signal closed

    readonly property string mirrorKey: info.key || ""
    readonly property string app: info.title || ""
    readonly property string agent: info.agent || ""
    readonly property bool yours: info.yours === true
    readonly property string phase: info.phase || ""
    readonly property bool showing: phase === "showing" && video.frameSize.width > 0

    Rectangle {
        anchors.fill: parent
        color: Theme.surface
    }

    // ---- Which app, on which phone ----
    Item {
        id: head
        width: parent.width
        height: 44
        RoundedImage {
            id: appIcon
            x: 14
            anchors.verticalCenter: parent.verticalCenter
            visible: (panel.info.icon || "").length > 0
            width: 20
            height: 20
            radius: 5
            source: panel.info.icon || ""
        }
        Icon {
            anchors.centerIn: appIcon
            visible: !appIcon.visible
            width: 16
            height: 16
            path: Icons.phone
            color: Theme.surfaceContentVariant
        }
        Txt {
            id: appName
            objectName: "appName"
            anchors.left: appIcon.right
            anchors.leftMargin: 10
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(implicitWidth, headButtons.x - x - 8)
            elide: Text.ElideRight
            weight: 500
            text: panel.app
        }
        Txt {
            readonly property int room: headButtons.x - x - 8
            anchors.left: appName.right
            anchors.leftMargin: 8
            anchors.baseline: appName.baseline
            visible: text.length > 0 && room >= Math.min(implicitWidth, 60)
            width: Math.min(implicitWidth, Math.max(0, room))
            elide: Text.ElideRight
            role: "bodySmall"
            muted: true
            text: panel.info.name || ""
        }
        Row {
            id: headButtons
            anchors.right: parent.right
            anchors.rightMargin: 6
            anchors.verticalCenter: parent.verticalCenter
            IconButton {
                objectName: "floatApp"
                iconPath: Icons.openExternal
                iconSize: 14
                label: qsTr("Open in its own window")
                onClicked: Mirror.setFloating(panel.mirrorKey, true)
            }
            IconButton {
                objectName: "hideApp"
                iconPath: Icons.close
                iconSize: 14
                label: qsTr("Hide")
                onClicked: panel.closed()
            }
        }
    }

    AgentPhoneBar {
        id: bar
        anchors.top: head.bottom
        width: parent.width
        visible: panel.phase !== "ended"
        height: visible ? implicitHeight : 0
        mirrorKey: panel.mirrorKey
        agent: panel.agent
        yours: panel.yours
    }

    // ---- The app ----
    PhonePicture {
        id: video
        anchors.top: bar.bottom
        anchors.bottom: hint.top
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.margins: 12
        visible: panel.showing
        mirrorKey: panel.mirrorKey
        live: panel.phase === "showing"
        canControl: panel.info.canControl === true
        onRefused: (clicked) => {
            if (clicked)
                Mirror.setYours(panel.mirrorKey, true)
        }
        // Its keys before the page's shortcuts: Esc is Back there, and Ctrl+Enter allows nothing here.
        Keys.onShortcutOverride: (event) => event.accepted = video.keySend(event) !== null
        Keys.onPressed: (event) => event.accepted = video.typeKey(event)
    }
    Txt {
        id: hint
        objectName: "hint"
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 12
        x: 12
        width: parent.width - 24
        height: panel.showing ? implicitHeight : 0
        visible: panel.showing
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
        role: "bodySmall"
        muted: true
        text: panel.yours ? qsTr("%1 can't see this until you give it back").arg(panel.agent)
                          : qsTr("Click the picture to take over")
    }

    // Before the picture, or once the app closed.
    Column {
        anchors.centerIn: parent
        visible: !panel.showing
        width: Math.min(parent.width - 48, 280)
        spacing: 12
        Spinner {
            anchors.horizontalCenter: parent.horizontalCenter
            visible: panel.phase !== "ended"
            width: 20
            height: 20
        }
        Txt {
            objectName: "state"
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            weight: 500
            text: panel.phase === "ended" ? qsTr("%1 closed").arg(panel.app) : qsTr("Opening %1").arg(panel.app)
        }
        Txt {
            visible: panel.phase === "ended" && text.length > 0
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            role: "bodySmall"
            muted: true
            text: panel.info.reason || ""
        }
    }
}
