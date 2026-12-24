// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import QtQuick.Dialogs
import app.g7link

// Home: the phone's notifications and what you can do with it on the left;
// on the right the phone itself: link, battery, controls, what's playing,
// and a call while one rings. Every action is also in Actions (Ctrl B).
Item {
    id: page
    property bool active: true
    property int current: AppController.currentDevice
    Connections {
        target: AppController
        function onCurrentDeviceChanged() {
            if (page.current !== AppController.currentDevice)
                page.current = AppController.currentDevice
        }
    }
    // The device shown, for dropped files.
    property string currentDeviceId
    property string currentDeviceName
    property bool currentCanReceive: false
    signal pairRequested

    // ---- The footer and Actions (Ctrl B) ----
    // The phone on screen fills these in (DeviceHome).
    property var phonePrimary: null
    property var phoneSecondary: null
    property var phoneActions: []
    readonly property string footerLabel: ""
    readonly property var primaryAction: DeviceList.count > 0
        ? phonePrimary
        : ({ label: qsTr("Pair a phone"), keys: "", run: () => page.pairRequested() })
    readonly property var secondaryAction: DeviceList.count > 0 ? phoneSecondary : null
    readonly property var screenActions: (DeviceList.count > 0 ? phoneActions : []).concat([
        { label: qsTr("Pair a phone"), icon: Icons.plus, tint: Theme.accent, run: () => page.pairRequested() },
        { label: qsTr("Features guide"), icon: Icons.book, tint: Theme.tintBlue,
          run: () => { AppController.currentPage = "guide" } },
        { label: qsTr("Setup walkthrough"), icon: Icons.compass, tint: Theme.tintTeal,
          run: () => Preferences.restartWalkthrough() },
        { label: qsTr("Timeline"), icon: Icons.history, tint: Theme.tintLavender,
          run: () => { AppController.currentPage = "timeline" } },
        { label: qsTr("Clear finished transfers"), icon: Icons.close, tint: Theme.surfaceContentVariant,
          enabled: TransferList.count > TransferList.active, run: () => TransferList.clearFinished() },
        { label: qsTr("Refresh LocalSend"), icon: Icons.refresh, tint: Theme.surfaceContentVariant,
          enabled: AppController.localsendEnabled, run: () => AppController.refreshLocalsend() }
    ])

    // The notification opened to show its actions (by key).
    property string selectedNotification: ""

    readonly property var localsendPeers: {
        if (!AppController.localsendEnabled || !AppController.localsendPeersJson || AppController.localsendPeersJson.length === 0)
            return []
        try {
            return JSON.parse(AppController.localsendPeersJson)
        } catch (e) {
            return []
        }
    }

    // The send queue as a model that's updated in place, so its rows keep
    // their delegates as progress comes in. Items whose transfer already has
    // a row under Transfers are left out: one row per file.
    ListModel { id: sendQueueModel }
    property int sendQueueWaiting: 0

    function syncSendQueue() {
        let items = []
        try {
            items = TransferList.sendQueue && TransferList.sendQueue.length > 0
                ? JSON.parse(TransferList.sendQueue) : []
        } catch (e) {
            items = []
        }
        const rows = items
            .filter(item => !(item.status === "sending" && item.live))
            .map(item => ({
                queueId: String(item.id || ""),
                kind: String(item.kind || ""),
                icon: String(item.icon || ""),
                title: String(item.title || ""),
                status: String(item.status || "waiting"),
                reason: String(item.reason || ""),
                deviceName: String(item.deviceName || ""),
                totalBytes: Number(item.totalBytes || 0),
                progress: Number(item.progress || 0)
            }))
        const ids = rows.map(row => row.queueId)
        for (let r = sendQueueModel.count - 1; r >= 0; r--) {
            if (ids.indexOf(sendQueueModel.get(r).queueId) < 0)
                sendQueueModel.remove(r)
        }
        for (let i = 0; i < rows.length; i++) {
            let at = -1
            for (let r = i; r < sendQueueModel.count; r++) {
                if (sendQueueModel.get(r).queueId === rows[i].queueId) { at = r; break }
            }
            if (at < 0) {
                sendQueueModel.insert(i, rows[i])
            } else {
                if (at !== i) sendQueueModel.move(at, i, 1)
                sendQueueModel.set(i, rows[i])
            }
        }
        sendQueueWaiting = rows.filter(row => row.status === "waiting" || row.status === "sending").length
    }

    Connections {
        target: TransferList
        function onSendQueueChanged() { page.syncSendQueue() }
    }
    Component.onCompleted: syncSendQueue()

    FileDialog {
        id: localsendFilePicker
        property string targetDeviceId: ""
        title: qsTr("Send files via LocalSend")
        fileMode: FileDialog.OpenFiles
        onAccepted: {
            if (targetDeviceId.length > 0 && selectedFiles.length > 0)
                TransferList.send(targetDeviceId, selectedFiles.map(url => url.toString()))
        }
    }

    function pickForLocalsend(deviceId) {
            localsendFilePicker.targetDeviceId = deviceId
            localsendFilePicker.open()
    }

    visible: active
    readonly property bool resizing: Window.window && Window.window.resizing ? true : false

    onCurrentChanged: {
        if (current >= DeviceList.count) current = 0
        if (AppController.currentDevice !== current)
            AppController.currentDevice = current
    }
    onCurrentDeviceIdChanged: AppController.watchHomeSummary(visible ? currentDeviceId : "")
    onVisibleChanged: AppController.watchHomeSummary(visible ? currentDeviceId : "")
    Component.onDestruction: AppController.watchHomeSummary("")

    HomeText { id: homeText }

    // ---- No phone yet ----
    Flickable {
        id: noPhoneFlick
        anchors.fill: parent
        visible: DeviceList.count === 0
        contentHeight: noPhone.height + 32
        boundsBehavior: Flickable.StopAtBounds
        clip: true
        Column {
            id: noPhone
            x: 8
            y: 16
            width: Math.min(parent.width - 16, 720)
            spacing: 6
            Item {
                width: parent.width
                height: 40
                Txt {
                    x: Theme.rowPadding
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("No phone paired")
                    weight: 500
                }
                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.rowPadding
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 6
                    TextAction {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Features guide")
                        onClicked: AppController.currentPage = "guide"
                    }
                    TextAction {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Setup walkthrough")
                        onClicked: Preferences.restartWalkthrough()
                    }
                    Button {
                        size: "sm"
                        iconPath: Icons.plus
                        text: qsTr("Pair a phone")
                        onClicked: page.pairRequested()
                    }
                }
            }
            SectionLabel {
                width: parent.width
                visible: TransferList.count > 0
                text: qsTr("Transfers")
                actionText: TransferList.count > TransferList.active ? qsTr("Clear finished") : ""
                onActionClicked: TransferList.clearFinished()
            }
            Repeater {
                model: DeviceList.count === 0 ? TransferList : null
                delegate: TransferItem { width: noPhone.width }
            }
            HomeLocalSend {
                width: parent.width
                visible: AppController.localsendEnabled && page.localsendPeers.length > 0
                peers: page.localsendPeers
                onSendRequested: (deviceId) => page.pickForLocalsend(deviceId)
            }
        }

        TouchpadGlide { view: noPhoneFlick }
    }

    // ---- The phone on screen ----
    Repeater {
        model: DeviceList
        delegate: HomePhone {
            id: home
            required property int index
            visible: index === page.current
            width: page.width
            height: page.height
            pageActive: page.active
            words: homeText
            sendQueue: sendQueueModel
            sendQueueWaiting: page.sendQueueWaiting
            localsendPeers: page.localsendPeers
            selectedNotification: page.selectedNotification
            sheetOpened: appSheet.opened || nicknameSheet.opened || appsSheet.opened || historySheet.opened
                || clipboardSheet.opened || imagePreviewSheet.opened
            onNotificationSelected: (key) => { page.selectedNotification = key }
            onAppsRequested: appsSheet.openFor(home.deviceId, home.name)
            onNicknameRequested: nicknameSheet.openFor(home.deviceId, home.name, home.rawName)
            onClipboardHistoryRequested: clipboardSheet.openFresh()
            onNotificationHistoryRequested: historySheet.openFresh()
            onAppOptionsRequested: (app, appName) => appSheet.openFor(app, appName)
            onImageRequested: (url, caption) => imagePreviewSheet.openFor(url, caption)
            onLocalsendRequested: (deviceId) => page.pickForLocalsend(deviceId)

            // Dropped files go to the device on screen (and Messages shows it).
            // Kept while the page is hidden.
            Binding { target: page; property: "currentDeviceId"; value: home.deviceId; when: home.visible; restoreMode: Binding.RestoreNone }
            Binding { target: page; property: "currentDeviceName"; value: home.name; when: home.visible; restoreMode: Binding.RestoreNone }
            Binding {
                target: page
                property: "currentCanReceive"
                value: home.feature("files.send").state === "available"
                       || (!home.online
                           && home.feature("files.send").state !== "locked"
                           && home.feature("files.send").state !== "unsupported")
                when: home.visible
            }
            // The footer and Actions list follow the phone on screen.
            Binding { target: page; property: "phonePrimary"; value: home.primary; when: home.visible; restoreMode: Binding.RestoreNone }
            Binding { target: page; property: "phoneSecondary"; value: home.secondary; when: home.visible; restoreMode: Binding.RestoreNone }
            Binding { target: page; property: "phoneActions"; value: home.actionList; when: home.visible; restoreMode: Binding.RestoreNone }
        }
    }

    // Files dragged onto the page are sent to the device on screen.
    // Holding Shift while dropping a single document hands it off so it opens
    // with the default app upon arrival.
    DropArea {
        id: drop
        anchors.fill: parent
        enabled: page.currentCanReceive
        onEntered: (drag) => drag.accepted = drag.hasUrls
        onDropped: (drag) => {
            if (drag.hasUrls) {
                const urls = drag.urls.map(url => url.toString())
                if ((drag.modifiers & Qt.ShiftModifier) && urls.length === 1)
                    TransferList.sendHandoff(page.currentDeviceId, urls)
                else
                    TransferList.send(page.currentDeviceId, urls)
                drag.accept(Qt.CopyAction)
            }
        }
    }
    Rectangle {
        anchors.fill: parent
        anchors.margins: 8
        radius: Theme.radiusXl
        visible: opacity > 0
        opacity: drop.containsDrag ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: Theme.fadeFast } }
        color: Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.94)
        border.width: 1
        border.color: Theme.accent
        Column {
            anchors.centerIn: parent
            spacing: 8
            Icon {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 28; height: 28
                path: Icons.send
                color: Theme.tintAmber
            }
            Txt {
                anchors.horizontalCenter: parent.horizontalCenter
                weight: 500
                text: qsTr("Drop to send to %1").arg(page.currentDeviceName)
            }
            Txt {
                anchors.horizontalCenter: parent.horizontalCenter
                role: "bodySmall"
                muted: true
                text: qsTr("Shift: open a document on arrival")
            }
        }
    }

    HomeAppSheet { id: appSheet }

    HomeNicknameSheet { id: nicknameSheet }

    // A phone's apps, to open one in a window of its own.
    AppsSheet {
        id: appsSheet
    }

    HomeHistorySheet {
        id: historySheet
        pageHeight: page.height
    }

    HomeClipboardSheet {
        id: clipboardSheet
        pageHeight: page.height
        currentDeviceId: page.currentDeviceId
        words: homeText
    }

    HomeImageSheet { id: imagePreviewSheet }

    Rectangle {
        anchors.fill: parent
        anchors.margins: 6
        radius: Theme.radiusXl
        color: "transparent"
        border.width: 2
        border.color: Theme.accent
        visible: opacity > 0
        opacity: AppController.highlightTarget.startsWith("home:") ? 1.0 : 0.0
        Behavior on opacity { NumberAnimation { duration: Theme.fadeFast } }
    }
}
