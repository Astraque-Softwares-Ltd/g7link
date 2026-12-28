// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// Rows of the call log and the contacts are used again for others as they
// scroll: each shows its own call all the same.
Item {
    id: root
    width: 420
    height: 650

    property var calls: []
    property var people: []

    CallsList {
        id: list
        anchors.fill: parent
        tab: "recent"
        callLog: root.calls
        contacts: root.people
        selectedContact: null
        dialText: ""
        deviceName: "Pixel"
    }

    // The visible long list, and the titles of the rows seen in it.
    function longIn(item) {
        for (const child of item.children) {
            if (child.visible && child.reuseItems === true && child.count > 100)
                return child
            const found = longIn(child)
            if (found)
                return found
        }
        return null
    }
    function titleIn(row) {
        for (const child of row.children)
            if (child.title !== undefined)
                return child.title
        return ""
    }

    TestCase {
        name: "CallsList"
        when: windowShown

        function initTestCase() {
            const ways = ["incoming", "outgoing", "missed", "rejected"]
            const calls = [], people = []
            for (let i = 0; i < 400; ++i) {
                const number = "+254700" + (1000 + i)
                calls.push({ name: i % 3 ? "Person " + i : "", number: number, direction: ways[i % 4],
                             date: 1790000000000 - i * 7200000, duration: i * 3 })
                people.push({ id: "" + i, name: "Person " + i, starred: i < 5, photo: "",
                              numbers: [{ number: number, label: "Mobile" }] })
            }
            root.calls = calls
            root.people = people
        }

        function test_rows_data() {
            return [{ tag: "recent" }, { tag: "contacts" }]
        }
        function test_rows(data) {
            list.tab = data.tag
            tryVerify(() => root.longIn(list) !== null)
            const view = root.longIn(list)
            for (const y of [0, 900, 5000, 5300, 12000, 4800, 0]) {
                view.contentY = view.originY + y
                view.forceLayout()
                waitForPolish(view)
                let seen = 0
                for (let at = 20; at < view.height; at += 60) {
                    const index = view.indexAt(view.width / 2, view.contentY + at)
                    const row = view.itemAtIndex(index)
                    if (!row)
                        continue
                    const entry = view.model[index]
                    compare(root.titleIn(row), entry.name.length > 0 ? entry.name : entry.number)
                    seen++
                }
                verify(seen > 5, "rows at " + y + ": " + seen)
            }
        }
    }
}
