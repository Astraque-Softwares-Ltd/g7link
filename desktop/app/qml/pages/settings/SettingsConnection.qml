// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// How this PC reaches the phone, waking it, and the local automation API.
Column {
    id: section

    signal relaysRequested()
    signal interfacesRequested()

    spacing: 14

    SettingGroup {
        width: parent.width
        Column {
            width: parent.width
            SettingRow {
                width: parent.width
                iconPath: Icons.doctor
                title: qsTr("Connection Doctor")
                description: qsTr("Firewall, network and VPN")
                Button {
                    variant: "tonal"
                    size: "sm"
                    text: qsTr("Check")
                    onClicked: AppController.runDoctor()
                }
            }
            SettingRow {
                width: parent.width
                iconPath: Icons.signal
                title: qsTr("Connect over mobile data")
                description: qsTr("Away from Wi-Fi")
                Toggle {
                    checked: Preferences.awayMode
                    onToggled: function(v) { Preferences.awayMode = v }
                }
            }
            SettingRow {
                width: parent.width
                iconPath: Icons.globe
                title: qsTr("Relay servers")
                Button {
                    variant: "tonal"
                    size: "sm"
                    text: qsTr("Manage")
                    onClicked: section.relaysRequested()
                }
            }
            SettingRow {
                width: parent.width
                iconPath: Icons.wifi
                title: qsTr("Network interface")
                Button {
                    variant: "tonal"
                    size: "sm"
                    text: Preferences.networkInterface || qsTr("System default")
                    onClicked: section.interfacesRequested()
                }
            }
            SettingRow {
                width: parent.width
                iconPath: Icons.power
                title: qsTr("Wake from your phone")
                description: {
                    const adapter = AppController.wakeAdapter
                    const state = AppController.wakeState
                    if (state === "none" || adapter.length === 0)
                        return qsTr("No active network adapter found.")
                    if (state === "enabled")
                        return qsTr("%1 · Wake on Magic Packet ready.").arg(adapter)
                    return qsTr("%1 · Wake on Magic Packet is off (NetworkManager or ethtool)").arg(adapter)
                }
                Row {
                    spacing: 6
                    StatusDot {
                        anchors.verticalCenter: parent.verticalCenter
                        online: AppController.wakeState === "enabled"
                    }
                    Txt {
                        anchors.verticalCenter: parent.verticalCenter
                        role: "bodySmall"
                        muted: true
                        text: AppController.wakeState === "enabled" ? qsTr("Ready")
                            : AppController.wakeState === "disabled"
                              ? (qsTr("Off in the adapter's settings"))
                            : AppController.wakeState === "unknown" ? qsTr("Check settings")
                            : qsTr("No adapter")
                    }
                }
            }
            SettingRow {
                width: parent.width
                iconPath: Icons.terminal
                title: qsTr("Local automation API")
                description: Preferences.localApiEnabled
                    ? qsTr("Listening on 127.0.0.1:%1 · Token in %2").arg(Preferences.localApiPort).arg(Preferences.localApiTokenPath)
                    : qsTr("Local HTTP/SSE server (127.0.0.1:%1) for scripts and tools.").arg(Preferences.localApiPort)
                Row {
                    spacing: 10
                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 76
                        height: 28
                        radius: Theme.radiusSm
                        color: Theme.raised
                        border.width: localApiPortEdit.activeFocus ? 1 : 0
                        border.color: localApiPortEdit.activeFocus ? Theme.focusRing : Theme.outlineVariant
                        TextInput {
                            id: localApiPortEdit
                            anchors.fill: parent
                            anchors.leftMargin: 8
                            anchors.rightMargin: 8
                            verticalAlignment: TextInput.AlignVCenter
                            horizontalAlignment: TextInput.AlignHCenter
                            color: Theme.surfaceContent
                            selectionColor: Theme.selection
                            selectedTextColor: Theme.surfaceContent
                            font.family: Theme.fontMono
                            font.pixelSize: 12
                            text: String(Preferences.localApiPort)
                            validator: IntValidator { bottom: 1024; top: 65535 }
                            onEditingFinished: {
                                const parsed = parseInt(text, 10)
                                if (!isNaN(parsed) && parsed >= 1024 && parsed <= 65535)
                                    Preferences.localApiPort = parsed
                                else
                                    text = String(Preferences.localApiPort)
                            }
                        }
                    }
                    Toggle {
                        anchors.verticalCenter: parent.verticalCenter
                        label: qsTr("Local automation API")
                        checked: Preferences.localApiEnabled
                        onToggled: (on) => Preferences.localApiEnabled = on
                    }
                }
            }
        }
    }
}
