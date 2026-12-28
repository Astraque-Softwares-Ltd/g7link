// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The recordings, newest first, each with a picture out of it. A click opens
// one; Ctrl and a click choose several, which can be joined in the order they
// were chosen in.
FocusScope {
    id: grid

    property var entries: []
    // The chosen ones' paths, in order.
    property var picked: []
    readonly property bool making: Takes.making >= 0
    readonly property alias view: view

    signal opened(string path)
    signal menuAsked(var entry, point at)
    signal renameAsked(var entry)
    signal discarded(var paths)
    signal recordAsked
    // The menu is there: what its button is called would lie over it.
    property bool menuOpen: false

    function pick(path) {
        picked = picked.includes(path) ? picked.filter((other) => other !== path) : picked.concat([path])
    }
    // What an action is about: all that's chosen, or the one it's asked for on.
    function meant(path) { return picked.includes(path) ? picked : [path] }

    function lasts(seconds) {
        const two = (n) => String(n).padStart(2, "0")
        const whole = Math.max(1, Math.round(seconds))
        const hours = Math.floor(whole / 3600)
        const minutes = Math.floor(whole / 60) % 60
        return hours > 0 ? hours + ":" + two(minutes) + ":" + two(whole % 60) : minutes + ":" + two(whole % 60)
    }
    function fileSize(bytes) {
        const mb = bytes / 1000000
        return mb >= 1000 ? qsTr("%1 GB").arg((mb / 1000).toFixed(1))
             : mb >= 10 ? qsTr("%1 MB").arg(Math.round(mb)) : qsTr("%1 MB").arg(Math.max(0.1, mb).toFixed(1))
    }
    function when(ms) {
        const date = new Date(ms)
        const today = new Date()
        const yesterday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1)
        const time = date.toLocaleTimeString(Qt.locale(), Locale.ShortFormat)
        if (date.toDateString() === today.toDateString())
            return qsTr("Today, %1").arg(time)
        if (date.toDateString() === yesterday.toDateString())
            return qsTr("Yesterday, %1").arg(time)
        return date.toLocaleDateString(Qt.locale(), Locale.ShortFormat)
    }

    // Only those that are still there stay chosen, and the list stays where
    // it was.
    property real wasAt: 0
    onEntriesChanged: {
        const there = picked.filter((path) => entries.some((entry) => entry.path === path))
        if (there.length !== picked.length)
            picked = there
        const at = wasAt
        Qt.callLater(() => {
            view.contentY = Math.max(0, Math.min(at, view.contentHeight - view.height))
        })
    }

    GridView {
        id: view
        objectName: "view"
        readonly property int columns: Math.max(1, Math.floor(width / 236))
        anchors.fill: parent
        anchors.leftMargin: 16
        anchors.rightMargin: 16
        focus: true
        clip: true
        activeFocusOnTab: true
        keyNavigationEnabled: true
        boundsBehavior: Flickable.StopAtBounds
        cellWidth: Math.floor(width / columns)
        cellHeight: Math.round((cellWidth - 12) * 9 / 16) + 62
        bottomMargin: bar.visible ? bar.height + 24 : 12
        model: grid.entries
        onContentYChanged: if (moving || activeFocus) grid.wasAt = contentY
        delegate: card

        Keys.onPressed: (event) => {
            const entry = grid.entries[currentIndex]
            if (!entry)
                return
            event.accepted = true
            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                grid.opened(entry.path)
            else if (event.key === Qt.Key_Space)
                grid.pick(entry.path)
            else if (event.key === Qt.Key_F2)
                grid.renameAsked(entry)
            else if (event.key === Qt.Key_Delete)
                grid.discarded(grid.meant(entry.path))
            else if (event.key === Qt.Key_Menu)
                grid.menuAsked(entry, currentItem.mapToItem(grid, currentItem.width / 2, currentItem.height / 2))
            else if (event.matches(StandardKey.SelectAll))
                grid.picked = grid.entries.map((entry) => entry.path)
            else if (event.key === Qt.Key_Escape && grid.picked.length > 0)
                grid.picked = []
            else
                event.accepted = false
        }

        TouchpadGlide { view: view }
    }

    Component {
        id: card
        Item {
            id: item
            required property var modelData
            required property int index
            readonly property int place: grid.picked.indexOf(modelData.path)
            readonly property bool current: GridView.isCurrentItem && view.activeFocus
            objectName: "card"
            width: view.cellWidth
            height: view.cellHeight

            Accessible.role: Accessible.ListItem
            Accessible.name: modelData.name
            Accessible.description: grid.lasts(modelData.seconds)
            Accessible.selected: place >= 0
            Accessible.onPressAction: grid.opened(modelData.path)

            function press(mouse) {
                view.currentIndex = item.index
                view.forceActiveFocus()
                if (mouse.button === Qt.RightButton)
                    grid.menuAsked(item.modelData, item.mapToItem(grid, mouse.x + 6, mouse.y + 6))
                else if ((mouse.modifiers & Qt.ControlModifier) || grid.picked.length > 0)
                    grid.pick(item.modelData.path)
                else
                    grid.opened(item.modelData.path)
            }

            Rectangle {
                id: frame
                x: 6; y: 6
                width: parent.width - 12
                height: Math.round(width * 9 / 16)
                radius: Theme.radiusMd
                color: Theme.raised

                RoundedImage {
                    anchors.fill: parent
                    radius: Theme.radiusMd
                    fillMode: Image.PreserveAspectFit
                    source: item.modelData.cover || ""
                }
                Icon {
                    anchors.centerIn: parent
                    visible: !item.modelData.cover
                    width: 26; height: 26
                    path: Icons.video
                    color: Theme.surfaceContentVariant
                }
                Rectangle {
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    anchors.margins: 8
                    width: lasting.implicitWidth + 12
                    height: 20
                    radius: Theme.radiusXs
                    color: Qt.rgba(0, 0, 0, 0.66)
                    Txt {
                        id: lasting
                        objectName: "lasts"
                        anchors.centerIn: parent
                        role: "caption"
                        color: "white"
                        text: grid.lasts(item.modelData.seconds)
                    }
                }
                // Its place among those that will be joined.
                Rectangle {
                    objectName: "place"
                    visible: item.place >= 0
                    x: 8; y: 8
                    width: 24; height: 24; radius: 12
                    color: Theme.accent
                    Txt {
                        anchors.centerIn: parent
                        role: "bodySmall"
                        weight: 600
                        color: Theme.accentContent
                        text: item.place + 1
                    }
                }
                Rectangle {
                    anchors.fill: parent
                    radius: parent.radius
                    color: "transparent"
                    border.width: item.place >= 0 || item.current ? 2 : 1
                    border.color: item.place >= 0 ? Theme.accent : item.current ? Theme.focusRing
                                : mouse.containsMouse ? Theme.outline : Theme.line
                }
            }
            Txt {
                id: name
                anchors.top: frame.bottom
                anchors.topMargin: 8
                x: 8
                width: parent.width - 16
                elide: Text.ElideMiddle
                weight: 500
                text: item.modelData.name
            }
            Txt {
                anchors.top: name.bottom
                anchors.topMargin: 1
                x: 8
                width: parent.width - 16
                role: "bodySmall"
                muted: true
                text: qsTr("%1 · %2").arg(grid.when(item.modelData.changed)).arg(grid.fileSize(item.modelData.bytes))
            }
            MouseArea {
                id: mouse
                anchors.fill: parent
                hoverEnabled: true
                acceptedButtons: Qt.LeftButton | Qt.RightButton
                cursorShape: Qt.PointingHandCursor
                onClicked: (mouse) => item.press(mouse)
            }
            IconButton {
                objectName: "more"
                visible: mouse.containsMouse || hovered || item.current
                activeFocusOnTab: false
                anchors.right: frame.right
                anchors.top: frame.top
                anchors.margins: 6
                tonal: true
                iconPath: Icons.more
                label: qsTr("More")
                tips: !grid.menuOpen
                onClicked: grid.menuAsked(item.modelData, mapToItem(grid, 0, height))
            }
        }
    }

    // ---- Nothing yet ----
    Column {
        objectName: "none"
        visible: Takes.known && grid.entries.length === 0
        anchors.centerIn: parent
        spacing: 12
        Icon {
            anchors.horizontalCenter: parent.horizontalCenter
            width: 34; height: 34
            path: Icons.video
            color: Theme.surfaceContentVariant
        }
        Txt {
            anchors.horizontalCenter: parent.horizontalCenter
            muted: true
            text: qsTr("What you record is listed here")
        }
        Button {
            objectName: "first"
            anchors.horizontalCenter: parent.horizontalCenter
            iconPath: Icons.record
            text: qsTr("Record Screen")
            onClicked: grid.recordAsked()
        }
    }

    // ---- What's chosen, being made, or to know ----
    Rectangle {
        id: bar
        objectName: "bar"
        visible: grid.picked.length > 0 || grid.making || Takes.said.length > 0
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 14
        width: Math.min(contents.implicitWidth + 24, parent.width - 32)
        height: 46
        radius: Theme.radiusLg
        color: Theme.surfaceContainerHigh
        border.width: 1
        border.color: Theme.outlineVariant

        MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }
        Row {
            id: contents
            anchors.centerIn: parent
            spacing: 8
            Txt {
                objectName: "says"
                anchors.verticalCenter: parent.verticalCenter
                leftPadding: 4
                rightPadding: 4
                width: Math.min(implicitWidth, bar.parent.width - 220)
                text: grid.making ? qsTr("Joining, %1%").arg(Math.floor(Math.max(0, Takes.making) * 100))
                    : grid.picked.length > 0 ? qsTr("%1 selected").arg(grid.picked.length) : Takes.said
            }
            Button {
                objectName: "join"
                size: "sm"
                visible: grid.picked.length > 1 && !grid.making
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Join")
                onClicked: {
                    Takes.join(JSON.stringify(grid.picked))
                    grid.picked = []
                }
            }
            IconButton {
                objectName: "copyPicked"
                visible: grid.picked.length > 0 && !grid.making
                anchors.verticalCenter: parent.verticalCenter
                iconPath: Icons.copy
                label: qsTr("Copy")
                doneLabel: qsTr("Copied")
                onClicked: if (Takes.copy(JSON.stringify(grid.picked))) flashDone()
            }
            IconButton {
                objectName: "discardPicked"
                visible: grid.picked.length > 0 && !grid.making
                anchors.verticalCenter: parent.verticalCenter
                iconPath: Icons.trash
                label: qsTr("Move to the trash")
                onClicked: grid.discarded(grid.picked)
            }
            IconButton {
                objectName: "unpick"
                visible: grid.picked.length > 0 && !grid.making
                anchors.verticalCenter: parent.verticalCenter
                iconPath: Icons.close
                label: qsTr("Clear selection")
                onClicked: grid.picked = []
            }
            Button {
                objectName: "stopJoining"
                size: "sm"
                variant: "text"
                visible: grid.making
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Cancel")
                onClicked: Takes.stopMaking()
            }
        }
    }
}
