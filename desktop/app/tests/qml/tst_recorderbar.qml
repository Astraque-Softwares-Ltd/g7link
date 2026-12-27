// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import QtTest
import app.g7link

// The bar that's there while a window or the camera is recorded. With
// G7LINK_QML_SHOTS set to a folder, pictures of it are saved there.
Item {
    id: root
    width: 200
    height: 200

    Component { id: barComponent; RecorderBar {} }

    TestCase {
        name: "RecorderBar"
        when: windowShown

        property var bar: null

        function open(phase) {
            Recorder.asks = []
            Recorder.phase = phase
            Recorder.seconds = 62
            bar = createTemporaryObject(barComponent, root)
            verify(bar)
            tryVerify(() => bar.contentItem.width === bar.width && bar.contentItem.height === bar.height)
            waitForRendering(bar.contentItem, 100)
        }
        function cleanup() {
            Recorder.hears = false
            Recorder.muted = false
            Recorder.camera = ""
            Recorder.trouble = ""
            Recorder.phase = "idle"
        }
        function item(name) {
            const found = findChild(bar, name) || findChild(bar.contentItem, name)
            verify(found, name)
            return found
        }
        function says() { return item("says").text }
        function shoot(name) {
            if (shotDir.length === 0)
                return
            for (const dark of [false, true]) {
                Preferences.colorMode = dark ? "dark" : "light"
                wait(300)
                grabImage(bar.contentItem).save(shotDir + "/recorder-bar-" + name + (dark ? "-dark" : "-light") + ".png")
            }
        }

        function test_only_what_there_is_is_offered() {
            open("recording")
            compare(says(), "01:02")
            verify(!item("barMute").visible)
            verify(!item("barCamera").visible)
            const narrow = bar.width
            Recorder.hears = true
            Recorder.camera = "bubble"
            tryVerify(() => bar.width > narrow)
            verify(item("barMute").visible)
            verify(item("barCamera").visible)
            shoot("recording")
            Recorder.phase = "paused"
            shoot("paused")
        }

        function test_the_buttons_ask_for_what_they_say() {
            Recorder.hears = true
            Recorder.camera = "bubble"
            open("recording")
            mouseClick(item("barPause"))
            compare(Recorder.last(), ["pause"])
            Recorder.phase = "paused"
            compare(item("barPause").label, "Resume")
            mouseClick(item("barPause"))
            compare(Recorder.last(), ["resume"])
            mouseClick(item("barMute"))
            compare(Recorder.last(), ["mute", true])
            Recorder.muted = true
            mouseClick(item("barMute"))
            compare(Recorder.last(), ["mute", false])
            mouseClick(item("barCamera"))
            compare(Recorder.last(), ["nextCamera"])
            mouseClick(item("barMore"))
            compare(Recorder.last(), ["open"])
            mouseClick(item("barStop"))
            compare(Recorder.last(), ["stop"])
        }

        function test_the_button_under_the_pointer_says_what_it_does() {
            open("paused")
            const wide = bar.width
            compare(says(), "01:02 · paused")
            mouseMove(item("barStop"), 5, 5)
            tryCompare(item("says"), "text", "Stop and save")
            compare(bar.width, wide)
            mouseMove(item("dot"), 1, 1)
            tryCompare(item("says"), "text", "01:02 · paused")
            verify(!item("says").truncated)
            Recorder.seconds = 36000
            verify(!item("says").truncated)
        }

        function test_closing_it_never_ends_the_recording_silently() {
            open("recording")
            bar.close()
            compare(Recorder.last(), ["open"])
            verify(bar.visible)
        }

        function test_it_can_be_used_without_a_pointer() {
            open("recording")
            bar.requestActivate()
            tryVerify(() => bar.active)
            item("barPause").forceActiveFocus(Qt.TabFocusReason)
            keyClick(Qt.Key_Space)
            compare(Recorder.last(), ["pause"])
            keyClick(Qt.Key_Tab)
            verify(!item("barPause").activeFocus)
        }
    }
}
