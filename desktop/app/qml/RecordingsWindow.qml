// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import app.g7link

// This PC's screen recordings: all of them, or one that's open for cutting.
Window {
    id: win

    signal closed

    readonly property var entries: {
        try { return JSON.parse(Takes.list) || [] } catch (e) { return [] }
    }
    readonly property var take: {
        try { return JSON.parse(Takes.current) || ({}) } catch (e) { return ({}) }
    }
    readonly property bool cutting: (take.path || "").length > 0 || Takes.opening
    readonly property bool maximized: visibility === Window.Maximized || visibility === Window.FullScreen

    title: qsTr("Screen Recordings")
    flags: Qt.Window | Qt.FramelessWindowHint
    color: "transparent"
    // What fits a small screen too.
    width: Math.min(980, Screen.desktopAvailableWidth - 40)
    height: Math.min(680, Screen.desktopAvailableHeight - 40)
    minimumWidth: 560
    minimumHeight: 420
    visible: true
    // Without this it waits for a window around its Loader, and never shows.
    transientParent: null

    // Another one, not how the last one went.
    function record() {
        Recorder.seen()
        Recorder.open()
    }
    function toggleMaximized() {
        win.visibility = win.maximized ? Window.Windowed : Window.Maximized
    }
    function bringToFront() {
        raise()
        requestActivate()
    }
    // It was asked for, maybe again: with one recording, or for all.
    function bringUp() {
        if (Takes.wanted.length > 0 && take.path !== Takes.wanted)
            open(Takes.wanted)
        bringToFront()
    }
    function open(path) {
        cutter.at = 0
        cutter.chosen = null
        Takes.openTake(path, (width - 52) / 56)
        cutter.forceActiveFocus()
    }
    function back() {
        Takes.closeTake()
        grid.forceActiveFocus()
    }
    function discard(paths) {
        if (paths.includes(take.path))
            back()
        if (!Takes.discard(JSON.stringify(paths)))
            noTrash.open()
    }
    function rename(entry) {
        naming.path = entry.path
        naming.trouble = ""
        newName.text = entry.name
        naming.open()
        newName.input.forceActiveFocus()
        newName.input.selectAll()
    }
    function openMenu(entry, at) {
        const where = grid.mapToItem(menu, at.x, at.y)
        const paths = grid.meant(entry.path)
        menu.actions = [
            { label: qsTr("Open"), icon: Icons.play, run: () => win.open(entry.path) },
            { label: qsTr("Open in the video player"), icon: Icons.openExternal, run: () => Takes.playOutside(entry.path) },
            { label: qsTr("Show in folder"), icon: Icons.folder, run: () => Takes.showInFolder(entry.path) },
            { label: qsTr("Copy"), icon: Icons.copy, run: () => Takes.copy(JSON.stringify(paths)) },
            { label: qsTr("Rename"), icon: Icons.edit, keys: "F2", run: () => win.rename(entry) },
            { label: grid.picked.includes(entry.path) ? qsTr("Deselect") : qsTr("Select"), icon: Icons.check,
              run: () => grid.pick(entry.path) },
            { label: qsTr("Move to the trash"), icon: Icons.trash, keys: "Del", run: () => win.discard(paths) }
        ]
        menu.openAt(where.x, where.y, where.y > height * 0.6, where.x > width * 0.7)
    }

    Component.onCompleted: {
        Takes.look()
        if (Takes.wanted.length > 0)
            open(Takes.wanted)
    }
    // Files may have come or gone meanwhile.
    onActiveChanged: if (active) Takes.look()
    onVisibleChanged: if (!visible) Takes.play(false)
    onClosing: {
        Takes.closeTake()
        win.closed()
    }
    onCuttingChanged: if (!cutting) grid.forceActiveFocus()
    // GNOME puts a window that only shows itself behind the one in front.
    property bool broughtForward: false
    Connections {
        target: win
        enabled: !win.broughtForward
        function onFrameSwapped() {
            win.broughtForward = true
            win.bringToFront()
        }
    }

    Shortcut {
        sequences: [StandardKey.Cancel]
        enabled: !menu.opened && !naming.opened && !noTrash.opened
                 && !(win.cutting ? cutter.chosen !== null : grid.picked.length > 0)
        onActivated: win.cutting ? win.back() : win.close()
    }
    Shortcut { sequences: [StandardKey.Close]; onActivated: win.close() }

    Rectangle {
        id: panel
        anchors.fill: parent
        radius: win.maximized ? 0 : Theme.radiusXl
        color: Theme.surface
        border.width: win.maximized ? 0 : 1
        border.color: Theme.line

        Item {
            id: titleBar
            width: parent.width
            height: Theme.topBarHeight
            DragHandler {
                target: null
                onActiveChanged: if (active) win.startSystemMove()
            }
            TapHandler { onDoubleTapped: win.toggleMaximized() }
            Row {
                x: win.cutting ? 10 : 18
                anchors.verticalCenter: parent.verticalCenter
                spacing: win.cutting ? 6 : 10
                IconButton {
                    objectName: "back"
                    visible: win.cutting
                    anchors.verticalCenter: parent.verticalCenter
                    iconPath: Icons.back
                    label: qsTr("All recordings")
                    onClicked: win.back()
                }
                Icon {
                    visible: !win.cutting
                    anchors.verticalCenter: parent.verticalCenter
                    width: 16; height: 16
                    path: Icons.video
                    color: Theme.tintRed
                }
                Txt {
                    objectName: "title"
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, Math.max(0, record.x - x - parent.x - 12))
                    elide: Text.ElideMiddle
                    weight: 500
                    text: win.cutting && win.take.name ? win.take.name : win.title
                }
            }
            Button {
                id: record
                objectName: "record"
                visible: !win.cutting && win.entries.length > 0
                anchors.right: captions.left
                anchors.rightMargin: 6
                anchors.verticalCenter: parent.verticalCenter
                size: "sm"
                variant: "tonal"
                iconPath: Icons.record
                text: qsTr("Record")
                onClicked: win.record()
            }
            CaptionButtons {
                id: captions
                anchors.right: parent.right
                window: win
            }
        }

        RecordingsGrid {
            id: grid
            objectName: "grid"
            visible: !win.cutting
            focus: !win.cutting
            anchors.top: titleBar.bottom
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 1
            width: parent.width
            entries: win.entries
            menuOpen: menu.opened
            onOpened: (path) => win.open(path)
            onMenuAsked: (entry, at) => win.openMenu(entry, at)
            onRenameAsked: (entry) => win.rename(entry)
            onDiscarded: (paths) => win.discard(paths)
            onRecordAsked: win.record()
        }
        RecordingsCutter {
            id: cutter
            objectName: "cutter"
            visible: win.cutting
            focus: win.cutting
            anchors.top: titleBar.bottom
            anchors.bottom: parent.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.margins: 16
            anchors.topMargin: 0
            take: win.take
            onRenameAsked: win.rename(win.take)
            onDiscarded: win.discard([win.take.path])
        }
    }

    component Edge: MouseArea {
        required property int edges
        visible: !win.maximized
        acceptedButtons: Qt.LeftButton
        onPressed: win.startSystemResize(edges)
    }
    Edge { edges: Qt.LeftEdge; width: 5; height: parent.height; cursorShape: Qt.SizeHorCursor }
    Edge { edges: Qt.RightEdge; x: parent.width - width; width: 5; height: parent.height; cursorShape: Qt.SizeHorCursor }
    Edge { edges: Qt.TopEdge; width: parent.width; height: 4; cursorShape: Qt.SizeVerCursor }
    Edge { edges: Qt.BottomEdge; y: parent.height - height; width: parent.width; height: 5; cursorShape: Qt.SizeVerCursor }
    Edge { edges: Qt.TopEdge | Qt.LeftEdge; width: 8; height: 8; cursorShape: Qt.SizeFDiagCursor }
    Edge { edges: Qt.TopEdge | Qt.RightEdge; x: parent.width - width; width: 8; height: 8; cursorShape: Qt.SizeBDiagCursor }
    Edge { edges: Qt.BottomEdge | Qt.LeftEdge; y: parent.height - height; width: 12; height: 12; cursorShape: Qt.SizeBDiagCursor }
    Edge { edges: Qt.BottomEdge | Qt.RightEdge; x: parent.width - width; y: parent.height - height; width: 12; height: 12; cursorShape: Qt.SizeFDiagCursor }

    PopupMenu {
        id: menu
        objectName: "menu"
        anchors.fill: parent
        panelWidth: 260
        topInset: titleBar.height
        onOpenedChanged: if (!opened && !naming.opened) (win.cutting ? cutter : grid).forceActiveFocus()
    }

    Sheet {
        id: naming
        objectName: "naming"
        property string path
        property string trouble
        cardWidth: 400
        onOpenedChanged: if (!opened) (win.cutting ? cutter : grid).forceActiveFocus()

        function done() {
            trouble = Takes.rename(path, newName.text.trim())
            if (trouble.length === 0)
                close()
        }
        Column {
            width: parent.width
            spacing: 12
            Txt { role: "title"; text: qsTr("Rename") }
            Field {
                id: newName
                objectName: "newName"
                width: parent.width
                placeholder: qsTr("Name")
                onAccepted: naming.done()
            }
            Txt {
                objectName: "namingTrouble"
                visible: text.length > 0
                width: parent.width
                role: "bodySmall"
                color: Theme.error
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
                text: naming.trouble
            }
            Row {
                anchors.right: parent.right
                spacing: 8
                Button { variant: "text"; text: qsTr("Cancel"); onClicked: naming.close() }
                Button {
                    objectName: "nameIt"
                    enabled: newName.text.trim().length > 0
                    text: qsTr("Rename")
                    onClicked: naming.done()
                }
            }
        }
    }
    Sheet {
        id: noTrash
        objectName: "noTrash"
        cardWidth: 400
        Column {
            width: parent.width
            spacing: 14
            Txt {
                width: parent.width
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
                text: qsTr("It couldn't be moved to the trash. It may be on a disk without one.")
            }
            Button { anchors.right: parent.right; text: qsTr("OK"); onClicked: noTrash.close() }
        }
    }
}
