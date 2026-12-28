// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The zooms of a recording, as blocks under its pictures. A click chooses one,
// dragging moves it, and its ends stretch it, as far as the others let it.
Item {
    id: lane

    // The RecordingsTimeline it belongs to.
    required property var line
    // `{ from, to, depth, follows }`, in order.
    property var zooms: []
    // The one that's chosen, or -1.
    property int chosen: -1

    signal chose(int n)
    signal put(int n, real from, real to)

    // Seconds; shorter ones would go out before they're in.
    readonly property real shortest: 1

    function depthText(depth) {
        const tenths = Math.round(depth * 10)
        return qsTr("%1×").arg(Number(tenths / 10).toLocaleString(Qt.locale(), "f", tenths % 10 === 0 ? 0 : 1))
    }

    Repeater {
        model: lane.zooms.length
        Rectangle {
            id: block
            required property int index
            objectName: "zoom"

            readonly property var zoom: lane.zooms[index] || { from: 0, to: 0, depth: 1, follows: false }
            readonly property bool on: index === lane.chosen
            readonly property real least: index > 0 ? lane.zooms[index - 1].to : 0
            readonly property real most: index + 1 < lane.zooms.length ? lane.zooms[index + 1].from : lane.line.seconds
            // Where it is while it's dragged.
            property var held: null
            readonly property real from: held ? held.from : zoom.from
            readonly property real to: held ? held.to : zoom.to

            x: lane.line.xOf(from) - lane.x
            width: Math.max(6, lane.line.xOf(to) - lane.line.xOf(from))
            height: lane.height
            radius: Theme.radiusSm
            color: on ? Theme.accent : Qt.alpha(Theme.accent, grab.containsMouse ? 0.4 : 0.28)
            border.width: 1
            border.color: Theme.accent

            Accessible.role: Accessible.Button
            Accessible.name: qsTr("Zoom at %1").arg(lane.line.time(zoom.from))
            Accessible.onPressAction: lane.chose(index)

            Txt {
                anchors.centerIn: parent
                visible: implicitWidth + 16 < parent.width
                role: "caption"
                color: block.on ? Theme.accentContent : Theme.surfaceContent
                text: lane.depthText(block.zoom.depth)
            }
            MouseArea {
                id: grab
                // "from", "to", or "all" of it.
                property string part: "all"
                property real pressedAt: 0
                readonly property real edge: Math.min(8, block.width / 4)

                function partAt(x) { return x < edge ? "from" : x > width - edge ? "to" : "all" }

                anchors.fill: parent
                hoverEnabled: true
                preventStealing: true
                cursorShape: part === "all" ? Qt.PointingHandCursor : Qt.SizeHorCursor
                onPressed: (mouse) => {
                    part = partAt(mouse.x)
                    pressedAt = lane.line.timeAt(mapToItem(lane.line, mouse.x, 0).x)
                    lane.chose(block.index)
                }
                onPositionChanged: (mouse) => {
                    if (!pressed) {
                        part = partAt(mouse.x)
                        return
                    }
                    const by = lane.line.timeAt(mapToItem(lane.line, mouse.x, 0).x) - pressedAt
                    if (!block.held && Math.abs(by) * lane.line.span < 3 * lane.line.seconds)
                        return
                    const { from, to } = block.zoom
                    const within = (at, low, high) => Math.max(low, Math.min(high, at))
                    if (part === "from") {
                        block.held = { from: within(lane.line.near(from + by, true), block.least, to - lane.shortest), to: to }
                    } else if (part === "to") {
                        block.held = { from: from, to: within(lane.line.near(to + by, true), from + lane.shortest, block.most) }
                    } else {
                        const start = within(from + by, block.least, block.most - (to - from))
                        block.held = { from: start, to: start + to - from }
                    }
                }
                onReleased: {
                    const held = block.held
                    block.held = null
                    if (held)
                        lane.put(block.index, held.from, held.to)
                }
                onCanceled: block.held = null
            }
        }
    }
}
