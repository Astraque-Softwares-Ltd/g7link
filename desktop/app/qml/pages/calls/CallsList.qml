// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Recent and missed calls, or contacts, with their tabs and search.
Item {
    id: list

    // "recent", "missed" or "contacts".
    required property string tab
    required property var callLog
    required property var contacts
    required property var selectedContact
    // The number in the dialer.
    required property string dialText
    required property string deviceName

    property alias searchText: search.text
    readonly property bool searchFocused: search.input.activeFocus

    signal tabPicked(string tab)
    signal contactPicked(var contact)
    signal numberPicked(string number)
    signal callRequested(string number)
    signal textRequested(string number, string name)

    function focusSearch() { search.input.forceActiveFocus() }

    readonly property string query: search.text.trim().toLocaleLowerCase()

    readonly property var shownCalls: callLog.filter(c => (tab !== "missed" || c.direction === "missed")
        && (query.length === 0 || ((c.name || "") + " " + c.number).toLocaleLowerCase().indexOf(query) >= 0))

    readonly property var shownContacts: query.length === 0 ? contacts
        : contacts.filter(c => {
            const nums = (c.numbers || []).map(n => n.number + " " + (n.label || "")).join(" ")
            return (c.name + " " + nums).toLocaleLowerCase().indexOf(query) >= 0
        })

    // A stable color for a contact.
    function hueOf(name) {
        let h = 0
        for (let i = 0; i < name.length; i++)
            h = (h * 31 + name.charCodeAt(i)) % 360
        return h / 360
    }

    // "Today", "Yesterday", or the date, for call log separators.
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

    // "1:05" or "42s" for a completed call's duration.
    function formatDuration(seconds) {
        if (!seconds || seconds <= 0) return ""
        const h = Math.floor(seconds / 3600)
        const m = Math.floor((seconds % 3600) / 60)
        const s = seconds % 60
        if (h > 0)
            return h + ":" + String(m).padStart(2, "0") + ":" + String(s).padStart(2, "0")
        if (m > 0)
            return m + ":" + String(s).padStart(2, "0")
        return qsTr("%1s").arg(s)
    }

    Item {
        id: listHeader
        x: 8
        y: 8
        width: parent.width - 16
        height: 36
        Row {
            id: tabs
            x: Theme.rowPadding
            anchors.verticalCenter: parent.verticalCenter
            spacing: 4
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                rightPadding: 6
                text: qsTr("Recent")
                role: "label"
                muted: true
            }
            TextAction {
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("All")
                selected: list.tab === "recent"
                onClicked: list.tabPicked("recent")
            }
            TextAction {
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Missed")
                selected: list.tab === "missed"
                onClicked: list.tabPicked("missed")
            }
            TextAction {
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Contacts")
                selected: list.tab === "contacts"
                onClicked: list.tabPicked("contacts")
            }
        }
        // Search: by name or number.
        Field {
            id: search
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            width: Math.max(120, Math.min(240, parent.width - tabs.width - 24))
            height: 28
            iconPath: Icons.search
            placeholder: list.tab === "contacts" ? qsTr("Search contacts") : qsTr("Search calls")
            Keys.onEscapePressed: (event) => {
                event.accepted = search.text.length > 0
                search.text = ""
            }
        }
    }

    // ---- Recent and missed calls ----
    Item {
        anchors.top: listHeader.bottom
        anchors.topMargin: 4
        anchors.bottom: parent.bottom
        x: 8
        width: parent.width - 16
        visible: list.tab !== "contacts"

        Spinner {
            anchors.centerIn: parent
            visible: PhoneCall.logStatus === "loading" && list.callLog.length === 0
        }

        // Call log off, not allowed, or failed.
        Column {
            anchors.centerIn: parent
            width: parent.width - 40
            spacing: 8
            visible: list.callLog.length === 0 && PhoneCall.logStatus !== "loading" && PhoneCall.logStatus !== "ready"
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                weight: 500
                text: PhoneCall.logStatus === "off" ? qsTr("Calls are off for %1").arg(list.deviceName)
                    : PhoneCall.logStatus === "unsupported" ? qsTr("Allow call log on %1").arg(list.deviceName)
                    : PhoneCall.logStatus === "offline" ? qsTr("%1 isn't connected").arg(list.deviceName)
                    : qsTr("Couldn't load recent calls")
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                visible: PhoneCall.logStatus === "off"
                role: "bodySmall"
                muted: true
                text: qsTr("Turn on Calls in Settings")
            }
            Button {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: PhoneCall.logStatus === "failed"
                variant: "tonal"
                size: "sm"
                text: qsTr("Try again")
                onClicked: PhoneCall.refresh()
            }
        }

        ListView {
            id: recentList
            anchors.fill: parent
            visible: list.callLog.length > 0 || PhoneCall.logStatus === "ready"
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: list.shownCalls
            reuseItems: true
            onAtYEndChanged: if (atYEnd && PhoneCall.moreLog && count > 0) PhoneCall.loadOlder()
            delegate: CallRow {
                required property var modelData
                required property int index
                width: recentList.width
                entry: modelData
                previous: index > 0 ? list.shownCalls[index - 1] : null
            }
            footer: Item {
                width: recentList.width
                height: PhoneCall.loadingOlder ? 40 : 0
                Spinner { anchors.centerIn: parent; visible: PhoneCall.loadingOlder }
            }
            Txt {
                anchors.centerIn: parent
                visible: PhoneCall.logStatus === "ready" && list.shownCalls.length === 0
                muted: true
                text: list.query.length > 0 ? qsTr("No matches")
                    : list.tab === "missed" ? qsTr("No missed calls") : qsTr("No recent calls")
            }

            TouchpadGlide { view: recentList }
        }
    }

    // ---- Contacts ----
    Item {
        anchors.top: listHeader.bottom
        anchors.topMargin: 4
        anchors.bottom: parent.bottom
        x: 8
        width: parent.width - 16
        visible: list.tab === "contacts"

        Spinner {
            anchors.centerIn: parent
            visible: PhoneCall.contactsStatus === "loading" && list.contacts.length === 0
        }

        Column {
            anchors.centerIn: parent
            width: parent.width - 40
            spacing: 8
            visible: list.contacts.length === 0 && PhoneCall.contactsStatus !== "loading" && PhoneCall.contactsStatus !== "ready"
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                weight: 500
                text: PhoneCall.contactsStatus === "off" ? qsTr("Contacts are off for %1").arg(list.deviceName)
                    : PhoneCall.contactsStatus === "unsupported" ? qsTr("Allow contacts on %1").arg(list.deviceName)
                    : PhoneCall.contactsStatus === "offline" ? qsTr("%1 isn't connected").arg(list.deviceName)
                    : qsTr("Couldn't load contacts")
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                visible: PhoneCall.contactsStatus === "off"
                role: "bodySmall"
                muted: true
                text: qsTr("Turn on Contacts in Settings")
            }
            Button {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: PhoneCall.contactsStatus === "failed"
                variant: "tonal"
                size: "sm"
                text: qsTr("Try again")
                onClicked: PhoneCall.refresh()
            }
        }

        ListView {
            id: contactList
            anchors.fill: parent
            visible: list.contacts.length > 0 || PhoneCall.contactsStatus === "ready"
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: list.shownContacts
            reuseItems: true
            delegate: ContactRow {
                required property var modelData
                required property int index
                width: contactList.width
                contact: modelData
                previous: index > 0 ? list.shownContacts[index - 1] : null
            }
            Txt {
                anchors.centerIn: parent
                visible: PhoneCall.contactsStatus === "ready" && list.shownContacts.length === 0
                muted: true
                text: list.query.length > 0 ? qsTr("No matches") : qsTr("No contacts")
            }

            TouchpadGlide { view: contactList }
        }
    }

    // ---- A call in the log ----
    component CallRow: Column {
        id: row
        property var entry
        property var previous: null
        readonly property bool newDay: !previous || new Date(previous.date).toDateString() !== new Date(entry.date).toDateString()
        readonly property bool missed: entry.direction === "missed"
        readonly property string displayName: (entry.name && entry.name.length > 0) ? entry.name : entry.number
        readonly property string durText: list.formatDuration(entry.duration)
        readonly property string dirLabel: entry.direction === "missed" ? qsTr("Missed")
            : entry.direction === "outgoing" ? qsTr("Outgoing")
            : entry.direction === "rejected" ? qsTr("Declined")
            : qsTr("Incoming")

        SectionLabel {
            width: row.width
            visible: row.newDay
            text: row.newDay ? list.dayLabel(row.entry.date) : ""
        }
        ActionRow {
            id: callRow
            width: row.width
            iconPath: row.missed ? Icons.callMissed
                : row.entry.direction === "outgoing" ? Icons.callOutgoing : Icons.callIncoming
            tint: row.missed || row.entry.direction === "rejected" ? Theme.tintRed
                : row.entry.direction === "outgoing" ? Theme.tintBlue : Theme.tintTeal
            title: row.displayName
            strong: true
            titleColor: row.missed ? Theme.tintRed : Theme.surfaceContent
            detail: row.durText.length > 0 ? row.dirLabel + " · " + row.durText : row.dirLabel
            meta: list.shortTime(row.entry.date)
            selected: list.dialText.trim().length > 0 && list.dialText.trim() === row.entry.number
            accessibleName: row.displayName + ", " + row.dirLabel + ", " + list.shortTime(row.entry.date)
            onClicked: list.numberPicked(row.entry.number)
            IconButton {
                visible: callRow.hovered || callRow.selected
                iconPath: Icons.messages
                iconColor: Theme.tintBlue
                label: qsTr("Text %1").arg(row.displayName)
                onClicked: list.textRequested(row.entry.number, row.entry.name || "")
            }
            IconButton {
                enabled: PhoneCall.canDial && !PhoneCall.dialing && row.entry.number.length > 0
                iconPath: Icons.call
                iconColor: Theme.tintTeal
                label: qsTr("Call %1").arg(row.displayName)
                onClicked: {
                    list.numberPicked(row.entry.number)
                    list.callRequested(row.entry.number)
                }
            }
        }
    }

    // ---- A contact ----
    component ContactRow: Column {
        id: crow
        property var contact
        property var previous: null
        readonly property var primaryEntry: (contact.numbers && contact.numbers.length > 0) ? contact.numbers[0] : null
        readonly property string primaryNumber: primaryEntry ? primaryEntry.number : ""
        readonly property string primaryLabel: primaryEntry && primaryEntry.label ? primaryEntry.label : ""
        // "Favorites" / "Contacts" when not filtering.
        readonly property bool showSection: list.query.length === 0
            && (!previous || previous.starred !== contact.starred)

        function pickContact() {
            list.contactPicked(contact)
            if (primaryNumber.length > 0)
                list.numberPicked(primaryNumber)
        }

        SectionLabel {
            width: crow.width
            visible: crow.showSection
            text: crow.contact.starred ? qsTr("Favorites") : qsTr("Contacts")
        }
        ActionRow {
            id: contactRow
            width: crow.width
            title: crow.contact.name
            strong: true
            detail: {
                const parts = []
                if (crow.primaryLabel.length > 0)
                    parts.push(crow.primaryLabel)
                if (crow.primaryNumber.length > 0)
                    parts.push(crow.primaryNumber)
                const extra = (crow.contact.numbers ? crow.contact.numbers.length : 0) - 1
                if (extra > 0)
                    parts.push(qsTr("+%1 more").arg(extra))
                return parts.join(" · ")
            }
            selected: list.selectedContact !== null && list.selectedContact.id === crow.contact.id
            accessibleName: crow.contact.name + (crow.primaryNumber.length > 0 ? ", " + crow.primaryNumber : "")
            onClicked: crow.pickContact()
            leading: Item {
                width: 24; height: 24
                RoundedImage {
                    anchors.fill: parent
                    radius: width / 2
                    visible: (crow.contact.photo || "").length > 0 && status === Image.Ready
                    source: crow.contact.photo || ""
                    sourceSize: Qt.size(48, 48)
                    fillMode: Image.PreserveAspectCrop
                }
                Avatar {
                    anchors.fill: parent
                    visible: (crow.contact.photo || "").length === 0
                    name: crow.contact.name
                    hue: list.hueOf(crow.contact.name)
                }
            }
            Icon {
                visible: !!crow.contact.starred
                width: 14; height: 14
                path: Icons.star
                color: Theme.tintAmber
            }
            IconButton {
                visible: crow.primaryNumber.length > 0 && (contactRow.hovered || contactRow.selected)
                iconPath: Icons.messages
                iconColor: Theme.tintBlue
                label: qsTr("Text %1").arg(crow.contact.name)
                onClicked: list.textRequested(crow.primaryNumber, crow.contact.name)
            }
            IconButton {
                visible: crow.primaryNumber.length > 0
                enabled: PhoneCall.canDial && !PhoneCall.dialing
                iconPath: Icons.call
                iconColor: Theme.tintTeal
                label: qsTr("Call %1").arg(crow.contact.name)
                onClicked: {
                    list.numberPicked(crow.primaryNumber)
                    list.callRequested(crow.primaryNumber)
                }
            }
        }
    }
}
