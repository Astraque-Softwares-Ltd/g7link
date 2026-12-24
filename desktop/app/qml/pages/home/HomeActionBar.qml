// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Over a phone on Home: what's done with it most, and the box to type on it.
Item {
    id: actionBar

    required property HomeDevice phone
    required property HomeText words
    readonly property bool typeBoxFocused: remoteKeyCapture.activeFocus

    signal sendFilesRequested()
    signal typingToggled()

    function focusTypeBox() { remoteKeyCapture.forceActiveFocus() }

    height: barColumn.height + 20
    // A feature an action needs, when clicking it greyed out asks why.
    property var lockFeature: ({})
    function showLock(f) { lockFeature = lockFeature === f ? ({}) : f }

    Column {
        id: barColumn
        x: 12
        y: 10
        width: parent.width - 24
        spacing: 8
        Flow {
            width: parent.width
            spacing: 4
            Accessible.role: Accessible.ToolBar
            Accessible.name: qsTr("Actions")
            BarAction {
                label: actionBar.phone.mirroring ? qsTr("Mirroring") : qsTr("Mirror screen")
                iconPath: Icons.mirror
                tint: Theme.tintLavender
                keys: "Ctrl M"
                available: actionBar.phone.usable("mirroring.view")
                active: actionBar.phone.mirroring
                onTriggered: actionBar.phone.mirror()
                onLockedClicked: actionBar.showLock(actionBar.phone.feature("mirroring.view"))
            }
            BarAction {
                label: qsTr("Send files")
                iconPath: Icons.send
                tint: Theme.tintAmber
                available: actionBar.phone.usable("files.send", true)
                onTriggered: actionBar.sendFilesRequested()
                onLockedClicked: actionBar.showLock(actionBar.phone.feature("files.send"))
            }
            BarAction {
                label: qsTr("Send clipboard")
                iconPath: Icons.clipboard
                tint: Theme.tintCoral
                available: actionBar.phone.usable("clipboard.pc_to_phone", true)
                onTriggered: AppController.sendClipboard(actionBar.phone.deviceId)
                onLockedClicked: actionBar.showLock(actionBar.phone.feature("clipboard.pc_to_phone"))
            }
            BarAction {
                label: AppController.continuityCameraBusy ? qsTr("Cancel photo") : qsTr("Take photo")
                iconPath: AppController.continuityCameraBusy ? Icons.close : Icons.camera
                tint: Theme.tintBlue
                keys: AppController.continuityCameraBusy ? "" : actionBar.words.keycap(Preferences.continuityPhotoHotkey)
                available: AppController.continuityCameraBusy || actionBar.phone.usable("camera.continuity", true)
                active: AppController.continuityCameraBusy
                onTriggered: {
                    if (AppController.continuityCameraBusy)
                        AppController.cancelContinuityCamera()
                    else
                        AppController.startContinuityCamera("photo")
                }
                onLockedClicked: actionBar.showLock(actionBar.phone.feature("camera.continuity"))
            }
            BarAction {
                label: actionBar.phone.typingHere ? qsTr("Stop typing") : qsTr("Type on phone")
                iconPath: Icons.keyboard
                tint: Theme.tintPink
                // Starts whenever the phone is connected; the phone says if it needs more.
                available: actionBar.phone.online
                active: actionBar.phone.typingHere
                onTriggered: actionBar.typingToggled()
                onLockedClicked: actionBar.showLock(actionBar.phone.feature("mirroring.control"))
            }
            BarAction {
                label: actionBar.phone.ringing ? qsTr("Stop ringing") : qsTr("Find phone")
                iconPath: Icons.ring
                tint: Theme.tintRed
                available: actionBar.phone.usable("device.find_phone")
                active: actionBar.phone.ringing
                onTriggered: actionBar.phone.findPhone()
                onLockedClicked: actionBar.showLock(actionBar.phone.feature("device.find_phone"))
            }
        }
        // Why an action can't run yet, after clicking it.
        LockChip {
            visible: label.length > 0
            feature: actionBar.lockFeature
            maxWidth: parent.width
        }
        // The phone's camera at work.
        Txt {
            width: parent.width
            visible: AppController.continuityCameraBusy && AppController.continuityCameraStatus.length > 0
            role: "bodySmall"
            muted: true
            text: AppController.continuityCameraStatus
        }

        // While typing: the box the keys go through.
        Rectangle {
            id: remoteKeyCapture
            width: parent.width
            height: actionBar.phone.typingHere ? 40 : 0
            visible: height > 0
            radius: Theme.rowRadius
            color: Theme.raised
            border.width: activeFocus ? 1 : 0
            border.color: Theme.focusRing
            activeFocusOnTab: actionBar.phone.typingHere
            // Screen readers can find and focus the box the keys go through.
            Accessible.role: Accessible.EditableText
            Accessible.name: qsTr("Type on phone")
            Accessible.focusable: true
            onVisibleChanged: if (visible) forceActiveFocus()

            QtObject {
                id: typeBox
                property string lastSent: ""
                // What's been typed lately, as it would read rather than key by key.
                property string typed: ""
                function sentText(text) {
                    typed = (typed + text).slice(-40)
                    lastSent = typed
                }
                function sentKey(name) {
                    if (name === "backspace" && typed.length > 0) {
                        const chars = Array.from(typed)
                        chars.pop()
                        typed = chars.join("")
                        if (typed.length > 0) {
                            lastSent = typed
                            return
                        }
                    }
                    typed = ""
                    lastSent = name
                }
            }
            Connections {
                target: actionBar.phone
                function onTypingHereChanged() {
                    if (!actionBar.phone.typingHere) {
                        typeBox.lastSent = ""
                        typeBox.typed = ""
                    }
                }
            }

            Keys.onPressed: (event) => {
                if (event.key === Qt.Key_Escape) {
                    Mirror.stopKeyboard()
                    event.accepted = true
                    return
                }
                if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_V) {
                    Mirror.keyboardPaste(actionBar.phone.deviceId)
                    typeBox.lastSent = qsTr("Clipboard")
                    event.accepted = true
                    return
                }
                let keyName = ""
                switch (event.key) {
                case Qt.Key_Return:
                case Qt.Key_Enter: keyName = "enter"; break
                case Qt.Key_Backspace: keyName = "backspace"; break
                case Qt.Key_Delete: keyName = "delete"; break
                case Qt.Key_Left: keyName = "left"; break
                case Qt.Key_Right: keyName = "right"; break
                case Qt.Key_Up: keyName = "up"; break
                case Qt.Key_Down: keyName = "down"; break
                case Qt.Key_Tab: keyName = "tab"; break
                default: break
                }
                if (keyName.length > 0) {
                    Mirror.keyboardPress(actionBar.phone.deviceId, keyName)
                    typeBox.sentKey(keyName)
                    event.accepted = true
                    return
                }
                const edit = (event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.ShiftModifier | Qt.MetaModifier))
                    === Qt.ControlModifier
                    ? ({ [Qt.Key_C]: "copy", [Qt.Key_X]: "cut", [Qt.Key_A]: "select_all" })[event.key] : undefined
                if (edit !== undefined) {
                    Mirror.keyboardPress(actionBar.phone.deviceId, edit)
                    event.accepted = true
                    return
                }
                if (event.text && event.text.length > 0 && event.text.charCodeAt(0) >= 32
                        && (!(event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier))
                            // AltGr (@ on a French keyboard, say) can arrive as Ctrl+Alt.
                            // A plain letter, digit or space with Ctrl+Alt is a shortcut:
                            // Qt gives Ctrl+Alt+2 the text "2" even without AltGr.
                            || ((event.modifiers & Qt.ControlModifier) && (event.modifiers & Qt.AltModifier)
                                && !/^[A-Za-z0-9 ]$/.test(event.text)))) {
                    Mirror.keyboardText(actionBar.phone.deviceId, event.text)
                    typeBox.sentText(event.text)
                    event.accepted = true
                }
            }

            Txt {
                x: Theme.rowPadding
                anchors.right: sentText.left
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                color: remoteKeyCapture.activeFocus ? Theme.surfaceContent : Theme.surfaceContentVariant
                text: remoteKeyCapture.activeFocus
                    ? qsTr("Keys go to %1 · Ctrl V pastes · Esc stops").arg(actionBar.phone.name)
                    : qsTr("Click to type")
            }
            // What went over last.
            Txt {
                id: sentText
                anchors.right: pasteBtn.left
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, remoteKeyCapture.width / 3)
                visible: typeBox.lastSent.length > 0
                role: "bodySmall"
                muted: true
                text: qsTr("Sent: %1").arg(typeBox.lastSent)
            }
            TextAction {
                id: pasteBtn
                anchors.right: parent.right
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Paste")
                onClicked: {
                    Mirror.keyboardPaste(actionBar.phone.deviceId)
                    typeBox.lastSent = qsTr("Clipboard")
                    remoteKeyCapture.forceActiveFocus()
                }
            }
            TapHandler {
                onTapped: remoteKeyCapture.forceActiveFocus()
            }
        }
    }
    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        height: 1
        color: Theme.line
    }

    // An action on the phone, as a row. Unavailable, it's muted and says what
    // unlocks it (or "When connected" until the phone has said).
    // An action in the bar over Home: glyph, name and keys. Greyed out when
    // it can't run; a click then says why.
    component BarAction: FocusScope {
        id: bar
        property string label
        property string iconPath
        property color tint: Theme.surfaceContentVariant
        property string keys
        property bool available: true
        property bool active: false
        signal triggered
        signal lockedClicked

        function press() {
            if (bar.available)
                bar.triggered()
            else
                bar.lockedClicked()
        }

        implicitWidth: barRow.implicitWidth + 24
        implicitHeight: 32
        activeFocusOnTab: true
        Accessible.role: Accessible.Button
        Accessible.name: bar.label
        Accessible.onPressAction: bar.press()
        Keys.onPressed: (event) => {
            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
                bar.press()
                event.accepted = true
            }
        }

        Rectangle {
            anchors.fill: parent
            radius: Theme.rowRadius
            color: bar.active ? Theme.activeFill : (barHover.hovered && bar.available ? Theme.selection : Theme.raised)
            border.width: Theme.focusVisible(bar) ? 2 : (bar.active ? 1 : 0)
            border.color: Theme.focusVisible(bar) ? Theme.focusRing : Theme.accent
        }
        Row {
            id: barRow
            anchors.centerIn: parent
            spacing: 8
            Icon {
                anchors.verticalCenter: parent.verticalCenter
                width: 16; height: 16
                path: bar.iconPath
                color: bar.available ? bar.tint : Theme.surfaceContentVariant
            }
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                text: bar.label
                color: bar.active ? Theme.accent : (bar.available ? Theme.surfaceContent : Theme.surfaceContentVariant)
            }
            Keycap {
                anchors.verticalCenter: parent.verticalCenter
                keys: bar.keys
            }
        }
        HoverHandler { id: barHover; cursorShape: Qt.PointingHandCursor }
        TapHandler { onTapped: bar.press() }
    }
}
