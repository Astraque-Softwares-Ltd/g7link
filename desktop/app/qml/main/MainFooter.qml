// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The main window's bottom: the G7 menu, the page, the phone's link and
// battery, what this PC shares, and the page's actions.
Item {
    id: footer

    required property string page
    required property var pageItem
    required property string pageName
    required property string linkText
    // The phone on screen: a row of DeviceList, or null.
    required property var currentRow
    required property var agentPhone
    required property var primaryAction
    required property var secondaryAction
    required property var screenActions

    // The G7 menu, at `x`.
    signal menuRequested(real x)
    signal actionsRequested()
    signal agentPhoneRequested()

    Rectangle {
        width: parent.width
        height: 1
        color: Theme.line
    }
    Row {
        id: footerLeft
        x: 14
        anchors.verticalCenter: parent.verticalCenter
        spacing: 14

        Rectangle {
            id: mark
            anchors.verticalCenter: parent.verticalCenter
            width: 20
            height: 20
            color: "transparent"
            Accessible.role: Accessible.ButtonMenu
            Accessible.name: qsTr("G7 Link menu")
            Icon {
                anchors.fill: parent
                path: Icons.mark
                color: Theme.accent
                stroke: 2
            }
            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: footer.menuRequested(footerLeft.x)
            }
        }
        Txt {
            anchors.verticalCenter: parent.verticalCenter
            visible: footer.page !== "home" && text.length > 0
            text: footer.pageItem && footer.pageItem.footerLabel ? footer.pageItem.footerLabel : footer.pageName
            role: "bodySmall"
            muted: true
        }
        Txt {
            anchors.verticalCenter: parent.verticalCenter
            visible: text.length > 0 && footer.width > (agentPhoneNote.visible ? 1080 : 760)
            text: footer.linkText
            role: "bodySmall"
            muted: true
        }
        Txt {
            anchors.verticalCenter: parent.verticalCenter
            visible: footer.currentRow !== null && footer.currentRow.battery >= 0
            text: footer.currentRow ? (footer.currentRow.charging ? qsTr("%1% · charging") : "%1%").arg(footer.currentRow.battery) : ""
            role: "bodySmall"
            color: Theme.batteryColor(footer.currentRow ? footer.currentRow.battery : -1)
        }
        // This PC's screen is being shared: say so, with a way to stop.
        Row {
            anchors.verticalCenter: parent.verticalCenter
            visible: AppController.pcMirrorActive
            spacing: 8
            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: 6; height: 6; radius: 3
                color: Theme.tintRed
            }
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                text: AppController.pcMirrorDeviceName.length > 0
                    ? qsTr("Sharing screen with %1").arg(AppController.pcMirrorDeviceName)
                    : qsTr("Sharing screen")
                role: "bodySmall"
                color: Theme.tintRed
            }
            TextAction {
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Stop")
                Accessible.name: qsTr("Stop sharing this PC's screen")
                onClicked: AppController.stopPcMirror()
            }
        }
        AgentPhoneNote {
            id: agentPhoneNote
            anchors.verticalCenter: parent.verticalCenter
            info: footer.agentPhone
            room: footerRight.x - footerLeft.x - x - footerLeft.spacing
            onShowRequested: footer.agentPhoneRequested()
        }
    }
    Row {
        id: footerRight
        anchors.right: parent.right
        anchors.rightMargin: 14
        anchors.verticalCenter: parent.verticalCenter
        spacing: 10

        FooterAction {
            action: footer.primaryAction
            strong: true
        }
        FooterAction {
            action: footer.secondaryAction
        }
        FooterAction {
            visible: footer.screenActions.length > 0
            action: ({ label: qsTr("Actions"), keys: "Ctrl B", run: () => footer.actionsRequested() })
        }
    }

    component FooterAction: Row {
        id: fa
        property var action: null
        property bool strong: false
        visible: action !== null
        spacing: 6
        height: 28
        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: faText.implicitWidth + 12
            height: 24
            radius: Theme.radiusSm
            color: faMouse.containsMouse ? Theme.raised : "transparent"
            Txt {
                id: faText
                anchors.centerIn: parent
                text: fa.action ? fa.action.label : ""
                role: "bodySmall"
                muted: !fa.strong
            }
            MouseArea {
                id: faMouse
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: if (fa.action && typeof fa.action.run === "function") fa.action.run()
            }
            Accessible.role: Accessible.Button
            Accessible.name: faText.text
        }
        Keycap {
            anchors.verticalCenter: parent.verticalCenter
            keys: fa.action && fa.action.keys ? fa.action.keys : ""
        }
    }
}
