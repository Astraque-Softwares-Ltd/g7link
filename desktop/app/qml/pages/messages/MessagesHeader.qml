// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Above the messages: who the conversation is with and what it can do, or
// who a new message goes to.
Item {
    id: chatHeader

    required property var openThread
    required property bool openCleared
    required property bool composing
    required property bool canCallThread
    required property var contacts
    required property MessagesHues hues
    property alias recipient: toField.text

    signal keptToggled()
    signal closeRequested()
    // On to the message itself.
    signal textFocusRequested()

    // Contacts matching the "To" field when starting a new message.
    readonly property string recipientQuery: toField.text.trim().toLocaleLowerCase()
    readonly property var recipientMatches: {
        if (!composing || recipientQuery.length === 0) return []
        const out = []
        for (let i = 0; i < contacts.length && out.length < 6; i++) {
            const c = contacts[i]
            const nums = c.numbers || []
            for (let j = 0; j < nums.length && out.length < 6; j++) {
                const num = nums[j].number || ""
                const label = nums[j].label || ""
                // Don't show a suggestion if its number is already selected verbatim.
                if (num === toField.text.trim()) continue
                if ((c.name + " " + num + " " + label).toLocaleLowerCase().indexOf(recipientQuery) >= 0) {
                    out.push({
                        name: c.name,
                        number: num,
                        label: label,
                        photo: c.photo || ""
                    })
                }
            }
        }
        return out
    }

    function focusRecipient() { toField.forceActiveFocus() }

    // Who: an avatar, the name and, under it, the number and the app.
    Item {
        id: headerFace
        x: 16
        anchors.verticalCenter: parent.verticalCenter
        width: 28; height: 28
        visible: !chatHeader.composing
        RoundedImage {
            anchors.fill: parent
            radius: width / 2
            visible: !!chatHeader.openThread && (chatHeader.openThread.photo || "").length > 0 && status === Image.Ready
            source: chatHeader.openThread ? chatHeader.openThread.photo || "" : ""
            sourceSize: Qt.size(56, 56)
            fillMode: Image.PreserveAspectCrop
        }
        Avatar {
            anchors.fill: parent
            visible: !chatHeader.openThread || (chatHeader.openThread.photo || "").length === 0
            readonly property string title: chatHeader.openThread ? chatHeader.openThread.title : ""
            readonly property bool named: !/^[\d+(#*]/.test(title)
            name: chatHeader.openThread && !chatHeader.openThread.group && named ? title : ""
            iconPath: chatHeader.openThread && chatHeader.openThread.group ? Icons.messages : named ? "" : Icons.person
            hue: named && chatHeader.openThread && !chatHeader.openThread.group ? chatHeader.hues.hueOf(title) : -1
        }
    }
    Column {
        anchors.left: headerFace.right
        anchors.leftMargin: 10
        anchors.right: headerActions.left
        anchors.rightMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        visible: !chatHeader.composing
        Txt {
            width: parent.width
            text: chatHeader.openThread ? chatHeader.openThread.title : ""
            weight: 500
        }
        Txt {
            width: parent.width
            role: "bodySmall"
            muted: true
            text: {
                const t = chatHeader.openThread
                if (!t)
                    return ""
                if (!t.isChat)
                    return t.title !== t.addresses && t.addresses.length > 0 ? t.addresses + " · SMS" : "SMS"
                const name = t.appName || Messages.currentAppName
                const app = t.group ? qsTr("%1 group").arg(name) : name
                if (t.cleared)
                    return qsTr("%1 · cleared on the phone at %2").arg(app)
                        .arg(new Date(t.retiredMs).toLocaleTimeString(Qt.locale(), Locale.ShortFormat))
                if (!t.live)
                    return qsTr("%1 · not on the phone now").arg(app)
                return t.newCount > 0 ? qsTr("%1 · on your phone now · %n new", "", t.newCount).arg(app)
                    : qsTr("%1 · on your phone now").arg(app)
            }
        }
    }
    Row {
        id: headerActions
        anchors.right: parent.right
        anchors.rightMargin: 12
        anchors.verticalCenter: parent.verticalCenter
        visible: !chatHeader.composing
        spacing: 2
        IconButton {
            visible: chatHeader.canCallThread
            enabled: !PhoneCall.dialing
            iconPath: Icons.call
            iconColor: Theme.tintTeal
            label: chatHeader.openThread ? qsTr("Call %1").arg(chatHeader.openThread.title) : qsTr("Call")
            onClicked: if (chatHeader.openThread) PhoneCall.dial(chatHeader.openThread.addresses)
        }
        // Cleared on the phone, it's kept from the line above the box instead.
        IconButton {
            visible: !!chatHeader.openThread && !!chatHeader.openThread.isChat && !chatHeader.openCleared
            checked: !!chatHeader.openThread && !!chatHeader.openThread.kept
            iconPath: Icons.pin
            label: qsTr("Keep this chat on the PC")
            onClicked: chatHeader.keptToggled()
        }
        IconButton {
            visible: !!chatHeader.openThread && !!chatHeader.openThread.isChat
            enabled: !!chatHeader.openThread && !!chatHeader.openThread.canRemove
            iconPath: Icons.trash
            iconColor: Theme.tintRed
            label: qsTr("Remove conversation")
            onClicked: if (chatHeader.openThread) Messages.deleteChatThread(chatHeader.openThread.id)
        }
        IconButton {
            iconPath: Icons.close
            label: qsTr("Close conversation (Esc)")
            onClicked: chatHeader.closeRequested()
        }
    }
    // A new message: who to.
    Item {
        anchors.left: parent.left
        anchors.leftMargin: 16
        anchors.right: parent.right
        anchors.rightMargin: 12
        anchors.verticalCenter: parent.verticalCenter
        height: 32
        visible: chatHeader.composing
        Txt {
            id: toLabel
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("To")
            muted: true
        }
        Rectangle {
            anchors.left: toLabel.right
            anchors.leftMargin: 10
            anchors.right: cancelNew.left
            anchors.rightMargin: 8
            height: parent.height
            radius: Theme.rowRadius
            color: Theme.raised
            border.width: toField.activeFocus ? 1 : 0
            border.color: Theme.focusRing
            TextInput {
                id: toField
                anchors.left: parent.left
                anchors.leftMargin: 10
                anchors.right: parent.right
                anchors.rightMargin: 10
                anchors.verticalCenter: parent.verticalCenter
                font.family: Theme.fontUi
                font.pixelSize: Theme.typography.body.size
                color: Theme.surfaceContent
                selectionColor: Theme.selection
                selectedTextColor: Theme.surfaceContent
                clip: true
                Accessible.name: qsTr("Name or phone number")
                Keys.onReturnPressed: {
                    if (chatHeader.recipientMatches.length > 0 && !/\d/.test(toField.text)) {
                        toField.text = chatHeader.recipientMatches[0].number
                    }
                    chatHeader.textFocusRequested()
                }
                Txt {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: toField.text.length === 0
                    muted: true
                    text: qsTr("Name or phone number")
                }
            }
        }
        IconButton {
            id: cancelNew
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            iconPath: Icons.close
            label: qsTr("Cancel (Esc)")
            onClicked: chatHeader.closeRequested()
        }
    }
    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        height: 1
        color: Theme.line
    }
}
