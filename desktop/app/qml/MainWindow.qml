// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import QtQml
import QtQml.Models
import app.g7link

// The main window: a header (phone picker and search), a sidebar, the page
// and a footer (the G7 menu, the link and battery, the page's actions).
// Before any device is paired it shows the welcome screen instead.
NativeWindow {
    id: window

    readonly property bool showWalkthrough: AppController.status === "ready"
                                            && (!Preferences.walkthroughCompleted || uiCheckWelcome)
    readonly property bool welcome: AppController.status !== "ready" || showWalkthrough
    property string page: AppController.currentPage.length > 0 ? AppController.currentPage : "home"
    property string pendingSettingsSection: ""
    onPageChanged: if (AppController.currentPage !== page) AppController.currentPage = page
    Connections {
        target: AppController
        function onCurrentPageChanged() {
            if (AppController.currentPage.length > 0 && window.page !== AppController.currentPage)
                window.page = AppController.currentPage
        }
        function onHighlightTargetChanged() {
            const targetId = AppController.highlightTarget
            if (!targetId || targetId.length === 0)
                return
            if (targetId.indexOf("__size__:") === 0) {
                const dims = targetId.substring("__size__:".length).split("x")
                if (dims.length === 2) {
                    window.width = parseInt(dims[0], 10)
                    window.height = parseInt(dims[1], 10)
                }
                AppController.clearHighlight()
                return
            }
            if (targetId.indexOf("__grab__:") === 0) {
                const outPath = targetId.substring("__grab__:".length)
                AppController.clearHighlight()
                if (outPath.length > 0) {
                    window.grabToFile(outPath)
                }
                return
            }
            window.applyHighlightNavigation(targetId)
        }
    }
    Timer {
        id: highlightClearTimer
        interval: 2000
        onTriggered: AppController.clearHighlight()
    }
    function applyHighlightNavigation(targetId) {
        if (!targetId || targetId.length === 0)
            return
        highlightClearTimer.restart()
        if (targetId === "doctor:open") {
            AppController.runDoctor()
            return
        }
        if (targetId.indexOf("settings:") === 0) {
            const parts = targetId.split(":")
            const section = parts.length > 1 ? parts[1] : "connection"
            window.pendingSettingsSection = section
            window.page = "settings"
            if (pageLoader.item && "currentSection" in pageLoader.item) {
                pageLoader.item.currentSection = section
                window.pendingSettingsSection = ""
            }
            return
        }
        if (targetId.indexOf("messages:") === 0) {
            window.page = "messages"
            return
        }
        if (targetId.indexOf("calls:") === 0) {
            window.page = "calls"
            return
        }
        if (targetId.indexOf("photos:") === 0) {
            window.page = "photos"
            return
        }
        if (targetId.indexOf("deck:") === 0) {
            window.page = "deck"
            return
        }
        if (targetId.indexOf("apps:") === 0) {
            window.page = "apps"
            return
        }
        if (targetId.indexOf("timeline:") === 0) {
            window.page = "timeline"
            return
        }
        if (targetId.indexOf("agents:") === 0) {
            window.page = "agents"
            return
        }
        window.page = "home"
    }
    function pageUrl(name) {
        switch (name) {
        case "timeline": return "qrc:/qt/qml/app/g7link/qml/pages/TimelinePage.qml"
        case "agents": return "qrc:/qt/qml/app/g7link/qml/pages/AgentsPage.qml"
        case "messages": return "qrc:/qt/qml/app/g7link/qml/pages/MessagesPage.qml"
        case "calls": return "qrc:/qt/qml/app/g7link/qml/pages/CallsPage.qml"
        case "photos": return "qrc:/qt/qml/app/g7link/qml/pages/PhotosPage.qml"
        case "apps": return "qrc:/qt/qml/app/g7link/qml/pages/AppsPage.qml"
        case "deck": return "qrc:/qt/qml/app/g7link/qml/pages/DeckPage.qml"
        case "guide": return "qrc:/qt/qml/app/g7link/qml/pages/FeaturesGuidePage.qml"
        case "settings": return "qrc:/qt/qml/app/g7link/qml/pages/SettingsPage.qml"
        default: return "qrc:/qt/qml/app/g7link/qml/pages/HomePage.qml"
        }
    }

    // Hooks a loaded page up to the window.
    function wirePage(item) {
        if ("deviceId" in item)
            item.deviceId = Qt.binding(() => window.currentDeviceId)
        if ("deviceName" in item)
            item.deviceName = Qt.binding(() => window.currentDeviceName)
        item.active = true
        if (window.pendingSettingsSection.length > 0 && "currentSection" in item) {
            item.currentSection = window.pendingSettingsSection
            window.pendingSettingsSection = ""
        }
        if (item.pairRequested)
            item.pairRequested.connect(window.openPairing)
        if (item.showMeRequested)
            item.showMeRequested.connect(window.navigateAndHighlight)
        if (item.restartWalkthroughRequested)
            item.restartWalkthroughRequested.connect(() => Preferences.restartWalkthrough())
        if (item.textRequested) {
            item.textRequested.connect((number, name) => {
                Messages.startChat(window.currentDeviceId, number, name)
                window.page = "messages"
            })
        }
    }

    function navigateAndHighlight(targetId) {
        if (!targetId || targetId.length === 0)
            return
        AppController.triggerHighlight(targetId)
        window.applyHighlightNavigation(targetId)
    }
    readonly property int currentDeviceIndex: DeviceList.count > 0
        ? Math.min(Math.max(0, AppController.currentDevice), DeviceList.count - 1) : 0
    readonly property string currentDeviceId: DeviceList.count > 0
        ? DeviceList.deviceIdAt(currentDeviceIndex) : ""
    readonly property string currentDeviceName: DeviceList.count > 0
        ? DeviceList.deviceNameAt(currentDeviceIndex) : ""

    minimumWidth: Theme.layout.minWindow[0]
    minimumHeight: Theme.layout.minWindow[1]
    property string normalScreen: Preferences.windowScreen
    property int normalWidth: Math.max(minimumWidth, Preferences.windowWidth > 0 ? Preferences.windowWidth : 1120)
    property int normalHeight: Math.max(minimumHeight, Preferences.windowHeight > 0 ? Preferences.windowHeight : 740)
    property int normalX: Preferences.windowX
    property int normalY: Preferences.windowY
    property bool hasNormalPosition: Preferences.hasWindowPosition
    property bool restoringGeometry: true

    width: normalWidth
    height: normalHeight
    title: "G7 Link"

    function screenKey(s) {
        if (!s) return ""
        const parts = [s.manufacturer || "", s.model || "", s.serialNumber || ""].filter(function(p) { return p.length > 0 })
        if (parts.length > 0) return parts.join(":")
        return s.name || ""
    }

    function findScreen(ident) {
        const screens = Qt.application.screens
        if (!ident || ident.length === 0 || !screens || screens.length === 0) return null
        for (let i = 0; i < screens.length; ++i) {
            const s = screens[i]
            if (screenKey(s) === ident || s.name === ident) {
                return s
            }
        }
        return null
    }

    function primaryScreen() {
        const screens = Qt.application.screens
        if (screens && screens.length > 0) return screens[0]
        return window.screen ? window.screen : null
    }

    function screenOriginX(s) {
        return (s && s.virtualX !== undefined) ? s.virtualX : 0
    }

    function screenOriginY(s) {
        return (s && s.virtualY !== undefined) ? s.virtualY : 0
    }

    // A screen's own size. Its desktopAvailable* properties cover the whole
    // virtual desktop, which spans every monitor.
    function screenAvailWidth(s) {
        if (s && s.width > 0) return s.width
        return Screen.width > 0 ? Screen.width : 1920
    }

    function screenAvailHeight(s) {
        if (s && s.height > 0) return s.height
        return Screen.height > 0 ? Screen.height : 1080
    }

    function currentScreen() {
        const screens = Qt.application.screens
        if (screens && screens.length > 0) {
            const cx = window.x + Math.round(window.width / 2)
            const cy = window.y + Math.round(window.height / 2)
            for (let i = 0; i < screens.length; ++i) {
                const s = screens[i]
                const sx = screenOriginX(s)
                const sy = screenOriginY(s)
                const sw = screenAvailWidth(s)
                const sh = screenAvailHeight(s)
                if (cx >= sx && cx < sx + sw && cy >= sy && cy < sy + sh) {
                    return s
                }
            }
        }
        return window.screen ? window.screen : primaryScreen()
    }

    function updateNormalPositionFromWindow() {
        const s = currentScreen()
        const key = screenKey(s)
        if (key.length > 0) {
            normalScreen = key
        }
        normalX = window.x - screenOriginX(s)
        normalY = window.y - screenOriginY(s)
        hasNormalPosition = true
    }

    Timer {
        id: restoreCompleteTimer
        interval: 180
        onTriggered: {
            if (!Preferences.windowMaximized && window.visibility === Window.Windowed) {
                const s = findScreen(window.normalScreen) || primaryScreen()
                const targetGlobalX = screenOriginX(s) + window.normalX
                const targetGlobalY = screenOriginY(s) + window.normalY
                // In case showing changed it (see restoreAndBringToFront).
                if (window.width !== window.normalWidth) window.width = window.normalWidth
                if (window.height !== window.normalHeight) window.height = window.normalHeight
                if (window.hasNormalPosition) {
                    if (window.x !== targetGlobalX) window.x = targetGlobalX
                    if (window.y !== targetGlobalY) window.y = targetGlobalY
                } else if (window.visible) {
                    window.updateNormalPositionFromWindow()
                }
            }
            window.restoringGeometry = false
        }
    }

    Timer {
        id: geometrySaveTimer
        interval: 250
        onTriggered: window.saveWindowState()
    }

    // Note: On Wayland compositors, client-side global window coordinates (x, y) read as 0
    // and setting them is a no-op; only window dimensions, target screen, and maximized state take effect.
    function restoreAndBringToFront() {
        restoringGeometry = true
        const savedScreen = findScreen(Preferences.windowScreen)
        const targetScreen = savedScreen ? savedScreen : primaryScreen()
        const sx = screenOriginX(targetScreen)
        const sy = screenOriginY(targetScreen)
        const availW = screenAvailWidth(targetScreen)
        const availH = screenAvailHeight(targetScreen)

        const desiredW = Math.max(minimumWidth, Preferences.windowWidth > 0 ? Preferences.windowWidth : 1120)
        const desiredH = Math.max(minimumHeight, Preferences.windowHeight > 0 ? Preferences.windowHeight : 740)
        const minW = Math.min(minimumWidth, availW)
        const minH = Math.min(minimumHeight, availH)
        const fittedW = Math.max(minW, Math.min(desiredW, availW))
        const fittedH = Math.max(minH, Math.min(desiredH, availH))

        normalWidth = fittedW
        normalHeight = fittedH
        width = fittedW
        height = fittedH

        const targetKey = screenKey(targetScreen)
        if (targetKey.length > 0) {
            normalScreen = targetKey
        }

        if (savedScreen && Preferences.hasWindowPosition) {
            const maxRelX = Math.max(0, availW - fittedW)
            const maxRelY = Math.max(0, availH - fittedH)
            normalX = Math.max(0, Math.min(Preferences.windowX, maxRelX))
            normalY = Math.max(0, Math.min(Preferences.windowY, maxRelY))
            hasNormalPosition = true
        } else {
            normalX = Math.max(0, Math.round((availW - fittedW) / 2))
            normalY = Math.max(0, Math.round((availH - fittedH) / 2))
            hasNormalPosition = true
        }

        // NativeWindow's QML type doesn't expose `screen`; a position in
        // desktop coordinates puts the window on the right monitor anyway.
        x = sx + normalX
        y = sy + normalY

        bringToFront()
        // Again once shown: a size set before the first show can come out
        // taller by the title bar. This is also the size
        // un-maximizing returns to.
        width = fittedW
        height = fittedH
        x = sx + normalX
        y = sy + normalY
        if (Preferences.windowMaximized)
            showMaximized()
        restoreCompleteTimer.restart()
    }

    function toggleFullScreen() {
        if (window.visibility !== Window.FullScreen)
            showFullScreen()
        else if (Preferences.windowMaximized)
            showMaximized()
        else
            showNormal()
    }

    function saveWindowState() {
        geometrySaveTimer.stop()
        if (window.visible && !restoringGeometry) {
            const s = currentScreen()
            const key = screenKey(s)
            if (key.length > 0) {
                normalScreen = key
            }
            if (window.visibility === Window.Windowed
                && window.width >= window.minimumWidth && window.height >= window.minimumHeight) {
                normalX = window.x - screenOriginX(s)
                normalY = window.y - screenOriginY(s)
                hasNormalPosition = true
                normalWidth = Math.max(window.minimumWidth, window.width)
                normalHeight = Math.max(window.minimumHeight, window.height)
            }
        }
        Preferences.saveWindowGeometry(
            normalScreen,
            hasNormalPosition,
            normalX,
            normalY,
            normalWidth,
            normalHeight,
            window.visibility === Window.Maximized || window.visibility === Window.FullScreen
        )
    }

    property bool resizing: resizeSettleTimer.running
    Timer {
        id: resizeSettleTimer
        interval: 140
    }
    onXChanged: if (visible && !restoringGeometry) geometrySaveTimer.restart()
    onYChanged: if (visible && !restoringGeometry) geometrySaveTimer.restart()
    onWidthChanged: {
        if (visible) {
            resizeSettleTimer.restart()
            if (!restoringGeometry)
                geometrySaveTimer.restart()
        }
    }
    onHeightChanged: {
        if (visible) {
            resizeSettleTimer.restart()
            if (!restoringGeometry)
                geometrySaveTimer.restart()
        }
    }
    // QWindow::visibilityChanged is a revisioned signal that NativeWindow's
    // QML type doesn't expose as a handler, so connect to it instead.
    Connections {
        target: window
        function onVisibilityChanged() {
            if (window.visible && !window.restoringGeometry
                && (window.visibility === Window.Windowed || window.visibility === Window.Maximized))
                geometrySaveTimer.restart()
            window.updateInteractive()
        }
    }
    onVisibleChanged: updateInteractive()

    // Links to devices are checked every 5 s instead of 15 s while this
    // window is showing, so one that dropped shows sooner.
    function updateInteractive() {
        AppController.setInteractive(window.visible && window.visibility !== Window.Minimized
                                     && window.visibility !== Window.Hidden)
    }

    Connections {
        target: window
        function onActiveChanged() {
            if (window.active) {
                AppController.refreshToastsEnabled()
                AppController.lookForUpdate()
                if (!window.activeFocusItem && window.contentItem)
                    window.contentItem.forceActiveFocus()
            }
        }
        function onActiveFocusItemChanged() {
            if (!window.activeFocusItem && window.contentItem)
                Qt.callLater(() => {
                    if (!window.activeFocusItem && window.contentItem)
                        window.contentItem.forceActiveFocus()
                })
        }
    }
    Component.onCompleted: {
        updateInteractive()
        if (!window.activeFocusItem && window.contentItem)
            window.contentItem.forceActiveFocus()
        if (currentDeviceId.length > 0)
            AppController.watchHomeSummary(currentDeviceId)
    }
    darkFrame: Theme.dark
    captionHeight: Theme.topBarHeight

    function openPairing() { pairingSheet.open() }

    // The app an agent uses on a phone, unless the page shows it already.
    readonly property var agentPhone: {
        let app = null
        try {
            app = JSON.parse(Mirror.windows).find(w => (w.agent || "").length > 0 && w.phase !== "ended") || null
        } catch (e) {}
        return app && window.pageItem && window.pageItem.phoneShownKey === app.key ? null : app
    }
    function showAgentPhone() {
        const app = window.agentPhone
        if (!app)
            return
        window.page = "agents"
        if (pageLoader.item && pageLoader.item.showPhone)
            pageLoader.item.showPhone(app.thread, app.key)
    }

    // Window background: the theme's surface.
    Rectangle {
        anchors.fill: parent
        color: Theme.surface
        Behavior on color { ColorAnimation { duration: Theme.fadeNormal } }
    }

    // ---- The window: a header, a sidebar and a footer around the page ----
    // Every page can describe its footer and its Actions list:
    //   footerLabel: "Photos · 1,284" (else the page's name)
    //   primaryAction / secondaryAction: { label, keys, run }
    //   screenActions: [{ label, detail, icon, tint, keys, checked, enabled, run }]
    // The page itself handles the keys it advertises.
    readonly property var pageItem: pageLoader.status === Loader.Ready ? pageLoader.item : null
    readonly property var primaryAction: pageItem && pageItem.primaryAction ? pageItem.primaryAction : null
    readonly property var secondaryAction: pageItem && pageItem.secondaryAction ? pageItem.secondaryAction : null
    readonly property var screenActions: pageItem && pageItem.screenActions ? pageItem.screenActions : []
    readonly property var navItems: [
        { page: "home", icon: Icons.home, tint: Theme.tintLavender, name: qsTr("Home") },
        { page: "agents", icon: Icons.terminal, tint: Theme.tintAmber, name: qsTr("Agents") },
        { page: "messages", icon: Icons.messages, tint: Theme.tintBlue, name: qsTr("Messages") },
        { page: "calls", icon: Icons.call, tint: Theme.tintTeal, name: qsTr("Calls") },
        { page: "photos", icon: Icons.photo, tint: Theme.tintCoral, name: qsTr("Photos") },
        { page: "apps", icon: Icons.apps, tint: Theme.tintPink, name: qsTr("Apps") },
        { page: "deck", icon: Icons.deck, tint: Theme.tintGreen, name: qsTr("Deck") },
        { page: "timeline", icon: Icons.history, tint: Theme.tintLavender, name: qsTr("Timeline") },
        { page: "settings", icon: Icons.settings, tint: Theme.surfaceContentVariant, name: qsTr("Settings") }
    ]
    readonly property string pageName: {
        if (window.page === "guide")
            return qsTr("Guide")
        const item = window.navItems.find((n) => n.page === window.page)
        return item ? item.name : ""
    }
    onCurrentDeviceIdChanged: if (currentDeviceId.length > 0) AppController.watchHomeSummary(currentDeviceId)

    // The phone on screen: its link and battery, for the footer.
    Instantiator {
        id: deviceRows
        model: DeviceList
        delegate: QtObject {
            required property int index
            required property string path
            required property int rttMs
            required property int battery
            required property bool charging
            required property bool online
            required property string maker
        }
    }
    readonly property var currentRow: deviceRows.count > 0 ? deviceRows.objectAt(window.currentDeviceIndex) : null
    // Its maker's token (DeviceMarks), kept up to date as the row changes.
    readonly property string currentDeviceMaker: window.currentRow ? window.currentRow.maker : ""
    readonly property string linkText: {
        const d = window.currentRow
        if (!d)
            return ""
        // "Tailscale" is a name: never translated.
        const name = d.path === "usb" ? "USB" : d.path === "tailscale" ? "Tailscale"
            : (d.path === "lan" ? qsTr("Wi-Fi") : (d.path === "relay" ? qsTr("Internet") : ""))
        if (!d.online)
            return d.path === "connecting" ? qsTr("Connecting") : qsTr("Offline")
        return d.rttMs >= 0 ? qsTr("%1 · %2 ms").arg(name).arg(d.rttMs) : name
    }

    function deviceMenuActions() {
        const list = []
        for (let i = 0; i < DeviceList.count; ++i) {
            const index = i
            list.push({
                label: DeviceList.deviceNameAt(i),
                icon: Icons.phone,
                maker: DeviceList.deviceMakerAt(i),
                tint: index === window.currentDeviceIndex ? Theme.accent : Theme.surfaceContentVariant,
                checked: index === window.currentDeviceIndex,
                run: () => { AppController.currentDevice = index }
            })
        }
        list.push({ label: qsTr("Pair a phone"), icon: Icons.plus, tint: Theme.accent, run: () => window.openPairing() })
        return list
    }
    // The update has its row in the sidebar, which Agents can hide.
    readonly property var g7MenuActions: (AppController.updateInstalled ? [
        { label: qsTr("Relaunch to update"), icon: Icons.refresh, tint: Theme.accent, run: () => window.relaunchToUpdate() }
    ] : AppController.updateVersion.length > 0 ? [
        { label: qsTr("Update to %1").arg(AppController.updateVersion), icon: Icons.download, tint: Theme.accent,
          run: () => window.showUpdate() }
    ] : AppController.canUpdate ? [
        { label: qsTr("Check for updates"), icon: Icons.refresh, tint: Theme.tintGreen, enabled: !AppController.updateBusy,
          run: () => AppController.checkForUpdates() }
    ] : []).concat([
        { label: qsTr("Guide"), icon: Icons.book, tint: Theme.tintBlue, run: () => { window.page = "guide" } },
        { label: qsTr("Pair a phone"), icon: Icons.plus, tint: Theme.accent, run: () => window.openPairing() },
        { label: qsTr("Check this PC"), icon: Icons.doctor, tint: Theme.tintTeal, run: () => AppController.runDoctor() },
        { label: qsTr("Record screen"), icon: Icons.record, tint: Theme.tintRed, run: () => Recorder.open() },
        { label: qsTr("Command palette"), icon: Icons.search, tint: Theme.surfaceContentVariant, keys: "Ctrl K",
          run: () => AppController.openCommandPalette() },
        { label: qsTr("Quit G7 Link"), icon: Icons.power, tint: Theme.tintRed, run: () => {
            window.saveWindowState()
            Qt.quit()
        } }
    ])
    function openActions() {
        const list = window.screenActions.slice()
        if (list.length === 0)
            return
        actionsMenu.actions = list
        actionsMenu.openAt(footer.width - 14, footer.y, true, true)
    }

    // ---- Header: the phone picker, then search ----
    MainHeader {
        id: header
        visible: !window.welcome
        anchors.left: parent.left
        anchors.right: captionButtons.left
        height: Theme.headerHeight
        window: window
        currentDeviceName: window.currentDeviceName
        currentDeviceMaker: window.currentDeviceMaker
        phoneMenuOpened: phoneMenu.opened
        onPhoneMenuRequested: (x, y) => {
            phoneMenu.actions = window.deviceMenuActions()
            phoneMenu.openAt(x, y, false, false)
        }
    }
    Rectangle {
        visible: header.visible
        y: Theme.headerHeight - 1
        width: parent.width
        height: 1
        color: Theme.line
    }

    // The Agents page can hide it (Ctrl+Shift+[, remembered); every other
    // page shows it, so it's back as soon as you leave.
    MainSidebar {
        id: sidebar
        visible: !window.welcome && width > 0
        y: Theme.headerHeight
        height: parent.height - Theme.headerHeight - Theme.footerHeight
        page: window.page
        navItems: window.navItems
        currentDeviceId: window.currentDeviceId
        windowWidth: window.width
        onPagePicked: (page) => { window.page = page }
        onUpdateRequested: window.showUpdate()
        onRelaunchRequested: window.relaunchToUpdate()
    }

    // ---- Pages ----
    Item {
        id: main
        visible: !window.welcome
        anchors.left: sidebar.right
        anchors.right: parent.right
        y: Theme.headerHeight
        height: parent.height - Theme.headerHeight - Theme.footerHeight

        Rectangle {
            id: pages
            anchors.fill: parent
            clip: true
            color: Theme.surface

            Loader {
                id: pageLoader
                anchors.fill: parent
                active: !window.welcome && AppController.status === "ready"
                source: active ? window.pageUrl(window.page) : ""
                // A new page fades in as it rises into place; under reduced motion it only fades.
                transform: Translate { id: pageRise }
                onLoaded: {
                    window.wirePage(item)
                    pageLoader.opacity = 0
                    pageRise.y = Theme.rise
                    pageEnter.restart()
                }
                ParallelAnimation {
                    id: pageEnter
                    NumberAnimation {
                        target: pageLoader
                        property: "opacity"
                        to: 1.0
                        duration: Theme.pageFade
                        easing.type: Easing.BezierSpline
                        easing.bezierCurve: Theme.easeEnter
                    }
                    NumberAnimation {
                        target: pageRise
                        property: "y"
                        to: 0
                        duration: Theme.largeIn
                        easing.type: Easing.BezierSpline
                        easing.bezierCurve: Theme.easeEnter
                    }
                }
            }
        }
    }

    MainFooter {
        id: footer
        visible: !window.welcome
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: Theme.footerHeight
        page: window.page
        pageItem: window.pageItem
        pageName: window.pageName
        linkText: window.linkText
        currentRow: window.currentRow
        agentPhone: window.agentPhone
        primaryAction: window.primaryAction
        secondaryAction: window.secondaryAction
        screenActions: window.screenActions
        onMenuRequested: (x) => g7Menu.openAt(x, footer.y, true, false)
        onActionsRequested: window.openActions()
        onAgentPhoneRequested: window.showAgentPhone()
    }

    // Menus stay below the window's own buttons.
    readonly property real menuTopInset: captionButtons.visible ? captionButtons.height + 8 : 12
    PopupMenu {
        id: phoneMenu
        panelWidth: 280
        topInset: window.menuTopInset
    }
    PopupMenu {
        id: g7Menu
        panelWidth: 260
        actions: window.g7MenuActions
        topInset: window.menuTopInset
    }
    PopupMenu {
        id: actionsMenu
        filterable: true
        panelWidth: 340
        topInset: window.menuTopInset
    }
    Shortcut {
        sequence: "Ctrl+B"
        enabled: !window.welcome
        onActivated: {
            if (actionsMenu.opened)
                actionsMenu.close()
            else
                window.openActions()
        }
    }

    StarPrompt {
        eligible: AppController.status === "ready" && !window.showWalkthrough && window.active
        onStarred: Qt.openUrlExternally("https://github.com/Astraque-Softwares-Ltd/g7link")
    }

    // ---- First run ----
    Loader {
        anchors.fill: parent
        active: AppController.status !== "ready"
        source: active ? "qrc:/qt/qml/app/g7link/qml/pages/WelcomePage.qml" : ""
    }

    Loader {
        id: walkthroughLoader
        anchors.fill: parent
        active: window.showWalkthrough
        source: active ? "qrc:/qt/qml/app/g7link/qml/pages/WalkthroughPage.qml" : ""
        onLoaded: {
            if ("deviceId" in item)
                item.deviceId = Qt.binding(() => window.currentDeviceId)
            if ("deviceName" in item)
                item.deviceName = Qt.binding(() => window.currentDeviceName)
            item.completed.connect(() => { window.page = "home" })
            item.openGuideRequested.connect(() => { window.page = "guide" })
        }
    }

    // ---- Overlays ----
    Connections {
        target: Pairing
        function onStateChanged() {
            if (Pairing.state === "comparing" && !window.welcome && !pairingSheet.opened) {
                pairingSheet.open()
            }
        }
    }
    Sheet {
        id: pairingSheet
        cardWidth: 760
        onOpenedChanged: if (!opened) Pairing.cancel()
        Loader {
            id: pairingLoader
            width: parent.width
            active: pairingSheet.opened
            source: active ? "qrc:/qt/qml/app/g7link/qml/pages/PairingPanel.qml" : ""
            onLoaded: {
                item.width = Qt.binding(() => pairingLoader.width)
                item.running = Qt.binding(() => pairingSheet.opened)
                item.finished.connect(() => pairingSheet.close())
                item.cancelled.connect(() => pairingSheet.close())
            }
        }
    }

    MainPrompts {
        id: prompts
        anchors.fill: parent
        z: 100
    }

    PairPhoneSheet {
        blocked: window.showWalkthrough || pairingSheet.opened || prompts.asking
            || Boolean(doctorLoader.item && doctorLoader.item.opened)
    }

    CaptionButtons {
        id: captionButtons
        window: window
        anchors.top: parent.top
        anchors.right: parent.right
    }

    Loader {
        id: doctorLoader
        anchors.fill: parent
        active: false
        source: active ? "qrc:/qt/qml/app/g7link/qml/components/DoctorSheet.qml" : ""
        onLoaded: item.open()
    }
    Connections {
        target: AppController
        function onDoctorRequested() {
            if (doctorLoader.active && doctorLoader.item)
                doctorLoader.item.open()
            else
                doctorLoader.active = true
        }
    }

    Loader {
        id: updateLoader
        anchors.fill: parent
        active: false
        source: active ? "qrc:/qt/qml/app/g7link/qml/components/UpdateSheet.qml" : ""
    }
    function showUpdate() {
        updateLoader.active = true
        updateLoader.item.show()
    }
    function relaunchToUpdate() {
        updateLoader.active = true
        updateLoader.item.relaunch()
    }
    Connections {
        target: AppController
        function onUpdateRequested() { window.showUpdate() }
    }

    // `--ui-check`: visit every page, the menus, the palette, the Shelf,
    // the Island and the welcome screen once, so a QML error on any of them
    // fails the check.
    readonly property bool uiCheck: AppController.isUiCheck()
    property bool uiCheckWelcome: false
    Timer {
        id: uiCheckTour
        property int step: 0
        readonly property var stops: ["agents", "messages", "calls", "photos", "apps", "deck", "timeline", "settings", "guide", "home"]
        interval: 450
        repeat: true
        running: window.uiCheck && AppController.status === "ready"
        onTriggered: {
            const n = stops.length
            // Info, not a warning: it shows in CI's log which stops were reached.
            console.info("ui-check: tour step", step, step < n ? stops[step] : "")
            if (step < n) {
                window.page = stops[step]
            } else if (step === n) {
                window.openActions()
            } else if (step === n + 1) {
                actionsMenu.close()
                phoneMenu.actions = window.deviceMenuActions()
                phoneMenu.openAt(12, Theme.headerHeight, false, false)
            } else if (step === n + 2) {
                phoneMenu.close()
                g7Menu.openAt(14, footer.y, true, false)
            } else if (step === n + 3) {
                g7Menu.close()
                window.openPairing()
            } else if (step === n + 4) {
                pairingSheet.close()
                AppController.openCommandPalette()
            } else if (step === n + 5) {
                AppController.closeCommandPalette()
                AppController.toggleShelf()
                Preferences.g7Island = true
            } else if (step === n + 6) {
                AppController.closeShelf()
                window.uiCheckWelcome = true
            } else {
                stop()
            }
            step++
        }
    }

    Shortcut {
        sequence: "F11"
        onActivated: window.toggleFullScreen()
    }

    Shortcut {
        sequences: ["Ctrl+K", "Ctrl+P"]
        onActivated: {
            if (AppController.commandPaletteOpen)
                AppController.closeCommandPalette()
            else
                AppController.openCommandPalette()
        }
    }

    // The palette stays loaded while it fades away after closing.
    property bool paletteShown: false
    Connections {
        target: AppController
        function onCommandPaletteOpenChanged() {
            if (AppController.commandPaletteOpen) {
                paletteExit.stop()
                commandPaletteLoader.opacity = 1
                window.paletteShown = true
            } else if (window.paletteShown) {
                paletteExit.restart()
            }
        }
    }
    Loader {
        id: commandPaletteLoader
        anchors.fill: parent
        active: window.paletteShown
        enabled: AppController.commandPaletteOpen
        source: active ? "qrc:/qt/qml/app/g7link/qml/components/CommandPalette.qml" : ""
    }
    NumberAnimation {
        id: paletteExit
        target: commandPaletteLoader
        property: "opacity"
        to: 0
        duration: Theme.smallOut
        easing.type: Easing.BezierSpline
        easing.bezierCurve: Theme.easeExit
        onFinished: window.paletteShown = false
    }

    Toast {
        id: toast
        onActionTriggered: AppController.runClipSuggestion()
    }
    Connections {
        target: AppController
        function onToast(message) {
            // The update's open dialog says itself why it didn't work.
            if (!(updateLoader.item && updateLoader.item.opened && message === AppController.updateProblem))
                toast.show(message)
        }
        function onToastWithAction(message, actionLabel) { toast.showWithAction(message, actionLabel) }
        function onPendingDialChanged() {
            if (AppController.pendingDial.length > 0 && window.page !== "calls")
                window.page = "calls"
        }
    }
}
