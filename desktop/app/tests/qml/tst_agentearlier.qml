// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// Earlier rows go in above what the reader sees, which doesn't move: not when
// they're asked for, not as they load, and not once they're in.
Item {
    id: root
    width: 700
    height: 500

    AgentsState {
        id: page
    }
    Component {
        id: transcriptView
        AgentsTranscript {
            width: 700
            height: 500
            view: page
            animate: false
        }
    }

    function block(item, text) {
        return AgentTimeline.row({ key: "b:" + item + ":0", kind: "block", itemId: item, turn: 1,
                                   blockKind: "paragraph", text: text, styled: text })
    }
    // Messages from `from` on, some of them several lines long.
    function blocks(from, count) {
        const rows = []
        for (let i = from; i < from + count; ++i)
            rows.push(block("m" + i, i % 5 === 0 ? "A long answer, " + i + ". " + "It goes on. ".repeat(40) : "Line " + i))
        return rows
    }
    function rowOf(view, item) {
        return view.itemAtIndex(AgentTimeline.rowOfKey("b:" + item + ":0"))
    }
    // Where each message on screen is, by its item.
    function places(view) {
        const seen = {}
        for (let i = 0; i < AgentTimeline.count; ++i) {
            const row = view.itemAtIndex(i)
            const y = row ? row.y - view.contentY : -1
            if (row && y + row.height > 0 && y < view.height)
                seen[AgentTimeline.keyAt(i)] = Math.round(y)
        }
        return seen
    }

    TestCase {
        name: "AgentEarlier"
        when: windowShown

        function cleanup() {
            Agents.more = false
            Agents.loading = false
            AgentTimeline.clear()
        }

        // As the model does it: all of a batch, then what the page is told.
        function change(rows) {
            AgentTimeline.rowsChanging()
            rows()
            AgentTimeline.rowsSettled()
        }
        function asked() {
            return Agents.calls.filter((call) => call === "earlier").length
        }
        function open(count) {
            AgentTimeline.clear()
            Agents.reset()
            Agents.more = true
            for (const row of root.blocks(1000, count))
                AgentTimeline.append(row)
            const view = createTemporaryObject(transcriptView, root)
            tryCompare(view, "count", count)
            tryVerify(() => view.atYEnd, 2000, "it opens at its end")
            return view
        }
        function sameAs(view, before, when) {
            const now = root.places(view)
            let shared = 0
            for (const key in before) {
                if (!(key in now))
                    continue
                verify(Math.abs(now[key] - before[key]) <= 1, key + " was at " + before[key] + " and is at " + now[key] + " " + when)
                shared++
            }
            verify(shared > 0, "none of what was seen is left " + when)
        }

        function test_nothing_moves_data() {
            return [
                { tag: "at the very top", down: 0, more: true },
                { tag: "at the top, and it was the last page", down: 0, more: false },
                { tag: "a little further down", down: 90, more: true },
                { tag: "far down", down: 900, more: true }
            ]
        }
        function test_nothing_moves(data) {
            const view = open(60)
            view.follow = false
            view.positionViewAtBeginning()
            view.contentY = view.originY + data.down
            waitForPolish(view)
            const before = root.places(view)
            Agents.loading = true
            waitForPolish(view)
            sameAs(view, before, "while it loads")
            // What's left to load is told before the rows come.
            Agents.more = data.more
            waitForPolish(view)
            sameAs(view, before, "before they come")
            change(() => AgentTimeline.insert(0, root.blocks(900, 50)))
            sameAs(view, before, "in the same frame")
            Agents.loading = false
            waitForPolish(view)
            wait(60)
            sameAs(view, before, "once they're in")
            verify(!view.follow)
        }

        // A turn that was cut by the page is folded once all of it is here.
        function test_rows_that_fold_leave_the_rest_where_it_is() {
            const view = open(60)
            view.follow = false
            view.positionViewAtBeginning()
            waitForPolish(view)
            const before = root.places(view)
            delete before["b:m1000:0"]
            delete before["b:m1001:0"]
            change(() => {
                AgentTimeline.remove(0, 2)
                AgentTimeline.insert(0, root.blocks(900, 30))
            })
            wait(60)
            sameAs(view, before, "after the first two folded")
        }

        function test_new_rows_below_still_follow_the_end() {
            const view = open(60)
            change(() => AgentTimeline.append(root.blocks(2000, 3)))
            tryVerify(() => view.atYEnd && root.rowOf(view, "m2002") !== null)
            verify(view.follow)
        }

        function test_a_short_page_is_filled_by_itself_once() {
            const view = open(3)
            tryVerify(() => asked() === 1)
            Agents.loading = true
            Agents.loading = false
            wait(50)
            compare(asked(), 1, "not again when nothing came")
            change(() => AgentTimeline.insert(0, root.blocks(960, 40)))
            verify(view.atYEnd, "still at the newest, in the same frame")
            wait(50)
            compare(asked(), 1, "the view is full")
            tryVerify(() => view.atYEnd && view.follow)
        }

        // Scrolling up is enough: what's before comes in above, once for each
        // page, and until the reader is near the top again nothing is asked for.
        function test_older_messages_come_as_the_reader_nears_the_top() {
            const view = open(60)
            wait(50)
            compare(asked(), 0, "not while the newest are shown")
            view.follow = false
            view.contentY = view.originY + 2 * view.height
            wait(50)
            compare(asked(), 0, "nor from far down")
            view.contentY = view.originY + view.height / 2
            tryVerify(() => asked() === 1)
            Agents.loading = true
            waitForPolish(view)
            const before = root.places(view)
            change(() => AgentTimeline.insert(0, root.blocks(900, 50)))
            Agents.loading = false
            wait(50)
            sameAs(view, before, "once they're in")
            compare(asked(), 1, "the reader isn't near the top any more")
            view.contentY = view.originY + 10
            tryVerify(() => asked() === 2)
        }

        // "Show earlier steps", in a fold that was opened.
        function test_steps_come_in_above_the_ones_shown() {
            AgentTimeline.clear()
            Agents.reset()
            const step = (n) => root.block("s" + n, "Step " + n)
            const steps = (from, to) => {
                const rows = []
                for (let n = from; n < to; ++n)
                    rows.push(Object.assign(step(n), { depth: 1 }))
                return rows
            }
            const line = AgentTimeline.row({ key: "l:5", kind: "left_out", turn: 1, depth: 1, count: 40 })
            for (const row of [...root.blocks(1000, 4), AgentTimeline.row({ key: "f:1", kind: "fold", turn: 1, isOpen: true }),
                               line, ...steps(40, 60), ...root.blocks(1010, 20)])
                AgentTimeline.append(row)
            const view = createTemporaryObject(transcriptView, root)
            tryCompare(view, "count", 46)
            tryVerify(() => view.atYEnd, 2000)
            wait(20)
            view.follow = false
            view.positionViewAtIndex(4, ListView.Beginning)
            waitForPolish(view)
            const before = root.places(view)
            verify("b:s40:0" in before && "f:1" in before)
            change(() => {
                AgentTimeline.remove(5, 1)
                AgentTimeline.insert(5, steps(5, 40))
            })
            wait(50)
            for (const key of ["f:1", "l:5"])
                delete before[key]
            sameAs(view, before, "with the steps before them in")
        }

        // A fold whose steps take a while: they go down from it.
        function test_a_fold_that_opened_empty_stays_where_it_is() {
            AgentTimeline.clear()
            Agents.reset()
            const line = AgentTimeline.row({ key: "l:5", kind: "left_out", turn: 1, depth: 1, count: 40, loading: true })
            for (const row of [...root.blocks(1000, 4), AgentTimeline.row({ key: "f:1", kind: "fold", turn: 1, isOpen: true }),
                               line, ...root.blocks(1010, 30)])
                AgentTimeline.append(row)
            const view = createTemporaryObject(transcriptView, root)
            tryCompare(view, "count", 36)
            tryVerify(() => view.atYEnd, 2000)
            wait(20)
            view.follow = false
            view.positionViewAtIndex(2, ListView.Beginning)
            waitForPolish(view)
            const before = root.places(view)
            change(() => {
                AgentTimeline.remove(5, 1)
                AgentTimeline.insert(5, root.blocks(500, 40))
            })
            wait(50)
            const now = root.places(view)
            for (const key of ["b:m1002:0", "b:m1003:0", "f:1"])
                compare(now[key], before[key], key)
        }
    }
}
