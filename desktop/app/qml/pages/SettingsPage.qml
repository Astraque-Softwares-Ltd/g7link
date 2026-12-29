// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Dialogs
import app.g7link

// Settings: a list of sections (each paired phone first, then General,
// Appearance, Notifications, Camera and sound, Files and sync, Shortcuts,
// Privacy, Connection and About) and the chosen section's rows.
Item {
    id: page
    property bool active: false
    property string deviceId
    property string deviceName
    property string currentSection: "devices"
    property int selectedDeviceIndex: DeviceList.count > 0
        ? Math.min(Math.max(0, AppController.currentDevice), DeviceList.count - 1) : 0
    signal pairRequested
    signal restartWalkthroughRequested

    readonly property bool wideLayout: page.width >= 680

    readonly property var categories: [
        { id: "general", title: qsTr("General") },
        { id: "appearance", title: qsTr("Appearance") },
        { id: "notifications", title: qsTr("Notifications") },
        { id: "camera_audio", title: qsTr("Camera and sound") },
        { id: "files_sync", title: qsTr("Files and sync") },
        { id: "agents", title: qsTr("Agents") },
        { id: "shortcuts", title: qsTr("Shortcuts") },
        { id: "storage", title: qsTr("Privacy") },
        { id: "connection", title: qsTr("Connection") },
        { id: "about", title: qsTr("About") }
    ]
    readonly property string releaseUrl: "https://github.com/Astraque-Softwares-Ltd/g7link/releases/latest"
    // Matches the APK name on the GitHub release (see .github/workflows/release.yml).
    readonly property string adbCommand: "adb install -r G7Link-" + AppController.version + "-android.apk"
    readonly property string selectedDeviceId: DeviceList.count > 0 ? DeviceList.deviceIdAt(page.selectedDeviceIndex) : ""
    readonly property string selectedDeviceName: DeviceList.count > 0 ? DeviceList.deviceNameAt(page.selectedDeviceIndex) : ""

    // ---- Footer and Actions (Ctrl B) ----
    readonly property string footerLabel: qsTr("Settings · G7 Link %1").arg(AppController.version)
    readonly property var primaryAction: ({
        label: qsTr("Toggle"),
        keys: "Space",
        run: () => {
            const item = page.Window.activeFocusItem
            if (item && typeof item.toggled === "function" && item.checked !== undefined)
                item.toggled(!item.checked)
        }
    })
    readonly property var screenActions: {
        const list = []
        if (DeviceList.count > 0)
            list.push({ label: qsTr("Unpair %1").arg(page.selectedDeviceName), icon: Icons.unlink, tint: Theme.tintRed,
                        run: () => page.askUnpair(page.selectedDeviceId, page.selectedDeviceName) })
        list.push({ label: qsTr("Pair a phone"), icon: Icons.plus, tint: Theme.accent, run: () => page.pairRequested() })
        if (AppController.canUpdate)
            list.push({ label: AppController.updateInstalled ? qsTr("Relaunch to update")
                             : AppController.updateVersion.length > 0 ? qsTr("Update to %1").arg(AppController.updateVersion)
                                                                        : qsTr("Check for updates"),
                        icon: Icons.refresh, tint: Theme.tintGreen, enabled: !AppController.updateBusy,
                        run: () => AppController.updateInstalled ? AppController.updateRequested()
                             : AppController.updateVersion.length > 0 ? AppController.installUpdate()
                                                                         : AppController.checkForUpdates() })
        list.push({ label: qsTr("Connection Doctor"), icon: Icons.doctor, tint: Theme.tintBlue, run: () => AppController.runDoctor() })
        list.push({ label: qsTr("Open logs"), icon: Icons.folder, tint: Theme.tintAmber,
                    run: () => Qt.openUrlExternally(AppController.logsUrl()) })
        list.push({ label: qsTr("Sync folders now"), icon: Icons.refresh, tint: Theme.tintAmber,
                    run: () => { page.currentSection = "files_sync"; Preferences.syncFoldersNow() } })
        if (page.selectedDeviceId.length > 0)
            list.push({ label: qsTr("Add a synced folder"), icon: Icons.plus, tint: Theme.tintAmber,
                        run: () => { page.currentSection = "files_sync"; folderSyncSheet.openFor(page.selectedDeviceId) } })
        list.push({ label: qsTr("Test OBS connection"), icon: Icons.terminal, tint: Theme.tintGreen, run: () => Preferences.testObs() })
        list.push({ label: qsTr("Clear all history and caches"), icon: Icons.trash, tint: Theme.tintRed,
                    run: () => clearEverythingSheet.open() })
        list.push({ label: qsTr("Welcome screen"), icon: Icons.compass, tint: Theme.tintLavender,
                    run: () => page.restartWalkthroughRequested() })
        list.push({ label: qsTr("Features guide"), icon: Icons.book, tint: Theme.tintLavender,
                    run: () => { AppController.currentPage = "guide" } })
        list.push({ label: qsTr("Open the Android app's release page"), icon: Icons.openExternal, tint: Theme.tintAmber,
                    run: () => Qt.openUrlExternally(page.releaseUrl) })
        list.push({ label: qsTr("Copy the ADB install command"), icon: Icons.copy, tint: Theme.tintAmber,
                    run: () => AppController.copyText(page.adbCommand) })
        for (const c of page.categories) {
            const id = c.id
            list.push({ label: c.title, detail: qsTr("Section"), icon: Icons.chevronRight, tint: Theme.surfaceContentVariant,
                        run: () => { page.currentSection = id } })
        }
        return list
    }

    function askUnpair(id, name) {
        unpairSheet.deviceId = id
        unpairSheet.deviceName = name
        unpairSheet.open()
    }

    // The languages the app speaks besides the system's ({ code, name }).
    readonly property var languages: { try { return JSON.parse(Preferences.languages()) } catch (e) { return [] } }

    function syncSectionSideEffects() {
        Webcam.setPreviewVisible("settings", page.active && page.currentSection === "camera_audio"
                                 && page.Window.window !== null && page.Window.window.visible
                                 && page.Window.window.visibility !== Window.Minimized)
        if (page.active && (page.currentSection === "storage" || page.currentSection === "appearance"))
            AppController.refreshDataRetention()
    }

    onActiveChanged: syncSectionSideEffects()
    onCurrentSectionChanged: {
        contentFlickable.contentY = 0
        syncSectionSideEffects()
        if (!Theme.reduceMotion) {
            column.opacity = 0.35
            sectionTranslate.y = 5
            Qt.callLater(() => sectionAnim.restart())
        } else {
            column.opacity = 1.0
            sectionTranslate.y = 0
        }
    }
    Component.onCompleted: {
        if (active)
            syncSectionSideEffects()
    }
    Component.onDestruction: {
        Webcam.setPreviewVisible("settings", false)
    }

    Connections {
        target: page.Window.window
        function onVisibilityChanged() { page.syncSectionSideEffects() }
    }

    Connections {
        target: DeviceList
        function onCountChanged() {
            if (page.selectedDeviceIndex >= DeviceList.count)
                page.selectedDeviceIndex = Math.max(0, DeviceList.count - 1)
        }
    }

    visible: active

    // ---- Sections: each paired phone, then the rest ----
    SettingsSections {
        id: sectionList
        width: page.width >= 760 ? 200 : 168
        height: parent.height
        categories: page.categories
        currentSection: page.currentSection
        selectedDeviceIndex: page.selectedDeviceIndex
        onDevicePicked: (index) => {
            page.selectedDeviceIndex = index
            page.currentSection = "devices"
        }
        onSectionPicked: (id) => { page.currentSection = id }
    }
    Rectangle {
        x: sectionList.width
        width: 1
        height: parent.height
        color: Theme.line
    }

    // ---- The section ----
    Flickable {
        id: contentFlickable
        x: sectionList.width + 1
        width: parent.width - x
        height: parent.height
        contentHeight: column.height + 28
        boundsBehavior: Flickable.StopAtBounds
        clip: true

        Column {
            id: column
            x: 16
            y: 14
            width: Math.min(760, contentFlickable.width - 32)
            spacing: 14
            transform: Translate { id: sectionTranslate; y: 0 }

            ParallelAnimation {
                id: sectionAnim
                NumberAnimation {
                    target: column
                    property: "opacity"
                    from: 0.45
                    to: 1.0
                    duration: Theme.pageFade
                    easing.type: Easing.BezierSpline
                    easing.bezierCurve: Theme.easeEnter
                }
                NumberAnimation {
                    target: sectionTranslate
                    property: "y"
                    from: Theme.rise
                    to: 0
                    duration: Theme.largeIn
                    easing.type: Easing.BezierSpline
                    easing.bezierCurve: Theme.easeEnter
                }
            }

            // ================================================================
            // THE PHONE
            // ================================================================
            SettingsPhone {
                visible: page.currentSection === "devices"
                width: visible ? parent.width : 0
                currentSection: page.currentSection
                selectedDeviceIndex: page.selectedDeviceIndex
                onPairRequested: page.pairRequested()
                onUnpairRequested: (deviceId, deviceName) => page.askUnpair(deviceId, deviceName)
                onNetworksRequested: (deviceId, row) => {
                    hotspotSheet.deviceId = deviceId
                    hotspotSheet.row = row
                    hotspotSheet.networks = JSON.parse(AppController.wifiNetworks() || "[]")
                    hotspotSheet.open()
                }
            }

            SettingsAppearance {
                visible: page.currentSection === "appearance"
                width: visible ? parent.width : 0
            }

            SettingsGeneral {
                visible: page.currentSection === "general"
                width: visible ? parent.width : 0
                languages: page.languages
                onLanguagesRequested: languageSheet.open()
            }

            SettingsCamera {
                visible: page.currentSection === "camera_audio"
                width: visible ? parent.width : 0
                onOutputsRequested: micOutputSheet.open()
            }

            SettingsNotifications {
                visible: page.currentSection === "notifications"
                width: visible ? parent.width : 0
            }

            SettingsFiles {
                visible: page.currentSection === "files_sync"
                width: visible ? parent.width : 0
                onFolderRequested: (phoneId) => folderSyncSheet.openFor(phoneId)
            }

            // ================================================================
            // AGENTS: one row, the page has the rest
            // ================================================================
            Column {
                visible: page.currentSection === "agents"
                width: visible ? parent.width : 0
                spacing: 14

                SettingGroup {
                    SettingRow {
                        width: parent.width
                        iconPath: Icons.terminal
                        iconColor: Theme.tintAmber
                        title: qsTr("Agents has its own page now")
                        Button {
                            variant: "tonal"
                            size: "sm"
                            text: qsTr("Open Agents")
                            onClicked: AppController.currentPage = "agents"
                        }
                    }
                }
            }

            SettingsShortcuts {
                visible: page.currentSection === "shortcuts"
                width: visible ? parent.width : 0
            }

            SettingsPrivacy {
                visible: page.currentSection === "storage"
                width: visible ? parent.width : 0
                onClearRequested: (title, detail, action) => clearOneSheet.ask(title, detail, action)
                onClearEverythingRequested: clearEverythingSheet.open()
            }

            SettingsConnection {
                visible: page.currentSection === "connection"
                width: visible ? parent.width : 0
                onRelaysRequested: relaySheet.open()
                onInterfacesRequested: networkInterfaceSheet.openWithChoices()
            }

            // ================================================================
            // ABOUT
            // ================================================================
            SettingsAbout {
                visible: page.currentSection === "about"
                width: visible ? parent.width : 0
                releaseUrl: page.releaseUrl
                adbCommand: page.adbCommand
                onWelcomeRequested: page.restartWalkthroughRequested()
                onCreditsRequested: creditsSheet.open()
            }
        }

        TouchpadGlide { view: contentFlickable }
    }

    Connections {
        target: AppController
        function onHighlightTargetChanged() {
            const tgt = AppController.highlightTarget
            if (tgt.startsWith("settings:")) {
                const parts = tgt.split(":")
                if (parts.length > 1) {
                    let sec = parts[1]
                    if (sec === "camera" || sec === "audio") sec = "camera_audio"
                    else if (sec === "clipboard" || sec === "files" || sec === "sync") sec = "files_sync"
                    else if (sec === "surfaces" || sec === "automation" || sec === "hotkeys") sec = "shortcuts"
                    else if (sec === "privacy" || sec === "history") sec = "storage"
                    else if (sec === "phone" || sec === "permissions") sec = "devices"
                    else if (sec === "updates" || sec === "version") sec = "about"
                    page.currentSection = sec
                }
            }
        }
    }

    Rectangle {
        anchors.fill: parent
        anchors.margins: 10
        radius: Theme.radiusXl
        color: "transparent"
        border.width: 2
        border.color: Theme.focusRing
        visible: opacity > 0
        opacity: AppController.highlightTarget.startsWith("settings:") ? 1.0 : 0.0
        Behavior on opacity { NumberAnimation { duration: Theme.fadeFast } }
    }

    SettingsFolderSheet { id: folderSyncSheet }

    SettingsInterfaceSheet {
        id: networkInterfaceSheet
        onRelaysRequested: relaySheet.open()
    }

    RelaySheet { id: relaySheet }

    SettingsHotspotSheet { id: hotspotSheet }

    SettingsCreditsSheet { id: creditsSheet }

    SettingsLanguageSheet {
        id: languageSheet
        languages: page.languages
    }

    SettingsOutputSheet { id: micOutputSheet }

    SettingsUnpairSheet { id: unpairSheet }

    SettingsClearSheet { id: clearOneSheet }

    SettingsClearAllSheet { id: clearEverythingSheet }
}
