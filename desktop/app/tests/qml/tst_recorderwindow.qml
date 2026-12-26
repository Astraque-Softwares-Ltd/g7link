// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import QtTest
import app.g7link

// The recorder's window: the choices before a recording, the controls while
// it's paused, and the video after it. Everything fits its fixed width. With
// G7LINK_QML_SHOTS set to a folder, pictures of them are saved there.
Item {
    id: root
    width: 200
    height: 200

    Component { id: windowComponent; RecorderWindow {} }
    Component { id: countdownComponent; RecorderCountdown {} }
    SignalSpy { id: closedSpy; signalName: "closed" }

    TestCase {
        name: "RecorderWindow"
        when: windowShown

        property var win: null

        function setup(extra) {
            return JSON.stringify(Object.assign({
                microphone: true, pcSound: true, pointer: true, countdown: 3, countdowns: [0, 3, 5, 10],
                side: 0, fps: 0, level: "standard", known: true, available: true, hasSound: true, hasMicrophone: true,
                asks: true, remembered: true,
                sizes: [{ side: 1440, width: 3440, height: 1440 }, { side: 1080, width: 2580, height: 1080 },
                        { side: 720, width: 1720, height: 720 }],
                automatic: { width: 3440, height: 1440, fps: 60 },
                minuteBytes: [60000000, 100000000, 1600000000], roomSecs: 20000
            }, extra || {}))
        }

        function open(extra) {
            Recorder.setup = setup(extra)
            win = createTemporaryObject(windowComponent, root)
            verify(win)
            settle()
            Recorder.asks = []
            return win
        }
        // Clicks land where things are once they're laid out.
        function settle() {
            tryVerify(() => win.contentItem.height === win.tall)
            waitForPolish(win)
            waitForRendering(win.contentItem, 100)
        }
        function item(name) {
            const found = findChild(win, name)
            verify(found, name)
            return found
        }
        // Every text ends inside the window, and none is cut short.
        function checkTexts() {
            waitForPolish(win)
            const bad = []
            const look = (node) => {
                if (!node.visible)
                    return
                if (node.spec !== undefined && node.text !== undefined && node.text.length > 0) {
                    const at = node.mapToItem(win.contentItem, 0, 0)
                    if (at.x < 0 || at.x + node.width > win.width || (node.truncated && node.objectName !== "savedName"))
                        bad.push(node.text)
                }
                for (const child of node.children)
                    look(child)
            }
            look(win.contentItem)
            compare(bad.join("|"), "")
        }

        function shoot(name) {
            if (shotDir.length === 0)
                return
            for (const dark of [false, true]) {
                Preferences.colorMode = dark ? "dark" : "light"
                wait(300)
                grabImage(win.contentItem).save(shotDir + "/recorder-" + name + (dark ? "-dark" : "-light") + ".png")
            }
        }

        function cleanup() {
            Recorder.phase = "idle"
            Recorder.ended = ""
            Recorder.setup = "{}"
            Recorder.muted = false
            Recorder.locked = false
        }

        function test_one_click_starts_with_the_last_choices() {
            open()
            checkTexts()
            shoot("choices")
            compare(item("sizeRow").meta, "Automatic · 3440 × 1440")
            compare(item("room").text, "Room for at least 5 hours in Videos")
            compare(item("countdownRow").meta, "3 seconds")
            Recorder.setup = setup({ roomSecs: 1500 })
            compare(item("room").text, "Room for at least 25 minutes in Videos")
            Recorder.setup = setup({ roomSecs: 0 })
            compare(item("room").text, "Almost no room left in Videos")
            Recorder.setup = setup({ roomSecs: null })
            compare(item("room").text, "Saved in Videos")
            mouseClick(item("start"))
            compare(Recorder.last(), ["start"])
        }

        function test_it_asks_about_the_screen_in_pixels() {
            Recorder.asks = []
            Recorder.setup = setup()
            win = createTemporaryObject(windowComponent, root)
            const asked = Recorder.asks.find((a) => a[0] === "lookAt")
            verify(asked)
            verify(asked[1] > 0 && asked[2] > 0)
        }

        function test_rows_and_switches_change_the_choices() {
            open({ microphone: false })
            mouseClick(item("microphoneRow"), 60, 18)
            compare(Recorder.last(), ["setMicrophone", true])
            mouseClick(item("pcSoundRow"), 60, 18)
            compare(Recorder.last(), ["setPcSound", false])
            mouseClick(item("pointerRow"), 60, 18)
            compare(Recorder.last(), ["setPointer", false])
            mouseClick(item("screenRow"), 60, 18)
            compare(Recorder.last(), ["forgetScreen"])
        }

        function test_menus_offer_what_there_is_data() {
            return [
                { tag: "size", row: "sizeRow", count: 4, pick: 2, asks: ["setSide", 1080] },
                { tag: "rate", row: "rateRow", count: 3, pick: 2, asks: ["setRate", 30] },
                { tag: "file", row: "levelRow", count: 3, pick: 2, asks: ["setLevel", "high"] },
                { tag: "countdown", row: "countdownRow", count: 4, pick: 0, asks: ["setCountdown", 0] }
            ]
        }
        function test_menus_offer_what_there_is(data) {
            open()
            mouseClick(item(data.row), 60, 18)
            const menu = item("menu")
            verify(menu.opened)
            compare(menu.shown.length, data.count)
            compare(menu.shown.filter((a) => a.checked).length, 1)
            compare(menu.current, menu.shown.findIndex((a) => a.checked))
            tryCompare(menu, "opacity", 1)
            checkTexts()
            shoot("menu-" + data.tag)
            menu.run(data.pick)
            compare(Recorder.last(), data.asks)
        }

        function test_a_chosen_size_the_screen_no_longer_has() {
            // 1200 was picked on another monitor: this one gets the next smaller.
            open({ side: 1200, fps: 30 })
            compare(item("sizeRow").meta, "2580 × 1080")
            compare(item("rateRow").meta, "30 frames a second")
        }

        function test_what_is_missing_is_said_before_starting() {
            open({ hasMicrophone: false, asks: false })
            compare(item("microphoneRow").meta, "None connected")
            verify(!item("screenRow").visible)
            verify(item("start").enabled)
            checkTexts()
            Recorder.setup = setup({ hasSound: false })
            compare(item("microphoneRow").meta, "Not available")
            compare(item("pcSoundRow").meta, "Not available")
            verify(!item("pcSoundRow").enabled)
            verify(item("silentNote").visible)
            verify(item("start").enabled, "the picture can still be recorded")
            checkTexts()
            shoot("silent")
            Recorder.setup = setup({ available: false })
            verify(!item("silentNote").visible)
            verify(!item("start").enabled)
            verify(item("problem").visible)
            checkTexts()
            shoot("impossible")
            // Nothing is claimed before it was looked for.
            Recorder.setup = setup({ known: false, available: false, hasMicrophone: false })
            verify(item("start").enabled)
            compare(item("microphoneRow").meta, "")
        }

        function test_a_failure_is_shown_where_it_was_started() {
            open()
            Recorder.phase = "arming"
            verify(!item("start").interactive)
            Recorder.ended = JSON.stringify({ failed: "The screen couldn't be recorded. Try again, or choose another screen." })
            Recorder.phase = "idle"
            verify(item("problem").visible)
            verify(item("start").interactive)
            checkTexts()
        }

        function test_paused_controls() {
            open()
            Recorder.seconds = 3725
            Recorder.phase = "paused"
            settle()
            compare(item("time").text, "1:02:05")
            checkTexts()
            shoot("paused")
            mouseClick(item("resume"))
            compare(Recorder.last(), ["resume"])
            mouseClick(item("stop"))
            compare(Recorder.last(), ["stop"])
            mouseClick(item("muteRow"), 60, 18)
            compare(Recorder.last(), ["mute", true])
            mouseClick(item("restart"), 60, 18)
            compare(Recorder.last(), ["restart"])
            // Deleting takes a second click.
            Recorder.asks = []
            mouseClick(item("discard"), 60, 18)
            compare(Recorder.asks.length, 0)
            checkTexts()
            mouseClick(item("discard"), 60, 18)
            compare(Recorder.last(), ["cancel"])
            Recorder.phase = "saving"
            verify(!item("resume").interactive)
        }

        function test_the_video_after_it() {
            open()
            Recorder.ended = JSON.stringify({
                name: "Screen recording 2026-12-26 at 10.42.07 (2).mp4", seconds: 134, bytes: 48200000,
                why: "It ended because the disk is almost full."
            })
            settle()
            verify(item("result").visible)
            verify(!item("choices").visible)
            checkTexts()
            shoot("saved")
            mouseClick(item("play"))
            compare(Recorder.last(), ["playSaved"])
            mouseClick(item("showInFolder"))
            compare(Recorder.last(), ["showSaved"])
            mouseClick(item("again"))
            compare(Recorder.last(), ["seen"])
        }

        function test_closing_it() {
            open()
            closedSpy.target = win
            closedSpy.clear()
            win.requestActivate()
            tryCompare(win, "active", true)
            keyClick(Qt.Key_Escape)
            compare(closedSpy.count, 1)
            compare(Recorder.last(), ["seen"])
        }

        function test_the_keyboard_reaches_everything() {
            open()
            win.requestActivate()
            tryCompare(win, "active", true)
            keyClick(Qt.Key_Return)
            compare(Recorder.last(), ["start"])
            const reached = new Set()
            for (let i = 0; i < 14; i++) {
                keyClick(Qt.Key_Tab)
                if (win.activeFocusItem)
                    reached.add(String(win.activeFocusItem))
            }
            // Close, Screen, three switches, four menus and Start.
            compare(reached.size, 10)
        }

        function test_the_countdown_can_be_called_off() {
            Recorder.count = 3
            win = createTemporaryObject(countdownComponent, root)
            verify(win)
            waitForRendering(win.contentItem)
            compare(item("count").text, "3")
            checkTexts()
            shoot("countdown")
            Recorder.asks = []
            mouseClick(win.contentItem, 80, 80)
            compare(Recorder.last(), ["cancel"])
        }
    }
}
