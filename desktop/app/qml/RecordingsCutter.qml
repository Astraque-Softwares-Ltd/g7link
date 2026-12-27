// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// One recording, to watch it and to cut parts out of it. Nothing changes in
// the file before it's saved.
FocusScope {
    id: cutter

    // `Takes.current`.
    property var take: ({})
    readonly property real seconds: take.seconds || 0
    readonly property var gone: take.gone || []
    readonly property bool changed: gone.length > 0
    readonly property bool making: Takes.making >= 0
    property real at: 0
    property var chosen: null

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
    // To tenths of a second.
    function time(seconds) {
        const tenths = Math.floor(seconds * 10 + 0.001)
        return timeline.time(Math.floor(tenths / 10)) + "." + tenths % 10
    }

    onTakeChanged: if (!take.path) chosen = null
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
        else if (event.key === Qt.Key_Delete || event.key === Qt.Key_Backspace)
            cutOrPutBack()
        else if (event.key === Qt.Key_Escape && chosen)
            chosen = null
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
                objectName: "kept"
                anchors.verticalCenter: parent.verticalCenter
                visible: cutter.changed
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
            Button {
                objectName: "cut"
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
        onSought: (at) => { cutter.forceActiveFocus(); cutter.go(at) }
        onChose: (part) => { cutter.forceActiveFocus(); cutter.chosen = part }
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
