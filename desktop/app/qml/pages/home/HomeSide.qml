// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The phone itself, beside its notifications on Home: a call, its link and
// battery, the webcam, controls, sound, what's playing and what's on its way.
Flickable {
    id: sideScroll

    required property HomeDevice phone
    required property bool pageActive
    required property HomeText words
    required property ListModel sendQueue
    required property int sendQueueWaiting
    required property var localsendPeers
    readonly property bool confirmWifiOff: phoneControls.confirmWifiOff

    signal nicknameRequested()
    signal localsendRequested(string deviceId)

    contentHeight: side.height + 32
    boundsBehavior: Flickable.StopAtBounds
    clip: true

    Column {
        id: side
        x: 16
        y: 16
        width: sideScroll.width - 32
        spacing: 14

        // The call on the phone: ringing or in progress.
        Binding { target: PhoneCall; property: "device"; value: sideScroll.phone.deviceId; when: sideScroll.phone.visible; restoreMode: Binding.RestoreNone }
        CallCard {
            width: parent.width
            visible: sideScroll.phone.callHere
        }

        // ---- The phone and this PC, the link between them ----
        DevicePair {
            width: parent.width
            maker: sideScroll.phone.maker
            kind: sideScroll.phone.kind
            online: sideScroll.phone.online
            phoneName: sideScroll.phone.name
            // The model is often a code (like "SM-X000"), so only the version.
            phoneDetail: [sideScroll.phone.osVersion.length > 0 ? qsTr("Android %1").arg(sideScroll.phone.osVersion) : "",
                          sideScroll.phone.cellType].filter(s => s.length > 0).join(" · ")
            distro: AppController.distro
            pcName: AppController.deviceName
            pcDetail: AppController.osLabel
            nameActions: IconButton {
                width: 24; height: 24
                iconSize: 12
                iconPath: Icons.edit
                label: sideScroll.phone.hasNickname ? qsTr("Change nickname") : qsTr("Set nickname")
                onClicked: sideScroll.nicknameRequested()
            }
            TextAction {
                iconPath: !sideScroll.phone.online ? Icons.unlink
                          : sideScroll.phone.path === "usb" ? Icons.usb
                          : sideScroll.phone.path === "relay" ? Icons.globe
                          : (sideScroll.phone.wifiBars < 0 && sideScroll.phone.cellBars >= 0 ? Icons.signal : Icons.wifi)
                iconColor: sideScroll.phone.online ? Theme.tintTeal : Theme.surfaceContentVariant
                Accessible.description: qsTr("Check the connection")
                text: sideScroll.phone.online
                      ? (sideScroll.phone.path === "relay"
                         ? (sideScroll.phone.rttMs >= 1 ? qsTr("Away · %1 ms").arg(sideScroll.phone.rttMs) : qsTr("Away"))
                         : (sideScroll.phone.path === "usb"
                            ? (sideScroll.phone.rttMs >= 1 ? qsTr("USB · %1 ms").arg(sideScroll.phone.rttMs) : qsTr("USB"))
                            : (sideScroll.phone.wifiBars >= 0
                               ? (sideScroll.phone.rttMs >= 1 ? qsTr("Wi‑Fi · %1 ms").arg(sideScroll.phone.rttMs) : qsTr("Wi‑Fi"))
                               : (sideScroll.phone.cellBars >= 0
                                  ? ((sideScroll.phone.cellType.length > 0 ? sideScroll.phone.cellType : qsTr("Cellular"))
                                     + (sideScroll.phone.rttMs >= 1 ? qsTr(" · %1 ms").arg(sideScroll.phone.rttMs) : ""))
                                  : (sideScroll.phone.rttMs >= 1 ? qsTr("Wi‑Fi · %1 ms").arg(sideScroll.phone.rttMs) : qsTr("Wi‑Fi"))))))
                      : !sideScroll.phone.reconnect ? qsTr("Not reconnecting")
                      : (sideScroll.phone.lastSeen > 0 ? qsTr("Offline · %1").arg(sideScroll.words.relativeTime(sideScroll.phone.lastSeen))
                                           : qsTr("Offline"))
                onClicked: AppController.runDoctor()
            }
        }

        Txt {
            width: parent.width
            visible: !sideScroll.phone.online && sideScroll.phone.reconnect && sideScroll.phone.why.length > 0
            text: sideScroll.phone.why
            role: "bodySmall"
            muted: true
            wrapMode: Text.WordWrap
        }

        // ---- What to do about the link ----
        Flow {
            width: parent.width
            spacing: 4
            visible: sideScroll.phone.reconnect || !sideScroll.phone.online
            // Stays paired, and stays disconnected until Reconnect (GitHub #48).
            TextAction {
                visible: sideScroll.phone.reconnect && sideScroll.phone.online
                text: qsTr("Disconnect")
                onClicked: AppController.setReconnect(sideScroll.phone.deviceId, false)
            }
            TextAction {
                visible: sideScroll.phone.reconnect && !sideScroll.phone.online
                text: qsTr("Stop reconnecting")
                onClicked: AppController.setReconnect(sideScroll.phone.deviceId, false)
            }
            TextAction {
                visible: !sideScroll.phone.online
                text: sideScroll.phone.reconnect ? qsTr("Troubleshoot") : qsTr("Reconnect")
                onClicked: sideScroll.phone.reconnect ? AppController.runDoctor()
                                          : AppController.setReconnect(sideScroll.phone.deviceId, true)
            }
        }

        // ---- Battery ----
        Column {
            width: parent.width
            spacing: 6
            visible: sideScroll.phone.battery >= 0
            Item {
                width: parent.width
                height: batteryText.height
                Txt {
                    role: "bodySmall"
                    muted: true
                    text: qsTr("Battery")
                }
                Txt {
                    id: batteryText
                    anchors.right: parent.right
                    role: "bodySmall"
                    color: Theme.batteryColor(sideScroll.phone.battery)
                    text: sideScroll.phone.charging ? qsTr("%1% · charging").arg(sideScroll.phone.battery) : qsTr("%1%").arg(sideScroll.phone.battery)
                }
            }
            Rectangle {
                width: parent.width
                height: 4
                radius: 2
                color: Theme.selection
                Rectangle {
                    width: parent.width * Math.max(0, Math.min(100, sideScroll.phone.battery)) / 100
                    height: parent.height
                    radius: 2
                    color: Theme.batteryColor(sideScroll.phone.battery)
                }
            }
            Txt {
                width: parent.width
                visible: text.length > 0
                role: "bodySmall"
                muted: true
                text: sideScroll.phone.charging ? sideScroll.words.formatChargeEta(sideScroll.phone.batteryFullIn) : ""
            }
        }

        // ---- The webcam, while it streams ----
        HomeWebcam {
            width: parent.width
            visible: sideScroll.phone.webcamHere
            phone: sideScroll.phone
        }

        // ---- Phone controls ----
        HomePhoneControls {
            id: phoneControls
            width: parent.width
            phone: sideScroll.phone
            pageActive: sideScroll.pageActive
        }

        // ---- Sound between the two ----
        Column {
            width: parent.width
            spacing: 0
            SwitchBar {
                width: parent.width
                iconPath: Icons.speaker
                tint: Theme.tintTeal
                title: qsTr("Phone as speaker")
                checked: Preferences.streamPcAudioToPhone
                onToggled: (on) => Preferences.streamPcAudioToPhone = on
            }
            // Play on phone: the video playing on this PC, on the phone.
            // Greyed out until a video plays.
            SwitchBar {
                readonly property string watch: MediaList.playOnPhoneState
                width: parent.width
                iconPath: Icons.video
                tint: Theme.tintBlue
                title: qsTr("Play on phone")
                enabled: watch !== "off" || MediaList.canPlayOnPhone
                checked: watch !== "off"
                caption: watch === "watching" ? qsTr("On %1").arg(MediaList.playOnPhoneName)
                    : watch === "asking" ? qsTr("Tap the notification on %1").arg(MediaList.playOnPhoneName)
                    : ""
                onToggled: (on) => MediaList.setPlayOnPhone(on)
            }
            // The phone's sound out of this PC's speakers, without a mirror window.
            SwitchBar {
                width: parent.width
                visible: sideScroll.phone.phoneSound !== "off" || (sideScroll.phone.online && sideScroll.phone.feature("mirroring.sound").state === "available")
                iconPath: Icons.music
                tint: Theme.tintPink
                title: qsTr("Phone sound here")
                checked: sideScroll.phone.phoneSound !== "off"
                caption: sideScroll.phone.phoneSound === "asking" ? qsTr("Allow it on %1").arg(sideScroll.phone.name) : ""
                onToggled: (on) => MediaList.setPhoneSound(sideScroll.phone.deviceId, on)
            }
            // The phone's media over Bluetooth (the bt_media device toggle,
            // as in Settings). Off, it stays on the phone's headphones.
            SwitchBar {
                readonly property var toggle: AppController.capsRevision >= 0 && AppController.togglesRevision >= 0
                    ? AppController.deviceToggles(sideScroll.phone.deviceId).find((t) => t.name === "bt_media") : undefined
                width: parent.width
                visible: toggle !== undefined
                iconPath: Icons.bluetooth
                tint: Theme.tintBlue
                title: qsTr("Phone media on this PC")
                caption: qsTr("Over Bluetooth")
                checked: Boolean(toggle && toggle.on)
                onToggled: (on) => AppController.setDeviceToggle(sideScroll.phone.deviceId, "bt_media", on)
            }
        }

        // ---- Now playing (phone or this PC) ----
        QtObject {
            id: media
            readonly property int phoneRow: MediaList.revision >= 0 ? MediaList.firstFor(sideScroll.phone.deviceId) : -1
            readonly property int localRow: MediaList.revision >= 0 ? MediaList.firstFor("local") : -1
            readonly property bool hasBoth: phoneRow >= 0 && localRow >= 0
            readonly property bool phonePlaying: phoneRow >= 0 && MediaList.revision >= 0 && MediaList.isPlaying(phoneRow)
            readonly property bool localPlaying: localRow >= 0 && MediaList.revision >= 0 && MediaList.isPlaying(localRow)
            property string preferred: ""
            onPhonePlayingChanged: {
                if (phonePlaying && !localPlaying && preferred !== "phone")
                    Qt.callLater(() => {
                        if (media.phonePlaying && !media.localPlaying)
                            media.preferred = "phone"
                    })
            }
            onLocalPlayingChanged: {
                if (localPlaying && !phonePlaying && preferred !== "local")
                    Qt.callLater(() => {
                        if (media.localPlaying && !media.phonePlaying)
                            media.preferred = "local"
                    })
            }
            readonly property int activeRow: {
                if (preferred === "local" && localRow >= 0)
                    return localRow
                if (preferred === "phone" && phoneRow >= 0)
                    return phoneRow
                if (localPlaying && !phonePlaying && localRow >= 0)
                    return localRow
                if (phonePlaying && !localPlaying && phoneRow >= 0)
                    return phoneRow
                if (phoneRow >= 0)
                    return phoneRow
                return localRow
            }
        }
        Column {
            width: parent.width
            spacing: 8
            Txt {
                text: qsTr("Now playing")
                role: "label"
                muted: true
            }
            Txt {
                visible: media.activeRow < 0
                role: "bodySmall"
                muted: true
                text: qsTr("Nothing playing")
            }
            Repeater {
                model: MediaList
                delegate: NowPlaying {
                    required property int index
                    visible: MediaList.revision >= 0 && index === media.activeRow
                    width: visible ? side.width : 0
                    embeddedInHero: true
                    hasMultipleSources: media.hasBoth
                    phoneVolume: phoneControls.state ? phoneControls.state.volume : 65
                    onSourceSelected: (src) => media.preferred = src
                }
            }
        }

        // On its way: waiting to send, transfers and LocalSend nearby, then
        // the latest on the timeline.
        HomeTransfers {
            width: parent.width
            phone: sideScroll.phone
            words: sideScroll.words
            sendQueue: sideScroll.sendQueue
            sendQueueWaiting: sideScroll.sendQueueWaiting
            localsendPeers: sideScroll.localsendPeers
            onLocalsendRequested: (deviceId) => sideScroll.localsendRequested(deviceId)
        }
    }

    TouchpadGlide { view: sideScroll }
}
