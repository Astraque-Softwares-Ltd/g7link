// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// The top of Home's side column at both of its widths: the marks are as large
// as they may be, nothing overlaps or spills out, and long names end in "…".
// With G7LINK_QML_SHOTS set (tests/qml_test.sh), each case saves a picture.
Item {
    id: root
    width: 340
    height: 260

    Component {
        id: cardComponent
        Rectangle {
            id: card
            property int contentWidth: 208
            readonly property alias header: header
            color: Theme.surface
            width: contentWidth + 32
            height: header.height + 32
            PhoneHeader {
                id: header
                x: 16
                y: 16
                width: card.contentWidth
                maker: "google"
                online: true
                phoneName: "Pixel 8 Pro"
                phoneDetail: "Android 16 · 5G"
                battery: 78
                batteryLabel: "Battery"
                batteryText: "78%"
                distro: "ubuntu"
                pcName: "guchu"
                pcDetail: "Ubuntu 26.04"
                linkIcon: online ? Icons.wifi : Icons.unlink
                linkText: online ? "Wi‑Fi · 4 ms" : "Offline · 3 h ago"
                linkHint: "Check the connection"
                disconnectText: online ? "Disconnect" : ""
                nameActions: IconButton {
                    width: 24; height: 24
                    iconSize: 12
                    iconPath: Icons.edit
                    label: "Set nickname"
                }
            }
        }
    }
    SignalSpy { id: linkSpy; signalName: "linkClicked" }
    SignalSpy { id: disconnectSpy; signalName: "disconnectClicked" }

    TestCase {
        name: "PhoneHeader"
        when: windowShown

        function cleanup() {
            Preferences.colorMode = "light"
        }
        function card(width, values) {
            const made = createTemporaryObject(cardComponent, root, { contentWidth: width })
            verify(made)
            for (const [name, value] of Object.entries(values || {}))
                made.header[name] = value
            waitForRendering(made)
            linkSpy.target = disconnectSpy.target = made.header
            linkSpy.clear()
            disconnectSpy.clear()
            return made
        }
        function item(made, name) {
            const found = findChild(made, name)
            verify(found, name)
            return found
        }
        function rectOf(what) {
            const p = what.mapToItem(root, 0, 0)
            return { x: p.x, y: p.y, w: what.width, h: what.height }
        }
        function check(made) {
            const all = rectOf(made.header)
            const parts = ["phoneMark", "phoneName", "phoneDetail", "chargeNote", "battery", "linkText", "pc", "disconnect"]
                .map((name) => item(made, name)).filter((part) => part.visible)
            for (const part of parts) {
                const a = rectOf(part)
                verify(a.x >= all.x - 0.5 && a.x + a.w <= all.x + all.w + 0.5 && a.y >= all.y - 0.5 && a.y + a.h <= all.y + all.h + 0.5,
                       part.objectName + " is inside")
                for (const other of parts) {
                    const b = rectOf(other)
                    verify(part === other || a.x >= b.x + b.w || b.x >= a.x + a.w || a.y >= b.y + b.h - 0.5 || b.y >= a.y + a.h - 0.5,
                           part.objectName + " is clear of " + other.objectName)
                }
            }
            const mark = made.header.phoneMark
            verify(mark.width <= 56 && mark.height <= 34)
            verify(mark.width === 56 || mark.height === 34, "as large as it may be")
        }

        function test_everything_fits_data() {
            const rows = []
            for (const width of [208, 268])
                for (const dark of [false, true])
                    for (const online of [true, false])
                        for (const maker of ["google", "samsung", "nosuch"])
                            rows.push({ tag: [width, dark ? "dark" : "light", online ? "online" : "offline", maker].join("-"),
                                        width: width, dark: dark, values: { online: online, maker: maker } })
            // A maker or a distribution without a file for the theme.
            rows.push({ tag: "motorola", width: 208, dark: false, values: { maker: "motorola" } })
            rows.push({ tag: "redmi-debian", width: 208, dark: true, values: { maker: "redmi", distro: "debian" } })
            rows.push({ tag: "nubia-arch", width: 268, dark: true, values: { maker: "nubia", distro: "arch" } })
            rows.push({ tag: "oneplus-tux", width: 268, dark: false, values: { maker: "oneplus", distro: "" } })
            for (const width of [208, 268])
                rows.push({ tag: "long-" + width, width: width, dark: true,
                            values: { maker: "samsung", phoneName: "Workshop Galaxy Z Fold7 Ultra", pcName: "workshop-desktop-HP-EliteBook-840",
                                      phoneDetail: "Android 16 · 5G", charging: true, chargeNote: "~1h 12m to full", battery: 100,
                                      linkText: "Cellular · 1240 ms" } })
            return rows
        }
        function test_everything_fits(data) {
            Preferences.colorMode = data.dark ? "dark" : "light"
            const made = card(data.width, data.values)
            check(made)
            if (typeof shotDir === "string" && shotDir.length > 0)
                grabImage(made).save(shotDir + "/phoneheader-" + data.tag + ".png")
        }

        function test_this_pc_is_named_where_theres_room() {
            const made = card(268)
            verify(item(made, "pc").visible)
            verify(!item(made, "pcName").truncated)
            made.header.linkText = "Offline · 27 December 2026, a long time"
            verify(!item(made, "pc").visible)
            check(made)
        }

        function test_without_a_battery_there_is_no_ring() {
            const made = card(268, { phoneName: "Workshop Galaxy Z Fold7 Ultra" })
            const width = item(made, "phoneName").width
            made.header.battery = -1
            verify(!item(made, "battery").visible)
            verify(item(made, "phoneName").width > width)
            check(made)
        }

        function test_the_link_and_its_end() {
            const made = card(268)
            const link = item(made, "link")
            mouseClick(link, 40, 17)
            compare([linkSpy.count, disconnectSpy.count], [1, 0])
            // The PC's name is part of it.
            mouseClick(item(made, "pcMouse"))
            compare([linkSpy.count, disconnectSpy.count], [2, 0])
            mouseClick(item(made, "disconnect"))
            compare([linkSpy.count, disconnectSpy.count], [2, 1])
            link.forceActiveFocus()
            keyClick(Qt.Key_Return)
            keyClick(Qt.Key_Space)
            compare(linkSpy.count, 4)
            keyClick(Qt.Key_Tab)
            keyClick(Qt.Key_Return)
            compare([linkSpy.count, disconnectSpy.count], [4, 2])
            made.header.online = false
            verify(!item(made, "disconnect").visible)
        }

        function test_the_pc_says_what_it_runs() {
            const made = card(268)
            const pc = item(made, "pcMouse")
            const tip = findChild(root.Window.contentItem, "pcTip")
            verify(tip && !tip.shown)
            mouseMove(pc, pc.width / 2, pc.height / 2)
            tryVerify(() => tip.shown && tip.opacity === 1)
            compare(tip.text, "Ubuntu 26.04")
            const at = rectOf(tip)
            verify(at.x >= 0 && at.y > rectOf(pc).y && at.x + at.w <= root.width)
            mouseMove(root, 1, root.height - 1)
            tryVerify(() => !tip.visible)
        }
    }
}
