// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// What the Agents page shows: the threads and sessions, the open one, what it
// asks, and the words and times for them. AgentsPage is one, and hands itself
// to its parts as this.
Item {
    id: page
    property bool active: true
    property string deviceId
    property string deviceName
    // What the right side shows when nothing is open: "" (a new thread when
    // everything is set up, else the setup), "new" or "setup".
    property string pane: ""
    // The details beside the transcript, on a page too narrow to keep them.
    property bool detailsOpen: false
    // Date.now(), ticking every second while something runs.
    property real now: Date.now()
    // The session to continue once its folder is added ("" for none).
    property string continueAfterAdd: ""

    function parse(json, fallback) {
        try {
            const value = JSON.parse(json)
            return value === null || value === undefined ? fallback : value
        } catch (e) {
            return fallback
        }
    }
    readonly property var setup: parse(Agents.setup, ({}))
    readonly property var threads: parse(Agents.threads, [])
    readonly property var sessions: parse(Agents.sessions, [])
    readonly property var info: parse(Agents.openInfo, ({}))
    // The request the dock shows ({} for none): the oldest the typing guard
    // doesn't hold.
    readonly property var ask: parse(Agents.ask, ({}))
    readonly property bool asking: isThread && (ask.token || "").length > 0
    // It arrived while the user was typing: its buttons wait for a pause.
    readonly property bool askHeld: ask.held === true
    readonly property bool canDeny: asking && !askHeld && !Agents.busy
    readonly property var steps: parse(Agents.steps, [])
    readonly property var changes: parse(Agents.changes, [])
    // The question the dock shows rather than a request ({} for none).
    readonly property var question: parse(Agents.question, ({}))
    readonly property bool questioning: isThread && (question.token || "").length > 0
    // The open thread's composer around its text, its `@`/`/` list, and
    // text it must take.
    readonly property var composerState: parse(Agents.composer, ({}))
    readonly property var popup: parse(Agents.popup, ({}))
    readonly property var composerSet: parse(Agents.composerSet, ({}))
    readonly property var newPicker: parse(Agents.newPicker, ({}))
    // Phase 3: shelves, search, bringing in sessions, the diff, rewind.
    readonly property bool historyOn: setup.history === true
    readonly property bool undoOn: setup.undo === true
    readonly property var shelfRows: parse(Agents.shelf, null)
    readonly property var searchState: parse(Agents.search, ({}))
    readonly property var importState: parse(Agents.bringIn, ({}))
    readonly property var diffState: parse(Agents.diff, ({}))
    // Source control: the open thread's strip and panel, the Pull Requests
    // list, Setup's part and the new thread's worktree.
    readonly property var gitState: parse(Agents.git, ({}))
    readonly property var prsState: parse(Agents.prs, ({}))
    readonly property var gitSetup: parse(Agents.gitSetup, ({}))
    readonly property bool gitOn: isThread && gitState.available === true
    // The panel sits beside the transcript in a window of 1,000 px or more;
    // otherwise it lies over the thread.
    readonly property bool gitInline: Window.width >= 1000
    readonly property bool gitShown: gitOn && gitState.shown === true && !diffShown && !prDetailShown
    // Source control's slot beside the transcript: its panel, the run panel, or the app on the phone.
    readonly property real gitWidth: (gitShown || runsShown || phoneShown) && gitInline ? 360 : 0
    function toggleGit() {
        if (page.gitOn)
            Agents.gitPanel(page.gitState.shown !== true)
    }
    // Project scripts (§X5.1): the Run menu in the header, the run panel in the same slot.
    readonly property var runsState: parse(Agents.runs, ({}))
    readonly property bool runsOn: isThread && runsState.available === true
    readonly property bool runsShown: runsOn && runsState.shown === true && !diffShown && !prDetailShown
    function toggleRuns() {
        if (page.runsOn)
            Agents.runPanel(page.runsState.shown !== true)
    }
    // The app the open thread's agent uses on a phone, live in the same slot.
    // It shows by itself where there's room for it beside the chat.
    readonly property var phoneApp: isThread
        ? parse(Mirror.windows, []).find((w) => (w.agent || "").length > 0 && w.thread === Agents.openId) || ({}) : ({})
    readonly property bool phoneOn: (phoneApp.key || "").length > 0
    // The one the user hid, and the one they asked for, by key.
    property string phoneHidden: ""
    property string phoneAsked: ""
    readonly property bool phoneShown: phoneOn && phoneApp.floating !== true && phoneHidden !== phoneApp.key
        && (gitInline || phoneAsked === phoneApp.key) && !gitShown && !runsShown && !diffShown && !prDetailShown
    // The one the page shows now, by key.
    readonly property string phoneShownKey: phoneShown ? phoneApp.key : ""
    // From the window's footer: that app's thread, with the app beside it once it's open.
    property string phoneWanted: ""
    function showPhone(thread, key) {
        page.phoneWanted = key
        page.openRow("thread", thread)
        page.showWantedPhone()
    }
    function showWantedPhone() {
        if (page.phoneWanted.length === 0 || page.phoneWanted !== page.phoneApp.key)
            return
        page.phoneWanted = ""
        if (page.diffShown)
            Agents.diffClose()
        if (page.prDetailShown)
            Agents.prDetailClose()
        // Either may be waiting behind those.
        if (page.gitState.shown === true)
            Agents.gitPanel(false)
        if (page.runsState.shown === true)
            Agents.runPanel(false)
        page.phoneHidden = ""
        page.phoneAsked = page.phoneApp.key
        Mirror.setFloating(page.phoneApp.key, false)
    }
    onPhoneAppChanged: page.showWantedPhone()
    function togglePhone() {
        const hide = page.phoneShown
        page.phoneHidden = hide ? page.phoneApp.key : ""
        page.phoneAsked = hide ? "" : page.phoneApp.key
        if (hide)
            return
        if (page.gitShown)
            Agents.gitPanel(false)
        if (page.runsShown)
            Agents.runPanel(false)
        Mirror.setFloating(page.phoneApp.key, false)
    }
    // A pull request, read-only (§X6.6): over the thread it was opened from,
    // or over the Pull Requests list.
    readonly property var prDetailState: parse(Agents.prDetail, ({}))
    readonly property bool prDetailShown: prDetailState.open === true && !diffShown
    // "Ask in a new thread…": the new-thread form carries this instead of a prompt.
    property var reviewChip: ({})
    readonly property bool reviewing: (reviewChip.number || 0) > 0
    function openPrs() {
        Agents.close()
        Agents.importClose()
        page.pane = "prs"
        Agents.prsOpen("mine", "")
    }
    readonly property var rewindState: parse(Agents.rewind, ({}))
    // Threads picked with Ctrl+click, for the bulk bar.
    property var picked: []
    // The thread whose title is being renamed in place ("" for none).
    property string renamingId: ""
    readonly property bool isPreview: openKind === "preview"
    readonly property bool diffShown: diffState.turn !== undefined && (isThread || diffState.scope === "pr")
    readonly property bool readOnly: isThread && (info.readonly || "").length > 0
    // A usage window near its end, or reached: one amber line over the composer.
    readonly property var limit: composerState.limit || ({})
    readonly property var context: info.context || ({})
    readonly property var mcp: info.mcp || ({})
    // A usage window's name as the CLI gives it: minutes or a word.
    function windowName(w) {
        switch (w) {
        case "300":
        case "five_hour": return qsTr("5-hour")
        case "10080":
        case "seven_day": return qsTr("weekly")
        default: return w
        }
    }
    // This PC will say when the reached limit resets (its alarm is on): a bell.
    readonly property bool limitTold: composerState.limitTold === true && limit.state === "reached"
    readonly property string limitText: {
        if (!limit.window)
            return ""
        const resets = limit.resetsMs > 0 ? clock(limit.resetsMs) : ""
        if (limitTold && resets.length > 0)
            return qsTr("Paused until %1 · you'll be told").arg(dayClock(limit.resetsMs))
        if (limit.state === "reached")
            return resets.length > 0 ? qsTr("Usage limit reached · resets %1").arg(resets) : qsTr("Usage limit reached")
        const name = windowName(limit.window)
        return resets.length > 0 ? qsTr("%1 limit almost used · resets %2").arg(name).arg(resets)
                                 : qsTr("%1 limit almost used").arg(name)
    }
    // The thread's model and effort, as the details say them.
    readonly property string modelLine: {
        const label = (composerState.picker || {}).label
        if (!label || label.model.length === 0)
            return qsTr("Default model")
        return label.effort.length > 0 ? label.model + " · " + label.effort : label.model
    }
    readonly property bool connected: Agents.status === "connected"
    readonly property var readyAgents: connected
        ? (setup.agents || []).filter((a) => a.installed && a.signedIn && a.problem.length === 0) : []
    readonly property var usableFolders: connected ? (setup.folders || []).filter((f) => f.exists) : []
    // An agent can start a thread: the form opens (a folder is chosen in it).
    readonly property bool ready: readyAgents.length > 0
    readonly property string openKind: Agents.openKind
    readonly property bool isThread: openKind === "thread"
    readonly property bool isSession: openKind === "session"
    readonly property string shown: openKind.length > 0 ? openKind
        : pane === "import" ? "import"
        : pane === "prs" ? "prs"
        : (pane === "setup" || (pane !== "new" && !ready) ? "setup" : "new")
    readonly property bool narrow: width < 720
    // On a narrow page the list fills it until something is picked.
    readonly property bool listOnly: narrow && openKind.length === 0 && pane.length === 0
    // The details sit beside the transcript only while it keeps 480 px
    // (from about 1230 px of window); otherwise they fold into Details.
    // The thread list beside the rest, unless the user hid it (Ctrl+[). A
    // narrow page shows the list or the thread, never both.
    readonly property bool listShown: !narrow && !Agents.listHidden
    // Its width, moving as it opens and closes.
    property real listWidth: listShown ? 300 : 0
    Behavior on listWidth {
        enabled: !Theme.reduceMotion
        NumberAnimation {
            duration: page.listShown ? Theme.largeIn : Theme.largeOut
            easing.type: Easing.BezierSpline
            easing.bezierCurve: page.listShown ? Theme.easeEnter : Theme.easeExit
        }
    }
    // The details fit beside the transcript while it keeps 480 px.
    readonly property bool inspectorFits: width - (listShown ? 300 : 0) - 250 >= 480
    // They sit beside it when they fit, unless the user hid them (Ctrl+]);
    // otherwise they fold into Details, over the transcript.
    readonly property bool inspectorInline: inspectorFits && !Agents.inspectorHidden
    property real inspectorWidth: (isThread || isSession) && inspectorInline && !gitShown && !runsShown && !phoneShown ? 250 : 0
    Behavior on inspectorWidth {
        enabled: !Theme.reduceMotion
        NumberAnimation {
            duration: page.inspectorInline ? Theme.largeIn : Theme.largeOut
            easing.type: Easing.BezierSpline
            easing.bezierCurve: page.inspectorInline ? Theme.easeEnter : Theme.easeExit
        }
    }
    readonly property bool detailsShown: (isThread || isSession) && (inspectorInline || (detailsOpen && !inspectorFits))
    // The app's sidebar beside the page (Ctrl+Shift+[); only this page hides it.
    function toggleNav() {
        Agents.hideNav(!Agents.navHidden)
    }
    function toggleDetails() {
        if (inspectorFits)
            Agents.hideInspector(!Agents.inspectorHidden)
        else
            detailsOpen = !detailsOpen
    }
    // Tabler's plug (MIT, as Icons.qml credits).
    readonly property string plugIcon: "M9.8 6l8.2 8.2-2 2.1a5.8 5.8 0 1 1-8.3-8.3zM4 20l3.5-3.5M15 4l-3.5 3.5M20 9l-3.5 3.5"
    // Tabler's layout-sidebar (MIT, as Icons.qml credits).
    readonly property string listIcon: "M6 4h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM9 4v16"
    // Tabler's layout-sidebar-right (MIT, as Icons.qml credits): the details panel's toggle.
    readonly property string detailsIcon: "M6 4h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM15 4v16"
    // Lucide's menu (ISC, as AgentGitGlyphs.qml credits): the app's sidebar's toggle.
    readonly property string navIcon: "M4 6h16M4 12h16M4 18h16"
    // Lucide's columns-2, list-checks and server (ISC, as AgentGitGlyphs.qml
    // credits): the phone beside the PC, its Plan pane, and a dev server.
    readonly property string besideIcon: "M4 3h16a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM12 3v18"
    readonly property string listChecksIcon: "M3 17l2 2 4-4M3 7l2 2 4-4M13 6h8M13 12h8M13 18h8"
    readonly property string serverIcon: "M5 2h14a2 2 0 0 1 2 2v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2zM5 14h14a2 2 0 0 1 2 2v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4a2 2 0 0 1 2-2zM6 6h.01M6 18h.01"

    readonly property string phase: info.state || ""
    readonly property bool running: isThread && (phase === "working" || phase === "waiting")
    readonly property string agentName: info.agent_name || ""
    readonly property real since: (info.since_ms || 0) > 0 ? info.since_ms : (info.updated_ms || 0)
    readonly property var runningStep: {
        for (let i = steps.length - 1; i >= 0; --i) {
            if (steps[i].status === "running")
                return steps[i]
        }
        return null
    }
    readonly property bool anyRunning: threads.some((t) => t.state === "working" || t.state === "waiting")
        || sessions.some((s) => s.state === "working" || s.state === "needs_you")

    // ---- Words and times ----
    function ago(ms) {
        const minutes = Math.max(0, Math.floor((page.now - ms) / 60000))
        if (minutes < 1)
            return qsTr("now")
        if (minutes < 60)
            return qsTr("%1 min").arg(minutes)
        const hours = Math.floor(minutes / 60)
        return hours < 24 ? qsTr("%1 h").arg(hours) : qsTr("%1 d").arg(Math.floor(hours / 24))
    }
    function span(ms) {
        const minutes = Math.max(1, Math.floor((page.now - ms) / 60000))
        if (minutes < 60)
            return qsTr("%1 min").arg(minutes)
        const hours = Math.floor(minutes / 60)
        return hours < 24 ? qsTr("%1 h").arg(hours) : qsTr("%1 d").arg(Math.floor(hours / 24))
    }
    function elapsed(ms) {
        const total = Math.max(0, Math.floor((page.now - ms) / 1000))
        const h = Math.floor(total / 3600)
        const m = Math.floor((total % 3600) / 60)
        const s = String(total % 60).padStart(2, "0")
        return h > 0 ? h + ":" + String(m).padStart(2, "0") + ":" + s : m + ":" + s
    }
    function clock(ms) {
        return ms > 0 ? new Date(ms).toLocaleTimeString(Qt.locale(), Locale.ShortFormat) : ""
    }
    // "18:00" today, else the day and the time.
    function dayClock(ms) {
        const when = new Date(ms)
        return new Date(page.now).toDateString() === when.toDateString()
            ? clock(ms) : when.toLocaleDateString(Qt.locale(), "ddd") + " " + clock(ms)
    }
    readonly property string stateWord: {
        if (isSession) {
            switch (phase) {
            case "needs_you": return info.guess ? qsTr("May need you") : qsTr("Needs you")
            case "working": return qsTr("Working")
            case "idle": return qsTr("Idle")
            // It stopped at its agent's usage limit.
            case "limited":
                return (info.resets_ms || 0) > 0 ? qsTr("Limit reached · resets %1").arg(dayClock(info.resets_ms))
                                                 : qsTr("Limit reached")
            default: return qsTr("Ended")
            }
        }
        switch (phase) {
        case "waiting": return qsTr("Needs you")
        case "working": return qsTr("Working")
        case "done": return qsTr("Done")
        case "failed": return qsTr("Failed")
        case "interrupted": return qsTr("Stopped")
        default: return ""
        }
    }
    // Where it was started, for the header.
    readonly property string originText: {
        if (isSession) {
            if (info.source === "terminal")
                return qsTr("started in a terminal")
            if (info.source === "desktop_app")
                return info.agent === "codex" ? qsTr("started in the Codex app") : qsTr("started in the Claude app")
            return qsTr("started in another app")
        }
        if (info.from === "phone")
            return qsTr("started from %1").arg(info.device)
        if (info.from === "cli")
            return qsTr("started in a terminal")
        return info.continued ? qsTr("continued from a session") : ""
    }
    // A phone shows this thread now, so this PC doesn't notify about it.
    readonly property string openOnText: (info.open_on || "").length > 0 ? qsTr("open on %1").arg(info.open_on) : ""
    // The phone that shows this thread's Changes, Plan or Requests beside
    // the PC (§V9.1): { device, name, pane }.
    readonly property var beside: isThread ? (info.beside || ({})) : ({})
    readonly property bool besideShown: (beside.name || "").length > 0 && (beside.device || "").length > 0
    readonly property var besidePanes: ["changes", "plan", "requests"]
    function paneName(word) {
        return word === "plan" ? qsTr("Plan") : word === "requests" ? qsTr("Requests") : qsTr("Changes")
    }
    function paneIcon(word) {
        return word === "plan" ? page.listChecksIcon : word === "requests" ? Icons.bell : Icons.edit
    }
    // A dev server the thread started (§V9.2): { port, lan, phones: [{ id, name }] }.
    readonly property var server: isThread ? (info.server || ({})) : ({})
    readonly property int serverPort: server.port || 0
    // Where it was started, for the details.
    readonly property string originLine: {
        if (isSession) {
            if (info.source === "terminal")
                return qsTr("Started in a terminal")
            if (info.source === "desktop_app")
                return info.agent === "codex" ? qsTr("Started in the Codex app") : qsTr("Started in the Claude app")
            return qsTr("Started in another app")
        }
        if (info.from === "phone")
            return qsTr("Started from %1").arg(info.device)
        if (info.from === "cli")
            return qsTr("Started in a terminal")
        return info.continued ? qsTr("Continued from a session") : qsTr("Started on this PC")
    }
    // Where a session runs, as whole sentences.
    readonly property string followingText: {
        if (info.source === "terminal")
            return qsTr("You're following this session. It runs in a terminal.")
        if (info.source === "desktop_app")
            return info.agent === "codex" ? qsTr("You're following this session. It runs in the Codex app.")
                                          : qsTr("You're following this session. It runs in the Claude app.")
        return qsTr("You're following this session. It runs in another app.")
    }
    readonly property string bannerText: {
        if (info.source === "terminal")
            return qsTr("Started in a terminal on this PC. You can read it here.")
        if (info.source === "desktop_app")
            return info.agent === "codex" ? qsTr("Started in the Codex app on this PC. You can read it here.")
                                          : qsTr("Started in the Claude app on this PC. You can read it here.")
        return qsTr("Started in another app on this PC. You can read it here.")
    }
    readonly property string stillOpenText: {
        if (info.source === "terminal")
            return qsTr("Still open in a terminal. Close it there to continue here.")
        if (info.source === "desktop_app")
            return info.agent === "codex" ? qsTr("Still open in the Codex app. Close it there to continue here.")
                                          : qsTr("Still open in the Claude app. Close it there to continue here.")
        return qsTr("Still open in another app. Close it there to continue here.")
    }
    readonly property string waitingText: {
        const exact = !info.guess
        if (info.source === "terminal")
            return exact ? qsTr("%1 is waiting for you in the terminal.").arg(agentName)
                         : qsTr("%1 may be waiting in the terminal. Check it on %2.").arg(agentName).arg(AppController.deviceName)
        if (info.source === "desktop_app")
            return exact ? qsTr("%1 is waiting for you in the %1 app.").arg(agentName)
                         : qsTr("%1 may be waiting in the %1 app. Check it on %2.").arg(agentName).arg(AppController.deviceName)
        return exact ? qsTr("%1 is waiting for you in another app.").arg(agentName)
                     : qsTr("%1 may be waiting in another app. Check it on %2.").arg(agentName).arg(AppController.deviceName)
    }
    readonly property string clockText: {
        switch (phase) {
        case "working": return qsTr("Working for %1").arg(span(since))
        case "waiting":
        case "needs_you": return qsTr("Needs you for %1").arg(span(since))
        case "idle": return qsTr("Idle for %1").arg(span(since))
        case "ended": return qsTr("Ended %1").arg(clock(info.updated_ms || 0))
        default: return qsTr("Last active %1").arg(clock(info.updated_ms || 0))
        }
    }

    function openSetup() {
        Agents.close()
        Agents.importClose()
        page.pane = "setup"
        Agents.storeInfo()
    }
    function openImport() {
        Agents.close()
        page.pane = "import"
        Agents.importOpen()
    }
    // A search hit: its thread, at the message (seq "0": the newest).
    function openHit(thread, seq) {
        page.pane = ""
        page.detailsOpen = false
        Agents.importClose()
        Agents.openHit(thread, seq)
    }
    function markThreads(ids, what) {
        if (ids.length > 0)
            Agents.mark(JSON.stringify(ids), what, 0)
    }
    function togglePick(id) {
        const at = page.picked.indexOf(id)
        page.picked = at >= 0 ? page.picked.filter((x) => x !== id) : page.picked.concat([id]).slice(0, 50)
    }
    // Ctrl+Shift+D (Ctrl+D deletes a character in text fields on Linux): the last turn's changes, or back from the diff.
    readonly property int lastChangedTurn: isThread ? (composerState.lastChanged || 0) : 0
    function toggleDiff() {
        if (page.diffShown)
            page.back()
        else if (page.lastChangedTurn > 0)
            Agents.diffOpen(page.lastChangedTurn, "")
    }
    function openRow(kind, id) {
        page.pane = ""
        page.detailsOpen = false
        if (kind === "session")
            Agents.openSession(id)
        else
            Agents.openThread(id)
    }
    function back() {
        if (page.diffShown) {
            Agents.diffClose()
            return
        }
        if (page.prDetailShown) {
            Agents.prDetailClose()
            return
        }
        if (page.isPreview) {
            Agents.previewClose()
            return
        }
        Agents.close()
        if (page.pane === "import")
            Agents.importClose()
        if (page.pane === "prs")
            Agents.prsClose()
        page.pane = ""
    }
    // "Bring in 1" from a preview: back to the list, where it shows how it goes.
    function bringInPreview() {
        const id = Agents.openId
        Agents.previewClose()
        Agents.importStart(id)
    }
    // While the window is active the host hears which thread is on screen,
    // and skips its "needs you" and "finished" notifications.
    readonly property bool windowActive: Window.active
}
