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
            width: wide
            height: tall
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
            compare(win.height, 130)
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
