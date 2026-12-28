// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The controls at the edge of the screen while something is recorded. They're
// in front of everything, which no window of Qt's can be on all desktops, and
// never in the video: `Recorder` draws what's said here.
QtObject {
    id: bar

    readonly property bool paused: Recorder.phase === "paused"
    // As dark as a video's own, whatever is behind them.
    readonly property var colors: Tokens.data.themes.quiet.variants.dark
    readonly property var tints: Tokens.data.themes.quiet.tints.dark
    // What was clicked once, and is only done with the second click.
    property string sure: ""

    readonly property var buttons: [
        { act: "stop", label: qsTr("Stop and save"), path: Icons.stopSquare, color: tints.red, main: true },
        paused ? { act: "resume", label: qsTr("Resume"), path: Icons.play }
               : { act: "pause", label: qsTr("Pause"), path: Icons.pause },
        { act: "restart", label: sure === "restart" ? qsTr("Click again to start over") : qsTr("Start over"),
          path: Icons.undo, color: sure === "restart" ? tints.amber : undefined },
        { act: "cancel", label: sure === "cancel" ? qsTr("Click again to delete") : qsTr("Delete"),
          path: Icons.trash, color: sure === "cancel" ? tints.red : undefined },
        { act: "draw", label: qsTr("Draw on the screen"), path: Icons.edit, apart: true, there: Recorder.canDraw },
        { act: "mute", label: Recorder.muted ? qsTr("Microphone on") : qsTr("Microphone off"),
          path: Recorder.muted ? Icons.micOff : Icons.mic, color: Recorder.muted ? tints.amber : undefined,
          apart: !Recorder.canDraw, there: Recorder.hears },
        { act: "camera", label: Recorder.camera === "bubble" ? qsTr("Only the camera")
              : Recorder.camera === "whole" ? qsTr("Hide the camera") : qsTr("Show the camera"),
          path: Recorder.camera === "nothing" ? Icons.camera : Icons.person,
          apart: !Recorder.canDraw && !Recorder.hears, there: Recorder.camera.length > 0 },
        { act: "more", label: qsTr("More"), path: Icons.more,
          apart: !Recorder.canDraw && !Recorder.hears && Recorder.camera.length === 0 }
    ].filter((button) => button.there !== false)

    readonly property string spec: JSON.stringify({
        says: time(Recorder.seconds),
        trouble: Recorder.trouble,
        time: hex(Recorder.trouble.length > 0 ? tints.amber : paused ? colors.onSurfaceVariant : colors.onSurface),
        surface: hex(colors.surfaceContainerLow),
        line: hex(colors.outlineVariant),
        text: hex(colors.onSurface),
        font: { family: Theme.fontUi, size: 13, weight: 500 },
        small: { family: Theme.fontUi, size: 13, weight: 400 },
        buttons: buttons.map((button) => ({
            act: button.act, label: button.label, color: hex(button.color || colors.onSurface),
            // G7's own glyph, which is filled, where there's one.
            path: G7Glyphs.byPath[button.path] || button.path, filled: button.path in G7Glyphs.byPath,
            main: button.main === true, apart: button.apart === true
        })),
        wide: Application.screens.reduce((most, screen) => Math.max(most, screen.virtualX + screen.width), 0),
        still: Theme.reduceMotion
    })
    onSpecChanged: Recorder.showBar(spec)
    Component.onDestruction: Recorder.hideBar()

    readonly property Timer unsure: Timer {
        interval: 4000
        onTriggered: bar.sure = ""
    }
    readonly property Connections clicks: Connections {
        target: Recorder
        function onBarClicked(act) { bar.click(act) }
    }

    function hex(color) { return String(Qt.color(color)) }
    function time(seconds) {
        const two = (n) => String(n).padStart(2, "0")
        const minutes = Math.floor(seconds / 60)
        return minutes < 60 ? minutes + ":" + two(seconds % 60)
            : Math.floor(minutes / 60) + ":" + two(minutes % 60) + ":" + two(seconds % 60)
    }
    function click(act) {
        const again = sure === act
        sure = !again && ["restart", "cancel"].includes(act) ? act : ""
        if (sure.length > 0) {
            unsure.restart()
            return
        }
        switch (act) {
        case "stop": return Recorder.stop()
        case "pause": return Recorder.pause()
        case "resume": return Recorder.resume()
        case "restart": return Recorder.restart()
        case "cancel": return Recorder.cancel()
        case "draw": return Recorder.draw(true)
        case "mute": return Recorder.mute(!Recorder.muted)
        case "camera": return Recorder.nextCamera()
        case "more": return Recorder.open()
        }
    }
}
