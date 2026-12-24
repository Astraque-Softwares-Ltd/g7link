// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// What was copied and shared between the PC and the phones lately.
Sheet {
    id: clipboardSheet
    required property real pageHeight
    required property string currentDeviceId
    required property HomeText words
    cardWidth: 560
    function openFresh() {
        clipboardSearch.text = ""
        clipboardSheet.open()
    }
    readonly property var items: {
        if (!clipboardSheet.opened)
            return []
        try {
            return JSON.parse(AppController.clipboardHistory)
        } catch (e) {
            return []
        }
    }
    Column {
        width: parent.width
        spacing: 12
        Item {
            width: parent.width
            height: Math.max(clipboardTitle.height, clearClipboard.height)
            Txt { id: clipboardTitle; anchors.verticalCenter: parent.verticalCenter; text: qsTr("Clipboard history"); role: "headline" }
            Button {
                id: clearClipboard
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                visible: clipboardSheet.items.length > 0
                variant: "text"
                size: "sm"
                text: qsTr("Clear history")
                onClicked: AppController.clearClipboardHistory()
            }
        }
        Txt {
            width: parent.width
            wrapMode: Text.WordWrap
            role: "bodySmall"
            muted: true
            text: clipboardSheet.items.length > 0
                  ? qsTr("Last 50 shared clips.")
                  : qsTr("No shared clips yet.")
        }
        Rectangle {
            width: parent.width
            height: 40
            visible: clipboardSheet.items.length > 0
            radius: Theme.radiusMd
            color: Theme.raised
            border.width: clipboardSearch.activeFocus ? 2 : 1
            border.color: clipboardSearch.activeFocus ? Theme.focusRing : Theme.outlineVariant
            Icon {
                id: clipSearchIcon
                anchors.left: parent.left
                anchors.leftMargin: 14
                anchors.verticalCenter: parent.verticalCenter
                width: 18; height: 18
                path: Icons.search
                color: Theme.surfaceContentVariant
            }
            TextInput {
                id: clipboardSearch
                readonly property string query: text.trim().toLocaleLowerCase()
                function matches(fields) {
                    return query.length === 0 || fields.join(" ").toLocaleLowerCase().indexOf(query) >= 0
                }
                anchors.left: clipSearchIcon.right
                anchors.leftMargin: 10
                anchors.right: parent.right
                anchors.rightMargin: 16
                anchors.verticalCenter: parent.verticalCenter
                font.family: Theme.fontUi
                font.pixelSize: 14
                color: Theme.surfaceContent
                selectionColor: Theme.primaryContainer
                selectedTextColor: Theme.primaryContainerContent
                clip: true
                Keys.onEscapePressed: (event) => {
                    event.accepted = text.length > 0
                    text = ""
                }
                Accessible.name: qsTr("Search clipboard history")
                Txt {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: clipboardSearch.text.length === 0
                    role: "body"
                    muted: true
                    text: qsTr("Search clipboard history")
                }
            }
        }
        Flickable {
            id: clipboardFlick
            width: parent.width
            height: Math.min(clipboardColumn.height, clipboardSheet.pageHeight - 260)
            contentHeight: clipboardColumn.height
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            Column {
                id: clipboardColumn
                width: parent.width
                Repeater {
                    model: clipboardSheet.items
                    delegate: Item {
                        id: clipRow
                        required property var modelData
                        required property int index
                        readonly property string sourceLabel: modelData.incoming
                            ? (modelData.deviceName ? qsTr("From %1").arg(modelData.deviceName) : qsTr("From phone"))
                            : (modelData.deviceName ? qsTr("Sent to %1").arg(modelData.deviceName) : qsTr("From this PC"))
                        readonly property string timeLabel: clipboardSheet.words.relativeTime(modelData.timestamp || 0)
                        width: clipboardColumn.width
                        visible: clipboardSearch.matches([
                            modelData.text || "",
                            sourceLabel,
                            modelData.kind === "image" ? qsTr("Image") : ""
                        ])
                        height: visible ? Math.max(clipIconBox.height, clipContent.height, clipActions.height) + 20 : 0

                        Divider {
                            width: parent.width
                            visible: clipRow.index > 0
                        }

                        Item {
                            id: clipIconBox
                            x: 4; y: 12
                            width: 28; height: 28
                            Icon {
                                anchors.centerIn: parent
                                width: 18; height: 18
                                path: clipRow.modelData.pinned
                                      ? Icons.pin
                                      : (clipRow.modelData.incoming ? Icons.phone : Icons.laptop)
                                color: clipRow.modelData.pinned ? Theme.accent : Theme.surfaceContentVariant
                            }
                        }

                        Column {
                            id: clipContent
                            anchors.left: clipIconBox.right
                            anchors.leftMargin: 12
                            anchors.right: clipActions.left
                            anchors.rightMargin: 8
                            y: 10
                            spacing: 4
                            Txt {
                                width: parent.width
                                role: "caption"
                                muted: true
                                text: [
                                    clipRow.sourceLabel,
                                    clipRow.timeLabel,
                                    clipRow.modelData.pinned ? qsTr("Pinned") : ""
                                ].filter(s => s.length > 0).join(" · ")
                                elide: Text.ElideRight
                            }
                            Txt {
                                width: parent.width
                                visible: clipRow.modelData.kind === "text" && Boolean(clipRow.modelData.text)
                                role: "bodySmall"
                                text: clipRow.modelData.text || ""
                                wrapMode: Text.Wrap
                                maximumLineCount: 3
                                elide: Text.ElideRight
                            }
                            Rectangle {
                                visible: clipRow.modelData.kind === "image"
                                width: Math.min(parent.width, 180)
                                height: 88
                                radius: Theme.radiusSm
                                color: Theme.surfaceContainerLow
                                border.width: 1
                                border.color: Theme.outlineVariant
                                clip: true
                                Image {
                                    anchors.fill: parent
                                    anchors.margins: 4
                                    source: clipRow.modelData.imageDataUrl || ""
                                    fillMode: Image.PreserveAspectFit
                                    asynchronous: true
                                    mipmap: true
                                }
                            }
                        }

                        Row {
                            id: clipActions
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 4
                            IconButton {
                                visible: clipboardSheet.currentDeviceId.length > 0
                                         && clipRow.modelData.kind === "text"
                                         && Boolean(clipRow.modelData.text)
                                         && AppController.isHandoffText(clipRow.modelData.text)
                                iconPath: Icons.globe
                                label: qsTr("Open on phone")
                                onClicked: {
                                    clipboardSheet.close()
                                    AppController.openLinkOnPhone(clipboardSheet.currentDeviceId, clipRow.modelData.text)
                                }
                            }
                            IconButton {
                                visible: clipboardSheet.currentDeviceId.length > 0
                                iconPath: Icons.send
                                label: qsTr("Send to phone")
                                onClicked: {
                                    clipboardSheet.close()
                                    AppController.sendClipboardHistory(clipboardSheet.currentDeviceId, clipRow.modelData.id)
                                }
                            }
                            IconButton {
                                iconPath: Icons.copy
                                label: qsTr("Copy")
                                doneLabel: qsTr("Copied")
                                onClicked: {
                                    AppController.copyClipboardHistory(clipRow.modelData.id)
                                    flashDone()
                                }
                            }
                            IconButton {
                                iconPath: Icons.pin
                                checked: clipRow.modelData.pinned
                                label: clipRow.modelData.pinned ? qsTr("Unpin") : qsTr("Pin")
                                onClicked: AppController.pinClipboardHistory(clipRow.modelData.id, !clipRow.modelData.pinned)
                            }
                            IconButton {
                                iconPath: Icons.trash
                                label: qsTr("Delete")
                                onClicked: AppController.deleteClipboardHistory(clipRow.modelData.id)
                            }
                        }
                    }
                }
            }

            TouchpadGlide { view: clipboardFlick }
        }
        Txt {
            width: parent.width
            visible: clipboardSearch.query.length > 0 && clipboardColumn.height === 0
            horizontalAlignment: Text.AlignHCenter
            role: "body"
            muted: true
            text: qsTr("Nothing matches “%1”.").arg(clipboardSearch.text.trim())
        }
        Row {
            anchors.right: parent.right
            Button { text: qsTr("Done"); onClicked: clipboardSheet.close() }
        }
    }
}
