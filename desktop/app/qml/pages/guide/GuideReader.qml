// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Layouts
import app.g7link

// The handbook reader: a chapter at a time, with tabs for the others.
Sheet {
    id: readerSheet

    required property var guideChapters
    required property string activeDocKey

    signal docRequested(string key)

    cardWidth: 640
    // Not a binding: dismissing sets `opened`, which would break it, and
    // the next guide wouldn't open.
    Connections {
        target: AppController
        function onGuideDocOpenChanged() {
            if (AppController.guideDocOpen)
                readerSheet.open()
            else
                readerSheet.close()
        }
    }
    onOpenedChanged: {
        if (!opened && AppController.guideDocOpen)
            AppController.closeGuideDoc()
    }

    ColumnLayout {
        width: parent.width
        spacing: 14

        RowLayout {
            Layout.fillWidth: true
            spacing: 12

            Icon {
                path: Icons.book
                width: 20
                height: 20
                color: Theme.tintBlue
            }

            Txt {
                Layout.fillWidth: true
                text: AppController.guideDocTitle
                role: "headline"
                wrapMode: Text.WordWrap
            }

            IconButton {
                iconPath: Icons.close
                label: qsTr("Close guide")
                onClicked: AppController.closeGuideDoc()
            }
        }

        // Topic tabs inside reader sheet
        Flow {
            Layout.fillWidth: true
            spacing: 6

            Repeater {
                model: readerSheet.guideChapters
                delegate: TextAction {
                    required property var modelData
                    selected: readerSheet.activeDocKey === modelData.key
                    text: modelData.label
                    Accessible.name: qsTr("Read %1").arg(modelData.label)
                    onClicked: readerSheet.docRequested(modelData.key)
                }
            }
        }

        Divider { Layout.fillWidth: true }

        Flickable {
            id: docFlick
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(380, docBodyText.implicitHeight + 16)
            contentWidth: width
            contentHeight: docBodyText.implicitHeight + 8
            clip: true
            boundsBehavior: Flickable.StopAtBounds

            Txt {
                id: docBodyText
                width: parent.width
                text: AppController.guideDocBody
                role: "body"
                muted: true
                wrapMode: Text.WordWrap
            }

            TouchpadGlide { view: docFlick }
        }

        RowLayout {
            Layout.fillWidth: true
            Item { Layout.fillWidth: true }
            Button {
                text: qsTr("Close")
                variant: "tonal"
                size: "sm"
                onClicked: AppController.closeGuideDoc()
            }
        }
    }
}
