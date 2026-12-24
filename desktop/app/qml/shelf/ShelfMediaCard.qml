// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The latest photo or screenshot on the Shelf: click to open it, drag it
// out, or flick it up to send it to the phone.
Rectangle {
    id: mediaCard
    required property var modelData
    readonly property var itemData: modelData.item
    readonly property bool hasItem: itemData !== null && itemData !== undefined
    readonly property string thumbSource: hasItem ? (itemData.thumbUrl || itemData.thumbnailDataUrl || "") : ""
    readonly property string targetRef: hasItem ? (itemData.localPath || itemData.id || "") : ""
    // Only a file on this PC can be sent: a photo still on the phone
    // has just a thumbnail here, which isn't the picture.
    readonly property string sendUrl: hasItem && itemData.localPath ? itemData.localPath : ""

    signal sendRequested(var urls, string text, string label)

    property real flickOffsetX: 0
    property real flickOffsetY: 0

    height: width
    radius: Theme.rowRadius
    clip: true
    color: Theme.wash(modelData.tint)
    border.width: mediaDragArea.flicking ? 2 : 0
    border.color: Theme.accent
    z: (flickOffsetY !== 0 || mediaDragArea.flicking) ? 10 : 0

    transform: Translate {
        x: mediaCard.flickOffsetX
        y: mediaCard.flickOffsetY
    }

    Behavior on flickOffsetX {
        enabled: !Theme.reduceMotion && !mediaDragArea.pressed
        SpringAnimation { spring: 4.5; damping: 0.35; epsilon: 0.25 }
    }

    Behavior on flickOffsetY {
        enabled: !Theme.reduceMotion && !mediaDragArea.pressed && !mediaFlickAnim.running
        SpringAnimation { spring: 4.5; damping: 0.35; epsilon: 0.25 }
    }

    SequentialAnimation {
        id: mediaFlickAnim
        NumberAnimation {
            target: mediaCard
            property: "flickOffsetY"
            to: -54
            duration: Theme.reduceMotion ? 0 : 140
            easing.type: Easing.OutBack
        }
        SpringAnimation {
            target: mediaCard
            property: "flickOffsetY"
            to: 0
            spring: 4.5
            damping: 0.35
            epsilon: 0.25
        }
    }

    // "2 min ago", from Unix seconds or milliseconds.
    function relativeTime(date) {
        const t = Number(date) || 0
        if (t <= 0)
            return ""
        const ms = t > 1e12 ? t : t * 1000
        const mins = Math.max(0, Math.round((Date.now() - ms) / 60000))
        if (mins < 1)
            return qsTr("Just now")
        if (mins < 60)
            return qsTr("%1 min ago").arg(mins)
        const hours = Math.round(mins / 60)
        if (hours < 24)
            return qsTr("%1 h ago").arg(hours)
        return qsTr("%1 d ago").arg(Math.round(hours / 24))
    }

    Icon {
        anchors.centerIn: parent
        visible: !thumb.visible
        width: 22; height: 22
        path: mediaCard.modelData.icon
        color: mediaCard.modelData.tint
    }
    RoundedImage {
        id: thumb
        anchors.fill: parent
        radius: Theme.rowRadius
        visible: mediaCard.hasItem && mediaCard.thumbSource !== ""
        // Decoded at the tile's size (Qt applies the screen's scale), not the
        // full photo or screenshot.
        sourceSize: Qt.size(mediaCard.width, mediaCard.height)
        source: mediaCard.thumbSource
    }
    // Keeps the labels readable over a picture.
    Rectangle {
        visible: thumb.visible
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: 52
        gradient: Gradient {
            GradientStop { position: 0.0; color: Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0) }
            GradientStop { position: 1.0; color: Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.86) }
        }
    }

    MouseArea {
        id: mediaDragArea
        anchors.fill: parent
        enabled: mediaCard.hasItem
        hoverEnabled: true
        cursorShape: enabled ? Qt.OpenHandCursor : Qt.ArrowCursor

        property real pressX: 0
        property real pressY: 0
        property real lastY: 0
        property double lastTime: 0
        property real velY: 0
        property bool dragged: false
        property bool flicking: false

        Accessible.role: Accessible.Button
        Accessible.name: mediaCard.hasItem
            ? (mediaCard.modelData.title + ": " + mediaCard.itemData.name)
            : mediaCard.modelData.title
        Accessible.onPressAction: {
            if (mediaCard.hasItem)
                AppController.activateShelfItem(mediaCard.modelData.slotKind, "open", mediaCard.targetRef)
        }

        onPressed: (mouse) => {
            pressX = mouse.x
            pressY = mouse.y
            lastY = mouse.y
            lastTime = Date.now()
            velY = 0
            dragged = false
            flicking = false
        }

        onPositionChanged: (mouse) => {
            if (!pressed || dragged || !mediaCard.hasItem)
                return
            const dx = mouse.x - pressX
            const dy = mouse.y - pressY
            const now = Date.now()
            const dt = Math.max(1, now - lastTime)
            velY = ((mouse.y - lastY) * 1000.0) / dt
            lastY = mouse.y
            lastTime = now

            if (dy < -8 && Math.abs(dy) >= Math.abs(dx) * 0.75) {
                flicking = true
                mediaCard.flickOffsetX = dx * 0.2
                mediaCard.flickOffsetY = Math.max(-68, dy * 0.65)
            } else if (!flicking && (dx * dx + dy * dy > 64)) {
                dragged = true
                mediaCard.flickOffsetX = 0
                mediaCard.flickOffsetY = 0
                AppController.startShelfDrag(
                    mediaCard.modelData.slotKind,
                    mediaCard.targetRef,
                    mediaCard.itemData.name
                )
            }
        }

        onReleased: (mouse) => {
            if (!flicking)
                return
            const dy = mouse.y - pressY
            const shouldSend = (dy < -24 && velY < -280) || (dy < -48)
            flicking = false
            dragged = true
            mediaCard.flickOffsetX = 0
            if (shouldSend && mediaCard.sendUrl.length > 0) {
                mediaFlickAnim.restart()
                mediaCard.sendRequested([mediaCard.sendUrl], "", mediaCard.itemData.name)
            } else {
                mediaCard.flickOffsetY = 0
            }
        }

        onCanceled: {
            flicking = false
            mediaCard.flickOffsetX = 0
            mediaCard.flickOffsetY = 0
        }

        onClicked: {
            if (!dragged && mediaCard.hasItem) {
                AppController.activateShelfItem(
                    mediaCard.modelData.slotKind,
                    "open",
                    mediaCard.targetRef
                )
            }
        }
    }

    // The tile's name and how long ago, bottom left.
    Column {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: 8
        Txt {
            width: parent.width
            text: mediaCard.modelData.title
            role: "bodySmall"
        }
        Txt {
            width: parent.width
            text: mediaCard.hasItem ? mediaCard.relativeTime(mediaCard.itemData.date) : mediaCard.modelData.emptyText
            role: "bodySmall"
            color: mediaCard.hasItem ? mediaCard.modelData.tint : Theme.surfaceContentVariant
        }
    }

    // Copy and Open, top right, under the pointer.
    Row {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: 4
        spacing: 2
        visible: mediaCard.hasItem && (mediaDragArea.containsMouse || copyBtn.hovered || openBtn.hovered)
        ShelfIcon {
            id: copyBtn
            iconPath: Icons.copy
            label: qsTr("Copy")
            onActivated: AppController.activateShelfItem(mediaCard.modelData.slotKind, "copy", mediaCard.targetRef)
        }
        ShelfIcon {
            id: openBtn
            iconPath: Icons.openExternal
            label: qsTr("Open")
            onActivated: AppController.activateShelfItem(mediaCard.modelData.slotKind, "open", mediaCard.targetRef)
        }
    }
}
