// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Set a custom PC-side nickname for a phone.
Sheet {
    id: nicknameSheet
    property string targetDeviceId: ""
    property string currentName: ""
    property string rawName: ""
    cardWidth: 420
    function openFor(devId, name, raw) {
        targetDeviceId = devId
        currentName = name
        rawName = raw
        nicknameInput.text = (name !== raw) ? name : ""
        open()
        nicknameInput.forceActiveFocus()
    }
    function saveNickname() {
        Preferences.setNickname(targetDeviceId, nicknameInput.text.trim())
        nicknameSheet.close()
    }
    Column {
        width: parent.width
        spacing: 16
        Txt {
            width: parent.width
            text: qsTr("Phone nickname")
            role: "headline"
        }
        Txt {
            width: parent.width
            wrapMode: Text.WordWrap
            role: "body"
            muted: true
            text: qsTr("Blank uses \"%1\"").arg(nicknameSheet.rawName)
        }
        Rectangle {
            width: parent.width
            height: 40
            radius: Theme.radiusMd
            color: Theme.raised
            border.width: nicknameInput.activeFocus ? 1 : 0
            border.color: nicknameInput.activeFocus ? Theme.focusRing : Theme.outlineVariant

            TextInput {
                id: nicknameInput
                anchors.fill: parent
                anchors.margins: 10
                color: Theme.surfaceContent
                font.family: Theme.fontUi
                font.pixelSize: Theme.typography.body.size
                selectByMouse: true
                clip: true
                onAccepted: nicknameSheet.saveNickname()
            }
        }
        Row {
            anchors.right: parent.right
            spacing: 8
            Button {
                text: qsTr("Cancel")
                variant: "outline"
                onClicked: nicknameSheet.close()
            }
            Button {
                text: qsTr("Save")
                onClicked: nicknameSheet.saveNickname()
            }
        }
    }
}
