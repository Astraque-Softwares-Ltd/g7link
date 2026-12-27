// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import QtTest
import app.g7link

// The windows App.qml loads when they're wanted. It has no window itself, and
// Qt keeps a window back until there's one around its Loader.
Item {
    width: 200
    height: 200

    QtObject {
        id: app
        readonly property Loader loader: Loader { active: false }
    }

    TestCase {
        name: "WindowLoaders"
        when: windowShown

        function cleanup() {
            app.loader.active = false
            app.loader.source = ""
            Recorder.phase = "idle"
            Recorder.pen = ""
            Recorder.question = ""
            AppController.laserActive = false
        }
        function test_it_shows_data() {
            return [
                { tag: "RecorderWindow" }, { tag: "RecorderPicker" }, { tag: "RecorderCountdown" },
                { tag: "RecorderBar" }, { tag: "RecorderPen" }, { tag: "RecorderNotes" },
                { tag: "RecordingsWindow" }, { tag: "LaserOverlay" }
            ]
        }
        function test_it_shows(window) {
            if (window.tag === "RecorderPicker")
                Recorder.question = JSON.stringify({ kind: "part", width: 640, height: 480 })
            else if (window.tag === "RecorderPen")
                Recorder.pen = JSON.stringify({ color: 0, still: true })
            app.loader.source = Qt.resolvedUrl("../../qml/" + window.tag + ".qml")
            app.loader.active = true
            verify(app.loader.item, window.tag)
            AppController.laserActive = window.tag === "LaserOverlay"
            tryVerify(() => app.loader.item.visible, 2000)
        }
    }
}
