// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// Mirroring's quality, sound both ways, the phone as microphone and webcam.
Column {
    id: section

    signal outputsRequested()

    spacing: 14

    SettingGroup {
        width: parent.width
        SettingRow {
            width: parent.width
            iconPath: Icons.mirror
            title: qsTr("Mirror quality")
            description: Preferences.mirrorQuality === "sharper"
                ? qsTr("Full resolution · needs good Wi-Fi or USB")
                : Preferences.mirrorQuality === "smoother"
                ? qsTr("Holds up on weak Wi-Fi")
                : qsTr("From the next time you mirror")
            Segmented {
                options: [
                    { value: "balanced", label: qsTr("Balanced") },
                    { value: "sharper", label: qsTr("Sharper") },
                    { value: "smoother", label: qsTr("Smoother") }
                ]
                value: Preferences.mirrorQuality
                onPicked: (value) => Preferences.mirrorQuality = value
            }
        }
    }

    SettingGroup {
        width: parent.width
        Column {
            width: parent.width

            SettingRow {
                id: streamAudioRow
                width: parent.width
                iconPath: Icons.speaker
                title: qsTr("Stream PC audio to phone")
                Toggle {
                    label: qsTr("Stream PC audio to phone")
                    checked: Preferences.streamPcAudioToPhone
                    onToggled: (on) => Preferences.streamPcAudioToPhone = on
                }
            }
            SettingRow {
                id: pauseOnCallRow
                width: parent.width
                iconPath: Icons.pause
                title: qsTr("Pause media during calls")
                description: qsTr("When the phone rings")
                Toggle {
                    label: qsTr("Pause media during calls")
                    checked: Preferences.pauseMediaOnCall
                    onToggled: (on) => Preferences.pauseMediaOnCall = on
                }
            }
            SettingRow {
                width: parent.width
                iconPath: Icons.bluetooth
                title: qsTr("Call audio on this PC")
                description: qsTr("Connect automatically when a call rings")
                Toggle {
                    label: qsTr("Call audio on this PC")
                    checked: Preferences.autoCallAudio
                    onToggled: (on) => Preferences.autoCallAudio = on
                }
            }

            SettingRow {
                width: parent.width
                iconPath: Icons.soundOff
                title: qsTr("Mute this PC while a phone watches")
                description: qsTr("The phone still plays it")
                Toggle {
                    label: qsTr("Mute this PC while a phone watches")
                    checked: Preferences.muteWhileWatched
                    onToggled: (on) => Preferences.muteWhileWatched = on
                }
            }

            // Phone as microphone: its sound plays into an output; a
            // virtual audio cable's other end is a microphone apps can pick.
            SettingRow {
                width: parent.width
                iconPath: Icons.mic
                title: qsTr("Phone as microphone")
                description: PhoneMic.phase === "live"
                    ? qsTr("Live from %1, playing into %2.").arg(PhoneMic.deviceName).arg(PhoneMic.outputName)
                    : PhoneMic.phase === "asking"
                        ? qsTr("Tap Start on %1.").arg(PhoneMic.deviceName)
                        : PhoneMic.cable
                            ? qsTr("Plays into %1, so apps can pick its other end as a microphone.").arg(PhoneMic.outputName)
                            : qsTr("Plays into %1").arg(PhoneMic.outputName)
                Row {
                    spacing: 8
                    Button {
                        variant: "outline"
                        size: "sm"
                        text: qsTr("Output")
                        onClicked: {
                            PhoneMic.refresh()
                            section.outputsRequested()
                        }
                    }
                    Button {
                        size: "sm"
                        variant: PhoneMic.phase === "off" ? "fill" : "tonal"
                        enabled: PhoneMic.phase !== "off" || PhoneMic.device !== ""
                        text: PhoneMic.phase === "off" ? qsTr("Start") : qsTr("Stop")
                        onClicked: PhoneMic.phase === "off" ? PhoneMic.start(PhoneMic.device) : PhoneMic.stop()
                    }
                }
            }

            SettingRow {
                width: parent.width
                iconPath: Icons.mic
                iconColor: Theme.tintTeal
                title: qsTr("Microphone volume")
                description: qsTr("%1%").arg(PhoneMic.gain)
                ValueSlider {
                    width: 200
                    from: PhoneMic.minGain
                    to: PhoneMic.maxGain
                    step: 10
                    value: PhoneMic.gain
                    label: qsTr("Microphone volume")
                    valueText: qsTr("%1%").arg(PhoneMic.gain)
                    onMoved: (v) => PhoneMic.setLoudness(v)
                }
            }

            SettingRow {
                width: parent.width
                iconPath: Icons.video
                title: qsTr("Virtual camera add-on")
                description: Webcam.addonRegistered
                    ? qsTr("Ready for video calls")
                    : qsTr("Loads v4l2loopback · asks for your password")
                Row {
                    spacing: 12
                    Spinner {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: Webcam.addonBusy
                    }
                    Row {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: Webcam.addonRegistered
                        spacing: 6
                        StatusDot {
                            anchors.verticalCenter: parent.verticalCenter
                            online: true
                        }
                        Txt {
                            anchors.verticalCenter: parent.verticalCenter
                            role: "bodySmall"
                            muted: true
                            text: qsTr("Ready")
                        }
                    }
                    Button {
                        anchors.verticalCenter: parent.verticalCenter
                        variant: Webcam.addonRegistered ? "outline" : "tonal"
                        size: "sm"
                        enabled: !Webcam.addonBusy
                        text: Webcam.addonRegistered ? qsTr("Remove") : qsTr("Set up")
                        onClicked: Webcam.addonRegistered ? Webcam.removeAddon() : Webcam.setupAddon()
                    }
                }
            }

            SettingRow {
                width: parent.width
                visible: DeviceList.count > 1
                iconPath: Icons.phone
                title: qsTr("Phone")
                Row {
                    spacing: 8
                    Repeater {
                        model: DeviceList
                        delegate: Chip {
                            required property string deviceId
                            required property string name
                            interactive: true
                            text: name
                            selected: Webcam.selectedPhone === deviceId
                            onClicked: Webcam.selectPhone(deviceId)
                        }
                    }
                }
            }

            SettingRow {
                id: cameraSelectRow
                width: parent.width
                iconPath: Icons.camera
                title: qsTr("Camera")
                Segmented {
                    options: [
                        { value: "back", label: qsTr("Back") },
                        { value: "front", label: qsTr("Front") }
                    ]
                    value: Webcam.camera
                    onPicked: (value) => Webcam.setCamera(value)
                }
            }
            SettingRow {
                id: mirrorCamRow
                width: parent.width
                iconPath: Icons.flip
                title: qsTr("Mirror image")
                Toggle {
                    label: qsTr("Mirror image")
                    checked: Webcam.mirror
                    onToggled: (on) => Webcam.setMirrorImage(on)
                }
            }

            SettingRow {
                width: parent.width
                iconPath: Icons.camera
                title: qsTr("Resolution")
                Segmented {
                    // 4K only when the phone's camera in use can stream it.
                    options: [
                        { value: "720", label: "720p" },
                        { value: "1080", label: "1080p" }
                    ].concat(Webcam.uhd ? [{ value: "2160", label: "4K" }] : [])
                    value: String(Webcam.height)
                    onPicked: (value) => Webcam.setResolution(Number(value))
                }
            }

            Column {
                width: parent.width
                spacing: 10
                topPadding: 8
                Item {
                    width: parent.width
                    height: Math.max(webcamStatusLabel.height, webcamStartBtn.height)
                    Txt {
                        id: webcamStatusLabel
                        anchors.left: parent.left
                        anchors.right: webcamStartBtn.left
                        anchors.rightMargin: 12
                        anchors.verticalCenter: parent.verticalCenter
                        role: "bodySmall"
                        muted: Webcam.phase !== "streaming"
                        elide: Text.ElideRight
                        text: Webcam.statusText.length > 0
                            ? Webcam.statusText
                            : (Webcam.selectedPhoneName.length > 0
                               ? qsTr("Preview · %1").arg(Webcam.selectedPhoneName)
                               : qsTr("Pair a phone to use its camera as a webcam"))
                    }
                    Button {
                        id: webcamStartBtn
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        enabled: DeviceList.count > 0
                        variant: Webcam.phase === "streaming" || Webcam.phase === "asking" ? "outline" : "tonal"
                        size: "sm"
                        iconPath: Webcam.phase === "streaming" || Webcam.phase === "asking" ? Icons.close : Icons.video
                        text: Webcam.phase === "streaming" || Webcam.phase === "asking"
                            ? qsTr("Stop webcam")
                            : qsTr("Start webcam")
                        onClicked: {
                            if (Webcam.phase === "streaming" || Webcam.phase === "asking")
                                Webcam.stop()
                            else
                                Webcam.start("")
                        }
                    }
                }
                Rectangle {
                    width: parent.width
                    height: Math.round(width * 9 / 16)
                    radius: Theme.radiusMd
                    color: Theme.raised
                    border.width: 1
                    border.color: Theme.outlineVariant
                    clip: true
                    VideoView {
                        anchors.fill: parent
                        stream: "webcam"
                    }
                }
            }
        }
    }
}
