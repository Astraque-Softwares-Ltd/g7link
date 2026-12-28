// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

Item {
    id: root
    width: 400
    height: 300

    Component {
        id: notesComponent
        RecorderNotes {}
    }

    TestCase {
        name: "RecorderNotes"
        when: windowShown

        property var win: null

        function item(name) {
            const found = findChild(win.contentItem, name)
            verify(found, name)
            return found
        }
        function open(text, setup) {
            Recorder.asks = []
            Recorder.written = text || ""
            Recorder.setup = JSON.stringify(Object.assign({ what: "window", notesSize: 20, notesSpeed: 0 }, setup))
            Recorder.notesOpen = true
            win = createTemporaryObject(notesComponent, root)
            verify(win)
            waitForRendering(win.contentItem, 500)
            tryVerify(() => win.active)
        }
        function shoot(name) {
            if (typeof shotDir === "string" && shotDir.length > 0) {
                wait(200)
                grabImage(win.contentItem).save(shotDir + "/notes-" + name + ".png")
            }
        }
        function cleanup() {
            Recorder.phase = "idle"
            Recorder.apart = false
            Recorder.ground = ""
            Recorder.keeps = true
            Recorder.notesOpen = false
            // What it still saves as it goes isn't the next test's.
            if (win)
                win.destroy()
            tryVerify(() => !win)
        }
        function kept() { return Recorder.asks.filter((a) => a[0] === "keepNotes").map((a) => a[1]) }

        function test_what_is_typed_is_kept() {
            open()
            verify(item("hint").visible)
            shoot("empty")
            verify(item("notes").activeFocus)
            for (const letter of "Hello")
                keyClick(letter)
            verify(!item("hint").visible)
            compare(kept().length, 0, "not at every letter")
            tryVerify(() => kept().length === 1, 2000)
            compare(kept()[0], "Hello")
            // What was typed last isn't lost either.
            keyClick("!")
            win.close()
            verify(!Recorder.notesOpen)
            win.destroy()
            tryVerify(() => Recorder.written === "Hello!", 1000)
        }

        function test_opening_them_saves_nothing() {
            open("One\nTwo")
            compare(item("notes").text, "One\nTwo")
            wait(1000)
            compare(kept().length, 0)
        }

        function test_it_says_when_they_cant_be_saved() {
            open()
            Recorder.keeps = false
            verify(!item("warning").visible)
            keyClick("a")
            tryVerify(() => item("warning").visible, 2000)
            verify(!item("warning").truncated)
            Recorder.keeps = true
            keyClick("b")
            tryVerify(() => !item("warning").visible, 2000)
            compare(Recorder.written, "ab")
        }

        function test_they_are_never_in_the_video() {
            open("Hello", { what: "screen" })
            verify(item("warning").visible)
            verify(!item("warning").truncated)
            shoot("screen")
            for (const phase of ["countdown", "recording"]) {
                Recorder.phase = phase
                verify(!win.visible, phase)
            }
            Recorder.phase = "paused"
            verify(win.visible)
            verify(item("warning").visible)
            // A window's or the camera's video can't have them.
            Recorder.apart = true
            verify(!item("warning").visible)
            Recorder.phase = "recording"
            verify(win.visible)
            // Neither can another screen's.
            Recorder.apart = false
            verify(!win.visible)
            const s = Qt.application.screens[0]
            const part = { x: s.virtualX, y: s.virtualY, width: s.width, height: s.height, pixels: false }
            Recorder.ground = JSON.stringify(part)
            verify(!win.visible, "this one is recorded")
        }

        function test_they_roll_by_while_it_records() {
            open("A line\n".repeat(80), { notesSpeed: 5 })
            Recorder.apart = true
            const page = item("page")
            page.contentY = 300
            wait(100)
            compare(page.contentY, 300, "not before")
            Recorder.phase = "countdown"
            compare(page.contentY, 0, "from the top")
            Recorder.phase = "recording"
            tryVerify(() => page.contentY > 3, 2000)
            shoot("rolling")
            Recorder.phase = "paused"
            const at = page.contentY
            wait(100)
            compare(page.contentY, at)
            Recorder.phase = "recording"
            tryVerify(() => page.contentY > at, 2000)
            verify(page.contentY < 200, "it goes on where it was")
            // Off is off.
            Recorder.setup = JSON.stringify({ what: "window", notesSize: 20, notesSpeed: 0 })
            const still = page.contentY
            wait(100)
            compare(page.contentY, still)
        }

        function test_the_speed_can_be_tried() {
            open("A line\n".repeat(80), { notesSpeed: 10 })
            const page = item("page")
            mouseClick(item("try"))
            tryVerify(() => page.contentY > 3, 2000)
            mouseClick(item("try"))
            const at = page.contentY
            wait(100)
            compare(page.contentY, at)
            // It stops at the end, and begins again from there.
            page.contentY = page.contentHeight - page.height - 1
            mouseClick(item("try"))
            verify(page.contentY < 100)
            page.contentY = page.contentHeight - page.height - 2
            tryVerify(() => !win.trying, 2000)
        }

        function test_size_and_speed() {
            open("Hello", { notesSpeed: 3 })
            compare(item("notes").font.pixelSize, 20)
            item("size").forceActiveFocus()
            keyClick(Qt.Key_Right)
            compare(Recorder.last(), ["setNotesLook", 22, 3])
            item("speed").forceActiveFocus()
            keyClick(Qt.Key_Left)
            compare(Recorder.last(), ["setNotesLook", 20, 2])
            keyClick(Qt.Key_Minus, Qt.ControlModifier)
            compare(Recorder.last(), ["setNotesLook", 18, 3])
            keyClick(Qt.Key_Escape)
            verify(!Recorder.notesOpen)
        }
    }
}
