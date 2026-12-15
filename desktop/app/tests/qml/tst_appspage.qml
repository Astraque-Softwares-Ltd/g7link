// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// The Apps page while the phone's Elevated isn't running: it says what's
// wrong, and Try again has the phone ask this PC to start it.
TestCase {
    id: test
    name: "AppsPage"
    when: windowShown
    width: 720
    height: 420
    visible: true

    readonly property var locked: ({ state: "locked", action: "raisePower", target: "elevated" })

    Component {
        id: made
        AppsPage {
            width: 720
            height: 420
            deviceId: "a"
            deviceName: "Pixel 8 Pro"
        }
    }

    function open(feature) {
        AppController.features = { "mirroring.app_windows": feature, "mirroring.view": { state: "available" } }
        Mirror.elevatedProblems = "{}"
        Mirror.asked = []
        const page = createTemporaryObject(made, test)
        verify(page)
        waitForRendering(page)
        return page
    }

    function test_says_what_is_wrong_with_this_phone() {
        const page = open(locked)
        const why = findChild(page, "whyLocked")
        compare(why.text, "Set up Wireless debugging in G7 Link on the phone")
        Mirror.elevatedProblems = JSON.stringify({ a: "The phone forgot its pairing", b: "Another phone's" })
        compare(why.text, "The phone forgot its pairing")
        page.deviceId = "c"
        compare(why.text, "Set up Wireless debugging in G7 Link on the phone")
    }

    function test_try_again_asks_the_phone_once_until_it_answers() {
        const page = open(locked)
        const again = findChild(page, "retryElevated")
        verify(again.visible)
        again.clicked()
        compare(Mirror.last("retryElevated"), ["retryElevated", "a"])
        verify(!again.visible, "the phone is being asked")
        Mirror.elevatedProblems = JSON.stringify({ a: "The phone forgot its pairing" })
        verify(again.visible, "it answered, and the problem is still there")
        compare(Mirror.count("retryElevated"), 1)
    }

    function test_a_code_can_pair_the_phone_again() {
        const page = open(locked)
        const pair = findChild(page, "pairWithCode")
        verify(pair.visible)
        pair.clicked()
        compare(Mirror.last("openAdbPairing"), ["openAdbPairing", "a"])
        findChild(page, "retryElevated").clicked()
        verify(!pair.visible, "the phone is being asked")
    }

    function test_only_what_elevated_unlocks_can_be_tried_again() {
        const page = open({ state: "unsupported", reason: "android:11" })
        compare(findChild(page, "whyLocked").text, "Needs Android 11 or newer")
        verify(!findChild(page, "retryElevated").visible)
        verify(!findChild(page, "pairWithCode").visible)
    }
}
