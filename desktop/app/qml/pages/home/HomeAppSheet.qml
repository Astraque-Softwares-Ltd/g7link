// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// What one app's notifications do on this PC.
Sheet {
    id: appSheet
    property string app
    property string appName
    property string rule: "show"
    cardWidth: 420
    function openFor(app, name) {
        appSheet.app = app
        appSheet.appName = name
        appSheet.rule = NotificationList.appRule(app)
        open()
    }
    Column {
        width: parent.width
        spacing: 16
        Txt { width: parent.width; text: qsTr("%1 notifications").arg(appSheet.appName); role: "headline"; wrapMode: Text.WordWrap }
        Segmented {
            options: [
                { value: "show", label: qsTr("Show") },
                { value: "quiet", label: qsTr("No pop-ups") },
                { value: "hidden", label: qsTr("Hide") }
            ]
            value: appSheet.rule
            onPicked: (value) => {
                appSheet.rule = value
                NotificationList.setAppRule(appSheet.app, value)
            }
        }
        Txt {
            width: parent.width
            wrapMode: Text.WordWrap
            role: "body"
            muted: true
            text: appSheet.rule === "hidden"
                  ? qsTr("Hidden on this PC.")
                  : appSheet.rule === "quiet"
                    ? qsTr("Shown in feed without pop-ups.")
                    : qsTr("Shown in feed and as desktop pop-ups.")
        }
        Row {
            anchors.right: parent.right
            Button { text: qsTr("Done"); onClicked: appSheet.close() }
        }
    }
}
