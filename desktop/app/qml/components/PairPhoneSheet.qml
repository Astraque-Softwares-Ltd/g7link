// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Pairs this PC with a phone's Wireless debugging, using the code the phone
// shows: opened by G7 Link when a phone no longer lets this PC in, or from
// the Apps page. `Mirror.adbPairing` says for which phone, and how it goes.
Sheet {
    id: sheet
    cardWidth: 460

    // Another sheet is open: this one waits behind it.
    property bool blocked: false

    readonly property var asked: {
        try { return JSON.parse(Mirror.adbPairing) || ({}) } catch (e) { return ({}) }
    }
    readonly property string device: asked.device || ""
    readonly property string phase: asked.phase || ""
    readonly property string problem: asked.problem || ""
    readonly property bool busy: phase === "pairing"
    readonly property bool paired: phase === "paired"
    // Stays once the port was needed: the next box may not be found either.
    property bool needsPort: false
    readonly property bool ready: code.text.length === 6 && !busy

    function follow() {
        if (device.length > 0 && !blocked) {
            if (!opened)
                open()
            focusCode()
        } else {
            close()
        }
    }
    function focusCode() {
        if (opened && phase === "code") {
            code.forceActiveFocus(Qt.OtherFocusReason)
            code.input.selectAll()
        }
    }
    function pair() {
        if (ready)
            Mirror.pairAdb(code.text, needsPort ? port.text : "")
    }
    // Only digits fit in a code or a port, however they were pasted.
    function keepDigits(field, length) {
        const digits = field.text.replace(/[^0-9]/g, "").slice(0, length)
        if (digits !== field.text)
            field.text = digits
    }

    onDeviceChanged: {
        code.text = ""
        port.text = ""
        needsPort = false
        follow()
    }
    onBlockedChanged: follow()
    onProblemChanged: if (problem === "noCodeBox") needsPort = true
    onPhaseChanged: focusCode()
    onDismissed: Mirror.closeAdbPairing()
    Component.onCompleted: follow()

    Column {
        width: parent.width
        spacing: 14

        Avatar {
            anchors.horizontalCenter: parent.horizontalCenter
            width: 56; height: 56
            iconPath: sheet.paired ? Icons.check : Icons.phone
            emphasized: true
        }
        Txt {
            objectName: "title"
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            role: "headline"
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            text: sheet.paired ? qsTr("%1 is paired with this PC").arg(sheet.asked.name || "")
                : sheet.asked.known ? qsTr("%1 forgot this PC").arg(sheet.asked.name || "")
                : qsTr("Pair %1 with this PC").arg(sheet.asked.name || "")
        }
        Txt {
            objectName: "why"
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            text: sheet.paired ? qsTr("Elevated is starting on the phone.")
                : sheet.asked.known
                    ? qsTr("Android forgets a paired computer after 7 days. Until you pair it again, this PC can't open the phone's apps in windows or follow its clipboard.")
                    : qsTr("Elevated needs this PC paired with the phone's Wireless debugging, to open its apps in windows and follow its clipboard.")
        }

        Column {
            visible: !sheet.paired
            width: parent.width
            spacing: 6
            Repeater {
                model: [
                    qsTr("On the phone, open Developer options › Wireless debugging."),
                    qsTr("Tap Pair device with pairing code, and leave that box open."),
                    qsTr("Type the 6 digits it shows here."),
                ]
                delegate: Row {
                    id: step
                    required property int index
                    required property string modelData
                    width: parent.width
                    spacing: 10
                    Txt {
                        width: 14
                        muted: true
                        text: String(step.index + 1)
                    }
                    Txt {
                        width: step.width - 24
                        wrapMode: Text.WordWrap
                        elide: Text.ElideNone
                        text: step.modelData
                    }
                }
            }
        }

        Row {
            visible: !sheet.paired
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: 8
            Field {
                id: code
                objectName: "code"
                width: 200
                height: 40
                centered: true
                pixelSize: 18
                enabled: !sheet.busy
                placeholder: qsTr("6-digit code")
                input.inputMethodHints: Qt.ImhDigitsOnly
                onTextChanged: sheet.keepDigits(code, 6)
                onAccepted: sheet.pair()
                Accessible.name: qsTr("Pairing code")
            }
            Field {
                id: port
                objectName: "port"
                visible: sheet.needsPort
                width: 120
                height: 40
                centered: true
                pixelSize: 18
                enabled: !sheet.busy
                placeholder: qsTr("Port")
                input.inputMethodHints: Qt.ImhDigitsOnly
                onTextChanged: sheet.keepDigits(port, 5)
                onAccepted: sheet.pair()
                Accessible.name: qsTr("Pairing port")
            }
        }

        Txt {
            objectName: "status"
            visible: text.length > 0
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            color: sheet.busy ? Theme.surfaceContentVariant : Theme.error
            text: {
                if (sheet.busy)
                    return qsTr("Looking for the code box on the phone…")
                switch (sheet.problem) {
                case "": return ""
                case "wrongCode":
                    return qsTr("The phone refused that code. Type the one it shows now.")
                case "noCodeBox":
                    return port.text.length > 0
                        ? qsTr("The phone's code box isn't open on that port. Open it again, then type its new code and port.")
                        : qsTr("This PC can't find the phone's code box. It closes when you leave that screen: open it again and type the new code. If it's still open, type its port too, the digits after the colon under IP address & Port.")
                case "unreachable":
                    return qsTr("This PC can't reach the phone. Put both on the same Wi-Fi network, then try again.")
                case "missing":
                    return qsTr("This PC has no adb. Install it, then try again.")
                case "invalid":
                    return qsTr("A phone doesn't show a code or port like that. Check them and try again.")
                default:
                    return qsTr("adb couldn't pair with the phone. Try again, or use the cable.")
                }
            }
        }

        Txt {
            visible: !sheet.paired
            width: parent.width
            role: "bodySmall"
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            text: qsTr("No code at hand? Plug the phone into this PC with its cable and allow USB debugging. That does the same.")
        }
        Txt {
            visible: !sheet.paired
            width: parent.width
            role: "bodySmall"
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            text: qsTr("G7 Link then turns off Android's 7-day limit on the phone, so the computers you allow there stay allowed until you remove them.")
        }

        Row {
            visible: !sheet.paired
            anchors.right: parent.right
            spacing: 10
            Button {
                objectName: "notNow"
                variant: "text"
                text: qsTr("Not now")
                onClicked: Mirror.closeAdbPairing()
            }
            Button {
                objectName: "pair"
                text: qsTr("Pair")
                enabled: code.text.length === 6
                busy: sheet.busy
                onClicked: sheet.pair()
            }
        }
    }
}
