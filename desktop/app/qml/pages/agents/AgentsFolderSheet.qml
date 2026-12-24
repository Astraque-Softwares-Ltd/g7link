// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// Asks before agents may work in a folder: it shows the whole path.
Sheet {
    id: folderSheet
    required property AgentsState view
    cardWidth: 460
    property string path: ""
    // A session to continue once it's added ("" for none).
    property string session: ""
    function ask(path, session) {
        if (path.length === 0)
            return
        folderSheet.path = path
        folderSheet.session = session || folderSheet.view.continueAfterAdd
        folderSheet.view.continueAfterAdd = ""
        open()
    }
    readonly property string name: {
        const parts = path.split("/").filter((p) => p.length > 0)
        return parts.length > 0 ? parts[parts.length - 1] : path
    }
    Column {
        width: parent.width
        spacing: 12
        Txt {
            width: parent.width
            text: qsTr("Let agents work in %1?").arg(folderSheet.name)
            role: "headline"
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Txt {
            width: parent.width
            text: folderSheet.path
            role: "code"
            wrapMode: Text.WrapAnywhere
            elide: Text.ElideNone
        }
        Txt {
            width: parent.width
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            role: "body"
            muted: true
            text: qsTr("Agents can read, change and run things in this folder, and a command you approve can reach outside it. The folder's own agent settings, such as hooks, also run, so add it only if you trust it. Your phone sees only its name.")
        }
        Txt {
            visible: folderSheet.view.setup.control === true
            width: parent.width
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            role: "body"
            muted: true
            text: (folderSheet.view.setup.agents ?? []).some((a) => a.id === "codex" && a.mcpSwitch === true)
                ? qsTr("The MCP servers you set up for Claude and Codex are used here too; you can turn that off for this folder.")
                : qsTr("The MCP servers you set up for Claude and Codex are used here too; you can turn that off for Claude in this folder.")
        }
        Txt {
            visible: folderSheet.view.undoOn
            width: parent.width
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            role: "body"
            muted: true
            text: qsTr("G7 keeps a restore point for each turn in its own folder on this PC; you can turn that off for this folder.")
        }
        Row {
            anchors.right: parent.right
            spacing: 10
            Button {
                variant: "text"
                text: qsTr("Cancel")
                onClicked: folderSheet.close()
            }
            Button {
                iconPath: Icons.plus
                text: folderSheet.session.length > 0 ? qsTr("Add and continue") : qsTr("Add folder")
                onClicked: {
                    if (folderSheet.session.length > 0)
                        Agents.addFolderAndContinue(folderSheet.path, folderSheet.session)
                    else
                        Agents.addFolder(folderSheet.path)
                    folderSheet.close()
                }
            }
        }
    }
}
