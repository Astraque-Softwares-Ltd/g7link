// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The active call, a picked contact and the dialer.
Flickable {
    id: aside

    required property string deviceId
    required property var sims
    required property var selectedContact
    required property real contactHue
    // The contact whose number is in the dialer: { name, label }.
    required property var dialMatchedContact

    property alias dialText: dialInput.text
    readonly property bool dialFocused: dialInput.activeFocus

    signal contactClosed()
    signal callRequested(string number)
    signal textRequested(string number, string name)

    contentHeight: asideColumn.height + 40
    boundsBehavior: Flickable.StopAtBounds
    clip: true

    Rectangle {
        width: 1
        height: Math.max(aside.height, aside.contentHeight)
        color: Theme.line
    }

    Column {
        id: asideColumn
        x: 20
        y: 20
        width: aside.width - 40
        spacing: 14

        // The call in progress on the phone.
        CallCard {
            width: parent.width
            visible: PhoneCall.active && PhoneCall.device === aside.deviceId
        }

        // A picked contact: each number, to copy, text or call.
        Column {
            width: parent.width
            visible: aside.selectedContact !== null
            spacing: 2
            Item {
                width: parent.width
                height: 36
                Item {
                    id: detailFace
                    width: 28; height: 28
                    anchors.verticalCenter: parent.verticalCenter
                    RoundedImage {
                        anchors.fill: parent
                        radius: width / 2
                        visible: (aside.selectedContact ? aside.selectedContact.photo || "" : "").length > 0 && status === Image.Ready
                        source: aside.selectedContact ? aside.selectedContact.photo || "" : ""
                        sourceSize: Qt.size(56, 56)
                        fillMode: Image.PreserveAspectCrop
                    }
                    Avatar {
                        anchors.fill: parent
                        visible: !aside.selectedContact || (aside.selectedContact.photo || "").length === 0
                        name: aside.selectedContact ? aside.selectedContact.name : ""
                        hue: aside.contactHue
                    }
                }
                Txt {
                    anchors.left: detailFace.right
                    anchors.leftMargin: 10
                    anchors.right: detailStar.visible ? detailStar.left : closeDetail.left
                    anchors.rightMargin: 6
                    anchors.verticalCenter: parent.verticalCenter
                    text: aside.selectedContact ? aside.selectedContact.name : ""
                    weight: 500
                }
                Icon {
                    id: detailStar
                    anchors.right: closeDetail.left
                    anchors.rightMargin: 4
                    anchors.verticalCenter: parent.verticalCenter
                    visible: !!(aside.selectedContact && aside.selectedContact.starred)
                    width: 14; height: 14
                    path: Icons.star
                    color: Theme.tintAmber
                }
                IconButton {
                    id: closeDetail
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    iconPath: Icons.close
                    label: qsTr("Close contact")
                    onClicked: aside.contactClosed()
                }
            }
            Repeater {
                model: aside.selectedContact ? (aside.selectedContact.numbers || []) : []
                delegate: ActionRow {
                    id: numRow
                    required property var modelData
                    width: parent.width
                    interactive: false
                    title: modelData.number
                    detail: modelData.label || ""
                    IconButton {
                        iconPath: Icons.copy
                        label: qsTr("Copy number")
                        doneLabel: qsTr("Copied")
                        onClicked: {
                            PhoneCall.copy(numRow.modelData.number)
                            flashDone()
                        }
                    }
                    IconButton {
                        iconPath: Icons.messages
                        iconColor: Theme.tintBlue
                        label: qsTr("Text %1").arg(numRow.modelData.number)
                        onClicked: aside.textRequested(numRow.modelData.number, aside.selectedContact ? aside.selectedContact.name : "")
                    }
                    IconButton {
                        iconPath: Icons.call
                        iconColor: Theme.tintTeal
                        enabled: PhoneCall.canDial && !PhoneCall.dialing
                        label: qsTr("Call %1").arg(numRow.modelData.number)
                        onClicked: {
                            dialInput.text = numRow.modelData.number
                            aside.callRequested(numRow.modelData.number)
                        }
                    }
                }
            }
        }

        // Number or name to call.
        Rectangle {
            width: parent.width
            height: dialMatch.visible ? 56 : 42
            radius: Theme.rowRadius
            color: Theme.raised
            border.width: dialInput.activeFocus ? 1 : 0
            border.color: Theme.focusRing

            Column {
                anchors.left: parent.left
                anchors.leftMargin: 36
                anchors.right: parent.right
                anchors.rightMargin: 36
                anchors.verticalCenter: parent.verticalCenter
                spacing: 2

                TextInput {
                    id: dialInput
                    width: parent.width
                    horizontalAlignment: TextInput.AlignHCenter
                    font.family: Theme.fontUi
                    font.pixelSize: 16
                    color: Theme.surfaceContent
                    selectionColor: Theme.selection
                    selectedTextColor: Theme.surfaceContent
                    inputMethodHints: Qt.ImhDialableCharactersOnly
                    clip: true
                    Accessible.name: qsTr("Phone number to call")
                    Keys.onReturnPressed: aside.callRequested(dialInput.text)
                    Keys.onEnterPressed: aside.callRequested(dialInput.text)
                    Txt {
                        anchors.centerIn: parent
                        visible: dialInput.text.length === 0
                        muted: true
                        size: 16
                        text: qsTr("Number")
                    }
                }
                Txt {
                    id: dialMatch
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    visible: aside.dialMatchedContact !== null
                    role: "bodySmall"
                    color: Theme.tintTeal
                    text: aside.dialMatchedContact
                        ? (aside.dialMatchedContact.label.length > 0
                            ? aside.dialMatchedContact.name + " · " + aside.dialMatchedContact.label
                            : aside.dialMatchedContact.name)
                        : ""
                }
            }
            IconButton {
                anchors.right: parent.right
                anchors.rightMargin: 4
                anchors.verticalCenter: parent.verticalCenter
                visible: dialInput.text.length > 0
                iconPath: Icons.backspace
                label: qsTr("Backspace")
                onClicked: dialInput.text = dialInput.text.slice(0, -1)
            }
        }

        // 3×4 keypad. In a call a key is a tone (a PIN, say), not a digit
        // left in the number box.
        Grid {
            width: parent.width
            columns: 3
            columnSpacing: 6
            rowSpacing: 6
            Repeater {
                model: [
                    { digit: "1", sub: "" }, { digit: "2", sub: "ABC" }, { digit: "3", sub: "DEF" },
                    { digit: "4", sub: "GHI" }, { digit: "5", sub: "JKL" }, { digit: "6", sub: "MNO" },
                    { digit: "7", sub: "PQRS" }, { digit: "8", sub: "TUV" }, { digit: "9", sub: "WXYZ" },
                    { digit: "*", sub: "" }, { digit: "0", sub: "+" }, { digit: "#", sub: "" }
                ]
                delegate: Rectangle {
                    id: padKey
                    required property var modelData
                    width: (asideColumn.width - 12) / 3
                    height: 46
                    radius: Theme.rowRadius
                    activeFocusOnTab: true
                    color: padTap.pressed ? Theme.selection : (padHover.hovered ? Theme.selection : Theme.raised)
                    border.width: Theme.focusVisible(padKey) ? 2 : 0
                    border.color: Theme.focusRing

                    function tapDigit(ch) {
                        if (PhoneCall.active && PhoneCall.controls)
                            PhoneCall.press(ch)
                        else
                            dialInput.text = dialInput.text + ch
                    }

                    Keys.onPressed: (event) => {
                        if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
                            tapDigit(modelData.digit)
                            event.accepted = true
                        }
                    }

                    Accessible.role: Accessible.Button
                    Accessible.name: modelData.sub.length > 0 ? modelData.digit + " " + modelData.sub : modelData.digit
                    Accessible.onPressAction: tapDigit(modelData.digit)

                    Column {
                        anchors.centerIn: parent
                        Txt {
                            anchors.horizontalCenter: parent.horizontalCenter
                            size: 17
                            text: padKey.modelData.digit
                        }
                        Txt {
                            anchors.horizontalCenter: parent.horizontalCenter
                            height: 13
                            role: "caption"
                            size: 10
                            muted: true
                            text: padKey.modelData.sub
                        }
                    }
                    HoverHandler { id: padHover; cursorShape: Qt.PointingHandCursor }
                    TapHandler {
                        id: padTap
                        onTapped: padKey.tapDigit(padKey.modelData.digit)
                        onLongPressed: {
                            if (padKey.modelData.digit === "0")
                                padKey.tapDigit("+")
                        }
                    }
                }
            }
        }

        // Call: teal, the color of calls.
        Rectangle {
            id: callButton
            readonly property bool usable: dialInput.text.trim().length > 0 && PhoneCall.canDial && !PhoneCall.dialing
            width: parent.width
            height: 40
            radius: Theme.rowRadius
            color: Theme.tintTeal
            opacity: usable ? 1 : 0.38
            activeFocusOnTab: usable
            Accessible.role: Accessible.Button
            Accessible.name: callLabel.text
            Accessible.onPressAction: if (usable) aside.callRequested(dialInput.text)
            Keys.onPressed: (event) => {
                if (callButton.usable && (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space)) {
                    aside.callRequested(dialInput.text)
                    event.accepted = true
                }
            }
            Rectangle {
                anchors.fill: parent
                radius: parent.radius
                color: Theme.surface
                opacity: callMouse.pressed ? 0.16 : (callMouse.containsMouse && callButton.usable ? 0.08 : 0)
            }
            Row {
                anchors.centerIn: parent
                spacing: 8
                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 16; height: 16
                    path: Icons.call
                    color: Theme.surface
                }
                Txt {
                    id: callLabel
                    anchors.verticalCenter: parent.verticalCenter
                    text: PhoneCall.dialing ? qsTr("Calling…") : qsTr("Call")
                    weight: 500
                    color: Theme.surface
                }
            }
            Rectangle {
                anchors.fill: parent
                anchors.margins: -3
                radius: parent.radius + 3
                color: "transparent"
                border.width: 2
                border.color: Theme.focusRing
                visible: Theme.focusVisible(callButton)
            }
            MouseArea {
                id: callMouse
                anchors.fill: parent
                enabled: callButton.usable
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: aside.callRequested(dialInput.text)
            }
        }

        Row {
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: 6
            TextAction {
                iconPath: Icons.messages
                iconColor: Theme.tintBlue
                text: qsTr("Text")
                enabled: dialInput.text.trim().length > 0
                onClicked: aside.textRequested(dialInput.text, aside.dialMatchedContact ? aside.dialMatchedContact.name : "")
            }
            TextAction {
                visible: dialInput.text.length > 0
                iconPath: Icons.close
                iconColor: Theme.surfaceContentVariant
                text: qsTr("Clear")
                onClicked: dialInput.text = ""
            }
        }

        Txt {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            role: "bodySmall"
            muted: true
            text: qsTr("Rings on your phone")
        }

        // Which SIM calls go out on, when the phone has more than one
        // (otherwise Android asks on the phone, where nobody sees it).
        Column {
            width: parent.width
            visible: aside.sims.length > 1 && PhoneCall.canDial
            spacing: 4
            SectionLabel {
                width: parent.width
                text: qsTr("Call with")
            }
            Segmented {
                options: aside.sims.map(s => ({ value: s.id, label: s.label }))
                value: PhoneCall.sim
                onPicked: (v) => PhoneCall.chooseSim(v)
            }
        }

        LockChip {
            anchors.horizontalCenter: parent.horizontalCenter
            readonly property var dialFeature: AppController.capsRevision >= 0 && aside.deviceId.length > 0
                ? AppController.featureState(aside.deviceId, "calls.dial") : ({})
            visible: !PhoneCall.canDial && label.length > 0
            feature: dialFeature
        }

        // Bluetooth call audio on this PC.
        Column {
            width: parent.width
            visible: !PhoneCall.active && PhoneCall.hfpDetail.length > 0
            spacing: 2
            ActionRow {
                width: parent.width
                interactive: false
                iconPath: Icons.speaker
                tint: PhoneCall.hfpConnected ? Theme.tintTeal : Theme.surfaceContentVariant
                title: PhoneCall.hfpConnected ? qsTr("PC call audio connected")
                    : PhoneCall.hfpAvailable ? qsTr("PC call audio ready")
                    : qsTr("PC call audio (Bluetooth)")
            }
            Txt {
                x: Theme.rowPadding
                width: parent.width - 2 * Theme.rowPadding
                role: "bodySmall"
                muted: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
                text: PhoneCall.hfpDetail
            }
            Row {
                x: Theme.rowPadding - 8
                TextAction {
                    visible: !PhoneCall.hfpConnected
                    enabled: !PhoneCall.hfpConnecting
                    text: PhoneCall.hfpConnecting ? qsTr("Connecting…")
                        : PhoneCall.hfpAvailable ? qsTr("Connect PC audio") : qsTr("Open Bluetooth settings")
                    onClicked: {
                        if (PhoneCall.hfpAvailable)
                            PhoneCall.connectPcAudio()
                        else
                            PhoneCall.openBluetoothSettings()
                    }
                }
                // The Bluetooth device taken to be this phone is someone else's.
                TextAction {
                    visible: PhoneCall.hfpFound && !PhoneCall.hfpConnecting
                    text: qsTr("Not this device")
                    onClicked: PhoneCall.notThisDevice()
                }
            }
        }
    }

    TouchpadGlide { view: aside }
}
