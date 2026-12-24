// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// What this PC keeps and for how long, and clearing it.
Column {
    id: section

    signal clearRequested(string title, string detail, var action)
    signal clearEverythingRequested()

    readonly property var retentionSummary: {
        try {
            return JSON.parse(AppController.dataRetentionSummary || "{}")
        } catch (e) {
            return ({})
        }
    }

    function formatRetentionBytes(bytes) {
        const b = Number(bytes || 0)
        const locale = Qt.locale()
        if (b <= 0)
            return qsTr("%1 B").arg(0)
        if (b < 1024)
            return qsTr("%1 B").arg(b)
        if (b < 1024 * 1024)
            return qsTr("%1 KB").arg(Math.max(1, Math.round(b / 1024)))
        if (b < 1024 * 1024 * 1024)
            return qsTr("%1 MB").arg(locale.toString(b / (1024 * 1024), "f", 1))
        if (b < 1024 * 1024 * 1024 * 1024)
            return qsTr("%1 GB").arg(locale.toString(b / (1024 * 1024 * 1024), "f", 1))
        return qsTr("%1 TB").arg(locale.toString(b / (1024 * 1024 * 1024 * 1024), "f", 1))
    }

    spacing: 14

    SettingGroup {
        width: parent.width
        Column {
            width: parent.width

            SettingRow {
                width: parent.width
                iconPath: Icons.lock
                title: qsTr("Sync copied passwords")
                description: qsTr("Never kept in history")
                Toggle {
                    label: qsTr("Sync copied passwords")
                    checked: Preferences.syncPasswords
                    onToggled: (on) => Preferences.syncPasswords = on
                }
            }

            SettingRow {
                id: clipHistRow
                width: parent.width
                iconPath: Icons.clipboard
                title: qsTr("Clipboard history")
                description: {
                    const count = Number(section.retentionSummary.clipboardItems || 0)
                    const size = section.formatRetentionBytes(section.retentionSummary.clipboardBytes)
                    return qsTr("%1 clips · %2 · kept 7 days").arg(count).arg(size)
                }
                Row {
                    spacing: 8
                    Button {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: Number(section.retentionSummary.clipboardItems || 0) > 0
                        variant: "text"
                        size: "sm"
                        text: qsTr("Clear")
                        onClicked: section.clearRequested(
                            qsTr("Clear clipboard history?"),
                            qsTr("Deletes the clips kept on this PC. What's on the clipboard now stays."),
                            () => {
                                AppController.clearClipboardHistory()
                                AppController.refreshDataRetention()
                            })
                    }
                    Toggle {
                        anchors.verticalCenter: parent.verticalCenter
                        label: qsTr("Clipboard history")
                        checked: Preferences.clipboardHistory
                        onToggled: (on) => {
                            Preferences.clipboardHistory = on
                            AppController.refreshDataRetention()
                        }
                    }
                }
            }
            SettingRow {
                id: notifHistRow
                width: parent.width
                iconPath: Icons.bell
                title: qsTr("Notification history")
                description: {
                    const count = Number(section.retentionSummary.notificationHistory || 0)
                    const size = section.formatRetentionBytes(section.retentionSummary.notificationImageBytes)
                    return qsTr("%1 alerts · %2 · kept 24h").arg(count).arg(size)
                }
                Row {
                    spacing: 8
                    Button {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: Number(section.retentionSummary.notificationHistory || 0) > 0
                                 || Number(section.retentionSummary.notificationImageBytes || 0) > 0
                        variant: "text"
                        size: "sm"
                        text: qsTr("Clear")
                        onClicked: section.clearRequested(
                            qsTr("Clear notification history?"),
                            qsTr("Deletes the notifications kept after they went away. Ones still showing stay."),
                            () => AppController.clearNotificationHistory())
                    }
                    Toggle {
                        anchors.verticalCenter: parent.verticalCenter
                        label: qsTr("Notification history")
                        checked: NotificationList.historyEnabled
                        onToggled: (on) => {
                            NotificationList.setHistoryEnabled(on)
                            AppController.refreshDataRetention()
                        }
                    }
                }
            }

            SettingRow {
                width: parent.width
                stackBelow: true
                iconPath: Icons.history
                title: qsTr("Cross-device timeline")
                description: {
                    const count = Number(section.retentionSummary.timelineItems || 0)
                    return count === 1
                        ? qsTr("1 item stored (max 5,000).")
                        : qsTr("%1 items stored (max 5,000).").arg(count)
                }
                Row {
                    spacing: 8
                    Button {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: Number(section.retentionSummary.timelineItems || 0) > 0
                        variant: "text"
                        size: "sm"
                        text: qsTr("Clear")
                        onClicked: section.clearRequested(
                            qsTr("Clear the Timeline?"),
                            qsTr("Deletes the Timeline's entries on this PC. Files stay where they were saved."),
                            () => {
                                TimelineModel.clearAll()
                                AppController.refreshDataRetention()
                            })
                    }
                    Button {
                        anchors.verticalCenter: parent.verticalCenter
                        variant: "text"
                        size: "sm"
                        text: qsTr("Open")
                        onClicked: AppController.currentPage = "timeline"
                    }
                    Segmented {
                        anchors.verticalCenter: parent.verticalCenter
                        options: [
                            { value: "30", label: qsTr("30d") },
                            { value: "90", label: qsTr("90d") },
                            { value: "365", label: qsTr("1y") },
                            { value: "0", label: qsTr("All") }
                        ]
                        value: String(Preferences.timelineRetentionDays)
                        onPicked: (value) => {
                            Preferences.timelineRetentionDays = Number(value)
                            AppController.refreshDataRetention()
                        }
                    }
                }
            }
            SettingRow {
                width: parent.width
                iconPath: Icons.messages
                title: qsTr("Cached messages")
                description: {
                    const chatThreads = Number(section.retentionSummary.chatThreads || 0)
                    const smsThreads = Number(section.retentionSummary.cachedSmsThreads || 0)
                    const convs = chatThreads + smsThreads
                    const totalMsgs = Number(section.retentionSummary.chatMessages || 0)
                                      + Number(section.retentionSummary.cachedSmsMessages || 0)
                    const size = section.formatRetentionBytes(section.retentionSummary.messageAttachmentBytes)
                    const convPart = convs === 1 ? qsTr("1 chat") : qsTr("%1 chats").arg(convs)
                    const msgPart = totalMsgs === 1 ? qsTr("1 message") : qsTr("%1 messages").arg(totalMsgs)
                    return qsTr("%1 · %2 · %3 · kept 90 days")
                        .arg(convPart)
                        .arg(msgPart)
                        .arg(size)
                }
                Button {
                    variant: "text"
                    size: "sm"
                    visible: Number(section.retentionSummary.chatThreads || 0) > 0
                             || Number(section.retentionSummary.cachedSmsThreads || 0) > 0
                             || Number(section.retentionSummary.chatMessages || 0) > 0
                             || Number(section.retentionSummary.cachedSmsMessages || 0) > 0
                             || Number(section.retentionSummary.messageAttachmentBytes || 0) > 0
                    text: qsTr("Clear")
                    onClicked: AppController.clearMessageCache()
                }
            }
            SettingRow {
                id: photoCacheRow
                width: parent.width
                iconPath: Icons.photo
                title: qsTr("Photo thumbnails")
                description: {
                    const files = Number(section.retentionSummary.photoThumbFiles || 0)
                    const size = section.formatRetentionBytes(section.retentionSummary.photoThumbBytes)
                    return qsTr("%1 cached · %2 · kept 30 days").arg(files).arg(size)
                }
                Button {
                    variant: "text"
                    size: "sm"
                    visible: Number(section.retentionSummary.photoThumbFiles || 0) > 0
                    text: qsTr("Clear")
                    onClicked: AppController.clearPhotoThumbnails()
                }
            }
            SettingRow {
                id: transferHistRow
                width: parent.width
                iconPath: Icons.send
                title: qsTr("Transfer history")
                description: {
                    const records = Number(section.retentionSummary.receivedFileRecords || 0)
                    return qsTr("%1 records · kept with timeline").arg(records)
                }
                Button {
                    variant: "text"
                    size: "sm"
                    visible: Number(section.retentionSummary.receivedFileRecords || 0) > 0
                    text: qsTr("Clear")
                    onClicked: section.clearRequested(
                        qsTr("Clear transfer history?"),
                        qsTr("Deletes the list of past transfers. The files stay where they were saved."),
                        () => AppController.clearReceivedFileHistory())
                }
            }

            SettingRow {
                width: parent.width
                iconPath: Icons.trash
                title: qsTr("Clear all history and caches")
                description: qsTr("Keeps phones and settings")
                Button {
                    variant: "outline"
                    size: "sm"
                    iconPath: Icons.trash
                    text: qsTr("Clear everything…")
                    onClicked: section.clearEverythingRequested()
                }
            }
        }
    }
}
