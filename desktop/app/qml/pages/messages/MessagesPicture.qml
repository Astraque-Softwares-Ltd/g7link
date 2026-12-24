// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Inline lightbox preview for MMS image attachments.
Sheet {
    id: msgImagePreviewSheet
    property string imageUrl: ""
    cardWidth: 680
    function openFor(url) {
        imageUrl = url || ""
        if (imageUrl.length > 0)
            open()
    }
    Column {
        width: parent.width
        spacing: 12
        Item {
            width: parent.width
            height: Math.max(msgPreviewTitle.height, closeMsgPreviewBtn.height)
            Txt {
                id: msgPreviewTitle
                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                weight: 500
                text: qsTr("Image attachment")
            }
            IconButton {
                id: closeMsgPreviewBtn
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                iconPath: Icons.close
                label: qsTr("Close")
                onClicked: msgImagePreviewSheet.close()
            }
        }
        Rectangle {
            width: parent.width
            height: Math.min(480, Math.max(200, msgPreviewImg.status === Image.Ready
                ? width * msgPreviewImg.implicitHeight / Math.max(1, msgPreviewImg.implicitWidth)
                : 320))
            radius: Theme.rowRadius
            color: Theme.raised
            clip: true
            Image {
                id: msgPreviewImg
                anchors.fill: parent
                anchors.margins: 8
                source: msgImagePreviewSheet.imageUrl
                fillMode: Image.PreserveAspectFit
                smooth: true
                mipmap: true
            }
        }
        Row {
            anchors.right: parent.right
            spacing: 8
            Button {
                variant: "outline"
                iconPath: Icons.openExternal
                text: qsTr("Open externally")
                onClicked: Qt.openUrlExternally(msgImagePreviewSheet.imageUrl)
            }
            Button {
                text: qsTr("Done")
                onClicked: msgImagePreviewSheet.close()
            }
        }
    }
}
