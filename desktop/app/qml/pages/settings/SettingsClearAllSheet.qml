// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Asks before clearing every history and cache on this PC.
Sheet {
    id: clearEverythingSheet
    cardWidth: 420
    Column {
        width: parent.width
        spacing: 16
        Txt {
            width: parent.width
            text: qsTr("Clear all local history & caches?")
            role: "headline"
            wrapMode: Text.WordWrap
        }
        Txt {
            width: parent.width
            wrapMode: Text.WordWrap
            role: "body"
            muted: true
            text: qsTr("Deletes clipboard history, Timeline, notification history, cached messages, photo thumbnails and transfer history on this PC. Paired devices, settings and downloaded files are kept.")
        }
        Row {
            anchors.right: parent.right
            spacing: 10
            Button { variant: "text"; text: qsTr("Cancel"); onClicked: clearEverythingSheet.close() }
            Button {
                iconPath: Icons.trash
                text: qsTr("Clear everything")
                onClicked: {
                    AppController.clearEverything()
                    clearEverythingSheet.close()
                }
            }
        }
    }
}
