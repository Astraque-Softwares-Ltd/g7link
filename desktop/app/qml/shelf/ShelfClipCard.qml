// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// What's on the clipboard: click to copy it again, drag it out, or flick it
// up to send it to the phone.
Rectangle {
    id: clipCard
    required property var clipData
    readonly property bool hasClip: clipData !== null && clipData !== undefined
    readonly property string clipId: hasClip ? (clipData.id || "") : ""
    readonly property bool isImage: hasClip && clipData.kind === "image"

    signal sendRequested(var urls, string text, string label, string clipId)

    property real flickOffsetX: 0
    property real flickOffsetY: 0

    height: isImage ? 76 : Theme.rowHeight
    radius: Theme.rowRadius
    color: clipDragArea.containsMouse ? Theme.selection : Theme.raised
    border.width: clipDragArea.flicking ? 2 : 0
    border.color: Theme.accent
    z: (flickOffsetY !== 0 || clipDragArea.flicking) ? 10 : 0

    transform: Translate {
        x: clipCard.flickOffsetX
        y: clipCard.flickOffsetY
    }

    Behavior on flickOffsetX {
        enabled: !Theme.reduceMotion && !clipDragArea.pressed
        SpringAnimation { spring: 4.5; damping: 0.35; epsilon: 0.25 }
    }

    Behavior on flickOffsetY {
        enabled: !Theme.reduceMotion && !clipDragArea.pressed && !clipFlickAnim.running
        SpringAnimation { spring: 4.5; damping: 0.35; epsilon: 0.25 }
    }

    SequentialAnimation {
        id: clipFlickAnim
        NumberAnimation {
            target: clipCard
            property: "flickOffsetY"
            to: -54
            duration: Theme.reduceMotion ? 0 : 140
            easing.type: Easing.OutBack
        }
        SpringAnimation {
            target: clipCard
            property: "flickOffsetY"
            to: 0
            spring: 4.5
            damping: 0.35
            epsilon: 0.25
        }
    }

    Icon {
        id: clipGlyph
        x: 8
        anchors.verticalCenter: parent.verticalCenter
        width: 16; height: 16
        path: Icons.clipboard
        color: Theme.tintLavender
    }
    RoundedImage {
        anchors.left: clipGlyph.right
        anchors.leftMargin: 10
        anchors.right: clipActions.left
        anchors.rightMargin: 8
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.margins: 6
        radius: Theme.radiusXs
        fillMode: Image.PreserveAspectFit
        visible: clipCard.isImage
        source: clipCard.isImage && clipCard.clipData.imageDataUrl ? clipCard.clipData.imageDataUrl : ""
    }
    Txt {
        anchors.left: clipGlyph.right
        anchors.leftMargin: 10
        anchors.right: clipActions.left
        anchors.rightMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        visible: !clipCard.isImage
        text: clipCard.hasClip ? String(clipCard.clipData.text || "").replace(/\s+/g, " ") : qsTr("Empty")
        role: "bodySmall"
        muted: !clipCard.hasClip
    }

    MouseArea {
        id: clipDragArea
        anchors.fill: parent
        enabled: clipCard.hasClip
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
        Accessible.name: clipCard.hasClip
            ? qsTr("Current clip: %1").arg(clipCard.clipData.text)
            : qsTr("Clipboard is empty")
        Accessible.onPressAction: {
            if (clipCard.hasClip)
                AppController.activateShelfItem("clip", "copy", clipCard.clipId)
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
            if (!pressed || dragged || !clipCard.hasClip)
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
                clipCard.flickOffsetX = dx * 0.2
                clipCard.flickOffsetY = Math.max(-68, dy * 0.65)
            } else if (!flicking && (dx * dx + dy * dy > 64)) {
                dragged = true
                clipCard.flickOffsetX = 0
                clipCard.flickOffsetY = 0
                AppController.startShelfDrag(
                    "clip",
                    clipCard.clipId,
                    clipCard.clipData.text || ""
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
            clipCard.flickOffsetX = 0
            if (shouldSend && clipCard.isImage && clipCard.clipId.length > 0) {
                clipFlickAnim.restart()
                clipCard.sendRequested([], "", qsTr("the copied image"), clipCard.clipId)
            } else if (shouldSend && (clipCard.clipData.text || "").length > 0) {
                clipFlickAnim.restart()
                clipCard.sendRequested([], clipCard.clipData.text || "", qsTr("the copied text"), "")
            } else {
                clipCard.flickOffsetY = 0
            }
        }

        onCanceled: {
            flicking = false
            clipCard.flickOffsetX = 0
            clipCard.flickOffsetY = 0
        }

        onClicked: {
            if (!dragged && clipCard.hasClip) {
                AppController.activateShelfItem("clip", "copy", clipCard.clipId)
            }
        }
    }

    Row {
        id: clipActions
        anchors.right: parent.right
        anchors.rightMargin: 4
        anchors.verticalCenter: parent.verticalCenter
        spacing: 2
        visible: clipCard.hasClip
        ShelfIcon {
            visible: clipCard.hasClip
                && ((clipCard.clipData.text || "").length > 0 || (clipCard.isImage && clipCard.clipId.length > 0))
            iconPath: Icons.send
            label: qsTr("Send to phone")
            onActivated: {
                clipFlickAnim.restart()
                if (clipCard.isImage)
                    clipCard.sendRequested([], "", qsTr("the copied image"), clipCard.clipId)
                else
                    clipCard.sendRequested([], clipCard.clipData.text || "", qsTr("the copied text"), "")
            }
        }
        ShelfIcon {
            iconPath: Icons.copy
            label: qsTr("Copy")
            onActivated: AppController.activateShelfItem("clip", "copy", clipCard.clipId)
        }
    }
}
