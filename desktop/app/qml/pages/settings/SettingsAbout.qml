// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The version and its updates, the guides, and getting the Android app.
Column {
    id: section

    required property string releaseUrl
    required property string adbCommand
    signal welcomeRequested()
    signal creditsRequested()

    spacing: 14

    SettingGroup {
        width: parent.width
        Column {
            width: parent.width
            SettingRow {
                width: parent.width
                iconPath: Icons.desktop
                title: qsTr("G7 Link %1").arg(AppController.version)
                description: AppController.updateStatus.length > 0
                             ? AppController.updateStatus
                             : qsTr("This PC: %1").arg(AppController.deviceName)
                Row {
                    spacing: 8
                    // The download's progress, or a spinner while its size isn't known.
                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: AppController.updateBusy && AppController.updateProgress >= 0
                        width: 120
                        height: 4
                        radius: 2
                        color: Theme.raised
                        Accessible.role: Accessible.ProgressBar
                        Accessible.name: qsTr("Update download")
                        Rectangle {
                            height: parent.height
                            radius: parent.radius
                            width: parent.width * Math.max(0, Math.min(1, AppController.updateProgress))
                            color: Theme.accent
                            Behavior on width { enabled: !Theme.reduceMotion; NumberAnimation { duration: Theme.smallIn; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeMove } }
                        }
                    }
                    Spinner {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: AppController.updateBusy && AppController.updateProgress < 0
                    }
                    Button {
                        visible: AppController.canUpdate
                        anchors.verticalCenter: parent.verticalCenter
                        size: "sm"
                        variant: AppController.updateVersion.length > 0 ? "fill" : "tonal"
                        iconPath: Icons.refresh
                        enabled: !AppController.updateBusy
                        text: AppController.updateInstalled ? qsTr("Relaunch to update")
                              : AppController.updateVersion.length > 0
                              ? qsTr("Update to %1").arg(AppController.updateVersion)
                              : qsTr("Check for updates")
                        onClicked: AppController.updateInstalled ? AppController.updateRequested()
                                   : AppController.updateVersion.length > 0
                                   ? AppController.installUpdate() : AppController.checkForUpdates()
                    }
                    Button {
                        anchors.verticalCenter: parent.verticalCenter
                        variant: "outline"
                        size: "sm"
                        iconPath: Icons.folder
                        text: qsTr("Open logs")
                        onClicked: Qt.openUrlExternally(AppController.logsUrl())
                    }
                }
            }
            SettingRow {
                width: parent.width
                visible: AppController.canUpdate
                iconPath: Icons.refresh
                title: qsTr("Check for updates")
                description: Preferences.updateChannel === "nightly"
                             ? qsTr("When you open G7 Link, and every couple of hours")
                             : qsTr("When you open G7 Link, and twice a day")
                Toggle {
                    label: qsTr("Check for updates")
                    checked: Preferences.autoUpdate
                    onToggled: (on) => Preferences.autoUpdate = on
                }
            }
            SettingRow {
                width: parent.width
                visible: AppController.canUpdate
                iconPath: Icons.channel
                title: qsTr("Update channel")
                description: Preferences.updateChannel === "nightly"
                             ? qsTr("Newest build, sometimes new bugs")
                             : qsTr("Tested releases")
                Segmented {
                    options: [
                        { value: "stable", label: qsTr("Stable") },
                        { value: "nightly", label: qsTr("Nightly") }
                    ]
                    value: Preferences.updateChannel
                    onPicked: (value) => Preferences.updateChannel = value
                }
            }
        }
    }

    SettingGroup {
        width: parent.width
        Column {
            width: parent.width
            SettingRow {
                width: parent.width
                iconPath: Icons.compass
                title: qsTr("Welcome screen")
                description: qsTr("This PC's checks and pairing")
                Button {
                    variant: "tonal"
                    size: "sm"
                    text: qsTr("Open")
                    onClicked: section.welcomeRequested()
                }
            }
            SettingRow {
                width: parent.width
                iconPath: Icons.book
                title: qsTr("Features guide")
                Button {
                    variant: "tonal"
                    size: "sm"
                    text: qsTr("Open")
                    onClicked: AppController.currentPage = "guide"
                }
            }
            // The credits the phone makers' and distributions' logos ask for (TRADEMARKS.md).
            SettingRow {
                width: parent.width
                iconPath: Icons.info
                title: qsTr("Logos and credits")
                Button {
                    variant: "tonal"
                    size: "sm"
                    text: qsTr("Open")
                    onClicked: section.creditsRequested()
                }
            }
        }
    }

    // The phone app, for a phone that doesn't have it yet.
    SettingGroup {
        width: parent.width
        title: qsTr("Android app")
        SettingRow {
            width: parent.width
            iconPath: Icons.download
            title: qsTr("Download")
            description: qsTr("Android 8.0 or later")
            Row {
                spacing: 4
                TextAction {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Open release page")
                    onClicked: Qt.openUrlExternally(section.releaseUrl)
                }
                TextAction {
                    id: copyLink
                    property bool copied: false
                    anchors.verticalCenter: parent.verticalCenter
                    text: copied ? qsTr("Copied") : qsTr("Copy link")
                    onClicked: {
                        AppController.copyText(section.releaseUrl)
                        copied = true
                        copyLinkReset.restart()
                    }
                    Timer {
                        id: copyLinkReset
                        interval: 2000
                        onTriggered: copyLink.copied = false
                    }
                }
            }
        }
        SettingRow {
            width: parent.width
            iconPath: Icons.usb
            title: qsTr("Install over USB")
            description: section.adbCommand
            TextAction {
                id: copyAdb
                property bool copied: false
                text: copied ? qsTr("Copied") : qsTr("Copy command")
                onClicked: {
                    AppController.copyText(section.adbCommand)
                    copied = true
                    copyAdbReset.restart()
                }
                Timer {
                    id: copyAdbReset
                    interval: 2000
                    onTriggered: copyAdb.copied = false
                }
            }
        }
    }
}
