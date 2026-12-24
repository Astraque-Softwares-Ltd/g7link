// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// A phone's notifications on Home, by app and scrolling on their own.
Item {
    id: feed

    required property HomeDevice phone
    required property HomeText words
    required property string selectedNotification

    signal notificationSelected(string key)
    signal historyRequested()
    signal appOptionsRequested(string app, string appName)
    signal imageRequested(string url, string caption)

    readonly property var state: feed.phone.feature("notifications.mirror")
    readonly property int count: NotificationList.count >= 0 ? NotificationList.countFor(feed.phone.deviceId) : 0
    readonly property var counts: {
        try {
            return JSON.parse(NotificationList.categoryCounts || "{}")
        } catch (e) {
            return ({})
        }
    }
    readonly property var filters: [
        { key: "", count: "all", label: qsTr("All") },
        { key: "messages", count: "messages", label: qsTr("Messages") },
        { key: "calls", count: "calls", label: qsTr("Calls") },
        { key: "apps", count: "apps", label: qsTr("Apps") }
    ]
    // App groups past the bottom edge.
    readonly property int moreBelow: {
        const y = feedList.contentY + feedList.height - 2
        const row = feedList.count > 0 ? feedList.itemAt(feedList.width / 2, y) : null
        return row ? Math.max(0, NotificationList.groupTotal - 1 - row.groupOrdinal) : 0
    }

    // Ticks every minute so "5 min" ages without new events.
    Timer {
        id: feedClock
        property int minutes: 0
        interval: 60000
        repeat: true
        running: feed.count > 0
        onTriggered: minutes++
    }

    Column {
        id: feedHead
        x: 8
        y: 6
        width: parent.width - 16
        spacing: 2
        // Notifications, the filters with their counts, and Clear all.
        Item {
            width: parent.width
            height: Math.max(30, filterFlow.height)
            Flow {
                id: filterFlow
                anchors.left: parent.left
                anchors.right: feedTools.left
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                spacing: 4
                Txt {
                    height: 24
                    leftPadding: Theme.rowPadding - 8
                    rightPadding: 6
                    text: qsTr("Notifications")
                    role: "label"
                    muted: true
                }
                Repeater {
                    model: feed.filters
                    delegate: TextAction {
                        required property var modelData
                        text: modelData.label
                        badge: String(feed.counts[modelData.count] || 0)
                        selected: NotificationList.category === modelData.key
                        onClicked: NotificationList.category = modelData.key
                    }
                }
            }
            Row {
                id: feedTools
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                spacing: 2
                TextAction {
                    visible: NotificationList.historyEnabled && NotificationHistory.count > 0
                    text: qsTr("History")
                    Accessible.description: qsTr("Notification history (last 24 hours)")
                    onClicked: feed.historyRequested()
                }
                TextAction {
                    visible: feed.count > 0
                    text: qsTr("Clear all")
                    onClicked: NotificationList.dismissAll(feed.phone.deviceId)
                }
            }
        }

        // The desktop hides every app's notifications when they're
        // off or Do Not Disturb is on: say so.
        ActionRow {
            width: parent.width
            visible: !AppController.toastsEnabled && feed.state.state === "available"
            interactive: false
            iconPath: Icons.bell
            tint: Theme.tintAmber
            title: qsTr("Desktop pop-ups are off")
            detail: qsTr("Turn them on in the system's notification settings")
        }
    }

    ListView {
        id: feedList
        anchors.top: feedHead.bottom
        anchors.topMargin: 4
        anchors.bottom: parent.bottom
        x: 8
        width: parent.width - 16
        clip: true
        spacing: 2
        boundsBehavior: Flickable.StopAtBounds
        // Notifications fade in as they arrive and out as they go, and the rest
        // slide over to make room or close the gap.
        add: Transition {
            NumberAnimation {
                property: "opacity"
                from: 0
                to: 1
                duration: Theme.smallIn
                easing.type: Easing.BezierSpline
                easing.bezierCurve: Theme.easeEnter
            }
        }
        remove: Transition {
            NumberAnimation {
                property: "opacity"
                to: 0
                duration: Theme.smallOut
                easing.type: Easing.BezierSpline
                easing.bezierCurve: Theme.easeExit
            }
        }
        displaced: Transition {
            NumberAnimation {
                property: "y"
                duration: Theme.smallIn
                easing.type: Easing.BezierSpline
                easing.bezierCurve: Theme.easeMove
            }
            // A row moved while it was still fading in ends up fully shown.
            NumberAnimation { property: "opacity"; to: 1; duration: Theme.smallIn }
        }
        model: NotificationList
        // An app's row; under an opened one, its latest notifications
        // and what more can be done with them.
        delegate: Item {
            id: feedRow
            required property string kind
            required property string deviceId
            required property string key
            required property string app
            required property string appName
            required property string title
            required property string text
            required property string sub
            required property real when
            required property string iconUrl
            required property string imageUrl
            required property string actions
            required property string replyAction
            required property string replyLabel
            required property string replies
            required property string otpCode
            required property string live
            required property bool ongoing
            required property int groupCount
            required property int groupIndex
            required property bool groupExpanded
            required property string groupSummary
            required property int groupOrdinal
            required property bool showingAll
            width: ListView.view.width
            height: rowLoader.height
            Loader {
                id: rowLoader
                width: parent.width
                sourceComponent: feedRow.kind === "group" ? groupRow : feedRow.kind === "more" ? moreRow : itemRow
            }
            Component {
                id: groupRow
                AppGroupRow {
                    deviceId: feedRow.deviceId
                    app: feedRow.app
                    appName: feedRow.appName
                    iconUrl: feedRow.iconUrl
                    title: feedRow.title
                    text: feedRow.text
                    when: feedRow.when
                    count: feedRow.groupCount
                    expanded: feedRow.groupExpanded
                    clock: feedClock.minutes
                }
            }
            Component {
                id: itemRow
                NotificationItem {
                    deviceId: feedRow.deviceId
                    key: feedRow.key
                    app: feedRow.app
                    appName: feedRow.appName
                    title: feedRow.title
                    text: feedRow.text
                    sub: feedRow.sub
                    when: feedRow.when
                    iconUrl: feedRow.iconUrl
                    imageUrl: feedRow.imageUrl
                    actions: feedRow.actions
                    replyAction: feedRow.replyAction
                    replyLabel: feedRow.replyLabel
                    replies: feedRow.replies
                    otpCode: feedRow.otpCode
                    live: feedRow.live
                    ongoing: feedRow.ongoing
                    groupCount: feedRow.groupCount
                    groupIndex: feedRow.groupIndex
                    groupExpanded: feedRow.groupExpanded
                    groupSummary: feedRow.groupSummary
                    clock: feedClock.minutes
                    selected: feedRow.key === feed.selectedNotification
                    canOpenApp: feed.phone.feature("mirroring.app_windows").state === "available" && feedRow.app.length > 0
                    onSelectRequested: feed.notificationSelected(selected ? "" : feedRow.key)
                    onOpenAppRequested: Mirror.startApp(feedRow.deviceId, feedRow.app,
                                                        feedRow.appName.length > 0 ? feedRow.appName : feedRow.app)
                    onOptionsRequested: feed.appOptionsRequested(feedRow.app, feedRow.appName)
                    onImageClicked: (url) => feed.imageRequested(url, feedRow.title.length > 0 ? feedRow.title : feedRow.appName)
                }
            }
            Component {
                id: moreRow
                Item {
                    height: 32
                    Row {
                        x: 18 + Theme.rowPadding + 28
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 4
                        TextAction {
                            // groupIndex: how many of the group show.
                            visible: feedRow.showingAll || feedRow.groupIndex < feedRow.groupCount
                            text: feedRow.showingAll ? qsTr("Show fewer") : qsTr("Show all %1").arg(feedRow.groupCount)
                            onClicked: NotificationList.showAll(feedRow.app, !feedRow.showingAll)
                        }
                        TextAction {
                            text: qsTr("Clear")
                            Accessible.description: qsTr("Dismiss %1 notifications from %2").arg(feedRow.groupCount).arg(feedRow.appName)
                            onClicked: NotificationList.dismissGroup(feedRow.deviceId, feedRow.app)
                        }
                        TextAction {
                            text: qsTr("Show less")
                            onClicked: NotificationList.toggleGroup(feedRow.app)
                        }
                    }
                }
            }
        }

        TouchpadGlide { view: feedList }
    }

    // Empty: say why, and what turns it on.
    Item {
        anchors.top: feedHead.bottom
        x: 8
        width: parent.width - 16
        height: Theme.rowHeight
        visible: feedList.count === 0
        Txt {
            x: Theme.rowPadding
            anchors.verticalCenter: parent.verticalCenter
            visible: !lockedHint.visible
            muted: true
            text: feed.count > 0
                  ? qsTr("None of these")
                  : feed.state.state === "available"
                    ? qsTr("No notifications")
                    : feed.phone.lastSeen > 0 || feed.phone.online
                      ? qsTr("Notifications unavailable")
                      : qsTr("Connect %1 to see notifications").arg(feed.phone.name)
        }
        LockChip {
            id: lockedHint
            x: Theme.rowPadding
            anchors.verticalCenter: parent.verticalCenter
            visible: feed.count === 0 && label.length > 0
            maxWidth: 260
            feature: feed.state
        }
    }

    // More apps further down: the list fades out and says how many.
    Rectangle {
        anchors.left: feedList.left
        anchors.right: feedList.right
        anchors.bottom: parent.bottom
        height: 56
        visible: feed.moreBelow > 0 && !feedList.atYEnd
        gradient: Gradient {
            GradientStop { position: 0; color: Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0) }
            GradientStop { position: 1; color: Theme.surface }
        }
        Txt {
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 8
            role: "bodySmall"
            muted: true
            text: qsTr("Scroll for %n more app(s)", "", feed.moreBelow)
        }
    }

    // An app's notifications as one row: its icon (the one the phone sent, a
    // glyph until then), name and count, then the newest and when. A click
    // opens it in place.
    component AppGroupRow: FocusScope {
        id: group
        property string deviceId
        property string app
        property string appName
        property string iconUrl
        property string title
        property string text
        property real when
        property int count
        property bool expanded
        // Bumped every minute, so the time stays right.
        property int clock: 0
        readonly property string name: appName.length > 0 ? appName : app
        readonly property string latest: title.length > 0 && text.length > 0
            ? qsTr("%1: %2").arg(title).arg(text.replace(/\s*\n\s*/g, " "))
            : (title.length > 0 ? title : text.replace(/\s*\n\s*/g, " "))
        // A glyph tint of its own, from the app's name, when it has no icon.
        readonly property color tint: {
            const names = ["teal", "blue", "coral", "pink", "green", "lavender", "amber"]
            let h = 0
            for (let i = 0; i < name.length; i++)
                h = (h * 31 + name.charCodeAt(i)) % 997
            return Theme.tint(names[h % names.length])
        }

        implicitHeight: 50
        activeFocusOnTab: true
        Accessible.role: Accessible.Button
        Accessible.name: qsTr("%1, %n notification(s)", "", count).arg(name) + ". " + latest
        Accessible.onPressAction: NotificationList.toggleGroup(group.app)
        Keys.onPressed: (event) => {
            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
                NotificationList.toggleGroup(group.app)
                event.accepted = true
            } else if (event.key === Qt.Key_Delete) {
                NotificationList.dismissGroup(group.deviceId, group.app)
                event.accepted = true
            }
        }

        Rectangle {
            anchors.fill: parent
            radius: Theme.rowRadius
            color: group.expanded || groupHover.hovered ? Theme.raised : "transparent"
            border.width: Theme.focusVisible(group) ? 2 : 0
            border.color: Theme.focusRing
        }
        // On the name's line.
        Item {
            id: groupIcon
            x: Theme.rowPadding
            y: appLabel.y + Math.round((appLabel.height - height) / 2)
            width: 18; height: 18
            Image {
                id: groupImage
                anchors.fill: parent
                source: group.iconUrl
                sourceSize: Qt.size(36, 36)
                smooth: true
                mipmap: true
                visible: status === Image.Ready
            }
            Icon {
                anchors.fill: parent
                visible: groupImage.status !== Image.Ready
                path: Icons.bell
                color: group.tint
            }
        }
        Txt {
            id: appLabel
            anchors.left: groupIcon.right
            anchors.leftMargin: 10
            y: 7
            width: Math.min(implicitWidth, groupTrail.x - x - countBox.width - 16)
            text: group.name
            weight: 500
        }
        Rectangle {
            id: countBox
            anchors.left: appLabel.right
            anchors.leftMargin: 8
            anchors.verticalCenter: appLabel.verticalCenter
            width: countLabel.implicitWidth + 10
            height: 18
            radius: 5
            color: Theme.selection
            Txt {
                id: countLabel
                anchors.centerIn: parent
                text: String(group.count)
                role: "caption"
                muted: true
            }
        }
        Row {
            id: groupTrail
            anchors.right: parent.right
            anchors.rightMargin: 6
            anchors.verticalCenter: appLabel.verticalCenter
            spacing: 4
            // Always there for keyboards and screen readers, shown on hover.
            IconButton {
                anchors.verticalCenter: parent.verticalCenter
                width: 24; height: 24
                iconSize: 14
                iconPath: Icons.close
                label: qsTr("Dismiss %1 notifications from %2").arg(group.count).arg(group.name)
                opacity: groupHover.hovered || activeFocus ? 1 : 0
                onClicked: NotificationList.dismissGroup(group.deviceId, group.app)
            }
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                role: "bodySmall"
                muted: true
                text: feed.words.shortWhen(group.when, group.clock)
            }
        }
        Txt {
            anchors.left: appLabel.left
            anchors.right: parent.right
            anchors.rightMargin: Theme.rowPadding
            anchors.top: appLabel.bottom
            anchors.topMargin: 2
            role: "bodySmall"
            muted: true
            text: group.latest
        }
        HoverHandler { id: groupHover; cursorShape: Qt.PointingHandCursor }
        TapHandler { onTapped: NotificationList.toggleGroup(group.app) }
    }
}
