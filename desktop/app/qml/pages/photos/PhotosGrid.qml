// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The photos by day as a virtualized grid of square thumbnails, and what
// it says while there are none.
Item {
    id: gridContainer

    required property string deviceName
    required property var photosFeature
    // The picked photos: item id -> true, and how many.
    required property var selectedMap
    required property int selectedCount
    required property bool selectMode

    signal toggleRequested(string id, int index, bool shiftHeld)
    signal openRequested(int index)

    function sameDay(a, b) {
        // By the calendar alone: a daylight-saving day has 25 hours.
        if (!a || !b) return false
        const da = new Date(a)
        const db = new Date(b)
        return da.getDate() === db.getDate()
            && da.getMonth() === db.getMonth()
            && da.getFullYear() === db.getFullYear()
    }

    function dayLabel(ms) {
        if (!ms || ms <= 0) return ""
        const date = new Date(ms)
        const today = new Date()
        const yesterday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1)
        if (date.toDateString() === today.toDateString()) return qsTr("Today")
        if (date.toDateString() === yesterday.toDateString()) return qsTr("Yesterday")
        const locale = Qt.locale()
        if (date.getFullYear() !== today.getFullYear())
            return date.toLocaleDateString(locale, Locale.LongFormat)
        const pattern = locale.dateFormat(Locale.LongFormat)
            .replace(/\s*yyyy\s*(?:'年'|年)\s*|[,\s]+yyyy\b|\byyyy[,\s]+/g, "")
        return date.toLocaleDateString(locale, pattern)
    }

    function shortDayLabel(ms) {
        if (!ms || ms <= 0) return ""
        const date = new Date(ms)
        const today = new Date()
        const yesterday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1)
        if (date.toDateString() === today.toDateString()) return qsTr("Today")
        if (date.toDateString() === yesterday.toDateString()) return qsTr("Yesterday")
        const locale = Qt.locale()
        let pattern = locale.dateFormat(Locale.LongFormat)
            .replace(/dddd[,\s]*|[,\s]*dddd/g, "")
            .replace(/MMMM/g, "MMM")
        if (date.getFullYear() === today.getFullYear())
            pattern = pattern.replace(/\s*yyyy\s*(?:'年'|年)\s*|[,\s]+yyyy\b|\byyyy[,\s]+/g, "")
        return date.toLocaleDateString(locale, pattern)
    }

    function formatVideoDuration(ms) {
        if (!ms || ms <= 0) return "0:00"
        const totalSec = Math.max(1, Math.round(ms / 1000))
        const h = Math.floor(totalSec / 3600)
        const m = Math.floor((totalSec % 3600) / 60)
        const s = totalSec % 60
        if (h > 0)
            return h + ":" + String(m).padStart(2, "0") + ":" + String(s).padStart(2, "0")
        return m + ":" + String(s).padStart(2, "0")
    }

    function isSelected(id) {
        return !!selectedMap[id]
    }

    Row {
        anchors.left: parent.left
        anchors.leftMargin: Theme.rowPadding
        y: 40
        visible: Photos.status === "loading" && Photos.count === 0
        spacing: 10
        Spinner { width: 16; height: 16; anchors.verticalCenter: parent.verticalCenter }
        Txt {
            anchors.verticalCenter: parent.verticalCenter
            muted: true
            text: qsTr("Getting photos…")
        }
    }

    // Off, not allowed, offline or failed.
    Column {
        anchors.centerIn: parent
        width: Math.min(parent.width - 48, 360)
        spacing: 8
        visible: Photos.count === 0 && Photos.status !== "loading" && Photos.status !== "ready"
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
            text: Photos.status === "off" ? qsTr("Photos are off for %1").arg(gridContainer.deviceName)
                : Photos.status === "unsupported" ? qsTr("Allow photos on %1").arg(gridContainer.deviceName)
                : Photos.status === "offline" ? qsTr("%1 isn't connected").arg(gridContainer.deviceName)
                : qsTr("Couldn't load photos")
        }
        Txt {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            role: "bodySmall"
            muted: true
            visible: Photos.status === "off" || Photos.status === "unsupported"
            text: Photos.status === "off" ? qsTr("Turn on Photos in Settings")
                : qsTr("Grant the photos permission on the phone")
        }
        LockChip {
            anchors.horizontalCenter: parent.horizontalCenter
            visible: label.length > 0
            feature: gridContainer.photosFeature
        }
        TextAction {
            anchors.horizontalCenter: parent.horizontalCenter
            visible: Photos.status === "failed"
            text: qsTr("Try again")
            onClicked: Photos.refresh()
        }
    }

    Txt {
        anchors.centerIn: parent
        visible: Photos.status === "ready" && Photos.count === 0
        muted: true
        text: qsTr("No photos or videos")
    }

    // The day at the top of the grid.
    SectionLabel {
        id: dayHeader
        width: parent.width
        visible: Photos.count > 0
        text: grid.stickyDay
    }

    // Virtualized thumbnail grid; tiles that start a new day say so.
    GridView {
        id: grid
        anchors.top: dayHeader.bottom
        anchors.bottom: parent.bottom
        width: parent.width
        bottomMargin: 16
        visible: Photos.count > 0
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        cacheBuffer: Math.max(0, height)
        // Auto-fill: as many ~130 px columns as fit, 6 px apart.
        readonly property int columns: Math.max(2, Math.floor((width + 6) / 136))
        cellWidth: Math.floor(width / columns)
        cellHeight: cellWidth
        model: Photos

        onAtYEndChanged: {
            if (atYEnd && Photos.more && count > 0)
                Photos.loadOlder()
        }

        readonly property int topVisibleRow: Math.max(
            0,
            Math.floor(Math.max(0, contentY + 20) / Math.max(1, cellHeight)) * columns
        )
        readonly property string stickyDay: {
            if (Photos.revision < 0 || Photos.count === 0) return ""
            const row = Math.min(topVisibleRow, Photos.count - 1)
            const ms = Photos.dateAt(row)
            return ms > 0 ? gridContainer.dayLabel(ms) : ""
        }

        delegate: PhotoTile {
            width: grid.cellWidth
            height: grid.cellHeight
        }

        TouchpadGlide { view: grid }

        footer: Item {
            width: grid.width
            height: Photos.loadingOlder ? 48 : 0
            Spinner {
                anchors.centerIn: parent
                visible: Photos.loadingOlder
                width: 16; height: 16
            }
        }
    }

    // ---- One thumbnail ----
    component PhotoTile: Item {
        id: tile
        required property int index
        required property string itemId
        required property string name
        required property real date
        required property real prevDate
        required property real size
        required property int itemWidth
        required property int itemHeight
        required property int duration
        required property bool isVideo
        required property string album
        required property string thumb
        required property string fullUrl

        property string requestedThumbId: ""
        readonly property bool selected: gridContainer.selectedCount >= 0 && gridContainer.isSelected(itemId)
        readonly property bool firstOfDay: index === 0 || !gridContainer.sameDay(date, prevDate)

        function activateTile() {
            if (gridContainer.selectMode || gridContainer.selectedCount > 0)
                gridContainer.toggleRequested(tile.itemId, tile.index, false)
            else
                gridContainer.openRequested(tile.index)
        }

        activeFocusOnTab: true
        Accessible.role: Accessible.Button
        Accessible.name: tile.name
        Accessible.onPressAction: tile.activateTile()
        Keys.onReturnPressed: tile.activateTile()
        Keys.onEnterPressed: tile.activateTile()
        // Space picks the tile (once one is picked, Space opens it instead);
        // Ctrl+Space always picks.
        Keys.onSpacePressed: gridContainer.toggleRequested(tile.itemId, tile.index, false)

        function checkThumb() {
            if (thumb.length === 0 && itemId.length > 0) {
                if (requestedThumbId !== itemId) {
                    if (requestedThumbId.length > 0)
                        Photos.dropThumb(requestedThumbId)
                    requestedThumbId = itemId
                    Photos.needThumb(itemId)
                }
            } else if (thumb.length > 0) {
                requestedThumbId = ""
            }
        }

        Component.onCompleted: checkThumb()
        onItemIdChanged: checkThumb()
        onThumbChanged: if (thumb.length > 0) requestedThumbId = ""
        Component.onDestruction: {
            if (requestedThumbId.length > 0 && thumb.length === 0)
                Photos.dropThumb(requestedThumbId)
        }

        Item {
            id: cellCard
            anchors.fill: parent
            anchors.margins: 3

            Rectangle {
                anchors.fill: parent
                radius: Theme.rowRadius
                color: Theme.raised
                Icon {
                    anchors.centerIn: parent
                    width: 22; height: 22
                    path: tile.isVideo ? Icons.video : Icons.photo
                    color: Theme.tintCoral
                    visible: thumbImg.status !== Image.Ready
                }
            }

            Image {
                id: thumbImg
                anchors.fill: parent
                asynchronous: true
                fillMode: Image.PreserveAspectCrop
                sourceSize: Qt.size(256, 256)
                source: tile.thumb
                opacity: status === Image.Ready ? 1 : 0
                Behavior on opacity { NumberAnimation { duration: Theme.fadeFast } }
            }

            // Hover darkens a little.
            Rectangle {
                anchors.fill: parent
                radius: Theme.rowRadius
                color: tileHover.hovered && !tile.selected ? Qt.rgba(0, 0, 0, 0.14) : "transparent"
            }

            // Rounds the corners: a ring in the page's ground just outside
            // the tile, its inner edge an 8 px radius.
            Rectangle {
                anchors.fill: parent
                anchors.margins: -3
                radius: Theme.rowRadius + 3
                color: "transparent"
                border.width: 3
                border.color: Theme.surface
            }

            // Selected, or keyboard focus: a 2 px outline.
            Rectangle {
                anchors.fill: parent
                radius: Theme.rowRadius
                color: "transparent"
                border.width: tile.selected || Theme.focusVisible(tile) ? 2 : 0
                border.color: Theme.accent
            }

            // The first photo of each day says which day.
            Rectangle {
                anchors.top: parent.top
                anchors.topMargin: 6
                anchors.left: parent.left
                anchors.leftMargin: 6
                visible: tile.firstOfDay && tile.index > 0 && tile.date > 0
                height: 18
                width: Math.min(parent.width - 36, dayBadgeTxt.implicitWidth + 12)
                radius: 5
                color: Qt.rgba(0, 0, 0, 0.62)
                Txt {
                    id: dayBadgeTxt
                    anchors.centerIn: parent
                    width: parent.width - 10
                    horizontalAlignment: Text.AlignHCenter
                    role: "caption"
                    color: "#ffffff"
                    text: (tile.firstOfDay && tile.index > 0 && tile.date > 0)
                        ? gridContainer.shortDayLabel(tile.date) : ""
                }
            }

            // A video: a play mark and how long it runs.
            Rectangle {
                anchors.centerIn: parent
                visible: tile.isVideo
                width: 30; height: 30
                radius: 15
                color: Qt.rgba(0, 0, 0, 0.62)
                Icon {
                    anchors.centerIn: parent
                    width: 14; height: 14
                    path: Icons.play
                    color: "#ffffff"
                }
            }
            Rectangle {
                anchors.right: parent.right
                anchors.rightMargin: 6
                anchors.bottom: parent.bottom
                anchors.bottomMargin: 6
                visible: tile.isVideo
                height: 18
                width: durTxt.implicitWidth + 10
                radius: 5
                color: Qt.rgba(0, 0, 0, 0.62)
                Txt {
                    id: durTxt
                    anchors.centerIn: parent
                    role: "caption"
                    color: "#ffffff"
                    text: tile.isVideo ? gridContainer.formatVideoDuration(tile.duration) : ""
                }
            }

            // Select: a lavender check when picked, a ring on hover.
            Rectangle {
                id: checkCircle
                z: 2
                anchors.top: parent.top
                anchors.topMargin: 6
                anchors.right: parent.right
                anchors.rightMargin: 6
                width: 18; height: 18
                radius: 9
                visible: tile.selected || tileHover.hovered || gridContainer.selectMode || gridContainer.selectedCount > 0
                color: tile.selected ? Theme.accent : Qt.rgba(0, 0, 0, 0.45)
                border.width: tile.selected ? 0 : 1.5
                border.color: "#ffffff"
                Accessible.role: Accessible.CheckBox
                Accessible.name: qsTr("Select photo")
                Accessible.checkable: true
                Accessible.checked: tile.selected
                Accessible.onPressAction: gridContainer.toggleRequested(tile.itemId, tile.index, false)
                Accessible.onToggleAction: gridContainer.toggleRequested(tile.itemId, tile.index, false)
                Icon {
                    anchors.centerIn: parent
                    visible: tile.selected
                    width: 12; height: 12
                    path: Icons.check
                    color: Theme.accentContent
                }
                MouseArea {
                    anchors.fill: parent
                    anchors.margins: -6
                    onClicked: (mouse) => gridContainer.toggleRequested(tile.itemId, tile.index,
                                                            (mouse.modifiers & Qt.ShiftModifier) !== 0)
                }
            }

            HoverHandler { id: tileHover; cursorShape: Qt.PointingHandCursor }
            // Under the selection circle (its z is higher). A MouseArea, as
            // a TapHandler's event point doesn't carry the keyboard modifiers.
            // Dragging a tile out hands the photo to another app.
            MouseArea {
                id: mouse
                anchors.fill: parent
                property point pressPos: Qt.point(0, 0)
                property bool dragStarted: false
                onPressed: (ev) => {
                    pressPos = Qt.point(ev.x, ev.y)
                    dragStarted = false
                    if (!tile.isVideo && tile.fullUrl.length === 0)
                        Photos.ensureFull(tile.itemId)
                }
                onPositionChanged: (ev) => {
                    if (pressed && !dragStarted
                        && Math.hypot(ev.x - pressPos.x, ev.y - pressPos.y) > Qt.styleHints.startDragDistance) {
                        dragStarted = true
                        Photos.startDrag(tile.itemId)
                    }
                }
                onClicked: (ev) => {
                    if (dragStarted)
                        return
                    const mods = ev.modifiers
                    const shift = (mods & Qt.ShiftModifier) !== 0
                    const ctrl = (mods & Qt.ControlModifier) !== 0
                    if (gridContainer.selectMode || gridContainer.selectedCount > 0 || shift || ctrl) {
                        gridContainer.toggleRequested(tile.itemId, tile.index, shift)
                    } else {
                        gridContainer.openRequested(tile.index)
                    }
                }
            }
        }
    }
}
