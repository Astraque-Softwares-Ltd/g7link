// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The language, starting and staying, the Island, alerts and the clipboard.
Column {
    id: section

    required property var languages
    signal languagesRequested()

    spacing: 14

    SettingGroup {
        width: parent.width
        Column {
            width: parent.width

            // Language: the system's, English, or another one the app
            // speaks, picked from a list (each named in its own language).
            SettingRow {
                width: parent.width
                iconPath: Icons.globe
                title: qsTr("Language")
                Segmented {
                    readonly property var other: section.languages.find(
                        (l) => l.code === Preferences.language && l.code !== "en")
                    options: [
                        { value: "", label: qsTr("System") },
                        { value: "en", label: "English" },
                        other ? { value: other.code, label: other.name }
                              : { value: "more", label: qsTr("More") }
                    ]
                    value: Preferences.language
                    onPicked: (v) => {
                        if (v === "" || v === "en")
                            Preferences.language = v
                        else
                            section.languagesRequested()
                    }
                }
            }

            SettingRow {
                id: startWinRow
                width: parent.width
                iconPath: Icons.power
                title: qsTr("Start at login")
                description: qsTr("In the tray")
                Toggle {
                    label: qsTr("Start at login")
                    checked: Preferences.startWithWindows
                    onToggled: (on) => Preferences.startWithWindows = on
                }
            }
            SettingRow {
                id: stayTrayRow
                width: parent.width
                iconPath: Icons.tray
                title: qsTr("Stay in system tray")
                description: qsTr("Keep running when closed")
                Toggle {
                    label: qsTr("Stay in system tray")
                    checked: Preferences.closeToTray
                    onToggled: (on) => Preferences.closeToTray = on
                }
            }

            SettingRow {
                id: islandRow
                width: parent.width
                iconPath: Icons.island
                title: qsTr("G7 Island")
                description: qsTr("Calls, transfers and media at the top")
                Toggle {
                    label: qsTr("G7 Island")
                    checked: Preferences.g7Island
                    onToggled: (on) => Preferences.g7Island = on
                }
            }
            SettingRow {
                id: batteryAlertsRow
                width: parent.width
                iconPath: Icons.battery
                title: qsTr("Battery alerts")
                description: qsTr("Low and full")
                Toggle {
                    label: qsTr("Battery alerts")
                    checked: Preferences.batteryAlerts
                    onToggled: (on) => Preferences.batteryAlerts = on
                }
            }

            // When the Island shows.
            Repeater {
                model: Preferences.g7Island ? [
                    { key: "calls", label: qsTr("Island: calls"), icon: Icons.call },
                    { key: "transfers", label: qsTr("Island: transfers"), icon: Icons.send },
                    { key: "media", label: qsTr("Island: media"), icon: Icons.music },
                    { key: "notifications", label: qsTr("Island: notifications"), icon: Icons.bell }
                ] : []
                delegate: SettingRow {
                    id: trigRow
                    required property var modelData
                    readonly property bool on: {
                        if (modelData.key === "calls") return Preferences.g7IslandCalls
                        if (modelData.key === "transfers") return Preferences.g7IslandTransfers
                        if (modelData.key === "media") return Preferences.g7IslandMedia
                        return Preferences.g7IslandNotifications
                    }
                    width: parent.width
                    iconPath: modelData.icon
                    title: modelData.label
                    Toggle {
                        label: trigRow.modelData.label
                        checked: trigRow.on
                        onToggled: (next) => {
                            if (trigRow.modelData.key === "calls") Preferences.g7IslandCalls = next
                            else if (trigRow.modelData.key === "transfers") Preferences.g7IslandTransfers = next
                            else if (trigRow.modelData.key === "media") Preferences.g7IslandMedia = next
                            else Preferences.g7IslandNotifications = next
                        }
                    }
                }
            }

            Column {
                id: batteryThresholdBlock
                visible: Preferences.batteryAlerts
                width: parent.width
                spacing: 0

                SettingRow {
                    width: parent.width
                    iconPath: Icons.bolt
                    title: qsTr("Full charge target")
                    Segmented {
                        options: [
                            { value: 100, label: "100%" },
                            { value: 80, label: qsTr("80% · protect battery") }
                        ]
                        value: Preferences.batteryFullThreshold <= 80 ? 80 : 100
                        onPicked: (val) => Preferences.batteryFullThreshold = val
                    }
                }
            }

            SettingRow {
                width: parent.width
                iconPath: Icons.text
                title: qsTr("Show browser fields on the phone")
                description: qsTr("Chrome and Electron apps, while you type from the phone")
                Toggle {
                    label: qsTr("Show browser fields on the phone")
                    checked: Preferences.readBrowserText
                    onToggled: (on) => Preferences.readBrowserText = on
                }
            }

            SettingRow {
                width: parent.width
                iconPath: Icons.keyboard
                title: qsTr("Enter sends messages")
                description: qsTr("In mirroring · Ctrl+Enter for a new line · needs Assist")
                Toggle {
                    label: qsTr("Enter sends messages")
                    checked: Preferences.enterSends
                    onToggled: (on) => Preferences.enterSends = on
                }
            }

            SettingRow {
                width: parent.width
                iconPath: Icons.clipboard
                title: qsTr("Sync clipboard to phone")
                description: qsTr("Text and images")
                Toggle {
                    label: qsTr("Sync clipboard to phone")
                    checked: Preferences.autoClipboard
                    onToggled: (on) => Preferences.autoClipboard = on
                }
            }

            SettingRow {
                width: parent.width
                iconPath: Icons.clipboard
                title: qsTr("Clipboard follows control")
                description: qsTr("When you start controlling the phone")
                Toggle {
                    label: qsTr("Clipboard follows control")
                    checked: Preferences.flowFollowClipboard
                    onToggled: (on) => Preferences.flowFollowClipboard = on
                }
            }

            SettingRow {
                id: copyOtpRow
                width: parent.width
                iconPath: Icons.lock
                title: qsTr("Copy one-time codes")
                description: qsTr("From texts, wiped after 2 minutes")
                Toggle {
                    label: qsTr("Copy one-time codes")
                    checked: Preferences.autoCopyOtp
                    onToggled: (on) => Preferences.autoCopyOtp = on
                }
            }
            SettingRow {
                id: copyFilesRow
                width: parent.width
                iconPath: Icons.copy
                title: qsTr("Copy received files")
                description: qsTr("Ready to paste")
                Toggle {
                    label: qsTr("Copy received files")
                    checked: Preferences.clipboardAutoCopyReceivedFiles
                    onToggled: (on) => Preferences.clipboardAutoCopyReceivedFiles = on
                }
            }
            SettingRow {
                width: parent.width
                iconPath: Icons.screenshot
                title: qsTr("Copy phone screenshots")
                description: qsTr("Ready to paste here")
                Toggle {
                    label: qsTr("Copy phone screenshots")
                    checked: Preferences.copyPhoneScreenshots
                    onToggled: (on) => Preferences.copyPhoneScreenshots = on
                }
            }

            SettingRow {
                width: parent.width
                iconPath: Icons.lightbulb
                title: qsTr("Suggest clipboard actions")
                description: qsTr("Links, maps, numbers and emails")
                Toggle {
                    label: qsTr("Suggest clipboard actions")
                    checked: Preferences.suggestClipboardActions
                    onToggled: (on) => Preferences.suggestClipboardActions = on
                }
            }
        }
    }
}
