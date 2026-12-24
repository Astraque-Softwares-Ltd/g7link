// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Writing a text or a reply in a chat app.
Item {
    id: composerBar

    required property string deviceName
    required property var openThread
    required property bool openCleared
    required property bool composing
    required property bool ready
    // What's in "To" of a new message.
    required property string recipient
    property alias text: input.text
    property alias isChat: composer.isChat
    property alias groupSms: composer.groupSms
    property alias smsReplyDisabled: composer.smsReplyDisabled
    property alias inputDisabled: composer.inputDisabled
    property alias canSend: composer.canSend
    readonly property bool inputFocused: input.activeFocus

    signal sendRequested()
    signal attachRequested()

    function focusText() { input.forceActiveFocus() }

    // How many texts a message takes (GSM letters: 160 in one, 153 each
    // when split; anything else: 70 and 67).
    function smsCount(text) {
        const gsm = /^[\x0A\x0D\x20-\x7E£¥èéùìòÇØøÅåΔ_ΦΓΛΩΠΨΣΘΞÆæßÉÄÖÑÜ§¿äöñüà€]*$/.test(text)
        const one = gsm ? 160 : 70
        const each = gsm ? 153 : 67
        return text.length <= one ? 1 : Math.ceil(text.length / each)
    }

    height: composer.inputDisabled && !composer.cleared ? noReply.implicitHeight + 28 : composer.height + 24

    Rectangle {
        width: parent.width
        height: 1
        color: Theme.line
    }

    // Nothing to type into where nothing can be sent: say why instead.
    Txt {
        id: noReply
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.leftMargin: 16
        anchors.rightMargin: 16
        anchors.verticalCenter: parent.verticalCenter
        visible: composer.inputDisabled && !composer.cleared
        muted: true
        wrapMode: Text.Wrap
        horizontalAlignment: Text.AlignHCenter
        text: composer.chatReplyDisabled
            ? (!!composerBar.openThread && composerBar.openThread.live && !Messages.online
                ? qsTr("%1 isn't connected").arg(composerBar.deviceName)
                : qsTr("Replies work while the notification is on your phone"))
            : composer.smsReplyDisabled
                ? qsTr("%1 doesn't accept replies").arg(composerBar.openThread.title)
                : qsTr("Group texts can't be sent from the PC yet")
    }

    // Long texts: how many SMS they take.
    Txt {
        anchors.right: parent.right
        anchors.rightMargin: 16
        anchors.bottom: parent.top
        anchors.bottomMargin: 4
        visible: !composer.isChat && input.text.length > 120
        role: "bodySmall"
        muted: true
        text: qsTr("%1 characters · %n text(s)", "", composerBar.smsCount(input.text)).arg(input.text.length)
    }

    // Texts to a short code ("22141") can cost money.
    Txt {
        anchors.left: parent.left
        anchors.leftMargin: 16
        anchors.bottom: parent.top
        anchors.bottomMargin: 4
        visible: !composer.isChat && !!composerBar.openThread && !!composerBar.openThread.shortCode && !composer.inputDisabled
        role: "bodySmall"
        muted: true
        text: qsTr("Short code. Replies may be charged.")
    }

    Rectangle {
        id: composer
        // Cleared on the phone: the box stays, off, saying why.
        visible: !inputDisabled || cleared
        readonly property bool isChat: Messages.currentIsChat && !composerBar.composing
        readonly property bool cleared: isChat && composerBar.openCleared
        readonly property bool groupSms: !isChat && !!composerBar.openThread && composerBar.openThread.group
        readonly property bool chatReplyDisabled: isChat && !Messages.currentCanReply
        readonly property bool smsReplyDisabled: !isChat && !!composerBar.openThread && !composerBar.openThread.canReply
        readonly property bool inputDisabled: groupSms || chatReplyDisabled || smsReplyDisabled
        readonly property bool validAttachment: !isChat && Messages.hasAttachment && Messages.attachmentError.length === 0
        readonly property bool hasAttachmentError: !isChat && Messages.hasAttachment && Messages.attachmentError.length > 0
        readonly property bool canSend: !Messages.sending
            && !inputDisabled
            && !hasAttachmentError
            && (isChat ? Messages.currentCanReply : composerBar.ready)
            && (input.text.trim().length > 0 || validAttachment)
            && (!composerBar.composing || composerBar.recipient.trim().length > 0)
        anchors.left: parent.left
        anchors.leftMargin: 16
        anchors.right: sendButton.left
        anchors.rightMargin: 8
        y: 10
        height: Math.min(Math.max(input.contentHeight + 16, 34), 140)
        radius: Theme.rowRadius
        color: Theme.raised
        border.width: input.activeFocus ? 1 : 0
        border.color: Theme.focusRing

        IconButton {
            id: attachButton
            anchors.left: parent.left
            anchors.leftMargin: 2
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 2
            visible: !composer.isChat && !composer.groupSms && !composer.smsReplyDisabled
            enabled: composerBar.ready && !Messages.sending
            iconPath: Icons.photo
            iconColor: Theme.tintCoral
            label: qsTr("Attach image or voice note (right-click pastes)")
            onClicked: composerBar.attachRequested()
            TapHandler {
                acceptedButtons: Qt.RightButton
                onTapped: {
                    if (Messages.pasteClipboardImage())
                        composerBar.focusText()
                }
            }
        }

        Flickable {
            id: inputScroll
            anchors.left: attachButton.visible ? attachButton.right : parent.left
            anchors.leftMargin: attachButton.visible ? 2 : 10
            anchors.right: parent.right
            anchors.rightMargin: 10
            anchors.top: parent.top
            // A single line sits in the middle of the box.
            anchors.topMargin: Math.max(8, (composer.height - input.contentHeight) / 2)
            anchors.bottom: parent.bottom
            anchors.bottomMargin: Math.max(8, (composer.height - input.contentHeight) / 2)
            contentHeight: input.contentHeight
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            TextEdit {
                id: input
                objectName: "messageInput"
                width: inputScroll.width
                wrapMode: TextEdit.Wrap
                readOnly: composer.inputDisabled
                font.family: Theme.fontUi
                font.pixelSize: Theme.typography.body.size
                color: Theme.surfaceContent
                selectionColor: Theme.selection
                selectedTextColor: Theme.surfaceContent
                Accessible.name: composer.isChat
                    ? qsTr("Reply in %1").arg(Messages.currentAppName)
                    : qsTr("Text message")
                // Enter sends; Shift+Enter starts a new line; Ctrl+V pastes a clipboard image.
                Keys.onPressed: (event) => {
                    if (!composer.isChat && !composer.groupSms && !composer.smsReplyDisabled
                        && ((event.key === Qt.Key_V && (event.modifiers & Qt.ControlModifier))
                            || event.matches(StandardKey.Paste))) {
                        if (Messages.pasteClipboardImage()) {
                            event.accepted = true
                            return
                        }
                    }
                    if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && !(event.modifiers & Qt.ShiftModifier)) {
                        composerBar.sendRequested()
                        event.accepted = true
                    }
                }
                onCursorRectangleChanged: {
                    if (cursorRectangle.y < inputScroll.contentY)
                        inputScroll.contentY = cursorRectangle.y
                    else if (cursorRectangle.y + cursorRectangle.height > inputScroll.contentY + inputScroll.height)
                        inputScroll.contentY = cursorRectangle.y + cursorRectangle.height - inputScroll.height
                }
                Txt {
                    visible: input.text.length === 0
                    muted: true
                    width: input.width
                    text: composer.cleared ? qsTr("Replies need the notification on the phone")
                        : composer.isChat
                        ? qsTr("Reply in %1").arg(Messages.currentAppName)
                        : Messages.hasAttachment
                            ? qsTr("Caption (optional)")
                            : composerBar.openThread ? qsTr("Text %1").arg(composerBar.openThread.title)
                            : qsTr("Text message")
                }
            }

            TouchpadGlide { view: inputScroll }
        }
    }
    Button {
        id: sendButton
        visible: !composer.inputDisabled || composer.cleared
        anchors.right: parent.right
        anchors.rightMargin: 16
        anchors.bottom: composer.bottom
        text: qsTr("Send")
        busy: Messages.sending
        enabled: composer.canSend
        onClicked: composerBar.sendRequested()
    }
}
