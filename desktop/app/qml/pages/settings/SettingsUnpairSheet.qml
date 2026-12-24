// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Asks before a phone and this PC forget each other.
Sheet {
    id: unpairSheet
    property string deviceId
    property string deviceName
    cardWidth: 400
    Column {
        width: parent.width
        spacing: 16
        Txt { width: parent.width; text: qsTr("Unpair %1?").arg(unpairSheet.deviceName); role: "headline"; wrapMode: Text.WordWrap }
        Txt {
            width: parent.width
            wrapMode: Text.WordWrap
            role: "body"
            muted: true
            text: qsTr("Both devices forget each other. You can pair them again any time.")
        }
        Row {
            anchors.right: parent.right
            spacing: 10
            Button { variant: "text"; text: qsTr("Cancel"); onClicked: unpairSheet.close() }
            Button {
                text: qsTr("Unpair")
                onClicked: {
                    AppController.unpair(unpairSheet.deviceId)
                    unpairSheet.close()
                }
            }
        }
    }
}
