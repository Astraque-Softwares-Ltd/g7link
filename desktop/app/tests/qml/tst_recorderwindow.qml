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
    Component { id: watchedComponent; RecorderWindow { property var comings: []; onVisibleChanged: comings = comings.concat(visible) } }
    Component { id: countdownComponent; RecorderCountdown {} }
    Component { id: roomComponent; RecorderRoom {} }
    SignalSpy { id: closedSpy; signalName: "closed" }

    TestCase {
        name: "RecorderWindow"
        when: windowShown

        property var win: null

        function setup(extra) {
            return JSON.stringify(Object.assign({
                what: "screen", can: ["screen", "window", "area"], part: null,
                microphone: true, pcSound: true, pointer: true, countdown: 3, countdowns: [0, 3, 5, 10],
                side: 0, fps: 0, level: "standard", format: "automatic", known: true, available: true, hasSound: true, hasMicrophone: true,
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
                    if (at.x < 0 || at.x + node.width > win.width || (node.truncated && !["savedName", "microphoneName"].includes(node.objectName)))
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
            Recorder.trouble = ""
            Recorder.loud = 0
        }

        readonly property var microphones: [
            { id: "lid", name: "Built-in Audio Analog Stereo", muted: false, chosen: false },
            { id: "desk", name: "USB microphone", muted: false, chosen: true },
            { id: "camera", name: "Webcam", muted: true, chosen: false }
        ]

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

        function test_a_screen_a_window_or_an_area() {
            open()
            verify(item("what").visible && !item("areaRow").visible)
            item("what").picked("area")
            compare(Recorder.last(), ["setWhat", "area"])
            Recorder.setup = setup({ what: "area" })
            settle()
            checkTexts()
            compare(item("areaRow").meta, "Asked when you start")
            compare(item("sizeRow").meta, "Automatic")
            compare(win.sizeActions.map((a) => a.label), ["Automatic", "Full size", "1080p", "720p"])
            mouseClick(item("areaRow"), 60, 18)
            compare(Recorder.last(), ["setWhat", "area"], "there's nothing to change yet")
            Recorder.setup = setup({ what: "area", part: { width: 1280, height: 720 }, side: 1080 })
            compare(item("areaRow").meta, "1280 × 720, same as last time")
            compare(item("sizeRow").meta, "1080p")
            checkTexts()
            shoot("area")
            mouseClick(item("areaRow"), 60, 18)
            compare(Recorder.last(), ["forgetPart"])
            // The desktop asks which window, every time.
            Recorder.setup = setup({ what: "window" })
            compare(item("screenRow").title + ": " + item("screenRow").meta, "Window: Asked when you start")
            mouseClick(item("screenRow"), 60, 18)
            compare(Recorder.last(), ["forgetPart"])
            Recorder.setup = setup({ can: ["screen"] })
            verify(!item("what").visible)
        }

        function test_a_microphone_is_chosen_and_heard() {
            const all = { microphones: microphones, microphoneName: "USB microphone", defaultMicrophone: "Built-in Audio" }
            Recorder.asks = []
            Recorder.setup = setup(all)
            win = createTemporaryObject(windowComponent, root)
            verify(Recorder.asks.some((a) => a[0] === "showLevel" && a[1] === true))
            settle()
            Recorder.loud = 0.62
            tryCompare(item("levelBars"), "level", 0.62)
            compare(item("microphoneName").text, "USB microphone")
            checkTexts()
            shoot("microphone")
            mouseClick(item("microphoneRow"), 60, 18)
            const menu = item("menu")
            compare(menu.shown.map((a) => a.label), ["Default", "Built-in Audio Analog Stereo", "USB microphone", "Webcam", "Reduce background noise"])
            compare(menu.current, 2)
            tryCompare(menu, "opacity", 1)
            checkTexts()
            shoot("menu-microphone")
            menu.run(1)
            compare(Recorder.last(), ["chooseMicrophone", "lid"])
            mouseClick(item("microphoneRow"), 60, 18)
            menu.run(0)
            compare(Recorder.last(), ["chooseMicrophone", ""])
            menu.run(4)
            compare(Recorder.last(), ["setLessNoise", true])

            // It's open only while the bars are there.
            const heard = () => Recorder.asks.filter((a) => a[0] === "showLevel").pop()[1]
            Recorder.phase = "arming"
            compare(heard(), false)
            Recorder.phase = "idle"
            compare(heard(), true)
            Recorder.setup = setup(Object.assign({}, all, { microphoneOff: true }))
            compare(heard(), false)
            verify(item("silentNote").visible)
            checkTexts()
            shoot("microphone-off")
            Recorder.setup = setup(Object.assign({}, all, { microphone: false }))
            verify(!item("microphoneName").visible && !item("silentNote").visible)
            mouseClick(item("microphoneRow"), 60, 18)
            compare(Recorder.last(), ["setMicrophone", true])
            Recorder.setup = setup(all)
            compare(heard(), true)
            win.destroy()
            tryVerify(() => !heard())
        }

        function test_what_may_stutter_is_said() {
            open({ automatic: { width: 2580, height: 1080, fps: 30 },
                   sizes: [{ side: 1440, width: 3440, height: 1440, slow: true }, { side: 1080, width: 2580, height: 1080, slow: false }] })
            compare(win.sizeActions.map((a) => a.detail.includes("stutter")), [false, true, false])
            compare(win.rateActions.map((a) => (a.detail || "").includes("stutter")), [false, true, false])
        }

        function test_the_format_is_a_choice_only_with_a_graphics_card_for_it() {
            open()
            verify(!item("formatRow").visible)
            Recorder.setup = setup({ hasHevc: true, format: "hevc" })
            settle()
            compare(item("formatRow").meta, "H.265")
            mouseClick(item("formatRow"), 60, 18)
            compare(item("menu").current, 2)
            tryCompare(item("menu"), "opacity", 1)
            checkTexts()
            shoot("menu-format")
            item("menu").run(1)
            compare(Recorder.last(), ["setFormat", "h264"])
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
            verify(!item("trouble").visible)
            Recorder.trouble = "This PC can't keep up. It records 30 frames a second now."
            settle()
            checkTexts()
            shoot("trouble")
            Recorder.trouble = ""
            settle()
            mouseClick(item("resume"))
            compare(Recorder.last(), ["resume"])
            mouseClick(item("stop"))
            compare(Recorder.last(), ["stop"])
            mouseClick(item("muteRow"), 60, 18)
            compare(Recorder.last(), ["mute", true])
            // Only what's on the screen can be drawn on.
            verify(!item("draw").visible)
            Recorder.canDraw = true
            settle()
            mouseClick(item("draw"), 60, 18)
            compare(Recorder.last(), ["draw", true])
            checkTexts()
            shoot("paused-draw")
            Recorder.canDraw = false
            settle()
            mouseClick(item("notesWhilePaused"), 60, 18)
            verify(Recorder.notesOpen)
            Recorder.notesOpen = false
            mouseClick(item("barRow"), 60, 18)
            compare(Recorder.last(), ["setBar", false])
            Recorder.barWanted = false
            mouseClick(item("barRow"), 60, 18)
            compare(Recorder.last(), ["setBar", true])
            Recorder.barWanted = true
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
            // Cutting it takes another window: this one is done.
            closedSpy.target = win
            closedSpy.clear()
            mouseClick(item("cutSaved"))
            verify(Recorder.asks.some((a) => a[0] === "cutSaved"))
            tryCompare(closedSpy, "count", 1)
        }

        function test_a_video_is_played_once_it_has_its_zooms() {
            open()
            const ended = (zooming) => JSON.stringify({ name: "Screen recording.mp4", seconds: 134, bytes: 48200000, zooming: zooming })
            Recorder.ended = ended(0)
            settle()
            compare(item("savedMeta").text, "Zooming in where you clicked… 0%")
            verify(!item("play").enabled)
            Recorder.ended = ended(64)
            compare(item("savedMeta").text, "Zooming in where you clicked… 64%")
            checkTexts()
            shoot("zooming")
            Recorder.ended = ended(null)
            compare(item("savedMeta").text, "2:14 · 48 MB · saved in Videos".replace("2:14", win.time(134)))
            mouseClick(item("play"))
            compare(Recorder.last(), ["playSaved"])
        }

        function test_enter_does_the_main_thing() {
            open()
            win.requestActivate()
            tryCompare(win, "active", true)
            const enter = () => {
                settle()
                Recorder.asks = []
                keyClick(Qt.Key_Return)
                return Recorder.asks.map((a) => a[0])
            }
            compare(enter(), ["start"])
            Recorder.phase = "paused"
            compare(enter(), ["resume"])
            Recorder.ended = JSON.stringify({ name: "Screen recording.mp4", seconds: 13, bytes: 1000000 })
            Recorder.phase = "idle"
            compare(enter(), ["playSaved"])
            Recorder.ended = ""
            tryVerify(() => win.active && item("start").visible)
            compare(enter(), ["start"])
        }

        function test_start_is_in_reach_however_long_the_list_is() {
            open({ what: "window" })
            const placed = win.height
            const most = Math.floor((win.most + placed) / 2)
            const inReach = () => {
                settle()
                const start = item("start")
                return start.mapToItem(null, 0, start.height).y <= win.height
            }
            verify(inReach())
            verify(!item("list").interactive)
            Recorder.setup = setup({ cameras: [{ id: "a", name: "Test Camera", chosen: true }], camera: true })
            verify(inReach())
            verify(win.height > placed)
            verify(win.height <= most, win.height + " of " + most)
            // On a small screen it's as tall as there's room for.
            win.placed = 320
            verify(inReach())
            compare(win.height, Math.floor((win.most + 320) / 2))
            verify(item("list").interactive)
            mouseClick(item("start"))
            compare(Recorder.last(), ["start"])
            shoot("small")
            // The panel's edge goes all the way round.
            const picture = grabImage(win.contentItem)
            verify(Qt.colorEqual(picture.pixel(win.width / 2, win.height - 1), picture.pixel(win.width / 2, 0)))
            verify(!Qt.colorEqual(picture.pixel(win.width / 2, win.height - 2), picture.pixel(win.width / 2, 0)))
        }

        // One that goes again at once leaves the desktop waiting for it.
        function test_it_comes_once_when_its_opened() {
            for (const known of [true, false]) {
                Recorder.setup = known ? setup() : "{}"
                win = createTemporaryObject(watchedComponent, root)
                Recorder.setup = setup()
                settle()
                tryVerify(() => win.broughtForward)
                wait(50)
                compare(win.comings, [true])
                win.close()
            }
        }

        function test_it_is_placed_again_when_it_gets_taller() {
            Recorder.ended = JSON.stringify({ name: "Screen recording.mp4", seconds: 13, bytes: 1000000 })
            open()
            verify(!item("start").visible)
            const before = win.height
            const comings = []
            const count = () => comings.push(win.visible)
            win.visibleChanged.connect(count)
            // It saved and is over: that's one thing, and it stays.
            Recorder.phase = "saving"
            settle()
            Recorder.ended = ""
            Recorder.phase = "idle"
            Recorder.ended = JSON.stringify({ name: "Screen recording.mp4", seconds: 13, bytes: 1000000 })
            settle()
            compare(comings, [])
            Recorder.ended = ""
            tryCompare(win, "visible", true)
            tryVerify(() => comings.length === 2)
            compare(comings, [false, true])
            verify(item("start").visible)
            verify(win.height > before)
            win.visibleChanged.disconnect(count)
        }

        // A desktop can't resize a window without a jump.
        function test_it_is_as_tall_for_a_screen_as_for_a_camera() {
            const camera = [{ id: "a", name: "Test Camera", width: 1280, height: 720, chosen: true }]
            const kinds = ["screen", "window", "area", "camera"]
            const everything = { can: kinds, cameras: camera, canQuiet: true, canClick: ["screen", "area"], canZoom: true, hasHevc: true }
            const picture = { width: 1280, height: 720 }
            for (const extra of [{}, { asks: false }, { canQuiet: false, canClick: [], canZoom: false }, { cameras: [], can: kinds.slice(0, 3) }]) {
                const all = (what) => setup(Object.assign({}, everything, extra, { what: what }, what === "camera" ? { stage: picture } : {}))
                Recorder.setup = all("screen")
                win = createTemporaryObject(windowComponent, root)
                settle()
                const tall = win.height
                const start = item("start").mapToItem(null, 0, 0).y
                for (const what of ["window", "area", "camera", "screen"].filter((what) => (extra.can || kinds).includes(what))) {
                    Recorder.setup = all(what)
                    settle()
                    compare(win.height, tall, what)
                    compare(item("choices").height, item("list").contentHeight)
                    // The window's edge is the one pixel more.
                    compare(item("list").height, item("list").contentHeight + 1, what)
                    compare(item("start").mapToItem(null, 0, 0).y, start)
                    verify(!item("list").interactive)
                    checkTexts()
                    shoot("tab-" + what)
                }
                win.close()
            }
        }

        function test_room_is_left_only_where_it_does_not_look_like_a_hole() {
            const all = { can: ["screen", "window", "area", "camera"], asks: true, canQuiet: true }
            const say = (extra) => Object.assign({}, all, extra)
            const room = createTemporaryObject(roomComponent, root, { setup: say({ what: "camera" }), hasCamera: true, limit: 2000 })
            const tall = room.tall
            verify(room.picture >= room.least && room.picture < room.most)
            for (const what of ["screen", "window", "area"]) {
                room.setup = say({ what: what })
                compare(room.tall, tall)
                compare(room.picture, room.most)
            }
            // With the camera in the other ones as well they're much taller.
            room.setup = say({ what: "camera", camera: true })
            compare([room.picture, room.spare], [room.most, 0])
            room.setup = say({ what: "window", camera: true })
            verify(room.spare > 0 && room.tall > tall + 100)
            // None is left where the list is longer than the screen.
            room.limit = 300
            compare(room.spare, 0)
        }

        function test_the_choice_at_the_top_is_not_made_anew() {
            open()
            const button = (label) => {
                let found = null
                const look = (node) => {
                    if (node.modelData !== undefined && node.modelData.label === label)
                        found = node
                    for (const child of node.children)
                        look(child)
                }
                look(item("what"))
                verify(found, label)
                return found
            }
            const area = button("Area")
            Recorder.setup = setup({ what: "area", roomSecs: 100 })
            settle()
            verify(button("Area") === area)
            verify(area.selected)
            Recorder.setup = setup({ can: ["screen", "area"] })
            compare(win.whatOptions.map((what) => what.value), ["screen", "area"])
        }

        function test_the_recordings_are_a_click_away() {
            open()
            Takes.asks = []
            mouseClick(item("recordings"))
            compare(Takes.last(), ["ask"])
        }

        function test_clicks_can_be_shown_where_the_desktop_lets_them() {
            open()
            verify(!item("clicksRow").visible, "this desktop has no way to")
            open({ canClick: ["screen", "area"], clicks: false })
            verify(item("clicksRow").visible)
            checkTexts()
            shoot("clicks")
            mouseClick(item("clicksRow"), 60, 18)
            compare(Recorder.last(), ["setClicks", true])
            Recorder.setup = setup({ canClick: ["screen", "area"], what: "window" })
            verify(!item("clicksRow").visible)
            Recorder.setup = setup({ canClick: ["screen", "area"], pointer: false })
            verify(!item("clicksRow").visible, "there's no pointer that clicks")
        }

        function test_it_zooms_by_itself_where_clicks_are_known() {
            open()
            verify(!item("zoomRow").visible, "nobody knows of the clicks here")
            open({ canZoom: true, autoZoom: true })
            verify(item("zoomRow").visible)
            checkTexts()
            shoot("zoom")
            mouseClick(item("zoomRow"), 60, 18)
            compare(Recorder.last(), ["setAutoZoom", false])
            Recorder.setup = setup({ canZoom: true, what: "window" })
            verify(item("zoomRow").visible)
            Recorder.setup = setup({ canZoom: true, pointer: false })
            verify(!item("zoomRow").visible)
        }

        function test_notifications_can_be_hidden_where_they_would_be_seen() {
            open()
            verify(!item("quietRow").visible, "this desktop can't")
            open({ canQuiet: true, quiet: true })
            const row = item("quietRow")
            verify(row.visible)
            checkTexts()
            shoot("quiet")
            mouseClick(row)
            compare(Recorder.last(), ["setQuiet", false])
            Recorder.setup = setup({ canQuiet: true, what: "area" })
            verify(row.visible)
            Recorder.setup = setup({ canQuiet: true, what: "window" })
            verify(!row.visible, "they're not in a window's picture")
        }

        function test_closing_it() {
            open()
            closedSpy.target = win
            closedSpy.clear()
            win.requestActivate()
            tryCompare(win, "active", true)
            keyClick(Qt.Key_Escape)
            compare(closedSpy.count, 1)
            verify(Recorder.asks.some((a) => a[0] === "seen"))
            compare(Recorder.last(), ["showLevel", false])
        }

        function test_the_keyboard_reaches_everything() {
            open()
            win.requestActivate()
            tryCompare(win, "active", true)
            keyClick(Qt.Key_Return)
            compare(Recorder.last(), ["start"])
            const reached = new Set()
            for (let i = 0; i < 18; i++) {
                keyClick(Qt.Key_Tab)
                if (win.activeFocusItem)
                    reached.add(String(win.activeFocusItem))
            }
            // Recordings, Close, the three kinds, Screen, four switches, five menus and Start.
            compare(reached.size, 16)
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
