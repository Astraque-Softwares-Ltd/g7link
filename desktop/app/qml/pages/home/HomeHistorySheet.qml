// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Notifications from the last day that are gone from the phone.
Sheet {
    id: historySheet
    required property real pageHeight
    cardWidth: 560
    function openFresh() {
        historySearch.text = ""
        historySheet.open()
    }
    Column {
        width: parent.width
        spacing: 12
        Item {
            width: parent.width
            height: Math.max(historyTitle.height, clearHistory.height)
            Txt { id: historyTitle; anchors.verticalCenter: parent.verticalCenter; text: qsTr("Notification history"); role: "headline" }
            Button {
                id: clearHistory
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                visible: NotificationHistory.count > 0
                variant: "text"
                size: "sm"
                text: qsTr("Clear history")
                onClicked: NotificationList.clearHistory()
            }
        }
        Txt {
            width: parent.width
            wrapMode: Text.WordWrap
            role: "bodySmall"
            muted: true
            text: NotificationHistory.count > 0
                  ? qsTr("Dismissed notifications from the last 24 hours.")
                  : qsTr("No recent notifications.")
        }
        // Search: by app, title or text, ignoring case.
        Rectangle {
            width: parent.width
            height: 40
            visible: NotificationHistory.count > 0
            radius: Theme.radiusMd
            color: Theme.raised
            border.width: historySearch.activeFocus ? 2 : 1
            border.color: historySearch.activeFocus ? Theme.focusRing : Theme.outlineVariant
            Icon {
                id: searchIcon
                anchors.left: parent.left
                anchors.leftMargin: 14
                anchors.verticalCenter: parent.verticalCenter
                width: 18; height: 18
                path: Icons.search
                color: Theme.surfaceContentVariant
            }
            TextInput {
                id: historySearch
                readonly property string query: text.trim().toLocaleLowerCase()
                function matches(fields) {
                    return query.length === 0 || fields.join(" ").toLocaleLowerCase().indexOf(query) >= 0
                }
                anchors.left: searchIcon.right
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
                    // Clears first; a second Escape closes the sheet.
                    event.accepted = text.length > 0
                    text = ""
                }
                Accessible.name: qsTr("Search notification history")
                Txt {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: historySearch.text.length === 0
                    role: "body"
                    muted: true
                    text: qsTr("Search notification history")
                }
            }
        }
        Flickable {
            id: historyFlick
            width: parent.width
            height: Math.min(historyColumn.height, historySheet.pageHeight - 260)
            contentHeight: historyColumn.height
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            Column {
                id: historyColumn
                width: parent.width
                Repeater {
                    model: historySheet.opened ? NotificationHistory : null
                    delegate: HistoryItem {
                        required property string deviceId
                        required property string app
                        width: historyColumn.width
                        visible: historySearch.matches([appName, title, text, sub])
                        canOpenApp: (AppController.capsRevision >= 0
                            && AppController.featureState(deviceId, "mirroring.app_windows").state === "available")
                            && app.length > 0
                        onOpenAppRequested: {
                            historySheet.close()
                            Mirror.startApp(deviceId, app, appName.length > 0 ? appName : app)
                        }
                    }
                }
            }

            TouchpadGlide { view: historyFlick }
        }
        Txt {
            width: parent.width
            visible: historySearch.query.length > 0 && historyColumn.height === 0
            horizontalAlignment: Text.AlignHCenter
            role: "body"
            muted: true
            text: qsTr("Nothing matches “%1”.").arg(historySearch.text.trim())
        }
        Row {
            anchors.right: parent.right
            Button { text: qsTr("Done"); onClicked: historySheet.close() }
        }
    }
}
