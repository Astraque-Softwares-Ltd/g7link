// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import QtQuick.Dialogs
import app.g7link

// One phone on Home: the actions over everything, its notifications on the
// left and the phone itself on the right.
HomeDevice {
    id: home

    // Home is the page on screen.
    required property bool pageActive
    required property HomeText words
    required property ListModel sendQueue
    required property int sendQueueWaiting
    required property var localsendPeers
    // The notification opened to show its actions (by key).
    required property string selectedNotification
    required property bool sheetOpened

    signal notificationSelected(string key)
    signal appsRequested()
    signal nicknameRequested()
    signal clipboardHistoryRequested()
    signal notificationHistoryRequested()
    signal appOptionsRequested(string app, string appName)
    signal imageRequested(string url, string caption)
    signal localsendRequested(string deviceId)

    function toggleTyping() {
        if (home.typingHere) {
            Mirror.stopKeyboard()
        } else {
            Mirror.toggleKeyboard(home.deviceId)
            actionBar.focusTypeBox()
        }
    }

    // While the phone takes an answer or hang-up: what's happening, nothing to press.
    readonly property bool callPending: PhoneCall.pending !== ""
    readonly property string pendingLabel: PhoneCall.pending === "answer" ? qsTr("Answering…") : qsTr("Ending…")
    readonly property var primary: home.ringingHere && home.callPending
        ? ({ label: home.pendingLabel, keys: "", run: () => {} })
        : home.ringingHere
        ? ({ label: qsTr("Answer"), keys: "Ctrl Enter", run: () => PhoneCall.answer() })
        : ({ label: qsTr("Mirror screen"), keys: "Ctrl M", run: () => home.mirror() })
    readonly property var secondary: home.ringingHere && !home.callPending
        ? ({ label: qsTr("Decline"), keys: "Esc", run: () => PhoneCall.end() })
        : null
    readonly property var actionList: {
        const list = []
        if (home.callHere && PhoneCall.ringing) {
            list.push({ label: PhoneCall.pending === "answer" ? qsTr("Answering…") : qsTr("Answer"),
                        icon: Icons.call, tint: Theme.tintTeal, keys: "Ctrl Enter",
                        enabled: !home.callPending, run: () => PhoneCall.answer() })
            list.push({ label: PhoneCall.pending === "end" ? qsTr("Ending…") : qsTr("Decline"),
                        icon: Icons.callEnd, tint: Theme.tintRed, keys: "Esc",
                        enabled: !home.callPending, run: () => PhoneCall.end() })
        } else if (home.callHere && PhoneCall.canEnd) {
            list.push({ label: PhoneCall.pending === "end" ? qsTr("Ending…") : qsTr("End call"),
                        icon: Icons.callEnd, tint: Theme.tintRed,
                        enabled: !home.callPending, run: () => PhoneCall.end() })
        }
        list.push(
            { label: qsTr("Mirror screen"), icon: Icons.mirror, tint: Theme.tintLavender, keys: "Ctrl M",
              enabled: home.usable("mirroring.view"), run: () => home.mirror() },
            { label: qsTr("Open an app in a window"), icon: Icons.apps, tint: Theme.tintPink,
              enabled: home.feature("mirroring.app_windows").state === "available",
              run: () => home.appsRequested() },
            { label: qsTr("Send files"), icon: Icons.send, tint: Theme.tintAmber,
              enabled: home.usable("files.send", true), run: () => filePicker.open() },
            { label: qsTr("Send a folder"), icon: Icons.folder, tint: Theme.tintAmber,
              enabled: home.usable("files.send", true), run: () => folderPicker.open() },
            { label: qsTr("Send a file to open on arrival"), icon: Icons.openExternal, tint: Theme.tintAmber,
              enabled: home.usable("files.send", true), run: () => handoffFilePicker.open() },
            { label: qsTr("Send clipboard"), icon: Icons.clipboard, tint: Theme.tintCoral,
              enabled: home.usable("clipboard.pc_to_phone", true), run: () => AppController.sendClipboard(home.deviceId) },
            { label: qsTr("Clipboard history"), icon: Icons.clipboardList, tint: Theme.tintCoral,
              enabled: Preferences.clipboardHistory, run: () => home.clipboardHistoryRequested() },
            { label: qsTr("Take photo with phone"), icon: Icons.camera, tint: Theme.tintBlue,
              keys: home.words.keycap(Preferences.continuityPhotoHotkey),
              enabled: home.usable("camera.continuity", true),
              run: () => AppController.startContinuityCamera("photo") },
            AppController.continuityCameraBusy
                ? { label: qsTr("Cancel photo"), icon: Icons.close, tint: Theme.tintBlue,
                    run: () => AppController.cancelContinuityCamera() }
                : { label: qsTr("Scan document with phone"), icon: Icons.scan, tint: Theme.tintBlue,
                    keys: home.words.keycap(Preferences.continuityScanHotkey),
                    enabled: home.usable("camera.continuity", true),
                    run: () => AppController.startContinuityCamera("scan") },
            { label: home.webcamHere ? qsTr("Stop webcam") : qsTr("Phone as webcam"), icon: Icons.video,
              tint: Theme.tintCoral, checked: home.webcamHere,
              enabled: home.webcamHere || home.usable("camera.webcam", false, true), run: () => home.toggleWebcam() },
            { label: home.typingHere ? qsTr("Stop typing on phone") : qsTr("Type on phone"), icon: Icons.keyboard,
              tint: Theme.tintPink, checked: home.typingHere, enabled: home.online, run: () => home.toggleTyping() },
            { label: home.ringing ? qsTr("Stop ringing") : qsTr("Find phone"), icon: Icons.ring, tint: Theme.tintRed,
              checked: home.ringing, enabled: home.usable("device.find_phone"), run: () => home.findPhone() },
            { label: qsTr("Phone sound on this PC"), icon: Icons.music, tint: Theme.tintPink,
              checked: home.phoneSound !== "off",
              enabled: home.phoneSound !== "off" || (home.online && home.feature("mirroring.sound").state === "available"),
              run: () => MediaList.setPhoneSound(home.deviceId, home.phoneSound === "off") },
            { label: qsTr("Phone as speaker"), icon: Icons.speaker, tint: Theme.tintTeal,
              checked: Preferences.streamPcAudioToPhone,
              run: () => { Preferences.streamPcAudioToPhone = !Preferences.streamPcAudioToPhone } },
            { label: qsTr("Play on phone"), icon: Icons.video, tint: Theme.tintBlue,
              checked: MediaList.playOnPhoneState !== "off",
              enabled: MediaList.playOnPhoneState !== "off" || MediaList.canPlayOnPhone,
              run: () => MediaList.setPlayOnPhone(MediaList.playOnPhoneState === "off") },
            { label: AppController.notificationsPaused ? qsTr("Resume pop-ups") : qsTr("Pause pop-ups"),
              icon: Icons.bell, tint: Theme.tintBlue, run: () => AppController.toggleNotificationsPaused() },
            { label: qsTr("Clear all notifications"), icon: Icons.close, tint: Theme.surfaceContentVariant,
              enabled: feed.count > 0, run: () => NotificationList.dismissAll(home.deviceId) },
            { label: qsTr("Notification history"), icon: Icons.history, tint: Theme.tintBlue,
              enabled: NotificationList.historyEnabled && NotificationHistory.count > 0,
              run: () => home.notificationHistoryRequested() },
            { label: qsTr("Sync now"), icon: Icons.refresh, tint: Theme.tintTeal, run: () => AppController.syncNow() },
            { label: home.hasNickname ? qsTr("Change nickname") : qsTr("Set nickname"), icon: Icons.edit,
              tint: Theme.surfaceContentVariant,
              run: () => home.nicknameRequested() },
            { label: qsTr("Check the connection"), icon: Icons.doctor, tint: Theme.tintTeal,
              run: () => AppController.runDoctor() }
        )
        if (home.reconnect)
            list.push({ label: home.online ? qsTr("Disconnect") : qsTr("Stop reconnecting"), icon: Icons.unlink,
                        tint: Theme.surfaceContentVariant, run: () => AppController.setReconnect(home.deviceId, false) })
        else
            list.push({ label: qsTr("Reconnect"), icon: Icons.refresh, tint: Theme.tintTeal,
                        run: () => AppController.setReconnect(home.deviceId, true) })
        if (home.sendQueue.count > 0) {
            list.push({ label: qsTr("Cancel everything waiting to send"), icon: Icons.close,
                        tint: Theme.surfaceContentVariant, enabled: TransferList.waitingCount > 0,
                        run: () => TransferList.cancelAllQueued("") })
            list.push({ label: qsTr("Clear failed sends"), icon: Icons.close, tint: Theme.surfaceContentVariant,
                        enabled: TransferList.hasFailedOrExpiredQueue, run: () => TransferList.clearFinishedQueue() })
        }
        return list
    }

    // ---- Keys this screen advertises ----
    Shortcut {
        sequence: "Ctrl+M"
        enabled: home.pageActive && home.visible && home.usable("mirroring.view")
        onActivated: home.mirror()
    }
    Shortcut {
        sequences: ["Ctrl+Return", "Ctrl+Enter"]
        enabled: home.pageActive && home.visible && home.ringingHere
        onActivated: PhoneCall.answer()
    }
    Shortcut {
        sequence: "Esc"
        enabled: home.pageActive && home.visible && home.ringingHere && !side.confirmWifiOff
             && !home.sheetOpened && !actionBar.typeBoxFocused
                 // Not while typing (a reply, a search): Esc clears that.
                 && !(home.Window.activeFocusItem && home.Window.activeFocusItem.cursorVisible !== undefined)
        onActivated: PhoneCall.end()
    }

    FileDialog {
        id: filePicker
        title: qsTr("Send to %1").arg(home.name)
        fileMode: FileDialog.OpenFiles
        onAccepted: TransferList.send(home.deviceId, selectedFiles.map(url => url.toString()))
    }
    FileDialog {
        id: handoffFilePicker
        title: qsTr("Hand off & open on %1").arg(home.name)
        fileMode: FileDialog.OpenFile
        onAccepted: TransferList.sendHandoff(home.deviceId, [selectedFile.toString()])
    }
    FolderDialog {
        id: folderPicker
        title: qsTr("Send a folder to %1").arg(home.name)
        onAccepted: TransferList.send(home.deviceId, [selectedFolder.toString()])
    }
    Connections {
        target: AppController
        enabled: home.visible
        function onFilePickerRequested() {
            filePicker.open()
        }
        function onHandoffFilePickerRequested() {
            handoffFilePicker.open()
        }
    }

    readonly property real sideWidth: Math.round(Math.min(Theme.columnWidth, Math.max(240, width * 0.36)))

    // The feed follows the phone on screen; Rust filters and groups it.
    Binding { target: NotificationList; property: "device"; value: home.deviceId; when: home.visible; restoreMode: Binding.RestoreNone }

    // ================= Top: the actions, always in view =================
    HomeActionBar {
        id: actionBar
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        phone: home
        words: home.words
        onSendFilesRequested: filePicker.open()
        onTypingToggled: home.toggleTyping()
    }

    // ================= Left: notifications, scrolling on their own =================
    HomeFeed {
        id: feed
        anchors.left: parent.left
        anchors.top: actionBar.bottom
        anchors.bottom: parent.bottom
        width: parent.width - home.sideWidth - 1
        phone: home
        words: home.words
        selectedNotification: home.selectedNotification
        onNotificationSelected: (key) => home.notificationSelected(key)
        onHistoryRequested: home.notificationHistoryRequested()
        onAppOptionsRequested: (app, appName) => home.appOptionsRequested(app, appName)
        onImageRequested: (url, caption) => home.imageRequested(url, caption)
    }

    Rectangle {
        x: feed.width
        anchors.top: actionBar.bottom
        anchors.bottom: parent.bottom
        width: 1
        color: Theme.line
    }

    // ================= Right: the phone =================
    HomeSide {
        id: side
        anchors.right: parent.right
        anchors.top: actionBar.bottom
        anchors.bottom: parent.bottom
        width: home.sideWidth
        phone: home
        pageActive: home.pageActive
        words: home.words
        sendQueue: home.sendQueue
        sendQueueWaiting: home.sendQueueWaiting
        localsendPeers: home.localsendPeers
        onNicknameRequested: home.nicknameRequested()
        onLocalsendRequested: (deviceId) => home.localsendRequested(deviceId)
    }
}
