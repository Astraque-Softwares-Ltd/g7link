// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// The open conversation while messages come in: the reader stays where they
// were, the bubbles that stay the same are kept, and so is what is typed.
Item {
    id: root
    width: 960
    height: 700

    Component {
        id: made
        MessagesPage {
            width: 960
            height: 700
            deviceName: "Pixel 8 Pro"
        }
    }

    TestCase {
        name: "MessagesPage"
        when: windowShown

        // Message `n` as a row under message `above` (null for none). Every
        // third one is longer, as bubbles have different heights.
        function row(n, above) {
            const date = (m) => 1795000000000 + m * 60000
            return {
                messageId: String(n),
                json: JSON.stringify({
                    id: String(n), body: n % 3 === 0 ? "Message " + n + "\nand more\nof it" : "Message " + n,
                    date: date(n), outgoing: n % 2 === 0, status: "", images: [], audios: [], attachments: 0,
                    sender: null, code: null
                }),
                previousJson: above === null ? "" : JSON.stringify({ date: date(above), sender: null })
            }
        }
        // Messages `from` up to and without `to`, as rows.
        function rows(from, to) {
            const out = []
            for (let n = from; n < to; ++n)
                out.push(row(n, n > from ? n - 1 : null))
            return out
        }
        function show(thread) {
            Messages.current = JSON.stringify({
                id: thread, title: "Ada", addresses: "", isChat: true, group: false, live: true,
                canReply: true, canRemove: true, canKeep: true, kept: false, cleared: false
            })
            Messages.thread = thread
        }
        // The page with messages 50 to 249 of a conversation open, at the latest.
        function openPage() {
            Messages.clear()
            Messages.more = false
            Messages.olderAsked = 0
            show("chat:a")
            const page = createTemporaryObject(made, root)
            verify(page)
            Messages.append(rows(50, 250))
            Messages.rowsSettled()
            const list = findChild(page, "messageList")
            tryVerify(() => atEnd(list))
            return page
        }
        // The last bubble's end is in view; the margin below it needn't be.
        function atEnd(list) {
            return list.originY + list.contentHeight - list.contentY - list.height <= 1
        }
        // The message at the top of the view and how far it is scrolled past.
        function place(list) {
            let index = list.indexAt(list.width / 2, list.contentY)
            if (index < 0)
                index = list.indexAt(list.width / 2, list.contentY + list.spacing + 1)
            verify(index >= 0, "a message is at the top of the view")
            return Messages.idAt(index) + " at " + Math.round(list.contentY - list.itemAtIndex(index).y)
        }
        // Scrolled up to message `id`, a little past its top, as a scroll ends.
        function readAt(list, id) {
            list.followLatest = false
            list.positionViewAtIndex(Messages.rowOfId(id), ListView.Beginning)
            list.contentY += 7
            list.notePlace()
            verify(!list.followLatest)
            compare(place(list), id + " at 7")
        }
        function stays(list, where, why) {
            compare(place(list), where, why)
            // And once everything around it is laid out.
            wait(100)
            compare(place(list), where, why)
        }

        function test_older_messages_come_in_above_the_reader() {
            const list = findChild(openPage(), "messageList")
            readAt(list, "120")
            const bubble = list.itemAtIndex(Messages.rowOfId("120"))
            Messages.insert(0, rows(0, 50))
            Messages.setProperty(50, "previousJson", row(50, 49).previousJson)
            Messages.rowsSettled()
            stays(list, "120 at 7", "50 older messages came in")
            verify(list.itemAtIndex(Messages.rowOfId("120")) === bubble, "its bubble is the same one")
        }

        function test_scrolling_to_the_top_loads_older_ones_once() {
            const list = findChild(openPage(), "messageList")
            readAt(list, "51")
            Messages.more = true
            list.positionViewAtBeginning()
            compare(Messages.olderAsked, 1)
            Messages.loadingOlder = true
            Messages.insert(0, rows(0, 50))
            Messages.setProperty(50, "previousJson", row(50, 49).previousJson)
            Messages.rowsSettled()
            Messages.loadingOlder = false
            stays(list, "51 at 7", "back where the last scroll ended")
            compare(Messages.olderAsked, 1)
        }

        function test_a_new_message_does_not_move_a_reader_further_up() {
            const list = findChild(openPage(), "messageList")
            readAt(list, "120")
            const bubble = list.itemAtIndex(Messages.rowOfId("120"))
            Messages.append(row(250, 249))
            Messages.rowsSettled()
            stays(list, "120 at 7", "a message came in below")
            verify(list.itemAtIndex(Messages.rowOfId("120")) === bubble, "its bubble is the same one")
        }

        function test_the_latest_stays_in_view_for_a_reader_at_the_end() {
            const list = findChild(openPage(), "messageList")
            Messages.append(row(250, 249))
            Messages.rowsSettled()
            verify(atEnd(list))
            wait(100)
            verify(atEnd(list))
            compare(list.count, 201)
        }

        function test_a_status_changes_only_its_own_bubble() {
            const list = findChild(openPage(), "messageList")
            const last = Messages.count - 1
            const bubble = list.itemAtIndex(last)
            const changed = JSON.parse(Messages.get(last).json)
            changed.status = "pending"
            Messages.setProperty(last, "json", JSON.stringify(changed))
            Messages.rowsSettled()
            verify(list.itemAtIndex(last) === bubble)
            compare(bubble.message.status, "pending")
            verify(atEnd(list))
        }

        function test_another_conversation_opens_at_its_latest() {
            const list = findChild(openPage(), "messageList")
            readAt(list, "120")
            Messages.more = true
            show("chat:b")
            Messages.clear()
            Messages.append(rows(500, 600))
            Messages.rowsSettled()
            verify(list.followLatest)
            tryVerify(() => atEnd(list))
            compare(Messages.idAt(list.count - 1), "599")
            compare(Messages.olderAsked, 0, "nothing older is loaded for it by itself")
        }

        function test_a_reply_being_typed_stays_when_a_message_comes_in() {
            const page = openPage()
            const input = findChild(page, "messageInput")
            input.forceActiveFocus()
            input.text = "On my way"
            input.cursorPosition = 5
            Messages.append(row(250, 249))
            Messages.rowsSettled()
            compare(input.text, "On my way")
            compare(input.cursorPosition, 5)
            verify(input.activeFocus)
        }
    }
}
