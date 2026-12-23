// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// The Connection Doctor's list of recent drops. With G7LINK_QML_SHOTS set
// (tests/qml_test.sh), the sheet is saved there.
Item {
    id: root
    width: 720
    height: 620

    Rectangle {
        anchors.fill: parent
        color: Theme.surface
    }

    Component {
        id: sheetComponent
        DoctorSheet {}
    }

    TestCase {
        name: "DoctorSheet"
        when: windowShown

        readonly property int started: 1766500000
        readonly property string startedText: new Date(started * 1000).toLocaleString(Qt.locale(), Locale.ShortFormat)

        function init() {
            AppController.doctorChecks = JSON.stringify([
                { id: "device0", outcome: "warn", title: "Pixel isn't connected",
                  detail: "Last seen 3 hours ago. Pixel went to sleep.", fix: "reconnect" },
                { id: "network", outcome: "ok", title: "Connected to a network", detail: "" }])
        }
        function cleanup() {
            AppController.doctorChecks = []
            AppController.doctorDrops = ""
            DeviceList.clear()
            Preferences.colorMode = "light"
        }

        function opened() {
            const sheet = createTemporaryObject(sheetComponent, root)
            verify(sheet !== null, "the sheet")
            sheet.open()
            tryVerify(() => sheet.opened, 2000, "it opens")
            return sheet
        }
        function shoot(name) {
            wait(400)
            if (typeof shotDir === "string" && shotDir.length > 0)
                grabImage(root).save(shotDir + "/" + name + ".png")
        }
        // The texts shown under `item`, top to bottom.
        function texts(item) {
            let found = []
            if (!item.visible)
                return found
            if (item.textFormat !== undefined && item.text.length > 0)
                found.push(item.text)
            for (let i = 0; i < item.children.length; ++i)
                found = found.concat(texts(item.children[i]))
            return found
        }
        function drops(list) {
            AppController.doctorDrops = JSON.stringify(list)
        }

        function test_nothing_is_said_until_the_drops_are_read() {
            const shown = texts(opened())
            verify(shown.indexOf("Pixel isn't connected") >= 0, "the checks are there: " + shown)
            compare(shown.indexOf("Recent drops"), -1)
            compare(shown.indexOf("No drops in the last 30 days."), -1)
        }

        function test_no_drops() {
            drops([])
            const shown = texts(opened())
            const at = shown.indexOf("Recent drops")
            verify(at > shown.indexOf("Connected to a network"), "after the checks: " + shown)
            compare(shown[at + 1], "No drops in the last 30 days.")
            shoot("doctor-no-drops")
        }

        function test_drops() {
            DeviceList.append({ deviceId: "1" })
            drops([{ device: "Pixel", label: "Pixel was asleep", started: started, ended: 0 },
                   { device: "Pixel", label: "USB cable unplugged", started: started, ended: started + 90 }])
            const sheet = opened()
            let shown = texts(sheet)
            const at = shown.indexOf("Recent drops")
            compare(shown.slice(at + 1, at + 5),
                    ["Pixel was asleep", startedText + " · still offline", "USB cable unplugged", startedText + " · 1 min"])
            compare(shown.indexOf("No drops in the last 30 days."), -1)

            // With a second device, each row says whose drop it was.
            DeviceList.append({ deviceId: "2" })
            shown = texts(sheet)
            compare(shown[at + 2], "Pixel · " + startedText + " · still offline")
        }

        function test_length_data() {
            return [{ tag: "under a minute", seconds: 59, text: "59 s" },
                    { tag: "a minute", seconds: 60, text: "1 min" },
                    { tag: "under an hour", seconds: 3599, text: "59 min" },
                    { tag: "an hour", seconds: 3600, text: "1 h 0 min" },
                    { tag: "under a day", seconds: 86399, text: "23 h 59 min" },
                    { tag: "a day", seconds: 86400, text: "1 d 0 h" },
                    { tag: "days", seconds: 9 * 86400 + 3 * 3600, text: "9 d 3 h" },
                    { tag: "the clock was set back", seconds: -40, text: "0 s" }]
        }
        function test_length(data) {
            drops([{ device: "Pixel", label: "Pixel was asleep", started: started, ended: started + data.seconds }])
            const shown = texts(opened())
            compare(shown[shown.indexOf("Pixel was asleep") + 1], startedText + " · " + data.text)
        }

        function test_long_texts_wrap_in_the_sheet_data() {
            return [{ tag: "light" }, { tag: "dark" }]
        }
        function test_long_texts_wrap_in_the_sheet(data) {
            Preferences.colorMode = data.tag
            const name = "Someone's phone with quite a long name that somebody typed in"
            DeviceList.append({ deviceId: "1" })
            DeviceList.append({ deviceId: "2" })
            drops([{ device: name, label: "G7 Link wasn't running on " + name, started: started, ended: 0 },
                   { device: name, label: "On the same network, but couldn't connect", started: started,
                     ended: started + 3 * 86400 },
                   { device: "Tab", label: "Tab went to sleep", started: started, ended: started + 4000 }])
            const sheet = opened()
            const check = item => {
                if (!item.visible)
                    return
                if (item.textFormat !== undefined && item.text.length > 0) {
                    verify(!item.truncated, "cut off: " + item.text)
                    verify(item.contentWidth <= item.width + 1, "too wide: " + item.text)
                }
                for (let i = 0; i < item.children.length; ++i)
                    check(item.children[i])
            }
            check(sheet)
            shoot("doctor-drops-" + data.tag)
        }
    }
}
