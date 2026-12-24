// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// ---- Copy, for one photo ----
// Busy while the photo is on its way to the clipboard (its full size
// comes from the phone first), then "Copied" for a moment. A copy from
// Ctrl C or the Actions list shows here too.
Button {
    id: copyButton
    required property string itemId
    readonly property bool copying: itemId.length > 0 && Photos.copying === itemId
    property bool waiting: false
    property bool copied: false

    variant: "outline"
    size: "sm"
    busy: copying
    iconPath: copied ? Icons.check : ""
    text: copied ? qsTr("Copied") : qsTr("Copy")
    onClicked: Photos.copyItem(itemId)
    onItemIdChanged: {
        waiting = false
        copied = false
    }
    onCopyingChanged: {
        if (copying) {
            waiting = true
            copied = false
        } else if (waiting) {
            waiting = false
            copied = Photos.copied === itemId
            if (copied)
                copiedTimer.restart()
        }
    }

    Timer {
        id: copiedTimer
        interval: 1600
        onTriggered: copyButton.copied = false
    }
}
