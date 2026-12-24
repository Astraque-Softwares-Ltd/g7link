// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The saved Wi-Fi network this PC joins after the phone turns its hotspot on.
Sheet {
    id: hotspotSheet
    property string deviceId
    property var row: null
    property var networks: []
    cardWidth: 420
    Column {
        width: parent.width
        spacing: 12
        Txt { width: parent.width; text: qsTr("Phone's hotspot network"); role: "headline"; wrapMode: Text.WordWrap }
        Txt {
            width: parent.width
            wrapMode: Text.WordWrap
            role: "body"
            muted: true
            text: (hotspotSheet.networks.length > 0
                    ? qsTr("Wi-Fi networks this PC has joined before. Your system keeps their passwords; G7 Link never sees them.")
                    : qsTr("This PC hasn't saved any Wi-Fi networks yet. Join the phone's hotspot once from your system Wi-Fi list first."))
        }
        // A PC can have saved dozens of networks: the list scrolls.
        ListView {
            id: networkList
            width: parent.width
            height: Math.min(contentHeight, 320)
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            spacing: 4
            model: hotspotSheet.networks
            delegate: Button {
                required property var modelData
                width: ListView.view.width
                readonly property bool chosen: hotspotSheet.row !== null && hotspotSheet.row.network === modelData
                variant: chosen ? "tonal" : "text"
                iconPath: chosen ? Icons.check : Icons.wifi
                text: modelData
                onClicked: {
                    AppController.setHotspotNetwork(hotspotSheet.deviceId, modelData)
                    if (hotspotSheet.row !== null)
                        hotspotSheet.row.network = modelData
                    hotspotSheet.close()
                }
            }

            TouchpadGlide { view: networkList }
        }
        Row {
            anchors.right: parent.right
            spacing: 10
            Button {
                variant: "text"
                text: qsTr("Don't join")
                visible: hotspotSheet.row !== null && hotspotSheet.row.network.length > 0
                onClicked: {
                    AppController.setHotspotNetwork(hotspotSheet.deviceId, "")
                    if (hotspotSheet.row !== null)
                        hotspotSheet.row.network = ""
                    hotspotSheet.close()
                }
            }
            Button { variant: "text"; text: qsTr("Close"); onClicked: hotspotSheet.close() }
        }
    }
}
