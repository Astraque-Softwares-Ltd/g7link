// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Contacts matching what's typed in "To".
Rectangle {
    id: contactSuggestions

    required property var matches
    required property MessagesHues hues

    signal picked(string number)

    height: suggestionColumn.height + 12
    radius: Theme.radiusXl
    color: Theme.surface
    border.width: 1
    border.color: Theme.line

    Column {
        id: suggestionColumn
        x: 6
        y: 6
        width: parent.width - 12
        Repeater {
            model: contactSuggestions.matches
            delegate: ActionRow {
                id: srow
                required property var modelData
                width: suggestionColumn.width
                title: modelData.name
                detail: modelData.label.length > 0 ? modelData.label + " · " + modelData.number : modelData.number
                accessibleName: modelData.name + ", " + modelData.number
                onClicked: {
                    contactSuggestions.picked(modelData.number)
                }
                leading: Item {
                    width: 24; height: 24
                    RoundedImage {
                        anchors.fill: parent
                        radius: width / 2
                        visible: srow.modelData.photo.length > 0 && status === Image.Ready
                        source: srow.modelData.photo
                        sourceSize: Qt.size(48, 48)
                        fillMode: Image.PreserveAspectCrop
                    }
                    Avatar {
                        anchors.fill: parent
                        visible: srow.modelData.photo.length === 0
                        name: srow.modelData.name
                        hue: contactSuggestions.hues.hueOf(srow.modelData.name)
                    }
                }
            }
        }
    }
}
