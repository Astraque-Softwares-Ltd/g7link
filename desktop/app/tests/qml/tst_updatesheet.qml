// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// The update's row in the sidebar and the dialog it opens: found,
// downloading, not installed after all, and what came with a new version.
TestCase {
    id: test
    name: "UpdateSheet"
    when: windowShown
    width: 900
    height: 560
    visible: true

    readonly property var offer: ({
        title: "0.1.45", short: "0.1.45", size: "65 MB", password: false,
        notes: "https://github.com/Astraque-Softwares-Ltd/g7link/releases/tag/v0.1.45",
        news: [
            { kind: "added", text: "Controls at the edge of the screen while you record" },
            { kind: "added", text: "The video in Videos is zoomed in by itself" },
            { kind: "changed", text: "The Auto-zoom switch beside a recording that's open is only for that recording" },
            { kind: "fixed", text: "<b>Shortcuts</b> work after signing in" }
        ]
    })
    readonly property var installed: ({
        version: "0.1.45", from: "0.1.44", notes: offer.notes, news: offer.news
    })

    Component {
        id: window
        Rectangle {
            id: root
            property alias sidebar: sidebar
            property alias sheet: sheet
            property bool narrow: false
            width: 900
            height: 560
            color: Theme.surface
            MainSidebar {
                id: sidebar
                height: parent.height
                page: "home"
                currentDeviceId: ""
                windowWidth: root.narrow ? 900 : 1200
                navItems: [
                    { page: "home", icon: Icons.home, tint: Theme.tintLavender, name: "Home" },
                    { page: "settings", icon: Icons.settings, tint: Theme.surfaceContentVariant, name: "Settings" }
                ]
                onUpdateRequested: sheet.show()
                onRelaunchRequested: sheet.relaunch()
            }
            UpdateSheet { id: sheet; anchors.fill: parent }
        }
    }

    function init() {
        AppController.updateDetails = ""
        AppController.updateVersion = ""
        AppController.updated = ""
        AppController.updateProblem = ""
        AppController.updateBusy = false
        AppController.updateProgress = -1
        AppController.updateStatus = ""
        AppController.updateCalls = []
        Agents.navHidden = false
        Recorder.phase = "idle"
        PhoneCall.active = false
        TransferList.active = 0
        Preferences.colorMode = "dark"
    }
    function found(changes) {
        AppController.updateVersion = "0.1.45"
        AppController.updateDetails = JSON.stringify(Object.assign({}, offer, changes || {}))
    }
    function loading(progress) {
        AppController.updateBusy = true
        AppController.updateProgress = progress
        AppController.updateStatus = progress < 0 ? "Installing. G7 Link reopens by itself."
            : "Downloading the update · 31.2 MB of 65.0 MB"
    }
    function made(narrow) {
        const item = createTemporaryObject(window, test, { narrow: Boolean(narrow) })
        verify(item)
        return item
    }
    // The row in the sidebar: an ActionRow by its accessible name.
    function row(item) {
        const all = [item.sidebar]
        while (all.length > 0) {
            const next = all.shift()
            if (next instanceof UpdateRow)
                return next
            all.push(...next.children)
        }
        return null
    }
    function shot(name) {
        // A picture to look at: G7LINK_QML_SHOTS names the folder.
        if (shotDir.length > 0) {
            wait(350)
            grabImage(test).save(shotDir + "/" + name + ".png")
        }
    }
    function click(item) {
        // Once the dialog stands still.
        wait(Theme.largeIn + 50)
        mouseClick(item, item.width / 2, item.height / 2)
    }

    function test_says_nothing_until_there_is_an_update() {
        const item = made()
        verify(!row(item).visible)
        AppController.updateBusy = true
        verify(!row(item).visible, "checking isn't updating")
        item.sheet.show()
        verify(!item.sheet.opened, "there's nothing to show")
        AppController.updateBusy = false
        found()
        verify(row(item).visible)
        compare(row(item).step, "found")
        verify(row(item).y + row(item).height <= item.sidebar.height)
        shot("update-row")
    }

    function test_the_row_opens_the_dialog_and_nothing_installs_by_itself() {
        const item = made()
        found()
        click(row(item))
        verify(item.sheet.opened)
        compare(findChild(item.sheet, "title").text, "G7 Link 0.1.45")
        compare(findChild(item.sheet, "detail").text, "You have 0.1.44 · 65 MB")
        verify(findChild(item.sheet, "note").text.indexOf("password") < 0)
        compare(AppController.updateCalls, [])
        shot("update-found")
        click(findChild(item.sheet, "later"))
        verify(!item.sheet.opened)
        compare(AppController.updateCalls, [])
        verify(row(item).visible, "it stays for later")
    }

    function test_says_when_it_will_ask_for_a_password() {
        const item = made()
        found({ password: true, size: "" })
        item.sheet.show()
        verify(findChild(item.sheet, "note").text.indexOf("password") > 0)
        compare(findChild(item.sheet, "detail").text, "You have 0.1.44")
    }

    function test_shows_the_download_in_both_places_and_can_be_hidden() {
        const item = made()
        found()
        item.sheet.show()
        click(findChild(item.sheet, "act"))
        compare(AppController.updateCalls, ["install"])
        loading(0.48)
        compare(item.sheet.step, "loading")
        compare(findChild(item.sheet, "status").text, AppController.updateStatus)
        compare(row(item).step, "loading")
        compare(row(item).percent, "48%")
        fuzzyCompare(findChild(row(item), "bar").width, 0.48 * findChild(row(item), "bar").parent.width, 0.5)
        shot("update-loading")
        click(findChild(item.sheet, "act"))
        verify(!item.sheet.opened)
        compare(AppController.updateCalls, ["install"], "hiding it asks for nothing")
        verify(row(item).visible)
        loading(-1)
        compare(row(item).percent, "", "installing has no percentage")
        item.sheet.show()
        shot("update-installing")
    }

    function test_says_why_it_didnt_work_and_tries_again() {
        const item = made()
        found()
        item.sheet.show()
        loading(0.1)
        AppController.updateBusy = false
        AppController.updateStatus = ""
        AppController.updateProgress = -1
        AppController.updateProblem = "The update couldn't be downloaded. Check your internet connection and try again."
        compare(item.sheet.step, "found")
        compare(findChild(item.sheet, "note").text, AppController.updateProblem)
        compare(findChild(item.sheet, "act").text, "Try again")
        shot("update-problem")
        click(findChild(item.sheet, "act"))
        compare(AppController.updateCalls, ["install"])
    }

    function test_the_new_version_says_so_until_its_seen() {
        const item = made()
        AppController.updated = JSON.stringify(installed)
        compare(row(item).step, "done")
        compare(AppController.updateCalls, [], "showing the row isn't seeing it")
        click(row(item))
        compare(findChild(item.sheet, "title").text, "Updated to 0.1.45")
        compare(findChild(item.sheet, "detail").text, "You had 0.1.44")
        shot("update-done")
        click(findChild(item.sheet, "act"))
        compare(AppController.updateCalls, ["seen"])
        verify(!row(item).visible)
        compare(findChild(item.sheet, "title").text, "Updated to 0.1.45", "still there while it closes")
    }

    function test_a_newer_update_comes_before_what_was_installed() {
        const item = made()
        AppController.updated = JSON.stringify(installed)
        found({ title: "0.1.46", short: "0.1.46" })
        compare(row(item).step, "found")
        item.sheet.show()
        compare(findChild(item.sheet, "title").text, "G7 Link 0.1.46")
    }

    function test_an_update_thats_gone_closes_the_dialog() {
        const item = made()
        found()
        item.sheet.show()
        AppController.updateDetails = ""
        verify(!item.sheet.opened)
        verify(!row(item).visible)
    }

    function test_a_narrow_window_has_only_the_glyph_and_a_dot() {
        const item = made(true)
        found()
        verify(findChild(row(item), "dot").visible)
        shot("update-narrow")
        loading(0.48)
        verify(!findChild(row(item), "dot").visible)
        click(row(item))
        verify(item.sheet.opened)
    }

    function test_once_installed_a_button_relaunches_at_once() {
        const item = made()
        found()
        compare(row(item).step, "found")
        verify(!findChild(row(item), "relaunch").visible)
        // apt has installed it meanwhile.
        found({ installed: true })
        compare(row(item).step, "ready")
        const button = findChild(row(item), "relaunch")
        verify(button.visible)
        compare(button.text, "Relaunch to update")
        verify(row(item).y + row(item).height <= item.sidebar.height)
        shot("update-relaunch")
        click(button)
        compare(AppController.updateCalls, ["install"])
        verify(!item.sheet.opened, "nothing to ask")
        AppController.updateBusy = true
        verify(!button.enabled, "once is enough")
        compare(row(item).step, "ready")
    }

    function test_asks_before_a_relaunch_that_stops_something_data() {
        return [
            { tag: "recording", start: () => { Recorder.phase = "recording" }, says: "screen recording" },
            { tag: "call", start: () => { PhoneCall.active = true }, says: "call" },
            { tag: "files", start: () => { TransferList.active = 2 }, says: "files" }
        ]
    }
    function test_asks_before_a_relaunch_that_stops_something(data) {
        const item = made()
        found({ installed: true })
        data.start()
        click(findChild(row(item), "relaunch"))
        verify(item.sheet.opened)
        compare(AppController.updateCalls, [])
        compare(findChild(item.sheet, "detail").text, "Installed. You're still using 0.1.44.")
        verify(findChild(item.sheet, "note").text.indexOf(data.says) > 0, findChild(item.sheet, "note").text)
        compare(findChild(item.sheet, "act").text, "Relaunch")
        shot("update-relaunch-" + data.tag)
        click(findChild(item.sheet, "later"))
        verify(!item.sheet.opened)
        compare(AppController.updateCalls, [])
        click(findChild(row(item), "relaunch"))
        click(findChild(item.sheet, "act"))
        compare(AppController.updateCalls, ["install"])
    }

    function test_a_narrow_window_relaunches_from_the_glyph() {
        const item = made(true)
        found({ installed: true })
        verify(!findChild(row(item), "relaunch").visible)
        verify(findChild(row(item), "dot").visible)
        shot("update-relaunch-narrow")
        click(row(item))
        compare(AppController.updateCalls, ["install"])
    }

    function test_light() {
        Preferences.colorMode = "light"
        const item = made()
        found()
        item.sheet.show()
        shot("update-light")
        item.sheet.close()
        shot("update-row-light")
        found({ installed: true })
        shot("update-relaunch-light")
    }
}
