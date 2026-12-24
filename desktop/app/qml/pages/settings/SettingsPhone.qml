// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The chosen phone: what it may do, what is off until it's turned on, and
// what this PC does with it.
Column {
    id: section

    required property string currentSection
    required property int selectedDeviceIndex
    signal pairRequested()
    signal unpairRequested(string deviceId, string deviceName)
    // The saved Wi-Fi networks, for the row that shows the one picked.
    signal networksRequested(string deviceId, Item row)

    readonly property var toggleNames: ({
        notifications: qsTr("Notifications"),
        messages: qsTr("Messages"),
        calls: qsTr("Calls"),
        contacts: qsTr("Contacts"),
        clipboard: qsTr("Clipboard"),
        files: qsTr("Files"),
        recordings: qsTr("Voice recordings"),
        media: qsTr("Media controls"),
        photos: qsTr("Photos"),
        toggles: qsTr("Phone controls"),
        pc_actions: qsTr("Lock, sleep and wake"),
        mirroring: qsTr("Mirroring"),
        agent_apps: qsTr("Apps you're building, for agents"),
        pc_mirror: qsTr("See this screen"),
        webcam: qsTr("Webcam"),
        mic: qsTr("Phone as microphone"),
        storage: qsTr("Phone storage in Files"),
        remote_input: qsTr("Control this PC"),
        commands: qsTr("Run Deck shell commands"),
        remote_files: qsTr("Browse PC folders"),
        bt_media: qsTr("Phone media on this PC"),
        ble_link: qsTr("Bluetooth link"),
        agents: qsTr("Agents"),
        agent_push: qsTr("Push and open pull requests"),
        agent_folders: qsTr("Add agent folders without asking"),
        agent_sessions: qsTr("Sessions on this PC"),
        agent_reply: qsTr("Reply to sessions on this PC")
    })
    readonly property var toggleDetails: ({
        notifications: qsTr("Show on this PC"),
        messages: qsTr("Read and reply"),
        calls: qsTr("Answer and dial"),
        contacts: qsTr("Names and numbers"),
        clipboard: qsTr("Both ways"),
        files: qsTr("Send and receive"),
        recordings: qsTr("Voice notes to this PC"),
        media: qsTr("Play, pause and skip"),
        photos: qsTr("Browse and save"),
        toggles: qsTr("Wi-Fi, Do not disturb, torch"),
        pc_actions: qsTr("From the phone"),
        mirroring: qsTr("Screen and app windows"),
        agent_apps: qsTr("Claude and Codex can open and try them, once you allow it in the chat"),
        pc_mirror: qsTr("Mirror the PC to the phone"),
        webcam: qsTr("Use the phone camera"),
        mic: qsTr("Use the phone microphone"),
        storage: qsTr("Its folders in your file manager"),
        remote_input: qsTr("Mouse, keyboard and Deck"),
        commands: qsTr("Only for a phone you trust"),
        remote_files: qsTr("Your PC's folders on the phone"),
        bt_media: qsTr("Over Bluetooth. Off: it keeps playing on the phone's own speaker or headphones"),
        ble_link: qsTr("Its touchpad and keyboard, ringing it, its hotspot and small copied text over Bluetooth. Turn it on on the phone too"),
        agents: qsTr("Start and answer coding agents from this phone"),
        agent_push: qsTr("This phone can push commits and open pull requests from your threads. It asks on the phone each time and tells you here."),
        agent_folders: qsTr("This phone can make a folder on this PC an agent folder without asking here first. You're told each time."),
        agent_sessions: qsTr("See Claude and Codex sessions you started on this PC yourself"),
        agent_reply: qsTr("Type replies into those sessions' terminal windows, switching to their tab, and close a session there when this phone moves it to G7. Replies are never typed while the PC is locked, and wait while it's in use")
    })
    readonly property var toggleTints: ({
        notifications: Theme.tintBlue,
        messages: Theme.tintBlue,
        calls: Theme.tintTeal,
        contacts: Theme.tintTeal,
        clipboard: Theme.tintLavender,
        files: Theme.tintAmber,
        recordings: Theme.tintRed,
        media: Theme.tintPink,
        photos: Theme.tintCoral,
        toggles: Theme.tintLavender,
        pc_actions: Theme.tintRed,
        mirroring: Theme.tintPink,
        agent_apps: Theme.tintLavender,
        pc_mirror: Theme.tintBlue,
        webcam: Theme.tintCoral,
        mic: Theme.tintRed,
        storage: Theme.tintAmber,
        remote_input: Theme.tintTeal,
        commands: Theme.tintGreen,
        remote_files: Theme.tintAmber,
        bt_media: Theme.tintBlue,
        ble_link: Theme.tintBlue,
        agents: Theme.tintLavender,
        agent_push: Theme.tintLavender,
        agent_folders: Theme.tintLavender,
        agent_sessions: Theme.tintLavender,
        agent_reply: Theme.tintLavender
    })
    // Higher-trust access: off until the user turns it on.
    readonly property var optInKeys: ["remote_input", "remote_files", "pc_mirror", "pc_actions", "commands", "storage", "ble_link", "agents", "agent_push", "agent_folders", "agent_sessions", "agent_reply"]

    readonly property var toggleIcons: ({
        notifications: Icons.bell,
        messages: Icons.messages,
        calls: Icons.call,
        contacts: Icons.person,
        clipboard: Icons.clipboard,
        files: Icons.send,
        recordings: Icons.mic,
        media: Icons.music,
        photos: Icons.photo,
        toggles: Icons.toggles,
        pc_actions: Icons.lock,
        mirroring: Icons.mirror,
        agent_apps: Icons.phone,
        pc_mirror: Icons.laptop,
        webcam: Icons.video,
        mic: Icons.mic,
        storage: Icons.folder,
        remote_input: Icons.mouse,
        commands: Icons.terminal,
        remote_files: Icons.folder,
        bt_media: Icons.bluetooth,
        ble_link: Icons.bluetooth,
        agents: Icons.terminal,
        agent_push: AgentGitGlyphs.up,
        agent_folders: Icons.folder,
        agent_sessions: Icons.terminal,
        agent_reply: Icons.terminal
    })

    spacing: 14

    // No phone yet.
    SettingGroup {
        visible: DeviceList.count === 0
        SettingRow {
            width: parent.width
            iconPath: Icons.phone
            iconColor: Theme.accent
            title: qsTr("No phone paired")
            Button {
                size: "sm"
                iconPath: Icons.plus
                text: qsTr("Pair a phone")
                onClicked: section.pairRequested()
            }
        }
    }

    // The chosen phone (only one shows at a time).
    Repeater {
        model: section.currentSection === "devices" ? DeviceList : null
        delegate: Column {
            id: deviceCard
            required property int index
            required property string deviceId
            required property string name
            required property bool online
            required property double pairedAt
            required property string power
            required property string maker
            visible: index === section.selectedDeviceIndex
            width: visible ? section.width : 0
            spacing: 14

            // Re-read when toggles (and so capabilities) change.
            readonly property var toggles: AppController.capsRevision >= 0 && AppController.togglesRevision >= 0
                                           ? AppController.deviceToggles(deviceId) : []
            readonly property var canItems: toggles.filter((t) => section.optInKeys.indexOf(t.name) < 0)
            readonly property var optInItems: section.optInKeys
                .map((k) => toggles.find((t) => t.name === k))
                .filter((t) => t !== undefined)
            readonly property string powerText: power === "elevated" ? qsTr("Elevated")
                : power === "assist" ? qsTr("Assist") : power === "basic" ? qsTr("Basic") : ""

            Item {
                width: parent.width
                height: 32
                DeviceMark {
                    id: phoneGlyph
                    x: Theme.rowPadding
                    anchors.verticalCenter: parent.verticalCenter
                    height: 20
                    width: Math.round(height * aspect)
                    maker: deviceCard.maker
                    strict: true
                    fallbackColor: Theme.accent
                }
                Txt {
                    id: phoneName
                    anchors.left: phoneGlyph.right
                    anchors.leftMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, parent.width * 0.4)
                    text: deviceCard.name
                    weight: 500
                }
                Txt {
                    anchors.left: phoneName.right
                    anchors.leftMargin: 10
                    anchors.right: unpair.left
                    anchors.rightMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    role: "bodySmall"
                    muted: true
                    text: [
                        deviceCard.pairedAt > 0
                            ? qsTr("Paired %1").arg(new Date(deviceCard.pairedAt * 1000).toLocaleDateString(Qt.locale(), "d MMM"))
                            : "",
                        deviceCard.powerText,
                        deviceCard.online ? "" : qsTr("Not connected")
                    ].filter((p) => p.length > 0).join(" · ")
                }
                SettingsDangerAction {
                    id: unpair
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Unpair")
                    onClicked: section.unpairRequested(deviceCard.deviceId, deviceCard.name)
                }
            }

            SettingGroup {
                title: qsTr("This phone can")
                Repeater {
                    model: deviceCard.canItems
                    delegate: SettingRow {
                        required property var modelData
                        width: parent.width
                        iconPath: section.toggleIcons[modelData.name] || ""
                        iconColor: section.toggleTints[modelData.name] || Theme.surfaceContentVariant
                        title: section.toggleNames[modelData.name] || modelData.name
                        description: section.toggleDetails[modelData.name] || ""
                        Toggle {
                            label: section.toggleNames[modelData.name] || modelData.name
                            checked: Boolean(modelData.on)
                            onToggled: (on) => AppController.setDeviceToggle(deviceCard.deviceId, modelData.name, on)
                        }
                    }
                }
            }

            SettingGroup {
                visible: deviceCard.optInItems.length > 0
                title: qsTr("Off until you turn them on")
                Repeater {
                    model: deviceCard.optInItems
                    delegate: SettingRow {
                        required property var modelData
                        width: parent.width
                        iconPath: section.toggleIcons[modelData.name] || ""
                        iconColor: section.toggleTints[modelData.name] || Theme.surfaceContentVariant
                        title: section.toggleNames[modelData.name] || modelData.name
                        description: section.toggleDetails[modelData.name] || ""
                        Row {
                            spacing: 8
                            TextAction {
                                visible: modelData.name === "storage" && Boolean(modelData.on)
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTr("Open")
                                onClicked: AppController.openPhoneStorage(deviceCard.deviceId)
                            }
                            Toggle {
                                anchors.verticalCenter: parent.verticalCenter
                                label: section.toggleNames[modelData.name] || modelData.name
                                checked: Boolean(modelData.on)
                                onToggled: (on) => AppController.setDeviceToggle(deviceCard.deviceId, modelData.name, on)
                            }
                        }
                    }
                }
            }

            SettingGroup {
                title: qsTr("On this PC")
                // Instant Hotspot: the saved Wi-Fi network the PC joins
                // after this phone turns its hotspot on.
                SettingRow {
                    id: hotspotRow
                    width: parent.width
                    property string network: AppController.hotspotNetwork(deviceCard.deviceId)
                    iconPath: Icons.hotspot
                    title: qsTr("Join its hotspot")
                    description: hotspotRow.network.length > 0
                        ? qsTr("Joins %1").arg(hotspotRow.network)
                        : qsTr("Join it once from the system's Wi-Fi list first")
                    TextAction {
                        text: qsTr("Choose network")
                        onClicked: section.networksRequested(deviceCard.deviceId, hotspotRow)
                    }
                }
                SettingRow {
                    width: parent.width
                    iconPath: Icons.screenOff
                    title: qsTr("Keep its screen off")
                    description: qsTr("While mirroring · needs Elevated")
                    Toggle {
                        label: qsTr("Keep phone screen off")
                        checked: JSON.parse(Mirror.keepScreenOffPhones || "[]").indexOf(deviceCard.deviceId) >= 0
                        onToggled: (on) => Mirror.setKeepScreenOff(deviceCard.deviceId, on)
                    }
                }
            }
        }
    }
}
