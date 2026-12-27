// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// A round icon button (or compact icon+text pill) with a hover tooltip and accessible name.
FocusScope {
    id: button
    property string iconPath
    property int iconSize: hasText ? 16 : 18
    property string text: ""
    property string label
    property bool tonal: false
    property color iconColor: tonal ? Theme.secondaryContainerContent : Theme.surfaceContentVariant
    // A mode this button turns on and off is on: drawn in the accent.
    property bool checked: false
    // A one-shot action that worked (Copy): a green check and `doneLabel`
    // in the button itself for a moment, from flashDone().
    property string doneLabel: ""
    property bool done: false
    function flashDone() {
        done = true
        doneTimer.restart()
        if (doneLabel.length > 0) {
            tooltipPill.reposition()
            tooltipPill.shown = true
            tipAutoHide.restart()
        }
    }
    Timer { id: doneTimer; interval: 1600; onTriggered: button.done = false }
    // Off where there's no room for one, and `hovered` says when it's due.
    property bool tips: true
    readonly property alias hovered: mouse.containsMouse
    signal clicked

    readonly property bool hasText: text.length > 0
    readonly property string effectiveTip: done && doneLabel.length > 0 ? doneLabel : (label.length > 0 ? label : text)

    implicitWidth: hasText ? contentRow.implicitWidth + 20 : 30
    implicitHeight: 30
    activeFocusOnTab: true
    opacity: enabled ? 1 : 0.38
    Component.onDestruction: tooltipPill.shown = false
    onVisibleChanged: if (!visible) { tooltipPill.shown = false; tipAutoHide.stop() }
    onEnabledChanged: if (!enabled) { tooltipPill.shown = false; tipAutoHide.stop() }

    Accessible.role: Accessible.Button
    Accessible.checkable: checked
    Accessible.checked: checked
    Accessible.name: hasText ? text : label
    Accessible.description: hasText && label.length > 0 && label !== text ? label : ""
    Accessible.onPressAction: if (enabled) button.clicked()
    Keys.onPressed: (event) => {
        if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
            button.clicked()
            event.accepted = true
        }
    }

    Rectangle {
        id: body
        anchors.fill: parent
        radius: Theme.radiusSm
        color: button.checked ? Theme.activeFill : button.tonal ? Theme.selection : "transparent"
        Behavior on color { enabled: !Theme.reduceMotion; ColorAnimation { duration: Theme.fadeFast } }
        border.width: button.checked ? 1 : 0
        border.color: Theme.accent
        scale: mouse.pressed ? Theme.pressScale : 1
        Behavior on scale { enabled: !Theme.reduceMotion; NumberAnimation { duration: Theme.quickIn; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeMove } }

        Rectangle {
            anchors.fill: parent
            radius: parent.radius
            color: Theme.surfaceContent
            opacity: mouse.pressed ? 0.14 : (mouse.containsMouse ? 0.08 : 0)
            Behavior on opacity { enabled: !Theme.reduceMotion; NumberAnimation { duration: Theme.fadeFast } }
        }
        Icon {
            visible: !button.hasText
            anchors.centerIn: parent
            width: button.iconSize; height: button.iconSize
            path: button.done ? Icons.check : button.iconPath
            color: button.done ? Theme.tintGreen : button.checked ? Theme.accent : button.iconColor
        }
        Row {
            id: contentRow
            visible: button.hasText
            anchors.centerIn: parent
            spacing: 6
            Icon {
                visible: button.iconPath.length > 0
                anchors.verticalCenter: parent.verticalCenter
                width: button.iconSize; height: button.iconSize
                path: button.done ? Icons.check : button.iconPath
                color: button.done ? Theme.tintGreen : button.checked ? Theme.accent : button.iconColor
            }
            Txt {
                anchors.verticalCenter: parent.verticalCenter
                text: button.text
                role: "label"
                size: Theme.typography.label.size + 1
                color: button.tonal ? Theme.secondaryContainerContent : Theme.surfaceContent
            }
        }
    }
    Rectangle {
        anchors.fill: body
        anchors.margins: -3
        radius: body.radius + 3
        color: "transparent"
        border.width: 2
        border.color: Theme.focusRing
        visible: Theme.focusVisible(button)
    }

    Timer {
        id: tipTimer
        interval: 450
        repeat: false
        running: button.tips && mouse.containsMouse && !mouse.pressed && button.enabled && button.visible && button.effectiveTip.length > 0 && !tooltipPill.shown
        onTriggered: {
            if (mouse.containsMouse && button.visible) {
                tooltipPill.reposition()
                tooltipPill.shown = true
                tipAutoHide.restart()
            }
        }
    }

    Timer {
        id: tipAutoHide
        interval: 2400
        repeat: false
        onTriggered: tooltipPill.shown = false
    }

    Rectangle {
        id: tooltipPill
        property bool shown: false
        // Always in the window's top layer: its position is worked out there
        // before it shows (attached to the button until visible, it came out
        // at the window's top-left corner).
        parent: button.Window.contentItem ? button.Window.contentItem : button
        onParentChanged: if (shown) reposition()
        z: 1000
        visible: opacity > 0 && button.effectiveTip.length > 0
        opacity: button.tips && shown && mouse.containsMouse && !mouse.pressed && button.visible && button.enabled ? 1 : 0
        Behavior on opacity { enabled: !Theme.reduceMotion; NumberAnimation { duration: Theme.fadeFast } }
        width: Math.min(tipText.implicitWidth + 18, 300)
        height: tipText.implicitHeight + 10
        radius: Theme.radiusSm
        color: Theme.surfaceContainerHighest
        border.width: 1
        border.color: Theme.outlineVariant
        onWidthChanged: if (shown) reposition()

        function reposition() {
            const host = parent
            if (!host || host.width <= 0 || host.height <= 0)
                return
            const w = width
            const h = height
            const below = button.mapToItem(host, button.width / 2, button.height + 6)
            const above = button.mapToItem(host, button.width / 2, -h - 6)
            const maxX = Math.max(8, host.width - w - 8)
            x = Math.round(Math.max(8, Math.min(maxX, below.x - w / 2)))
            y = Math.round((below.y + h + 8 <= host.height) ? below.y : Math.max(8, above.y))
        }

        Txt {
            id: tipText
            anchors.centerIn: parent
            width: Math.min(implicitWidth, 282)
            elide: Text.ElideRight
            role: "caption"
            color: Theme.surfaceContent
            text: button.effectiveTip
        }
    }

    MouseArea {
        id: mouse
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onContainsMouseChanged: if (!containsMouse) tooltipPill.shown = false
        onClicked: {
            tooltipPill.shown = false
            button.clicked()
        }
    }
}
