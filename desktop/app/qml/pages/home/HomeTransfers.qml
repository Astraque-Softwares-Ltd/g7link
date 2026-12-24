// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// What's on its way to and from the phone on Home, and the latest on the
// timeline.
Column {
    id: transfers

    required property HomeDevice phone
    required property HomeText words
    required property ListModel sendQueue
    required property int sendQueueWaiting
    required property var localsendPeers

    signal localsendRequested(string deviceId)

    spacing: 2
    // ---- Waiting to send ----
    Item {
        width: parent.width
        height: 30
        visible: transfers.sendQueue.count > 0
        Txt {
            x: Theme.rowPadding
            anchors.verticalCenter: parent.verticalCenter
            role: "label"
            muted: true
            text: transfers.sendQueueWaiting > 0
                  ? qsTr("Waiting to send · %1").arg(transfers.sendQueueWaiting)
                  : qsTr("Waiting to send")
        }
        Row {
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            spacing: 2
            TextAction {
                visible: TransferList.hasFailedOrExpiredQueue
                text: qsTr("Clear")
                onClicked: TransferList.clearFinishedQueue()
            }
            TextAction {
                visible: TransferList.waitingCount > 0
                text: qsTr("Cancel all")
                onClicked: TransferList.cancelAllQueued("")
            }
        }
    }
    Repeater {
        model: transfers.sendQueue
        delegate: ActionRow {
            id: queueRow
            required property var model
            readonly property string itemStatus: queueRow.model.status || "waiting"
            readonly property bool isFailedOrExpired: itemStatus === "failed" || itemStatus === "expired"
            readonly property real totalBytes: Number(queueRow.model.totalBytes || 0)
            readonly property real progress: Number(queueRow.model.progress || 0)
            width: transfers.width
            interactive: false
            iconPath: queueRow.model.icon === "folder" ? Icons.folder
                : queueRow.model.icon === "clipboard" ? Icons.clipboard
                : queueRow.model.icon === "link" ? Icons.globe
                : queueRow.model.icon === "task" ? Icons.bolt
                : queueRow.model.icon === "camera" ? Icons.camera
                : Icons.send
            tint: isFailedOrExpired ? Theme.tintRed : Theme.tintAmber
            title: queueRow.model.title || ""
            detail: {
                const devName = (queueRow.model.deviceName && queueRow.model.deviceName.length > 0)
                    ? queueRow.model.deviceName : transfers.phone.name
                const sz = transfers.words.formatQueueSize(queueRow.totalBytes)
                if (queueRow.itemStatus === "sending") {
                    if (queueRow.totalBytes > 0) {
                        const pct = Math.round(Math.max(0, Math.min(1, queueRow.progress)) * 100)
                        return qsTr("Sending to %1 · %2%").arg(devName).arg(pct)
                    }
                    return qsTr("Sending to %1…").arg(devName)
                }
                if (queueRow.itemStatus === "failed") {
                    const reason = queueRow.model.reason || ""
                    return reason.length > 0 ? qsTr("Failed · %1").arg(reason) : qsTr("Failed")
                }
                if (queueRow.itemStatus === "expired") {
                    const reason = queueRow.model.reason || ""
                    return reason.length > 0 ? reason : qsTr("Expired")
                }
                return sz.length > 0
                    ? qsTr("Waiting for %1 · %2").arg(devName).arg(sz)
                    : qsTr("Waiting for %1").arg(devName)
            }
            IconButton {
                visible: queueRow.isFailedOrExpired
                width: 26; height: 26
                iconSize: 14
                iconPath: Icons.refresh
                label: qsTr("Retry")
                onClicked: TransferList.retryQueueItem(queueRow.model.queueId)
            }
            IconButton {
                width: 26; height: 26
                iconSize: 14
                iconPath: Icons.close
                label: queueRow.isFailedOrExpired ? qsTr("Dismiss") : qsTr("Cancel")
                onClicked: TransferList.cancelQueueItem(queueRow.model.queueId)
            }
        }
    }

    // ---- Transfers ----
    Item {
        width: parent.width
        height: 30
        visible: TransferList.count > 0
        Txt {
            x: Theme.rowPadding
            anchors.verticalCenter: parent.verticalCenter
            role: "label"
            muted: true
            text: qsTr("Transfers")
        }
        Row {
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            spacing: 2
            TextAction {
                text: qsTr("Timeline")
                onClicked: AppController.currentPage = "timeline"
            }
            TextAction {
                visible: TransferList.count > TransferList.active
                text: qsTr("Clear finished")
                onClicked: TransferList.clearFinished()
            }
        }
    }
    Repeater {
        model: TransferList
        delegate: TransferItem { width: transfers.width }
    }

    // ---- LocalSend nearby ----
    HomeLocalSend {
        width: parent.width
        visible: AppController.localsendEnabled && transfers.localsendPeers.length > 0
        peers: transfers.localsendPeers
        onSendRequested: (deviceId) => transfers.localsendRequested(deviceId)
    }

    // ---- Timeline: the latest across phones ----
    Item {
        id: timelineHeader
        width: parent.width
        height: 30
        readonly property var previewItems: {
            try {
                return AppController.timelinePreview.length > 0
                    ? JSON.parse(AppController.timelinePreview) : []
            } catch (e) {
                return []
            }
        }
        Txt {
            x: Theme.rowPadding
            anchors.verticalCenter: parent.verticalCenter
            role: "label"
            muted: true
            text: qsTr("Recent")
        }
        TextAction {
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("Timeline")
            onClicked: AppController.currentPage = "timeline"
        }
    }
    Txt {
        x: Theme.rowPadding
        height: Theme.rowHeight
        visible: timelineHeader.previewItems.length === 0
        muted: true
        text: qsTr("Nothing yet")
    }
    Repeater {
        model: timelineHeader.previewItems
        delegate: ActionRow {
            required property var modelData
            width: transfers.width
            iconPath: modelData.kind === "file" ? Icons.folder
                : modelData.kind === "clip" ? Icons.clipboard
                : modelData.kind === "link" ? Icons.globe
                : modelData.kind === "photo" ? Icons.photo
                : modelData.kind === "recording" ? Icons.mic
                : Icons.mirror
            tint: modelData.kind === "file" ? Theme.tintAmber
                : modelData.kind === "clip" ? Theme.tintLavender
                : modelData.kind === "link" ? Theme.tintBlue
                : modelData.kind === "photo" ? Theme.tintCoral
                : modelData.kind === "recording" ? Theme.tintRed
                : Theme.tintPink
            title: modelData.title || ""
            detail: modelData.subtitle || ""
            onClicked: AppController.currentPage = "timeline"
        }
    }
}
