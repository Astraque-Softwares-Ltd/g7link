// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import QtTest
import app.g7link

// The window with the screen recordings: the list, choosing and joining, and
// cutting one with the mouse and the keyboard. With G7LINK_QML_SHOTS set to a
// folder, pictures of it are saved there.
Item {
    id: root
    width: 200
    height: 200

    Component { id: windowComponent; RecordingsWindow {} }
    SignalSpy { id: closedSpy; signalName: "closed" }

    TestCase {
        name: "RecordingsWindow"
        when: windowShown

        property var win: null

        function recording(n, extra) {
            return Object.assign({
                path: "/v/" + n + ".mp4", name: "Screen recording " + n, changed: Date.now() - n * 40000000,
                seconds: 75.4 * n, bytes: 4200000 * n * n, width: 1920, height: 1080, sound: true, cover: null
            }, extra || {})
        }
        function take(extra) {
            const it = Object.assign({
                path: "/v/1.mp4", name: "Screen recording 1", width: 1920, height: 1080, seconds: 100, kept: 100,
                gone: [], zooms: [], auto: false, pointer: false, sound: true, canUndo: false, canRedo: false
            }, extra || {})
            it.changed = it.gone.length + it.zooms.length > 0
            return JSON.stringify(it)
        }
        function zoom(from, to, extra) { return Object.assign({ from: from, to: to, depth: 1.5, follows: true }, extra || {}) }
        function blocks() {
            const found = []
            for (const child of item("zooms").children) {
                if (child.objectName === "zoom")
                    found.push(child)
            }
            return found.sort((a, b) => a.index - b.index)
        }
        function open(count, current) {
            Takes.list = JSON.stringify(Array.from({ length: count }, (_, n) => recording(n + 1)))
            Takes.current = current || ""
            win = createTemporaryObject(windowComponent, root)
            verify(win)
            // Large enough for what's tested, whatever the screen is.
            win.width = 980
            win.height = 680
            settle()
            Takes.asks = []
            return win
        }
        function settle() {
            waitForPolish(win)
            waitForRendering(win.contentItem, 100)
        }
        function item(name) {
            const found = findChild(win, name)
            verify(found, name)
            return found
        }
        function cards() {
            const found = []
            for (const child of item("view").contentItem.children) {
                if (child.objectName === "card" && child.visible)
                    found.push(child)
            }
            return found.sort((a, b) => a.index - b.index)
        }
        function asked(name) { return Takes.asks.filter((ask) => ask[0] === name) }
        function shoot(name) {
            if (typeof shotDir === "string" && shotDir.length > 0) {
                settle()
                grabImage(win.contentItem).save(shotDir + "/" + name + ".png")
            }
        }
        function xOf(at) { return item("timeline").xOf(at) }

        function init() {
            Preferences.colorMode = "dark"
            Takes.known = true
            Takes.wanted = ""
            Takes.said = ""
            Takes.badName = ""
            Takes.discards = true
            Takes.making = -1
            Takes.playing = false
            Takes.opening = false
            Takes.place = 0
            Recorder.asks = []
        }

        function test_the_folder_is_looked_at() {
            Takes.asks = []
            Takes.list = "[]"
            Takes.current = ""
            win = createTemporaryObject(windowComponent, root)
            verify(asked("look").length > 0)
            settle()
            verify(item("none").visible)
            shoot("recordings-none")
            mouseClick(item("first"))
            compare(Recorder.asks.map((a) => a[0]), ["seen", "open"])
        }

        function test_a_click_opens_one() {
            open(5)
            compare(cards().length, 5)
            shoot("recordings")
            Preferences.colorMode = "light"
            shoot("recordings-light")
            mouseClick(cards()[1])
            const [name, path, wide] = asked("openTake")[0]
            compare([name, path], ["openTake", "/v/2.mp4"])
            verify(wide > 10, wide)
        }

        function test_it_opens_what_it_was_asked_for() {
            Takes.wanted = "/v/2.mp4"
            open(3)
            Takes.asks = []
            win.bringUp()
            compare(asked("openTake").map((ask) => ask[1]), ["/v/2.mp4"])
            // It's open already.
            Takes.current = take({ path: "/v/2.mp4" })
            Takes.asks = []
            win.bringUp()
            compare(asked("openTake").length, 0)
        }

        function test_several_are_joined_in_the_order_they_were_chosen() {
            open(4)
            mouseClick(cards()[2], 20, 20, Qt.LeftButton, Qt.ControlModifier)
            verify(!item("join").visible, "one alone isn't joined")
            // The first one makes it a choice: no Ctrl from here on.
            mouseClick(cards()[0], 20, 90)
            mouseClick(cards()[3], 20, 90)
            mouseClick(cards()[0], 20, 90)
            mouseClick(cards()[0], 20, 90)
            shoot("recordings-chosen")
            compare(asked("openTake").length, 0)
            settle()
            mouseClick(item("join"))
            compare(JSON.parse(asked("join")[0][1]), ["/v/3.mp4", "/v/4.mp4", "/v/1.mp4"])
            Takes.making = 0.4
            tryCompare(item("says"), "text", "Joining, 40%")
            settle()
            mouseClick(item("stopJoining"))
            compare(Takes.last()[0], "stopMaking")
            Takes.making = -1
            Takes.said = "Saved as Something.mp4"
            compare(item("says").text, "Saved as Something.mp4")
            verify(item("bar").visible)
        }

        function test_what_is_gone_is_not_chosen() {
            open(3)
            const grid = item("grid")
            grid.pick("/v/1.mp4")
            grid.pick("/v/2.mp4")
            Takes.list = JSON.stringify([recording(2), recording(3)])
            compare(grid.picked, ["/v/2.mp4"])
        }

        function test_the_list_with_the_keyboard() {
            open(4)
            const view = item("view")
            view.forceActiveFocus()
            keyClick(Qt.Key_Right)
            compare(view.currentIndex, 1)
            keyClick(Qt.Key_Space)
            keyClick(Qt.Key_Right)
            keyClick(Qt.Key_Space)
            compare(item("grid").picked, ["/v/2.mp4", "/v/3.mp4"])
            keyClick(Qt.Key_Delete)
            compare(JSON.parse(asked("discard")[0][1]), ["/v/2.mp4", "/v/3.mp4"])
            keyClick(Qt.Key_Escape)
            compare(item("grid").picked, [])
            keyClick(Qt.Key_Return)
            compare(asked("openTake")[0][1], "/v/3.mp4")
        }

        function test_the_menu() {
            open(3)
            const menu = item("menu")
            mouseClick(cards()[1], 60, 60, Qt.RightButton)
            verify(menu.opened)
            shoot("recordings-menu")
            const run = (label) => menu.actions.find((action) => action.label === label).run()
            run("Show in folder")
            compare(Takes.last(), ["showInFolder", "/v/2.mp4"])
            run("Open in the video player")
            compare(Takes.last(), ["playOutside", "/v/2.mp4"])
            run("Copy")
            compare(Takes.last(), ["copy", "[\"/v/2.mp4\"]"])
            run("Select")
            compare(item("grid").picked, ["/v/2.mp4"])
        }

        function test_a_new_name() {
            open(2)
            item("view").forceActiveFocus()
            keyClick(Qt.Key_F2)
            const naming = item("naming")
            verify(naming.opened)
            compare(item("newName").text, "Screen recording 1")
            // What's there is chosen, so typing replaces it.
            for (const key of "Demo")
                keyClick(key)
            compare(item("newName").text, "Demo")
            Takes.badName = "There's a file with this name already."
            keyClick(Qt.Key_Return)
            compare(asked("rename")[0], ["rename", "/v/1.mp4", "Demo"])
            verify(naming.opened)
            verify(item("namingTrouble").visible)
            shoot("recordings-name")
            Takes.badName = ""
            mouseClick(item("nameIt"))
            verify(!naming.opened)
        }

        function test_a_disk_without_a_trash() {
            open(2)
            Takes.discards = false
            win.discard(["/v/1.mp4"])
            verify(item("noTrash").opened)
        }

        function test_dragging_chooses_a_part_and_cuts_it() {
            open(2, take())
            const strip = item("strip")
            const cut = item("cut")
            verify(!cut.enabled && !item("save").enabled)
            const x = (at) => xOf(at) - strip.x
            mousePress(strip, x(20), 20)
            mouseMove(strip, x(30), 20)
            mouseMove(strip, x(40), 20)
            mouseRelease(strip, x(40), 20)
            const chosen = item("cutter").chosen
            fuzzyCompare(chosen.from, 20, 0.2)
            fuzzyCompare(chosen.to, 40, 0.2)
            shoot("cutter-chosen")
            verify(cut.enabled)
            compare(cut.text, "Cut out")
            mouseClick(cut)
            const [name, from, to] = Takes.last()
            compare(name, "cut")
            fuzzyCompare(from, 20, 0.2)
            fuzzyCompare(to, 40, 0.2)
            compare(item("cutter").chosen, null)
        }

        function test_a_part_that_is_cut_out_can_be_put_back() {
            open(2, take({ gone: [{ from: 0, to: 12 }, { from: 30, to: 45 }], kept: 73, canUndo: true }))
            shoot("cutter-cuts")
            compare(item("timeline").first, 12)
            compare(item("timeline").last, 100)
            const strip = item("strip")
            mouseClick(strip, xOf(35) - strip.x, 20)
            const cut = item("cut")
            compare(cut.text, "Put back")
            mouseClick(cut)
            fuzzyCompare(Takes.last()[1], 37.5, 0.01)
            compare(Takes.last()[0], "putBack")
            mouseClick(item("undo"))
            compare(Takes.last()[0], "undo")
            verify(!item("redo").enabled)
            mouseClick(item("save"))
            compare(Takes.last(), ["save", false])
            mouseClick(item("saveCopy"))
            compare(Takes.last(), ["save", true])
        }

        function test_the_ends_are_pulled_in() {
            open(2, take())
            const line = item("timeline")
            const beginning = item("beginning")
            mousePress(line, xOf(0) - 5, 50)
            mouseMove(line, xOf(3), 50)
            mouseMove(line, xOf(5), 50)
            mouseRelease(line, xOf(5), 50)
            compare(asked("beginAt").length, 1)
            verify(Math.abs(asked("beginAt")[0][1] - 5) < 0.2, asked("beginAt")[0][1])
            mousePress(line, xOf(100) + 5, 50)
            mouseMove(line, xOf(80), 50)
            mouseRelease(line, xOf(80), 50)
            compare(asked("endAt").length, 1)
            fuzzyCompare(asked("endAt")[0][1], 80, 0.2)
            // A click on one changes nothing.
            mouseClick(beginning)
            compare(asked("beginAt").length, 1)
        }

        function test_zooms_are_blocks_under_the_pictures() {
            const zooms = [zoom(10, 20), zoom(40, 50, { depth: 2 })]
            open(2, take({ zooms: zooms, auto: true, pointer: true }))
            compare(blocks().length, 2)
            verify(item("save").enabled && !item("kept").visible)
            fuzzyCompare(blocks()[1].x, xOf(40), 0.5)
            shoot("cutter-zooms")
            mouseClick(blocks()[1])
            compare(item("cutter").zoomed, 1)
            compare(Takes.last(), ["go", 41])
            // Other buttons are there now.
            settle()
            compare(item("depth").text, "2×")
            verify(!item("cut").visible && !item("follow").enabled)
            shoot("cutter-zoom-chosen")
            mouseClick(item("deeper"))
            compare(Takes.last(), ["deepen", 1, 2.25])
            mouseClick(item("shallower"))
            compare(Takes.last(), ["deepen", 1, 1.75])
            // Another depth, and it's still the chosen one.
            Takes.current = take({ zooms: [zooms[0], zoom(40, 50, { depth: 1.75, follows: false })], auto: true, pointer: true })
            compare(item("cutter").zoomed, 1)
            settle()
            compare(item("depth").text, "1.8×")
            mouseClick(item("follow"))
            compare(Takes.last(), ["follow", 1])
            mouseClick(item("unzoom"))
            compare(Takes.last(), ["unzoom", 1])
            settle()
            verify(item("cut").visible)
            mouseClick(item("auto"))
            compare(Takes.last(), ["autoZoom", false])
            // The switch is still under the mouse.
            const auto = item("auto")
            const at = auto.mapToItem(null, 0, 0)
            Takes.current = take({ auto: false, pointer: true })
            settle()
            compare(blocks().length, 0)
            compare(auto.mapToItem(null, 0, 0), at)
        }

        function test_a_zoom_is_moved_and_stretched() {
            open(2, take({ zooms: [zoom(10, 20), zoom(40, 50)] }))
            verify(!item("auto").visible, "nothing is known of the pointer")
            const line = item("timeline")
            const y = line.height - 8
            const drag = (from, to) => {
                mousePress(line, from, y)
                mouseMove(line, (from + to) / 2, y)
                mouseMove(line, to, y)
                mouseRelease(line, to, y)
                const [name, n, first, last] = asked("putZoom").pop()
                return [n, Math.round(first), Math.round(last)]
            }
            compare(drag(xOf(45), xOf(65)), [1, 60, 70])
            compare(drag(xOf(45), xOf(12)), [1, 20, 30], "against the one before")
            compare(drag(xOf(50) - 2, xOf(62)), [1, 40, 62])
            compare(drag(xOf(10) + 2, xOf(30)), [0, 19, 20], "never turned round")
            compare(drag(xOf(20) - 2, xOf(60)), [0, 10, 40])
            // A click only chooses it.
            Takes.asks = []
            mouseClick(blocks()[0])
            compare(asked("putZoom").length, 0)
            compare(item("cutter").zoomed, 0)
        }

        function test_a_zoom_is_added_and_shows_what_is_dragged_into_it() {
            open(2, take())
            const cutter = item("cutter")
            cutter.forceActiveFocus()
            cutter.go(30)
            keyClick(Qt.Key_Z)
            compare(Takes.last(), ["zoom", 30, 30])
            Takes.current = take({ zooms: [zoom(30, 33, { follows: false })] })
            compare(cutter.zoomed, 0)
            compare(Takes.last(), ["go", 31])
            keyClick(Qt.Key_Z)
            compare(asked("zoom").length, 1, "there's one already")
            verify(!item("follow").visible)
            const picture = item("picture")
            mousePress(picture, 200, 100)
            mouseMove(picture, 230, 100)
            mouseMove(picture, 260, 130)
            mouseMove(picture, 270, 130)
            mouseRelease(picture, 270, 130)
            compare(Takes.last()[0], "letGo")
            compare(asked("play").length, 0, "it wasn't a click")
            keyClick(Qt.Key_Plus)
            compare(Takes.last(), ["deepen", 0, 1.75])
            keyClick(Qt.Key_Delete)
            compare(Takes.last(), ["unzoom", 0])
            // Undone and there again, none is chosen.
            compare(cutter.zoomed, -1)
            cutter.zoomed = 0
            Takes.current = take()
            compare(cutter.zoomed, -1)
        }

        function test_cutting_with_the_keyboard() {
            open(2, take())
            const cutter = item("cutter")
            cutter.forceActiveFocus()
            keyClick(Qt.Key_Space)
            compare(Takes.last(), ["play", true])
            keyClick(Qt.Key_Space)
            compare(Takes.last(), ["play", false])
            keyClick(Qt.Key_Right)
            compare(Takes.last(), ["goBy", 1])
            wait(60)
            keyClick(Qt.Key_Right, Qt.ShiftModifier)
            compare(Takes.last(), ["go", 5])
            keyClick(Qt.Key_I)
            keyClick(Qt.Key_Right, Qt.ShiftModifier)
            keyClick(Qt.Key_Right, Qt.ShiftModifier)
            keyClick(Qt.Key_O)
            compare([cutter.chosen.from, cutter.chosen.to], [5, 15])
            keyClick(Qt.Key_Delete)
            compare(Takes.last(), ["cut", 5, 15])
            // Escape gives up what's chosen first, and then goes back.
            keyClick(Qt.Key_I)
            verify(cutter.chosen)
            keyClick(Qt.Key_Escape)
            compare(cutter.chosen, null)
            keyClick(Qt.Key_Escape)
            compare(Takes.last()[0], "closeTake")
        }

        function test_the_picture_plays_and_pauses() {
            open(2, take())
            mouseClick(item("picture"))
            compare(Takes.last(), ["play", true])
            Takes.place = 12.34
            tryCompare(item("cutter"), "at", 12.34)
            compare(item("time").text, "00:12.3 / 01:40.0")
            mouseClick(item("picture"))
            compare(Takes.last(), ["play", false])
        }

        function test_while_it_is_saved() {
            open(2, take({ gone: [{ from: 0, to: 12 }], kept: 88 }))
            Takes.making = 0.5
            settle()
            verify(!item("save").visible)
            compare(item("progress").width, 110)
            shoot("cutter-saving")
            Takes.asks = []
            keyClick(Qt.Key_Delete)
            compare(asked("cut").length, 0)
            mouseClick(item("stopMaking"))
            compare(Takes.last()[0], "stopMaking")
        }

        function test_back_and_closing() {
            open(2, take())
            Takes.asks = []
            mouseClick(item("back"))
            compare(Takes.last()[0], "closeTake")
            closedSpy.target = win
            closedSpy.clear()
            win.close()
            tryCompare(closedSpy, "count", 1)
        }

        function test_a_small_window() {
            open(3, take({ gone: [{ from: 0, to: 12 }], kept: 88, zooms: [zoom(20, 30)], pointer: true, auto: true }))
            win.width = win.minimumWidth
            win.height = win.minimumHeight
            settle()
            shoot("cutter-small")
            const hint = item("hint")
            const rename = item("rename")
            verify(hint.mapToItem(win.contentItem, hint.width, 0).x <= rename.mapToItem(win.contentItem, 0, 0).x)
            verify(item("picture").height > 90, item("picture").height)
            const [auto, time] = [item("auto"), item("time")]
            const isRight = () => auto.mapToItem(win.contentItem, 0, 0).x > time.mapToItem(win.contentItem, time.width, 0).x
            verify(isRight())
            item("cutter").choose(0)
            settle()
            shoot("cutter-small-zoom")
            verify(isRight())
        }
    }
}
