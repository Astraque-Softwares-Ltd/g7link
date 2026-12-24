// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Dialogs
import app.g7link

// Messages: the phone's SMS and mirrored chat-app conversations on the left,
// the open one on the right, and a box to text, attach an MMS image or voice
// note, or reply inline from the PC (sent through the phone).
Item {
    id: page
    property bool active: true
    // The phone shown (the one on Home).
    property string deviceId
    property string deviceName
    // Writing to someone new (no conversation open).
    property bool composing: false

    readonly property var threads: { try { return JSON.parse(Messages.threads) } catch (e) { return [] } }
    readonly property var contacts: { try { return JSON.parse(PhoneCall.contacts) } catch (e) { return [] } }
    readonly property var availableApps: { try { return JSON.parse(Messages.availableApps) } catch (e) { return [] } }
    // The open conversation, also a chat cleared on the phone that the list
    // no longer has.
    readonly property var openThread: { try { return JSON.parse(Messages.current) } catch (e) { return null } }
    readonly property bool openCleared: !!openThread && !!openThread.cleared
    readonly property bool ready: Messages.status === "ready"

    // ---- Footer and Actions (Ctrl B) ----
    readonly property bool chatOpen: !!openThread || composing
    // A sender that takes no replies (a name, a short code) can't be called either.
    readonly property bool canCallThread: !!openThread && !openThread.isChat && !openThread.group
        && openThread.addresses.length > 0 && openThread.canReply && !openThread.shortCode && PhoneCall.canDial
    readonly property string footerLabel: Messages.liveCount > 0 && Messages.unreadCount > 0
        ? qsTr("Messages · %1 on your phone now · %2 unread").arg(Messages.liveCount).arg(Messages.unreadCount)
        : Messages.liveCount > 0 ? qsTr("Messages · %1 on your phone now").arg(Messages.liveCount)
        : Messages.unreadCount > 0 ? qsTr("Messages · %1 unread").arg(Messages.unreadCount)
        : qsTr("Messages")
    readonly property var primaryAction: chatOpen && !composer.inputDisabled
        ? ({ label: qsTr("Send"), keys: "Enter", run: () => page.send() })
        : ({ label: qsTr("New message"), keys: "Ctrl N", run: () => page.startNew() })
    readonly property var screenActions: {
        const list = [
            { label: qsTr("Send"), icon: Icons.send, tint: Theme.accent, keys: "Enter",
              enabled: page.chatOpen && composer.canSend, run: () => page.send() },
            { label: qsTr("New message"), icon: Icons.plus, tint: Theme.accent, keys: "Ctrl N",
              enabled: page.ready, run: () => page.startNew() },
            { label: qsTr("Search conversations"), icon: Icons.search, keys: "Ctrl F",
              enabled: page.ready, run: () => list.focusSearch() },
            { label: qsTr("Attach image or voice note"), icon: Icons.photo, tint: Theme.tintCoral,
              enabled: page.chatOpen && !composer.isChat && !composer.groupSms && !composer.smsReplyDisabled && page.ready && !Messages.sending,
              run: () => imageFileDialog.open() },
            { label: qsTr("Paste image from clipboard"), icon: Icons.clipboard, tint: Theme.tintLavender, keys: "Ctrl V",
              enabled: page.chatOpen && !composer.isChat && !composer.groupSms && !composer.smsReplyDisabled,
              run: () => { if (Messages.pasteClipboardImage()) composer.focusText() } },
            { label: qsTr("Remove attachment"), icon: Icons.close, enabled: Messages.hasAttachment,
              run: () => Messages.clearAttachment() },
            ...(page.canCallThread ? [
                { label: qsTr("Call %1").arg(page.openThread.title), icon: Icons.call,
                  tint: Theme.tintTeal, enabled: !PhoneCall.dialing,
                  run: () => PhoneCall.dial(page.openThread.addresses) },
            ] : []),
            { label: qsTr("Keep this chat on the PC"), icon: Icons.pin,
              checked: !!page.openThread && !!page.openThread.kept,
              enabled: !!page.openThread && !!page.openThread.isChat && (!page.openCleared || page.openThread.canKeep),
              run: () => page.toggleKept() },
            { label: qsTr("Remove conversation"), icon: Icons.trash, tint: Theme.tintRed,
              enabled: !!page.openThread && !!page.openThread.isChat && !!page.openThread.canRemove,
              run: () => { if (page.openThread) Messages.deleteChatThread(page.openThread.id) } },
            { label: qsTr("Close conversation"), icon: Icons.close, keys: "Esc", enabled: page.chatOpen,
              run: () => page.closeChat() },
            { label: qsTr("Load older messages"), icon: Icons.history, enabled: !!page.openThread && Messages.more
              && !Messages.loadingOlder, run: () => Messages.loadOlder() },
            { label: qsTr("Refresh"), icon: Icons.refresh, enabled: Messages.status !== "loading",
              run: () => Messages.refresh() }
        ]
        if (page.availableApps.length > 2)
            for (const app of page.availableApps)
                list.push({ label: qsTr("Show %1").arg(app.label), icon: Icons.messages, tint: Theme.tintBlue,
                            checked: Messages.appFilter === app.key, run: () => Messages.filterByApp(app.key) })
        return list
    }

    FileDialog {
        id: imageFileDialog
        title: qsTr("Attach image or voice note")
        nameFilters: [
            qsTr("Media (*.png *.jpg *.jpeg *.webp *.gif *.bmp *.m4a *.mp3 *.aac *.ogg *.wav *.amr *.3gp)"),
            qsTr("Images (*.png *.jpg *.jpeg *.webp *.gif *.bmp)"),
            qsTr("Audio (*.m4a *.mp3 *.aac *.ogg *.wav *.amr *.3gp)")
        ]
        onAccepted: {
            if (selectedFile.toString().length > 0) {
                Messages.attachFile(selectedFile.toString())
                composer.focusText()
            }
        }
    }

    // The pin: keeps the open chat on this PC after it leaves the phone, or stops.
    function toggleKept() {
        if (page.openThread && page.openThread.isChat)
            Messages.setKept(page.openThread.id, !page.openThread.kept)
    }

    // Back to the list: nothing open.
    function closeChat() {
        Messages.closeThread()
        composing = false
        chatHeader.recipient = ""
    }
    MessagesHues { id: nameHues }

    visible: active

    function applyComposeTarget() {
        if (Messages.composeTo.length > 0) {
            composing = true
            chatHeader.recipient = Messages.composeTo
            Qt.callLater(() => composer.focusText())
        } else if (Messages.thread.length > 0) {
            composing = false
        }
    }

    Connections {
        target: Messages
        function onComposeToChanged() { page.applyComposeTarget() }
        function onThreadChanged() {
            page.switchDraft()
            if (Messages.thread.length > 0) {
                page.composing = false
                Qt.callLater(() => composer.focusText())
            }
        }
    }

    function load() {
        if (active && deviceId.length > 0) {
            Messages.open(deviceId)
            PhoneCall.ensureContacts(deviceId)
            applyComposeTarget()
        }
    }
    // Leaving the page closes the open conversation.
    onActiveChanged: active ? load() : closeChat()
    Component.onCompleted: load()
    Component.onDestruction: Messages.closeThread()

    Shortcut {
        sequence: "Esc"
        enabled: page.active && (!!page.openThread || page.composing)
        onActivated: page.closeChat()
    }
    Shortcut {
        sequences: [StandardKey.Find]
        enabled: page.active && page.ready
        onActivated: list.focusSearch()
    }
    Shortcut {
        sequences: [StandardKey.New]
        enabled: page.active && page.ready
        onActivated: page.startNew()
    }
    Shortcut {
        sequences: [StandardKey.Paste]
        enabled: page.active && (!!page.openThread || page.composing) && !composer.isChat && !composer.groupSms && !composer.smsReplyDisabled && !composer.inputFocused
        onActivated: {
            if (Messages.pasteClipboardImage()) {
                composer.focusText()
            }
        }
    }
    function startNew() {
        Messages.closeThread()
        composing = true
        chatHeader.recipient = ""
        chatHeader.focusRecipient()
    }
    onDeviceIdChanged: { composing = false; switchDraft(); load() }

    // What was typed in each conversation, so text written for one is never
    // sent to another and comes back when you return to it.
    property var drafts: ({})
    property string draftKey: ""
    function switchDraft() {
        const key = deviceId + "|" + Messages.thread
        if (key === draftKey)
            return
        if (draftKey.length > 0) {
            if (composer.text.length > 0)
                drafts[draftKey] = composer.text
            else
                delete drafts[draftKey]
        }
        draftKey = key
        composer.text = drafts[key] || ""
    }

    function send() {
        if (!composer.canSend)
            return
        if (page.composing) {
            // A name typed in To is its contact's number, as Return makes it.
            if (!/\d/.test(chatHeader.recipient) && chatHeader.recipientMatches.length > 0)
                chatHeader.recipient = chatHeader.recipientMatches[0].number
            Messages.sendTo(chatHeader.recipient.trim(), composer.text)
        }
        else
            Messages.send(composer.text)
        composer.text = ""
        delete page.drafts[page.draftKey]
        page.composing = false
        chatHeader.recipient = ""
    }

    // ---- No phone, or messages not available ----
    Column {
        anchors.centerIn: parent
        width: Math.min(parent.width - 32, 380)
        spacing: 8
        visible: !list.visible && (page.deviceId.length === 0 || Messages.status !== "loading")
        Icon {
            anchors.horizontalCenter: parent.horizontalCenter
            width: 28; height: 28
            path: Icons.messages
            color: Theme.tintBlue
        }
        Txt {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            weight: 500
            text: page.deviceId.length === 0 ? qsTr("No phone paired")
                : Messages.status === "offline" ? qsTr("%1 isn't connected").arg(page.deviceName)
                : Messages.status === "off" ? qsTr("Messages are off for %1").arg(page.deviceName)
                : Messages.status === "unsupported" ? qsTr("Allow texting on %1").arg(page.deviceName)
                : qsTr("Couldn't load messages")
        }
        Txt {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            visible: page.deviceId.length > 0 && (Messages.status === "off" || Messages.status === "unsupported")
            role: "bodySmall"
            muted: true
            text: Messages.status === "off" ? qsTr("Turn on Messages in Settings")
                : qsTr("Grant SMS permission on %1").arg(page.deviceName)
        }
        Button {
            anchors.horizontalCenter: parent.horizontalCenter
            visible: page.deviceId.length > 0 && Messages.status === "failed"
            variant: "tonal"
            size: "sm"
            text: qsTr("Try again")
            onClicked: page.load()
        }
    }

    Spinner {
        anchors.centerIn: parent
        visible: Messages.status === "loading" && page.threads.length === 0 && !Messages.hasChatThreads
    }

    // ---- Conversations ----
    MessagesList {
        id: list
        visible: page.threads.length > 0 || Messages.hasChatThreads || (page.ready && page.deviceId.length > 0)
        width: Math.min(340, Math.max(280, page.width * 0.34))
        height: parent.height
        deviceId: page.deviceId
        threads: page.threads
        availableApps: page.availableApps
        ready: page.ready
        hues: nameHues
        onNewRequested: page.startNew()
        onThreadPicked: page.composing = false
    }

    // ---- The open conversation, or a new one ----
    Item {
        id: chat
        anchors.left: list.right
        anchors.right: parent.right
        height: parent.height
        visible: list.visible

        // An image or voice note dropped on an open SMS conversation.
        DropArea {
            id: mmsDropArea
            anchors.fill: parent
            enabled: (!!page.openThread || page.composing) && !composer.isChat && !composer.groupSms && !composer.smsReplyDisabled
            onDropped: (drop) => {
                if (drop.hasUrls && drop.urls.length > 0) {
                    if (Messages.attachFile(drop.urls[0].toString())) {
                        drop.acceptProposedAction()
                        composer.focusText()
                    }
                }
            }
        }

        Rectangle {
            anchors.fill: parent
            anchors.margins: 12
            z: 10
            visible: mmsDropArea.containsDrag
            radius: Theme.radiusXl
            color: Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.92)
            border.width: 1
            border.color: Theme.accent
            Column {
                anchors.centerIn: parent
                spacing: 4
                Icon {
                    anchors.horizontalCenter: parent.horizontalCenter
                    width: 24; height: 24
                    path: Icons.photo
                    color: Theme.tintCoral
                }
                Txt {
                    anchors.horizontalCenter: parent.horizontalCenter
                    weight: 500
                    text: qsTr("Drop to attach (MMS)")
                }
                Txt {
                    anchors.horizontalCenter: parent.horizontalCenter
                    role: "bodySmall"
                    muted: true
                    text: qsTr("PNG, JPEG, WebP, GIF or BMP, up to 900 KB")
                }
            }
        }

        Column {
            anchors.centerIn: parent
            width: Math.min(parent.width - 32, 380)
            spacing: 8
            visible: !page.openThread && !page.composing && list.visible
            Icon {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 28; height: 28
                path: Icons.messages
                color: Theme.tintBlue
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                weight: 500
                text: qsTr("Pick a conversation")
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                role: "bodySmall"
                muted: true
                text: qsTr("App chats show here while their notification is on your phone. Reply from here, or pin one, to keep it.")
            }
        }

        MessagesHeader {
            id: chatHeader
            visible: !!page.openThread || page.composing
            width: parent.width
            height: 52
            openThread: page.openThread
            openCleared: page.openCleared
            composing: page.composing
            canCallThread: page.canCallThread
            contacts: page.contacts
            hues: nameHues
            onKeptToggled: page.toggleKept()
            onCloseRequested: page.closeChat()
            onTextFocusRequested: composer.focusText()
        }

        // Contacts matching what's typed in "To".
        MessagesRecipients {
            z: 2
            anchors.top: chatHeader.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: 16
            anchors.rightMargin: 16
            anchors.topMargin: 6
            visible: page.composing && chatHeader.recipientMatches.length > 0
            matches: chatHeader.recipientMatches
            hues: nameHues
            onPicked: (number) => {
                chatHeader.recipient = number
                composer.focusText()
            }
        }

        MessagesThread {
            id: messageList
            objectName: "messageList"
            anchors.top: chatHeader.bottom
            anchors.bottom: attachmentBar.visible ? attachmentBar.top : clearedBar.visible ? clearedBar.top : composer.top
            anchors.bottomMargin: 8
            width: parent.width
            visible: !!page.openThread
            openThread: page.openThread
            ready: page.ready
            onPictureRequested: (url) => msgImagePreviewSheet.openFor(url)
        }

        // The image or voice note about to go as MMS.
        MessagesAttachment {
            id: attachmentBar
            visible: (!!page.openThread || page.composing) && !composer.isChat && Messages.hasAttachment
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: 16
            anchors.rightMargin: 16
            anchors.bottom: composer.top
            anchors.bottomMargin: 8
            height: 48
        }

        // A chat cleared on the phone, still open: it goes when closed, unless kept.
        MessagesCleared {
            id: clearedBar
            visible: page.openCleared && !page.composing
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: composer.top
            height: 44
            openThread: page.openThread
            onCloseRequested: page.closeChat()
        }

        // Writing a text or a reply in a chat app.
        MessagesComposer {
            id: composer
            visible: !!page.openThread || page.composing
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            deviceName: page.deviceName
            openThread: page.openThread
            openCleared: page.openCleared
            composing: page.composing
            ready: page.ready
            recipient: chatHeader.recipient
            onSendRequested: page.send()
            onAttachRequested: imageFileDialog.open()
        }
    }

    // Inline lightbox preview for MMS image attachments.
    MessagesPicture {
        id: msgImagePreviewSheet
    }

    Rectangle {
        anchors.fill: parent
        anchors.margins: 4
        radius: Theme.rowRadius
        color: "transparent"
        border.width: 2
        border.color: Theme.focusRing
        visible: opacity > 0
        opacity: AppController.highlightTarget === "messages:main" ? 1.0 : 0.0
        Behavior on opacity { NumberAnimation { duration: Theme.fadeFast } }
    }
}
