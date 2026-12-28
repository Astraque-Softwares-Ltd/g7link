// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// One recording, to watch it, to cut parts out of it and to zoom in. Nothing
// changes in the file before it's saved.
FocusScope {
    id: cutter

    // `Takes.current`.
    property var take: ({})
    readonly property real seconds: take.seconds || 0
    readonly property var gone: take.gone || []
    readonly property var zooms: take.zooms || []
    readonly property bool changed: take.changed === true
    readonly property bool making: Takes.making >= 0
    property real at: 0
    property var chosen: null
    // The zoom that's chosen, or -1.
    property int zoomed: -1
    readonly property var zoom: zooms[zoomed] || null
    // One that's added here is chosen once it's there.
    property real wanted: -1
    property int zoomCount: 0
    readonly property bool roomy: width > 760

    signal renameAsked
    signal discarded

    function go(to) {
        at = Math.max(0, Math.min(seconds, to))
        Takes.go(at)
    }
    function step(pictures) {
        Takes.goBy(pictures)
        settle.restart()
    }
    // Marks where the chosen part begins, or ends.
    function mark(begins) {
        const other = chosen && !chosen.out ? (begins ? chosen.to : chosen.from) : (begins ? seconds : 0)
        const from = begins ? at : Math.min(other, at)
        const to = begins ? Math.max(other, at) : at
        chosen = to > from ? { from: from, to: to, out: false } : null
    }
    function cutOrPutBack() {
        if (!chosen || making)
            return
        if (chosen.out)
            Takes.putBack((chosen.from + chosen.to) / 2)
        else
            Takes.cut(chosen.from, chosen.to)
        chosen = null
    }
    function zoomAt(at) { return zooms.findIndex((zoom) => at >= zoom.from - 0.001 && at < zoom.to) }
    function choose(n) {
        chosen = null
        zoomed = n
        showZoom()
    }
    // Goes to where the chosen zoom is all the way in, unless it's there.
    function showZoom() {
        const shown = zooms[zoomed]
        if (!shown)
            return
        const isIn = Math.min(shown.from + 1, (shown.from + shown.to) / 2)
        if (at < isIn || at >= shown.to)
            go(isIn)
    }
    // Zooms in where it plays, or in the chosen part.
    function zoomIn() {
        if (making)
            return
        const part = chosen && !chosen.out ? chosen : { from: at, to: at }
        const there = zoomAt(part.from)
        if (there >= 0) {
            choose(there)
            return
        }
        wanted = part.from
        Takes.zoom(part.from, part.to)
        chosen = null
    }
    function unzoom() {
        if (!zoom || making)
            return
        Takes.unzoom(zoomed)
        zoomed = -1
    }
    // By a quarter, to the next whole one.
    function deepen(more) {
        if (!zoom || making)
            return
        const quarters = zoom.depth * 4
        const next = more ? Math.floor(quarters + 1.01) : Math.ceil(quarters - 1.01)
        Takes.deepen(zoomed, Math.max(5, Math.min(16, next)) / 4)
    }
    // To tenths of a second.
    function time(seconds) {
        const tenths = Math.floor(seconds * 10 + 0.001)
        return timeline.time(Math.floor(tenths / 10)) + "." + tenths % 10
    }

    onChosenChanged: if (chosen) zoomed = -1
    onTakeChanged: if (!take.path) chosen = null
    onZoomsChanged: {
        // Another number of them: it may be another one now.
        if (zooms.length !== zoomCount)
            zoomed = -1
        zoomCount = zooms.length
        const there = wanted >= 0 ? zoomAt(wanted) : -1
        wanted = -1
        if (there >= 0)
            choose(there)
    }
    Keys.onPressed: (event) => {
        const jump = event.modifiers & Qt.ShiftModifier
        event.accepted = true
        if (event.key === Qt.Key_Space)
            Takes.play(!Takes.playing)
        else if (event.key === Qt.Key_Left)
            jump ? go(at - 5) : step(-1)
        else if (event.key === Qt.Key_Right)
            jump ? go(at + 5) : step(1)
        else if (event.key === Qt.Key_Home)
            go(timeline.first)
        else if (event.key === Qt.Key_End)
            go(timeline.last)
        else if (event.key === Qt.Key_I)
            mark(true)
        else if (event.key === Qt.Key_O)
            mark(false)
        else if (event.key === Qt.Key_Z && !(event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier)))
            zoomIn()
        else if ((event.key === Qt.Key_Plus || event.key === Qt.Key_Equal || event.key === Qt.Key_Minus) && zoom)
            deepen(event.key !== Qt.Key_Minus)
        else if (event.key === Qt.Key_Delete || event.key === Qt.Key_Backspace)
            zoom ? unzoom() : cutOrPutBack()
        else if (event.key === Qt.Key_Escape && (chosen || zoom)) {
            chosen = null
            zoomed = -1
        }
        else
            event.accepted = false
    }
    Shortcut { sequences: [StandardKey.Undo]; enabled: cutter.visible && !cutter.making; onActivated: Takes.undo() }
    Shortcut { sequences: [StandardKey.Redo, "Ctrl+Shift+Z"]; enabled: cutter.visible && !cutter.making; onActivated: Takes.redo() }
    Shortcut { sequences: [StandardKey.Save]; enabled: cutter.visible && cutter.changed && !cutter.making; onActivated: Takes.save(false) }

    Timer {
        interval: 33
        repeat: true
        running: Takes.playing && cutter.visible
        onTriggered: cutter.at = Takes.at()
        // Where it stopped.
        onRunningChanged: if (!running) cutter.at = Takes.at()
    }
    Timer { id: settle; interval: 40; onTriggered: cutter.at = Takes.at() }

    Item {
        id: stage
        anchors.top: parent.top
        anchors.bottom: controls.top
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottomMargin: 10

        Rectangle {
            anchors.fill: parent
            radius: Theme.radiusMd
            color: "black"
        }
        VideoView {
            id: picture
            objectName: "picture"
            anchors.fill: parent
            anchors.margins: 1
            stream: "recorder-take"
        }
        Spinner {
            anchors.centerIn: parent
            visible: Takes.opening
        }
        TapHandler {
            onTapped: {
                cutter.forceActiveFocus()
                Takes.play(!Takes.playing)
            }
        }
        HoverHandler {
            enabled: pan.enabled
            cursorShape: pan.active ? Qt.ClosedHandCursor : Qt.OpenHandCursor
        }
        // Moves what the chosen zoom shows.
        DragHandler {
            id: pan
            property point last
            target: null
            enabled: cutter.zoom !== null && !cutter.making
            onActiveChanged: {
                if (active) {
                    last = Qt.point(0, 0)
                    cutter.forceActiveFocus()
                    if (Takes.playing)
                        Takes.play(false)
                    cutter.showZoom()
                } else {
                    Takes.letGo()
                }
            }
            onTranslationChanged: {
                const seen = picture.pictureRect()
                if (!active || seen.width <= 0 || seen.height <= 0)
                    return
                const [x, y] = [activeTranslation.x - last.x, activeTranslation.y - last.y]
                last = Qt.point(activeTranslation.x, activeTranslation.y)
                Takes.pan(cutter.zoomed, -x / seen.width, -y / seen.height)
            }
        }
    }

    Item {
        id: controls
        anchors.bottom: timeline.top
        anchors.bottomMargin: 6
        width: parent.width
        height: 34

        Row {
            anchors.verticalCenter: parent.verticalCenter
            spacing: 6
            IconButton {
                objectName: "play"
                anchors.verticalCenter: parent.verticalCenter
                iconPath: Takes.playing ? Icons.pause : Icons.play
                label: Takes.playing ? qsTr("Pause") : qsTr("Play")
                onClicked: Takes.play(!Takes.playing)
            }
            Txt {
                objectName: "time"
                anchors.verticalCenter: parent.verticalCenter
                role: "code"
                text: qsTr("%1 / %2").arg(cutter.time(cutter.at)).arg(cutter.time(cutter.seconds))
            }
        }
        Row {
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            enabled: !cutter.making
            spacing: 6
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                visible: auto.visible && cutter.roomy
                role: "bodySmall"
                muted: true
                text: auto.label
            }
            Toggle {
                id: auto
                objectName: "auto"
                anchors.verticalCenter: parent.verticalCenter
                visible: cutter.take.pointer === true
                label: qsTr("Auto-zoom")
                checked: cutter.take.auto === true
                onToggled: (on) => Takes.autoZoom(on)
            }
            Item { visible: auto.visible; width: 4; height: 1 }
            Txt {
                objectName: "kept"
                anchors.verticalCenter: parent.verticalCenter
                visible: cutter.gone.length > 0 && (cutter.roomy || !cutter.zoom)
                rightPadding: 6
                role: "bodySmall"
                muted: true
                text: qsTr("New length: %1").arg(cutter.time(cutter.take.kept || 0))
            }
            IconButton {
                objectName: "undo"
                enabled: cutter.take.canUndo === true
                iconPath: Icons.undo
                label: qsTr("Undo")
                onClicked: Takes.undo()
            }
            IconButton {
                objectName: "redo"
                enabled: cutter.take.canRedo === true
                iconPath: Icons.redo
                label: qsTr("Redo")
                onClicked: Takes.redo()
            }
            IconButton {
                objectName: "shallower"
                visible: cutter.zoom !== null
                enabled: visible && cutter.zoom.depth > 1.25
                iconPath: Icons.zoomOut
                label: qsTr("Zoom in less")
                onClicked: cutter.deepen(false)
            }
            Txt {
                objectName: "depth"
                anchors.verticalCenter: parent.verticalCenter
                visible: cutter.zoom !== null
                role: "code"
                text: visible ? timeline.depthText(cutter.zoom.depth) : ""
            }
            IconButton {
                objectName: "deeper"
                visible: cutter.zoom !== null
                enabled: visible && cutter.zoom.depth < 4
                iconPath: Icons.zoomIn
                label: qsTr("Zoom in more")
                onClicked: cutter.deepen(true)
            }
            IconButton {
                objectName: "follow"
                visible: cutter.zoom !== null && cutter.take.pointer === true
                enabled: visible && !cutter.zoom.follows
                checked: visible && cutter.zoom.follows
                iconPath: Icons.mouse
                label: qsTr("Follow the pointer")
                onClicked: Takes.follow(cutter.zoomed)
            }
            Button {
                objectName: "unzoom"
                visible: cutter.zoom !== null
                size: "sm"
                variant: "tonal"
                anchors.verticalCenter: parent.verticalCenter
                iconPath: Icons.close
                text: qsTr("Remove")
                onClicked: cutter.unzoom()
            }
            IconButton {
                objectName: "zoomIn"
                visible: cutter.zoom === null
                iconPath: Icons.zoomIn
                label: qsTr("Zoom in here")
                onClicked: cutter.zoomIn()
            }
            Button {
                objectName: "cut"
                visible: cutter.zoom === null
                size: "sm"
                variant: "tonal"
                anchors.verticalCenter: parent.verticalCenter
                enabled: cutter.chosen !== null
                iconPath: cutter.chosen && cutter.chosen.out ? Icons.refresh : Icons.scissors
                text: cutter.chosen && cutter.chosen.out ? qsTr("Put back") : qsTr("Cut out")
                onClicked: cutter.cutOrPutBack()
            }
        }
    }

    RecordingsTimeline {
        id: timeline
        objectName: "timeline"
        anchors.bottom: actions.top
        anchors.bottomMargin: 12
        width: parent.width
        enabled: !cutter.making
        seconds: cutter.seconds
        gone: cutter.gone
        at: cutter.at
        chosen: cutter.chosen
        zooms: cutter.zooms
        zoomed: cutter.zoomed
        onZoomChosen: (n) => { cutter.forceActiveFocus(); cutter.choose(n) }
        onZoomPut: (n, from, to) => { Takes.putZoom(n, from, to); cutter.showZoom() }
        onSought: (at) => { cutter.forceActiveFocus(); cutter.go(at) }
        onChose: (part) => { cutter.forceActiveFocus(); cutter.zoomed = -1; cutter.chosen = part }
        onBegan: (at) => { cutter.chosen = null; Takes.beginAt(at) }
        onFinished: (at) => { cutter.chosen = null; Takes.endAt(at) }

        Accessible.role: Accessible.Slider
        Accessible.name: qsTr("Timeline")
        Accessible.description: cutter.time(cutter.at)
        Accessible.onIncreaseAction: cutter.go(cutter.at + 1)
        Accessible.onDecreaseAction: cutter.go(cutter.at - 1)
    }

    Item {
        id: actions
        anchors.bottom: parent.bottom
        width: parent.width
        height: 34

        Row {
            visible: !cutter.making
            spacing: 8
            Button {
                objectName: "save"
                enabled: cutter.changed
                text: qsTr("Save")
                onClicked: Takes.save(false)
            }
            Button {
                objectName: "saveCopy"
                variant: "tonal"
                enabled: cutter.changed
                text: qsTr("Save a copy")
                onClicked: Takes.save(true)
            }
            Txt {
                objectName: "hint"
                anchors.verticalCenter: parent.verticalCenter
                leftPadding: 6
                width: Math.max(0, Math.min(implicitWidth, cutter.width - x - tools.width - 12))
                role: "bodySmall"
                muted: true
                text: Takes.said.length > 0 ? Takes.said
                    : cutter.zoom ? qsTr("Drag the picture to choose what it shows")
                    : cutter.chosen ? "" : qsTr("Drag over the pictures to choose a part")
            }
        }
        Row {
            visible: cutter.making
            anchors.verticalCenter: parent.verticalCenter
            spacing: 12
            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: 220; height: 6; radius: 3
                color: Theme.selection
                Rectangle {
                    objectName: "progress"
                    width: parent.width * Math.max(0, Math.min(1, Takes.making))
                    height: parent.height
                    radius: 3
                    color: Theme.accent
                }
            }
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                role: "bodySmall"
                muted: true
                text: qsTr("Saving, %1%").arg(Math.floor(Math.max(0, Takes.making) * 100))
            }
            Button {
                objectName: "stopMaking"
                size: "sm"
                variant: "text"
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Cancel")
                onClicked: Takes.stopMaking()
            }
        }
        Row {
            id: tools
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            enabled: !cutter.making
            spacing: 2
            IconButton {
                objectName: "rename"
                iconPath: Icons.edit
                label: qsTr("Rename")
                onClicked: cutter.renameAsked()
            }
            IconButton {
                id: copyFile
                objectName: "copy"
                iconPath: Icons.copy
                label: qsTr("Copy the video")
                doneLabel: qsTr("Copied")
                onClicked: if (Takes.copy(JSON.stringify([cutter.take.path]))) flashDone()
            }
            IconButton {
                objectName: "folder"
                iconPath: Icons.folder
                label: qsTr("Show in folder")
                onClicked: Takes.showInFolder(cutter.take.path)
            }
            IconButton {
                objectName: "outside"
                iconPath: Icons.openExternal
                label: qsTr("Open in the video player")
                onClicked: Takes.playOutside(cutter.take.path)
            }
            IconButton {
                objectName: "trash"
                iconPath: Icons.trash
                label: qsTr("Move to the trash")
                onClicked: cutter.discarded()
            }
        }
    }
}
