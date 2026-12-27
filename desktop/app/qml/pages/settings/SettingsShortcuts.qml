// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The global shortcuts, the trigger-action rules and OBS Studio.
Column {
    id: section

    function formatTrigger(t) {
        switch (t) {
        case "phone_connected": return qsTr("When phone connects")
        case "phone_disconnected": return qsTr("When phone disconnects")
        case "call_ringing": return qsTr("When phone rings")
        case "call_ended": return qsTr("When call ends")
        case "battery_low": return qsTr("When phone battery is low")
        case "battery_charged": return qsTr("When phone is charged")
        default: return (t || "").replace(/_/g, " ")
        }
    }

    function formatAction(a) {
        switch (a) {
        case "lock_pc": return qsTr("Lock this PC")
        case "sleep_pc": return qsTr("Sleep this PC")
        case "pause_pc_media":
        case "pause_media": return qsTr("Pause PC media")
        case "resume_pc_media":
        case "resume_media": return qsTr("Resume PC media")
        case "mute_pc": return qsTr("Mute PC audio")
        case "unmute_pc": return qsTr("Unmute PC audio")
        case "run_command": return qsTr("Run command")
        case "notify":
        case "show_toast": return qsTr("Show notification")
        default: return (a || "").replace(/_/g, " ")
        }
    }

    function formatKeyCombo(event) {
        if (event.key === Qt.Key_Control || event.key === Qt.Key_Shift
            || event.key === Qt.Key_Alt || event.key === Qt.Key_Meta
            || event.key === Qt.Key_unknown)
            return ""
        if (event.key === Qt.Key_Escape || event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab)
            return ""
        const mods = []
        if (event.modifiers & Qt.ControlModifier) mods.push("Ctrl")
        if (event.modifiers & Qt.AltModifier) mods.push("Alt")
        if (event.modifiers & Qt.ShiftModifier) mods.push("Shift")
        if (event.modifiers & Qt.MetaModifier) mods.push("Super")
        if (mods.length === 0)
            return ""
        let keyName = ""
        if (event.key === Qt.Key_Space) keyName = "Space"
        else if (event.key >= Qt.Key_A && event.key <= Qt.Key_Z)
            keyName = String.fromCharCode(event.key)
        else if (event.key >= Qt.Key_0 && event.key <= Qt.Key_9)
            keyName = String.fromCharCode(event.key)
        else if (event.key >= Qt.Key_F1 && event.key <= Qt.Key_F12)
            keyName = "F" + (event.key - Qt.Key_F1 + 1)
        if (keyName.length === 0)
            return ""
        return mods.join("+") + "+" + keyName
    }

    spacing: 14

    // A shortcut that's off until the user presses one here.
    component ShortcutRow: SettingRow {
        id: shortcut
        property string combo
        signal chosen(string combo)
        width: parent.width
        Row {
            spacing: 6
            Button {
                anchors.verticalCenter: parent.verticalCenter
                visible: shortcut.combo.length > 0
                variant: "text"
                size: "sm"
                text: qsTr("Turn off")
                onClicked: shortcut.chosen("")
            }
            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: 124
                height: 28
                radius: Theme.radiusSm
                color: Theme.raised
                border.width: input.activeFocus ? 1 : 0
                border.color: Theme.focusRing
                activeFocusOnTab: false
                TextInput {
                    id: input
                    objectName: "input"
                    anchors.fill: parent
                    anchors.leftMargin: 8
                    anchors.rightMargin: 8
                    verticalAlignment: TextInput.AlignVCenter
                    horizontalAlignment: TextInput.AlignHCenter
                    activeFocusOnTab: true
                    readOnly: true
                    font.family: Theme.fontUi
                    font.pixelSize: 12
                    color: shortcut.combo.length > 0 ? Theme.surfaceContent : Theme.surfaceContentVariant
                    clip: true
                    text: activeFocus ? qsTr("Press the keys") : shortcut.combo.length > 0 ? shortcut.combo : qsTr("Off")
                    Keys.onPressed: (event) => {
                        const combo = section.formatKeyCombo(event)
                        if (combo.length > 0) {
                            shortcut.chosen(combo)
                            focus = false
                            event.accepted = true
                        }
                    }
                    Accessible.name: qsTr("Shortcut: %1").arg(shortcut.title)
                    Accessible.description: shortcut.combo
                }
            }
        }
    }

    SettingGroup {
        width: parent.width
        Column {
            width: parent.width

            SettingRow {
                id: paletteShortcutRow
                width: parent.width
                iconPath: Icons.search
                title: qsTr("Command palette")
                Row {
                    spacing: 6
                    Button {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: Preferences.commandPaletteHotkey !== "Ctrl+Alt+Space"
                        variant: "text"
                        size: "sm"
                        text: qsTr("Reset")
                        onClicked: {
                            paletteHotkeyInput.text = "Ctrl+Alt+Space"
                            Preferences.commandPaletteHotkey = "Ctrl+Alt+Space"
                        }
                    }
                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 124
                        height: 28
                        radius: Theme.radiusSm
                        color: Theme.raised
                        border.width: paletteHotkeyInput.activeFocus ? 1 : 0
                        border.color: paletteHotkeyInput.activeFocus ? Theme.focusRing : Theme.outlineVariant
                        TextInput {
                            id: paletteHotkeyInput
                            anchors.fill: parent
                            anchors.leftMargin: 8
                            anchors.rightMargin: 8
                            verticalAlignment: TextInput.AlignVCenter
                            horizontalAlignment: TextInput.AlignHCenter
                            font.family: Theme.fontUi
                            font.pixelSize: 12
                            color: Theme.surfaceContent
                            selectionColor: Theme.selection
                            selectedTextColor: Theme.surfaceContent
                            clip: true
                            text: Preferences.commandPaletteHotkey
                            Keys.onPressed: (event) => {
                                const combo = section.formatKeyCombo(event)
                                if (combo.length > 0) {
                                    text = combo
                                    Preferences.commandPaletteHotkey = combo
                                    event.accepted = true
                                }
                            }
                            onEditingFinished: Preferences.commandPaletteHotkey = text.trim()
                            Accessible.name: qsTr("Command palette shortcut")
                        }
                    }
                }
            }
            SettingRow {
                id: shelfShortcutRow
                width: parent.width
                iconPath: Icons.folder
                title: qsTr("File shelf")
                Row {
                    spacing: 6
                    Button {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: Preferences.shelfHotkey !== "Ctrl+Alt+S"
                        variant: "text"
                        size: "sm"
                        text: qsTr("Reset")
                        onClicked: {
                            shelfHotkeyInput.text = "Ctrl+Alt+S"
                            Preferences.shelfHotkey = "Ctrl+Alt+S"
                        }
                    }
                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 124
                        height: 28
                        radius: Theme.radiusSm
                        color: Theme.raised
                        border.width: shelfHotkeyInput.activeFocus ? 1 : 0
                        border.color: shelfHotkeyInput.activeFocus ? Theme.focusRing : Theme.outlineVariant
                        TextInput {
                            id: shelfHotkeyInput
                            anchors.fill: parent
                            anchors.leftMargin: 8
                            anchors.rightMargin: 8
                            verticalAlignment: TextInput.AlignVCenter
                            horizontalAlignment: TextInput.AlignHCenter
                            font.family: Theme.fontUi
                            font.pixelSize: 12
                            color: Theme.surfaceContent
                            selectionColor: Theme.selection
                            selectedTextColor: Theme.surfaceContent
                            clip: true
                            text: Preferences.shelfHotkey
                            Keys.onPressed: (event) => {
                                const combo = section.formatKeyCombo(event)
                                if (combo.length > 0) {
                                    text = combo
                                    Preferences.shelfHotkey = combo
                                    event.accepted = true
                                }
                            }
                            onEditingFinished: Preferences.shelfHotkey = text.trim()
                            Accessible.name: qsTr("Shelf shortcut")
                        }
                    }
                }
            }

            SettingRow {
                id: photoShortcutRow
                width: parent.width
                iconPath: Icons.camera
                title: qsTr("Take photo")
                Row {
                    spacing: 6
                    Button {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: Preferences.continuityPhotoHotkey !== "Ctrl+Alt+C"
                        variant: "text"
                        size: "sm"
                        text: qsTr("Reset")
                        onClicked: {
                            photoHotkeyInput.text = "Ctrl+Alt+C"
                            Preferences.continuityPhotoHotkey = "Ctrl+Alt+C"
                        }
                    }
                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 124
                        height: 28
                        radius: Theme.radiusSm
                        color: Theme.raised
                        border.width: photoHotkeyInput.activeFocus ? 1 : 0
                        border.color: photoHotkeyInput.activeFocus ? Theme.focusRing : Theme.outlineVariant
                        TextInput {
                            id: photoHotkeyInput
                            anchors.fill: parent
                            anchors.leftMargin: 8
                            anchors.rightMargin: 8
                            verticalAlignment: TextInput.AlignVCenter
                            horizontalAlignment: TextInput.AlignHCenter
                            font.family: Theme.fontUi
                            font.pixelSize: 12
                            color: Theme.surfaceContent
                            selectionColor: Theme.selection
                            selectedTextColor: Theme.surfaceContent
                            clip: true
                            text: Preferences.continuityPhotoHotkey
                            Keys.onPressed: (event) => {
                                const combo = section.formatKeyCombo(event)
                                if (combo.length > 0) {
                                    text = combo
                                    Preferences.continuityPhotoHotkey = combo
                                    event.accepted = true
                                }
                            }
                            onEditingFinished: Preferences.continuityPhotoHotkey = text.trim()
                            Accessible.name: qsTr("Take photo shortcut")
                        }
                    }
                }
            }
            SettingRow {
                id: scanShortcutRow
                width: parent.width
                iconPath: Icons.scan
                title: qsTr("Scan document")
                Row {
                    spacing: 6
                    Button {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: Preferences.continuityScanHotkey !== "Ctrl+Alt+D"
                        variant: "text"
                        size: "sm"
                        text: qsTr("Reset")
                        onClicked: {
                            scanHotkeyInput.text = "Ctrl+Alt+D"
                            Preferences.continuityScanHotkey = "Ctrl+Alt+D"
                        }
                    }
                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 124
                        height: 28
                        radius: Theme.radiusSm
                        color: Theme.raised
                        border.width: scanHotkeyInput.activeFocus ? 1 : 0
                        border.color: scanHotkeyInput.activeFocus ? Theme.focusRing : Theme.outlineVariant
                        TextInput {
                            id: scanHotkeyInput
                            anchors.fill: parent
                            anchors.leftMargin: 8
                            anchors.rightMargin: 8
                            verticalAlignment: TextInput.AlignVCenter
                            horizontalAlignment: TextInput.AlignHCenter
                            font.family: Theme.fontUi
                            font.pixelSize: 12
                            color: Theme.surfaceContent
                            selectionColor: Theme.selection
                            selectedTextColor: Theme.surfaceContent
                            clip: true
                            text: Preferences.continuityScanHotkey
                            Keys.onPressed: (event) => {
                                const combo = section.formatKeyCombo(event)
                                if (combo.length > 0) {
                                    text = combo
                                    Preferences.continuityScanHotkey = combo
                                    event.accepted = true
                                }
                            }
                            onEditingFinished: Preferences.continuityScanHotkey = text.trim()
                            Accessible.name: qsTr("Scan document shortcut")
                        }
                    }
                }
            }
            ShortcutRow {
                objectName: "recorderShortcut"
                iconPath: Icons.record
                title: qsTr("Record the screen, or stop")
                combo: Preferences.recorderHotkey
                onChosen: (combo) => Preferences.recorderHotkey = combo
            }
            ShortcutRow {
                objectName: "recorderPauseShortcut"
                iconPath: Icons.pause
                title: qsTr("Pause or resume the recording")
                combo: Preferences.recorderPauseHotkey
                onChosen: (combo) => Preferences.recorderPauseHotkey = combo
            }
            ShortcutRow {
                objectName: "recorderMuteShortcut"
                iconPath: Icons.mic
                title: qsTr("Microphone of the recording off or on")
                combo: Preferences.recorderMuteHotkey
                onChosen: (combo) => Preferences.recorderMuteHotkey = combo
            }
            ShortcutRow {
                objectName: "recorderCameraShortcut"
                iconPath: Icons.camera
                title: qsTr("Camera in a corner, alone or hidden")
                combo: Preferences.recorderCameraHotkey
                onChosen: (combo) => Preferences.recorderCameraHotkey = combo
            }
            ShortcutRow {
                objectName: "recorderDrawShortcut"
                iconPath: Icons.edit
                title: qsTr("Draw on the screen while recording")
                combo: Preferences.recorderDrawHotkey
                onChosen: (combo) => Preferences.recorderDrawHotkey = combo
            }
        }
    }

    SettingGroup {
        width: parent.width
        Column {
            width: parent.width
            SettingRow {
                width: parent.width
                iconPath: Icons.bolt
                title: qsTr("Trigger-action rules")
                Row {
                    spacing: 8
                    Button {
                        variant: "tonal"
                        size: "sm"
                        iconPath: Icons.plus
                        text: qsTr("Lock PC on disconnect")
                        onClicked: Preferences.addAutomationRule("phone_disconnected", "lock_pc", "")
                    }
                    Button {
                        variant: "tonal"
                        size: "sm"
                        iconPath: Icons.plus
                        text: qsTr("Pause media on ring")
                        onClicked: Preferences.addAutomationRule("call_ringing", "pause_pc_media", "")
                    }
                }
            }
            Repeater {
                model: { try { return JSON.parse(Preferences.automationRulesJson || "[]") } catch (e) { return [] } }
                delegate: Column {
                    id: autoRuleDelegate
                    required property var modelData
                    width: parent.width
                    SettingRow {
                        width: parent.width
                        iconPath: Icons.bolt
                        title: section.formatTrigger(autoRuleDelegate.modelData.trigger) + " → " + section.formatAction(autoRuleDelegate.modelData.actionKind)
                        description: autoRuleDelegate.modelData.actionArg && autoRuleDelegate.modelData.actionArg.length > 0
                            ? autoRuleDelegate.modelData.actionArg
                            : ""
                        Row {
                            spacing: 8
                            Button {
                                anchors.verticalCenter: parent.verticalCenter
                                variant: "text"
                                size: "sm"
                                iconPath: Icons.trash
                                text: qsTr("Remove")
                                onClicked: Preferences.removeAutomationRule(autoRuleDelegate.modelData.id)
                            }
                            Toggle {
                                anchors.verticalCenter: parent.verticalCenter
                                label: autoRuleDelegate.modelData.trigger
                                checked: Boolean(autoRuleDelegate.modelData.enabled)
                                onToggled: (on) => Preferences.setAutomationRuleEnabled(autoRuleDelegate.modelData.id, on)
                            }
                        }
                    }
                }
            }
        }
    }

    // OBS Studio, for Deck tiles that run "obs:" commands.
    SettingGroup {
        id: obsCard
        width: parent.width
        property bool hasPassword: Preferences.obsHasPassword()
        Column {
            width: parent.width
            spacing: 12
            SettingRow {
                width: parent.width
                iconPath: Icons.terminal
                title: qsTr("OBS Studio")
                description: qsTr("For obs: Deck tiles · turn on OBS's WebSocket server")
            }
            Row {
                spacing: 10
                Txt {
                    anchors.verticalCenter: parent.verticalCenter
                    role: "bodySmall"
                    muted: true
                    text: qsTr("Port")
                }
                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 76
                    height: 28
                    radius: Theme.radiusSm
                    color: Theme.raised
                    border.width: obsPortEdit.activeFocus ? 1 : 0
                    border.color: obsPortEdit.activeFocus ? Theme.focusRing : Theme.outlineVariant
                    TextInput {
                        id: obsPortEdit
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        verticalAlignment: TextInput.AlignVCenter
                        horizontalAlignment: TextInput.AlignHCenter
                        color: Theme.surfaceContent
                        selectionColor: Theme.selection
                        selectedTextColor: Theme.surfaceContent
                        font.family: Theme.fontMono
                        font.pixelSize: 12
                        text: String(Preferences.obsPort())
                        validator: IntValidator { bottom: 1024; top: 65535 }
                        Accessible.name: qsTr("OBS WebSocket port")
                    }
                }
                Txt {
                    anchors.verticalCenter: parent.verticalCenter
                    role: "bodySmall"
                    muted: true
                    text: qsTr("Password")
                }
                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 180
                    height: 28
                    radius: Theme.radiusSm
                    color: Theme.raised
                    border.width: obsPasswordEdit.activeFocus ? 1 : 0
                    border.color: obsPasswordEdit.activeFocus ? Theme.focusRing : Theme.outlineVariant
                    TextInput {
                        id: obsPasswordEdit
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        verticalAlignment: TextInput.AlignVCenter
                        color: Theme.surfaceContent
                        selectionColor: Theme.selection
                        selectedTextColor: Theme.surfaceContent
                        font.pixelSize: 12
                        echoMode: TextInput.Password
                        passwordCharacter: "\u2022"
                        Accessible.name: qsTr("OBS WebSocket password")
                        Txt {
                            anchors.verticalCenter: parent.verticalCenter
                            visible: obsPasswordEdit.text.length === 0 && !obsPasswordEdit.activeFocus
                            role: "bodySmall"
                            muted: true
                            text: obsCard.hasPassword ? qsTr("Saved") : qsTr("None")
                        }
                    }
                }
            }
            Row {
                spacing: 8
                Button {
                    size: "sm"
                    text: qsTr("Save")
                    onClicked: {
                        Preferences.saveObs(parseInt(obsPortEdit.text) || Preferences.obsPort(),
                                            obsPasswordEdit.text, obsPasswordEdit.text.length > 0)
                        obsPasswordEdit.text = ""
                        obsCard.hasPassword = Preferences.obsHasPassword()
                    }
                }
                Button {
                    size: "sm"
                    variant: "tonal"
                    text: qsTr("Test connection")
                    onClicked: Preferences.testObs()
                }
                Button {
                    size: "sm"
                    variant: "tonal"
                    visible: obsCard.hasPassword
                    text: qsTr("Remove password")
                    onClicked: {
                        Preferences.saveObs(Preferences.obsPort(), "", true)
                        obsCard.hasPassword = Preferences.obsHasPassword()
                    }
                }
            }
        }
    }
}
