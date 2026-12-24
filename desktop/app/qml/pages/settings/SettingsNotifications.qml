// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// When notifications come through, and each app's rule.
Column {
    spacing: 14

    SettingGroup {
        width: parent.width
        Column {
            width: parent.width

            SettingRow {
                width: parent.width
                iconPath: Icons.bellOff
                title: qsTr("Quiet while this PC is locked")
                description: qsTr("Still collected on Home")
                Toggle {
                    label: qsTr("Quiet while this PC is locked")
                    checked: Preferences.quietWhenLocked
                    onToggled: (on) => Preferences.quietWhenLocked = on
                }
            }
            SettingRow {
                width: parent.width
                iconPath: Icons.lock
                title: qsTr("Don't receive while this PC is locked")
                description: qsTr("Until you unlock")
                Toggle {
                    label: qsTr("Don't receive while this PC is locked")
                    checked: Preferences.holdWhenLocked
                    onToggled: (on) => Preferences.holdWhenLocked = on
                }
            }

            SettingRow {
                id: syncDndRow
                width: parent.width
                iconPath: Icons.moon
                title: qsTr("Follow phone Do not disturb")
                Toggle {
                    label: qsTr("Follow phone Do not disturb")
                    checked: Preferences.syncDnd
                    onToggled: (on) => Preferences.syncDnd = on
                }
            }
            SettingRow {
                id: forwardPcNotifRow
                width: parent.width
                iconPath: Icons.bell
                title: qsTr("Forward PC notifications")
                description: qsTr("While you're away")
                Toggle {
                    label: qsTr("Forward PC notifications")
                    checked: Preferences.forwardPcNotificationsToPhone
                    onToggled: (on) => Preferences.forwardPcNotificationsToPhone = on
                }
            }

            Repeater {
                model: { try { return JSON.parse(NotificationList.apps) } catch (e) { return [] } }
                delegate: Column {
                    id: appRow
                    required property var modelData
                    width: parent.width
                    Item {
                        width: parent.width
                        height: 54
                        Item {
                            id: appIcon
                            x: 4
                            anchors.verticalCenter: parent.verticalCenter
                            width: 28; height: 28
                            Image {
                                id: appImage
                                anchors.fill: parent
                                source: appRow.modelData.icon
                                sourceSize: Qt.size(56, 56)
                                mipmap: true
                                visible: status === Image.Ready
                            }
                            Avatar { anchors.fill: parent; visible: appImage.status !== Image.Ready; name: appRow.modelData.name }
                        }
                        Txt {
                            anchors.left: appIcon.right
                            anchors.leftMargin: 14
                            anchors.right: appChoice.left
                            anchors.rightMargin: 12
                            anchors.verticalCenter: parent.verticalCenter
                            role: "body"
                            text: appRow.modelData.name
                            elide: Text.ElideRight
                        }
                        Segmented {
                            id: appChoice
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            options: [
                                { value: "show", label: qsTr("Show") },
                                { value: "quiet", label: qsTr("No pop-ups") },
                                { value: "hidden", label: qsTr("Hide") }
                            ]
                            value: appRow.modelData.rule
                            onPicked: (value) => NotificationList.setAppRule(appRow.modelData.app, value)
                        }
                    }
                }
            }
        }
    }
}
