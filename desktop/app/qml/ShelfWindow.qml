// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import app.g7link

// Slide-out edge panel ("The Shelf"): the latest photo and screenshot, the
// clipboard, recent received files, and a drop zone. Dragging
// anything into the panel sends it to the connected phone; dragging any card
// out starts a native OS drag so it can be dropped into Explorer, browsers,
// or editors. Styled with WS_EX_NOACTIVATE so it never steals focus from the
// active application, and only instantiated while AppController.shelfOpen is
// true so nothing runs while hidden.
Window {
    id: shelfWin

    title: qsTr("G7 Link Shelf")
    flags: Qt.Tool | Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.WindowDoesNotAcceptFocus
    color: "transparent"
    visible: true

    readonly property int availW: Screen.desktopAvailableWidth > 0 ? Screen.desktopAvailableWidth : 1920
    readonly property int availH: Screen.desktopAvailableHeight > 0 ? Screen.desktopAvailableHeight : 1080

    // The work area (the screen minus the taskbar, wherever the taskbar is). Qt only knows
    // its size, so the app reports the position; refreshed when the work area changes.
    property var workArea: AppController.workArea()
    readonly property int workAreaKey: Screen.desktopAvailableWidth * 100000 + Screen.desktopAvailableHeight
    onWorkAreaKeyChanged: workArea = AppController.workArea()
    readonly property real dpr: Screen.devicePixelRatio > 0 ? Screen.devicePixelRatio : 1
    readonly property real areaX: workArea && workArea.width ? workArea.x / dpr : Screen.virtualX
    readonly property real areaY: workArea && workArea.height ? workArea.y / dpr : Screen.virtualY
    readonly property real areaW: workArea && workArea.width ? workArea.width / dpr : availW
    readonly property real areaH: workArea && workArea.height ? workArea.height / dpr : availH

    width: 380
    height: Math.min(640, Math.max(420, availH - 48))
    x: areaX + areaW - width - 12
    y: areaY + Math.round((areaH - height) / 2)

    property bool justDropped: false
    property bool undoPending: false
    property bool undoCancelled: false
    property var pendingUrls: []
    property string pendingText: ""
    property string pendingLabel: ""
    /// An image clip waiting out the undo; it's sent from clipboard history.
    property string pendingClipId: ""
    property real undoProgress: 0.0
    property double undoStartedAt: 0

    readonly property string targetPhoneName: shelfData.hasDevice && shelfData.deviceName.length > 0
        ? shelfData.deviceName
        : qsTr("phone")

    function queueSendToPhone(urls, text, label, clipId) {
        const cleanUrls = urls ? urls : []
        const cleanText = text ? String(text) : ""
        const cleanClip = clipId ? String(clipId) : ""
        if (cleanUrls.length === 0 && cleanText.trim().length === 0 && cleanClip.length === 0)
            return
        if (!shelfData.hasDevice) {
            // Nothing to send to: the app says no phone is paired yet.
            AppController.dropToShelf(cleanUrls, cleanText)
            return
        }
        if (undoPending) {
            commitPendingSend()
        }
        pendingUrls = cleanUrls
        pendingText = cleanText
        pendingLabel = label ? String(label) : ""
        pendingClipId = cleanClip
        undoCancelled = false
        justDropped = false
        undoPending = true
        undoProgress = 1.0
        undoStartedAt = Date.now()
        if (Theme.reduceMotion) {
            undoStepTimer.restart()
        } else {
            undoProgressAnim.restart()
        }
        undoSendTimer.restart()
    }

    function commitPendingSend() {
        if (!undoPending)
            return
        undoSendTimer.stop()
        undoProgressAnim.stop()
        undoStepTimer.stop()
        const urls = pendingUrls
        const text = pendingText
        const clipId = pendingClipId
        undoPending = false
        pendingUrls = []
        pendingText = ""
        pendingLabel = ""
        pendingClipId = ""
        undoProgress = 0.0
        if (clipId.length > 0) {
            AppController.sendClipboardHistory(shelfData.deviceId, clipId)
            justDropped = true
            dropConfirmTimer.restart()
        } else if (urls.length > 0 || text.trim().length > 0) {
            AppController.dropToShelf(urls, text)
            justDropped = true
            dropConfirmTimer.restart()
        }
    }

    function cancelPendingSend() {
        if (!undoPending)
            return
        undoSendTimer.stop()
        undoProgressAnim.stop()
        undoStepTimer.stop()
        undoPending = false
        pendingUrls = []
        pendingText = ""
        pendingLabel = ""
        pendingClipId = ""
        undoProgress = 0.0
        justDropped = false
        undoCancelled = true
        dropConfirmTimer.restart()
    }

    readonly property var shelfData: {
        if (!AppController.shelfItems || AppController.shelfItems === "") {
            return ({
                hasDevice: false,
                deviceName: "",
                latestPhoto: null,
                latestScreenshot: null,
                currentClip: null,
                recentFiles: []
            })
        }
        try {
            return JSON.parse(AppController.shelfItems)
        } catch (e) {
            return ({
                hasDevice: false,
                deviceName: "",
                latestPhoto: null,
                latestScreenshot: null,
                currentClip: null,
                recentFiles: []
            })
        }
    }

    Component.onCompleted: {
        Qt.callLater(() => AppController.styleShelfWindow())
        if (!Theme.reduceMotion) {
            slideAnim.restart()
        }
    }

    onVisibleChanged: {
        if (visible) {
            Qt.callLater(() => AppController.styleShelfWindow())
        } else if (undoPending) {
            commitPendingSend()
        }
    }

    // No keyboard shortcuts: the window never takes focus
    // (WindowDoesNotAcceptFocus), so window shortcuts could never fire, and
    // app-wide ones would take Ctrl+Z from the app you're working in.

    Timer {
        id: undoSendTimer
        interval: 3000
        repeat: false
        onTriggered: shelfWin.commitPendingSend()
    }

    NumberAnimation {
        id: undoProgressAnim
        target: shelfWin
        property: "undoProgress"
        from: 1.0
        to: 0.0
        duration: 3000
        easing.type: Easing.Linear
    }

    Timer {
        id: undoStepTimer
        interval: 250
        repeat: true
        onTriggered: shelfWin.undoProgress = Math.max(0, 1 - (Date.now() - shelfWin.undoStartedAt) / undoSendTimer.interval)
    }

    Timer {
        id: dropConfirmTimer
        interval: 1800
        onTriggered: {
            shelfWin.justDropped = false
            shelfWin.undoCancelled = false
        }
    }

    Item {
        id: rootItem
        anchors.fill: parent

        transform: Translate {
            id: slideTransform
            x: 0
        }

        NumberAnimation {
            id: slideAnim
            target: slideTransform
            property: "x"
            from: 24
            to: 0
            duration: Theme.smallIn
            easing.type: Easing.BezierSpline
            easing.bezierCurve: Theme.easeEnter
        }

        Rectangle {
            id: panel
            anchors.fill: parent
            radius: Theme.radiusXl
            color: Theme.surface
            border.width: 1
            border.color: shelfDropArea.containsDrag ? Theme.accent : Theme.line

            Behavior on border.color {
                enabled: !Theme.reduceMotion
                ColorAnimation { duration: Theme.fadeFast }
            }

            // Whole-window drop target so dropping anywhere on the Shelf queues a send with 3s Undo.
            DropArea {
                id: shelfDropArea
                anchors.fill: parent
                onDropped: (drop) => {
                    const urls = []
                    if (drop.urls) {
                        for (let i = 0; i < drop.urls.length; i++) {
                            urls.push(drop.urls[i].toString())
                        }
                    }
                    const text = drop.text ? String(drop.text) : ""
                    if (urls.length > 0 || text.trim().length > 0) {
                        shelfWin.queueSendToPhone(urls, text, "")
                    }
                    drop.acceptProposedAction()
                }
            }

            // ---- Header: Shelf, the phone, its key ----
            Item {
                id: header
                width: parent.width
                height: 44

                // Wayland ignores where we ask to put the window, so let it be dragged.
                DragHandler {
                    target: null
                    enabled: Qt.platform.pluginName === "wayland"
                    onActiveChanged: if (active) shelfWin.startSystemMove()
                }

                Row {
                    x: 14
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 8
                    Txt {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Shelf")
                        weight: 500
                    }
                    Txt {
                        anchors.verticalCenter: parent.verticalCenter
                        text: shelfWin.shelfData.hasDevice ? shelfWin.shelfData.deviceName : qsTr("No phone connected")
                        role: "bodySmall"
                        muted: true
                    }
                }

                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 2

                    Keycap {
                        anchors.verticalCenter: parent.verticalCenter
                        keys: (Preferences.shelfHotkey || "").split("+").join(" ")
                    }
                    Item { width: 4; height: 1 }
                    IconButton {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 26; height: 26
                        iconSize: 15
                        iconPath: Icons.refresh
                        label: qsTr("Refresh")
                        onClicked: AppController.refreshShelf()
                    }
                    IconButton {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 26; height: 26
                        iconSize: 15
                        iconPath: Icons.close
                        label: qsTr("Close")
                        onClicked: AppController.closeShelf()
                    }
                }

                Rectangle {
                    anchors.bottom: parent.bottom
                    width: parent.width
                    height: 1
                    color: Theme.line
                }
            }

            // ---- Photos, the clipboard and received files ----
            Flickable {
                id: contentFlick
                anchors.top: header.bottom
                anchors.bottom: dropZone.top
                anchors.bottomMargin: 10
                width: parent.width
                contentWidth: width
                contentHeight: cardsColumn.implicitHeight + 12
                clip: true
                boundsBehavior: Flickable.StopAtBounds

                Column {
                    id: cardsColumn
                    x: 14
                    y: 12
                    width: parent.width - 28
                    spacing: 8

                    // ---- Latest photo and latest screenshot ----
                    Row {
                        width: parent.width
                        spacing: 8

                        Repeater {
                            model: [
                                {
                                    slotKind: "photo",
                                    title: qsTr("Latest photo"),
                                    emptyText: qsTr("None yet"),
                                    icon: Icons.photo,
                                    tint: Theme.tintCoral,
                                    item: shelfWin.shelfData.latestPhoto
                                },
                                {
                                    slotKind: "screenshot",
                                    title: qsTr("Latest screenshot"),
                                    emptyText: qsTr("None yet"),
                                    icon: Icons.screenshot,
                                    tint: Theme.tintBlue,
                                    item: shelfWin.shelfData.latestScreenshot
                                }
                            ]

                            delegate: ShelfMediaCard {
                                width: Math.floor((cardsColumn.width - 8) / 2)
                                onSendRequested: (urls, text, label) => shelfWin.queueSendToPhone(urls, text, label)
                            }
                        }
                    }

                    // ---- Clipboard ----
                    Txt {
                        width: parent.width
                        height: 26
                        verticalAlignment: Text.AlignBottom
                        text: qsTr("Clipboard")
                        role: "label"
                        muted: true
                    }
                    ShelfClipCard {
                        width: parent.width
                        clipData: shelfWin.shelfData.currentClip
                        onSendRequested: (urls, text, label, clipId) => shelfWin.queueSendToPhone(urls, text, label, clipId)
                    }

                    // ---- Received files ----
                    Txt {
                        width: parent.width
                        height: 26
                        verticalAlignment: Text.AlignBottom
                        text: qsTr("Received")
                        role: "label"
                        muted: true
                    }
                    Rectangle {
                        width: parent.width
                        height: Theme.rowHeight
                        radius: Theme.rowRadius
                        color: Theme.raised
                        visible: (shelfWin.shelfData.recentFiles || []).length === 0
                        Txt {
                            x: 10
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTr("Nothing yet")
                            role: "bodySmall"
                            muted: true
                        }
                    }
                    Repeater {
                        model: shelfWin.shelfData.recentFiles || []

                        delegate: ShelfFileRow {
                            width: cardsColumn.width
                            onSendRequested: (urls, text, label) => shelfWin.queueSendToPhone(urls, text, label)
                        }
                    }
                }

                TouchpadGlide { view: contentFlick }
            }

            ShelfDropZone {
                id: dropZone
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: 14
                containsDrag: shelfDropArea.containsDrag
                online: !!shelfWin.shelfData.online
                targetPhoneName: shelfWin.targetPhoneName
                justDropped: shelfWin.justDropped
                undoPending: shelfWin.undoPending
                undoCancelled: shelfWin.undoCancelled
                undoProgress: shelfWin.undoProgress
                pendingLabel: shelfWin.pendingLabel
                onUndoRequested: shelfWin.cancelPendingSend()
            }
        }
    }
}
