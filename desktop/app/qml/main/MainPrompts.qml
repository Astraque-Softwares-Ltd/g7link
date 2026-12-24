// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// What a phone asks of this PC, or tells it, over any page: it rings, wants
// to control or see the screen, to use agents, Bluetooth, or to paste.
Item {
    id: prompts

    readonly property bool asking: ringingSheet.opened || remotePromptSheet.opened
        || agentsPromptSheet.opened || folderPromptSheet.opened || agentSessionsPromptSheet.opened
        || agentReplyPromptSheet.opened || blePromptSheet.opened || pcMirrorPromptSheet.opened
        || continuityPasteSheet.opened

    Sheet {
        id: ringingSheet
        opened: AppController.ringingFrom.length > 0
        dismissable: false
        cardWidth: 380
        Column {
            width: parent.width
            spacing: 16
            Avatar { anchors.horizontalCenter: parent.horizontalCenter; width: 56; height: 56; iconPath: Icons.ring; emphasized: true }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("%1 is ringing this PC").arg(AppController.ringingFrom)
                role: "headline"
                wrapMode: Text.WordWrap
            }
            Button {
                anchors.horizontalCenter: parent.horizontalCenter
                text: qsTr("Stop ringing")
                onClicked: AppController.stopRinging()
            }
        }
    }

    Sheet {
        id: remotePromptSheet
        opened: AppController.remotePromptDeviceId.length > 0
        cardWidth: 420
        onOpenedChanged: {
            if (!opened && AppController.remotePromptDeviceId.length > 0)
                AppController.dismissRemotePrompt()
        }
        Column {
            width: parent.width
            spacing: 16
            Avatar {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 56; height: 56
                iconPath: Icons.mouse
                emphasized: true
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("Allow %1 to control this PC?").arg(AppController.remotePromptDeviceName)
                role: "headline"
                wrapMode: Text.WordWrap
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("%1 wants to use this PC's mouse and keyboard. You can change this in Settings.").arg(AppController.remotePromptDeviceName)
                role: "body"
                muted: true
                wrapMode: Text.WordWrap
            }
            Row {
                anchors.right: parent.right
                spacing: 10
                Button {
                    variant: "text"
                    text: qsTr("Not now")
                    onClicked: AppController.dismissRemotePrompt()
                }
                Button {
                    text: qsTr("Allow")
                    onClicked: AppController.allowRemoteInput(AppController.remotePromptDeviceId)
                }
            }
        }
    }

    Sheet {
        id: agentsPromptSheet
        opened: AppController.agentsPromptDeviceId.length > 0
        cardWidth: 440
        onOpenedChanged: {
            if (!opened && AppController.agentsPromptDeviceId.length > 0)
                AppController.dismissAgentsPrompt()
        }
        Column {
            width: parent.width
            spacing: 16
            Avatar {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 56; height: 56
                iconPath: Icons.terminal
                emphasized: true
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("Let %1 use agents on this PC?").arg(AppController.agentsPromptDeviceName)
                role: "headline"
                wrapMode: Text.WordWrap
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("It will be able to start Claude and Codex threads in your agent folders, reply to them and approve what they ask. Started from the phone, a thread asks before it changes a file or runs a command that could change something.")
                role: "body"
                muted: true
                wrapMode: Text.WordWrap
            }
            Row {
                anchors.right: parent.right
                spacing: 10
                Button {
                    variant: "text"
                    text: qsTr("Not now")
                    onClicked: AppController.dismissAgentsPrompt()
                }
                Button {
                    text: qsTr("Allow")
                    onClicked: AppController.allowAgentsPrompt()
                }
            }
        }
    }

    // A phone asks to add one of this PC's folders as an agent folder while
    // its "Add agent folders without asking" is off: Allow, or Not now (also
    // when the sheet is closed). The phone waits; no answer is a refusal.
    Sheet {
        id: folderPromptSheet
        readonly property var prompt: {
            try {
                return JSON.parse(Agents.folderPrompt) || ({})
            } catch (e) {
                return ({})
            }
        }
        readonly property bool asking: (prompt.place || "").length > 0
        property bool always: false
        cardWidth: 460
        function follow() {
            if (asking) {
                always = false
                open()
            } else {
                close()
            }
        }
        onAskingChanged: follow()
        Component.onCompleted: follow()
        onDismissed: Agents.folderPromptAnswer(false)
        Column {
            width: parent.width
            spacing: 16
            Avatar {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 56; height: 56
                iconPath: Icons.folder
                emphasized: true
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("Let %1 start agents in %2?").arg(folderPromptSheet.prompt.deviceName || "")
                                                          .arg(folderPromptSheet.prompt.name || "")
                role: "headline"
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: folderPromptSheet.prompt.place || ""
                role: "code"
                muted: true
                wrapMode: Text.WrapAnywhere
                elide: Text.ElideNone
            }
            Txt {
                width: parent.width
                text: qsTr("Agents can read, change and run things in this folder. Its own agent settings, such as hooks and instructions, run there too. It joins your agent folders, and you can remove it in Setup.")
                role: "body"
                muted: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Row {
                spacing: 8
                Toggle {
                    anchors.verticalCenter: parent.verticalCenter
                    label: qsTr("Don't ask again for this phone")
                    checked: folderPromptSheet.always
                    onToggled: (on) => folderPromptSheet.always = on
                }
                Txt {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Don't ask again for this phone")
                    role: "body"
                }
            }
            Row {
                anchors.right: parent.right
                spacing: 10
                Button {
                    variant: "text"
                    text: qsTr("Not now")
                    onClicked: Agents.folderPromptAnswer(false)
                }
                Button {
                    text: qsTr("Allow")
                    onClicked: {
                        if (folderPromptSheet.always)
                            AppController.setDeviceToggle(folderPromptSheet.prompt.device, "agent_folders", true)
                        Agents.folderPromptAnswer(true)
                    }
                }
            }
        }
    }

    Sheet {
        id: agentSessionsPromptSheet
        opened: AppController.agentSessionsPromptDeviceId.length > 0
        cardWidth: 440
        onOpenedChanged: {
            if (!opened && AppController.agentSessionsPromptDeviceId.length > 0)
                AppController.dismissAgentSessionsPrompt()
        }
        Column {
            width: parent.width
            spacing: 16
            Avatar {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 56; height: 56
                iconPath: Icons.terminal
                emphasized: true
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("Let %1 see sessions started on this PC?").arg(AppController.agentSessionsPromptDeviceName)
                role: "headline"
                wrapMode: Text.WordWrap
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("It will be able to list and read the Claude and Codex sessions you start here in a terminal or the Claude app, in any folder, including what you and the agent wrote. It can't type into them. Once one ends, it can continue it as a thread in your agent folders. It sees each folder's name, never its path.")
                role: "body"
                muted: true
                wrapMode: Text.WordWrap
            }
            Row {
                anchors.right: parent.right
                spacing: 10
                Button {
                    variant: "text"
                    text: qsTr("Not now")
                    onClicked: AppController.dismissAgentSessionsPrompt()
                }
                Button {
                    text: qsTr("Allow")
                    onClicked: AppController.allowAgentSessionsPrompt()
                }
            }
        }
    }

    Sheet {
        id: agentReplyPromptSheet
        opened: AppController.agentReplyPromptDeviceId.length > 0
        cardWidth: 440
        onOpenedChanged: {
            if (!opened && AppController.agentReplyPromptDeviceId.length > 0)
                AppController.dismissAgentReplyPrompt()
        }
        Column {
            width: parent.width
            spacing: 16
            Avatar {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 56; height: 56
                iconPath: Icons.terminal
                emphasized: true
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("Let %1 type replies into Claude and Codex sessions on this PC?").arg(AppController.agentReplyPromptDeviceName)
                role: "headline"
                wrapMode: Text.WordWrap
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("When you send a reply from the phone, G7 brings the session's terminal window forward, pastes your message and presses Enter. It won't while the PC is locked or someone is using it, and it asks on the phone the first time for each window.")
                role: "body"
                muted: true
                wrapMode: Text.WordWrap
            }
            Row {
                anchors.right: parent.right
                spacing: 10
                Button {
                    variant: "text"
                    text: qsTr("Not now")
                    onClicked: AppController.dismissAgentReplyPrompt()
                }
                Button {
                    text: qsTr("Allow")
                    onClicked: AppController.allowAgentReplyPrompt()
                }
            }
        }
    }

    Sheet {
        id: blePromptSheet
        opened: AppController.blePromptDeviceId.length > 0
        cardWidth: 440
        onOpenedChanged: {
            if (!opened && AppController.blePromptDeviceId.length > 0)
                AppController.dismissBlePrompt()
        }
        Column {
            width: parent.width
            spacing: 16
            Avatar {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 56; height: 56
                iconPath: Icons.bluetooth
                emphasized: true
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("Let %1 use Bluetooth with this PC?").arg(AppController.blePromptDeviceName)
                role: "headline"
                wrapMode: Text.WordWrap
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("%1 wants its touchpad and keyboard to reach this PC over Bluetooth. It also lets this PC ring it, turn on its hotspot and pass small copied text with no network. You can change this in Settings.").arg(AppController.blePromptDeviceName)
                role: "body"
                muted: true
                wrapMode: Text.WordWrap
            }
            Row {
                anchors.right: parent.right
                spacing: 10
                Button {
                    variant: "text"
                    text: qsTr("Not now")
                    onClicked: AppController.dismissBlePrompt()
                }
                Button {
                    text: qsTr("Allow")
                    onClicked: AppController.allowBleLink(AppController.blePromptDeviceId)
                }
            }
        }
    }

    Sheet {
        id: pcMirrorPromptSheet
        opened: AppController.pcMirrorPromptDeviceId.length > 0
        cardWidth: 460
        onOpenedChanged: {
            if (!opened && AppController.pcMirrorPromptDeviceId.length > 0)
                AppController.dismissPcMirrorPrompt()
        }
        Column {
            width: parent.width
            spacing: 16
            Avatar {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 56; height: 56
                iconPath: Icons.mirror
                emphasized: true
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("Allow %1 to view this PC's screen?").arg(AppController.pcMirrorPromptDeviceName)
                role: "headline"
                wrapMode: Text.WordWrap
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("%1 wants to view this PC's screen. Control needs Remote mouse, keyboard & Deck in Settings.").arg(AppController.pcMirrorPromptDeviceName)
                role: "body"
                muted: true
                wrapMode: Text.WordWrap
            }
            Row {
                anchors.right: parent.right
                spacing: 10
                Button {
                    variant: "text"
                    text: qsTr("Not now")
                    onClicked: AppController.dismissPcMirrorPrompt()
                }
                Button {
                    variant: "tonal"
                    text: qsTr("Allow")
                    onClicked: AppController.allowPcMirrorOnce(AppController.pcMirrorPromptDeviceId)
                }
                Button {
                    text: qsTr("Allow for this device")
                    onClicked: AppController.allowPcMirrorDevice(AppController.pcMirrorPromptDeviceId)
                }
            }
        }
    }

    Sheet {
        id: continuityPasteSheet
        opened: AppController.continuityPastePromptVisible
        cardWidth: 440
        onOpenedChanged: {
            if (!opened && AppController.continuityPastePromptVisible)
                AppController.dismissContinuityPaste()
        }
        Column {
            width: parent.width
            spacing: 16
            Avatar {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 56; height: 56
                iconPath: Icons.camera
                emphasized: true
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: AppController.continuityPastePromptTitle.length > 0
                    ? AppController.continuityPastePromptTitle
                    : qsTr("Photo ready on clipboard")
                role: "headline"
                wrapMode: Text.WordWrap
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: AppController.continuityPastePromptBody
                role: "body"
                muted: true
                wrapMode: Text.WordWrap
            }
            Row {
                anchors.right: parent.right
                spacing: 10
                Button {
                    variant: "text"
                    text: qsTr("Keep on clipboard")
                    onClicked: AppController.dismissContinuityPaste()
                }
                Button {
                    text: qsTr("Paste into active window")
                    onClicked: AppController.confirmContinuityPaste()
                }
            }
        }
    }
}
