// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// What the controls at the edge of the screen are told to be, and what a click
// on them does.
Item {
    id: root
    width: 200
    height: 200

    Component { id: barComponent; RecorderFloat {} }

    TestCase {
        name: "RecorderFloat"
        when: windowShown

        property var bar: null

        function init() {
            Recorder.asks = []
            Recorder.seconds = 62
            Recorder.phase = "recording"
            bar = createTemporaryObject(barComponent, root)
            verify(bar)
        }
        function cleanup() {
            Recorder.phase = "idle"
            Recorder.canDraw = false
            Recorder.hears = false
            Recorder.muted = false
            Recorder.camera = ""
            Recorder.trouble = ""
            Recorder.seconds = 0
        }
        function said() {
            const shown = Recorder.asks.filter((ask) => ask[0] === "showBar")
            verify(shown.length > 0)
            return JSON.parse(shown[shown.length - 1][1])
        }
        function acts() { return said().buttons.map((button) => button.act) }
        function button(act) { return said().buttons.find((button) => button.act === act) }
        function done() { return Recorder.asks.filter((ask) => ask[0] !== "showBar") }

        function test_it_says_all_the_recorder_needs() {
            const spec = said()
            compare(spec.says, "1:02")
            verify(spec.wide > 0)
            const isColor = (text) => /^#([0-9a-f]{6}|[0-9a-f]{8})$/.test(text)
            verify([spec.time, spec.surface, spec.line, spec.text].every(isColor), JSON.stringify(spec))
            for (const button of spec.buttons) {
                compare(Object.keys(button).sort(), ["act", "apart", "color", "filled", "label", "main", "path"])
                verify(button.label.length > 0 && button.path.length > 0 && isColor(button.color), button.act)
            }
            compare(spec.buttons.filter((button) => button.main).map((button) => button.act), ["stop"])
            Recorder.seconds = 3725
            compare(said().says, "1:02:05")
        }

        function test_only_what_there_is_is_offered() {
            compare(acts(), ["stop", "pause", "restart", "cancel", "more"])
            verify(button("more").apart)
            Recorder.hears = true
            compare(acts(), ["stop", "pause", "restart", "cancel", "mute", "more"])
            verify(button("mute").apart && !button("more").apart)
            Recorder.canDraw = true
            Recorder.camera = "bubble"
            compare(acts(), ["stop", "pause", "restart", "cancel", "draw", "mute", "camera", "more"])
            // One line between what ends it and the rest.
            compare(said().buttons.filter((button) => button.apart).map((button) => button.act), ["draw"])
            compare(button("camera").label, "Only the camera")
            Recorder.phase = "paused"
            compare(acts()[1], "resume")
        }

        function test_a_click_does_what_it_says() {
            Recorder.asks = []
            for (const act of ["pause", "resume", "stop"]) {
                Recorder.barClicked(act)
                compare(Recorder.last(), [act])
            }
            Recorder.barClicked("mute")
            compare(Recorder.last(), ["mute", true])
            Recorder.barClicked("camera")
            compare(Recorder.last(), ["nextCamera"])
            Recorder.barClicked("draw")
            compare(Recorder.last(), ["draw", true])
            Recorder.barClicked("more")
            compare(Recorder.last(), ["open"])
        }

        function test_what_loses_the_recording_takes_a_second_click() {
            for (const act of ["cancel", "restart"]) {
                const before = button(act).label
                Recorder.asks = []
                Recorder.barClicked(act)
                compare(done(), [])
                verify(button(act).label !== before)
                Recorder.barClicked(act)
                compare(done(), [[act]])
                compare(button(act).label, before)
            }
            // Something else in between: it isn't meant any more.
            Recorder.asks = []
            Recorder.barClicked("cancel")
            Recorder.barClicked("restart")
            Recorder.barClicked("cancel")
            compare(done(), [])
            Recorder.barClicked("pause")
            Recorder.barClicked("cancel")
            compare(done(), [["pause"]])
            bar.unsure.interval = 20
            bar.unsure.restart()
            tryCompare(bar, "sure", "")
        }

        function test_what_is_wrong_is_told() {
            const well = said().time
            Recorder.trouble = "This PC can't keep up."
            compare(said().trouble, "This PC can't keep up.")
            verify(said().time !== well)
        }

        function test_it_is_gone_with_what_asked_for_it() {
            bar.destroy()
            tryVerify(() => Recorder.last()[0] === "hideBar")
        }
    }
}
