// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import app.g7link

// Asks what to record on a picture of the screen, which fills this window: a
// part of it to drag over, or one of the windows or monitors on it. Places
// and sizes are in the picture's pixels, whatever this window is shown at.
Window {
    id: win

    readonly property var question: {
        try { return JSON.parse(Recorder.question) || ({}) } catch (e) { return ({}) }
    }
    readonly property bool drawing: question.kind === "part"
    readonly property var spots: question.spots || []
    readonly property size picture: Qt.size(question.width || 1, question.height || 1)
    readonly property int least: question.least || 1

    property rect part: Qt.rect(0, 0, 0, 0)
    // Width by height, 0 for any.
    property real ratio: 0
    readonly property bool enough: part.width >= least && part.height >= least
    // The spot that's pointed at.
    property int current: -1
    // What's being dragged, and from where.
    property var drag: null

    readonly property var marked: drawing ? (part.width > 0 && part.height > 0 ? part : null) : spots[current] || null
    readonly property real zoom: Math.min(stage.width / picture.width, stage.height / picture.height)
    readonly property rect frame: marked ? onStage(marked) : Qt.rect(0, 0, 0, 0)

    title: qsTr("Choose what to record")
    flags: Qt.Window | Qt.FramelessWindowHint
    color: "black"
    visibility: Window.FullScreen
    // Without this it waits for a window around its Loader, and never shows.
    transientParent: null

    function bringToFront() {
        raise()
        requestActivate()
    }
    function clamp(value, least, most) { return Math.max(least, Math.min(most, value)) }
    function onStage(r) {
        return Qt.rect((stage.width - picture.width * zoom) / 2 + r.x * zoom,
                       (stage.height - picture.height * zoom) / 2 + r.y * zoom, r.width * zoom, r.height * zoom)
    }
    function onPicture(x, y) {
        return Qt.point(clamp(Math.round((x - (stage.width - picture.width * zoom) / 2) / zoom), 0, picture.width),
                        clamp(Math.round((y - (stage.height - picture.height * zoom) / 2) / zoom), 0, picture.height))
    }
    // From a corner that stays where it is to (x, y), in the shape that's chosen.
    function between(ax, ay, x, y) {
        const left = x < ax, up = y < ay
        const roomX = left ? ax : picture.width - ax
        const roomY = up ? ay : picture.height - ay
        let width = Math.min(Math.abs(x - ax), roomX)
        let height = Math.min(Math.abs(y - ay), roomY)
        if (ratio > 0) {
            width = Math.min(Math.max(width, height * ratio), roomX, roomY * ratio)
            height = width / ratio
        }
        width = Math.round(width)
        height = Math.round(height)
        return Qt.rect(left ? ax - width : ax, up ? ay - height : ay, width, height)
    }
    // An edge or a corner of the part (-1, 0 or 1 across and down), all of it
    // (0 and 0), or null beside it.
    function gripAt(x, y) {
        const near = 12
        if (!enough || x < frame.x - near || x > frame.right + near || y < frame.y - near || y > frame.bottom + near)
            return null
        const side = (at, from, to) => Math.abs(at - to) <= near ? 1 : Math.abs(at - from) <= near ? -1 : 0
        const grip = Qt.point(side(x, frame.x, frame.right), side(y, frame.y, frame.bottom))
        // One edge alone would change the shape.
        return ratio > 0 && (grip.x === 0 || grip.y === 0) ? Qt.point(0, 0) : grip
    }
    function dragTo(x, y) {
        const at = onPicture(x, y)
        const was = drag.part
        const grip = drag.grip
        if (!grip) {
            part = between(drag.from.x, drag.from.y, at.x, at.y)
        } else if (grip.x === 0 && grip.y === 0) {
            part = Qt.rect(clamp(was.x + at.x - drag.from.x, 0, picture.width - was.width),
                           clamp(was.y + at.y - drag.from.y, 0, picture.height - was.height), was.width, was.height)
        } else {
            part = between(grip.x < 0 ? was.right : was.x, grip.y < 0 ? was.bottom : was.y,
                           grip.x === 0 ? was.right : at.x, grip.y === 0 ? was.bottom : at.y)
        }
    }
    // As much of the part as the shape leaves, around the same middle.
    function reshape(ratio) {
        win.ratio = ratio
        if (ratio <= 0 || !enough)
            return
        const width = Math.min(part.width, part.height * ratio)
        const height = width / ratio
        part = Qt.rect(Math.round(part.x + (part.width - width) / 2), Math.round(part.y + (part.height - height) / 2),
                       Math.round(width), Math.round(height))
    }
    function nudge(dx, dy, resize) {
        if (!enough) {
            const x = Math.round(picture.width / 4), y = Math.round(picture.height / 4)
            part = between(x, y, picture.width - x, picture.height - y)
        } else if (resize) {
            const larger = between(part.x, part.y, Math.max(part.x + 1, part.right + dx), Math.max(part.y + 1, part.bottom + dy))
            if (larger.width >= least && larger.height >= least)
                part = larger
        } else {
            part = Qt.rect(clamp(part.x + dx, 0, picture.width - part.width),
                           clamp(part.y + dy, 0, picture.height - part.height), part.width, part.height)
        }
    }
    // The first is in front.
    function spotAt(x, y) {
        const at = onPicture(x, y)
        return spots.findIndex((s) => at.x >= s.x && at.x < s.x + s.width && at.y >= s.y && at.y < s.y + s.height)
    }
    function finish() {
        if (drawing && enough)
            Recorder.choosePart(part.x, part.y, part.width, part.height)
        else if (!drawing && current >= 0)
            Recorder.chooseSpot(current)
    }

    Component.onCompleted: {
        const before = question.part
        if (before)
            part = Qt.rect(before.x, before.y, before.width, before.height)
        Recorder.showPicture()
        bringToFront()
    }
    onClosing: (close) => {
        close.accepted = false
        Recorder.cancel()
    }
    Shortcut { sequences: [StandardKey.Cancel]; onActivated: Recorder.cancel() }

    Item {
        id: stage
        objectName: "stage"
        anchors.fill: parent
        focus: true

        Accessible.role: Accessible.Graphic
        Accessible.name: hint.text
        Accessible.description: sizeLabel.text
        Keys.onPressed: (event) => {
            const step = event.modifiers & Qt.ShiftModifier ? 10 : 1
            const dx = event.key === Qt.Key_Left ? -step : event.key === Qt.Key_Right ? step : 0
            const dy = event.key === Qt.Key_Up ? -step : event.key === Qt.Key_Down ? step : 0
            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                win.finish()
            else if (dx === 0 && dy === 0)
                return
            else if (win.drawing)
                win.nudge(dx, dy, (event.modifiers & Qt.ControlModifier) !== 0)
            else if (win.spots.length > 0)
                win.current = (Math.max(win.current, dx + dy > 0 ? -1 : 0) + (dx + dy > 0 ? 1 : -1) + win.spots.length) % win.spots.length
            event.accepted = true
        }

        VideoView {
            anchors.fill: parent
            stream: "recorder-still"
        }

        // Everything that isn't recorded is darker.
        Repeater {
            model: [
                Qt.rect(0, 0, stage.width, win.marked ? win.frame.y : stage.height),
                Qt.rect(0, win.frame.bottom, stage.width, win.marked ? stage.height - win.frame.bottom : 0),
                Qt.rect(0, win.frame.y, win.frame.x, win.frame.height),
                Qt.rect(win.frame.right, win.frame.y, stage.width - win.frame.right, win.frame.height)
            ]
            Rectangle {
                required property rect modelData
                x: modelData.x; y: modelData.y; width: modelData.width; height: modelData.height
                color: "black"
                opacity: 0.45
            }
        }
        Rectangle {
            objectName: "frame"
            visible: win.marked !== null
            x: win.frame.x - 2; y: win.frame.y - 2
            width: win.frame.width + 4; height: win.frame.height + 4
            color: "transparent"
            border.width: 2
            border.color: Theme.accent
        }
        Repeater {
            model: win.drawing && win.enough
                ? [[0, 0], [1, 0], [0, 1], [1, 1]].concat(win.ratio > 0 ? [] : [[0.5, 0], [0.5, 1], [0, 0.5], [1, 0.5]]) : []
            Rectangle {
                required property var modelData
                x: win.frame.x + win.frame.width * modelData[0] - width / 2
                y: win.frame.y + win.frame.height * modelData[1] - height / 2
                width: 10; height: 10
                radius: 5
                color: Theme.accent
                border.width: 1
                border.color: "white"
            }
        }

        MouseArea {
            id: mouse
            objectName: "mouse"
            anchors.fill: parent
            hoverEnabled: true
            readonly property var grip: win.drawing ? (win.drag ? win.drag.grip : win.gripAt(mouseX, mouseY)) : null
            cursorShape: !win.drawing ? Qt.PointingHandCursor
                : !grip ? Qt.CrossCursor
                : grip.x === 0 && grip.y === 0 ? Qt.SizeAllCursor
                : grip.y === 0 ? Qt.SizeHorCursor
                : grip.x === 0 ? Qt.SizeVerCursor
                : grip.x === grip.y ? Qt.SizeFDiagCursor : Qt.SizeBDiagCursor
            onPressed: (event) => {
                stage.forceActiveFocus()
                if (win.drawing)
                    win.drag = {
                        grip: win.gripAt(event.x, event.y), from: win.onPicture(event.x, event.y),
                        // A copy: `win.part` itself goes on changing.
                        part: Qt.rect(win.part.x, win.part.y, win.part.width, win.part.height)
                    }
                else
                    win.current = win.spotAt(event.x, event.y)
            }
            onPositionChanged: (event) => {
                if (win.drag)
                    win.dragTo(event.x, event.y)
                else if (!win.drawing)
                    win.current = win.spotAt(event.x, event.y)
            }
            onReleased: {
                // A click or a slip leaves the part as it was.
                if (win.drag && !win.enough)
                    win.part = win.drag.part
                win.drag = null
            }
            onCanceled: win.drag = null
            onClicked: if (!win.drawing) win.finish()
            onDoubleClicked: if (win.drawing) win.finish()
        }

        Rectangle {
            visible: win.marked !== null
            readonly property bool above: win.frame.y > height + 12
            x: win.clamp(win.frame.x, 8, stage.width - width - 8)
            y: above ? win.frame.y - height - 8 : win.frame.y + 8
            width: sizeLabel.implicitWidth + 16
            height: 24
            radius: Theme.radiusSm
            color: Theme.surface
            Txt {
                id: sizeLabel
                objectName: "size"
                anchors.centerIn: parent
                role: "bodySmall"
                text: win.marked ? qsTr("%1 × %2").arg(win.marked.width).arg(win.marked.height) : ""
            }
        }

        Rectangle {
            id: bar
            objectName: "bar"
            // Not over the part, if there's room above it instead.
            readonly property bool high: win.drawing && win.enough && win.frame.bottom > stage.height - height - 36
                && win.frame.y > height + 60
            visible: !win.drag
            anchors.horizontalCenter: parent.horizontalCenter
            y: high ? 24 : stage.height - height - 24
            width: row.implicitWidth + 24
            height: 54
            radius: Theme.radiusXl
            color: Theme.surface
            border.width: 1
            border.color: Theme.line

            // Clicks beside the buttons aren't for the picture.
            MouseArea { anchors.fill: parent }
            Row {
                id: row
                anchors.centerIn: parent
                spacing: 12
                Txt {
                    id: hint
                    objectName: "hint"
                    anchors.verticalCenter: parent.verticalCenter
                    leftPadding: 6
                    width: Math.min(implicitWidth, stage.width / 2)
                    text: win.drawing ? qsTr("Drag over the part you want to record")
                        : win.marked && win.marked.name ? win.marked.name
                        : win.question.kind === "window" ? qsTr("Click the window you want to record")
                        : qsTr("Click the screen you want to record")
                }
                Segmented {
                    objectName: "shapes"
                    visible: win.drawing
                    anchors.verticalCenter: parent.verticalCenter
                    options: [
                        { value: "0", label: qsTr("Any shape") }, { value: String(16 / 9), label: "16:9" },
                        { value: String(9 / 16), label: "9:16" }, { value: "1", label: "1:1" }
                    ]
                    value: String(win.ratio)
                    onPicked: (value) => win.reshape(Number(value))
                }
                Button {
                    objectName: "cancel"
                    anchors.verticalCenter: parent.verticalCenter
                    variant: "text"
                    text: qsTr("Cancel")
                    onClicked: Recorder.cancel()
                }
                Button {
                    objectName: "record"
                    visible: win.drawing
                    anchors.verticalCenter: parent.verticalCenter
                    enabled: win.enough
                    iconPath: Icons.record
                    text: qsTr("Start recording")
                    onClicked: win.finish()
                }
            }
        }
    }
}
