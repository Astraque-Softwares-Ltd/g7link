// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// Where the marks show (plans/device-marks.md, placement addendum): the Home
// card's pair at both of its widths, the header's phone picker, the picker's
// menu rows and Settings' phone row, light and dark. Each case checks that
// nothing overlaps, spills out of its column or shrinks the mark; with
// G7LINK_QML_SHOTS set (tests/qml_test.sh), each also saves a picture there.
// The pair and the menu are the app's own; the picker and the Settings row
// are copies of their few lines in MainWindow.qml and SettingsPage.qml.
Item {
    id: root
    width: 760
    height: 520

    // The top of the Home card's right-hand column, as HomePage lays it out.
    Component {
        id: cardComponent
        Rectangle {
            id: card
            property int contentWidth: 208
            property bool online: true
            property string maker: "google"
            property string distro: "ubuntu"
            property string phoneName: "Pixel 8 Pro"
            property string pcName: "studio-laptop"
            property string linkText: online ? "Wi‑Fi · 4 ms" : "Offline · 3 hours ago"
            readonly property alias pair: pair
            color: Theme.surface
            width: contentWidth + 32
            height: side.height + 32
            Column {
                id: side
                x: 16
                y: 16
                width: card.contentWidth
                spacing: 14
                DevicePair {
                    id: pair
                    width: parent.width
                    maker: card.maker
                    kind: "phone"
                    online: card.online
                    phoneName: card.phoneName
                    phoneDetail: "Android 16 · 5G"
                    distro: card.distro
                    pcName: card.pcName
                    pcDetail: "Ubuntu 26.04"
                    nameActions: IconButton {
                        width: 24; height: 24
                        iconSize: 12
                        iconPath: Icons.edit
                        label: "Set nickname"
                    }
                    TextAction {
                        iconPath: card.online ? Icons.wifi : Icons.unlink
                        iconColor: card.online ? Theme.tintTeal : Theme.surfaceContentVariant
                        text: card.linkText
                    }
                }
                Flow {
                    width: parent.width
                    spacing: 4
                    TextAction { visible: card.online; text: "Disconnect" }
                    TextAction { visible: !card.online; text: "Stop reconnecting" }
                    TextAction { visible: !card.online; text: "Troubleshoot" }
                }
                Column {
                    width: parent.width
                    spacing: 6
                    Item {
                        width: parent.width
                        height: batteryText.height
                        Txt { role: "bodySmall"; muted: true; text: "Battery" }
                        Txt {
                            id: batteryText
                            anchors.right: parent.right
                            role: "bodySmall"
                            color: Theme.batteryColor(80)
                            text: "80%"
                        }
                    }
                    Rectangle {
                        width: parent.width
                        height: 4
                        radius: 2
                        color: Theme.selection
                        Rectangle { width: parent.width * 0.8; height: 4; radius: 2; color: Theme.batteryColor(80) }
                    }
                }
            }
        }
    }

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

        function checkPair(card, label) {
            const pair = card.pair
            const phoneTile = findChild(pair, "phoneTile")
            const pcTile = findChild(pair, "pcTile")
            const chip = findChild(pair, "chip")
            verify(phoneTile && pcTile && chip, label + ": the pair's parts")
            verify(inside(phoneTile, pair, 0) && inside(pcTile, pair, 0), label + ": the tiles fit")
            verify(!overlaps(phoneTile, pcTile), label + ": the tiles apart")
            verify(inside(chip, pair, 0), label + ": the link's chip fits")
            verify(!overlaps(chip, phoneTile) && !overlaps(chip, pcTile), label + ": the chip clear of the tiles")
            for (const mark of [pair.phoneMark, pair.pcMark]) {
                const tile = mark === pair.phoneMark ? phoneTile : pcTile
                verify(inside(mark, tile, 0), label + ": the mark inside its tile")
                verify(mark.width <= 52 && mark.height <= 34, label + ": the mark within 52 x 34")
                verify(mark.shape === "none" || Math.max(mark.width, mark.height) >= 34
                       || mark.width >= 52, label + ": the mark as large as the tile allows")
            }
            const half = pair.column
            for (const name of ["phoneName", "phoneDetail", "pcName", "pcDetail"]) {
                const text = findChild(pair, name)
                verify(text !== null, label + ": " + name)
                const r = rectOf(text), p = rectOf(pair)
                const left = name.startsWith("phone") ? p.x : p.x + half
                verify(r.x >= left - 0.5 && r.x + r.w <= left + half + 0.5,
                       label + ": " + name + " in its column (" + r.x + ", " + r.w + ")")
                verify(text.lineCount <= 1, label + ": " + name + " on one line")
            }
            verify(!overlaps(findChild(pair, "phoneName"), findChild(pair, "pcName")), label + ": the names apart")
        }

        function test_home_card_pair_data() {
            const rows = []
            for (const width of [208, 268])
                for (const dark of [false, true])
                    for (const online of [true, false])
                        for (const maker of ["google", "samsung", "nosuch"])
                            rows.push({ tag: "card-" + width + "-" + (dark ? "dark" : "light") + "-"
                                             + (online ? "online" : "offline") + "-" + (maker || "none"),
                                        width: width, dark: dark, online: online, maker: maker, distro: "ubuntu" })
            // The plate: a maker or a distribution without a file for the theme.
            rows.push({ tag: "card-208-light-online-motorola", width: 208, dark: false, online: true, maker: "motorola", distro: "ubuntu" })
            rows.push({ tag: "card-208-dark-online-redmi-debian", width: 208, dark: true, online: true, maker: "redmi", distro: "debian" })
            rows.push({ tag: "card-268-dark-offline-nubia-arch", width: 268, dark: true, online: false, maker: "nubia", distro: "arch" })
            rows.push({ tag: "card-268-light-online-oneplus-tux", width: 268, dark: false, online: true, maker: "oneplus", distro: "" })
            // Long names elide; a long link text goes under the tiles.
            rows.push({ tag: "card-208-light-offline-long-names", width: 208, dark: false, online: false, maker: "xiaomi", distro: "fedora",
                        phoneName: "Workshop Galaxy Z Fold7 Ultra", pcName: "workshop-desktop-HP-EliteBook-840" })
            return rows
        }

        function test_home_card_pair(data) {
            Preferences.colorMode = data.dark ? "dark" : "light"
            const props = { contentWidth: data.width, online: data.online, maker: data.maker, distro: data.distro }
            if (data.phoneName)
                props.phoneName = data.phoneName
            if (data.pcName)
                props.pcName = data.pcName
            const card = createTemporaryObject(cardComponent, root, props)
            verify(card !== null)
            checkPair(card, data.tag)
            compare(card.pair.phoneMark.dimmed, !data.online)
            shoot(card, data.tag)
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
