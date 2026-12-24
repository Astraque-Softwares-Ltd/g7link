// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The phone's settings that can be changed from Home: a tile for each, then
// sound and display.
Column {
    id: phoneControls

    required property HomeDevice phone
    required property bool pageActive

    spacing: 6
    visible: phoneControls.phone.online && state !== null
    property bool expanded: false
    property bool confirmWifiOff: false
    // What was asked, for a phone that doesn't say whether its hotspot is on.
    property bool hotspotActive: false
    readonly property bool hotspotOn: state !== null && typeof state.hotspot === "boolean"
        ? state.hotspot : hotspotActive
    property var hoveredLockedFeature: null
    Connections {
        target: AppController
        function onPhoneToggleFailed(device, id) {
            if (device === phoneControls.phone.deviceId && id === "hotspot")
                phoneControls.hotspotActive = !phoneControls.hotspotActive
        }
    }
    readonly property var state: {
        if (AppController.phoneTogglesRevision < 0)
            return null
        const raw = AppController.phoneToggles(phoneControls.phone.deviceId)
        if (!raw || raw.length === 0)
            return null
        try {
            return JSON.parse(raw)
        } catch (e) {
            return null
        }
    }
    readonly property bool hasFlashlight: state !== null
        && state.flashlight !== undefined && state.flashlight !== null
    readonly property var activeLockFeature: {
        if (hoveredLockedFeature && hoveredLockedFeature.state === "locked")
            return hoveredLockedFeature
        return ({})
    }
    function showLock(f) { hoveredLockedFeature = (hoveredLockedFeature === f ? ({}) : f) }
    onVisibleChanged: if (!visible) confirmWifiOff = false

    Shortcut {
        sequence: "Esc"
        enabled: phoneControls.pageActive && phoneControls.phone.visible && phoneControls.confirmWifiOff
        onActivated: phoneControls.confirmWifiOff = false
    }

    Item {
        width: parent.width
        height: 24
        Txt {
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("Phone controls")
            role: "label"
            muted: true
        }
        TextAction {
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            text: phoneControls.expanded ? qsTr("Less") : qsTr("Sound and display")
            onClicked: phoneControls.expanded = !phoneControls.expanded
        }
    }
    Grid {
        id: toggleGrid
        width: parent.width
        columns: 2
        columnSpacing: 6
        rowSpacing: 6
        readonly property real cell: (width - columnSpacing) / 2
        ToggleTile {
            width: toggleGrid.cell
            iconPath: Icons.moon
            label: qsTr("DND", "Do not disturb, on a narrow tile")
            fullName: qsTr("Do not disturb")
            active: phoneControls.state ? Boolean(phoneControls.state.dnd) : false
            feature: phoneControls.phone.feature("toggles.dnd")
            onLockedClicked: phoneControls.showLock(feature)
            onClicked: AppController.setPhoneToggle(phoneControls.phone.deviceId, "dnd", String(!active))
        }
        ToggleTile {
            width: toggleGrid.cell
            iconPath: Icons.wifi
            label: qsTr("Wi‑Fi")
            active: phoneControls.state ? Boolean(phoneControls.state.wifi) : false
            feature: phoneControls.phone.feature("toggles.wifi")
            onLockedClicked: phoneControls.showLock(feature)
            onClicked: {
                if (active)
                    phoneControls.confirmWifiOff = true
                else
                    AppController.setPhoneToggle(phoneControls.phone.deviceId, "wifi", "true")
            }
        }
        ToggleTile {
            width: toggleGrid.cell
            iconPath: Icons.bluetooth
            label: qsTr("Bluetooth")
            active: phoneControls.state ? Boolean(phoneControls.state.bluetooth) : false
            feature: phoneControls.phone.feature("toggles.bluetooth")
            onLockedClicked: phoneControls.showLock(feature)
            onClicked: AppController.setPhoneToggle(phoneControls.phone.deviceId, "bluetooth", String(!active))
        }
        ToggleTile {
            visible: phoneControls.hasFlashlight
            width: toggleGrid.cell
            iconPath: Icons.flashlight
            label: qsTr("Torch")
            active: phoneControls.state !== null && phoneControls.state.flashlight === true
            feature: phoneControls.phone.feature("toggles.flashlight")
            onLockedClicked: phoneControls.showLock(feature)
            onClicked: AppController.setPhoneToggle(phoneControls.phone.deviceId, "flashlight", String(!active))
        }
        ToggleTile {
            width: toggleGrid.cell
            iconPath: Icons.hotspot
            label: qsTr("Hotspot")
            active: phoneControls.hotspotOn
            feature: phoneControls.phone.feature("toggles.wifi")
            onLockedClicked: phoneControls.showLock(feature)
            onClicked: {
                phoneControls.hotspotActive = !phoneControls.hotspotOn
                AppController.setPhoneToggle(phoneControls.phone.deviceId, "hotspot", String(phoneControls.hotspotActive))
            }
        }
    }
    LockChip {
        visible: label.length > 0
        feature: phoneControls.activeLockFeature
        maxWidth: parent.width
    }
    // Turning off Wi-Fi can cut the link: ask first.
    Item {
        width: parent.width
        height: Theme.rowHeight
        visible: phoneControls.confirmWifiOff && phoneControls.state !== null && Boolean(phoneControls.state.wifi)
        Txt {
            anchors.left: parent.left
            anchors.right: wifiButtons.left
            anchors.rightMargin: 8
            anchors.verticalCenter: parent.verticalCenter
            role: "bodySmall"
            text: qsTr("May disconnect %1").arg(phoneControls.phone.name)
        }
        Row {
            id: wifiButtons
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            spacing: 4
            TextAction {
                text: qsTr("Cancel")
                onClicked: phoneControls.confirmWifiOff = false
            }
            TextAction {
                text: qsTr("Turn off Wi‑Fi")
                selected: true
                onClicked: {
                    phoneControls.confirmWifiOff = false
                    AppController.setPhoneToggle(phoneControls.phone.deviceId, "wifi", "false")
                }
            }
        }
    }

    // Sound and display: ringer mode, volume and brightness.
    Column {
        width: parent.width
        spacing: 10
        visible: phoneControls.expanded
        topPadding: 4
        readonly property var ringerFeature: phoneControls.phone.feature("toggles.ringer")
        Segmented {
            width: parent.width
            enabled: parent.ringerFeature.state === "available" || parent.ringerFeature.state === "partial"
            opacity: enabled ? 1 : 0.5
            options: [
                { value: "ring", label: qsTr("Ring") },
                { value: "vibrate", label: qsTr("Vibrate") },
                { value: "silent", label: qsTr("Silent") }
            ]
            value: phoneControls.state ? phoneControls.state.ringer : "ring"
            onPicked: (mode) => AppController.setPhoneToggle(phoneControls.phone.deviceId, "ringer", mode)
        }
        LockChip {
            visible: parent.ringerFeature.state === "locked" && label.length > 0
            feature: parent.ringerFeature
            maxWidth: parent.width
        }
        ToggleSlider {
            width: parent.width
            deviceId: phoneControls.phone.deviceId
            toggleId: "volume"
            title: qsTr("Volume")
            iconPath: shownValue === 0 ? Icons.soundOff : Icons.speaker
            phoneValue: phoneControls.state ? phoneControls.state.volume : 0
            feature: phoneControls.phone.feature("toggles.volume")
        }
        ToggleSlider {
            width: parent.width
            deviceId: phoneControls.phone.deviceId
            toggleId: "brightness"
            title: qsTr("Brightness")
            iconPath: Icons.brightness
            phoneValue: phoneControls.state ? phoneControls.state.brightness : 0
            feature: phoneControls.phone.feature("toggles.brightness")
        }
    }

    // A phone setting you flip: glyph and name; on, it takes the accent.
    component ToggleTile: FocusScope {
        id: tile
        property string iconPath
        property string label
        // The whole name, for the tooltip and screen readers, when `label`
        // is shortened to fit the tile.
        property string fullName: label
        property bool active: false
        property var feature: ({})
        readonly property bool available: feature.state === "available"
        signal clicked
        signal lockedClicked

        height: 34
        activeFocusOnTab: true
        Accessible.role: Accessible.CheckBox
        Accessible.name: fullName
        Accessible.checked: active
        Accessible.onPressAction: tile.available ? tile.clicked() : tile.lockedClicked()
        Keys.onPressed: (event) => {
            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
                if (tile.available)
                    tile.clicked()
                else
                    tile.lockedClicked()
                event.accepted = true
            }
        }
        readonly property color ink: tile.active && tile.available ? Theme.accentContent
            : (tile.available ? Theme.surfaceContent : Theme.surfaceContentVariant)

        Rectangle {
            anchors.fill: parent
            radius: Theme.rowRadius
            color: tile.active && tile.available ? Theme.accent
                : (tileHover.hovered && tile.available ? Theme.selection : Theme.raised)
            opacity: tile.available || tile.active ? 1 : 0.6
            border.width: Theme.focusVisible(tile) ? 2 : 0
            border.color: Theme.focusRing
        }
        Icon {
            id: tileGlyph
            x: 10
            anchors.verticalCenter: parent.verticalCenter
            width: 16; height: 16
            path: tile.available ? tile.iconPath : Icons.lock
            color: tile.ink
        }
        Txt {
            anchors.left: tileGlyph.right
            anchors.leftMargin: 8
            anchors.right: parent.right
            anchors.rightMargin: 8
            anchors.verticalCenter: parent.verticalCenter
            role: "bodySmall"
            color: tile.ink
            text: tile.label
        }
        HoverHandler { id: tileHover; cursorShape: Qt.PointingHandCursor }
        TapHandler {
            gesturePolicy: TapHandler.ReleaseWithinBounds
            onTapped: tile.available ? tile.clicked() : tile.lockedClicked()
        }
        // The full name above the tile, after a short hover.
        Timer {
            id: tipDelay
            interval: 450
            running: tileHover.hovered && tile.fullName !== tile.label
        }
        Rectangle {
            z: 10
            visible: tileHover.hovered && tile.fullName !== tile.label && !tipDelay.running
            x: Math.round((tile.width - width) / 2)
            y: -height - 6
            width: tipText.implicitWidth + 18
            height: tipText.implicitHeight + 10
            radius: Theme.radiusSm
            color: Theme.surfaceContainerHighest
            border.width: 1
            border.color: Theme.line
            Txt {
                id: tipText
                anchors.centerIn: parent
                role: "caption"
                text: tile.fullName
            }
        }
    }

    // Debounced 0..=100 slider for a phone setting (media volume, screen brightness).
    component ToggleSlider: Column {
        id: slider
        property string deviceId
        property string toggleId
        property string title
        property string iconPath
        property int phoneValue: 0
        property var feature: ({})
        readonly property bool available: feature.state === "available"
        property int dragValue: -1
        readonly property int shownValue: dragValue >= 0 ? dragValue : Math.max(0, Math.min(100, phoneValue))

        spacing: 4

        Timer {
            id: sendDebounce
            interval: 100
            onTriggered: if (slider.dragValue >= 0) {
                AppController.setPhoneToggle(slider.deviceId, slider.toggleId, String(slider.dragValue))
            }
        }
        Timer {
            id: settle
            interval: 400
            onTriggered: if (!dragArea.pressed) slider.dragValue = -1
        }

        Item {
            width: parent.width
            height: 20
            Row {
                anchors.verticalCenter: parent.verticalCenter
                spacing: 6
                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 15; height: 15
                    path: slider.iconPath
                    color: slider.available ? Theme.surfaceContent : Theme.surfaceContentVariant
                }
                Txt {
                    anchors.verticalCenter: parent.verticalCenter
                    role: "bodySmall"
                    muted: !slider.available
                    text: slider.title
                }
            }
            Txt {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                role: "caption"
                muted: true
                text: qsTr("%1%").arg(slider.shownValue)
            }
        }

        FocusScope {
            id: barScope
            width: parent.width
            height: 18
            activeFocusOnTab: slider.available
            Accessible.role: Accessible.Slider
            Accessible.name: slider.title
            Accessible.description: qsTr("%1%").arg(slider.shownValue)
            Accessible.onPressAction: if (slider.available) {
                const next = slider.shownValue >= 80 ? 25 : slider.shownValue + 20
                slider.dragValue = next
                settle.restart()
                AppController.setPhoneToggle(slider.deviceId, slider.toggleId, String(next))
            }
            Keys.onPressed: (event) => {
                if (!slider.available) return
                if (event.key === Qt.Key_Left || event.key === Qt.Key_Down) {
                    const next = Math.max(0, slider.shownValue - 5)
                    slider.dragValue = next
                    settle.restart()
                    AppController.setPhoneToggle(slider.deviceId, slider.toggleId, String(next))
                    event.accepted = true
                } else if (event.key === Qt.Key_Right || event.key === Qt.Key_Up) {
                    const next = Math.min(100, slider.shownValue + 5)
                    slider.dragValue = next
                    settle.restart()
                    AppController.setPhoneToggle(slider.deviceId, slider.toggleId, String(next))
                    event.accepted = true
                }
            }

            readonly property real fraction: slider.shownValue / 100.0

            Rectangle {
                anchors.fill: parent
                anchors.margins: -3
                radius: 6
                color: "transparent"
                border.width: 2
                border.color: Theme.focusRing
                visible: Theme.focusVisible(barScope)
            }

            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                height: 4
                radius: 2
                color: Theme.selection
                opacity: slider.available ? 1 : 0.45

                Rectangle {
                    id: sliderFill
                    width: parent.width * barScope.fraction
                    height: parent.height
                    radius: parent.radius
                    color: slider.available
                           ? Theme.accent
                           : Theme.surfaceContentVariant
                    Behavior on width {
                        enabled: !Theme.reduceMotion && !dragArea.pressed
                        NumberAnimation { duration: Theme.quickIn; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeMove }
                    }
                }
            }

            Rectangle {
                visible: slider.available
                x: Math.max(0, Math.min(barScope.width - width, sliderFill.width - width / 2))
                anchors.verticalCenter: parent.verticalCenter
                width: 14; height: 14; radius: 7
                color: Theme.accent
                border.width: Theme.focusVisible(barScope) ? 2 : 0
                border.color: Theme.surface
                scale: dragArea.pressed ? 1.15 : 1.0
                Behavior on scale {
                    enabled: !Theme.reduceMotion
                    NumberAnimation { duration: Theme.quickIn; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeMove }
                }
            }

            MouseArea {
                id: dragArea
                anchors.fill: parent
                anchors.margins: -4
                enabled: slider.available
                hoverEnabled: true
                cursorShape: slider.available ? Qt.PointingHandCursor : Qt.ArrowCursor
                function levelAt(x) {
                    return Math.round(Math.max(0, Math.min(1, (x - 4) / barScope.width)) * 100)
                }
                onPressed: (mouse) => {
                    settle.stop()
                    slider.dragValue = levelAt(mouse.x)
                    if (!sendDebounce.running) sendDebounce.start()
                }
                onPositionChanged: (mouse) => {
                    if (pressed) {
                        slider.dragValue = levelAt(mouse.x)
                        if (!sendDebounce.running) sendDebounce.start()
                    }
                }
                onReleased: (mouse) => {
                    sendDebounce.stop()
                    const finalVal = levelAt(mouse.x)
                    slider.dragValue = finalVal
                    AppController.setPhoneToggle(slider.deviceId, slider.toggleId, String(finalVal))
                    settle.restart()
                }
                onCanceled: {
                    sendDebounce.stop()
                    slider.dragValue = -1
                }
            }
        }

        LockChip {
            visible: !slider.available && label.length > 0 && slider.feature.action !== "enableToggle"
            feature: slider.feature
            maxWidth: parent.width
        }
    }
}
