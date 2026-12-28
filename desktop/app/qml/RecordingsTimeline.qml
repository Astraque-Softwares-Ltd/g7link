// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// A recording from its beginning to its end, as a strip of small pictures.
// What's cut out is dimmed. The ruler above goes to a place, dragging over the
// pictures chooses a part, and the grips at both ends pull them in. Zooms are
// blocks underneath.
Item {
    id: line

    property real seconds: 0
    // The parts that are cut out: `{ from, to }`, in order.
    property var gone: []
    // Where it plays.
    property real at: 0
    // The part that's chosen, `{ from, to, out }`, or null. `out`: it's one
    // that's cut out.
    property var chosen: null
    property alias zooms: lane.zooms
    // The zoom that's chosen, or -1.
    property alias zoomed: lane.chosen
    readonly property alias strip: strip
    readonly property real first: gone.length > 0 && gone[0].from <= 0 ? gone[0].to : 0
    readonly property real last: {
        const end = gone.length > 0 ? gone[gone.length - 1] : null
        return end && end.to >= seconds - 0.001 ? end.from : seconds
    }

    signal sought(real at)
    signal chose(var part)
    signal began(real at)
    signal finished(real at)
    signal zoomChosen(int n)
    signal zoomPut(int n, real from, real to)

    readonly property int grip: 10
    readonly property real span: Math.max(1, width - 2 * grip)

    implicitHeight: ruler.height + 56 + 6 + lane.height

    function xOf(at) { return grip + (seconds > 0 ? at / seconds : 0) * span }
    function timeAt(x) { return Math.max(0, Math.min(1, (x - grip) / span)) * seconds }
    // The places close to `at` that are likely meant: where cuts begin and
    // end, and the playhead.
    function near(at, head) {
        const places = gone.reduce((all, part) => all.concat([part.from, part.to]), [0, seconds])
        if (head)
            places.push(line.at)
        const reach = 6 * seconds / span
        return places.reduce((best, place) => Math.abs(place - at) < Math.min(reach, best === at ? reach : Math.abs(best - at)) ? place : best, at)
    }
    function depthText(depth) { return lane.depthText(depth) }
    function time(seconds) {
        const two = (n) => String(n).padStart(2, "0")
        const whole = Math.floor(seconds)
        const rest = two(Math.floor(whole / 60) % 60) + ":" + two(whole % 60)
        return whole >= 3600 ? Math.floor(whole / 3600) + ":" + rest : rest
    }

    // ---- The ruler ----
    Item {
        id: ruler
        objectName: "ruler"
        width: parent.width
        height: 27

        readonly property real step: {
            const steps = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200]
            const least = 64 * line.seconds / line.span
            return steps.find((step) => step >= least) || Math.ceil(least / 7200) * 7200
        }
        Repeater {
            model: line.seconds > 0 ? Math.floor(line.seconds / ruler.step) + 1 : 0
            Txt {
                required property int index
                readonly property real middle: line.xOf(index * ruler.step)
                // Not cut off at the end, nor on top of it.
                visible: middle + width / 2 <= ruler.width
                x: Math.max(line.grip, middle - width / 2)
                role: "caption"
                muted: true
                text: line.time(index * ruler.step)
            }
        }
        MouseArea {
            anchors.fill: parent
            preventStealing: true
            onPressed: (mouse) => line.sought(line.timeAt(mouse.x))
            onPositionChanged: (mouse) => line.sought(line.timeAt(mouse.x))
        }
    }

    // ---- The pictures ----
    Item {
        id: strip
        objectName: "strip"
        x: line.grip
        anchors.top: ruler.bottom
        width: line.span
        height: 56
        clip: true

        Rectangle { anchors.fill: parent; color: Theme.raised }
        VideoView {
            id: pictures
            stream: "recorder-strip"
            width: Math.max(1, frameSize.width)
            height: Math.max(1, frameSize.height)
            transform: Scale {
                xScale: strip.width / pictures.width
                yScale: strip.height / pictures.height
            }
        }
        Repeater {
            model: line.gone
            Rectangle {
                required property var modelData
                objectName: "gone"
                x: line.xOf(modelData.from) - line.grip
                width: line.xOf(modelData.to) - line.xOf(modelData.from)
                height: strip.height
                color: Theme.surface
                opacity: 0.82
            }
        }
        Rectangle {
            objectName: "chosen"
            visible: line.chosen !== null
            x: line.chosen ? line.xOf(line.chosen.from) - line.grip : 0
            width: line.chosen ? Math.max(2, line.xOf(line.chosen.to) - line.xOf(line.chosen.from)) : 0
            height: strip.height
            color: Qt.alpha(Theme.accent, 0.22)
            border.width: 2
            border.color: Theme.accent
        }
        MouseArea {
            id: chooser
            property real from: 0
            property bool dragged: false
            anchors.fill: parent
            preventStealing: true
            onPressed: (mouse) => {
                dragged = false
                from = line.near(line.timeAt(mouse.x + line.grip), true)
            }
            onPositionChanged: (mouse) => {
                const to = line.near(line.timeAt(mouse.x + line.grip), false)
                if (!dragged && Math.abs(line.xOf(to) - line.xOf(from)) < 4)
                    return
                dragged = true
                line.chose({ from: Math.min(from, to), to: Math.max(from, to), out: false })
                line.sought(to)
            }
            onClicked: (mouse) => {
                if (dragged)
                    return
                const at = line.timeAt(mouse.x + line.grip)
                const part = line.gone.find((part) => at >= part.from && at < part.to)
                line.chose(part ? { from: part.from, to: part.to, out: true } : null)
                if (!part)
                    line.sought(at)
            }
        }
    }
    Rectangle {
        anchors.fill: strip
        color: "transparent"
        border.width: 1
        border.color: Theme.line
    }

    // ---- The ends ----
    component Grip: Rectangle {
        id: end
        // Where it is while it's pulled; -1 when it isn't.
        property real pulled: -1
        property bool first: true
        readonly property real place: pulled >= 0 ? pulled : first ? line.first : line.last
        signal dropped(real at)
        x: first ? line.xOf(place) - width : line.xOf(place)
        anchors.top: strip.top
        anchors.bottom: strip.bottom
        width: line.grip
        topLeftRadius: first ? Theme.radiusSm : 0
        bottomLeftRadius: first ? Theme.radiusSm : 0
        topRightRadius: first ? 0 : Theme.radiusSm
        bottomRightRadius: first ? 0 : Theme.radiusSm
        color: Theme.accent
        Rectangle {
            anchors.centerIn: parent
            width: 2; height: 16; radius: 1
            color: Theme.accentContent
        }
        MouseArea {
            anchors.fill: parent
            anchors.leftMargin: end.first ? -4 : 0
            anchors.rightMargin: end.first ? 0 : -4
            preventStealing: true
            cursorShape: Qt.SizeHorCursor
            onPressed: end.pulled = end.place
            onPositionChanged: (mouse) => {
                const x = mapToItem(line, mouse.x, 0).x
                const at = line.timeAt(x)
                end.pulled = end.first ? Math.min(at, line.last) : Math.max(at, line.first)
                line.sought(end.pulled)
            }
            onReleased: {
                const at = end.pulled
                const moved = Math.abs(at - (end.first ? line.first : line.last)) > 0.001
                end.pulled = -1
                if (moved)
                    end.dropped(at)
            }
            onCanceled: end.pulled = -1
        }
    }
    Grip { objectName: "beginning"; onDropped: (at) => line.began(at) }
    Grip { objectName: "end"; first: false; onDropped: (at) => line.finished(at) }

    // ---- The zooms ----
    // Their room stays when there are none, so that nothing moves under the
    // mouse when they're turned off.
    RecordingsZooms {
        id: lane
        objectName: "zooms"
        line: line
        anchors.bottom: parent.bottom
        width: parent.width
        height: 22
        onChose: (n) => line.zoomChosen(n)
        onPut: (n, from, to) => line.zoomPut(n, from, to)
    }

    // ---- The playhead ----
    Rectangle {
        objectName: "playhead"
        x: line.xOf(line.at) - 1
        y: 21
        width: 2
        height: parent.height - y - (lane.zooms.length > 0 ? 0 : lane.height + 6)
        color: Theme.surfaceContent
        Rectangle {
            anchors.horizontalCenter: parent.horizontalCenter
            y: -4
            width: 10; height: 10; radius: 5
            color: Theme.surfaceContent
        }
    }
}
