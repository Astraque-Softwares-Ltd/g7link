// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import app.g7link

// The app an agent uses on a phone, beside its chat.
Item {
    id: root
    width: 360
    height: 700

    Component {
        id: panelComponent
        AgentPhonePanel { anchors.fill: parent }
    }

    Component {
        id: noteComponent
        AgentPhoneNote {}
    }
    SignalSpy {
        id: showAsked
        signalName: "showRequested"
    }

    // The page's own, as AgentsPage has them.
    property var pageKeys: []
    Shortcut { sequence: "Esc"; onActivated: root.pageKeys.push("Esc") }
    Shortcut { sequences: ["Ctrl+Return", "Ctrl+Enter"]; onActivated: root.pageKeys.push("Ctrl+Enter") }
    Shortcut { sequence: "1"; onActivated: root.pageKeys.push("1") }
    Shortcut { sequence: "Ctrl+K"; onActivated: root.pageKeys.push("Ctrl+K") }

    TestCase {
        name: "AgentPhonePanel"
        when: windowShown

        property var panel: null

        function show(extra) {
            panel.info = Object.assign({
                key: "phone/7", name: "Pixel 8 Pro", title: "Habits", app: true, agent: "Claude", thread: "t1",
                phase: "showing", canControl: false, yours: false, floating: false
            }, extra || {})
        }

        function init() {
            Mirror.asked = []
            root.pageKeys = []
            panel = createTemporaryObject(panelComponent, root)
            verify(panel)
            show()
            waitForPolish(root.Window.window)
        }

        function cleanup() {
            Mirror.views = ({})
        }

        function picture() {
            tryVerify(() => Mirror.views["phone/7"] !== undefined)
            const video = Mirror.views["phone/7"]
            video.frameSize = Qt.size(1008, 2244)
            verify(video.visible)
            return video
        }

        function test_a_click_takes_it_over_and_then_it_takes_the_mouse_and_keys() {
            const video = picture()
            compare(findChild(panel, "agentUsing").text, "Claude is using it")
            verify(!findChild(panel, "agentGiveBack").visible)
            mouseClick(video)
            keyClick("a")
            mouseWheel(video, 20, 20, 0, 120)
            compare(Mirror.asked.length, 1, "nothing reaches the app the agent uses")
            compare(Mirror.last("setYours")[2], true)

            show({ yours: true, canControl: true })
            compare(findChild(panel, "agentUsing").text, "You're using it")
            compare(findChild(panel, "hint").text, "Claude can't see this until you give it back")
            mouseClick(video)
            keyClick("a")
            keyClick(Qt.Key_Backspace)
            compare(Mirror.count("touch"), 2)
            compare(Mirror.last("text")[2], "a")
            compare(Mirror.last("press")[2], "backspace")
            // It just appeared: it is beside Stop once the bar is laid out.
            waitForPolish(root.Window.window)
            mouseClick(findChild(panel, "agentGiveBack"))
            compare(Mirror.last("setYours")[2], false)
        }

        function test_keys_go_to_the_phone_before_the_pages_shortcuts() {
            const video = picture()
            mouseClick(video)
            keyClick(Qt.Key_Escape)
            compare(root.pageKeys, ["Esc"], "the agent has it: the page's keys work")

            show({ yours: true, canControl: true })
            mouseClick(video)
            root.pageKeys = []
            keyClick(Qt.Key_Escape)
            compare(Mirror.last("press")[2], "back")
            keyClick(Qt.Key_1)
            compare(Mirror.last("text")[2], "1")
            const before = Mirror.asked.length
            keyClick(Qt.Key_Return, Qt.ControlModifier)
            compare(Mirror.asked.length, before + 1)
            compare(root.pageKeys, [])
            keyClick(Qt.Key_K, Qt.ControlModifier)
            compare(root.pageKeys, ["Ctrl+K"], "what the phone has no use for stays the page's")
        }

        function test_stop_a_window_of_its_own_and_hide() {
            picture()
            mouseClick(findChild(panel, "agentStop"))
            compare(Mirror.last("stop")[1], "phone/7")
            mouseClick(findChild(panel, "floatApp"))
            compare(Mirror.last("setFloating")[2], true)
            let hidden = 0
            panel.closed.connect(() => hidden++)
            mouseClick(findChild(panel, "hideApp"))
            compare(hidden, 1)
            compare(Mirror.count("stop"), 1, "hiding it doesn't stop the agent")
        }

        function test_the_footer_says_so_on_every_page() {
            const note = createTemporaryObject(noteComponent, root)
            verify(!note.visible)
            note.info = panel.info
            const text = findChild(note, "agentPhoneText")
            verify(note.visible)
            compare(text.text, "Claude is using Habits on Pixel 8 Pro")
            note.room = 160
            verify(note.width <= 160 && text.truncated, "a narrow window cuts the words, not the buttons")
            showAsked.target = note
            waitForPolish(root.Window.window)
            mouseClick(findChild(note, "agentPhoneShow"))
            compare(showAsked.count, 1)
            mouseClick(findChild(note, "agentPhoneStop"))
            compare(Mirror.last("stop")[1], "phone/7")
            note.info = Object.assign({}, panel.info, { yours: true })
            compare(text.text, "You're using Habits on Pixel 8 Pro")
        }

        function test_it_says_when_the_app_opens_and_closes() {
            show({ phase: "asking" })
            const state = findChild(panel, "state")
            verify(state.visible)
            compare(state.text, "Opening Habits")
            show({ phase: "ended", reason: "" })
            compare(state.text, "Habits closed")
            verify(!findChild(panel, "agentStop").visible)
        }
    }
}
