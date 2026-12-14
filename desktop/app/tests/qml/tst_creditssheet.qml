// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// Settings, About: "Logos and credits" opens a sheet showing TRADEMARKS.md as
// the app carries it, scrollable, with its links live. With G7LINK_QML_SHOTS
// set (tests/qml_test.sh), the row and the sheet are saved there.
Item {
    id: root
    width: 900
    height: 640

    Rectangle {
        anchors.fill: parent
        color: Theme.surface
    }

    Component {
        id: pageComponent
        SettingsPage {
            width: root.width
            height: root.height
            active: true
            currentSection: "about"
        }
    }

    TestCase {
        name: "CreditsSheet"
        when: windowShown

        function cleanup() {
            Preferences.colorMode = "light"
        }

        function shoot(item, name) {
            wait(50)
            if (typeof shotDir === "string" && shotDir.length > 0)
                grabImage(item).save(shotDir + "/" + name + ".png")
        }

        function findByTitle(item, title) {
            if (item.title === title)
                return item
            for (let i = 0; i < item.children.length; ++i) {
                const found = findByTitle(item.children[i], title)
                if (found)
                    return found
            }
            return null
        }
        function findSheetText(item) {
            if (item.textFormat === Text.MarkdownText && item.linkColor !== undefined)
                return item
            for (let i = 0; i < item.children.length; ++i) {
                const found = findSheetText(item.children[i])
                if (found)
                    return found
            }
            return null
        }
        function firstLink(text) {
            for (let y = 0; y < text.height; y += 3)
                for (let x = 0; x < text.width; x += 4) {
                    const link = text.linkAt(x, y)
                    if (link.length > 0)
                        return link
                }
            return ""
        }

        function test_credits_data() {
            return [{ tag: "light", dark: false }, { tag: "dark", dark: true }]
        }

        function test_credits(data) {
            Preferences.colorMode = data.dark ? "dark" : "light"
            const page = createTemporaryObject(pageComponent, root)
            verify(page !== null, "Settings opens")
            const row = findByTitle(page, "Logos and credits")
            verify(row !== null && row.visible, "About has the row")
            shoot(page, "settings-about-" + data.tag)

            const text = findSheetText(page)
            verify(text !== null, "the sheet's text")
            tryVerify(() => text.text.indexOf("Larry Ewing") >= 0, 2000, "Tux's credit is shown")
            verify(text.text.startsWith("# Trademarks"), "the whole file")
            verify(text.text.indexOf("CC BY-SA 4.0") >= 0, "the licences are named")
            verify(text.height > 2000, "drawn in full: " + text.height)
            verify(firstLink(text).startsWith("https://"), "its addresses are links")
            // Every address, Commons' too, is a link in the accent, not Qt's blue.
            const anchors = text.text.split("<a href=").length - 1
            const addresses = text.text.split(/https?:\/\/|@isc/).length - 1
            compare(anchors * 2, addresses, "an address is its link's target and its text")
            verify(text.text.indexOf('<a href="https://commons.wikimedia.org/wiki/File:Tux.png"') >= 0)
            verify(text.text.indexOf('<a href="https://commons.wikimedia.org/wiki/File:Xiaomi_logo_(2021-).svg"') >= 0,
                   "a bracket in an address stays in it")
            verify(text.text.indexOf('<a href="https://terms.archlinux.org/docs/trademark-policy/"') >= 0,
                   "a bracket around one doesn't")
            verify(text.text.indexOf('style="color:' + Theme.accent + '"') >= 0)

            // The row's Open button opens the sheet.
            const open = row.children[row.children.length - 1].children[0]
            mouseClick(open)
            let sheet = text.parent
            while (sheet && sheet.opened === undefined)
                sheet = sheet.parent
            verify(sheet !== null, "the sheet")
            tryVerify(() => sheet.opened, 2000, "the sheet opens")
            wait(400)
            shoot(page, "credits-sheet-" + data.tag)
            // Further down: the makers' table, the distributions', the end.
            let flick = text.parent
            while (flick && flick.contentY === undefined)
                flick = flick.parent
            verify(flick !== null && flick.interactive, "the sheet scrolls")
            for (const [part, at] of [["makers", 0.12], ["distros", 0.55], ["end", 1]]) {
                flick.contentY = Math.round((flick.contentHeight - flick.height) * at)
                shoot(page, "credits-sheet-" + data.tag + "-" + part)
            }
        }
    }
}
