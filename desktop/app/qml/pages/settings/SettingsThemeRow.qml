// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// A theme to pick: a preview of its colors (its ground, an accent bar and
// five tints), its name with what it offers under it, and a check on the
// one in use.
FocusScope {
    id: tr
    required property var modelData
    readonly property bool selected: Preferences.theme === modelData.id
    readonly property var look: Theme.preview(modelData.id)
    width: parent ? parent.width : 0
    implicitHeight: Math.max(tile.height, trTexts.implicitHeight) + 16
    activeFocusOnTab: true

    Accessible.role: Accessible.RadioButton
    Accessible.name: modelData.name
    Accessible.description: modelData.detail
    Accessible.checkable: true
    Accessible.checked: selected
    Accessible.onPressAction: Preferences.theme = tr.modelData.id
    Keys.onPressed: (event) => {
        if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
            Preferences.theme = tr.modelData.id
            event.accepted = true
        }
    }

    Rectangle {
        anchors.fill: parent
        radius: Theme.rowRadius
        color: tr.selected || trMouse.containsMouse ? Theme.raised : "transparent"
        border.width: Theme.focusVisible(tr) ? 2 : 0
        border.color: Theme.focusRing
    }
    MouseArea {
        id: trMouse
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: Preferences.theme = tr.modelData.id
    }
    Rectangle {
        id: tile
        x: Theme.rowPadding
        anchors.verticalCenter: parent.verticalCenter
        width: 76
        height: 40
        radius: Theme.radiusMd
        color: tr.look.background
        border.width: 1
        border.color: Theme.line
        Rectangle {
            x: 8
            y: 6
            width: 34
            height: 6
            radius: 3
            color: tr.look.accent
        }
        Row {
            x: 8
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 6
            spacing: 3
            Repeater {
                model: tr.look.dots
                delegate: Rectangle {
                    required property string modelData
                    width: 7
                    height: 7
                    radius: 3.5
                    color: modelData
                }
            }
        }
    }
    Column {
        id: trTexts
        anchors.left: tile.right
        anchors.leftMargin: 12
        anchors.right: trCheck.left
        anchors.rightMargin: 12
        anchors.verticalCenter: parent.verticalCenter
        Txt {
            width: parent.width
            text: tr.modelData.name
        }
        Txt {
            width: parent.width
            text: tr.modelData.detail
            role: "bodySmall"
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
    Icon {
        id: trCheck
        anchors.right: parent.right
        anchors.rightMargin: Theme.rowPadding
        anchors.verticalCenter: parent.verticalCenter
        width: 16
        height: 16
        opacity: tr.selected ? 1 : 0
        path: Icons.check
        color: Theme.accent
    }
}
