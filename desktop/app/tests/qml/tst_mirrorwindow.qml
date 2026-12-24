// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import QtTest
import app.g7link

// The mirror window is a title bar over the phone's picture: it takes the
// picture's shape, and its name, buttons and tools fit a window of any width.
Item {
    id: root
    width: 200
    height: 200

    Component {
        id: windowComponent
        MirrorWindow {}
    }

    TestCase {
        name: "MirrorWindow"
        when: windowShown

        property var win: null

        function describe(extra) {
            return JSON.stringify([Object.assign({
                key: "phone/0", device: "phone", session: 0, name: "Pixel", title: "Pixel", app: false,
                phase: "showing", canControl: true, raised: 0, savedWidth: 0, savedHeight: 0
            }, extra || {})])
        }

        function open(extra) {
            Mirror.asked = []
            Mirror.windows = describe(extra)
            win = createTemporaryObject(windowComponent, root, { mirrorKey: "phone/0" })
            verify(win)
            tryVerify(() => Mirror.views["phone/0"] !== undefined)
            return Mirror.views["phone/0"]
        }

        function ratio() { return win.width / win.pictureHeight }

        // Everything drawn in the window, to check nothing leaves it.
        function inside(item) {
            const topLeft = item.mapToItem(win.contentItem, 0, 0)
            return topLeft.x >= 0 && topLeft.y >= 0
                && topLeft.x + item.width <= win.width + 0.5 && topLeft.y + item.height <= win.height + 0.5
        }

        function cleanup() {
            Mirror.windows = "[]"
            Mirror.views = ({})
            DeviceList.clear()
        }

        function test_the_window_is_the_picture_in_its_shape() {
            const video = open()
            video.frameSize = Qt.size(848, 1920)
            tryVerify(() => win.sized)
            fuzzyCompare(ratio(), 848 / 1920, 0.01)
            // No footer or bezel: the picture fills the window under its title bar.
            tryCompare(video, "width", win.width)
            tryCompare(video, "height", win.height - win.titleBarHeight)
        }

        function test_the_window_turns_with_the_phone() {
            const video = open()
            video.frameSize = Qt.size(848, 1920)
            tryVerify(() => win.sized)
            const longSide = win.pictureHeight
            video.frameSize = Qt.size(1920, 848)
            tryVerify(() => win.width > win.height, 2000)
            fuzzyCompare(ratio(), 1920 / 848, 0.02)
            compare(win.width, longSide)
        }

        function test_the_name_is_at_the_left_and_the_buttons_at_the_right_data() {
            return [
                { tag: "phone", width: 290, extra: { name: "Pixel 8 Pro" }, title: "Pixel 8 Pro", whole: true },
                { tag: "narrowest", width: 220, extra: { name: "Workshop Galaxy Z Fold7 Ultra" },
                  title: "Workshop Galaxy Z Fold7 Ultra", whole: false },
                { tag: "app", width: 420, extra: { name: "Pixel 8 Pro", app: true, pkg: "com.example", title: "Maps" },
                  title: "Maps", whole: true }
            ]
        }
        function test_the_name_is_at_the_left_and_the_buttons_at_the_right(row) {
            DeviceList.append({ deviceId: "phone", maker: "google", path: "lan", rttMs: 4, online: true })
            for (const dark of [false, true]) {
                Preferences.colorMode = dark ? "dark" : "light"
                const video = open(row.extra)
                video.frameSize = Qt.size(1008, 2244)
                tryVerify(() => win.sized && win.readyForResize)
                win.width = row.width
                const name = findChild(win.contentItem, "titleName")
                const tools = findChild(win.contentItem, "titleTools")
                verify(name && tools)
                compare(name.text, row.title)
                tryVerify(() => inside(name) && inside(tools))
                tryVerify(() => Math.abs(ratio() - 1008 / 2244) < 0.01, 2000)
                verify(name.mapToItem(win.contentItem, 0, 0).x < 40, "the name starts at the left")
                compare(name.truncated, !row.whole)
                verify(name.mapToItem(win.contentItem, name.width, 0).x <= tools.mapToItem(win.contentItem, 0, 0).x)
                verify(tools.mapToItem(win.contentItem, 0, 0).x > win.width / 2 - 40, "the buttons are at the right")
                if (shotDir.length > 0) {
                    wait(200)
                    win.contentItem.grabToImage((r) => r.saveToFile(
                        "%1/mirror-%2-%3.png".arg(shotDir).arg(row.tag).arg(dark ? "dark" : "light")))
                    wait(200)
                }
                win.destroy()
                wait(0)
            }
            Preferences.colorMode = "light"
        }

        function test_full_screen_is_the_picture_alone() {
            const video = open()
            video.frameSize = Qt.size(848, 1920)
            tryVerify(() => win.sized)
            win.toggleFullScreen()
            tryCompare(win, "barHeight", 0)
            verify(!findChild(win.contentItem, "titleBar").visible)
            tryCompare(video, "height", win.height)
            win.toggleFullScreen()
            tryCompare(win, "barHeight", win.titleBarHeight)
        }

        function test_the_phones_screen_opens_at_the_right() {
            const video = open()
            video.frameSize = Qt.size(848, 1920)
            tryVerify(() => win.sized)
            const edge = win.Screen.virtualX + win.Screen.width - win.edgeGap
            tryVerify(() => win.x + win.width === edge)
            // The phone turns: wider, from the same right edge.
            video.frameSize = Qt.size(1920, 848)
            tryVerify(() => win.width > win.pictureHeight, 2000)
            compare(win.x, Math.max(win.Screen.virtualX, edge - win.width))
        }

        function test_an_app_window_stays_where_it_is() {
            const video = open({ app: true, pkg: "com.example", title: "Example" })
            win.x = 33
            video.frameSize = Qt.size(720, 1600)
            tryVerify(() => win.sized)
            compare(win.x, 33)
        }

        function test_a_dragged_edge_keeps_its_side_and_the_shape() {
            const video = open()
            video.frameSize = Qt.size(720, 1600)
            tryVerify(() => win.sized && win.readyForResize)
            win.width = Math.round(win.width * 0.7)
            tryVerify(() => Math.abs(ratio() - 720 / 1600) < 0.01, 2000)
        }

        function test_an_app_window_tells_the_phone_its_size_and_follows_its_answer() {
            const video = open({ app: true, pkg: "com.example", title: "Example" })
            video.frameSize = Qt.size(720, 1600)
            tryVerify(() => win.sized && win.readyForResize)
            win.width = win.pictureHeight
            tryVerify(() => Mirror.count("resize") > 0, 2000)
            // The phone answers with the nearest shape it has: square.
            video.frameSize = Qt.size(800, 800)
            tryVerify(() => Math.abs(ratio() - 1) < 0.01, 2000)
            // And the phone hears the size the window ended with.
            tryVerify(() => Mirror.last("resize")[2] === win.width && Mirror.last("resize")[3] === win.pictureHeight, 2000)
        }

        function test_the_tools_fit_the_narrowest_window() {
            const video = open()
            video.frameSize = Qt.size(848, 1920)
            tryVerify(() => win.sized && win.readyForResize)
            win.width = win.minimumWidth
            win.height = win.minimumHeight
            const button = findChild(win.contentItem, "titleTools")
            const floating = findChild(win.contentItem, "toolsButton")
            const menu = findChild(win.contentItem, "toolsMenu")
            verify(button && floating && menu)
            // The tools are in the title bar, so nothing covers the picture.
            verify(button.visible && !floating.visible)
            tryVerify(() => inside(button))
            win.openTools()
            verify(menu.opened)
            verify(menu.actions.length > 5)
            const panel = findChild(menu, "panel")
            verify(panel)
            tryVerify(() => inside(panel), 1000, "the menu stays inside a %1 px wide window".arg(win.width))
            menu.close()
        }

        function test_the_phones_keys_are_in_the_tools() {
            const video = open()
            video.frameSize = Qt.size(848, 1920)
            tryVerify(() => win.sized)
            const labels = win.toolActions().map((a) => a.label)
            for (const label of ["Back (right-click)", "Home (middle-click)", "Recent apps", "Save screenshot",
                                 "Record video", "Full screen"])
                verify(labels.includes(label), label)
            const back = win.toolActions().find((a) => a.label === "Back (right-click)")
            back.run()
            compare(Mirror.last("press")[2], "back")
        }

        function test_without_control_the_hint_fits_and_the_keys_are_left_out() {
            const video = open({ canControl: false })
            video.frameSize = Qt.size(848, 1920)
            tryVerify(() => win.sized && win.readyForResize)
            win.width = win.minimumWidth
            const hint = findChild(win.contentItem, "controlHint")
            verify(hint && hint.visible)
            tryVerify(() => inside(hint))
            for (const child of [findChild(hint, "notifyPhone"), findChild(hint, "hideHint")]) {
                verify(child)
                tryVerify(() => inside(child))
            }
            verify(!win.toolActions().some((a) => a.label === "Back (right-click)"))
        }

        function test_an_agents_app_is_taken_over_with_a_click_and_closing_keeps_it_going() {
            const extra = { app: true, pkg: "com.example.habits", title: "Habits", agent: "Claude", thread: "t1",
                            floating: true, yours: false, canControl: false }
            const video = open(extra)
            video.frameSize = Qt.size(720, 1600)
            tryVerify(() => win.sized)
            const using = findChild(win.contentItem, "agentUsing")
            compare(using.text, "Claude is using it")
            // The picture takes clicks once the window has laid it out.
            tryCompare(video, "width", win.width)
            tryCompare(video, "height", win.height - win.barHeight)
            mouseClick(video)
            compare(Mirror.last("setYours")[2], true)
            compare(Mirror.count("touch") + Mirror.count("requestControl"), 0, "that click is only for taking over")
            Mirror.windows = describe(Object.assign(extra, { yours: true, canControl: true }))
            compare(using.text, "You're using it")
            mouseClick(video)
            compare(Mirror.count("touch"), 2)
            // "Give it back" just appeared: it is beside Stop once the bar is laid out.
            waitForPolish(win)
            mouseClick(findChild(win.contentItem, "agentGiveBack"))
            compare(Mirror.last("setYours")[2], false)
            win.close()
            compare(Mirror.last("setFloating")[2], false)
            compare(Mirror.count("stop") + Mirror.count("saveGeometry"), 0)
        }
    }
}
