// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The other languages the app speaks, each named in its own.
Sheet {
    id: languageSheet
    required property var languages
    cardWidth: 400
    Column {
        width: parent.width
        spacing: 12
        Txt { width: parent.width; text: qsTr("Language"); role: "headline"; wrapMode: Text.WordWrap }
        Repeater {
            model: languageSheet.languages
            delegate: Button {
                required property var modelData
                width: parent.width
                variant: modelData.code === Preferences.language ? "tonal" : "text"
                iconPath: modelData.code === Preferences.language ? Icons.check : Icons.globe
                text: modelData.name
                onClicked: {
                    Preferences.language = modelData.code
                    languageSheet.close()
                }
            }
        }
        Row {
            anchors.right: parent.right
            Button { variant: "text"; text: qsTr("Close"); onClicked: languageSheet.close() }
        }
    }
}
