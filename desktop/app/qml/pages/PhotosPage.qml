// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Dialogs
import QtQuick.Window
import app.g7link

// Photos: the phone's gallery on the PC. Albums as tabs along the top, a
// virtualized grid of square thumbnails by day, multi-select, Save (to the
// default folder or a chosen one), Copy, Open in the default viewer, Delete,
// drag out, and an in-app viewer with arrow-key navigation.
Item {
    id: page
    property bool active: false
    property string deviceId
    property string deviceName

    readonly property var albums: { try { return JSON.parse(Photos.albums) } catch (e) { return [] } }
    readonly property var photosFeature: AppController.capsRevision >= 0 && page.deviceId.length > 0
        ? AppController.featureState(page.deviceId, "files.recent_photos") : ({})

    // Multi-select state: map of itemId -> true, and ordered array of selected IDs.
    property var selectedMap: ({})
    property var selectedIds: []
    // Delete asks once more: it reaches the phone's own gallery.
    property bool confirmDelete: false
    onSelectedIdsChanged: confirmDelete = false
    readonly property int selectedCount: selectedIds.length
    property bool selectMode: false
    property int lastClickedIndex: -1

    // In-app viewer index (-1 when closed).
    property int viewerIndex: -1
    readonly property var viewedItem: {
        if (Photos.revision < 0 || viewerIndex < 0 || viewerIndex >= Photos.count)
            return null
        try { return JSON.parse(Photos.itemAt(viewerIndex)) } catch (e) { return null }
    }

    // Whether the single selected item is a video (Copy is for still images).
    readonly property bool singleSelectedIsVideo: {
        if (selectedCount !== 1 || Photos.revision < 0) return false
        const id = selectedIds[0]
        return id.indexOf("video:") === 0
    }
    readonly property bool canCopySelection: selectedCount === 1 && !singleSelectedIsVideo

    readonly property string currentAlbumName: {
        if (Photos.album.length === 0) return qsTr("All photos")
        for (let i = 0; i < albums.length; i++) {
            if (albums[i].id === Photos.album) return albums[i].name
        }
        return qsTr("Album")
    }

    readonly property int totalPhotosCount: {
        let sum = 0
        for (let i = 0; i < albums.length; i++)
            sum += (albums[i].count || 0)
        return sum > 0 ? sum : Photos.count
    }
    // The default save folder's own name ("Pictures").
    readonly property string saveFolderName: {
        const f = Photos.saveFolder || ""
        const parts = f.split(/[\\/]/).filter((p) => p.length > 0)
        return parts.length > 0 ? parts[parts.length - 1] : f
    }

    function toggleSelect(id, index, shiftHeld) {
        const next = Object.assign({}, selectedMap)
        if (shiftHeld && lastClickedIndex >= 0 && index >= 0 && Photos.count > 0) {
            const from = Math.min(lastClickedIndex, index)
            const to = Math.max(lastClickedIndex, index)
            for (let r = from; r <= to; r++) {
                const rowId = Photos.idAt(r)
                if (rowId.length > 0) next[rowId] = true
            }
        } else if (next[id]) {
            delete next[id]
        } else {
            next[id] = true
        }
        if (index >= 0) lastClickedIndex = index
        selectedMap = next
        selectedIds = Object.keys(next)
    }

    function selectAllLoaded() {
        const next = {}
        const n = Math.min(Photos.count, 500)
        for (let r = 0; r < n; r++) {
            const rowId = Photos.idAt(r)
            if (rowId.length > 0) next[rowId] = true
        }
        selectedMap = next
        selectedIds = Object.keys(next)
        selectMode = true
    }

    function clearSelection() {
        selectedMap = ({})
        selectedIds = []
        selectMode = false
        lastClickedIndex = -1
    }

    function openViewer(index) {
        if (index < 0 || index >= Photos.count) return
        viewerIndex = index
        try {
            const item = JSON.parse(Photos.itemAt(index))
            if (item && !item.isVideo) {
                Photos.ensureFull(item.id)
            }
        } catch (e) {}
        if (index + 6 >= Photos.count && Photos.more) {
            Photos.loadOlder()
        }
    }

    function stepViewer(delta) {
        const next = viewerIndex + delta
        if (next >= 0 && next < Photos.count) {
            openViewer(next)
        }
    }

    // The row of the one selected item (to open it), or -1.
    function selectedRow() {
        if (selectedCount !== 1)
            return lastClickedIndex
        const id = selectedIds[0]
        if (lastClickedIndex >= 0 && Photos.idAt(lastClickedIndex) === id)
            return lastClickedIndex
        for (let r = 0; r < Photos.count; r++) {
            if (Photos.idAt(r) === id)
                return r
        }
        return -1
    }
    // Space: opens the selected photo in the viewer, or closes the viewer.
    function toggleViewer() {
        if (viewerIndex >= 0) {
            viewerIndex = -1
            return
        }
        const row = selectedRow()
        openViewer(row >= 0 ? row : 0)
    }
    function saveSelection() {
        if (selectedCount === 0 || Photos.saving)
            return
        Photos.saveItems(selectedIds, "")
        clearSelection()
    }
    function saveSelectionTo() {
        if (selectedCount === 0 || Photos.saving)
            return
        saveToFolderPicker.pendingIds = selectedIds.slice()
        saveToFolderPicker.open()
    }
    function selectAlbum(id) {
        clearSelection()
        viewerIndex = -1
        Photos.selectAlbum(id)
    }

    function load() {
        if (active && deviceId.length > 0)
            Photos.open(deviceId)
    }

    onActiveChanged: if (active) load()
    Component.onCompleted: load()
    onDeviceIdChanged: {
        clearSelection()
        viewerIndex = -1
        load()
    }

    visible: active

    // The page's keys stay out of the way while something else, such as the
    // Actions list or a text field elsewhere, has the keyboard.
    readonly property bool keysHere: {
        const f = Window.activeFocusItem
        if (!f || f === Window.contentItem)
            return true
        for (let it = f; it; it = it.parent) {
            if (it === page)
                return true
        }
        return false
    }

    // ---- Footer and Actions (Ctrl B) ----
    readonly property string footerLabel: {
        const n = Photos.album.length === 0 ? totalPhotosCount : Photos.count
        const name = Photos.album.length === 0 ? qsTr("Photos") : currentAlbumName
        if (n <= 0)
            return name
        return Photos.more && Photos.album.length > 0
            ? qsTr("%1 · %2+").arg(name).arg(Qt.locale().toString(n))
            : qsTr("%1 · %2").arg(name).arg(Qt.locale().toString(n))
    }
    readonly property var primaryAction: Photos.count > 0
        ? { label: viewerIndex >= 0 ? qsTr("Close") : qsTr("Open"), keys: "Space", run: () => page.toggleViewer() }
        : null
    readonly property var screenActions: {
        const list = []
        const one = page.viewerIndex >= 0 ? page.viewedItem : null
        if (one) {
            const id = one.id
            if (!one.isVideo)
                list.push({ label: qsTr("Copy"), detail: one.name, icon: Icons.copy, tint: Theme.tintLavender, keys: "Ctrl C",
                            enabled: Photos.copying !== id, run: () => Photos.copyItem(id) })
            list.push({ label: one.isVideo ? qsTr("Play video") : qsTr("Open in Photos"), detail: one.name,
                        icon: one.isVideo ? Icons.play : Icons.openExternal, tint: Theme.tintBlue,
                        enabled: !Photos.saving, run: () => Photos.openItem(id) })
            list.push({ label: qsTr("Save to %1").arg(page.saveFolderName), icon: Icons.download, tint: Theme.accent,
                        enabled: !Photos.saving, run: () => Photos.saveItems([id], "") })
            list.push({ label: qsTr("Save to folder…"), icon: Icons.folder, tint: Theme.tintAmber, enabled: !Photos.saving,
                        run: () => { saveToFolderPicker.pendingIds = [id]; saveToFolderPicker.open() } })
            list.push({ label: qsTr("Previous photo"), icon: Icons.chevronLeft, keys: "Left", enabled: page.viewerIndex > 0,
                        run: () => page.stepViewer(-1) })
            list.push({ label: qsTr("Next photo"), icon: Icons.chevronRight, keys: "Right",
                        enabled: page.viewerIndex + 1 < Photos.count, run: () => page.stepViewer(1) })
            list.push({ label: qsTr("Back to the photos"), icon: Icons.back, keys: "Esc", run: () => { page.viewerIndex = -1 } })
            return list
        }
        if (Photos.count > 0)
            list.push({ label: qsTr("Open"), icon: Icons.photo, tint: Theme.tintCoral, keys: "Space", run: () => page.toggleViewer() })
        if (page.selectedCount > 0) {
            const ids = page.selectedIds.slice()
            list.push({ label: qsTr("Save to %1").arg(page.saveFolderName),
                        detail: qsTr("%n selected", "", page.selectedCount), icon: Icons.download, tint: Theme.accent,
                        enabled: !Photos.saving, run: () => page.saveSelection() })
            list.push({ label: qsTr("Save to folder…"), icon: Icons.folder, tint: Theme.tintAmber, enabled: !Photos.saving,
                        run: () => page.saveSelectionTo() })
            if (page.selectedCount === 1) {
                if (!page.singleSelectedIsVideo)
                    list.push({ label: qsTr("Copy"), icon: Icons.copy, tint: Theme.tintLavender, keys: "Ctrl C",
                                enabled: Photos.copying !== ids[0], run: () => Photos.copyItem(ids[0]) })
                list.push({ label: qsTr("Open in Photos"), icon: Icons.openExternal, tint: Theme.tintBlue,
                            enabled: !Photos.saving, run: () => Photos.openItem(ids[0]) })
            }
            list.push({ label: qsTr("Delete"), detail: qsTr("Moves to the phone's trash"), icon: Icons.trash, tint: Theme.tintRed,
                        enabled: !Photos.saving, run: () => { page.confirmDelete = true } })
            list.push({ label: qsTr("Clear selection"), icon: Icons.close, keys: "Esc", run: () => page.clearSelection() })
        }
        if (Photos.count > 0) {
            list.push({ label: Photos.count > 500 ? qsTr("Select first 500") : qsTr("Select all"), icon: Icons.check,
                        keys: "Ctrl A", run: () => page.selectAllLoaded() })
            if (!page.selectMode && page.selectedCount === 0)
                list.push({ label: qsTr("Select"), detail: qsTr("Click photos to pick them"), icon: Icons.check,
                            run: () => { page.selectMode = true } })
        }
        if (AppController.continuityCameraBusy) {
            list.push({ label: qsTr("Cancel camera"), detail: AppController.continuityCameraStatus, icon: Icons.close,
                        tint: Theme.tintRed, run: () => AppController.cancelContinuityCamera() })
        } else {
            list.push({ label: qsTr("Take photo with phone"), icon: Icons.camera, tint: Theme.tintBlue,
                        run: () => AppController.startContinuityCamera("photo") })
            list.push({ label: qsTr("Scan document with phone"), icon: Icons.scan, tint: Theme.tintTeal,
                        run: () => AppController.startContinuityCamera("scan") })
        }
        if (Photos.count > 0)
            list.push({ label: qsTr("Default save folder"), detail: Photos.saveFolder || "", icon: Icons.folder,
                        tint: Theme.tintAmber, run: () => defaultFolderPicker.open() })
        list.push({ label: qsTr("Refresh"), icon: Icons.refresh, tint: Theme.tintBlue, enabled: Photos.status !== "loading",
                    run: () => Photos.refresh() })
        list.push({ label: qsTr("All photos"), detail: String(page.totalPhotosCount), icon: Icons.photo,
                    tint: Theme.tintCoral, checked: Photos.album === "", run: () => page.selectAlbum("") })
        for (const a of page.albums) {
            const albumId = a.id
            list.push({ label: a.name, detail: String(a.count || 0), icon: Icons.photo, tint: Theme.tintCoral,
                        checked: Photos.album === albumId, run: () => page.selectAlbum(albumId) })
        }
        return list
    }

    // Keyboard shortcuts for viewer navigation and selection.
    Shortcut {
        sequence: "Left"
        enabled: page.active && page.keysHere && page.viewerIndex > 0
        onActivated: page.stepViewer(-1)
    }
    Shortcut {
        sequence: "Right"
        enabled: page.active && page.keysHere && page.viewerIndex >= 0 && page.viewerIndex + 1 < Photos.count
        onActivated: page.stepViewer(1)
    }
    Shortcut {
        sequence: "Space"
        enabled: page.active && page.keysHere && Photos.count > 0
                 && (page.viewerIndex >= 0 || page.selectedCount === 1)
        onActivated: page.toggleViewer()
    }
    Shortcut {
        sequence: "Esc"
        enabled: page.active && page.keysHere && (page.viewerIndex >= 0 || page.selectedCount > 0 || page.selectMode || page.confirmDelete)
        onActivated: {
            if (page.viewerIndex >= 0)
                page.viewerIndex = -1
            else if (page.confirmDelete)
                page.confirmDelete = false
            else
                page.clearSelection()
        }
    }
    Shortcut {
        sequences: [StandardKey.SelectAll]
        enabled: page.active && page.keysHere && page.viewerIndex < 0 && Photos.count > 0
        onActivated: page.selectAllLoaded()
    }
    Shortcut {
        sequences: [StandardKey.Copy]
        enabled: page.active && page.keysHere && (
            (page.viewerIndex >= 0 && page.viewedItem !== null && !page.viewedItem.isVideo)
            || (page.selectedCount === 1 && !page.singleSelectedIsVideo)
        )
        // The same pick as `enabled`: a video in the viewer isn't copied over
        // the one image selected.
        onActivated: {
            if (page.viewerIndex >= 0 && page.viewedItem && !page.viewedItem.isVideo)
                Photos.copyItem(page.viewedItem.id)
            else if (page.selectedCount === 1 && !page.singleSelectedIsVideo)
                Photos.copyItem(page.selectedIds[0])
        }
    }

    FolderDialog {
        id: defaultFolderPicker
        title: qsTr("Default folder for saved photos")
        onAccepted: Photos.chooseSaveFolder(selectedFolder.toString())
    }

    FolderDialog {
        id: saveToFolderPicker
        property var pendingIds: []
        title: qsTr("Save to folder")
        onAccepted: {
            if (pendingIds.length > 0) {
                Photos.saveItems(pendingIds, selectedFolder.toString())
                if (page.viewerIndex < 0)
                    page.clearSelection()
            }
        }
    }

    readonly property bool phoneOffline: page.deviceId.length === 0
        || (Photos.status === "offline" && Photos.count === 0 && page.albums.length === 0)

    // ---- No phone paired, or phone offline with nothing cached ----
    Column {
        anchors.centerIn: parent
        width: Math.min(parent.width - 32, 360)
        spacing: 8
        visible: page.phoneOffline
        Icon {
            anchors.horizontalCenter: parent.horizontalCenter
            width: 24; height: 24
            path: Icons.photo
            color: Theme.tintCoral
        }
        Txt {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            muted: true
            text: page.deviceId.length === 0 ? qsTr("Pair a phone to see its photos")
                : qsTr("%1 isn't connected").arg(page.deviceName)
        }
    }

    // ---- Albums, selection and its actions ----
    Item {
        id: toolbar
        visible: !page.phoneOffline
        x: 16
        y: 12
        width: parent.width - 32
        height: 28

        Flickable {
            id: albumTabs
            anchors.left: parent.left
            anchors.right: toolbarRight.left
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            height: 26
            contentWidth: albumRow.implicitWidth
            interactive: contentWidth > width
            boundsBehavior: Flickable.StopAtBounds
            flickableDirection: Flickable.HorizontalFlick
            clip: true
            Row {
                id: albumRow
                spacing: 4
                TextAction {
                    text: qsTr("All")
                    selected: Photos.album === ""
                    Accessible.name: qsTr("All photos, %1").arg(page.totalPhotosCount)
                    onClicked: page.selectAlbum("")
                }
                Repeater {
                    model: page.albums
                    delegate: TextAction {
                        required property var modelData
                        text: modelData.name
                        selected: Photos.album === modelData.id
                        Accessible.name: qsTr("%1, %2").arg(modelData.name).arg(modelData.count || 0)
                        onClicked: page.selectAlbum(modelData.id)
                    }
                }
            }
        }

        Row {
            id: toolbarRight
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            spacing: 8

            // The phone's camera at work for this PC.
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                visible: AppController.continuityCameraBusy
                width: Math.min(implicitWidth, 260)
                role: "bodySmall"
                muted: true
                text: AppController.continuityCameraStatus
            }
            TextAction {
                anchors.verticalCenter: parent.verticalCenter
                visible: AppController.continuityCameraBusy
                text: qsTr("Cancel")
                onClicked: AppController.cancelContinuityCamera()
            }

            Txt {
                anchors.verticalCenter: parent.verticalCenter
                visible: page.selectedCount > 0 || page.selectMode
                role: "bodySmall"
                muted: true
                text: page.selectedCount > 0 ? qsTr("%n selected", "", page.selectedCount) : qsTr("Click photos to pick them")
            }
            TextAction {
                anchors.verticalCenter: parent.verticalCenter
                visible: page.selectedCount > 0 || page.selectMode
                text: qsTr("Clear")
                onClicked: page.clearSelection()
            }
            PhotosCopyButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: !page.confirmDelete
                itemId: page.selectedCount === 1 ? page.selectedIds[0] : ""
                enabled: page.canCopySelection && !copying
            }
            Button {
                anchors.verticalCenter: parent.verticalCenter
                visible: !page.confirmDelete
                size: "sm"
                busy: Photos.saving
                enabled: page.selectedCount > 0 && !Photos.saving
                text: page.saveFolderName.length > 0 ? qsTr("Save to %1").arg(page.saveFolderName) : qsTr("Save")
                onClicked: page.saveSelection()
            }

            // Delete, asked once more: it reaches the phone's own gallery.
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                visible: page.confirmDelete
                role: "bodySmall"
                color: Theme.tintRed
                text: qsTr("Move %n to the phone's trash?", "", page.selectedCount)
            }
            TextAction {
                anchors.verticalCenter: parent.verticalCenter
                visible: page.confirmDelete
                text: qsTr("Cancel")
                onClicked: page.confirmDelete = false
            }
            Button {
                anchors.verticalCenter: parent.verticalCenter
                visible: page.confirmDelete
                variant: "outline"
                size: "sm"
                iconPath: Icons.trash
                text: qsTr("Delete")
                enabled: page.selectedCount > 0 && !Photos.saving
                onClicked: {
                    Photos.deleteItems(page.selectedIds)
                    page.clearSelection()
                }
            }
        }
    }

    // ---- The photos ----
    PhotosGrid {
        id: photoGrid
        visible: !page.phoneOffline
        anchors.top: toolbar.bottom
        anchors.topMargin: 8
        anchors.bottom: parent.bottom
        x: 16
        width: parent.width - 32
        deviceName: page.deviceName
        photosFeature: page.photosFeature
        selectedMap: page.selectedMap
        selectedCount: page.selectedCount
        selectMode: page.selectMode
        onToggleRequested: (id, index, shiftHeld) => page.toggleSelect(id, index, shiftHeld)
        onOpenRequested: (index) => page.openViewer(index)
    }

    // ---- The viewer ----
    PhotosViewer {
        anchors.fill: parent
        z: 10
        viewerIndex: page.viewerIndex
        viewedItem: page.viewedItem
        viewedDay: page.viewedItem && page.viewedItem.date > 0 ? photoGrid.dayLabel(page.viewedItem.date) : ""
        saveFolderName: page.saveFolderName
        onCloseRequested: page.viewerIndex = -1
        onStepRequested: (delta) => page.stepViewer(delta)
        onSaveToFolderRequested: (id) => {
            saveToFolderPicker.pendingIds = [id]
            saveToFolderPicker.open()
        }
    }

    Rectangle {
        anchors.fill: parent
        anchors.margins: 6
        radius: Theme.radiusLg
        color: "transparent"
        border.width: 2
        border.color: Theme.focusRing
        visible: opacity > 0
        opacity: AppController.highlightTarget === "photos:main" ? 1.0 : 0.0
        Behavior on opacity { NumberAnimation { duration: Theme.fadeFast } }
    }
}
