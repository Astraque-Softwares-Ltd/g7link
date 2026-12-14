// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// A DeviceMark draws a maker's or a distribution's own file, the slot it was
// asked for or the other, on a plate when the theme has no file of its own,
// Tux for a Linux PC without a mark, and today's glyph for anything else.
// Run it with tests/qml_test.sh, which compiles the marks in.
Item {
    id: root
    width: 300
    height: 200

    Component {
        id: markComponent
        DeviceMark {}
    }

    TestCase {
        name: "DeviceMark"
        when: windowShown

        function cleanup() {
            Preferences.colorMode = "light"
        }

        function make(props) {
            const mark = createTemporaryObject(markComponent, root, props)
            verify(mark !== null, "a mark")
            return mark
        }

        function test_a_known_maker_draws_its_file_at_the_manifests_aspect() {
            const google = make({ maker: "google" })
            compare(google.shape, "symbol")
            compare(google.aspect, DeviceMarks.makers.google.symbol.aspect)
            compare(google.brandName, "Google")
            compare(google.implicitWidth, Math.round(google.implicitHeight * google.aspect))

            const samsung = make({ maker: "samsung", prefer: "wordmark" })
            compare(samsung.shape, "wordmark")
            compare(samsung.aspect, DeviceMarks.makers.samsung.wordmark.aspect)
            compare(samsung.implicitWidth, Math.round(samsung.implicitHeight * samsung.aspect))
        }

        function test_no_maker_or_an_unknown_one_falls_back() {
            for (const token of ["", "nosuch", "Google", " google", "google.svg", "../google"]) {
                const mark = make({ maker: token })
                compare(mark.shape, "none", "fallback for '" + token + "'")
                compare(mark.aspect, 1)
                compare(mark.brandName, "")
                verify(!mark.needsPlate)
                verify(Qt.colorEqual(mark.plateColor, "transparent"))
            }
        }

        function test_a_wordmark_only_brand_gives_its_wordmark_unless_strict() {
            const loose = make({ maker: "samsung", prefer: "symbol" })
            compare(loose.shape, "wordmark")
            verify(loose.hasWordmark)
            const strict = make({ maker: "samsung", prefer: "symbol", strict: true })
            compare(strict.shape, "none")
            compare(strict.aspect, 1)
            verify(strict.hasWordmark)
            const symbolOnly = make({ maker: "google", prefer: "wordmark", strict: true })
            compare(symbolOnly.shape, "none")
            verify(!symbolOnly.hasWordmark)
        }

        function test_a_linux_pc_without_a_mark_is_tux() {
            compare(make({ linuxPc: true }).brandName, "Tux")
            compare(make({ linuxPc: true, distro: "nosuch" }).brandName, "Tux")
            const ubuntu = make({ linuxPc: true, distro: "ubuntu" })
            compare(ubuntu.brandName, "Ubuntu")
            compare(ubuntu.shape, "symbol")
            // Not a Linux PC, and no distribution: the glyph.
            compare(make({ distro: "", kind: "laptop" }).shape, "none")
            // A wordmark-only distribution is drawn by its wordmark.
            compare(make({ linuxPc: true, distro: "arch" }).shape, "wordmark")
        }

        function test_a_theme_without_its_own_file_draws_the_other_on_a_plate() {
            // Motorola has only a file for the dark theme.
            const motorola = make({ maker: "motorola" })
            verify(motorola.needsPlate)
            verify(Qt.colorEqual(motorola.plateColor, "#1D1D1F"))
            compare(motorola.file, DeviceMarks.makers.motorola.symbol.dark)
            // Redmi has only a file for the light theme.
            const redmi = make({ maker: "redmi" })
            verify(!redmi.needsPlate)
            verify(Qt.colorEqual(redmi.plateColor, "transparent"))

            Preferences.colorMode = "dark"
            verify(Theme.dark)
            verify(!motorola.needsPlate)
            verify(redmi.needsPlate)
            verify(Qt.colorEqual(redmi.plateColor, "#FFFFFF"))
            compare(redmi.file, DeviceMarks.makers.redmi.wordmark.light)
            // Kali has a file for each theme.
            const kali = make({ linuxPc: true, distro: "kali" })
            verify(!kali.needsPlate)
            compare(kali.file, DeviceMarks.distros.kali.symbol.dark)
        }

        function test_the_plate_shows_unless_the_caller_draws_it() {
            // Inside the mark's box, as on the phone: the mark at 0.8 of the
            // height, padded by an eighth of that, corners a quarter round.
            const plated = make({ maker: "motorola", width: 40, height: 40 })
            const plate = plated.children[0]
            const image = plated.children[1]
            verify(plate.visible, "the plate is drawn")
            verify(Qt.colorEqual(plate.color, plated.plateColor))
            fuzzyCompare(image.paintedHeight, 32, 0.5)
            fuzzyCompare(plate.height, 40, 0.5)
            verify(plate.width <= plated.width + 0.5, "within the box")
            fuzzyCompare(plate.radius, plate.height / 4, 0.01)
            // No plate: the mark fills its box.
            const google = make({ maker: "google", width: 40, height: 40 })
            verify(!google.children[0].visible)
            fuzzyCompare(google.children[1].paintedHeight, 40, 0.5)
            const bare = make({ maker: "motorola", plate: false, width: 40, height: 40 })
            verify(bare.needsPlate)
            verify(!bare.children[0].visible, "the caller's tile is the plate")
            fuzzyCompare(bare.children[1].paintedHeight, 40, 0.5)
            // The layout doesn't move between themes.
            Preferences.colorMode = "dark"
            verify(!plated.needsPlate)
            compare(plated.width, 40)
            compare(plated.height, 40)
        }

        function test_dimmed_is_forty_percent() {
            const mark = make({ maker: "google" })
            compare(mark.opacity, 1)
            mark.dimmed = true
            fuzzyCompare(mark.opacity, 0.4, 0.001)
            const fallback = make({ maker: "", dimmed: true })
            fuzzyCompare(fallback.opacity, 0.4, 0.001)
        }

        function test_a_file_that_fails_to_load_shows_the_glyph() {
            const mark = make({ maker: "google" })
            compare(mark.shape, "symbol")
            // What the image does on Image.Error.
            mark.failedFile = mark.file
            compare(mark.shape, "none")
            compare(mark.aspect, 1)
            // Resizing doesn't bring it back.
            mark.height = 40
            compare(mark.shape, "none")
        }

        function test_decorative_unless_named() {
            const mark = make({ maker: "google" })
            verify(mark.Accessible.ignored)
            mark.accessibleName = "Google"
            verify(!mark.Accessible.ignored)
            compare(mark.Accessible.name, "Google")
        }
    }
}
