// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The Guide's right side: the feature picked, where it is, what it needs,
// Show me and its handbook chapter.
Flickable {
    id: article

    required property GuideCatalog catalog
    required property var selectedFeature
    required property var selectedStatus
    required property bool hasConnectedPhone
    required property string deviceName

    signal showRequested()
    signal docRequested(string key)

    contentHeight: articleCol.height + 44
    boundsBehavior: Flickable.StopAtBounds
    clip: true

    Column {
        id: articleCol
        visible: article.selectedFeature !== null
        x: 28
        y: 22
        width: Math.min(article.width - 56, 720)
        spacing: 16

        Row {
            spacing: 12
            Icon {
                anchors.verticalCenter: parent.verticalCenter
                width: 24; height: 24
                path: article.selectedFeature ? article.selectedFeature.icon : ""
                color: article.selectedFeature ? article.catalog.tintFor(article.selectedFeature) : Theme.surfaceContentVariant
            }
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                text: article.selectedFeature ? article.selectedFeature.name : ""
                role: "headline"
            }
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                visible: article.selectedStatus !== null && article.selectedStatus.visible && article.selectedStatus.label !== ""
                text: article.selectedStatus ? article.selectedStatus.label : ""
                role: "bodySmall"
                color: article.catalog.toneColor(article.selectedStatus ? article.selectedStatus.tone : "")
            }
        }
        Txt {
            width: Math.min(parent.width, 560)
            text: article.selectedFeature ? article.selectedFeature.summary : ""
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Grid {
            width: parent.width
            columns: 2
            columnSpacing: 16
            rowSpacing: 8
            Txt { width: 120; text: qsTr("Open"); muted: true }
            Txt {
                width: parent.width - 136
                text: article.selectedFeature ? article.selectedFeature.whereLabel : ""
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Txt { width: 120; text: qsTr("Needs"); muted: true }
            Txt {
                width: parent.width - 136
                text: article.selectedFeature ? article.selectedFeature.needsLabel : ""
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Txt {
                width: 120
                visible: article.hasConnectedPhone
                text: qsTr("Phone")
                muted: true
            }
            Txt {
                width: parent.width - 136
                visible: article.hasConnectedPhone
                text: article.deviceName
            }
        }
        Row {
            spacing: 8
            Button {
                text: qsTr("Show me")
                onClicked: article.showRequested()
            }
            Button {
                variant: "outline"
                text: qsTr("Learn more")
                iconPath: Icons.book
                onClicked: if (article.selectedFeature) article.docRequested(article.selectedFeature.docKey)
            }
        }
    }

    TouchpadGlide { view: article }
}
