// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// A chat cleared on the phone, still open: it goes when closed, unless kept.
Item {
    id: clearedBar

    required property var openThread

    signal closeRequested()

    Accessible.role: Accessible.StatusBar
    Accessible.name: clearedText.text

    Rectangle {
        width: parent.width
        height: 1
        color: Theme.line
    }
    Icon {
        id: clearedIcon
        x: 16
        anchors.verticalCenter: parent.verticalCenter
        width: 16; height: 16
        path: Icons.info
        color: Theme.surfaceContentVariant
    }
    Txt {
        id: clearedText
        anchors.left: clearedIcon.right
        anchors.leftMargin: 10
        anchors.right: keepButton.left
        anchors.rightMargin: 10
        anchors.verticalCenter: parent.verticalCenter
        role: "bodySmall"
        text: qsTr("Cleared on the phone. It leaves this PC when you close it.")
    }
    Button {
        id: keepButton
        anchors.right: closeClearedButton.left
        anchors.rightMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        variant: "outline"
        size: "sm"
        // Not once the PC has let it go (open for over a day).
        enabled: !!clearedBar.openThread && !!clearedBar.openThread.canKeep
        text: qsTr("Keep on this PC")
        onClicked: if (clearedBar.openThread) Messages.setKept(clearedBar.openThread.id, true)
    }
    Button {
        id: closeClearedButton
        anchors.right: parent.right
        anchors.rightMargin: 16
        anchors.verticalCenter: parent.verticalCenter
        size: "sm"
        text: qsTr("Close")
        onClicked: clearedBar.closeRequested()
    }
}
