// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Which output the phone's microphone plays into.
Sheet {
    id: micOutputSheet
    cardWidth: 440
    Column {
        width: parent.width
        spacing: 12
        Txt { width: parent.width; text: qsTr("Play the phone's microphone into"); role: "headline"; wrapMode: Text.WordWrap }
        Repeater {
            model: { try { return JSON.parse(PhoneMic.outputs) } catch (e) { return [] } }
            delegate: Button {
                required property var modelData
                width: parent.width
                variant: modelData.id === PhoneMic.output ? "tonal" : "text"
                iconPath: modelData.id === PhoneMic.output ? Icons.check : Icons.speaker
                text: modelData.name
                onClicked: {
                    PhoneMic.chooseOutput(modelData.id)
                    micOutputSheet.close()
                }
            }
        }
        Row {
            anchors.right: parent.right
            Button { variant: "text"; text: qsTr("Close"); onClicked: micOutputSheet.close() }
        }
    }
}
