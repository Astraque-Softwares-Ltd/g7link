// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQml
import QtQml.Models
import app.g7link

// Application root. The main window exists only while it's open: closing it
// destroys it (freeing its GPU resources) and G7 Link keeps running in
// the tray. A tray click, a second launch or a ringing request reopens it.
QtObject {
    id: app

    readonly property var mainWindow: mainLoader.item
    readonly property Loader mainLoader: Loader {
        active: false
        source: "qrc:/qt/qml/app/g7link/qml/MainWindow.qml"
        onLoaded: {
            item.closeRequested.connect(app.onMainClosed)
            item.restoreAndBringToFront()
        }
    }
    // The desktop may ask about the shortcuts: once the window is in use, as
    // one that is only just coming up would cover the question.
    property bool shortcutsOffered: false
    readonly property Timer shortcutsTimer: Timer {
        interval: 800
        running: !app.shortcutsOffered && app.mainWindow !== null && app.mainWindow.active
        onTriggered: {
            app.shortcutsOffered = true
            Preferences.offerShortcuts()
        }
    }
    readonly property Loader laserLoader: Loader {
        active: AppController.laserActive
        source: active ? "qrc:/qt/qml/app/g7link/qml/LaserOverlay.qml" : ""
    }
    property var islandWindow: null
    readonly property Component islandWindowComponent: Component {
        IslandWindow {}
    }

    function syncIslandWindow() {
        if (Preferences.g7Island) {
            if (!app.islandWindow) {
                const w = islandWindowComponent.createObject(app)
                if (w) {
                    app.islandWindow = w
                } else {
                    console.warn("IslandWindow createObject failed:", islandWindowComponent.errorString())
                }
            }
        } else {
            if (app.islandWindow) {
                app.islandWindow.destroy()
                app.islandWindow = null
            }
        }
    }

    property var shelfWindow: null
    readonly property Component shelfWindowComponent: Component {
        ShelfWindow {}
    }

    function syncShelfWindow() {
        if (AppController.shelfOpen) {
            trayTrimTimer.stop()
            if (!app.shelfWindow) {
                const w = shelfWindowComponent.createObject(app)
                if (w) {
                    app.shelfWindow = w
                } else {
                    console.warn("ShelfWindow createObject failed:", shelfWindowComponent.errorString())
                }
            }
        } else {
            if (app.shelfWindow) {
                app.shelfWindow.destroy()
                app.shelfWindow = null
            }
            if (!app.mainWindow && Object.keys(app.openMirrors).length === 0)
                trayTrimTimer.restart()
        }
    }

    // A window for each phone screen or app being mirrored. Keyed by
    // `mirrorKey`, so a window lives as long as its mirroring.
    property var openMirrors: ({})
    readonly property Component mirrorWindowComponent: Component {
        MirrorWindow {}
    }

    function syncMirrorWindows() {
        let keys = []
        try {
            // An app an agent uses shows beside its chat, until the user asks for a window.
            keys = JSON.parse(Mirror.windows).filter(w => !w.agent || w.floating).map(w => w.key)
        } catch (e) {}
        const current = app.openMirrors
        for (const k of Object.keys(current)) {
            if (keys.indexOf(k) < 0) {
                if (current[k])
                    current[k].destroy()
                delete current[k]
            }
        }
        for (const key of keys) {
            if (!current[key]) {
                const w = mirrorWindowComponent.createObject(app, { mirrorKey: key })
                if (w) {
                    current[key] = w
                } else {
                    console.warn("MirrorWindow createObject failed:", mirrorWindowComponent.errorString())
                }
            }
        }
        if (!app.mainWindow && Object.keys(current).length === 0 && !AppController.shelfOpen)
            trayTrimTimer.restart()
    }
    readonly property bool startMinimized: Qt.application.arguments.indexOf("--minimized") >= 0
        || Qt.application.arguments.indexOf("--send-to") >= 0
        || Qt.application.arguments.indexOf("record-screen") >= 0
        || Qt.application.arguments.indexOf("record-toggle") >= 0
        || Qt.application.arguments.indexOf("screen-recordings") >= 0

    // The screen recorder: its window comes when it's asked for, and is gone
    // while anything is recorded, so it's never in the video.
    property bool recorderWanted: false
    readonly property Loader recorderLoader: Loader {
        active: app.recorderWanted && !["choosing", "countdown", "recording"].includes(Recorder.phase)
        source: active ? "qrc:/qt/qml/app/g7link/qml/RecorderWindow.qml" : ""
        onLoaded: item.closed.connect(() => { app.recorderWanted = false })
    }
    // What to record, on a picture of the screen.
    readonly property Loader recorderPicker: Loader {
        active: Recorder.question.length > 0
        source: active ? "qrc:/qt/qml/app/g7link/qml/RecorderPicker.qml" : ""
    }
    readonly property Loader recorderCountdown: Loader {
        active: Recorder.phase === "countdown"
        source: active ? "qrc:/qt/qml/app/g7link/qml/RecorderCountdown.qml" : ""
    }
    // Controls that stay, at the edge of the screen. Where a desktop has no
    // place for them there's a window, if that can't get into the video.
    readonly property bool recorderControls: Recorder.barWanted && Recorder.pen.length === 0
        && (Recorder.phase === "recording" || (Recorder.phase === "paused" && !app.recorderWanted))
    readonly property Loader recorderFloat: Loader {
        active: app.recorderControls
        sourceComponent: RecorderFloat {}
    }
    readonly property Loader recorderBar: Loader {
        active: app.recorderControls && Recorder.barMissing && Recorder.apart
        source: active ? "qrc:/qt/qml/app/g7link/qml/RecorderBar.qml" : ""
    }
    readonly property Loader recorderPen: Loader {
        active: Recorder.pen.length > 0
        source: active ? "qrc:/qt/qml/app/g7link/qml/RecorderPen.qml" : ""
    }
    readonly property Loader recorderNotes: Loader {
        active: Recorder.notesOpen
        source: active ? "qrc:/qt/qml/app/g7link/qml/RecorderNotes.qml" : ""
    }
    readonly property Connections recorder: Connections {
        target: Recorder
        function onAskedChanged() {
            // One that only opens now comes to the front by itself.
            const open = app.recorderPicker.item || app.recorderLoader.item
            app.recorderWanted = true
            if (open)
                open.bringToFront()
        }
        // Its shortcut: the window comes, and the same keys close it.
        function onCalledChanged() {
            const open = app.recorderPicker.item || app.recorderLoader.item
            if (open && open.active)
                open.close()
            else
                Recorder.open()
        }
        function onPhaseChanged() {
            // What it was opened for is over once the recording runs, which
            // has no pictures until its windows are closed.
            if (Recorder.phase === "recording") {
                app.recorderWanted = false
                Qt.callLater(() => Recorder.clear())
            }
        }
    }

    // The recordings that were made.
    property bool recordingsWanted: false
    readonly property Loader recordingsLoader: Loader {
        active: app.recordingsWanted
        source: active ? "qrc:/qt/qml/app/g7link/qml/RecordingsWindow.qml" : ""
        onLoaded: item.closed.connect(() => { app.recordingsWanted = false })
    }
    readonly property Connections recordings: Connections {
        target: Takes
        function onAskedChanged() {
            const open = app.recordingsLoader.item
            app.recordingsWanted = true
            if (open)
                open.bringUp()
        }
    }

    readonly property Timer trayTrimTimer: Timer {
        interval: 350
        onTriggered: {
            if (!app.mainWindow && Object.keys(app.openMirrors).length === 0 && !AppController.shelfOpen) {
                gc()
                AppController.trimWorkingSet()
            }
        }
    }

    function showMain() {
        trayTrimTimer.stop()
        if (!mainLoader.active || !mainLoader.item) {
            mainLoader.active = false
            mainLoader.active = true
        } else {
            mainLoader.item.bringToFront()
        }
    }

    function onMainClosed() {
        if (mainLoader.active && mainLoader.item)
            mainLoader.item.saveWindowState()
        if (!Preferences.closeToTray) {
            Qt.quit()
            return
        }
        // Unload after the close event has finished.
        Qt.callLater(() => {
            if (mainLoader.item)
                mainLoader.item.releaseAndTeardown()
            mainLoader.active = false
            trayTrimTimer.restart()
        })
    }

    Component.onCompleted: {
        Mirror.windowsChanged.connect(app.syncMirrorWindows)
        AppController.shelfOpenChanged.connect(app.syncShelfWindow)
        Preferences.g7IslandChanged.connect(app.syncIslandWindow)
        app.syncMirrorWindows()
        app.syncShelfWindow()
        app.syncIslandWindow()
        app.recorderWanted = Recorder.asked > 0 || Recorder.called > 0
        app.recordingsWanted = Takes.asked > 0
        if (!startMinimized)
            showMain()
        else
            trayTrimTimer.restart()
    }

    // Qt follows the system color scheme unless told otherwise; the window
    // must follow the app's theme instead.
    readonly property Binding colorScheme: Binding {
        target: Qt.styleHints
        property: "colorScheme"
        value: Theme.dark ? Qt.ColorScheme.Dark : Qt.ColorScheme.Light
    }

    // A phone to pair with a code: its pop-up opens in the main window, which
    // comes forward. When a full-screen window may be in front ("quiet"), an
    // open one only asks for attention.
    readonly property var adbPairing: {
        try { return JSON.parse(Mirror.adbPairing) || ({}) } catch (e) { return ({}) }
    }
    readonly property string adbPairingDevice: adbPairing.device || ""
    onAdbPairingDeviceChanged: {
        if (adbPairingDevice.length === 0)
            return
        if (!adbPairing.quiet || !app.mainWindow)
            app.showMain()
        if (app.mainWindow)
            app.mainWindow.flash()
    }

    readonly property Connections controller: Connections {
        target: AppController
        function onActivateRequested() { app.showMain() }
        function onQuitRequested() {
            if (mainLoader.active && mainLoader.item)
                mainLoader.item.saveWindowState()
            Qt.quit()
        }
        function onRingingFromChanged() {
            if (AppController.ringingFrom.length > 0) {
                app.showMain()
                if (app.mainWindow)
                    app.mainWindow.flash()
            }
        }
        function onRemotePromptDeviceIdChanged() {
            if (AppController.remotePromptDeviceId.length > 0) {
                app.showMain()
                if (app.mainWindow)
                    app.mainWindow.flash()
            }
        }
        function onAgentsPromptDeviceIdChanged() {
            if (AppController.agentsPromptDeviceId.length > 0) {
                app.showMain()
                if (app.mainWindow)
                    app.mainWindow.flash()
            }
        }
        function onBlePromptDeviceIdChanged() {
            if (AppController.blePromptDeviceId.length > 0) {
                app.showMain()
                if (app.mainWindow)
                    app.mainWindow.flash()
            }
        }
        function onShelfOpenChanged() {
            app.syncShelfWindow()
        }
    }
}
