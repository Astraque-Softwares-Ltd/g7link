// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Which rows the recorder has for a screen, a window, an area and the camera,
// and how tall that makes it. It's as tall for one as for the others, so that
// the window doesn't change its size with them: no desktop does that without a
// jump. What a shorter one doesn't need is left free above the line, and the
// picture of the camera makes do with a little less.
QtObject {
    id: room

    // `Recorder.setup`, taken apart.
    required property var setup
    required property bool hasCamera
    // More than this doesn't fit on the screen.
    required property int limit

    readonly property string what: setup.what || ""
    // How tall the camera's picture can be, and what's around it.
    readonly property int most: 176
    readonly property int least: 148
    readonly property int around: 52
    // The choice at the top, and the line.
    readonly property int choice: 38
    readonly property int line: 13

    readonly property int tallest: Math.max(...(setup.can || []).map((what) => needs(what, least)), needs(what, least))
    readonly property int picture: what !== "camera" ? most
        : Math.max(least, Math.min(most, tallest - needs("camera", 0)))
    readonly property int free: Math.max(0, Math.min(tallest, limit) - needs(what, picture))
    // More than three rows would be a hole rather than room.
    readonly property int spare: free > 3 * Theme.rowHeight ? 0 : free
    readonly property int tall: needs(what, picture) + spare

    function shows(row, what) {
        switch (row) {
        // Which window is asked each time.
        case "screen": return what === "window" || (setup.asks === true && what !== "camera")
        case "area": return what === "area"
        case "stage": return hasCamera && (what === "camera" || setup.camera === true)
        // A camera sends what it sends.
        case "pointer": case "rate": return what !== "camera"
        case "clicks": return setup.pointer === true && (setup.canClick || []).includes(what)
        case "zoom": return setup.pointer === true && setup.canZoom === true && what !== "camera"
        // A window or a camera has none of them in front.
        case "quiet": return setup.canQuiet === true && (what === "screen" || what === "area")
        // Without a graphics card for the other one there's no choice.
        case "format": return setup.hasHevc === true
        case "what": return (setup.can || []).length > 1
        }
        return true
    }
    // How tall it is with a picture this tall. For all but the camera alone
    // the picture is as tall as it can be.
    function needs(what, picture) {
        const rows = ["screen", "area", "camera", "microphone", "pcSound", "pointer", "clicks", "zoom", "quiet",
                      "size", "rate", "level", "format", "countdown", "notes"].filter((row) => shows(row, what)).length
        return (shows("what", what) ? choice : 0) + line + rows * Theme.rowHeight
            + (shows("stage", what) ? around + (what === "camera" ? picture : most) : 0)
    }
}
