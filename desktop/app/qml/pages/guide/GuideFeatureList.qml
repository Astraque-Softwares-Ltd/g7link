// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The Guide's left side: the features by area with how each stands, then
// the handbook's chapters.
Flickable {
    id: listView

    required property GuideCatalog catalog
    // The shown features by area: { label, rows }.
    required property var groups
    required property var selectedFeature
    required property bool hasConnectedPhone

    signal picked(string id)
    signal stepRequested(int delta)
    signal showRequested()
    signal docRequested(string key)
    signal walkthroughRequested()

    function focusList() { list.forceActiveFocus() }

    contentHeight: list.height + 16
    boundsBehavior: Flickable.StopAtBounds
    clip: true

    FocusScope {
        id: list
        x: 8
        y: 8
        width: listView.width - 16
        height: listCol.height
        activeFocusOnTab: true
        Keys.onPressed: (event) => {
            if (event.key === Qt.Key_Down) {
                listView.stepRequested(1)
            } else if (event.key === Qt.Key_Up) {
                listView.stepRequested(-1)
            } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                listView.showRequested()
            } else {
                return
            }
            event.accepted = true
        }

        Column {
            id: listCol
            width: parent.width
            spacing: 2

            Txt {
                visible: !listView.hasConnectedPhone
                x: Theme.rowPadding
                width: parent.width - 2 * Theme.rowPadding
                height: 30
                text: qsTr("Connect a phone to see what's ready")
                role: "bodySmall"
                muted: true
            }
            Repeater {
                model: listView.groups
                delegate: Column {
                    id: group
                    required property var modelData
                    width: listCol.width
                    spacing: 2
                    SectionLabel {
                        width: parent.width
                        text: group.modelData.label
                    }
                    Repeater {
                        model: group.modelData.rows
                        delegate: ActionRow {
                            id: featureRow
                            required property var modelData
                            readonly property var status: listView.catalog.statusForFeature(modelData)
                            width: group.width
                            activeFocusOnTab: false
                            iconPath: modelData.icon
                            tint: listView.catalog.tintFor(modelData)
                            title: modelData.name
                            selected: listView.selectedFeature !== null && listView.selectedFeature.id === modelData.id
                            onClicked: {
                                listView.picked(modelData.id)
                                list.forceActiveFocus()
                            }
                            Txt {
                                visible: featureRow.status.visible && featureRow.status.label !== ""
                                text: featureRow.status.label
                                role: "bodySmall"
                                color: listView.catalog.toneColor(featureRow.status.tone)
                            }
                        }
                    }
                }
            }
            Txt {
                visible: listView.groups.length === 0
                x: Theme.rowPadding
                height: Theme.rowHeight
                text: qsTr("Nothing matches")
                muted: true
            }

            SectionLabel {
                width: parent.width
                text: qsTr("Handbook")
            }
            Repeater {
                model: listView.catalog.guideChapters
                delegate: ActionRow {
                    required property var modelData
                    width: listCol.width
                    activeFocusOnTab: false
                    iconPath: Icons.book
                    tint: Theme.tintBlue
                    title: modelData.label
                    onClicked: listView.docRequested(modelData.key)
                }
            }
            ActionRow {
                width: listCol.width
                activeFocusOnTab: false
                iconPath: Icons.compass
                tint: Theme.tintTeal
                title: qsTr("Setup walkthrough")
                onClicked: listView.walkthroughRequested()
            }
        }
    }

    TouchpadGlide { view: listView }
}
