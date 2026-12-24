// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Dialogs
import app.g7link

// Synced folders: which phone folder, where on this PC, and which way.
Sheet {
    id: folderSyncSheet
    property string phoneId
    property string phoneFolder
    property string pcFolder
    property string mode: "one_way_phone_to_pc"
    property bool removeDeleted: false
    // The PC folder follows the phone folder until the user picks one.
    property bool pcChosen: false
    readonly property var common: ["DCIM/Camera", "Pictures/Screenshots", "Download", "Documents", "Music", "Movies", "Recordings"]
    readonly property string tidyPhoneFolder: phoneFolder.split(/[\/\\]/).map(p => p.trim()).filter(p => p.length > 0 && p !== ".").join("/")
    readonly property bool phoneFolderOk: tidyPhoneFolder.length > 0 && tidyPhoneFolder.split("/").indexOf("..") < 0
    cardWidth: 480

    FolderDialog {
        id: folderSyncPcPicker
        title: qsTr("Sync into")
        onAccepted: folderSyncSheet.pcFolder = Preferences.localFolder(selectedFolder.toString())
    }

    function openFor(id) {
        phoneId = id
        mode = "one_way_phone_to_pc"
        removeDeleted = false
        pcChosen = false
        choosePhoneFolder("DCIM/Camera")
        open()
    }
    function choosePhoneFolder(folder) {
        phoneFolder = folder
        if (phoneFolderInput.text !== folder)
            phoneFolderInput.text = folder
        if (!pcChosen)
            pcFolder = Preferences.suggestedSyncFolder(folder)
    }

    Column {
        width: parent.width
        spacing: 12
        Txt { width: parent.width; text: qsTr("Sync a folder"); role: "headline"; wrapMode: Text.WordWrap }
        Txt {
            width: parent.width
            wrapMode: Text.WordWrap
            role: "body"
            muted: true
            text: qsTr("The phone asks once to let this PC in. G7 Link there also needs All files access, or this folder under Selected folders only.")
        }

        Txt { text: qsTr("Folder on the phone"); role: "label" }
        Flow {
            width: parent.width
            spacing: 6
            Repeater {
                model: folderSyncSheet.common
                delegate: Chip {
                    required property string modelData
                    text: modelData
                    interactive: true
                    selected: folderSyncSheet.tidyPhoneFolder === modelData
                    onClicked: folderSyncSheet.choosePhoneFolder(modelData)
                }
            }
        }
        Rectangle {
            width: parent.width
            height: 40
            radius: Theme.radiusMd
            color: Theme.surfaceContainerHighest
            border.width: phoneFolderInput.activeFocus ? 2 : 1
            border.color: phoneFolderInput.activeFocus ? Theme.focusRing : Theme.outlineVariant
            TextInput {
                id: phoneFolderInput
                anchors.fill: parent
                anchors.margins: 10
                color: Theme.surfaceContent
                font.pixelSize: 14
                selectByMouse: true
                clip: true
                Accessible.role: Accessible.EditableText
                Accessible.name: qsTr("Folder on the phone")
                onTextEdited: folderSyncSheet.choosePhoneFolder(text)
            }
        }

        Txt { text: qsTr("Folder on this PC"); role: "label" }
        Row {
            width: parent.width
            spacing: 8
            Txt {
                width: parent.width - choosePcFolder.width - 8
                anchors.verticalCenter: parent.verticalCenter
                text: folderSyncSheet.pcFolder
                elide: Text.ElideMiddle
                role: "body"
            }
            Button {
                id: choosePcFolder
                variant: "text"
                size: "sm"
                text: qsTr("Choose…")
                onClicked: {
                    folderSyncSheet.pcChosen = true
                    folderSyncPcPicker.open()
                }
            }
        }

        Segmented {
            options: [
                { value: "one_way_phone_to_pc", label: qsTr("Phone to PC") },
                { value: "one_way_pc_to_phone", label: qsTr("PC to phone") },
                { value: "two_way", label: qsTr("Both ways") }
            ]
            value: folderSyncSheet.mode
            onPicked: (v) => folderSyncSheet.mode = v
        }
        Txt {
            width: parent.width
            wrapMode: Text.WordWrap
            role: "body"
            muted: true
            text: folderSyncSheet.mode === "one_way_pc_to_phone"
                ? qsTr("New and changed files on the PC are copied to the phone. Nothing on the phone comes to the PC, and nothing is deleted.")
                : folderSyncSheet.mode === "two_way"
                ? qsTr("Changes on either side are copied to the other. When a file changed on both, both versions are kept.")
                : qsTr("New and changed files on the phone are copied to the PC. Nothing on the PC goes to the phone.")
        }

        SettingRow {
            width: parent.width
            visible: folderSyncSheet.mode !== "one_way_pc_to_phone"
            title: folderSyncSheet.mode === "two_way" ? qsTr("Also remove deleted files") : qsTr("Also remove from the PC")
            description: folderSyncSheet.mode === "two_way"
                ? qsTr("A synced file you delete on one side leaves the other. On the PC it goes to the Recycle Bin. On the phone, photos and videos go to its trash where Android has one, and other files are gone for good.")
                : qsTr("A synced file you delete on the phone goes to the PC's Recycle Bin.")
            Toggle {
                label: folderSyncSheet.mode === "two_way" ? qsTr("Also remove deleted files") : qsTr("Also remove from the PC")
                checked: folderSyncSheet.removeDeleted
                onToggled: (on) => folderSyncSheet.removeDeleted = on
            }
        }

        Row {
            anchors.right: parent.right
            spacing: 10
            Button { variant: "text"; text: qsTr("Cancel"); onClicked: folderSyncSheet.close() }
            Button {
                text: qsTr("Add")
                enabled: folderSyncSheet.phoneFolderOk && folderSyncSheet.pcFolder.length > 0
                onClicked: {
                    Preferences.addFolderSyncRule(folderSyncSheet.phoneId, folderSyncSheet.tidyPhoneFolder,
                                                  folderSyncSheet.pcFolder, folderSyncSheet.mode,
                                                  folderSyncSheet.removeDeleted)
                    folderSyncSheet.close()
                }
            }
        }
    }
}
