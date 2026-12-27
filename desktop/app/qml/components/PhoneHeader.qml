// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Shapes
import app.g7link

// The top of Home's side column: the phone, with its maker's mark, its name
// and its battery, and under it one line for the link to this PC. The page
// gives the texts, so their wording stays the page's.
Column {
    id: header
    property string maker
    property string kind: "phone"
    property bool online: false
    property string phoneName
    property string phoneDetail
    // Below 0: not known.
    property int battery: -1
    property bool charging: false
    // For assistive tech: what the ring is, and what it says.
    property string batteryLabel
    property string batteryText
    // How long until it's full.
    property string chargeNote
    property string distro
    property string pcName
    property string pcDetail
    property string linkIcon
    property string linkText
    // What a click on the link does.
    property string linkHint
    // On the button that ends the link; without it there's none.
    property string disconnectText
    // Controls right after the phone's name (its nickname button).
    property alias nameActions: nameActionsSlot.data
    signal linkClicked
    signal disconnectClicked

    // The marks, for whoever needs their state (and tests).
    readonly property alias phoneMark: phoneMark
    readonly property alias pcMark: pcMark

    spacing: 10

    Item {
        width: parent.width
        height: Math.max(40, about.height)

        // A mark fits 34 px high and 56 px wide, keeping its aspect: wide
        // enough that a wordmark-only brand (Samsung) still reads.
        DeviceMark {
            id: phoneMark
            objectName: "phoneMark"
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(56, Math.round(34 * aspect))
            height: Math.round(width / aspect)
            maker: header.maker
            kind: header.kind
            dimmed: !header.online
            fallbackColor: header.online ? Theme.accent : Theme.surfaceContentVariant
        }
        Column {
            id: about
            anchors.verticalCenter: parent.verticalCenter
            anchors.left: phoneMark.right
            anchors.leftMargin: 12
            anchors.right: ring.visible ? ring.left : parent.right
            anchors.rightMargin: ring.visible ? 8 : 0
            Row {
                width: parent.width
                height: Math.max(phoneNameText.implicitHeight, nameActionsSlot.height)
                spacing: 2
                Txt {
                    id: phoneNameText
                    objectName: "phoneName"
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, parent.width - nameActionsSlot.width - parent.spacing)
                    text: header.phoneName
                    weight: 600
                }
                Item {
                    id: nameActionsSlot
                    anchors.verticalCenter: parent.verticalCenter
                    width: childrenRect.width
                    height: childrenRect.height
                }
            }
            Txt {
                objectName: "phoneDetail"
                width: parent.width
                visible: text.length > 0
                role: "bodySmall"
                muted: true
                text: header.phoneDetail
            }
            Txt {
                objectName: "chargeNote"
                width: parent.width
                visible: text.length > 0
                role: "bodySmall"
                muted: true
                text: header.chargeNote
            }
        }
        Item {
            id: ring
            objectName: "battery"
            readonly property color level: Theme.batteryColor(header.battery)
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            width: 40
            height: 40
            visible: header.battery >= 0
            Accessible.role: Accessible.Indicator
            Accessible.name: header.batteryLabel
            Accessible.description: header.batteryText
            Shape {
                anchors.fill: parent
                preferredRendererType: Shape.CurveRenderer
                opacity: header.online ? 1 : 0.5
                ShapePath {
                    strokeWidth: 3
                    strokeColor: Theme.selection
                    fillColor: "transparent"
                    PathAngleArc { centerX: 20; centerY: 20; radiusX: 18; radiusY: 18; startAngle: 0; sweepAngle: 360 }
                }
                ShapePath {
                    strokeWidth: 3
                    strokeColor: ring.level
                    fillColor: "transparent"
                    capStyle: ShapePath.RoundCap
                    PathAngleArc {
                        centerX: 20; centerY: 20; radiusX: 18; radiusY: 18
                        startAngle: -90
                        sweepAngle: 3.6 * Math.max(1, Math.min(100, header.battery))
                    }
                }
            }
            Txt {
                anchors.centerIn: parent
                anchors.verticalCenterOffset: header.charging ? -3 : 0
                role: "bodySmall"
                weight: 500
                muted: !header.online
                text: header.battery
            }
            Icon {
                visible: header.charging
                anchors.horizontalCenter: parent.horizontalCenter
                y: 25
                width: 9
                height: 9
                path: Icons.bolt
                color: ring.level
            }
        }
    }

    // ---- The link: how, how fast, and to which PC ----
    Rectangle {
        width: parent.width
        height: 34
        radius: Theme.rowRadius
        color: Theme.surfaceContainer

        FocusScope {
            id: link
            objectName: "link"
            anchors.fill: parent
            activeFocusOnTab: true
            Accessible.role: Accessible.Button
            Accessible.name: header.linkText
            Accessible.description: header.linkHint
            Accessible.onPressAction: header.linkClicked()
            Keys.onPressed: (event) => {
                if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
                    header.linkClicked()
                    event.accepted = true
                }
            }
            StateFill {
                anchors.fill: parent
                radius: Theme.rowRadius
                color: Theme.raised
                on: linkMouse.containsMouse || pcMouse.containsMouse
            }
            Rectangle {
                anchors.fill: parent
                radius: Theme.rowRadius
                color: "transparent"
                border.width: 2
                border.color: Theme.focusRing
                visible: Theme.focusVisible(link)
            }
            MouseArea {
                id: linkMouse
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: header.linkClicked()
            }
        }
        Icon {
            id: linkGlyph
            x: 10
            anchors.verticalCenter: parent.verticalCenter
            width: 14
            height: 14
            path: header.linkIcon
            color: header.online ? Theme.tintTeal : Theme.surfaceContentVariant
        }
        Txt {
            id: linkLabel
            objectName: "linkText"
            anchors.left: linkGlyph.right
            anchors.leftMargin: 7
            // On one line with the PC's name, whatever fonts either needs.
            anchors.baseline: pc.baseline
            width: Math.min(implicitWidth, disconnect.x - x - 6)
            role: "bodySmall"
            text: header.linkText
        }
        // This PC, where there's room for its name.
        Row {
            id: pc
            objectName: "pc"
            readonly property real room: disconnect.x - linkLabel.x - linkLabel.width - 14 - pcMark.width - spacing
            anchors.right: disconnect.left
            anchors.rightMargin: disconnect.visible ? 4 : 0
            anchors.verticalCenter: parent.verticalCenter
            baselineOffset: pcNameText.y + pcNameText.baselineOffset
            visible: header.pcName.length > 0 && room >= Math.min(48, pcNameText.implicitWidth)
            spacing: 6
            DeviceMark {
                id: pcMark
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(40, Math.round(14 * aspect))
                height: Math.round(width / aspect)
                distro: header.distro
                linuxPc: true
                kind: "desktop"
            }
            Txt {
                id: pcNameText
                objectName: "pcName"
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, pc.room)
                role: "bodySmall"
                muted: true
                text: header.pcName
            }
        }
        MouseArea {
            id: pcMouse
            objectName: "pcMouse"
            anchors.fill: pc
            enabled: pc.visible
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: header.linkClicked()
            onContainsMouseChanged: {
                if (containsMouse)
                    pcTipDelay.restart()
                else {
                    pcTipDelay.stop()
                    pcTip.hide()
                }
            }
            Timer { id: pcTipDelay; interval: 450; onTriggered: pcTip.show() }
            Tip {
                id: pcTip
                objectName: "pcTip"
                of: pcMouse
                text: header.pcDetail
            }
        }
        IconButton {
            id: disconnect
            objectName: "disconnect"
            x: parent.width - (visible ? width + 4 : 10)
            anchors.verticalCenter: parent.verticalCenter
            visible: header.disconnectText.length > 0
            width: 26
            height: 26
            iconSize: 14
            iconPath: Icons.unlink
            label: header.disconnectText
            onClicked: header.disconnectClicked()
        }
    }
}
