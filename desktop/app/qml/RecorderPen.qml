// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Shapes
import QtQuick.Window
import app.g7link

// Drawing over the screen that's recorded (`Recorder.pen`). What's drawn is
// recorded because it's on the screen, and fades away by itself. Where the
// desktop shows nothing through a window, a picture of the screen is behind.
Window {
    id: win

    readonly property var pen: {
        try { return JSON.parse(Recorder.pen) || ({}) } catch (e) { return ({}) }
    }
    readonly property bool still: pen.still === true
    readonly property var wanted: ground.screen

    readonly property var colors: ["#FF3B30", "#FFCC00", "#34C759", "#0A84FF", "#FFFFFF"]
    readonly property color ink: colors[pen.color] || colors[0]
    property real thickness: 5
    // The one being drawn.
    property var stroke: null

    title: qsTr("Drawing on the screen")
    flags: Qt.Window | Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint
    color: still ? "black" : "transparent"
    // Not over the desktop's panels, which would go away for a full screen.
    visibility: still ? Window.FullScreen : Window.Maximized
    // Without this it waits for a window around its Loader, and never shows.
    transientParent: null

    function begin(x, y) {
        stroke = strokeComponent.createObject(paper, { color: ink, thickness: thickness, path: [Qt.point(x, y)] })
        draw(x + 0.1, y)
    }
    function draw(x, y) {
        const last = stroke.path[stroke.path.length - 1]
        if (stroke.path.length < 2 || Math.hypot(x - last.x, y - last.y) >= 1.5)
            stroke.path = stroke.path.concat(Qt.point(x, y))
    }
    function end() {
        if (stroke)
            stroke.fading = true
        stroke = null
    }
    function wipe() {
        for (const drawn of paper.children)
            drawn.destroy()
        stroke = null
    }

    RecorderGround { id: ground }

    Component.onCompleted: {
        if (wanted)
            screen = wanted
        if (still)
            Recorder.showBehind()
    }
    // A desktop may put it on another screen; it can't refuse this.
    Timer {
        interval: 150
        running: win.visible && !win.still && win.wanted !== null && win.screen.name !== win.wanted.name
        onTriggered: {
            win.visibility = Window.Hidden
            win.screen = win.wanted
            win.visibility = Window.FullScreen
        }
    }
    property bool broughtForward: false
    onFrameSwapped: {
        if (!broughtForward) {
            broughtForward = true
            raise()
            requestActivate()
        }
    }
    onClosing: Recorder.draw(false)

    VideoView {
        objectName: "still"
        readonly property real zoom: win.wanted ? 1 / ground.scaleOf(win.wanted) : 1
        visible: win.still
        stream: win.still ? "recorder-pen" : ""
        x: win.wanted ? (ground.part.x - win.wanted.virtualX) * zoom : 0
        y: win.wanted ? (ground.part.y - win.wanted.virtualY) * zoom : 0
        width: win.wanted ? ground.part.width * zoom : win.width
        height: win.wanted ? ground.part.height * zoom : win.height
    }

    Item {
        id: paper
        objectName: "paper"
        anchors.fill: parent
    }

    MouseArea {
        id: hand
        objectName: "hand"
        anchors.fill: parent
        focus: true
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        cursorShape: Qt.CrossCursor
        Accessible.role: Accessible.Canvas
        Accessible.name: qsTr("Drag to draw. Escape ends drawing.")
        onPressed: (mouse) => mouse.button === Qt.LeftButton ? win.begin(mouse.x, mouse.y) : win.wipe()
        onPositionChanged: (mouse) => { if (win.stroke) win.draw(mouse.x, mouse.y) }
        onReleased: win.end()
        onCanceled: win.end()
        onWheel: (wheel) => {
            win.thickness = Math.max(2, Math.min(24, win.thickness * Math.pow(1.2, wheel.angleDelta.y / 120)))
        }
        Keys.onPressed: (event) => {
            const color = event.key - Qt.Key_1
            if (event.key === Qt.Key_Escape)
                Recorder.draw(false)
            else if (event.key === Qt.Key_Delete || event.key === Qt.Key_Backspace)
                win.wipe()
            else if (color >= 0 && color < win.colors.length)
                Recorder.choosePen(color)
            else
                return
            event.accepted = true
        }
    }

    Component {
        id: strokeComponent
        Shape {
            id: drawn
            property color color
            property real thickness
            property var path: []
            // It's finished, and stays a while.
            property bool fading: false
            anchors.fill: parent
            preferredRendererType: Shape.CurveRenderer
            ShapePath {
                strokeColor: drawn.color
                strokeWidth: drawn.thickness
                fillColor: "transparent"
                capStyle: ShapePath.RoundCap
                joinStyle: ShapePath.RoundJoin
                PathPolyline { path: drawn.path }
            }
            SequentialAnimation {
                running: drawn.fading
                PauseAnimation { duration: 3000 }
                NumberAnimation { target: drawn; property: "opacity"; to: 0; duration: 700 }
                ScriptAction { script: drawn.destroy() }
            }
        }
    }
}
