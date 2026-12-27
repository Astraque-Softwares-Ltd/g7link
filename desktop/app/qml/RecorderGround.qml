// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Where on the desktop what's recorded is (`Recorder.ground`).
QtObject {
    id: ground

    // On the whole desktop; null where the desktop doesn't say.
    readonly property var part: {
        try { return JSON.parse(Recorder.ground) || null } catch (e) { return null }
    }
    readonly property var screen: part ? Qt.application.screens.find((s) => holds(s, part)) || null : null

    // On X11 the desktop is measured in the screen's own pixels.
    function scaleOf(s) { return part && part.pixels === true ? s.devicePixelRatio : 1 }
    function holds(s, part) {
        const scale = part.pixels === true ? s.devicePixelRatio : 1
        const x = part.x + part.width / 2 - s.virtualX, y = part.y + part.height / 2 - s.virtualY
        return x >= 0 && y >= 0 && x < s.width * scale && y < s.height * scale
    }
}
