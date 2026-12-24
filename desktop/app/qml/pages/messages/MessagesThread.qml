// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The open conversation's messages, day by day.
ListView {
    id: messageList

    required property var openThread
    required property bool ready

    // An image attachment, to see it large.
    signal pictureRequested(string url)

    clip: true
    spacing: 8
    cacheBuffer: 960
    // A short conversation sits at the bottom, by the box.
    topMargin: Math.max(16, height - contentHeight - bottomMargin)
    bottomMargin: 8
    boundsBehavior: Flickable.StopAtBounds
    // The open conversation's messages.
    model: Messages
    // The latest at the bottom; scrolling up loads older ones. Messages come
    // in above and below, another conversation replaces them all, and
    // pictures grow a bubble once loaded: stay where the reader was. By the
    // message at the top of the view, since a list of bubbles of different
    // heights only estimates how tall it is.
    property bool followLatest: true
    property string keptId: ""
    property real keptOffset: 0
    property string lastThreadId: ""
    function keepPlace() {
        if (followLatest) {
            positionViewAtEnd()
            return
        }
        const index = Messages.rowOfId(keptId)
        if (index < 0)
            return
        positionViewAtIndex(index, ListView.Beginning)
        const bubble = itemAtIndex(index)
        if (bubble)
            contentY = bubble.y + keptOffset
    }
    function notePlace() {
        // From originY, which moves as bubbles load. Closer than one wheel notch.
        followLatest = originY + contentHeight + bottomMargin - contentY - height <= 8
        // Bubbles have gaps between them: look a little lower if this hits one.
        let index = indexAt(width / 2, contentY)
        if (index < 0)
            index = indexAt(width / 2, contentY + spacing + 1)
        const bubble = index >= 0 ? itemAtIndex(index) : null
        if (bubble) {
            keptId = Messages.idAt(index)
            keptOffset = contentY - bubble.y
        }
    }
    function settle() {
        if (Messages.thread !== lastThreadId) {
            lastThreadId = Messages.thread
            followLatest = true
        }
        forceLayout()
        keepPlace()
    }
    // Once, as the page opens: a conversation can be open already.
    onModelChanged: settle()
    Connections {
        target: Messages
        function onRowsSettled() { messageList.settle() }
    }
    onContentHeightChanged: if (followLatest) Qt.callLater(positionViewAtEnd)
    onHeightChanged: if (followLatest) Qt.callLater(positionViewAtEnd)
    // Before it ends, or the height changing as bubbles load pulls the reader
    // back down mid-scroll.
    onMovementStarted: followLatest = false
    onMovementEnded: notePlace()
    onFlickEnded: notePlace()
    onAtYBeginningChanged: {
        if (atYBeginning && Messages.more && count > 0 && !Messages.loadingOlder) {
            notePlace()
            followLatest = false
            Messages.loadOlder()
        }
    }
    header: Item {
        width: messageList.width
        height: Messages.loadingOlder ? 40 : 0
        Spinner { anchors.centerIn: parent; visible: Messages.loadingOlder }
    }
    delegate: Bubble {
        required property string json
        required property string previousJson
        width: messageList.width
        message: JSON.parse(json)
        previous: previousJson.length > 0 ? JSON.parse(previousJson) : null
    }
    Txt {
        anchors.centerIn: parent
        visible: messageList.openThread && Messages.count === 0 && (messageList.ready || Messages.currentIsChat)
        muted: true
        text: Messages.currentIsChat ? qsTr("No mirrored messages yet") : qsTr("No messages")
    }

    TouchpadGlide { view: messageList }

    // "Today", "Yesterday", or the date, for separators.
    function dayLabel(ms) {
        const date = new Date(ms)
        const today = new Date()
        const yesterday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1)
        if (date.toDateString() === today.toDateString()) return qsTr("Today")
        if (date.toDateString() === yesterday.toDateString()) return qsTr("Yesterday")
        const locale = Qt.locale()
        if (date.getFullYear() !== today.getFullYear())
            return date.toLocaleDateString(locale, Locale.LongFormat)
        const pattern = locale.dateFormat(Locale.LongFormat)
            .replace(/\s*yyyy\s*(?:'年'|年)\s*|[,\s]+yyyy\b|\byyyy[,\s]+/g, "")
        return date.toLocaleDateString(locale, pattern)
    }

    // Text as HTML with its web links clickable. A link ends at a quote, which no address has.
    function linkified(text) {
        const escaped = text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/\n/g, "<br>")
        return escaped.replace(/\b(https?:\/\/[^\s<"]+[^\s<.,;:!?)\]'"])/g, '<a href="$1">$1</a>')
    }

    // A message: right-aligned when sent from the phone.
    component Bubble: Item {
        id: bubble
        property var message
        property var previous: null
        readonly property bool mine: message.outgoing
        readonly property real maxWidth: Math.min(width * 0.7, 520)
        readonly property bool hasUrl: message.body.indexOf("http://") >= 0 || message.body.indexOf("https://") >= 0
        readonly property bool newDay: {
            if (!previous)
                return true
            // By the calendar alone: 23:55 and 00:02 are two days.
            const d1 = new Date(previous.date)
            const d2 = new Date(message.date)
            return d1.getFullYear() !== d2.getFullYear() || d1.getMonth() !== d2.getMonth() || d1.getDate() !== d2.getDate()
        }
        readonly property bool showSender: !!message.sender && (!previous || previous.sender !== message.sender || newDay)
        height: day.height + sender.height + content.height + meta.height + codeRow.height + 4

        HoverHandler { id: bubbleHover }

        // The day, above its first message.
        Txt {
            id: day
            width: parent.width
            height: bubble.newDay ? implicitHeight + 20 : 0
            visible: bubble.newDay
            topPadding: 8
            horizontalAlignment: Text.AlignHCenter
            role: "caption"
            muted: true
            text: bubble.newDay ? messageList.dayLabel(bubble.message.date) : ""
        }
        // Who wrote it, in a group.
        Txt {
            id: sender
            anchors.top: day.bottom
            x: 20
            height: bubble.showSender ? implicitHeight + 2 : 0
            visible: bubble.showSender
            role: "bodySmall"
            muted: true
            text: bubble.message.sender || ""
        }

        Rectangle {
            id: content
            anchors.top: sender.bottom
            anchors.right: bubble.mine ? parent.right : undefined
            anchors.left: bubble.mine ? undefined : parent.left
            anchors.leftMargin: 16
            anchors.rightMargin: 16
            readonly property var audioList: bubble.message.audios || []
            width: Math.max(pictures.width, audiosCol.width, Math.min(text.implicitWidth, bubble.maxWidth - 24) + 24)
            height: pictures.height + audiosCol.height + (text.visible ? text.height + 16 : 0)
            radius: 10
            color: bubble.mine ? Theme.wash(Theme.accent) : Theme.raised
            Column {
                id: pictures
                width: bubble.message.images.length > 0 ? Math.min(260, bubble.maxWidth) : 0
                Repeater {
                    model: bubble.message.images
                    delegate: Item {
                        id: picItem
                        required property string modelData
                        width: pictures.width
                        height: modelData.length > 0 && picture.status === Image.Ready
                            ? Math.min(320, width * picture.implicitImageHeight / Math.max(1, picture.implicitImageWidth))
                            : 140
                        activeFocusOnTab: modelData.length > 0
                        Accessible.role: Accessible.Button
                        Accessible.name: qsTr("Open image attachment")
                        Accessible.onPressAction: if (picItem.modelData.length > 0) messageList.pictureRequested(picItem.modelData)
                        Keys.onPressed: (event) => {
                            if (picItem.modelData.length > 0 && (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space)) {
                                messageList.pictureRequested(picItem.modelData)
                                event.accepted = true
                            }
                        }
                        RoundedImage {
                            id: picture
                            anchors.fill: parent
                            radius: 10
                            source: parent.modelData
                            fillMode: Image.PreserveAspectCrop
                            sourceSize.width: 520
                        }
                        Rectangle {
                            anchors.fill: parent
                            radius: 10
                            color: "transparent"
                            border.width: 2
                            border.color: Theme.focusRing
                            visible: Theme.focusVisible(picItem)
                        }
                        Spinner { anchors.centerIn: parent; visible: parent.modelData.length === 0 }
                        TapHandler { onTapped: if (parent.modelData.length > 0) messageList.pictureRequested(parent.modelData) }
                        HoverHandler { cursorShape: parent.modelData.length > 0 ? Qt.PointingHandCursor : Qt.ArrowCursor }
                    }
                }
            }
            Column {
                id: audiosCol
                anchors.top: pictures.bottom
                width: content.audioList.length > 0 ? Math.min(240, bubble.maxWidth) : 0
                spacing: 4
                Repeater {
                    model: content.audioList
                    delegate: Rectangle {
                        id: audioPill
                        required property var modelData
                        width: audiosCol.width
                        height: 44
                        radius: 14
                        color: "transparent"
                        Row {
                            x: 12
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 10
                            Rectangle {
                                width: 28; height: 28; radius: 14
                                anchors.verticalCenter: parent.verticalCenter
                                color: Theme.selection
                                Icon {
                                    anchors.centerIn: parent
                                    width: 14; height: 14
                                    path: Icons.speaker
                                    color: Theme.tintPink
                                }
                            }
                            Column {
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 1
                                Txt {
                                    text: qsTr("Voice note")
                                }
                                Txt {
                                    role: "caption"
                                    muted: true
                                    text: (audioPill.modelData.size || "") + (audioPill.modelData.url && audioPill.modelData.url.length > 0 ? qsTr(" · Click to play") : qsTr(" · Loading…"))
                                }
                            }
                        }
                        HoverHandler { cursorShape: audioPill.modelData.url && audioPill.modelData.url.length > 0 ? Qt.PointingHandCursor : Qt.ArrowCursor }
                        TapHandler {
                            onTapped: {
                                if (audioPill.modelData.url && audioPill.modelData.url.length > 0)
                                    Qt.openUrlExternally(audioPill.modelData.url)
                            }
                        }
                    }
                }
            }
            TextEdit {
                id: text
                anchors.top: audiosCol.bottom
                anchors.topMargin: 8
                x: 12
                width: Math.min(implicitWidth, bubble.maxWidth - 24)
                visible: bubble.message.body.length > 0 || bubble.message.attachments > 0
                text: bubble.message.body.length > 0
                    ? (bubble.hasUrl ? messageList.linkified(bubble.message.body) : bubble.message.body)
                    : qsTr("Attachment (open it on the phone)")
                readOnly: true
                selectByMouse: true
                wrapMode: TextEdit.Wrap
                textFormat: bubble.hasUrl ? TextEdit.RichText : TextEdit.PlainText
                onLinkActivated: (link) => Qt.openUrlExternally(link)
                HoverHandler { cursorShape: text.hoveredLink.length > 0 ? Qt.PointingHandCursor : Qt.IBeamCursor }
                font.family: Theme.fontUi
                font.pixelSize: Theme.typography.body.size
                font.italic: bubble.message.body.length === 0
                color: Theme.surfaceContent
                selectionColor: Theme.selection
                selectedTextColor: Theme.surfaceContent
            }
        }
        Txt {
            id: meta
            anchors.top: content.bottom
            anchors.topMargin: 3
            anchors.right: bubble.mine ? content.right : undefined
            anchors.left: bubble.mine ? undefined : content.left
            anchors.leftMargin: 6
            anchors.rightMargin: 6
            role: "caption"
            color: bubble.message.status === "failed" ? Theme.tintRed : Theme.surfaceContentVariant
            text: bubble.message.status === "failed" ? qsTr("Not sent")
                : bubble.message.status === "pending" ? qsTr("Sending…")
                // The day is in the separator above.
                : new Date(bubble.message.date).toLocaleTimeString(Qt.locale(), Locale.ShortFormat)
        }
        // Copy the text (shown while hovered).
        IconButton {
            anchors.verticalCenter: content.verticalCenter
            anchors.left: bubble.mine ? undefined : content.right
            anchors.right: bubble.mine ? content.left : undefined
            anchors.margins: 4
            visible: bubble.message.body.length > 0
            opacity: bubbleHover.hovered || activeFocus ? 1 : 0
            Behavior on opacity { NumberAnimation { duration: Theme.fadeFast } }
            iconPath: Icons.copy
            label: qsTr("Copy text")
            doneLabel: qsTr("Copied")
            onClicked: {
                Messages.copy(bubble.message.body)
                flashDone()
            }
        }
        // A one-time code, one click from the clipboard.
        Item {
            id: codeRow
            anchors.top: meta.bottom
            width: parent.width
            height: bubble.message.code ? codeButton.height + 6 : 0
            visible: !!bubble.message.code
            Button {
                id: codeButton
                x: 16
                y: 4
                variant: "tonal"
                size: "sm"
                iconPath: copied ? Icons.check : Icons.copy
                property bool copied: false
                text: copied ? qsTr("Copied") : qsTr("Copy code %1").arg(bubble.message.code || "")
                onClicked: {
                    copied = true
                    copiedTimer.restart()
                    Messages.copy(bubble.message.code)
                }
                Timer { id: copiedTimer; interval: 2000; onTriggered: codeButton.copied = false }
            }
        }
    }
}
