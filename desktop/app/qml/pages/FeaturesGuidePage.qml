// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The Guide: every feature, grouped, with its live state on the phone on
// screen (left), and the one you pick explained (right): where it is, what
// it needs, Show me and the handbook chapter.
Item {
    id: guide

    property bool active: true
    property string deviceId: ""
    property string deviceName: ""
    property bool deviceOnline: false
    readonly property bool hasConnectedPhone: guide.deviceId !== "" && guide.deviceOnline

    signal showMeRequested(string targetId)
    signal restartWalkthroughRequested()

    property string searchQuery: ""
    property string selectedArea: "all"
    property string activeDocKey: "overview"
    property string selectedId: ""

    property var deviceTogglesMap: ({
        notifications: true,
        clipboard: true,
        files: true,
        sms: true,
        calls: true,
        media: true,
        storage: false,
        remote_input: false,
        pc_mirror: false
    })

    function openDoc(key) {
        activeDocKey = key
        AppController.openGuideDoc(key)
    }

    function syncSelectedDevice() {
        let _caps = AppController.capsRevision
        let _toggles = AppController.togglesRevision
        let count = DeviceList.count
        if (count <= 0) {
            deviceOnline = false
            return
        }
        // A phone that was unpaired since isn't the one to show.
        let stillThere = false
        for (let i = 0; i < count; i++) {
            if (DeviceList.deviceIdAt(i) === guide.deviceId)
                stillThere = true
        }
        if (!stillThere)
            guide.deviceId = ""
        let targetId = guide.deviceId.length > 0 ? guide.deviceId : (DeviceList.deviceIdAt(0) || "")
        if (guide.deviceId.length === 0 && targetId.length > 0) {
            guide.deviceId = targetId
            guide.deviceName = DeviceList.deviceNameAt(0) || qsTr("Phone")
        }
        if (targetId !== "") {
            let st = AppController.featureState(targetId, "files")
            let reason = st ? (st.reason || "") : ""
            deviceOnline = reason.toLowerCase().indexOf("offline") === -1
            let list = AppController.deviceToggles(targetId)
            let next = {
                notifications: true,
                clipboard: true,
                files: true,
                sms: true,
                calls: true,
                media: true,
                storage: false,
                remote_input: false,
                pc_mirror: false
            }
            for (let i = 0; i < list.length; i++) {
                let entry = list[i]
                if (entry && entry.name !== undefined)
                    next[entry.name] = Boolean(entry.on)
            }
            deviceTogglesMap = next
        }
    }

    onDeviceIdChanged: syncSelectedDevice()
    Component.onCompleted: syncSelectedDevice()

    Connections {
        target: AppController
        function onHasDevicesChanged() { guide.syncSelectedDevice() }
        function onCapsRevisionChanged() { guide.syncSelectedDevice() }
        function onTogglesRevisionChanged() { guide.syncSelectedDevice() }
    }

    GuideCatalog {
        id: guideCatalog
        deviceId: guide.deviceId
        hasConnectedPhone: guide.hasConnectedPhone
        deviceTogglesMap: guide.deviceTogglesMap
    }

    readonly property var filteredFeatures: {
        let q = searchQuery.trim().toLowerCase()
        let out = []
        for (let i = 0; i < guideCatalog.allFeatures.length; i++) {
            let item = guideCatalog.allFeatures[i]
            if (selectedArea !== "all" && item.area !== selectedArea)
                continue
            if (q !== "") {
                let hay = (item.name + " " + item.summary + " " + item.whereLabel + " " + item.needsLabel).toLowerCase()
                if (hay.indexOf(q) === -1)
                    continue
            }
            out.push(item)
        }
        return out
    }
    // The shown features by area, in the areas' order.
    readonly property var groups: {
        const list = []
        for (let a = 1; a < guideCatalog.areaChips.length; a++) {
            const rows = filteredFeatures.filter((f) => f.area === guideCatalog.areaChips[a].id)
            if (rows.length > 0)
                list.push({ label: guideCatalog.areaChips[a].label, rows: rows })
        }
        return list
    }
    readonly property var orderedFeatures: groups.reduce((all, g) => all.concat(g.rows), [])
    readonly property var selectedFeature: {
        const list = orderedFeatures
        for (let i = 0; i < list.length; i++) {
            if (list[i].id === selectedId)
                return list[i]
        }
        return list.length > 0 ? list[0] : null
    }
    readonly property var selectedStatus: selectedFeature ? guideCatalog.statusForFeature(selectedFeature) : null
    readonly property int readyCount: {
        let n = 0
        for (let i = 0; i < guideCatalog.allFeatures.length; i++) {
            if (guideCatalog.statusForFeature(guideCatalog.allFeatures[i]).tone === "available")
                n++
        }
        return n
    }

    function step(delta) {
        const list = orderedFeatures
        if (list.length === 0)
            return
        let i = list.indexOf(selectedFeature)
        i = Math.max(0, Math.min(list.length - 1, i + delta))
        selectedId = list[i].id
    }
    function showSelected() {
        if (selectedFeature)
            guide.showMeRequested(selectedFeature.targetId)
    }

    // ---- Footer and Actions (MainWindow reads these) ----
    readonly property string footerLabel: qsTr("Guide · %1 of %2 ready").arg(readyCount).arg(guideCatalog.allFeatures.length)
    readonly property var primaryAction: selectedFeature
        ? { label: qsTr("Show me"), keys: "Enter", run: () => guide.showSelected() } : null
    readonly property var secondaryAction: selectedFeature
        ? { label: qsTr("Learn more"), run: () => guide.openDoc(guide.selectedFeature.docKey) } : null
    readonly property var screenActions: {
        const list = []
        if (selectedFeature) {
            const f = selectedFeature
            list.push({ label: qsTr("Show me"), detail: f.name, icon: f.icon, tint: guideCatalog.tintFor(f), keys: "Enter",
                        run: () => guide.showMeRequested(f.targetId) })
            list.push({ label: qsTr("Learn more"), detail: f.name, icon: Icons.book, tint: Theme.tintBlue,
                        run: () => guide.openDoc(f.docKey) })
        }
        list.push({ label: qsTr("Search features"), icon: Icons.search, tint: Theme.surfaceContentVariant, keys: "Ctrl F",
                    run: () => searchField.input.forceActiveFocus() })
        for (let i = 0; i < guideCatalog.guideChapters.length; i++) {
            const key = guideCatalog.guideChapters[i].key
            list.push({ label: qsTr("Read: %1").arg(guideCatalog.guideChapters[i].label), icon: Icons.book, tint: Theme.tintBlue,
                        run: () => guide.openDoc(key) })
        }
        list.push({ label: qsTr("Setup walkthrough"), icon: Icons.compass, tint: Theme.tintTeal,
                    run: () => guide.restartWalkthroughRequested() })
        for (let a = 0; a < guideCatalog.areaChips.length; a++) {
            const id = guideCatalog.areaChips[a].id
            list.push({ label: qsTr("Show: %1").arg(guideCatalog.areaChips[a].label), icon: Icons.apps, tint: Theme.surfaceContentVariant,
                        checked: selectedArea === id, run: () => { guide.selectedArea = id } })
        }
        list.push({ label: qsTr("Back to Home"), icon: Icons.back, tint: Theme.surfaceContentVariant,
                    run: () => { AppController.currentPage = "home" } })
        return list
    }

    Shortcut {
        sequences: [StandardKey.Find]
        enabled: guide.visible && !readerSheet.opened
        onActivated: searchField.input.forceActiveFocus()
    }

    // ---- Top: back, and search ----
    Item {
        id: topRow
        width: parent.width
        height: 52
        IconButton {
            id: backButton
            x: 12
            anchors.verticalCenter: parent.verticalCenter
            iconPath: Icons.back
            label: qsTr("Back to Home")
            onClicked: AppController.currentPage = "home"
        }
        Field {
            id: searchField
            anchors.left: backButton.right
            anchors.leftMargin: 8
            anchors.right: parent.right
            anchors.rightMargin: 16
            anchors.verticalCenter: parent.verticalCenter
            iconPath: Icons.search
            placeholder: qsTr("Search features")
            onTextChanged: guide.searchQuery = text
            onAccepted: guide.showSelected()
            Keys.onDownPressed: { guide.step(1); listView.focusList() }
            Keys.onEscapePressed: text = ""
        }
        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: 1
            color: Theme.line
        }
    }

    GuideFeatureList {
        id: listView
        anchors.left: parent.left
        anchors.top: topRow.bottom
        anchors.bottom: parent.bottom
        width: Math.max(300, Math.min(440, guide.width * 0.4))
        catalog: guideCatalog
        groups: guide.groups
        selectedFeature: guide.selectedFeature
        hasConnectedPhone: guide.hasConnectedPhone
        onPicked: (id) => { guide.selectedId = id }
        onStepRequested: (delta) => guide.step(delta)
        onShowRequested: guide.showSelected()
        onDocRequested: (key) => guide.openDoc(key)
        onWalkthroughRequested: guide.restartWalkthroughRequested()
    }
    Rectangle {
        anchors.left: listView.right
        anchors.top: topRow.bottom
        anchors.bottom: parent.bottom
        width: 1
        color: Theme.line
    }

    GuideArticle {
        anchors.left: listView.right
        anchors.leftMargin: 1
        anchors.right: parent.right
        anchors.top: topRow.bottom
        anchors.bottom: parent.bottom
        catalog: guideCatalog
        selectedFeature: guide.selectedFeature
        selectedStatus: guide.selectedStatus
        hasConnectedPhone: guide.hasConnectedPhone
        deviceName: guide.deviceName
        onShowRequested: guide.showSelected()
        onDocRequested: (key) => guide.openDoc(key)
    }

    GuideReader {
        id: readerSheet
        guideChapters: guideCatalog.guideChapters
        activeDocKey: guide.activeDocKey
        onDocRequested: (key) => guide.openDoc(key)
    }
}
