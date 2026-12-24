// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Dialogs
import app.g7link

// The sheet that adds or edits a tile: its action with what that needs, its
// label and its icon.
Sheet {
    id: editorSheet
    cardWidth: 680

    required property DeckTileLook look
    // The page a new tile goes on.
    required property string pageId

    property string tileId: ""
    property string actionKind: "shortcut"
    property string tileLabel: ""
    property bool labelCustomized: false
    property string tileIcon: "keyboard"
    property string tileColor: "amber"
    property string paramValue: ""
    property bool modCtrl: false
    property bool modAlt: false
    property bool modShift: false
    property bool modWin: false
    property string errorText: ""

    function selectKind(kind) {
        // Another kind of action: the last one's value and keys don't carry over.
        if (kind !== actionKind) {
            paramValue = ""
            modCtrl = false
            modAlt = false
            modShift = false
            modWin = false
        }
        actionKind = kind
        if (!labelCustomized || tileLabel.trim().length === 0) {
            tileLabel = DeckController.defaultLabelFor(kind)
        }
        tileIcon = DeckController.defaultIconFor(kind)
        tileColor = DeckController.defaultColorFor(kind)
        errorText = ""
        if (kind === "shortcut" && paramValue.length === 0) {
            paramValue = "c"
            modCtrl = true
        } else if (kind === "open_url" && paramValue.length === 0) {
            paramValue = "https://"
        }
    }

    readonly property var iconChoices: [
        "play", "pause", "skip_next", "skip_previous",
        "volume_up", "volume_down", "volume_off", "mic",
        "mic_off", "lock", "desktop", "switch_window",
        "screenshot", "shortcut", "globe", "text",
        "app", "terminal", "bolt", "star"
    ]

    readonly property var actionChoices: [
        { id: "media_play_pause", group: qsTr("Media"), label: qsTr("Play / pause") },
        { id: "media_previous",   group: qsTr("Media"), label: qsTr("Previous track") },
        { id: "media_next",       group: qsTr("Media"), label: qsTr("Next track") },
        { id: "volume_down",      group: qsTr("Audio"), label: qsTr("Volume down") },
        { id: "volume_up",        group: qsTr("Audio"), label: qsTr("Volume up") },
        { id: "volume_mute",      group: qsTr("Audio"), label: qsTr("Mute speaker") },
        { id: "mic_mute",         group: qsTr("Audio"), label: qsTr("Mute microphone") },
        { id: "show_desktop",     group: qsTr("System"), label: qsTr("Show desktop (Super+D)") },
        { id: "switch_window",    group: qsTr("System"), label: qsTr("Switch window (Alt+Tab)") },
        { id: "screenshot",       group: qsTr("System"), label: qsTr("Screenshot") },
        { id: "lock_pc",          group: qsTr("System"), label: qsTr("Lock PC") },
        { id: "shortcut",         group: qsTr("Custom"), label: qsTr("Keyboard shortcut") },
        { id: "open_url",         group: qsTr("Custom"), label: qsTr("Open website") },
        { id: "type_text",        group: qsTr("Custom"), label: qsTr("Type text snippet") },
        { id: "launch_app",       group: qsTr("Apps"),   label: qsTr("Launch application (.desktop / binary)") },
        { id: "run_command",      group: qsTr("Apps"),   label: qsTr("Run shell command") }
    ]

    FileDialog {
        id: appFilePicker
        title: qsTr("Choose an application or shortcut")
        nameFilters: [qsTr("Applications and launchers (*.desktop *.AppImage *)"), qsTr("All files (*)")]
        onAccepted: {
            const localPath = DeckController.urlToLocalPath(selectedFile.toString())
            if (localPath.length > 0) {
                editorSheet.paramValue = localPath
                if (!editorSheet.labelCustomized || editorSheet.tileLabel.length === 0 || editorSheet.tileLabel === qsTr("Launch app")) {
                    const parts = localPath.split(/[\\/]/)
                    const file = parts[parts.length - 1] || ""
                    const stem = file.replace(/\.(exe|lnk|desktop|appimage)$/i, "")
                    if (stem.length > 0)
                        editorSheet.tileLabel = stem
                }
            }
        }
    }

    Column {
        width: parent.width
        spacing: 10

        // Sheet Header + Live Tile Preview
        Row {
            width: parent.width
            spacing: 14

            Column {
                width: parent.width - previewBox.width - 14
                anchors.verticalCenter: parent.verticalCenter
                spacing: 4
                Txt {
                    text: editorSheet.tileId.length === 0 ? qsTr("Add tile") : qsTr("Edit tile")
                    role: "headline"
                }
                Txt {
                    width: parent.width
                    wrapMode: Text.WordWrap
                    role: "bodySmall"
                    muted: true
                    text: qsTr("The phone sees only the label and icon.")
                }
            }

            // Live miniature tile preview
            Rectangle {
                id: previewBox
                width: 148; height: 68
                radius: 10
                color: Theme.raised

                Icon {
                    x: 10; y: 10
                    width: 20; height: 20
                    path: editorSheet.look.iconPathFor(editorSheet.tileIcon, editorSheet.actionKind)
                    color: editorSheet.look.tileTint(editorSheet.tileColor)
                }
                Txt {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    anchors.margins: 10
                    text: editorSheet.tileLabel.length > 0 ? editorSheet.tileLabel : DeckController.defaultLabelFor(editorSheet.actionKind)
                    elide: Text.ElideRight
                }
            }
        }

        Divider { width: parent.width }

        // Action Picker
        Column {
            width: parent.width
            spacing: 6
            Txt { text: qsTr("Action"); role: "label"; muted: true }
            Flow {
                id: actionFlow
                width: parent.width
                spacing: 6

                Repeater {
                    model: editorSheet.actionChoices
                    delegate: Chip {
                        required property var modelData
                        interactive: true
                        selected: editorSheet.actionKind === modelData.id
                        text: modelData.label
                        onClicked: editorSheet.selectKind(modelData.id)
                    }
                }
            }
        }

        // Parameter inputs for parameterized actions
        Column {
            width: parent.width
            spacing: 6
            visible: editorSheet.actionKind === "shortcut"
                  || editorSheet.actionKind === "open_url"
                  || editorSheet.actionKind === "type_text"
                  || editorSheet.actionKind === "launch_app"
                  || editorSheet.actionKind === "run_command"

            // Modifiers for Shortcut
            Row {
                visible: editorSheet.actionKind === "shortcut"
                spacing: 8
                Chip {
                    interactive: true
                    selected: editorSheet.modCtrl
                    text: qsTr("Ctrl")
                    onClicked: editorSheet.modCtrl = !editorSheet.modCtrl
                }
                Chip {
                    interactive: true
                    selected: editorSheet.modAlt
                    text: qsTr("Alt")
                    onClicked: editorSheet.modAlt = !editorSheet.modAlt
                }
                Chip {
                    interactive: true
                    selected: editorSheet.modShift
                    text: qsTr("Shift")
                    onClicked: editorSheet.modShift = !editorSheet.modShift
                }
                Chip {
                    interactive: true
                    selected: editorSheet.modWin
                    text: qsTr("Super")
                    onClicked: editorSheet.modWin = !editorSheet.modWin
                }
            }

            Txt {
                role: "bodySmall"
                muted: true
                text: editorSheet.actionKind === "shortcut" ? qsTr("Key (e.g. c, v, z, f5, tab, enter, space, escape, up, down):")
                    : editorSheet.actionKind === "open_url" ? qsTr("Website address (https://…):")
                    : editorSheet.actionKind === "type_text" ? qsTr("Text snippet to type:")
                    : editorSheet.actionKind === "launch_app" ? (qsTr("Application or launcher path (/usr/bin/…, .desktop, or .AppImage):"))
                    : qsTr("Shell command to run on this PC:")
            }

            Row {
                width: parent.width
                spacing: 8

                Rectangle {
                    width: editorSheet.actionKind === "launch_app" ? parent.width - browseBtn.width - 8 : parent.width
                    height: 36
                    radius: Theme.rowRadius
                    color: Theme.raised
                    border.width: paramInput.activeFocus ? 1 : 0
                    border.color: Theme.focusRing

                    TextInput {
                        id: paramInput
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        anchors.rightMargin: 12
                        verticalAlignment: TextInput.AlignVCenter
                        clip: true
                        color: Theme.surfaceContent
                        selectionColor: Theme.selection
                        selectedTextColor: Theme.surfaceContent
                        readonly property bool mono: editorSheet.actionKind === "run_command"
                            || editorSheet.actionKind === "shortcut"
                        font.family: mono ? Theme.fontMono : Theme.fontUi
                        font.features: mono ? Theme.monoFeatures : ({})
                        font.pixelSize: Theme.typography.body.size
                        text: editorSheet.paramValue
                        onTextEdited: editorSheet.paramValue = text
                        Accessible.name: qsTr("Action parameter")
                    }
                }

                Button {
                    id: browseBtn
                    visible: editorSheet.actionKind === "launch_app"
                    variant: "tonal"
                    size: "sm"
                    iconPath: Icons.folder
                    text: qsTr("Browse…")
                    onClicked: appFilePicker.open()
                }
            }

            Txt {
                visible: editorSheet.actionKind === "run_command"
                width: parent.width
                wrapMode: Text.WordWrap
                role: "bodySmall"
                color: Theme.warning
                text: qsTr("Needs \"Allow running Deck commands\" for the phone in Settings.")
            }
        }

        // Tile Label Input
        Column {
            width: parent.width
            spacing: 6
            Txt { text: qsTr("Label"); role: "label"; muted: true }
            Rectangle {
                width: parent.width
                height: 36
                radius: Theme.rowRadius
                color: Theme.raised
                border.width: labelInput.activeFocus ? 1 : 0
                border.color: Theme.focusRing

                TextInput {
                    id: labelInput
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    verticalAlignment: TextInput.AlignVCenter
                    clip: true
                    color: Theme.surfaceContent
                    selectionColor: Theme.selection
                    selectedTextColor: Theme.surfaceContent
                    font.family: Theme.fontUi
                    font.pixelSize: Theme.typography.body.size
                    text: editorSheet.tileLabel
                    onTextEdited: {
                        editorSheet.tileLabel = text
                        editorSheet.labelCustomized = true
                    }
                    Accessible.name: qsTr("Tile label")
                }
            }
        }

        // Icon Picker
        Column {
            width: parent.width
            spacing: 6
            Txt { text: qsTr("Icon"); role: "label"; muted: true }
            Flow {
                width: parent.width
                spacing: 5
                Repeater {
                    model: editorSheet.iconChoices
                    delegate: Rectangle {
                        id: iconCell
                        required property string modelData
                        readonly property bool chosen: editorSheet.tileIcon === modelData
                        width: 27; height: 27
                        radius: Theme.radiusSm
                        activeFocusOnTab: true
                        color: chosen ? Theme.selection : Theme.raised
                        border.width: chosen || Theme.focusVisible(iconCell) ? 1 : 0
                        border.color: Theme.focusRing
                        Accessible.role: Accessible.RadioButton
                        Accessible.name: modelData
                        Accessible.checked: chosen
                        Accessible.onPressAction: editorSheet.tileIcon = modelData
                        Keys.onPressed: (event) => {
                            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
                                editorSheet.tileIcon = modelData
                                event.accepted = true
                            }
                        }
                        Icon {
                            anchors.centerIn: parent
                            width: 15; height: 15
                            path: editorSheet.look.iconPathFor(modelData, "")
                            color: chosen ? editorSheet.look.tileTint(editorSheet.tileColor) : Theme.surfaceContent
                        }
                        HoverHandler { cursorShape: Qt.PointingHandCursor }
                        TapHandler { onTapped: editorSheet.tileIcon = modelData }
                    }
                }
            }
        }

        Txt {
            visible: editorSheet.errorText.length > 0
            width: parent.width
            wrapMode: Text.WordWrap
            role: "bodySmall"
            color: Theme.error
            text: editorSheet.errorText
        }

        // Sheet Actions
        Item {
            width: parent.width
            height: 38

            Row {
                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                spacing: 8
                visible: editorSheet.tileId.length > 0

                Button {
                    variant: "outline"
                    size: "sm"
                    iconPath: Icons.trash
                    text: qsTr("Delete")
                    onClicked: {
                        DeckController.removeTile(editorSheet.pageId, editorSheet.tileId)
                        editorSheet.close()
                    }
                }
                Button {
                    variant: "tonal"
                    size: "sm"
                    iconPath: Icons.bolt
                    text: qsTr("Test")
                    onClicked: DeckController.testTile(editorSheet.tileId)
                }
            }

            Row {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                spacing: 8

                Button {
                    variant: "text"
                    text: qsTr("Cancel")
                    onClicked: editorSheet.close()
                }
                Button {
                    variant: "fill"
                    text: qsTr("Save")
                    onClicked: {
                        const err = DeckController.saveTile(
                            editorSheet.pageId,
                            editorSheet.tileId,
                            editorSheet.tileLabel,
                            editorSheet.tileIcon,
                            editorSheet.tileColor,
                            editorSheet.actionKind,
                            editorSheet.paramValue,
                            editorSheet.modCtrl,
                            editorSheet.modAlt,
                            editorSheet.modShift,
                            editorSheet.modWin
                        )
                        if (err.length > 0) {
                            editorSheet.errorText = err
                        } else {
                            editorSheet.close()
                        }
                    }
                }
            }
        }
    }
}
