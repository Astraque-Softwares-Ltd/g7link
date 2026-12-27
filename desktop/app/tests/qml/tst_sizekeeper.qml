// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import QtTest
import app.g7link

Item {
    width: 200
    height: 200

    Component {
        id: windowComponent
        Window {
            id: win
            property int wide: 120
            property int tall: 90
            property int insisted: 0
            // A desktop that doesn't give in.
            property bool insists: false
            visible: true
            onHeightChanged: {
                if (insists && height !== 50) {
                    insisted += 1
                    height = 50
                }
            }
            SizeKeeper { objectName: "keeper"; window: win; wide: win.wide; tall: win.tall }
        }
    }

    TestCase {
        name: "SizeKeeper"
        when: windowShown

        function test_an_older_size_is_undone() {
            const win = createTemporaryObject(windowComponent, this)
            win.width = 60
            win.height = 40
            tryCompare(win, "height", 90)
            compare(win.width, 120)
            // It still follows what's in it.
            win.tall = 130
            tryCompare(win, "height", 130)
        }
        function test_it_takes_a_new_size_in_one_step_and_not_while_it_is_drawn() {
            const win = createTemporaryObject(windowComponent, this)
            compare([win.width, win.height], [120, 90])
            tryCompare(findChild(win, "keeper"), "drawn", true)
            const sizes = []
            win.widthChanged.connect(() => sizes.push([win.width, win.height]))
            win.heightChanged.connect(() => sizes.push([win.width, win.height]))
            for (const tall of [130, 60]) {
                win.tall = tall
                compare(sizes, [])
                tryCompare(win, "height", tall)
                compare(sizes, [[120, tall]])
                compare([win.minimumWidth, win.minimumHeight, win.maximumWidth, win.maximumHeight], [120, tall, 120, tall])
                sizes.length = 0
            }
            // One that isn't there yet has its size when it comes.
            win.visible = false
            win.tall = 75
            compare(win.height, 75)
        }
        function test_a_desktop_that_insists_gets_its_way() {
            const win = createTemporaryObject(windowComponent, this)
            win.insists = true
            win.height = 50
            wait(500)
            compare(win.height, 50)
            compare(win.insisted, 3)
        }
    }
}
