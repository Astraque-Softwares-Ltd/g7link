// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The list on the left: each paired phone, then the other sections.
Flickable {
    id: sectionList

    required property var categories
    required property string currentSection
    required property int selectedDeviceIndex
    signal devicePicked(int index)
    signal sectionPicked(string id)

    contentHeight: sectionCol.height + 16
    interactive: contentHeight > height
    boundsBehavior: Flickable.StopAtBounds
    clip: true

    Column {
        id: sectionCol
        x: 8
        y: 8
        width: parent.width - 16
        spacing: 2

        Repeater {
            model: DeviceList
            delegate: ActionRow {
                required property int index
                required property string name
                readonly property bool current: sectionList.currentSection === "devices" && sectionList.selectedDeviceIndex === index
                width: sectionCol.width
                title: name
                titleColor: current ? Theme.surfaceContent : Theme.surfaceContentVariant
                selected: current
                onClicked: sectionList.devicePicked(index)
            }
        }
        ActionRow {
            visible: DeviceList.count === 0
            width: sectionCol.width
            title: qsTr("Phone")
            titleColor: sectionList.currentSection === "devices" ? Theme.surfaceContent : Theme.surfaceContentVariant
            selected: sectionList.currentSection === "devices"
            onClicked: sectionList.sectionPicked("devices")
        }
        Repeater {
            model: sectionList.categories
            delegate: ActionRow {
                required property var modelData
                width: sectionCol.width
                title: modelData.title
                titleColor: selected ? Theme.surfaceContent : Theme.surfaceContentVariant
                selected: sectionList.currentSection === modelData.id
                onClicked: sectionList.sectionPicked(modelData.id)
            }
        }
    }

    TouchpadGlide { view: sectionList }
}
