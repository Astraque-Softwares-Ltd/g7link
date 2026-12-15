// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// The pop-up that pairs this PC with a phone that no longer lets it in: it
// opens by itself, sends the code, says what went wrong, and closes once the
// phone is paired.
TestCase {
    id: test
    name: "PairPhoneSheet"
    when: windowShown
    width: 900
    height: 700
    visible: true

    Component {
        id: made
        PairPhoneSheet { width: 900; height: 700 }
    }

    function say(changes) {
        Mirror.adbPairing = JSON.stringify(Object.assign({
            device: "a", name: "Pixel 8 Pro", known: true, quiet: false, phase: "code", problem: ""
        }, changes))
    }

    function closed() {
        Mirror.adbPairing = "{}"
        Mirror.asked = []
        const sheet = createTemporaryObject(made, test)
        verify(sheet)
        return sheet
    }

    function shot(name) {
        // A picture to look at: G7LINK_QML_SHOTS names the folder.
        if (shotDir.length > 0)
            grabImage(test).save(shotDir + "/" + name + ".png")
    }

    function type(field, text) {
        field.text = text
    }

    function test_opens_by_itself_and_says_the_phone_forgot_this_pc() {
        const sheet = closed()
        verify(!sheet.opened)
        say({})
        verify(sheet.opened)
        compare(findChild(sheet, "title").text, "Pixel 8 Pro forgot this PC")
        verify(findChild(sheet, "why").text.indexOf("7 days") >= 0)
        tryVerify(() => findChild(sheet, "code").input.activeFocus, 1000, "ready for the code")
        verify(!findChild(sheet, "port").visible, "this PC finds the port itself")
        say({ known: false })
        compare(findChild(sheet, "title").text, "Pair Pixel 8 Pro with this PC")
    }

    function test_sends_six_digits_and_nothing_else() {
        const sheet = closed()
        say({})
        const code = findChild(sheet, "code")
        const pair = findChild(sheet, "pair")
        verify(!pair.enabled)
        type(code, "12 34x5")
        compare(code.text, "12345")
        verify(!pair.enabled)
        code.accepted()
        compare(Mirror.count("pairAdb"), 0, "Enter needs the whole code too")
        type(code, "012 3456")
        compare(code.text, "012345")
        verify(pair.enabled)
        code.accepted()
        compare(Mirror.last("pairAdb"), ["pairAdb", "012345", ""])
    }

    function test_shows_that_it_is_busy_and_sends_a_code_once() {
        const sheet = closed()
        say({})
        type(findChild(sheet, "code"), "012345")
        findChild(sheet, "pair").clicked()
        say({ phase: "pairing" })
        verify(findChild(sheet, "pair").busy)
        verify(findChild(sheet, "status").visible)
        findChild(sheet, "code").accepted()
        compare(Mirror.count("pairAdb"), 1)
    }

    function test_says_what_went_wrong() {
        const sheet = closed()
        say({})
        const status = findChild(sheet, "status")
        verify(!status.visible)
        const texts = {}
        for (const problem of ["wrongCode", "noCodeBox", "unreachable", "missing", "invalid", "other"]) {
            say({ problem: problem })
            verify(status.visible, problem)
            verify(!texts[status.text], "a reason of its own: " + problem)
            texts[status.text] = true
        }
        tryVerify(() => findChild(sheet, "code").input.activeFocus, 1000, "ready for another code")
    }

    function test_asks_for_the_port_only_when_it_cant_be_found() {
        const sheet = closed()
        say({})
        type(findChild(sheet, "code"), "012345")
        const port = findChild(sheet, "port")
        say({ problem: "wrongCode" })
        verify(!port.visible)
        say({ problem: "noCodeBox" })
        verify(port.visible)
        type(port, "387 01")
        compare(port.text, "38701")
        findChild(sheet, "pair").clicked()
        compare(Mirror.last("pairAdb"), ["pairAdb", "012345", "38701"])
        // Another phone starts from scratch.
        say({ device: "b", name: "Galaxy" })
        verify(!port.visible)
        compare(findChild(sheet, "code").text, "")
        compare(port.text, "")
    }

    function test_says_it_is_paired_and_closes_with_the_app() {
        const sheet = closed()
        say({})
        say({ phase: "paired" })
        compare(findChild(sheet, "title").text, "Pixel 8 Pro is paired with this PC")
        verify(!findChild(sheet, "pair").visible)
        verify(!findChild(sheet, "status").visible)
        verify(sheet.opened)
        Mirror.adbPairing = "{}"
        verify(!sheet.opened)
    }

    function test_can_be_put_off_and_opened_again() {
        const sheet = closed()
        say({})
        findChild(sheet, "notNow").clicked()
        verify(!sheet.opened)
        say({})
        verify(sheet.opened)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !sheet.opened)
        compare(Mirror.count("closeAdbPairing"), 2)
        say({})
        verify(sheet.opened, "from the Apps page, also after Escape")
    }

    function test_waits_behind_another_sheet() {
        const sheet = closed()
        sheet.blocked = true
        say({})
        verify(!sheet.opened)
        sheet.blocked = false
        verify(sheet.opened)
        type(findChild(sheet, "code"), "0123")
        sheet.blocked = true
        verify(!sheet.opened)
        compare(Mirror.count("closeAdbPairing"), 0, "put aside, not dismissed")
        sheet.blocked = false
        compare(findChild(sheet, "code").text, "0123")
    }

    function test_looks() {
        const sheet = closed()
        say({})
        verify(sheet.opened)
        wait(400)
        shot("pairphone")
        say({ problem: "noCodeBox" })
        wait(100)
        shot("pairphone-problem")
        say({ phase: "paired" })
        wait(50)
        shot("pairphone-paired")
    }
}
