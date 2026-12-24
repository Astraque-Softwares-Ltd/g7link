// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Dialogs
import app.g7link

// Sharing files, voice recordings, the photo backup and the synced folders.
Column {
    id: section

    signal folderRequested(string phoneId)

    readonly property var backupPhones: {
        try { return JSON.parse(PhotoBackup.phones || "[]") } catch (e) { return [] }
    }
    readonly property string backupPhoneIds: backupPhones.map((p) => p.id).join(",")

    FolderDialog {
        id: photoBackupFolderPicker
        property string deviceId
        title: qsTr("Back up photos to")
        onAccepted: PhotoBackup.chooseFolder(deviceId, selectedFolder.toString())
    }

    FolderDialog {
        id: recordingsFolderPicker
        title: qsTr("Save recordings in")
        onAccepted: Preferences.chooseRecordingsFolder(selectedFolder.toString())
    }

    spacing: 14

    SettingGroup {
        width: parent.width
        Column {
            width: parent.width

            SettingRow {
                id: sendToMenuRow
                width: parent.width
                iconPath: Icons.send
                title: qsTr("File manager Send to")
                description: qsTr("In the right-click menu")
                Toggle {
                    label: qsTr("File manager Send to")
                    checked: Preferences.sendToMenu
                    onToggled: (on) => Preferences.sendToMenu = on
                }
            }
            SettingRow {
                id: pcInPocketRow
                width: parent.width
                iconPath: Icons.folder
                title: qsTr("Your PC in your pocket")
                description: qsTr("Downloads, Documents, Desktop, Pictures")
                Toggle {
                    label: qsTr("Your PC in your pocket")
                    checked: Preferences.sharePcStorage
                    onToggled: (on) => Preferences.sharePcStorage = on
                }
            }

            SettingRow {
                width: parent.width
                iconPath: Icons.wifi
                title: qsTr("LocalSend on local network")
                description: qsTr("Nearby devices, no pairing")
                Toggle {
                    label: qsTr("LocalSend on local network")
                    checked: AppController.localsendEnabled
                    onToggled: (on) => AppController.toggleLocalsend(on)
                }
            }

            SettingRow {
                width: parent.width
                iconPath: Icons.openExternal
                title: qsTr("Open files shared from the phone")
                description: qsTr("As soon as they arrive")
                Toggle {
                    label: qsTr("Open files shared from the phone")
                    checked: Preferences.openSharedFiles
                    onToggled: (on) => Preferences.openSharedFiles = on
                }
            }

            SettingRow {
                width: parent.width
                stackBelow: true
                iconPath: Icons.mic
                title: qsTr("Voice recordings")
                description: Preferences.recordingsFolder
                Row {
                    spacing: 8
                    Segmented {
                        anchors.verticalCenter: parent.verticalCenter
                        options: [
                            { value: "m4a", label: "M4A" },
                            { value: "mp3", label: "MP3" },
                            { value: "wav", label: "WAV" },
                            { value: "flac", label: "FLAC" }
                        ]
                        value: Preferences.recordingsFormat
                        onPicked: (value) => Preferences.recordingsFormat = value
                    }
                    Button {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: !Preferences.recordingsFolderIsDefault
                        variant: "text"
                        size: "sm"
                        text: qsTr("Reset")
                        onClicked: Preferences.resetRecordingsFolder()
                    }
                    Button {
                        anchors.verticalCenter: parent.verticalCenter
                        variant: "tonal"
                        size: "sm"
                        text: qsTr("Choose folder")
                        onClicked: recordingsFolderPicker.open()
                    }
                }
            }
        }
    }

    SettingGroup {
        width: parent.width
        SettingRow {
            width: parent.width
            iconPath: Icons.wifi
            title: qsTr("Sync on Wi-Fi only")
            description: qsTr("Folder sync and photo backup")
            Toggle {
                label: qsTr("Sync on Wi-Fi only")
                checked: Preferences.syncWifiOnly
                onToggled: (on) => Preferences.syncWifiOnly = on
            }
        }
    }

    // Photo backup: every album, by year and month, never deleting.
    SettingGroup {
        width: parent.width
        Column {
            width: parent.width
            SettingRow {
                width: parent.width
                iconPath: Icons.photo
                title: qsTr("Photo backup")
                description: qsTr("Every album, by year and month · never deletes")
            }
            Repeater {
                // By id: the status changes with every file copied, and rebuilding
                // the rows would drop a click on a switch.
                model: section.backupPhoneIds ? section.backupPhoneIds.split(",") : []
                delegate: Column {
                    id: backupDelegate
                    required property string modelData
                    readonly property var phone: section.backupPhones.find((p) => p.id === modelData) || ({})
                    width: parent.width
                    SettingRow {
                        width: parent.width
                        iconPath: Icons.phone
                        title: backupDelegate.phone.name
                        description: backupDelegate.phone.status
                        Toggle {
                            label: qsTr("Back up photos from %1").arg(backupDelegate.phone.name)
                            checked: Boolean(backupDelegate.phone.enabled)
                            onToggled: (on) => PhotoBackup.setEnabled(backupDelegate.phone.id, on)
                        }
                    }
                    SettingRow {
                        width: parent.width
                        visible: Boolean(backupDelegate.phone.enabled)
                        iconPath: Icons.folder
                        title: backupDelegate.phone.folder
                        description: qsTr("Backup folder")
                        Row {
                            spacing: 8
                            Button {
                                anchors.verticalCenter: parent.verticalCenter
                                variant: "text"
                                size: "sm"
                                text: qsTr("Open")
                                onClicked: PhotoBackup.openFolder(backupDelegate.phone.id)
                            }
                            Button {
                                anchors.verticalCenter: parent.verticalCenter
                                variant: "tonal"
                                size: "sm"
                                text: qsTr("Choose folder")
                                onClicked: {
                                    photoBackupFolderPicker.deviceId = backupDelegate.phone.id
                                    photoBackupFolderPicker.open()
                                }
                            }
                        }
                    }
                    SettingRow {
                        width: parent.width
                        visible: Boolean(backupDelegate.phone.enabled)
                        iconPath: Icons.video
                        title: qsTr("Include videos")
                        Row {
                            spacing: 8
                            Button {
                                anchors.verticalCenter: parent.verticalCenter
                                variant: "text"
                                size: "sm"
                                iconPath: Icons.refresh
                                text: qsTr("Back up now")
                                enabled: Boolean(backupDelegate.phone.online)
                                onClicked: PhotoBackup.backUpNow(backupDelegate.phone.id)
                            }
                            Toggle {
                                anchors.verticalCenter: parent.verticalCenter
                                label: qsTr("Include videos")
                                checked: Boolean(backupDelegate.phone.videos)
                                onToggled: (on) => PhotoBackup.setVideos(backupDelegate.phone.id, on)
                            }
                        }
                    }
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
                iconPath: Icons.folder
                title: qsTr("Synced folders")
                Row {
                    spacing: 8
                    Button {
                        variant: "text"
                        size: "sm"
                        iconPath: Icons.refresh
                        text: qsTr("Sync now")
                        busy: Preferences.folderSyncBusy
                        onClicked: Preferences.syncFoldersNow()
                    }
                    Button {
                        variant: "tonal"
                        size: "sm"
                        iconPath: Icons.plus
                        text: qsTr("Add folder")
                        // For the phone selected in the app: a rule needs one.
                        readonly property string phoneId: DeviceList.count > 0
                            ? DeviceList.deviceIdAt(Math.min(Math.max(0, AppController.currentDevice), DeviceList.count - 1)) || ""
                            : ""
                        enabled: phoneId.length > 0
                        onClicked: section.folderRequested(phoneId)
                    }
                }
            }
            Repeater {
                model: { try { return JSON.parse(Preferences.folderSyncRulesJson || "[]") } catch (e) { return [] } }
                delegate: Column {
                    id: syncRuleDelegate
                    required property var modelData
                    width: parent.width
                    SettingRow {
                        width: parent.width
                        iconPath: Icons.folder
                        title: syncRuleDelegate.modelData.phoneFolder + (syncRuleDelegate.modelData.mode === "two_way" ? " ⇄ " : syncRuleDelegate.modelData.mode === "one_way_pc_to_phone" ? " ← " : " → ") + syncRuleDelegate.modelData.pcFolder
                        description: syncRuleDelegate.modelData.mode === "two_way" && syncRuleDelegate.modelData.removeDeleted ? qsTr("Two-way sync · conflict copies kept · deletions go across")
                            : syncRuleDelegate.modelData.mode === "two_way" ? qsTr("Two-way sync · conflict copies kept")
                            : syncRuleDelegate.modelData.mode === "one_way_pc_to_phone" ? qsTr("One-way · PC to phone")
                            : syncRuleDelegate.modelData.removeDeleted ? qsTr("One-way · phone to PC · removes files deleted on the phone")
                            : qsTr("One-way · phone to PC")
                        Row {
                            spacing: 8
                            Button {
                                anchors.verticalCenter: parent.verticalCenter
                                variant: "text"
                                size: "sm"
                                iconPath: Icons.trash
                                text: qsTr("Remove")
                                onClicked: Preferences.removeFolderSyncRule(syncRuleDelegate.modelData.id)
                            }
                            Toggle {
                                anchors.verticalCenter: parent.verticalCenter
                                label: syncRuleDelegate.modelData.phoneFolder
                                checked: Boolean(syncRuleDelegate.modelData.enabled)
                                onToggled: (on) => Preferences.setFolderSyncRuleEnabled(syncRuleDelegate.modelData.id, on)
                            }
                        }
                    }
                }
            }
        }
    }
}
