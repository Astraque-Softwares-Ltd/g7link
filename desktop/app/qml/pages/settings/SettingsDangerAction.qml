// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// A red text action (Unpair).
Rectangle {
    id: da
    property string text
    signal clicked
    implicitWidth: daText.implicitWidth + 16
    implicitHeight: 24
    radius: Theme.radiusSm
    color: daMouse.containsMouse ? Theme.raised : "transparent"
    border.width: Theme.focusVisible(da) ? 2 : 0
    border.color: Theme.focusRing
    activeFocusOnTab: true
    Accessible.role: Accessible.Button
    Accessible.name: text
    Accessible.onPressAction: da.clicked()
    Keys.onPressed: (event) => {
        if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
            da.clicked()
            event.accepted = true
        }
    }
    Txt {
        id: daText
        anchors.centerIn: parent
        text: da.text
        role: "bodySmall"
        color: Theme.tintRed
    }
    MouseArea {
        id: daMouse
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: da.clicked()
    }
}
