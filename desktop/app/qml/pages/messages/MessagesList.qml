// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The conversations: search, a tab for each app, then the chats on the phone
// now and the rest.
Item {
    id: list

    required property string deviceId
    required property var threads
    required property var availableApps
    required property bool ready
    required property MessagesHues hues

    signal newRequested()
    // A conversation is about to open.
    signal threadPicked()

    // Conversations matching the search box.
    readonly property string query: search.text.trim().toLocaleLowerCase()
    readonly property var shownThreads: query.length === 0 ? threads
        : threads.filter(t => (t.title + " " + t.addresses + " " + (t.appName || "") + " " + (t.lastSender || "") + " " + t.snippet).toLocaleLowerCase().indexOf(query) >= 0)
    // Rows shown under "On your phone now"; with none (and no search), the
    // section says so.
    readonly property int liveShown: shownThreads.filter(t => t.section === "live").length
    readonly property bool liveEmptyShown: liveShown === 0 && query.length === 0 && list.deviceId.length > 0

    function focusSearch() { search.input.forceActiveFocus() }

    // "14:05", "Yesterday", "Tue", or a date.
    function shortTime(ms) {
        const date = new Date(ms)
        const now = new Date()
        if (date.toDateString() === now.toDateString())
            return date.toLocaleTimeString(Qt.locale(), Locale.ShortFormat)
        const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1)
        if (date.toDateString() === yesterday.toDateString())
            return qsTr("Yesterday")
        if (now - date < 6 * 24 * 3600 * 1000)
            return date.toLocaleDateString(Qt.locale(), "ddd")
        return date.toLocaleDateString(Qt.locale(), Locale.ShortFormat)
    }

    SectionLabel {
        id: listHeader
        x: 8
        y: 8
        width: parent.width - 16
        height: 34
        text: qsTr("Messages")
        actionText: qsTr("New")
        actionIcon: Icons.plus
        enabled: list.ready
        onActionClicked: list.newRequested()
    }

    // Search: by name, number, app, or the latest text.
    Field {
        id: search
        anchors.top: listHeader.bottom
        x: 8
        width: parent.width - 16
        height: 28
        iconPath: Icons.search
        placeholder: qsTr("Search")
        Accessible.name: qsTr("Search conversations")
        Keys.onEscapePressed: (event) => {
            event.accepted = search.text.length > 0
            search.text = ""
        }
    }

    // Tabs: All, SMS, then each chat app with conversations here.
    Flickable {
        id: appFilterBar
        anchors.top: search.bottom
        anchors.topMargin: 6
        anchors.left: parent.left
        anchors.right: parent.right
        height: 26
        contentWidth: filterRow.implicitWidth + 16
        interactive: contentWidth > width
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        Accessible.role: Accessible.PageTabList

        Row {
            id: filterRow
            x: 8
            anchors.verticalCenter: parent.verticalCenter
            spacing: 4
            Repeater {
                model: list.availableApps
                delegate: TextAction {
                    required property var modelData
                    anchors.verticalCenter: parent.verticalCenter
                    text: modelData.label
                    imageSource: modelData.icon || ""
                    // Until the app's own icon is here.
                    iconPath: modelData.key === "" ? "" : Icons.messages
                    iconColor: Theme.tintBlue
                    selected: Messages.appFilter === modelData.key
                    onClicked: Messages.filterByApp(modelData.key)
                }
            }
        }
    }

    ListView {
        id: threadList
        anchors.top: appFilterBar.bottom
        anchors.topMargin: 6
        anchors.bottom: parent.bottom
        x: 8
        width: parent.width - 16
        clip: true
        spacing: 2
        boundsBehavior: Flickable.StopAtBounds
        model: list.shownThreads
        // Every change replaces the whole list (opening a conversation marks it
        // read), which puts a list view back at the top: stay on the conversation
        // that was at the top of the view, unless the reader was at the very top.
        property string keptId: ""
        property real keptOffset: 0
        function notePlace() {
            const index = contentY - originY > 1 ? indexAt(width / 2, contentY + spacing + 1) : -1
            const row = index >= 0 ? itemAtIndex(index) : null
            keptId = row ? list.shownThreads[index].id : ""
            keptOffset = row ? contentY - row.y : 0
        }
        onModelChanged: {
            const index = keptId ? list.shownThreads.findIndex(t => t.id === keptId) : -1
            if (index < 0)
                return
            forceLayout()
            positionViewAtIndex(index, ListView.Beginning)
            const row = itemAtIndex(index)
            if (row)
                contentY = row.y + keptOffset
        }
        onMovementEnded: notePlace()
        onFlickEnded: notePlace()
        // Chats on the phone now, then texts and kept chats.
        section.property: "section"
        section.criteria: ViewSection.FullString
        section.delegate: SectionHead {
            required property string section
            width: threadList.width
            live: section === "live"
            // Apart from the chats above it.
            topGap: !live && list.liveShown > 0 ? 8 : 0
        }
        // No chat on the phone now: its section stays, saying so.
        header: Item {
            width: threadList.width
            height: list.liveEmptyShown ? emptyLive.height + noneLive.height + 8 : 0
            visible: list.liveEmptyShown
            SectionHead {
                id: emptyLive
                width: parent.width
                live: true
            }
            Item {
                id: noneLive
                anchors.top: emptyLive.bottom
                width: parent.width
                height: 52
                Icon {
                    id: noneLiveIcon
                    x: Theme.rowPadding + 6
                    anchors.verticalCenter: parent.verticalCenter
                    width: 16; height: 16
                    path: Icons.check
                    color: Theme.surfaceContentVariant
                }
                Txt {
                    anchors.left: noneLiveIcon.right
                    anchors.leftMargin: 16
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.rowPadding
                    anchors.verticalCenter: parent.verticalCenter
                    role: "bodySmall"
                    muted: true
                    text: qsTr("Nothing waiting on your phone.")
                }
            }
        }
        delegate: ThreadRow {
            required property var modelData
            width: threadList.width
            thread: modelData
        }
        Txt {
            anchors.centerIn: parent
            visible: (list.ready || Messages.hasChatThreads) && list.shownThreads.length === 0 && !list.liveEmptyShown
            muted: true
            text: list.query.length > 0 ? qsTr("No matches") : qsTr("No conversations")
        }

        TouchpadGlide { view: threadList }
    }
    Rectangle {
        anchors.right: parent.right
        width: 1
        height: parent.height
        color: Theme.line
    }

    // A section of the list: "On your phone now" and how many, or
    // "Conversations".
    component SectionHead: Item {
        id: head
        property bool live
        property real topGap: 0
        height: topGap + 30
        SectionLabel {
            y: head.topGap
            anchors.left: parent.left
            anchors.right: sectionDetail.left
            height: 30
            text: !head.live ? qsTr("Conversations")
                : Messages.online ? qsTr("On your phone now")
                : qsTr("On your phone when last connected")
        }
        Txt {
            id: sectionDetail
            anchors.right: parent.right
            anchors.rightMargin: Theme.rowPadding
            y: head.topGap
            height: 30
            role: "caption"
            muted: true
            text: head.live ? String(list.liveShown)
                : Messages.appFilter.length === 0 ? qsTr("SMS and kept chats") : ""
        }
    }

    // A conversation in the list: name and time, then the latest text.
    component ThreadRow: Item {
        id: row
        property var thread
        readonly property bool selected: thread.id === Messages.thread
        readonly property bool isChat: !!thread.isChat
        // A kept chat whose notification left the phone.
        readonly property bool away: isChat && !thread.live
        // Only the phone's own SMS app can mark texts read, so the one being
        // read here would otherwise keep its unread look.
        readonly property int unread: selected ? 0 : thread.unread
        height: 52
        activeFocusOnTab: true
        Accessible.role: Accessible.ListItem
        Accessible.name: thread.title + (isChat && thread.appName ? " (" + thread.appName + ")" : "") + ". " + thread.line
        Accessible.onPressAction: open()
        function open() {
            list.threadPicked()
            Messages.openThread(thread.id)
        }
        Keys.onPressed: (event) => {
            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
                open()
                event.accepted = true
            }
        }

        Rectangle {
            anchors.fill: parent
            radius: Theme.rowRadius
            color: row.selected ? Theme.selection : rowHover.hovered ? Theme.raised : "transparent"
            border.width: Theme.focusVisible(row) ? 2 : 0
            border.color: Theme.focusRing
        }
        Item {
            id: face
            x: Theme.rowPadding
            anchors.verticalCenter: parent.verticalCenter
            width: 28; height: 28
            RoundedImage {
                anchors.fill: parent
                radius: width / 2
                visible: row.thread.photo.length > 0 && status === Image.Ready
                source: row.thread.photo
                sourceSize: Qt.size(56, 56)
                fillMode: Image.PreserveAspectCrop
            }
            Avatar {
                anchors.fill: parent
                visible: row.thread.photo.length === 0
                // A contact's initial; a number (no letter to show) or a group gets an icon.
                readonly property bool named: !/^[\d+(#*]/.test(row.thread.title)
                name: row.thread.group || !named ? "" : row.thread.title
                iconPath: row.thread.group ? Icons.messages : named ? "" : Icons.person
                hue: named && !row.thread.group ? list.hues.hueOf(row.thread.title) : -1
            }
            // The app the conversation belongs to: the chat app's icon, or the
            // phone's SMS app's; the messages glyph until its icon is here.
            Rectangle {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.rightMargin: -4
                anchors.bottomMargin: -4
                width: 16; height: 16
                radius: 8
                color: Theme.surface
                RoundedImage {
                    id: appBadgeImg
                    anchors.centerIn: parent
                    width: 13; height: 13
                    radius: 6.5
                    visible: status === Image.Ready
                    source: row.thread.appIcon || ""
                    sourceSize: Qt.size(26, 26)
                    fillMode: Image.PreserveAspectCrop
                }
                Icon {
                    anchors.centerIn: parent
                    width: 11; height: 11
                    visible: !appBadgeImg.visible
                    path: Icons.messages
                    color: Theme.tintBlue
                }
            }
        }
        Column {
            anchors.left: face.right
            anchors.leftMargin: 10
            anchors.right: parent.right
            anchors.rightMargin: Theme.rowPadding
            anchors.verticalCenter: parent.verticalCenter
            Item {
                width: parent.width
                height: name.height
                Txt {
                    id: name
                    anchors.left: parent.left
                    width: Math.min(implicitWidth, parent.width - when.width - (appTag.visible ? appTag.implicitWidth + 16 : 8))
                    text: row.thread.title
                    weight: 500
                    muted: row.away
                }
                Txt {
                    id: appTag
                    anchors.left: name.right
                    anchors.leftMargin: 6
                    anchors.baseline: name.baseline
                    visible: row.isChat && !!row.thread.appName && row.thread.appName.length > 0
                    role: "caption"
                    muted: true
                    text: row.thread.appName || ""
                }
                Txt {
                    id: when
                    anchors.right: parent.right
                    anchors.baseline: name.baseline
                    text: list.shortTime(row.thread.date)
                    role: "caption"
                    color: row.unread > 0 ? Theme.accent : Theme.surfaceContentVariant
                }
            }
            Item {
                width: parent.width
                height: snippet.height
                Txt {
                    id: snippet
                    anchors.left: parent.left
                    anchors.right: badge.visible ? badge.left : parent.right
                    anchors.rightMargin: 8
                    text: row.thread.line || ""
                    role: "bodySmall"
                    muted: row.unread === 0
                    maximumLineCount: 1
                }
                Rectangle {
                    id: badge
                    anchors.right: parent.right
                    anchors.verticalCenter: snippet.verticalCenter
                    visible: row.unread > 0
                    width: Math.max(16, count.implicitWidth + 8)
                    height: 16
                    radius: 8
                    color: Theme.accent
                    Txt {
                        id: count
                        anchors.centerIn: parent
                        text: row.unread
                        role: "caption"
                        weight: 500
                        color: Theme.accentContent
                    }
                }
            }
        }
        HoverHandler { id: rowHover; cursorShape: Qt.PointingHandCursor }
        TapHandler { onTapped: row.open() }
    }
}
