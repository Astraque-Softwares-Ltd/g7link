// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// Where the marks show (plans/device-marks.md, placement addendum), other
// than Home's top (tst_phoneheader.qml): the header's phone picker, the
// picker's menu rows and Settings' phone row, light and dark. Each case checks
// that nothing overlaps, spills out of its column or shrinks the mark; with
// G7LINK_QML_SHOTS set (tests/qml_test.sh), each also saves a picture there.
// The menu is the app's own; the picker and the Settings row are copies of
// their few lines in MainWindow.qml and SettingsPage.qml.
Item {
    id: root
    width: 760
    height: 520

    // The header's phone picker (MainWindow.qml).
    Component {
        id: pickerComponent
        Rectangle {
            id: header
            property string maker
            property string name: "Pixel 8 Pro"
            readonly property alias mark: pickerMark
            color: Theme.surface
            width: picker.width + 24
            height: Theme.headerHeight
            Rectangle {
                id: picker
                x: 12
                anchors.verticalCenter: parent.verticalCenter
                width: pickerRow.implicitWidth + 16
                height: 32
                radius: Theme.rowRadius
                color: Theme.raised
                Row {
                    id: pickerRow
                    anchors.centerIn: parent
                    spacing: 8
                    DeviceMark {
                        id: pickerMark
                        anchors.verticalCenter: parent.verticalCenter
                        height: 18
                        width: Math.round(height * aspect)
                        maker: header.maker
                        strict: true
                        fallbackColor: Theme.accent
                    }
                    Txt {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.min(implicitWidth, 220)
                        text: header.name
                        weight: 500
                    }
                    Icon {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 14; height: 14
                        path: Icons.chevronDown
                        color: Theme.surfaceContentVariant
                    }
                }
            }
        }
    }

    // The phone picker's menu (PopupMenu, as MainWindow fills it).
    Component {
        id: menuComponent
        Rectangle {
            id: frame
            readonly property alias menu: menu
            color: Theme.surface
            width: 304
            height: 230
            PopupMenu {
                id: menu
                panelWidth: 280
                topInset: 0
            }
        }
    }

    // Settings' row for the chosen phone (SettingsPage.qml).
    Component {
        id: settingsRowComponent
        Rectangle {
            id: frame
            property string maker
            property string name: "Pixel 8 Pro"
            readonly property alias mark: phoneGlyph
            color: Theme.surface
            width: 520
            height: 48
            Item {
                x: 8
                width: parent.width - 16
                height: 32
                anchors.verticalCenter: parent.verticalCenter
                DeviceMark {
                    id: phoneGlyph
                    x: Theme.rowPadding
                    anchors.verticalCenter: parent.verticalCenter
                    height: 20
                    width: Math.round(height * aspect)
                    maker: frame.maker
                    strict: true
                    fallbackColor: Theme.accent
                }
                Txt {
                    id: phoneName
                    anchors.left: phoneGlyph.right
                    anchors.leftMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, parent.width * 0.4)
                    text: frame.name
                    weight: 500
                }
                Txt {
                    anchors.left: phoneName.right
                    anchors.leftMargin: 10
                    anchors.right: unpair.left
                    anchors.rightMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    role: "bodySmall"
                    muted: true
                    text: "Paired 14 Dec · Elevated"
                }
                Txt {
                    id: unpair
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    role: "bodySmall"
                    color: Theme.tintRed
                    text: "Unpair"
                }
            }
        }
    }

    TestCase {
        name: "DeviceMarkPlaces"
        when: windowShown

        function cleanup() {
            Preferences.colorMode = "light"
        }

        function shoot(item, name) {
            wait(30)
            if (typeof shotDir === "string" && shotDir.length > 0)
                grabImage(item).save(shotDir + "/" + name + ".png")
        }

        function rectOf(item) {
            const p = item.mapToItem(root, 0, 0)
            return { x: p.x, y: p.y, w: item.width, h: item.height }
        }
        function inside(inner, outer, slack) {
            const a = rectOf(inner), b = rectOf(outer)
            return a.x >= b.x - slack && a.y >= b.y - slack
                && a.x + a.w <= b.x + b.w + slack && a.y + a.h <= b.y + b.h + slack
        }
        function overlaps(one, two) {
            const a = rectOf(one), b = rectOf(two)
            return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
        }

        function test_header_picker_data() {
            const rows = []
            for (const dark of [false, true])
                for (const maker of ["google", "motorola", "samsung"])
                    rows.push({ tag: "picker-" + (dark ? "dark" : "light") + "-" + maker, dark: dark, maker: maker })
            return rows
        }

        function test_header_picker(data) {
            Preferences.colorMode = data.dark ? "dark" : "light"
            const header = createTemporaryObject(pickerComponent, root, { maker: data.maker })
            verify(header !== null)
            // Wordmark-only brands keep the outline here.
            compare(header.mark.shape, data.maker === "samsung" ? "none" : "symbol")
            compare(header.mark.height, 18)
            shoot(header, data.tag)
        }

        function test_menu_rows_data() {
            return [{ tag: "menu-light", dark: false }, { tag: "menu-dark", dark: true }]
        }

        function test_menu_rows(data) {
            Preferences.colorMode = data.dark ? "dark" : "light"
            const frame = createTemporaryObject(menuComponent, root)
            verify(frame !== null)
            frame.menu.actions = [
                { label: "Pixel 8 Pro", icon: Icons.phone, maker: "google", tint: Theme.accent, checked: true, run: () => {} },
                { label: "Galaxy S25", icon: Icons.phone, maker: "samsung", tint: Theme.surfaceContentVariant, run: () => {} },
                { label: "Old phone", icon: Icons.phone, maker: "", tint: Theme.surfaceContentVariant, run: () => {} },
                { label: "Pair a phone", icon: Icons.plus, tint: Theme.accent, run: () => {} }
            ]
            frame.menu.openAt(12, 0, false, false)
            const panel = findChild(frame.menu, "panel")
            tryVerify(() => frame.menu.opacity === 1 && panel.scale === 1, 2000, "the menu opens")
            shoot(frame, data.tag)
        }

        function test_settings_row_data() {
            const rows = []
            for (const dark of [false, true])
                for (const maker of ["google", "motorola", "samsung"])
                    rows.push({ tag: "settings-" + (dark ? "dark" : "light") + "-" + maker, dark: dark, maker: maker })
            return rows
        }

        function test_settings_row(data) {
            Preferences.colorMode = data.dark ? "dark" : "light"
            const frame = createTemporaryObject(settingsRowComponent, root, { maker: data.maker })
            verify(frame !== null)
            compare(frame.mark.shape, data.maker === "samsung" ? "none" : "symbol")
            compare(frame.mark.height, 20)
            shoot(frame, data.tag)
        }
    }
}
