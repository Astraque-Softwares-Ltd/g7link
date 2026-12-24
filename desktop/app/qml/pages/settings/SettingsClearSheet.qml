// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Asks before clearing one kind of history: it can't be brought back.
Sheet {
    id: clearOneSheet
    cardWidth: 420
    property string title: ""
    property string detail: ""
    property var action: null
    function ask(title, detail, action) {
        clearOneSheet.title = title
        clearOneSheet.detail = detail
        clearOneSheet.action = action
        open()
    }
    Column {
        width: parent.width
        spacing: 16
        Txt {
            width: parent.width
            text: clearOneSheet.title
            role: "headline"
            wrapMode: Text.WordWrap
        }
        Txt {
            width: parent.width
            wrapMode: Text.WordWrap
            role: "body"
            muted: true
            text: clearOneSheet.detail
        }
        Row {
            anchors.right: parent.right
            spacing: 10
            Button { variant: "text"; text: qsTr("Cancel"); onClicked: clearOneSheet.close() }
            Button {
                iconPath: Icons.trash
                text: qsTr("Clear")
                onClicked: {
                    if (clearOneSheet.action)
                        clearOneSheet.action()
                    clearOneSheet.close()
                }
            }
        }
    }
}
