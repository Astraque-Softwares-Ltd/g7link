// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The Deck's pages as tabs and the tiles of the one shown: drag to reorder,
// click to edit, or try one here.
Flickable {
    id: tilesView

    required property DeckTileLook look
    required property var pagesList
    required property int currentPageIndex
    required property var currentPage
    required property var currentTiles
    property int draggedTileIndex: -1

    signal pagePicked(int index)
    // A tile was focused or hovered.
    signal tileSelected(int index)
    signal addRequested()
    signal editRequested(var tile)
    signal newPageRequested()
    signal renamePageRequested()
    signal resetRequested()

    contentHeight: tilesCol.height + 28
    boundsBehavior: Flickable.StopAtBounds
    clip: true

    Column {
        id: tilesCol
        x: 16
        y: 14
        width: tilesView.width - 32
        spacing: 10

        SectionLabel {
            width: parent.width
            text: qsTr("Tiles on your phone")
            actionText: qsTr("Add tile")
            actionIcon: Icons.plus
            onActionClicked: tilesView.addRequested()
        }

        // Pages: one tab each, then page actions.
        Item {
            width: parent.width
            height: 26
            Row {
                spacing: 4
                anchors.verticalCenter: parent.verticalCenter
                Repeater {
                    model: tilesView.pagesList
                    delegate: TextAction {
                        required property var modelData
                        required property int index
                        selected: index === tilesView.currentPageIndex
                        text: "%1 · %2".arg(modelData.name).arg((modelData.tiles || []).length)
                        onClicked: tilesView.pagePicked(index)
                    }
                }
                TextAction {
                    visible: tilesView.pagesList.length < 8
                    text: qsTr("New page")
                    iconPath: Icons.plus
                    onClicked: tilesView.newPageRequested()
                }
            }
            Row {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                spacing: 4
                TextAction {
                    text: qsTr("Rename")
                    onClicked: tilesView.renamePageRequested()
                }
                TextAction {
                    visible: tilesView.pagesList.length > 1
                    text: qsTr("Delete page")
                    onClicked: DeckController.removePage(tilesView.currentPage.id)
                }
                TextAction {
                    text: qsTr("Reset")
                    onClicked: tilesView.resetRequested()
                }
            }
        }

        Grid {
            id: tileGrid
            width: parent.width
            columns: width >= 560 ? 4 : 3
            spacing: 8

            readonly property real cellWidth: (width - spacing * (columns - 1)) / columns
            readonly property real cellHeight: Math.min(150, Math.max(92, Math.round(cellWidth / 1.15)))

            Repeater {
                model: tilesView.currentTiles
                delegate: Item {
                    id: tileSlot
                    required property var modelData
                    required property int index

                    width: tileGrid.cellWidth
                    height: tileGrid.cellHeight
                    activeFocusOnTab: true
                    Accessible.role: Accessible.Button
                    Accessible.name: modelData.label
                    Accessible.description: modelData.subtitle || ""
                    Accessible.onPressAction: tilesView.editRequested(modelData)
                    onActiveFocusChanged: if (activeFocus) tilesView.tileSelected(index)
                    Keys.onPressed: (event) => {
                        if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
                            tilesView.editRequested(modelData)
                            event.accepted = true
                        }
                    }

                    readonly property bool isBeingDragged: tilesView.draggedTileIndex === index
                    readonly property bool highlighted: tilesView.look.isTileHighlighted(modelData.kind)
                    readonly property color tint: tilesView.look.tileTint(modelData.color)

                    Rectangle {
                        anchors.fill: parent
                        radius: 10
                        color: tileHover.hovered || tileSlot.isBeingDragged ? Theme.selection : Theme.raised
                        border.width: tileSlot.isBeingDragged || Theme.focusVisible(tileSlot) ? 2 : (tileSlot.highlighted ? 1 : 0)
                        border.color: tileSlot.isBeingDragged || Theme.focusVisible(tileSlot) ? Theme.focusRing : tileSlot.tint
                        scale: tileSlot.isBeingDragged ? Theme.pressScale : 1.0
                        Behavior on scale { enabled: !Theme.reduceMotion; NumberAnimation { duration: Theme.fadeFast } }
                    }
                    Icon {
                        x: 12; y: 12
                        width: 22; height: 22
                        path: tilesView.look.iconPathFor(tileSlot.modelData.icon, tileSlot.modelData.kind)
                        color: tileSlot.tint
                    }
                    // Live state ("74%", "Muted", "Playing").
                    Txt {
                        visible: text.length > 0 && !testBtn.shown
                        anchors.right: parent.right
                        anchors.rightMargin: 12
                        y: 14
                        text: tileSlot.modelData.status || ""
                        role: "caption"
                        color: tileSlot.highlighted ? tileSlot.tint : Theme.surfaceContentVariant
                    }
                    Column {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        anchors.margins: 12
                        spacing: 0
                        Txt {
                            width: parent.width
                            text: tileSlot.modelData.label
                        }
                        Txt {
                            visible: text.length > 0
                            width: parent.width
                            text: tileSlot.modelData.subtitle || ""
                            role: "caption"
                            muted: true
                        }
                    }

                    HoverHandler {
                        id: tileHover
                        cursorShape: Qt.PointingHandCursor
                        onHoveredChanged: if (hovered) tilesView.tileSelected(tileSlot.index)
                    }

                    // Drag to reorder, click to edit.
                    MouseArea {
                        anchors.fill: parent
                        acceptedButtons: Qt.LeftButton
                        property point pressPos: Qt.point(0, 0)
                        property bool dragging: false

                        onPressed: (mouse) => {
                            pressPos = Qt.point(mouse.x, mouse.y)
                            dragging = false
                        }
                        onPositionChanged: (mouse) => {
                            if (!pressed) return
                            const dx = mouse.x - pressPos.x
                            const dy = mouse.y - pressPos.y
                            if (!dragging && (dx * dx + dy * dy > 64)) {
                                dragging = true
                                tilesView.draggedTileIndex = tileSlot.index
                            }
                            if (dragging) {
                                const inGrid = tileSlot.mapToItem(tileGrid, mouse.x, mouse.y)
                                const col = Math.floor(inGrid.x / (tileGrid.cellWidth + tileGrid.spacing))
                                const row = Math.floor(inGrid.y / (tileGrid.cellHeight + tileGrid.spacing))
                                if (col >= 0 && col < tileGrid.columns && row >= 0) {
                                    const targetIdx = row * tileGrid.columns + col
                                    if (targetIdx >= 0 && targetIdx < tilesView.currentTiles.length && targetIdx !== tileSlot.index) {
                                        DeckController.moveTile(tilesView.currentPage.id, tileSlot.index, targetIdx)
                                        tilesView.draggedTileIndex = targetIdx
                                    }
                                }
                            }
                        }
                        onReleased: {
                            if (!dragging)
                                tilesView.editRequested(tileSlot.modelData)
                            dragging = false
                            tilesView.draggedTileIndex = -1
                        }
                        onCanceled: {
                            dragging = false
                            tilesView.draggedTileIndex = -1
                        }
                    }

                    // Run the tile here, to try it.
                    IconButton {
                        id: testBtn
                        readonly property bool shown: tileHover.hovered || activeFocus
                        anchors.right: parent.right
                        anchors.top: parent.top
                        anchors.margins: 6
                        opacity: shown ? 1 : 0
                        iconPath: Icons.play
                        iconSize: 14
                        iconColor: tileSlot.tint
                        label: qsTr("Test %1").arg(tileSlot.modelData.label)
                        onClicked: DeckController.testTile(tileSlot.modelData.id)
                    }
                }
            }

            // Add a tile, at the end of the grid.
            Rectangle {
                id: addTileBtn
                visible: tilesView.currentTiles.length < 24
                width: tileGrid.cellWidth
                height: tileGrid.cellHeight
                radius: 10
                color: addHover.hovered ? Theme.raised : "transparent"
                border.width: Theme.focusVisible(addTileBtn) ? 2 : 1
                border.color: Theme.focusVisible(addTileBtn) ? Theme.focusRing : Theme.line
                activeFocusOnTab: true
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("Add tile")
                Accessible.onPressAction: tilesView.addRequested()
                Keys.onPressed: (event) => {
                    if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
                        tilesView.addRequested()
                        event.accepted = true
                    }
                }
                Row {
                    anchors.centerIn: parent
                    spacing: 6
                    Icon {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 16; height: 16
                        path: Icons.plus
                        color: Theme.accent
                    }
                    Txt {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Add tile")
                        muted: true
                    }
                }
                HoverHandler { id: addHover; cursorShape: Qt.PointingHandCursor }
                TapHandler { onTapped: tilesView.addRequested() }
            }
        }

        Txt {
            width: parent.width
            text: qsTr("Drag to reorder. The phone sees only labels and icons.")
            role: "caption"
            muted: true
        }
    }

    TouchpadGlide { view: tilesView }
}
