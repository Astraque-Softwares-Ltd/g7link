// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import app.g7link

// The screen recorder: what to record before it starts, the controls while
// it's paused, and the video once it's done. It isn't there while something
// is recorded: opening it pauses first.
Window {
    id: win

    signal closed

    readonly property var setup: {
        try { return JSON.parse(Recorder.setup) || ({}) } catch (e) { return ({}) }
    }
    readonly property var ended: {
        try { return JSON.parse(Recorder.ended) || ({}) } catch (e) { return ({}) }
    }
    readonly property bool paused: Recorder.phase === "paused"
    readonly property bool saving: Recorder.phase === "saving"
    readonly property bool saved: Recorder.phase === "idle" && (ended.name || "").length > 0
    readonly property bool choosing: !paused && !saving && !saved
    readonly property bool arming: Recorder.phase === "arming"
    // Said once it was looked for: this desktop has no way to record it.
    readonly property bool impossible: setup.known === true && setup.available !== true
    // This PC can't record sound.
    readonly property bool silent: setup.known === true && setup.hasSound === false
    property bool discarding: false

    title: qsTr("Record Screen")
    flags: Qt.Window | Qt.FramelessWindowHint
    color: "transparent"
    width: 372
    readonly property int tall: Math.min(titleBar.height + body.implicitHeight + 1, Math.max(320, Screen.desktopAvailableHeight - 24))
    height: tall
    minimumWidth: 372
    maximumWidth: 372
    minimumHeight: tall
    maximumHeight: tall
    visible: true

    function bringToFront() {
        raise()
        requestActivate()
    }
    // The largest screen: which one is recorded is chosen in the desktop's own dialog.
    function look() {
        let best = Qt.size(0, 0)
        for (const screen of Application.screens) {
            const w = Math.round(screen.width * screen.devicePixelRatio)
            const h = Math.round(screen.height * screen.devicePixelRatio)
            if (w * h > best.width * best.height)
                best = Qt.size(w, h)
        }
        Recorder.lookAt(best.width, best.height)
    }
    function time(seconds) {
        const two = (n) => String(n).padStart(2, "0")
        const hours = Math.floor(seconds / 3600)
        const rest = two(Math.floor(seconds / 60) % 60) + ":" + two(seconds % 60)
        return hours > 0 ? hours + ":" + rest : rest
    }
    function fileSize(bytes) {
        const mb = bytes / 1000000
        return mb >= 1000 ? qsTr("%1 GB").arg((mb / 1000).toFixed(1)) : qsTr("%1 MB").arg(Math.max(1, Math.round(mb)))
    }
    function sizeText(size) { return qsTr("%1 × %2").arg(size.width).arg(size.height) }
    function roomText(seconds) {
        const minutes = Math.floor(seconds / 60)
        if (minutes >= 120)
            return qsTr("Room for at least %1 hours in Videos").arg(Math.floor(minutes / 60))
        return minutes < 2 ? qsTr("Almost no room left in Videos")
                           : qsTr("Room for at least %1 minutes in Videos").arg(minutes)
    }
    function openMenu(row, actions) {
        const at = row.mapToItem(menu, row.width, row.height)
        menu.actions = actions
        menu.openAt(at.x, at.y - 6, at.y > win.height * 0.6, true)
        menu.current = Math.max(0, actions.findIndex((a) => a.checked))
    }

    readonly property var chosenSize: (setup.sizes || []).find((s) => s.side <= setup.side) || null
    readonly property var sizeActions: {
        const own = (setup.sizes || [])[0]
        const automatic = setup.automatic
        const list = [{
            label: qsTr("Automatic"), detail: automatic ? sizeText(automatic) : qsTr("the most this PC keeps up with"),
            checked: !setup.side, run: () => Recorder.setSide(0)
        }]
        for (const size of setup.sizes || []) {
            const first = size === own
            list.push({
                label: first ? qsTr("As the screen") : qsTr("%1p").arg(size.side), detail: sizeText(size),
                checked: chosenSize === size && setup.side > 0, run: () => Recorder.setSide(size.side)
            })
        }
        return list
    }
    readonly property var rateActions: [
        { label: qsTr("Automatic"), detail: setup.automatic ? qsTr("%1 a second").arg(setup.automatic.fps) : "",
          checked: !setup.fps, run: () => Recorder.setRate(0) },
        { label: qsTr("60 frames a second"), checked: setup.fps === 60, run: () => Recorder.setRate(60) },
        { label: qsTr("30 frames a second"), checked: setup.fps === 30, run: () => Recorder.setRate(30) }
    ]
    readonly property var levelNames: ({ low: qsTr("Smaller"), standard: qsTr("Balanced"), high: qsTr("Best") })
    readonly property var levelActions: ["low", "standard", "high"].map((level, i) => {
        const most = (setup.minuteBytes || [])[i] || 0
        return {
            label: levelNames[level], detail: most > 0 ? qsTr("up to %1 a minute").arg(fileSize(most)) : "",
            checked: setup.level === level, run: () => Recorder.setLevel(level)
        }
    })
    function countdownText(seconds) {
        return seconds > 0 ? qsTr("%1 seconds").arg(seconds) : qsTr("None")
    }

    Component.onCompleted: look()
    onScreenChanged: look()
    onPausedChanged: discarding = false
    onClosing: {
        Recorder.seen()
        win.closed()
    }
    // GNOME puts a window that only shows itself behind the one in front.
    property bool broughtForward: false
    Connections {
        target: win
        enabled: !win.broughtForward
        function onFrameSwapped() {
            win.broughtForward = true
            win.bringToFront()
        }
    }

    Shortcut { sequences: [StandardKey.Cancel]; enabled: !menu.opened; onActivated: win.close() }

    Rectangle {
        id: panel
        anchors.fill: parent
        radius: Theme.radiusXl
        color: Theme.surface
        border.width: 1
        border.color: Theme.line

        Item {
            id: titleBar
            width: parent.width
            height: 44
            DragHandler {
                target: null
                onActiveChanged: if (active) win.startSystemMove()
            }
            Icon {
                id: titleIcon
                x: 18
                anchors.verticalCenter: parent.verticalCenter
                width: 16; height: 16
                path: Icons.record
                color: Theme.tintRed
            }
            Txt {
                anchors.left: titleIcon.right
                anchors.leftMargin: 10
                anchors.verticalCenter: parent.verticalCenter
                text: win.title
                weight: 500
            }
            IconButton {
                objectName: "close"
                anchors.right: parent.right
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                iconPath: Icons.close
                label: qsTr("Close")
                onClicked: win.close()
            }
        }

        Flickable {
            anchors.top: titleBar.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            clip: true
            contentHeight: body.implicitHeight
            interactive: contentHeight > height
            boundsBehavior: Flickable.StopAtBounds

            Column {
                id: body
                x: 8
                width: parent.width - 16
                spacing: 0

                // ---- Before: what to record ----
                Column {
                    objectName: "choices"
                    visible: win.choosing
                    enabled: !win.arming
                    width: parent.width

                    ActionRow {
                        objectName: "screenRow"
                        // With one screen there's nothing else to choose, but the
                        // desktop may still ask: only a kept answer can be changed.
                        visible: win.setup.asks === true
                        width: parent.width
                        iconPath: Icons.desktop
                        tint: Theme.tintBlue
                        title: qsTr("Screen")
                        meta: win.setup.remembered ? qsTr("Same as last time") : qsTr("Asked when you start")
                        interactive: win.setup.remembered === true
                        onClicked: Recorder.forgetScreen()
                        Txt {
                            visible: win.setup.remembered === true
                            role: "bodySmall"
                            color: Theme.accent
                            text: qsTr("Change")
                        }
                    }
                    ActionRow {
                        objectName: "microphoneRow"
                        readonly property bool missing: win.setup.known === true && win.setup.hasMicrophone !== true
                        enabled: !win.silent
                        opacity: enabled ? 1 : 0.55
                        width: parent.width
                        iconPath: Icons.mic
                        tint: Theme.tintCoral
                        title: qsTr("Microphone")
                        meta: win.silent ? qsTr("Not available") : missing ? qsTr("None connected") : ""
                        activeFocusOnTab: false
                        onClicked: Recorder.setMicrophone(!win.setup.microphone)
                        Toggle {
                            label: qsTr("Microphone")
                            checked: win.setup.microphone === true && !win.silent
                            onToggled: (on) => Recorder.setMicrophone(on)
                        }
                    }
                    ActionRow {
                        objectName: "pcSoundRow"
                        enabled: !win.silent
                        opacity: enabled ? 1 : 0.55
                        width: parent.width
                        iconPath: Icons.speaker
                        tint: Theme.tintTeal
                        title: qsTr("PC sound")
                        meta: win.silent ? qsTr("Not available") : ""
                        activeFocusOnTab: false
                        onClicked: Recorder.setPcSound(!win.setup.pcSound)
                        Toggle {
                            label: qsTr("PC sound")
                            checked: win.setup.pcSound === true && !win.silent
                            onToggled: (on) => Recorder.setPcSound(on)
                        }
                    }
                    ActionRow {
                        objectName: "pointerRow"
                        width: parent.width
                        iconPath: Icons.mouse
                        tint: Theme.tintGreen
                        title: qsTr("Pointer")
                        activeFocusOnTab: false
                        onClicked: Recorder.setPointer(!win.setup.pointer)
                        Toggle {
                            label: qsTr("Pointer")
                            checked: win.setup.pointer === true
                            onToggled: (on) => Recorder.setPointer(on)
                        }
                    }

                    Item {
                        width: parent.width
                        height: 13
                        Divider { x: 10; y: 6; width: parent.width - 20 }
                    }

                    MenuRow {
                        id: sizeRow
                        objectName: "sizeRow"
                        iconPath: Icons.fullscreen
                        tint: Theme.tintPink
                        title: qsTr("Picture size")
                        meta: win.setup.side > 0 && win.chosenSize ? win.sizeText(win.chosenSize)
                            : win.setup.automatic ? qsTr("Automatic · %1").arg(win.sizeText(win.setup.automatic)) : qsTr("Automatic")
                        onClicked: win.openMenu(sizeRow, win.sizeActions)
                    }
                    MenuRow {
                        id: rateRow
                        objectName: "rateRow"
                        iconPath: Icons.video
                        tint: Theme.tintLavender
                        title: qsTr("Smoothness")
                        meta: win.setup.fps > 0 ? qsTr("%1 frames a second").arg(win.setup.fps)
                            : win.setup.automatic ? qsTr("Automatic · %1 a second").arg(win.setup.automatic.fps) : qsTr("Automatic")
                        onClicked: win.openMenu(rateRow, win.rateActions)
                    }
                    MenuRow {
                        id: levelRow
                        objectName: "levelRow"
                        iconPath: Icons.folder
                        tint: Theme.tintAmber
                        title: qsTr("File")
                        meta: win.levelNames[win.setup.level] || ""
                        onClicked: win.openMenu(levelRow, win.levelActions)
                    }
                    MenuRow {
                        id: countdownRow
                        objectName: "countdownRow"
                        iconPath: Icons.history
                        tint: Theme.tintBlue
                        title: qsTr("Countdown")
                        meta: win.countdownText(win.setup.countdown || 0)
                        onClicked: win.openMenu(countdownRow, (win.setup.countdowns || []).map((seconds) => ({
                            label: win.countdownText(seconds), checked: seconds === win.setup.countdown,
                            run: () => Recorder.setCountdown(seconds)
                        })))
                    }

                    Column {
                        x: 10
                        width: parent.width - 20
                        topPadding: 12
                        bottomPadding: 14
                        spacing: 8
                        Txt {
                            objectName: "problem"
                            visible: text.length > 0
                            width: parent.width
                            role: "bodySmall"
                            wrapMode: Text.WordWrap
                            elide: Text.ElideNone
                            color: Theme.tintRed
                            text: win.impossible
                                ? qsTr("This desktop doesn't let apps record the screen. On Wayland it needs PipeWire, GStreamer's PipeWire plugin and a desktop portal.")
                                : (win.arming ? "" : win.ended.failed || "")
                        }
                        Txt {
                            objectName: "silentNote"
                            visible: win.silent && !win.impossible
                            width: parent.width
                            role: "bodySmall"
                            muted: true
                            wrapMode: Text.WordWrap
                            elide: Text.ElideNone
                            text: qsTr("Recordings have no sound here: that needs FFmpeg's libavcodec, and parec or pw-record.")
                        }
                        Button {
                            id: startButton
                            objectName: "start"
                            width: parent.width
                            focus: true
                            enabled: !win.impossible
                            busy: win.arming
                            iconPath: Icons.record
                            text: win.arming ? qsTr("Getting ready…") : qsTr("Start recording")
                            onClicked: Recorder.start()
                        }
                        Txt {
                            objectName: "room"
                            visible: !win.impossible
                            width: parent.width
                            horizontalAlignment: Text.AlignHCenter
                            role: "bodySmall"
                            muted: true
                            text: win.setup.roomSecs === undefined || win.setup.roomSecs === null
                                ? qsTr("Saved in Videos") : win.roomText(win.setup.roomSecs)
                        }
                    }
                }

                // ---- Paused: go on, or be done ----
                Column {
                    objectName: "controls"
                    visible: win.paused || win.saving
                    x: 10
                    width: parent.width - 20
                    topPadding: 8
                    bottomPadding: 14
                    spacing: 12

                    Column {
                        width: parent.width
                        spacing: 2
                        Txt {
                            objectName: "time"
                            width: parent.width
                            horizontalAlignment: Text.AlignHCenter
                            role: "displaySmall"
                            font.features: ({ "tnum": 1 })
                            text: win.time(Recorder.seconds)
                        }
                        Txt {
                            width: parent.width
                            horizontalAlignment: Text.AlignHCenter
                            role: "bodySmall"
                            muted: true
                            text: win.saving ? qsTr("Saving…")
                                : Recorder.locked ? qsTr("Paused when this PC was locked") : qsTr("Paused")
                        }
                    }
                    Row {
                        width: parent.width
                        spacing: 8
                        Button {
                            objectName: "resume"
                            width: (parent.width - parent.spacing) / 2
                            enabled: win.paused
                            focus: true
                            iconPath: Icons.record
                            text: qsTr("Resume")
                            onClicked: Recorder.resume()
                        }
                        Button {
                            objectName: "stop"
                            width: (parent.width - parent.spacing) / 2
                            enabled: win.paused
                            variant: "tonal"
                            iconPath: Icons.stopSquare
                            text: qsTr("Stop and save")
                            onClicked: Recorder.stop()
                        }
                    }
                    Column {
                        x: -10
                        width: parent.width + 20
                        enabled: win.paused
                        ActionRow {
                            objectName: "muteRow"
                            visible: win.setup.microphone === true && win.setup.hasMicrophone !== false && !win.silent
                            width: parent.width
                            iconPath: Recorder.muted ? Icons.micOff : Icons.mic
                            tint: Theme.tintCoral
                            title: qsTr("Microphone")
                            activeFocusOnTab: false
                            onClicked: Recorder.mute(!Recorder.muted)
                            Toggle {
                                label: qsTr("Microphone")
                                checked: !Recorder.muted
                                onToggled: (on) => Recorder.mute(!on)
                            }
                        }
                        ActionRow {
                            objectName: "restart"
                            width: parent.width
                            iconPath: Icons.refresh
                            tint: Theme.tintBlue
                            title: qsTr("Start over")
                            onClicked: Recorder.restart()
                        }
                        ActionRow {
                            objectName: "discard"
                            width: parent.width
                            iconPath: Icons.trash
                            tint: Theme.tintRed
                            title: win.discarding ? qsTr("Delete this recording?") : qsTr("Delete")
                            meta: win.discarding ? qsTr("Click again") : ""
                            onClicked: {
                                if (win.discarding)
                                    Recorder.cancel()
                                win.discarding = !win.discarding
                            }
                        }
                    }
                }

                // ---- After: the video ----
                Column {
                    objectName: "result"
                    visible: win.saved
                    x: 10
                    width: parent.width - 20
                    topPadding: 4
                    bottomPadding: 14
                    spacing: 12

                    Column {
                        width: parent.width
                        spacing: 2
                        Txt {
                            objectName: "savedName"
                            width: parent.width
                            elide: Text.ElideMiddle
                            weight: 500
                            text: win.ended.name || ""
                        }
                        Txt {
                            width: parent.width
                            role: "bodySmall"
                            muted: true
                            text: qsTr("%1 · %2 · saved in Videos").arg(win.time(win.ended.seconds || 0))
                                      .arg(win.fileSize(win.ended.bytes || 0))
                        }
                        Txt {
                            objectName: "why"
                            visible: text.length > 0
                            width: parent.width
                            topPadding: 4
                            role: "bodySmall"
                            wrapMode: Text.WordWrap
                            elide: Text.ElideNone
                            color: Theme.tintAmber
                            text: win.ended.why || ""
                        }
                    }
                    Row {
                        width: parent.width
                        spacing: 8
                        Button {
                            objectName: "play"
                            width: (parent.width - parent.spacing) / 2
                            focus: true
                            iconPath: Icons.play
                            text: qsTr("Play")
                            onClicked: Recorder.playSaved()
                        }
                        Button {
                            objectName: "showInFolder"
                            width: (parent.width - parent.spacing) / 2
                            variant: "tonal"
                            iconPath: Icons.folder
                            text: qsTr("Show in folder")
                            onClicked: Recorder.showSaved()
                        }
                    }
                    Button {
                        objectName: "again"
                        width: parent.width
                        variant: "text"
                        text: qsTr("Record again")
                        onClicked: Recorder.seen()
                    }
                }
            }
        }
    }

    PopupMenu {
        id: menu
        objectName: "menu"
        panelWidth: 332
        topInset: titleBar.height
    }

    component MenuRow: ActionRow {
        width: parent.width
        Icon {
            width: 14; height: 14
            path: Icons.chevronDown
            color: Theme.surfaceContentVariant
        }
    }
}
