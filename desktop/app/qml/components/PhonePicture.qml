// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// A phone's screen, or one of its apps, as it shows now: the mouse on it is a
// finger, and what's typed goes to it (`typeKey`), while the PC may use it
// (`canControl`). Without that, a click or the wheel only says `refused`.
VideoView {
    id: video
    // Its window's key (see Mirror.windows).
    property string mirrorKey
    // It shows, so it takes input.
    property bool live: false
    property bool canControl: false
    signal refused(bool clicked)

    stream: mirrorKey
    acceptsText: live && canControl
    // The emoji picker and input methods give finished text here
    // instead of as key presses.
    onTextCommitted: (text) => Mirror.text(video.mirrorKey, text)

    // Where on the phone's screen a point in the item is (0 to 1).
    function at(x, y) {
        const r = pictureRect()
        return { x: (x - r.x) / Math.max(1, r.width), y: (y - r.y) / Math.max(1, r.height),
                 inside: x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height }
    }

    // Sends a key press's text, or its navigation key, to the phone; whether
    // it was one for the phone.
    function typeKey(event) {
        const send = keySend(event)
        if (send)
            send()
        return send !== null
    }

    // What sends a key press to the phone; null when it isn't one for it.
    function keySend(event) {
        if (!live || !canControl)
            return null
        if (Preferences.enterSends && (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)) {
            // A plain Enter presses the app's Send; with a modifier, a new line.
            if (event.modifiers & (Qt.ControlModifier | Qt.ShiftModifier))
                return () => Mirror.text(mirrorKey, "\n")
            return () => Mirror.press(mirrorKey, "send")
        }
        const keys = {}
        keys[Qt.Key_Escape] = "back"
        keys[Qt.Key_Back] = "back"
        keys[Qt.Key_Home] = "home"
        keys[Qt.Key_Return] = "enter"
        keys[Qt.Key_Enter] = "enter"
        keys[Qt.Key_Backspace] = "backspace"
        keys[Qt.Key_Delete] = "delete"
        keys[Qt.Key_Left] = "left"
        keys[Qt.Key_Right] = "right"
        keys[Qt.Key_Up] = "up"
        keys[Qt.Key_Down] = "down"
        keys[Qt.Key_Tab] = "tab"
        // Copy, cut and select all on the phone; what's copied there
        // comes back with the clipboard.
        const edits = {}
        edits[Qt.Key_C] = "copy"
        edits[Qt.Key_X] = "cut"
        edits[Qt.Key_A] = "select_all"
        const ctrlOnly = (event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.ShiftModifier | Qt.MetaModifier))
            === Qt.ControlModifier
        if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_V)
            return () => Mirror.paste(mirrorKey)
        const press = (ctrlOnly ? edits[event.key] : undefined) || keys[event.key]
        if (press !== undefined)
            return () => Mirror.press(mirrorKey, press)
        if (event.text.length > 0 && event.text.charCodeAt(0) >= 32
                && (!(event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier))
                    // AltGr (@ on a French keyboard, say) can arrive as Ctrl+Alt.
                    // A plain letter, digit or space with Ctrl+Alt is a shortcut:
                    // Qt gives Ctrl+Alt+2 the text "2" even without AltGr.
                    || ((event.modifiers & Qt.ControlModifier) && (event.modifiers & Qt.AltModifier)
                        && !/^[A-Za-z0-9 ]$/.test(event.text)))) {
            const text = event.text
            return () => Mirror.text(mirrorKey, text)
        }
        return null
    }

    // The mouse: left is a finger, right is Back, middle is Home.
    MouseArea {
        anchors.fill: parent
        enabled: video.live
        acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
        cursorShape: video.canControl ? Qt.PointingHandCursor : Qt.ArrowCursor
        property bool down: false
        property double lastMove: 0
        onPressed: (mouse) => {
            video.forceActiveFocus()
            if (!video.canControl) {
                video.refused(true)
                return
            }
            const p = video.at(mouse.x, mouse.y)
            if (mouse.button === Qt.RightButton) { Mirror.press(video.mirrorKey, "back"); return }
            if (mouse.button === Qt.MiddleButton) { Mirror.press(video.mirrorKey, "home"); return }
            if (!p.inside) return
            down = true
            Mirror.touch(video.mirrorKey, "down", p.x, p.y)
        }
        onPositionChanged: (mouse) => {
            if (!down || !video.canControl) return
            // About 60 a second is plenty for a finger.
            const now = Date.now()
            if (now - lastMove < 16) return
            lastMove = now
            const p = video.at(mouse.x, mouse.y)
            Mirror.touch(video.mirrorKey, "move", p.x, p.y)
        }
        onReleased: (mouse) => {
            if (!down) return
            down = false
            if (!video.canControl) return
            const p = video.at(mouse.x, mouse.y)
            Mirror.touch(video.mirrorKey, "up", p.x, p.y)
        }
        onWheel: (wheel) => {
            if (!video.canControl) {
                video.refused(false)
                return
            }
            const p = video.at(wheel.x, wheel.y)
            if (p.inside)
                Mirror.scroll(video.mirrorKey, p.x, p.y, -wheel.angleDelta.x / 120, -wheel.angleDelta.y / 120)
        }
    }
}
