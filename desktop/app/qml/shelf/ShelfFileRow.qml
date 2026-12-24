// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// A received file on the Shelf: click to open it, drag it out, or flick it
// up to send it to the phone.
Rectangle {
    id: fileRowCard
    required property var modelData
    height: Theme.rowHeight
    radius: Theme.rowRadius
    color: fileHover.hovered ? Theme.selection : Theme.raised
    border.width: fileRowDrag.flicking ? 2 : 0
    border.color: Theme.accent
    z: (flickOffsetY !== 0 || fileRowDrag.flicking) ? 10 : 0

    property real flickOffsetX: 0
    property real flickOffsetY: 0

    signal sendRequested(var urls, string text, string label)

    function formatBytes(bytes) {
        const b = Number(bytes) || 0
        const locale = Qt.locale()
        if (b < 1024)
            return qsTr("%1 B").arg(b)
        if (b < 1024 * 1024)
            return qsTr("%1 KB").arg(locale.toString(b / 1024, "f", 1))
        if (b < 1024 * 1024 * 1024)
            return qsTr("%1 MB").arg(locale.toString(b / (1024 * 1024), "f", 1))
        return qsTr("%1 GB").arg(locale.toString(b / (1024 * 1024 * 1024), "f", 2))
    }

    HoverHandler { id: fileHover }

    transform: Translate {
        x: fileRowCard.flickOffsetX
        y: fileRowCard.flickOffsetY
    }

    Behavior on flickOffsetX {
        enabled: !Theme.reduceMotion && !fileRowDrag.pressed
        SpringAnimation { spring: 4.5; damping: 0.35; epsilon: 0.25 }
    }

    Behavior on flickOffsetY {
        enabled: !Theme.reduceMotion && !fileRowDrag.pressed && !fileFlickAnim.running
        SpringAnimation { spring: 4.5; damping: 0.35; epsilon: 0.25 }
    }

    SequentialAnimation {
        id: fileFlickAnim
        NumberAnimation {
            target: fileRowCard
            property: "flickOffsetY"
            to: -54
            duration: Theme.reduceMotion ? 0 : 140
            easing.type: Easing.OutBack
        }
        SpringAnimation {
            target: fileRowCard
            property: "flickOffsetY"
            to: 0
            spring: 4.5
            damping: 0.35
            epsilon: 0.25
        }
    }

    MouseArea {
        id: fileRowDrag
        anchors.left: parent.left
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.right: fileActions.visible ? fileActions.left : parent.right
        hoverEnabled: true
        cursorShape: Qt.OpenHandCursor

        property real pressX: 0
        property real pressY: 0
        property real lastY: 0
        property double lastTime: 0
        property real velY: 0
        property bool dragged: false
        property bool flicking: false

        Accessible.role: Accessible.Button
        Accessible.name: fileRowCard.modelData.name
        Accessible.onPressAction: AppController.activateShelfItem("file", "open", fileRowCard.modelData.path)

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
            if (!pressed || dragged)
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
                fileRowCard.flickOffsetX = dx * 0.2
                fileRowCard.flickOffsetY = Math.max(-68, dy * 0.65)
            } else if (!flicking && (dx * dx + dy * dy > 64)) {
                dragged = true
                fileRowCard.flickOffsetX = 0
                fileRowCard.flickOffsetY = 0
                AppController.startShelfDrag("file", fileRowCard.modelData.path, fileRowCard.modelData.name)
            }
        }

        onReleased: (mouse) => {
            if (!flicking)
                return
            const dy = mouse.y - pressY
            const shouldSend = (dy < -24 && velY < -280) || (dy < -48)
            flicking = false
            dragged = true
            fileRowCard.flickOffsetX = 0
            if (shouldSend && fileRowCard.modelData.path && fileRowCard.modelData.path.length > 0) {
                fileFlickAnim.restart()
                fileRowCard.sendRequested([fileRowCard.modelData.path], "", fileRowCard.modelData.name)
            } else {
                fileRowCard.flickOffsetY = 0
            }
        }

        onCanceled: {
            flicking = false
            fileRowCard.flickOffsetX = 0
            fileRowCard.flickOffsetY = 0
        }

        onClicked: {
            if (!dragged)
                AppController.activateShelfItem("file", "open", fileRowCard.modelData.path)
        }
    }

    Icon {
        id: fileGlyph
        x: 8
        anchors.verticalCenter: parent.verticalCenter
        width: 16; height: 16
        path: Icons.folder
        color: Theme.tintAmber
    }
    Txt {
        id: fileName
        anchors.left: fileGlyph.right
        anchors.leftMargin: 10
        anchors.verticalCenter: parent.verticalCenter
        width: Math.min(implicitWidth, (fileActions.visible ? fileActions.x : parent.width - 8) - x - 8 - Math.min(fileSize.implicitWidth + 8, 70))
        text: fileRowCard.modelData.name
        role: "bodySmall"
    }
    Txt {
        id: fileSize
        anchors.left: fileName.right
        anchors.leftMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        width: Math.max(0, (fileActions.visible ? fileActions.x : parent.width - 8) - x - 8)
        text: fileRowCard.formatBytes(fileRowCard.modelData.size)
        role: "bodySmall"
        muted: true
    }

    // Send, Open and Show in folder, under the pointer.
    Row {
        id: fileActions
        anchors.right: parent.right
        anchors.rightMargin: 4
        anchors.verticalCenter: parent.verticalCenter
        spacing: 2
        visible: fileHover.hovered

        ShelfIcon {
            iconPath: Icons.send
            label: qsTr("Send to phone")
            onActivated: {
                fileFlickAnim.restart()
                fileRowCard.sendRequested([fileRowCard.modelData.path], "", fileRowCard.modelData.name)
            }
        }
        ShelfIcon {
            iconPath: Icons.openExternal
            label: qsTr("Open")
            onActivated: AppController.activateShelfItem("file", "open", fileRowCard.modelData.path)
        }
        ShelfIcon {
            iconPath: Icons.folder
            label: qsTr("Show in folder")
            onActivated: AppController.activateShelfItem("file", "reveal", fileRowCard.modelData.path)
        }
    }
}
