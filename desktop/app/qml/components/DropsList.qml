// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// The last times a device was offline, newest first: why, when, and for how
// long. `drops` is AppController.doctorDrops, read.
Column {
    id: list
    property var drops: []

    function lengthText(seconds) {
        const minutes = Math.floor(seconds / 60)
        const hours = Math.floor(minutes / 60)
        if (minutes < 1)
            return qsTr("%1 s").arg(Math.max(0, Math.round(seconds)))
        if (hours < 1)
            return qsTr("%1 min").arg(minutes)
        if (hours < 24)
            return qsTr("%1 h %2 min").arg(hours).arg(minutes % 60)
        return qsTr("%1 d %2 h").arg(Math.floor(hours / 24)).arg(hours % 24)
    }

    SectionLabel {
        width: parent.width
        text: qsTr("Recent drops")
    }
    Txt {
        x: Theme.rowPadding
        width: parent.width - 2 * x
        visible: list.drops.length === 0
        text: qsTr("No drops in the last 30 days.")
        role: "bodySmall"
        muted: true
        wrapMode: Text.WordWrap
    }
    Repeater {
        model: list.drops
        delegate: Column {
            id: row
            required property var modelData
            x: Theme.rowPadding
            width: list.width - 2 * x
            topPadding: 6
            bottomPadding: 6
            spacing: 3

            Txt {
                width: parent.width
                text: row.modelData.label
                role: "body"
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Txt {
                width: parent.width
                role: "bodySmall"
                muted: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
                text: [DeviceList.count > 1 ? row.modelData.device : "",
                       new Date(row.modelData.started * 1000).toLocaleString(Qt.locale(), Locale.ShortFormat),
                       row.modelData.ended > 0
                       ? list.lengthText(row.modelData.ended - row.modelData.started)
                       : qsTr("still offline")].filter(part => part.length > 0).join(" · ")
            }
        }
    }
}
