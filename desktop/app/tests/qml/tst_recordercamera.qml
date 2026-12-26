// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import QtTest
import app.g7link

// The camera in the recorder's window: which one, the bubble that's dragged to
// its place in the video, and what of it is in a recording that's paused. With
// G7LINK_QML_SHOTS set to a folder, pictures of them are saved there.
Item {
    id: root
    width: 200
    height: 200

    Component { id: windowComponent; RecorderWindow {} }

    TestCase {
        name: "RecorderCamera"
        when: windowShown

        property var win: null

        readonly property var two: [
            { id: "Lid@usb-1", name: "Integrated Camera", width: 1280, height: 720, chosen: false },
            { id: "Desk@usb-2", name: "A webcam with quite a long name", width: 3840, height: 2160, chosen: true }
        ]
        // A bubble in the bottom left corner of a wide video.
        function stage(extra) {
            const bubble = Object.assign({ x: 0.0125, y: 0.7, width: 0.113, height: 0.27, form: "circle", size: "medium", roundness: 0.5 }, extra)
            return { width: 3440, height: 1440, bubble: bubble }
        }
        function setup(extra) {
            return JSON.stringify(Object.assign({
                what: "screen", can: ["screen", "window", "area", "camera"], camera: true, cameras: two, stage: stage(),
                microphone: true, pcSound: true, pointer: true, countdown: 3, countdowns: [0, 3, 5, 10],
                side: 0, fps: 0, level: "standard", format: "automatic", known: true, available: true, hasSound: true,
                hasMicrophone: true, sizes: [{ side: 1440, width: 3440, height: 1440 }], minuteBytes: [1, 2, 3], roomSecs: 20000
            }, extra))
        }
        function open(extra) {
            Recorder.asks = []
            Recorder.setup = setup(extra)
            win = createTemporaryObject(windowComponent, root)
            verify(win)
            settle()
            return win
        }
        function settle() {
            tryVerify(() => win.contentItem.height === win.tall)
            waitForPolish(win)
            waitForRendering(win.contentItem, 100)
        }
        function item(name) {
            const found = findChild(win, name) || findChild(win.contentItem, name)
            verify(found, name)
            return found
        }
        // A part of the one that's shown before a recording.
        function part(name) {
            const found = findChild(item("stage"), name)
            verify(found, name)
            return found
        }
        function shoot(name) {
            if (shotDir.length === 0)
                return
            for (const dark of [false, true]) {
                Preferences.colorMode = dark ? "dark" : "light"
                wait(300)
                grabImage(win.contentItem).save(shotDir + "/recorder-camera-" + name + (dark ? "-dark" : "-light") + ".png")
            }
        }
        // Every text ends inside the window.
        function checkTexts() {
            waitForPolish(win)
            const look = (node) => {
                if (!node.visible)
                    return
                if (node.spec !== undefined && node.text !== undefined && node.text.length > 0) {
                    const at = node.mapToItem(win.contentItem, 0, 0)
                    verify(at.x >= 0 && at.x + node.width <= win.width, node.text)
                    // How long a camera's name is isn't up to us.
                    verify(!node.truncated || two.some((camera) => camera.name === node.text), node.text)
                }
                Array.from(node.children).forEach(look)
            }
            look(win.contentItem)
        }
        // Whether the camera was last asked for.
        function on() {
            const asked = Recorder.asks.filter((a) => a[0] === "showPreview")
            return asked.length > 0 && asked[asked.length - 1][1]
        }
        function cleanup() {
            Recorder.phase = "idle"
            Recorder.camera = ""
            Recorder.setup = "{}"
        }

        function test_its_on_only_while_its_shown() {
            open()
            verify(on() && item("stage").visible)
            Recorder.phase = "arming"
            verify(!on())
            Recorder.phase = "idle"
            verify(on())
            Recorder.setup = setup({ camera: false })
            verify(!on() && !item("stage").visible)
            Recorder.phase = "paused"
            verify(!on(), "this recording has none")
            Recorder.camera = "bubble"
            verify(on())
            Recorder.phase = "recording"
            verify(!on())
            Recorder.phase = "paused"
            win.close()
            verify(!on())
        }

        function test_one_is_chosen() {
            open()
            checkTexts()
            shoot("bubble")
            compare(item("cameraName").text, "A webcam with quite a long name")
            mouseClick(item("cameraRow"), 60, 18)
            const menu = item("menu")
            compare(menu.shown.map((a) => a.label), ["Integrated Camera", "A webcam with quite a long name"])
            compare(menu.current, 1)
            tryCompare(menu, "opacity", 1)
            shoot("menu")
            checkTexts()
            menu.run(0)
            compare(Recorder.last(), ["chooseCamera", "Lid@usb-1"])
            Recorder.setup = setup({ cameras: [two[1]], camera: false })
            mouseClick(item("cameraRow"), 60, 18)
            compare(Recorder.last(), ["useCamera", true])
            Recorder.setup = setup({ cameras: [] })
            compare(item("cameraRow").meta, "None connected")
            verify(!item("cameraRow").enabled && !item("stage").visible)
            verify(item("start").enabled)
        }

        function test_the_bubble_is_dragged_to_its_place() {
            open()
            const box = part("box"), bubble = part("bubble")
            fuzzyCompare(box.width / box.height, 3440 / 1440, 0.02)
            fuzzyCompare(bubble.x, 0.0125 * box.width, 1)
            fuzzyCompare(bubble.width, bubble.height, 1)
            const middle = bubble.width / 2
            mousePress(bubble, middle, middle)
            mouseMove(bubble, middle + 40, middle)
            mouseMove(bubble, middle + 80, middle - 30)
            const there = Qt.point(bubble.x, bubble.y)
            verify(there.x > 40)
            mouseRelease(bubble, middle, middle)
            const [name, x, y] = Recorder.last()
            compare(name, "moveBubble")
            fuzzyCompare(x, (there.x + middle) / box.width, 0.01)
            fuzzyCompare(y, (there.y + middle) / box.height, 0.01)
            Recorder.setup = setup({ stage: stage({ x: 0.8, y: 0.03 }) })
            tryVerify(() => Math.abs(bubble.x - 0.8 * box.width) < 1 && Math.abs(bubble.y - 0.03 * box.height) < 1)
            // Never out of the picture.
            mousePress(bubble, middle, middle)
            for (const to of [50, 200, 900])
                mouseMove(bubble, middle + to, middle)
            verify(bubble.x + bubble.width <= box.width)
            mouseRelease(bubble, middle, middle)
            // And with the keys.
            bubble.forceActiveFocus()
            keyClick(Qt.Key_Left)
            fuzzyCompare(Recorder.last()[1], 0.8 + 0.113 / 2 - 0.1, 0.001)
        }

        function test_its_looks() {
            open()
            mouseClick(part("form-tall"))
            compare(Recorder.last(), ["setBubbleForm", "tall"])
            part("form-square").forceActiveFocus()
            keyClick(Qt.Key_Space)
            compare(Recorder.last(), ["setBubbleForm", "square"])
            part("bubbleSize").picked("large")
            compare(Recorder.last(), ["setBubbleSize", "large"])
            mouseClick(part("mirror"))
            compare(Recorder.last(), ["setMirrored", true])
            Recorder.setup = setup({ stage: stage({ width: 0.151, height: 0.2, y: 0.77, form: "wide", roundness: 0.1 }), mirrored: true })
            settle()
            shoot("wide")
        }

        function test_nothing_but_the_camera() {
            open({ what: "camera", camera: false, stage: { width: 1920, height: 1080, bubble: stage().bubble },
                   sizes: [{ side: 1080, width: 1920, height: 1080 }, { side: 720, width: 1280, height: 720 }] })
            verify(on() && item("stage").visible && part("wholePicture").visible)
            for (const name of ["bubble", "form-circle", "bubbleSize"])
                verify(!part(name).visible, name)
            for (const name of ["pointerRow", "rateRow", "screenRow"])
                verify(!item(name).visible, name)
            verify(part("mirror").visible && item("pcSoundRow").visible)
            compare(win.sizeActions.map((a) => a.detail), ["the most this PC keeps up with", "1920 × 1080", "1280 × 720"])
            checkTexts()
            shoot("alone")
            Recorder.setup = setup({ what: "camera", cameraTrouble: "Another app is using the camera." })
            verify(part("cameraTrouble").visible && !part("wholePicture").visible)
            checkTexts()
            shoot("trouble")
        }

        function test_paused_it_can_fill_the_video() {
            open()
            Recorder.phase = "paused"
            Recorder.camera = "bubble"
            settle()
            checkTexts()
            shoot("paused")
            item("shown").picked("whole")
            compare(Recorder.last(), ["showCamera", "whole"])
            Recorder.camera = "whole"
            const stage = item("pausedStage")
            verify(findChild(stage, "wholePicture").visible && !findChild(stage, "bubble").visible)
            Recorder.camera = "nothing"
            verify(!findChild(stage, "wholePicture").visible && !findChild(stage, "bubble").visible)
            settle()
            checkTexts()
        }
    }
}
