// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The PC's live sound state, both volumes and the phone's microphone.
Flickable {
    id: side

    required property string deviceId

    // The phone's media volume, from its last reported controls.
    readonly property int phoneVolume: {
        const _rev = AppController.phoneTogglesRevision
        if (side.deviceId.length === 0)
            return -1
        try {
            const raw = AppController.phoneToggles(side.deviceId)
            if (raw.length === 0)
                return -1
            const t = JSON.parse(raw)
            return typeof t.volume === "number" ? t.volume : -1
        } catch (e) {
            return -1
        }
    }
    readonly property var micOutputs: {
        try {
            return JSON.parse(PhoneMic.outputs) || []
        } catch (e) {
            return []
        }
    }

    contentHeight: sideCol.height + 28
    boundsBehavior: Flickable.StopAtBounds
    clip: true

    Rectangle {
        width: 1
        height: Math.max(side.height, side.contentHeight)
        color: Theme.line
    }

    Column {
        id: sideCol
        x: 12
        y: 10
        width: side.width - 24
        spacing: 2

        SectionLabel { width: parent.width; text: qsTr("This PC now") }
        ActionRow {
            width: parent.width
            interactive: false
            iconPath: DeckController.muted ? Icons.soundOff : Icons.speaker
            tint: Theme.tintTeal
            title: qsTr("Speaker")
            meta: DeckController.muted ? qsTr("Muted · %1%").arg(DeckController.volume) : qsTr("%1%").arg(DeckController.volume)
        }
        ActionRow {
            width: parent.width
            interactive: false
            iconPath: DeckController.micState === 1 ? Icons.micOff : Icons.mic
            tint: Theme.tintCoral
            title: qsTr("Microphone")
            meta: DeckController.micState === 1 ? qsTr("Muted")
                : DeckController.micState === 0 ? qsTr("Live") : qsTr("None")
        }
        ActionRow {
            width: parent.width
            interactive: false
            iconPath: DeckController.playing ? Icons.play : Icons.pause
            tint: Theme.tintPink
            title: qsTr("Media")
            meta: DeckController.playing ? qsTr("Playing") : qsTr("Paused")
        }

        Item { width: 1; height: 8 }
        SectionLabel { width: parent.width; text: qsTr("Volume") }
        VolumeRow {
            width: parent.width
            name: qsTr("PC")
            value: DeckController.volume
            onMoved: (v) => MediaList.command("local", "", "volume", v)
        }
        VolumeRow {
            width: parent.width
            visible: side.phoneVolume >= 0
            name: qsTr("Phone")
            value: Math.max(0, side.phoneVolume)
            onMoved: (v) => AppController.setPhoneToggle(side.deviceId, "volume", String(v))
        }

        Item { width: 1; height: 8 }
        SectionLabel {
            width: parent.width
            text: qsTr("Phone as microphone")
            actionText: qsTr("Refresh")
            onActionClicked: PhoneMic.refresh()
        }
        ActionRow {
            width: parent.width
            iconPath: PhoneMic.phase === "off" ? Icons.mic : Icons.micOff
            tint: Theme.tintCoral
            enabled: PhoneMic.phase !== "off" || PhoneMic.device !== ""
            title: PhoneMic.phase === "live" ? qsTr("Stop") : (PhoneMic.phase === "asking" ? qsTr("Cancel") : qsTr("Start"))
            detail: PhoneMic.phase === "live" ? qsTr("Live from %1").arg(PhoneMic.deviceName)
                : PhoneMic.phase === "asking" ? qsTr("Tap Start on %1").arg(PhoneMic.deviceName)
                : PhoneMic.deviceName
            onClicked: PhoneMic.phase === "off" ? PhoneMic.start(PhoneMic.device) : PhoneMic.stop()
        }
        Txt {
            visible: side.micOutputs.length > 0
            x: Theme.rowPadding
            height: 24
            text: qsTr("Plays into")
            role: "caption"
            muted: true
        }
        Repeater {
            model: side.micOutputs
            delegate: RadioRow {
                required property var modelData
                width: sideCol.width
                title: modelData.name
                checked: modelData.id === PhoneMic.output
                onClicked: PhoneMic.chooseOutput(modelData.id)
            }
        }
        VolumeRow {
            width: parent.width
            visible: PhoneMic.maxGain > PhoneMic.minGain
            name: qsTr("Gain")
            from: PhoneMic.minGain
            to: PhoneMic.maxGain
            value: PhoneMic.gain
            onMoved: (v) => PhoneMic.setLoudness(v)
        }
    }

    TouchpadGlide { view: side }

    // A radio choice: a lavender ring, filled when chosen.
    component RadioRow: ActionRow {
        id: radio
        property bool checked: false
        accessibleName: title
        Accessible.role: Accessible.RadioButton
        Accessible.checked: checked
        leading: Rectangle {
            width: 16; height: 16; radius: 8
            color: "transparent"
            border.width: radio.checked ? 5 : 1.5
            border.color: radio.checked ? Theme.accent : Theme.surfaceContentVariant
        }
    }

    // A labelled slider with its value, for the right column.
    component VolumeRow: Item {
        id: vol
        property string name
        property int value: 0
        property int from: 0
        property int to: 100
        signal moved(int value)
        height: 32
        Txt {
            id: volName
            x: Theme.rowPadding
            width: 56
            anchors.verticalCenter: parent.verticalCenter
            text: vol.name
            role: "bodySmall"
            muted: true
        }
        ValueSlider {
            anchors.left: volName.right
            anchors.right: volValue.left
            anchors.rightMargin: 8
            anchors.verticalCenter: parent.verticalCenter
            from: vol.from
            to: vol.to
            value: vol.value
            label: vol.name
            valueText: qsTr("%1%").arg(vol.value)
            onMoved: (v) => vol.moved(v)
        }
        Txt {
            id: volValue
            anchors.right: parent.right
            anchors.rightMargin: Theme.rowPadding
            anchors.verticalCenter: parent.verticalCenter
            width: 32
            horizontalAlignment: Text.AlignRight
            text: String(vol.value)
            role: "bodySmall"
        }
    }
}
