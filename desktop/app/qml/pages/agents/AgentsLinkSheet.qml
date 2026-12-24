// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// A link in what the agent wrote: where it goes, before it opens.
Sheet {
    id: linkSheet
    required property AgentsState view
    cardWidth: 460
    property string key: ""
    property int index: -1
    property var target: ({})
    function ask(key, index) {
        const json = Agents.linkTarget(key, index)
        if (json.length === 0)
            return
        const target = linkSheet.view.parse(json, ({}))
        if (target.shown === true) {
            Agents.openLink(key, index)
            return
        }
        linkSheet.key = key
        linkSheet.index = index
        linkSheet.target = target
        open()
    }
    Column {
        width: parent.width
        spacing: 12
        Txt {
            width: parent.width
            text: qsTr("Open this link?")
            role: "headline"
            wrapMode: Text.WordWrap
        }
        Rectangle {
            width: parent.width
            height: targetText.height + 20
            radius: Theme.radiusSm
            color: Theme.surfaceContainerHigh
            Txt {
                id: targetText
                x: 10
                y: 10
                width: parent.width - 20
                text: linkSheet.target.href || ""
                role: "code"
                wrapMode: Text.WrapAnywhere
                elide: Text.ElideNone
            }
        }
        Txt {
            visible: (linkSheet.target.text || "").length > 0
            width: parent.width
            text: qsTr("Shown as “%1”.").arg(linkSheet.target.text || "")
            role: "bodySmall"
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Row {
            anchors.right: parent.right
            spacing: 10
            Button {
                variant: "text"
                text: qsTr("Cancel")
                onClicked: linkSheet.close()
            }
            Button {
                iconPath: Icons.openExternal
                text: qsTr("Open")
                onClicked: {
                    Agents.openLink(linkSheet.key, linkSheet.index)
                    linkSheet.close()
                }
            }
        }
    }
}
