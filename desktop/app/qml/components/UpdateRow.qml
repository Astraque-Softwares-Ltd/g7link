// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The quiet row at the bottom of the sidebar that says there's an update,
// how far it is, and that it's installed. A click opens its dialog
// (UpdateSheet); nothing shows when there's nothing to say.
Item {
    id: update

    // Only the glyph: the sidebar has no room for words.
    property bool iconsOnly: false
    signal clicked

    readonly property var offer: update.read(AppController.updateDetails)
    readonly property var installed: update.read(AppController.updated)
    // "loading", "found", "done", or "" for nothing.
    readonly property string step: AppController.updateBusy && AppController.updateStatus.length > 0 ? "loading"
        : update.offer.title ? "found" : update.installed.version ? "done" : ""
    readonly property string percent: AppController.updateProgress >= 0
        ? qsTr("%1%").arg(Math.round(AppController.updateProgress * 100)) : ""

    function read(json) {
        try {
            return JSON.parse(json || "{}") || ({})
        } catch (e) {
            return ({})
        }
    }

    visible: step.length > 0
    implicitHeight: row.implicitHeight

    ActionRow {
        id: row
        width: parent.width
        iconPath: update.step === "done" ? Icons.check : Icons.download
        tint: update.step === "done" ? Theme.tintGreen : Theme.accent
        title: update.iconsOnly ? "" : update.step === "loading" ? qsTr("Updating")
            : update.step === "done" ? qsTr("Updated") : qsTr("Update")
        meta: update.iconsOnly ? "" : update.step === "loading" ? update.percent
            : update.step === "done" ? update.installed.version : update.offer.short || ""
        accessibleName: update.step === "loading" ? qsTr("Updating %1").arg(update.percent).trim()
            : update.step === "done" ? qsTr("Updated to %1").arg(update.installed.version)
            : qsTr("Update to %1").arg(update.offer.title || "")
        onClicked: update.clicked()
    }
    // Only the glyph: a dot says it's waiting for you.
    Rectangle {
        objectName: "dot"
        visible: update.iconsOnly && update.step === "found"
        x: Theme.rowPadding + 14
        y: Math.round(update.height / 2) - 10
        width: 6
        height: 6
        radius: 3
        color: Theme.accent
    }
    Rectangle {
        visible: update.step === "loading"
        x: Theme.rowPadding
        y: update.height - 2
        width: update.width - 2 * x
        height: 2
        radius: 1
        color: Theme.selection
        Rectangle {
            objectName: "bar"
            width: parent.width * Math.max(0, Math.min(1, AppController.updateProgress))
            height: parent.height
            radius: 1
            color: Theme.accent
        }
    }
}
