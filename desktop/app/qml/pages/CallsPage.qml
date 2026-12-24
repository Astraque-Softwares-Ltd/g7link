// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Calls: recent calls (all or missed) and contacts on the left, the active
// call and a dialer on the right. Audio stays on the phone; calls and texts
// started here go through the phone.
Item {
    id: page
    property bool active: false
    // The phone shown (the one on Home).
    property string deviceId
    property string deviceName
    // "recent", "missed" or "contacts".
    property string tab: "recent"
    // Contact shown above the keypad when picked from the list.
    property var selectedContact: null

    signal textRequested(string number, string name)

    readonly property var callLog: { try { return JSON.parse(PhoneCall.callLog) } catch (e) { return [] } }
    readonly property var contacts: { try { return JSON.parse(PhoneCall.contacts) } catch (e) { return [] } }
    readonly property var sims: { try { return JSON.parse(PhoneCall.sims || "[]") } catch (e) { return [] } }

    // The number Enter calls: the one in the dialer, or else the latest call.
    readonly property string callBackNumber: aside.dialText.trim().length > 0 ? aside.dialText.trim()
        : (callLog.length > 0 ? callLog[0].number : "")
    readonly property bool canCall: callBackNumber.length > 0 && PhoneCall.canDial && !PhoneCall.dialing
    readonly property bool typing: aside.dialFocused || list.searchFocused

    // ---- Footer and Actions (Ctrl B) ----
    readonly property string footerLabel: qsTr("Calls")
    readonly property var primaryAction: ({
        label: aside.dialText.trim().length > 0 ? qsTr("Call") : qsTr("Call back"),
        keys: "Enter",
        run: () => page.placeCall(page.callBackNumber)
    })
    readonly property var screenActions: {
        const list = [
            { label: aside.dialText.trim().length > 0 ? qsTr("Call %1").arg(aside.dialText.trim()) : qsTr("Call back"),
              detail: page.callBackNumber, icon: Icons.call, tint: Theme.tintTeal, keys: "Enter",
              enabled: page.canCall, run: () => page.placeCall(page.callBackNumber) },
            { label: qsTr("Text this number"), detail: page.callBackNumber, icon: Icons.messages, tint: Theme.tintBlue,
              enabled: page.callBackNumber.length > 0,
              run: () => page.startText(page.callBackNumber, page.dialMatchedContact ? page.dialMatchedContact.name : "") },
            { label: qsTr("All calls"), icon: Icons.history, tint: Theme.tintTeal, checked: page.tab === "recent",
              run: () => { page.tab = "recent" } },
            { label: qsTr("Missed calls"), icon: Icons.callMissed, tint: Theme.tintRed, checked: page.tab === "missed",
              run: () => { page.tab = "missed" } },
            { label: qsTr("Contacts"), icon: Icons.person, tint: Theme.tintTeal, checked: page.tab === "contacts",
              run: () => { page.tab = "contacts" } },
            { label: qsTr("Search"), icon: Icons.search, keys: "Ctrl F", run: () => list.focusSearch() },
            { label: qsTr("Clear number"), icon: Icons.close, enabled: aside.dialText.length > 0,
              run: () => { aside.dialText = "" } },
            { label: qsTr("Refresh"), icon: Icons.refresh,
              enabled: PhoneCall.logStatus !== "loading" && PhoneCall.contactsStatus !== "loading",
              run: () => PhoneCall.refresh() }
        ]
        if (PhoneCall.moreLog)
            list.push({ label: qsTr("Load older calls"), icon: Icons.history, enabled: !PhoneCall.loadingOlder,
                        run: () => PhoneCall.loadOlder() })
        for (const s of page.sims)
            list.push({ label: qsTr("Call with %1").arg(s.label), icon: Icons.signal, checked: PhoneCall.sim === s.id,
                        enabled: PhoneCall.canDial, run: () => PhoneCall.chooseSim(s.id) })
        if (!PhoneCall.hfpConnected && PhoneCall.hfpDetail.length > 0)
            list.push(PhoneCall.hfpAvailable
                ? { label: PhoneCall.hfpConnecting ? qsTr("Connecting…") : qsTr("Connect PC audio"), icon: Icons.speaker,
                    tint: Theme.tintTeal, enabled: !PhoneCall.hfpConnecting, run: () => PhoneCall.connectPcAudio() }
                : { label: qsTr("Open Bluetooth settings"), icon: Icons.bluetooth, tint: Theme.tintBlue,
                    run: () => PhoneCall.openBluetoothSettings() })
        return list
    }

    // Digits for matching a typed number to a contact.
    function digits(s) {
        const d = (s || "").replace(/\D/g, "")
        return d.length > 9 ? d.slice(d.length - 9) : d
    }

    // Contact matching the number currently in the dialer, if any.
    readonly property var dialMatchedContact: {
        const d = digits(aside.dialText)
        if (d.length < 3) return null
        for (let i = 0; i < contacts.length; i++) {
            const c = contacts[i]
            const nums = c.numbers || []
            for (let j = 0; j < nums.length; j++) {
                if (digits(nums[j].number) === d)
                    return { name: c.name, label: nums[j].label || "" }
            }
        }
        return null
    }

    function placeCall(number) {
        const n = (number || "").trim()
        if (n.length === 0 || !PhoneCall.canDial || PhoneCall.dialing)
            return
        PhoneCall.dial(n)
    }

    function startText(number, name) {
        const n = (number || "").trim()
        if (n.length === 0)
            return
        page.textRequested(n, name || "")
    }

    function consumePendingDial() {
        if (AppController.pendingDial.length > 0) {
            aside.dialText = AppController.pendingDial
            AppController.pendingDial = ""
        }
    }

    function load() {
        if (active && deviceId.length > 0)
            PhoneCall.open(deviceId)
        consumePendingDial()
    }

    Connections {
        target: AppController
        function onPendingDialChanged() { page.consumePendingDial() }
    }

    onActiveChanged: if (active) load()
    Component.onCompleted: load()
    onDeviceIdChanged: {
        selectedContact = null
        // Another phone's contacts: the last search doesn't apply. A typed
        // number stays, to call it from this phone.
        list.searchText = ""
        load()
    }

    visible: active

    Shortcut {
        sequences: [StandardKey.Find]
        enabled: page.active && page.deviceId.length > 0
        onActivated: list.focusSearch()
    }
    Shortcut {
        sequence: "Esc"
        enabled: page.active && (page.selectedContact !== null || list.searchText.length > 0)
        onActivated: {
            if (list.searchText.length > 0)
                list.searchText = ""
            else
                page.selectedContact = null
        }
    }
    Shortcut {
        sequences: ["Return", "Enter"]
        enabled: page.active && !page.typing && page.canCall
        onActivated: page.placeCall(page.callBackNumber)
    }

    readonly property bool phoneOffline: page.deviceId.length === 0
        || (PhoneCall.logStatus === "offline" && PhoneCall.contactsStatus === "offline"
            && page.callLog.length === 0 && page.contacts.length === 0)

    // ---- No phone paired, or phone offline with nothing cached ----
    Column {
        anchors.centerIn: parent
        width: Math.min(parent.width - 32, 380)
        spacing: 8
        visible: page.phoneOffline
        Icon {
            anchors.horizontalCenter: parent.horizontalCenter
            width: 28; height: 28
            path: Icons.call
            color: Theme.tintTeal
        }
        Txt {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            weight: 500
            text: page.deviceId.length === 0 ? qsTr("No phone paired")
                : qsTr("%1 isn't connected").arg(page.deviceName)
        }
    }

    // ---- Recent calls and contacts ----
    CallsList {
        id: list
        visible: !page.phoneOffline
        anchors.left: parent.left
        anchors.right: aside.left
        height: parent.height
        tab: page.tab
        callLog: page.callLog
        contacts: page.contacts
        selectedContact: page.selectedContact
        dialText: aside.dialText
        deviceName: page.deviceName
        onTabPicked: (tab) => { page.tab = tab }
        onContactPicked: (contact) => { page.selectedContact = contact }
        onNumberPicked: (number) => { aside.dialText = number }
        onCallRequested: (number) => page.placeCall(number)
        onTextRequested: (number, name) => page.startText(number, name)
    }

    // ---- Right column: the active call, a picked contact and the dialer ----
    CallsSide {
        id: aside
        visible: !page.phoneOffline
        anchors.right: parent.right
        width: page.phoneOffline ? 0 : Math.min(Theme.columnWidth + 20, Math.max(260, page.width * 0.4))
        height: parent.height
        deviceId: page.deviceId
        sims: page.sims
        selectedContact: page.selectedContact
        contactHue: page.selectedContact ? list.hueOf(page.selectedContact.name) : -1
        dialMatchedContact: page.dialMatchedContact
        onContactClosed: page.selectedContact = null
        onCallRequested: (number) => page.placeCall(number)
        onTextRequested: (number, name) => page.startText(number, name)
    }

    Rectangle {
        anchors.fill: parent
        anchors.margins: 4
        radius: Theme.rowRadius
        color: "transparent"
        border.width: 2
        border.color: Theme.focusRing
        visible: opacity > 0
        opacity: AppController.highlightTarget === "calls:main" ? 1.0 : 0.0
        Behavior on opacity { NumberAnimation { duration: Theme.fadeFast } }
    }
}
