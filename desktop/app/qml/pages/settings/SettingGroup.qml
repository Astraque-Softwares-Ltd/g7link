// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Rows that belong together, under an optional section label.
Column {
    property string title
    width: parent ? parent.width : 0
    SectionLabel {
        visible: text.length > 0
        width: parent.width
        text: parent.title
    }
}
