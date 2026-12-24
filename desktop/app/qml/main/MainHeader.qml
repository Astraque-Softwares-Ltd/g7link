// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The main window's top: the phone picker, then search.
Item {
    id: header

    required property NativeWindow window
    required property string currentDeviceName
    required property string currentDeviceMaker
    required property bool phoneMenuOpened

    signal phoneMenuRequested(real x, real y)

    Rectangle {
        id: phonePicker
        x: 12
        anchors.verticalCenter: parent.verticalCenter
        width: pickerRow.implicitWidth + 16
        height: 32
        radius: Theme.rowRadius
        color: pickerMouse.containsMouse || header.phoneMenuOpened ? Theme.raised : "transparent"
        Accessible.role: Accessible.ButtonMenu
        Accessible.name: qsTr("Phone: %1").arg(header.currentDeviceName)
        Row {
            id: pickerRow
            anchors.centerIn: parent
            spacing: 8
            DeviceMark {
                anchors.verticalCenter: parent.verticalCenter
                height: 18
                width: Math.round(height * aspect)
                maker: header.currentDeviceMaker
                strict: true
                fallbackColor: Theme.accent
            }
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, 220)
                text: header.currentDeviceName.length > 0 ? header.currentDeviceName : qsTr("Pair a phone")
                weight: 500
            }
            Icon {
                anchors.verticalCenter: parent.verticalCenter
                width: 14; height: 14
                path: Icons.chevronDown
                color: Theme.surfaceContentVariant
            }
        }
        MouseArea {
            id: pickerMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: header.phoneMenuRequested(phonePicker.x, header.height - 6)
        }
        Component.onCompleted: header.window.addCaptionHole(phonePicker)
    }
    Field {
        id: headerSearch
        anchors.left: phonePicker.right
        anchors.leftMargin: 12
        anchors.verticalCenter: parent.verticalCenter
        width: Math.min(parent.width - x - 16, 720)
        readOnly: true
        iconPath: Icons.search
        placeholder: qsTr("Search messages, contacts, apps and actions")
        keys: Preferences.commandPaletteHotkey.length > 0 ? Preferences.commandPaletteHotkey : "Ctrl K"
        onPressed: AppController.openCommandPalette()
        Component.onCompleted: header.window.addCaptionHole(headerSearch)
    }
}
