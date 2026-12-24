// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Deck: the tiles your phone shows (pages of one-tap actions run on this
// PC), edited here, with the PC's live sound state, both volumes and the
// phone's microphone in the right column.
Item {
    id: page
    property bool active: false
    property string deviceId: ""
    property string deviceName: ""
    onActiveChanged: DeckController.setPageActive(active)
    Component.onCompleted: if (active) DeckController.setPageActive(true)
    Component.onDestruction: DeckController.setPageActive(false)

    visible: active

    readonly property var pagesList: {
        try {
            const parsed = JSON.parse(DeckController.pagesJson)
            return Array.isArray(parsed) && parsed.length > 0 ? parsed : [{ id: "main", name: qsTr("Main"), tiles: [] }]
        } catch (e) {
            return [{ id: "main", name: qsTr("Main"), tiles: [] }]
        }
    }
    property int currentPageIndex: 0
    readonly property var currentPage: pagesList[Math.min(currentPageIndex, Math.max(0, pagesList.length - 1))] || { id: "main", name: qsTr("Main"), tiles: [] }
    readonly property var currentTiles: currentPage.tiles || []
    // The tile the footer's Edit tile and Actions act on: the last one
    // focused or hovered.
    property int selectedTileIndex: 0
    readonly property var selectedTile: currentTiles.length > 0
        ? currentTiles[Math.min(selectedTileIndex, currentTiles.length - 1)] : null

    onPagesListChanged: {
        if (currentPageIndex >= pagesList.length)
            currentPageIndex = Math.max(0, pagesList.length - 1)
    }

    // ---- Footer and Actions (MainWindow reads these) ----
    readonly property string footerLabel: pagesList.length > 1
        ? qsTr("Deck · %1").arg(currentPage.name) : qsTr("Deck")
    readonly property var primaryAction: selectedTile
        ? { label: qsTr("Edit tile"), keys: "Enter", run: () => page.openEditTile(page.selectedTile) }
        : { label: qsTr("Add tile"), run: () => page.openAddTile() }
    readonly property var screenActions: {
        const list = [
            { label: qsTr("Add tile"), icon: Icons.plus, tint: Theme.accent, enabled: currentTiles.length < 24,
              run: () => page.openAddTile() }
        ]
        if (selectedTile) {
            const tile = selectedTile
            list.push({ label: qsTr("Edit tile"), detail: tile.label, icon: Icons.edit, tint: Theme.tintBlue, keys: "Enter",
                        run: () => page.openEditTile(tile) })
            list.push({ label: qsTr("Test tile"), detail: tile.label, icon: Icons.play, tint: Theme.tintGreen,
                        run: () => DeckController.testTile(tile.id) })
            list.push({ label: qsTr("Delete tile"), detail: tile.label, icon: Icons.trash, tint: Theme.tintRed,
                        run: () => DeckController.removeTile(page.currentPage.id, tile.id) })
        }
        for (let i = 0; i < pagesList.length; ++i) {
            const index = i
            list.push({ label: qsTr("Show page %1").arg(pagesList[i].name), icon: Icons.deck, tint: Theme.tintGreen,
                        checked: index === currentPageIndex, run: () => { page.currentPageIndex = index } })
        }
        list.push({ label: qsTr("New page"), icon: Icons.plus, tint: Theme.tintGreen, enabled: pagesList.length < 8,
                    run: () => page.openNewPage() })
        list.push({ label: qsTr("Rename page"), detail: currentPage.name, icon: Icons.edit, tint: Theme.surfaceContentVariant,
                    run: () => page.openRenamePage() })
        if (pagesList.length > 1)
            list.push({ label: qsTr("Delete page"), detail: currentPage.name, icon: Icons.trash, tint: Theme.tintRed,
                        run: () => DeckController.removePage(page.currentPage.id) })
        list.push({ label: qsTr("Reset Deck to defaults"), icon: Icons.refresh, tint: Theme.tintAmber,
                    run: () => resetConfirmSheet.open() })
        list.push({ label: PhoneMic.phase === "off" ? qsTr("Use the phone as a microphone") : qsTr("Stop the phone's microphone"),
                    icon: PhoneMic.phase === "off" ? Icons.mic : Icons.micOff, tint: Theme.tintCoral,
                    enabled: PhoneMic.phase !== "off" || PhoneMic.device !== "",
                    run: () => PhoneMic.phase === "off" ? PhoneMic.start(PhoneMic.device) : PhoneMic.stop() })
        return list
    }

    function openNewPage() {
        pageNameSheet.isNew = true
        pageNameInput.text = qsTr("Page %1").arg(page.pagesList.length + 1)
        pageNameSheet.open()
    }
    function openRenamePage() {
        pageNameSheet.isNew = false
        pageNameInput.text = page.currentPage.name
        pageNameSheet.open()
    }

    function openAddTile() {
        editorSheet.tileId = ""
        editorSheet.actionKind = "shortcut"
        editorSheet.tileLabel = DeckController.defaultLabelFor("shortcut")
        editorSheet.labelCustomized = false
        editorSheet.tileIcon = DeckController.defaultIconFor("shortcut")
        editorSheet.tileColor = DeckController.defaultColorFor("shortcut")
        editorSheet.paramValue = "c"
        editorSheet.modCtrl = true
        editorSheet.modAlt = false
        editorSheet.modShift = false
        editorSheet.modWin = false
        editorSheet.errorText = ""
        editorSheet.open()
    }

    function openEditTile(tile) {
        if (!tile)
            return
        editorSheet.tileId = tile.id
        editorSheet.actionKind = tile.kind
        editorSheet.tileLabel = tile.label
        editorSheet.labelCustomized = true
        editorSheet.tileIcon = tile.icon
        editorSheet.tileColor = tile.color
        editorSheet.paramValue = tile.param || ""
        editorSheet.modCtrl = !!tile.ctrl
        editorSheet.modAlt = !!tile.alt
        editorSheet.modShift = !!tile.shift
        editorSheet.modWin = !!tile.win
        editorSheet.errorText = ""
        editorSheet.open()
    }

    DeckTileLook { id: tileLook }

    // ---- Tiles ----
    DeckTiles {
        anchors.left: parent.left
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.right: side.left
        look: tileLook
        pagesList: page.pagesList
        currentPageIndex: page.currentPageIndex
        currentPage: page.currentPage
        currentTiles: page.currentTiles
        onPagePicked: (index) => { page.currentPageIndex = index }
        onTileSelected: (index) => { page.selectedTileIndex = index }
        onAddRequested: page.openAddTile()
        onEditRequested: (tile) => page.openEditTile(tile)
        onNewPageRequested: page.openNewPage()
        onRenamePageRequested: page.openRenamePage()
        onResetRequested: resetConfirmSheet.open()
    }

    // ---- Right column: sound ----
    DeckSound {
        id: side
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        width: Math.min(Theme.columnWidth + 20, Math.max(240, page.width * 0.32))
        deviceId: page.deviceId
    }

    DeckTileEditor {
        id: editorSheet
        look: tileLook
        pageId: page.currentPage.id
    }

    // ---- Add / Rename Page Sheet ----
    Sheet {
        id: pageNameSheet
        property bool isNew: true
        cardWidth: 380

        function submitPageName() {
            const trimmed = pageNameInput.text.trim()
            if (trimmed.length === 0) return
            if (pageNameSheet.isNew) {
                DeckController.addPage(trimmed)
                page.currentPageIndex = page.pagesList.length - 1
            } else {
                DeckController.renamePage(page.currentPage.id, trimmed)
            }
            pageNameSheet.close()
        }

        Column {
            width: parent.width
            spacing: 14

            Txt {
                text: pageNameSheet.isNew ? qsTr("New page") : qsTr("Rename page")
                role: "headline"
            }

            Rectangle {
                width: parent.width
                height: 38
                radius: Theme.rowRadius
                color: Theme.raised
                border.width: pageNameInput.activeFocus ? 1 : 0
                border.color: Theme.focusRing

                TextInput {
                    id: pageNameInput
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    verticalAlignment: TextInput.AlignVCenter
                    clip: true
                    color: Theme.surfaceContent
                    selectionColor: Theme.selection
                    selectedTextColor: Theme.surfaceContent
                    font.family: Theme.fontUi
                    font.pixelSize: Theme.typography.body.size
                    Accessible.name: qsTr("Page name")
                    Keys.onReturnPressed: pageNameSheet.submitPageName()
                    Keys.onEnterPressed: pageNameSheet.submitPageName()
                }
            }

            Row {
                anchors.right: parent.right
                spacing: 8
                Button { variant: "text"; text: qsTr("Cancel"); onClicked: pageNameSheet.close() }
                Button {
                    variant: "fill"
                    text: pageNameSheet.isNew ? qsTr("Create") : qsTr("Save")
                    onClicked: pageNameSheet.submitPageName()
                }
            }
        }
    }

    // ---- Reset Confirmation Sheet ----
    Sheet {
        id: resetConfirmSheet
        cardWidth: 400
        Column {
            width: parent.width
            spacing: 14
            Txt { text: qsTr("Reset Deck to defaults?"); role: "headline" }
            Txt {
                width: parent.width
                wrapMode: Text.WordWrap
                role: "body"
                muted: true
                text: qsTr("Your pages and tiles give way to the default 11 tiles.")
            }
            Row {
                anchors.right: parent.right
                spacing: 8
                Button { variant: "text"; text: qsTr("Cancel"); onClicked: resetConfirmSheet.close() }
                Button {
                    variant: "fill"
                    text: qsTr("Reset")
                    onClicked: {
                        DeckController.resetDefault()
                        page.currentPageIndex = 0
                        resetConfirmSheet.close()
                    }
                }
            }
        }
    }

    Rectangle {
        anchors.fill: parent
        anchors.margins: 10
        radius: Theme.radiusLg
        color: "transparent"
        border.width: 2
        border.color: Theme.focusRing
        visible: opacity > 0
        opacity: AppController.highlightTarget === "deck:main" ? 1.0 : 0.0
        Behavior on opacity { NumberAnimation { duration: Theme.fadeFast } }
    }
}
