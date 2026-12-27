// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// The shortcuts on the settings page: the keys they come with, others the user
// presses, off, and what the desktop doesn't let G7 Link use. With
// G7LINK_QML_SHOTS set to a folder, pictures of it are saved there.
Item {
    id: root
    width: 760
    height: 900

    Rectangle { anchors.fill: parent; color: Theme.surface }
    Component { id: page; SettingsShortcuts { width: root.width } }

    TestCase {
        name: "ShortcutsPage"
        when: windowShown

        readonly property var own: ({
            paletteShortcut: ["commandPaletteHotkey", "Ctrl+Alt+Space"],
            shelfShortcut: ["shelfHotkey", "Ctrl+Alt+S"],
            photoShortcut: ["continuityPhotoHotkey", "Ctrl+Alt+C"],
            scanShortcut: ["continuityScanHotkey", "Ctrl+Alt+D"],
            recorderShortcut: ["recorderHotkey", "Ctrl+Alt+R"]
        })
        property var item: null

        function init() {
            for (const name in own)
                Preferences[own[name][0]] = own[name][1]
            Preferences.recorderPauseHotkey = ""
            Preferences.shortcutsNote = ""
            Preferences.askedAgain = 0
            item = createTemporaryObject(page, root)
            verify(item)
            waitForRendering(item)
        }
        function find(name, inside) {
            const found = findChild(inside || item, name)
            verify(found, name)
            return found
        }
        // Clicks land where things are once they're laid out.
        function click(target) {
            waitForPolish(target.parent)
            mouseClick(target)
        }
        function press(row, key, modifiers) {
            const input = find("input", find(row))
            click(input)
            verify(input.activeFocus)
            keyClick(key, modifiers)
        }
        function shot(name) {
            waitForRendering(item)
            if (shotDir.length > 0)
                grabImage(root).save(shotDir + "/" + name + ".png")
        }

        function test_each_can_have_other_keys_and_the_first_ones_back() {
            for (const name in own) {
                const [setting, keys] = own[name]
                const row = find(name)
                verify(!find("reset", row).visible)
                compare(find("input", row).text, keys)

                press(name, Qt.Key_F9, Qt.ControlModifier | Qt.MetaModifier)
                compare(Preferences[setting], "Ctrl+Super+F9")
                compare(find("input", row).text, "Ctrl+Super+F9")
                click(find("reset", row))
                compare(Preferences[setting], keys)

                click(find("off", row))
                compare(Preferences[setting], "")
                verify(!find("off", row).visible)
                compare(find("input", row).text, "Off")
                click(find("reset", row))
                compare(Preferences[setting], keys)
            }
        }

        // The desktop's own settings can change them too.
        function test_keys_from_elsewhere_show() {
            press("shelfShortcut", Qt.Key_Z, Qt.ControlModifier | Qt.AltModifier)
            Preferences.shelfHotkey = "Super+F8"
            compare(find("input", find("shelfShortcut")).text, "Super+F8")
        }

        function test_other_keys_data() {
            return [
                { tag: "arrow", key: Qt.Key_Left, keys: "Ctrl+Alt+Left" },
                { tag: "page", key: Qt.Key_PageDown, keys: "Ctrl+Alt+PageDown" },
                { tag: "enter", key: Qt.Key_Return, keys: "Ctrl+Alt+Enter" },
                { tag: "sign", key: Qt.Key_Equal, keys: "Ctrl+Alt+=" },
                { tag: "digit", key: Qt.Key_7, keys: "Ctrl+Alt+7" },
                { tag: "nothing", key: Qt.Key_Escape, keys: "" }
            ]
        }
        function test_other_keys(data) {
            press("recorderPauseShortcut", data.key, Qt.ControlModifier | Qt.AltModifier)
            compare(Preferences.recorderPauseHotkey, data.keys)
            verify(!find("reset", find("recorderPauseShortcut")).visible)
        }

        function test_what_the_desktop_says() {
            const note = find("shortcutsNote")
            verify(!note.visible)
            shot("shortcuts")
            Preferences.shortcutsNote = "ask"
            verify(note.visible)
            waitForRendering(item)
            click(find("askAgain"))
            compare(Preferences.askedAgain, 1)
            shot("shortcuts-ask")
            Preferences.shortcutsNote = "none"
            verify(!find("askAgain").visible)
            verify(note.description.indexOf("--task record-toggle") > 0)
            shot("shortcuts-none")
        }
    }
}
