// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// Choosing what to record on a picture of the screen: a part by dragging or
// with the keyboard, or one of its windows. The picture is twice the size of
// what it's shown at, as on a high-density screen, with room beside it.
Item {
    id: root
    width: 200
    height: 200

    Component { id: pickerComponent; RecorderPicker { visibility: Window.Windowed; width: 1000; height: 600 } }

    TestCase {
        name: "RecorderPicker"
        when: windowShown

        property var win: null

        function open(extra) {
            Recorder.question = JSON.stringify(Object.assign({
                number: 1, kind: "part", width: 1600, height: 1200, least: 64
            }, extra || {}))
            Recorder.asks = []
            win = createTemporaryObject(pickerComponent, root)
            verify(win)
            tryVerify(() => win.zoom === 0.5)
            waitForRendering(win.contentItem, 200)
            // It's 800 x 600 now, 100 from the left.
            compare(Recorder.asks[0], ["showPicture"])
            Recorder.asks = []
        }
        function item(name) {
            const found = findChild(win, name)
            verify(found, name)
            return found
        }
        function drag(x, y, toX, toY) {
            const area = item("mouse")
            mousePress(area, x, y)
            mouseMove(area, (x + toX) / 2, (y + toY) / 2)
            mouseMove(area, toX, toY)
            mouseRelease(area, toX, toY)
        }
        function part() { return [win.part.x, win.part.y, win.part.width, win.part.height].join(" ") }
        function shoot(name) {
            if (shotDir.length > 0) {
                wait(200)
                grabImage(win.contentItem).save(shotDir + "/picker-" + name + ".png")
            }
        }
        function cleanup() { Recorder.question = "" }

        function test_a_part_is_dragged_moved_and_resized() {
            open()
            verify(!item("record").enabled)
            shoot("empty")
            drag(200, 100, 500, 300)
            compare(part(), "200 200 600 400")
            compare(item("size").text, "600 × 400")
            verify(item("size").visible)
            verify(item("record").enabled)
            shoot("part")
            // All of it, and never past the edge.
            drag(300, 200, 350, 210)
            compare(part(), "300 220 600 400")
            drag(300, 200, 10, 10)
            compare(part(), "0 0 600 400")
            // Its corner, its edge, and past the edge on the other side.
            drag(400, 200, 450, 250)
            compare(part(), "0 0 700 500")
            drag(450, 100, 420, 180)
            compare(part(), "0 0 640 500")
            drag(200, 250, 200, 900)
            compare(part(), "0 0 640 1200")
            // A click beside it changes nothing.
            mouseClick(item("mouse"), 700, 100)
            compare(part(), "0 0 640 1200")
            mouseClick(item("record"))
            compare(Recorder.last(), ["choosePart", 0, 0, 640, 1200])
        }

        function test_it_begins_with_the_last_part_and_keeps_a_shape() {
            open({ part: { x: 400, y: 200, width: 800, height: 800 } })
            compare(part(), "400 200 800 800")
            win.reshape(16 / 9)
            compare(part(), "400 375 800 450")
            shoot("shape")
            // An edge moves all of it: only the corners change its size.
            drag(300, 250, 310, 250)
            compare(part(), "420 375 800 450")
            drag(710, 412, 900, 420)
            compare(win.part.x + win.part.width, 1600)
            verify(Math.abs(win.part.width / win.part.height - 16 / 9) < 0.01)
            win.reshape(1)
            compare(win.part.width, win.part.height)
            win.reshape(0)
            drag(850, 20, 890, 580)
            compare(part(), "1500 40 80 1120")
        }

        function test_the_keyboard_is_enough() {
            open()
            keyClick(Qt.Key_Right)
            compare(part(), "400 300 800 600")
            keyClick(Qt.Key_Right)
            keyClick(Qt.Key_Up, Qt.ShiftModifier)
            compare(part(), "401 290 800 600")
            keyClick(Qt.Key_Left, Qt.ControlModifier | Qt.ShiftModifier)
            keyClick(Qt.Key_Down, Qt.ControlModifier)
            compare(part(), "401 290 790 601")
            keyClick(Qt.Key_Return)
            compare(Recorder.last(), ["choosePart", 401, 290, 790, 601])
            keyClick(Qt.Key_Escape)
            compare(Recorder.last(), ["cancel"])
        }

        function test_the_window_in_front_is_the_one_clicked() {
            open({ kind: "window", spots: [
                { x: 200, y: 200, width: 600, height: 400, name: "Editor" }, { x: 0, y: 0, width: 1600, height: 1200, name: "Browser" }
            ] })
            verify(!item("record").visible && !item("shapes").visible)
            win.current = -1
            compare(item("hint").text, "Click the window you want to record")
            mouseMove(item("mouse"), 300, 200)
            compare(item("hint").text, "Editor")
            shoot("window")
            mouseMove(item("mouse"), 800, 500)
            compare(item("hint").text, "Browser")
            mouseMove(item("mouse"), 20, 20)
            mouseClick(item("mouse"), 300, 200)
            compare(Recorder.last(), ["chooseSpot", 0])
            keyClick(Qt.Key_Down)
            compare(item("hint").text, "Browser")
            keyClick(Qt.Key_Down)
            keyClick(Qt.Key_Up)
            keyClick(Qt.Key_Return)
            compare(Recorder.last(), ["chooseSpot", 1])
            mouseClick(item("cancel"))
            compare(Recorder.last(), ["cancel"])
        }

        function test_closing_it_calls_it_off() {
            open()
            win.close()
            compare(Recorder.last(), ["cancel"])
        }
    }
}
