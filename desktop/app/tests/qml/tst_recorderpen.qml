// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

Item {
    id: root
    width: 400
    height: 300

    Component {
        id: penComponent
        RecorderPen {}
    }
    Component {
        id: groundComponent
        RecorderGround {}
    }

    TestCase {
        name: "RecorderPen"
        when: windowShown

        property var win: null

        function item(name) { return findChild(win.contentItem, name) }
        function strokes() { return Array.from(item("paper").children) }
        function open(pen, part) {
            Recorder.asks = []
            Recorder.ground = part ? JSON.stringify(part) : ""
            Recorder.pen = JSON.stringify(Object.assign({ color: 0, still: false }, pen))
            win = createTemporaryObject(penComponent, root)
            verify(win)
            tryVerify(() => win.width > 200 && win.height > 200)
            waitForRendering(win.contentItem, 500)
            tryVerify(() => win.active)
        }
        function drag(points) {
            const hand = item("hand")
            mousePress(hand, points[0][0], points[0][1])
            for (const [x, y] of points)
                mouseMove(hand, x, y)
            mouseRelease(hand, points[points.length - 1][0], points[points.length - 1][1])
        }
        function cleanup() {
            Recorder.pen = ""
            Recorder.ground = ""
            win = null
        }

        function test_what_is_drawn_fades_away() {
            open({})
            compare(win.visibility, Window.Maximized)
            compare(win.color.a, 0)
            drag([[40, 40], [80, 90], [140, 60]])
            compare(strokes().length, 1)
            compare(strokes()[0].path[0], Qt.point(40, 40))
            compare(strokes()[0].path[strokes()[0].path.length - 1], Qt.point(140, 60))
            verify(Qt.colorEqual(strokes()[0].color, win.colors[0]))
            // A click leaves a dot.
            drag([[200, 100]])
            compare(strokes()[1].path.length, 2)
            compare(strokes()[1].opacity, 1)
            tryVerify(() => strokes().length === 0, 6000)
        }

        function test_colors_thickness_and_wiping() {
            open({ color: 3 })
            drag([[40, 40], [80, 90]])
            verify(Qt.colorEqual(strokes()[0].color, win.colors[3]))
            keyClick(Qt.Key_2)
            compare(Recorder.last(), ["choosePen", 1])
            keyClick(Qt.Key_6)
            compare(Recorder.asks.length, 1, "there are five")
            const before = win.thickness
            mouseWheel(item("hand"), 50, 50, 0, 120)
            verify(win.thickness > before)
            for (let i = 0; i < 40; i++)
                mouseWheel(item("hand"), 50, 50, 0, -120)
            compare(win.thickness, 2)
            mouseClick(item("hand"), 50, 50, Qt.RightButton)
            tryVerify(() => strokes().length === 0, 500)
        }

        function test_escape_ends_it() {
            open({})
            keyClick(Qt.Key_Escape)
            compare(Recorder.last(), ["draw", false])
        }

        function test_a_picture_is_behind_where_windows_cant_be_seen_through() {
            const s = Qt.application.screens[0]
            const part = { x: s.virtualX + 10, y: s.virtualY + 20, width: s.width / 2, height: s.height / 2, pixels: false }
            open({ still: true }, part)
            compare(win.visibility, Window.FullScreen)
            compare(win.color.a, 1)
            compare(win.wanted, s)
            verify(Recorder.asks.some((a) => a[0] === "showBehind"))
            const still = item("still")
            compare([still.x, still.y, still.width, still.height], [10, 20, s.width / 2, s.height / 2])
        }

        // On X11 a part is measured in the screen's own pixels.
        function test_a_part_is_found_on_a_scaled_screen() {
            const ground = createTemporaryObject(groundComponent, root)
            const screen = { virtualX: 0, virtualY: 0, width: 100, height: 100, devicePixelRatio: 2 }
            const part = { x: 150, y: 10, width: 20, height: 20 }
            verify(!ground.holds(screen, Object.assign({ pixels: false }, part)))
            verify(ground.holds(screen, Object.assign({ pixels: true }, part)))
        }
    }
}
