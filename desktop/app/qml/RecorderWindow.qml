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
    readonly property bool wholeScreen: setup.what === "screen"
    // Nothing but the camera.
    readonly property bool filming: setup.what === "camera"
    // Its size is known before it starts.
    readonly property bool sized: wholeScreen || filming
    readonly property var cameras: setup.cameras || []
    readonly property var camera: cameras.find((c) => c.chosen) || null
    readonly property bool usesCamera: camera !== null && (filming || setup.camera === true)
    readonly property bool watching: visible && ((choosing && !arming && usesCamera) || (paused && Recorder.camera.length > 0))
    // This PC can't record sound.
    readonly property bool silent: setup.known === true && setup.hasSound === false
    // There's a microphone, and it's to be recorded.
    readonly property bool usesMicrophone: setup.microphone === true && setup.hasMicrophone === true && !silent
    readonly property bool listening: visible && choosing && !arming && usesMicrophone && setup.microphoneOff !== true
    property bool discarding: false
    // The video is made anew, with its zooms.
    readonly property bool zooming: typeof ended.zooming === "number"
    // It comes once it's known what goes in it, so that it doesn't grow in
    // front of the user, but soon in any case.
    property bool shown: setup.known === true
    // The desktop places a window when it comes. One that gets much taller
    // where it is can reach past the edge of the screen, so it comes anew.
    property bool away: false
    // Not before it was seen: a window that's gone at once leaves GNOME waiting
    // for it, with a busy pointer.
    onChoosingChanged: if (broughtForward) Qt.callLater(comeAnew)

    title: qsTr("Record Screen")
    flags: Qt.Window | Qt.FramelessWindowHint
    color: "transparent"
    readonly property int most: Screen.desktopAvailableHeight - 24
    // How tall it was when the desktop placed it, in the middle as a rule: it
    // grows downwards, and not past the edge.
    property int placed: 0
    readonly property int atMost: Math.max(320, placed, placed > 0 ? Math.floor((most + placed) / 2) : most)
    readonly property int around: titleBar.height + (ending.visible ? ending.implicitHeight : 0) + 1
    // The choices are counted, as they're laid out only when the window comes.
    readonly property int tall: Math.min(around + (choosing ? room.tall : body.implicitHeight), atMost)
    SizeKeeper { window: win; wide: 372; tall: win.tall }
    RecorderRoom {
        id: room
        setup: win.setup
        hasCamera: win.camera !== null
        limit: win.atMost - win.around
    }
    visible: shown && !away
    // Without this it waits for a window around its Loader, and never shows.
    transientParent: null

    // What Enter does.
    readonly property Item main: choosing ? startButton : paused ? resumeButton : saved ? playButton : null
    onMainChanged: Qt.callLater(() => { if (main) main.focus = true })

    function comeAnew() {
        if (!choosing || !visible)
            return
        away = true
        broughtForward = false
        Qt.callLater(() => { away = false })
    }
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
            label: qsTr("Automatic"),
            detail: automatic && wholeScreen ? sizeText(automatic) : qsTr("the most this PC keeps up with"),
            checked: !setup.side, run: () => Recorder.setSide(0)
        }]
        for (const size of setup.sizes || []) {
            const first = size === own
            list.push({
                label: !first ? qsTr("%1p").arg(size.side) : wholeScreen ? qsTr("As the screen") : qsTr("Full size"),
                // A window or a part of the screen has its own size.
                detail: !sized ? "" : size.slow ? qsTr("%1 · may stutter").arg(sizeText(size)) : sizeText(size),
                checked: chosenSize === size && setup.side > 0, run: () => Recorder.setSide(size.side)
            })
        }
        return list
    }
    readonly property string sizeMeta: {
        const found = (size) => sized ? sizeText(size) : (sizeActions.find((a) => a.checked) || {}).label || ""
        return setup.side > 0 && chosenSize ? found(chosenSize)
            : setup.automatic && wholeScreen ? qsTr("Automatic · %1").arg(sizeText(setup.automatic)) : qsTr("Automatic")
    }
    // As text it only changes when it does, and the choice isn't made anew with every other one.
    readonly property string can: (setup.can || []).join(" ")
    readonly property var whatOptions: [
        { value: "screen", label: qsTr("Screen") }, { value: "window", label: qsTr("Window") },
        { value: "area", label: qsTr("Area") }, { value: "camera", label: qsTr("Camera") }
    ].filter((what) => can.split(" ").includes(what.value))
    readonly property var rateActions: [
        { label: qsTr("Automatic"), detail: setup.automatic && wholeScreen ? qsTr("%1 a second").arg(setup.automatic.fps) : "",
          checked: !setup.fps, run: () => Recorder.setRate(0) },
        { label: qsTr("60 frames a second"), detail: setup.automatic && setup.automatic.fps < 60 ? qsTr("may stutter") : "",
          checked: setup.fps === 60, run: () => Recorder.setRate(60) },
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
    readonly property var formatNames: ({ automatic: qsTr("Automatic"), h264: "H.264", hevc: "H.265" })
    readonly property var formatActions: [
        { label: formatNames.automatic, checked: setup.format === "automatic", run: () => Recorder.setFormat("automatic") },
        { label: formatNames.h264, detail: qsTr("plays everywhere"),
          checked: setup.format === "h264", run: () => Recorder.setFormat("h264") },
        { label: formatNames.hevc, detail: qsTr("smaller, for newer players"),
          checked: setup.format === "hevc", run: () => Recorder.setFormat("hevc") }
    ]
    readonly property var microphoneActions: {
        const all = setup.microphones || []
        const list = all.map((m) => ({
            label: m.name, detail: m.muted ? qsTr("switched off") : "", checked: m.chosen,
            run: () => Recorder.chooseMicrophone(m.id)
        }))
        list.unshift({
            label: qsTr("Default"), detail: setup.defaultMicrophone || "",
            checked: !all.some((m) => m.chosen), run: () => Recorder.chooseMicrophone("")
        })
        list.push({
            label: qsTr("Reduce background noise"), detail: qsTr("a fan or hiss"), icon: Icons.sparkle,
            checked: setup.lessNoise === true, run: () => Recorder.setLessNoise(!setup.lessNoise)
        })
        return list
    }
    readonly property var cameraActions: cameras.map((camera) => ({
        label: camera.name, detail: sizeText(camera), checked: camera.chosen,
        run: () => Recorder.chooseCamera(camera.id)
    }))
    function countdownText(seconds) {
        return seconds > 0 ? qsTr("%1 seconds").arg(seconds) : qsTr("None")
    }

    Component.onCompleted: {
        look()
        Recorder.showLevel(listening)
        Recorder.showPreview(watching)
    }
    Component.onDestruction: {
        Recorder.showLevel(false)
        Recorder.showPreview(false)
    }
    onListeningChanged: Recorder.showLevel(listening)
    onWatchingChanged: Recorder.showPreview(watching)
    onScreenChanged: look()
    // What's connected may have changed meanwhile.
    onActiveChanged: if (active && choosing && !arming) look()
    onPausedChanged: discarding = false
    onVisibleChanged: {
        shown = true
        placed = visible ? tall : 0
    }
    Timer { interval: 400; running: !win.shown; onTriggered: win.shown = true }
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
                objectName: "recordings"
                visible: !win.arming && !win.saving
                anchors.right: closeButton.left
                anchors.rightMargin: 2
                anchors.verticalCenter: parent.verticalCenter
                iconPath: Icons.video
                label: qsTr("Screen Recordings")
                onClicked: Takes.ask()
            }
            IconButton {
                id: closeButton
                objectName: "close"
                anchors.right: parent.right
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                iconPath: Icons.close
                label: qsTr("Close")
                onClicked: win.close()
            }
        }

        // To start is always in reach, however long the list is.
        Column {
            id: ending
            z: 2
            visible: win.choosing
            enabled: !win.arming
            x: 18
            width: parent.width - 36
            anchors.bottom: parent.bottom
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
                    ? qsTr("This desktop doesn't let apps record the screen. On Wayland it needs PipeWire and a desktop portal.")
                    : (win.arming ? "" : win.ended.failed || "")
            }
            Txt {
                objectName: "silentNote"
                visible: text.length > 0 && !win.impossible
                width: parent.width
                role: "bodySmall"
                muted: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
                text: win.silent
                    ? qsTr("Recordings have no sound here: that needs FFmpeg's libavcodec, and parec or pw-record.")
                    : win.usesMicrophone && win.setup.microphoneOff === true
                    ? qsTr("The microphone is off in this PC's sound settings.") : ""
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
        Rectangle {
            visible: list.interactive && ending.visible
            anchors.bottom: ending.top
            width: parent.width
            height: 1
            color: Theme.line
        }
        // Icons at the list's end aren't cut off everywhere.
        Rectangle {
            visible: ending.visible
            anchors.fill: ending
            anchors.bottomMargin: 1
            z: 1
            color: panel.color
        }
        Flickable {
            id: list
            objectName: "list"
            anchors.top: titleBar.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: ending.visible ? ending.top : parent.bottom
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

                    Item {
                        visible: room.shows("what", room.what)
                        width: parent.width
                        height: room.choice
                        Segmented {
                            objectName: "what"
                            anchors.horizontalCenter: parent.horizontalCenter
                            options: win.whatOptions
                            value: win.setup.what || ""
                            onPicked: (what) => Recorder.setWhat(what)
                        }
                    }
                    ActionRow {
                        objectName: "screenRow"
                        // With one screen there's nothing else to choose, but the
                        // desktop may still ask: only a kept answer can be changed.
                        readonly property bool window: win.setup.what === "window"
                        visible: room.shows("screen", room.what)
                        width: parent.width
                        iconPath: Icons.desktop
                        tint: Theme.tintBlue
                        title: window ? qsTr("Window") : qsTr("Screen")
                        meta: win.setup.remembered && !window ? qsTr("Same as last time") : qsTr("Asked when you start")
                        interactive: win.setup.remembered === true && !window
                        onClicked: Recorder.forgetScreen()
                        Txt {
                            visible: win.setup.remembered === true && win.setup.what !== "window"
                            role: "bodySmall"
                            color: Theme.accent
                            text: qsTr("Change")
                        }
                    }
                    ActionRow {
                        objectName: "areaRow"
                        visible: room.shows("area", room.what)
                        width: parent.width
                        iconPath: Icons.screenshot
                        tint: Theme.tintTeal
                        title: qsTr("Area")
                        meta: win.setup.part ? qsTr("%1, same as last time").arg(win.sizeText(win.setup.part)) : qsTr("Asked when you start")
                        interactive: !!win.setup.part
                        onClicked: Recorder.forgetPart()
                        Txt {
                            visible: !!win.setup.part
                            role: "bodySmall"
                            color: Theme.accent
                            text: qsTr("Change")
                        }
                    }
                    ActionRow {
                        id: cameraRow
                        objectName: "cameraRow"
                        readonly property bool several: win.cameras.length > 1 && win.usesCamera
                        enabled: win.camera !== null
                        width: parent.width
                        iconPath: Icons.camera
                        tint: Theme.tintBlue
                        title: qsTr("Camera")
                        meta: win.setup.known === true && !win.camera ? qsTr("None connected") : ""
                        activeFocusOnTab: several
                        interactive: several || !win.filming
                        onClicked: {
                            if (several)
                                win.openMenu(cameraRow, win.cameraActions)
                            else
                                Recorder.useCamera(!win.setup.camera)
                        }
                        Txt {
                            objectName: "cameraName"
                            visible: win.usesCamera
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.min(implicitWidth, win.filming ? 200 : 150)
                            role: "bodySmall"
                            muted: true
                            text: win.camera ? win.camera.name : ""
                        }
                        Icon {
                            visible: cameraRow.several
                            anchors.verticalCenter: parent.verticalCenter
                            width: 14; height: 14
                            path: Icons.chevronDown
                            color: Theme.surfaceContentVariant
                        }
                        Toggle {
                            visible: !win.filming
                            label: qsTr("Camera")
                            checked: win.setup.camera === true && win.camera !== null
                            onToggled: (on) => Recorder.useCamera(on)
                        }
                    }
                    Item {
                        visible: win.usesCamera
                        width: parent.width
                        height: room.around + room.picture
                        RecorderStage {
                            id: stage
                            objectName: "stage"
                            x: 10
                            // The picture of a very wide screen is less tall.
                            y: 4 + Math.max(0, Math.round((parent.height - 14 - implicitHeight) / 2))
                            width: parent.width - 20
                            setup: win.setup
                            alone: win.filming
                            most: room.picture
                        }
                    }
                    ActionRow {
                        id: microphoneRow
                        objectName: "microphoneRow"
                        readonly property bool missing: win.setup.known === true && win.setup.hasMicrophone !== true
                        readonly property bool offers: win.usesMicrophone
                        enabled: !win.silent
                        opacity: enabled ? 1 : 0.55
                        width: parent.width
                        iconPath: Icons.mic
                        tint: Theme.tintCoral
                        title: qsTr("Microphone")
                        meta: win.silent ? qsTr("Not available") : missing ? qsTr("None connected") : ""
                        activeFocusOnTab: offers
                        onClicked: {
                            if (offers)
                                win.openMenu(microphoneRow, win.microphoneActions)
                            else
                                Recorder.setMicrophone(!win.setup.microphone)
                        }
                        LevelBars {
                            objectName: "levelBars"
                            visible: win.listening
                            anchors.verticalCenter: parent.verticalCenter
                        }
                        Txt {
                            objectName: "microphoneName"
                            visible: win.usesMicrophone && text.length > 0
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.min(implicitWidth, 104)
                            role: "bodySmall"
                            muted: true
                            text: win.setup.microphoneName || ""
                        }
                        Icon {
                            visible: microphoneRow.offers
                            anchors.verticalCenter: parent.verticalCenter
                            width: 14; height: 14
                            path: Icons.chevronDown
                            color: Theme.surfaceContentVariant
                        }
                        Toggle {
                            label: qsTr("Microphone")
                            checked: win.setup.microphone === true && !win.silent
                            onToggled: (on) => Recorder.setMicrophone(on)
                        }
                    }
                    SwitchRow {
                        objectName: "pcSoundRow"
                        enabled: !win.silent
                        opacity: enabled ? 1 : 0.55
                        iconPath: Icons.speaker
                        tint: Theme.tintTeal
                        title: qsTr("PC sound")
                        meta: win.silent ? qsTr("Not available") : ""
                        on: win.setup.pcSound === true && !win.silent
                        onSwitched: (on) => Recorder.setPcSound(on)
                    }
                    SwitchRow {
                        objectName: "pointerRow"
                        visible: room.shows("pointer", room.what)
                        iconPath: Icons.mouse
                        tint: Theme.tintGreen
                        title: qsTr("Pointer")
                        on: win.setup.pointer === true
                        onSwitched: (on) => Recorder.setPointer(on)
                    }
                    SwitchRow {
                        objectName: "clicksRow"
                        visible: room.shows("clicks", room.what)
                        iconPath: Icons.gesture
                        tint: Theme.tintAmber
                        title: qsTr("Show clicks")
                        on: win.setup.clicks === true
                        onSwitched: (on) => Recorder.setClicks(on)
                    }
                    SwitchRow {
                        objectName: "zoomRow"
                        visible: room.shows("zoom", room.what)
                        iconPath: Icons.zoomIn
                        tint: Theme.tintBlue
                        title: qsTr("Auto-zoom")
                        meta: qsTr("Where you click")
                        on: win.setup.autoZoom === true
                        onSwitched: (on) => Recorder.setAutoZoom(on)
                    }
                    SwitchRow {
                        objectName: "quietRow"
                        visible: room.shows("quiet", room.what)
                        iconPath: Icons.bellOff
                        tint: Theme.tintPink
                        title: qsTr("Hide notifications")
                        meta: qsTr("While recording")
                        on: win.setup.quiet === true
                        onSwitched: (on) => Recorder.setQuiet(on)
                    }

                    Item {
                        objectName: "line"
                        width: parent.width
                        height: room.spare + room.line
                        Divider { x: 10; y: room.spare + 6; width: parent.width - 20 }
                    }

                    MenuRow {
                        id: sizeRow
                        objectName: "sizeRow"
                        iconPath: Icons.fullscreen
                        tint: Theme.tintPink
                        title: qsTr("Picture size")
                        meta: win.sizeMeta
                        onClicked: win.openMenu(sizeRow, win.sizeActions)
                    }
                    MenuRow {
                        id: rateRow
                        objectName: "rateRow"
                        visible: room.shows("rate", room.what)
                        iconPath: Icons.video
                        tint: Theme.tintLavender
                        title: qsTr("Smoothness")
                        meta: win.setup.fps > 0 ? qsTr("%1 frames a second").arg(win.setup.fps)
                            : win.setup.automatic && win.wholeScreen ? qsTr("Automatic · %1 a second").arg(win.setup.automatic.fps) : qsTr("Automatic")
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
                        id: formatRow
                        objectName: "formatRow"
                        visible: room.shows("format", room.what)
                        iconPath: Icons.toggles
                        tint: Theme.tintGreen
                        title: qsTr("Format")
                        meta: win.formatNames[win.setup.format] || ""
                        onClicked: win.openMenu(formatRow, win.formatActions)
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
                    NotesRow {
                        objectName: "notesRow"
                        width: parent.width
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
                        Txt {
                            objectName: "trouble"
                            visible: text.length > 0 && !win.saving
                            width: parent.width
                            topPadding: 4
                            horizontalAlignment: Text.AlignHCenter
                            role: "bodySmall"
                            wrapMode: Text.WordWrap
                            elide: Text.ElideNone
                            color: Theme.tintAmber
                            text: Recorder.trouble
                        }
                    }
                    Row {
                        width: parent.width
                        spacing: 8
                        Button {
                            id: resumeButton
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
                        visible: Recorder.camera.length > 0
                        width: parent.width
                        enabled: win.paused
                        spacing: 6
                        RecorderStage {
                            objectName: "pausedStage"
                            width: parent.width
                            setup: win.setup
                            shown: Recorder.camera
                        }
                        Segmented {
                            objectName: "shown"
                            anchors.horizontalCenter: parent.horizontalCenter
                            options: [
                                { value: "bubble", label: qsTr("In a corner") }, { value: "whole", label: qsTr("Only the camera") },
                                { value: "nothing", label: qsTr("Hidden") }
                            ]
                            value: Recorder.camera
                            onPicked: (shown) => Recorder.showCamera(shown)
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
                            objectName: "draw"
                            visible: Recorder.canDraw
                            width: parent.width
                            iconPath: Icons.edit
                            tint: Theme.tintLavender
                            title: qsTr("Draw on the screen")
                            meta: qsTr("Escape ends drawing")
                            onClicked: Recorder.draw(true)
                        }
                        NotesRow {
                            objectName: "notesWhilePaused"
                            width: parent.width
                        }
                        SwitchRow {
                            objectName: "barRow"
                            iconPath: Icons.toggles
                            tint: Theme.tintLavender
                            title: qsTr("Floating controls")
                            meta: qsTr("Never in the video")
                            on: Recorder.barWanted
                            onSwitched: (on) => Recorder.setBar(on)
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
                            objectName: "savedMeta"
                            text: win.zooming ? qsTr("Zooming in where you clicked… %1%").arg(win.ended.zooming)
                                : qsTr("%1 · %2 · saved in Videos").arg(win.time(win.ended.seconds || 0))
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
                            id: playButton
                            objectName: "play"
                            width: (parent.width - parent.spacing) / 2
                            focus: true
                            iconPath: Icons.play
                            // What's in Videos until then has no zooms yet.
                            enabled: !win.zooming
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
                        objectName: "cutSaved"
                        width: parent.width
                        variant: "tonal"
                        iconPath: Icons.scissors
                        text: qsTr("Trim")
                        onClicked: {
                            Recorder.cutSaved()
                            win.close()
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

            TouchpadGlide { view: list }
        }
    }

    PopupMenu {
        id: menu
        objectName: "menu"
        panelWidth: 332
        topInset: titleBar.height
    }

    // How loud the microphone is.
    component LevelBars: Row {
        id: bars
        property real level: 0
        readonly property int count: 6
        spacing: 2
        rightPadding: 4
        Accessible.ignored: true
        Timer {
            interval: 80
            repeat: true
            running: bars.visible
            // It rises at once and falls gently.
            onTriggered: bars.level = Math.max(Recorder.loudness(), bars.level - 0.12)
            onRunningChanged: if (!running) bars.level = 0
        }
        Repeater {
            model: bars.count
            Rectangle {
                required property int index
                width: 3; height: 10
                radius: 1.5
                color: bars.level * bars.count > index + 0.5 ? Theme.tintGreen : Theme.line
            }
        }
    }

    component NotesRow: ActionRow {
        iconPath: Icons.text
        tint: Theme.tintLavender
        title: qsTr("Speaker notes")
        activeFocusOnTab: false
        onClicked: Recorder.notesOpen = !Recorder.notesOpen
        Toggle {
            label: qsTr("Speaker notes")
            checked: Recorder.notesOpen
            onToggled: Recorder.notesOpen = !Recorder.notesOpen
        }
    }
    component SwitchRow: ActionRow {
        id: switchRow
        property bool on: false
        signal switched(bool on)
        width: parent ? parent.width : 0
        activeFocusOnTab: false
        onClicked: switched(!on)
        Toggle {
            label: switchRow.title
            checked: switchRow.on
            onToggled: (on) => switchRow.switched(on)
        }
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
