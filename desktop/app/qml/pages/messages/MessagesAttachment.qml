// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The image or voice note about to go as MMS.
Rectangle {
    id: attachmentBar

    radius: Theme.rowRadius
    color: Theme.raised
    border.width: Messages.attachmentError.length > 0 ? 1 : 0
    border.color: Theme.tintRed

    RoundedImage {
        id: attThumb
        x: 6
        anchors.verticalCenter: parent.verticalCenter
        width: 36; height: 36
        radius: Theme.radiusSm
        visible: Messages.attachmentPreview.length > 0
        source: Messages.attachmentPreview
        sourceSize: Qt.size(72, 72)
        fillMode: Image.PreserveAspectCrop
    }
    Txt {
        id: attName
        anchors.left: attThumb.visible ? attThumb.right : parent.left
        anchors.leftMargin: 10
        anchors.verticalCenter: parent.verticalCenter
        width: Math.min(implicitWidth, (parent.width - x - removeAttBtn.width - 16) / 2)
        text: Messages.attachmentName
    }
    Txt {
        anchors.left: attName.right
        anchors.leftMargin: 10
        anchors.right: removeAttBtn.left
        anchors.rightMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        role: "bodySmall"
        color: Messages.attachmentError.length > 0 ? Theme.tintRed : Theme.surfaceContentVariant
        text: Messages.attachmentError.length > 0
            ? Messages.attachmentError
            : qsTr("%1 · MMS").arg(Messages.attachmentSize)
    }
    IconButton {
        id: removeAttBtn
        anchors.right: parent.right
        anchors.rightMargin: 6
        anchors.verticalCenter: parent.verticalCenter
        iconPath: Icons.close
        label: qsTr("Remove attachment")
        onClicked: Messages.clearAttachment()
    }
}
