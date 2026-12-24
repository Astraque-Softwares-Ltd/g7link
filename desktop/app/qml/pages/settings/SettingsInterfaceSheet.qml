// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The network interface G7 Link uses: the system's choice, or one picked here.
Sheet {
    id: networkInterfaceSheet
    property var options: []
    property bool failed: false
    signal relaysRequested()
    cardWidth: 420

    function openWithChoices() {
        try { options = JSON.parse(AppController.networkInterfaces()) } catch (e) { options = [] }
        failed = false
        open()
    }
    function choose(name) {
        if (name === Preferences.networkInterface) {
            close()
            return
        }
        const result = AppController.selectRelayInterface(name)
        if (result === "failed") {
            failed = true
            return
        }
        Preferences.networkInterface = name
        close()
        if (result === "applied")
            networkInterfaceSheet.relaysRequested()
    }

    Column {
        width: parent.width
        spacing: 12
        Txt { width: parent.width; text: qsTr("Network interface"); role: "headline"; wrapMode: Text.WordWrap }
        Txt {
            width: parent.width
            wrapMode: Text.WordWrap
            role: "body"
            muted: true
            text: qsTr("Relays switch right away if G7 Link started with one picked. Local connections switch after a restart.")
        }
        Repeater {
            model: [{ name: "", direct: false }].concat(networkInterfaceSheet.options)
            delegate: Button {
                required property var modelData
                width: parent.width
                variant: modelData.name === Preferences.networkInterface ? "tonal" : "text"
                iconPath: modelData.name === Preferences.networkInterface ? Icons.check : ""
                text: modelData.name.length === 0 ? qsTr("System default")
                    : modelData.direct ? qsTr("%1 · Direct, past any VPN").arg(modelData.name)
                    : modelData.name
                onClicked: networkInterfaceSheet.choose(modelData.name)
            }
        }
        Txt {
            width: parent.width
            visible: networkInterfaceSheet.failed
            wrapMode: Text.WordWrap
            role: "bodySmall"
            color: Theme.error
            text: qsTr("Couldn't use this interface.")
        }
        Row {
            anchors.right: parent.right
            Button { variant: "text"; text: qsTr("Close"); onClicked: networkInterfaceSheet.close() }
        }
    }
}
