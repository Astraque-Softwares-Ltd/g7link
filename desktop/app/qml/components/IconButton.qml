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
        if (doneLabel.length > 0)
            tip.show()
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
    Component.onDestruction: tip.hide()
    onVisibleChanged: if (!visible) tip.hide()
    onEnabledChanged: if (!enabled) tip.hide()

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
        running: button.tips && mouse.containsMouse && !mouse.pressed && button.enabled && button.visible && button.effectiveTip.length > 0 && !tip.shown
        onTriggered: {
            if (mouse.containsMouse && button.visible)
                tip.show()
        }
    }

    Tip {
        id: tip
        of: button
        text: button.effectiveTip
        allowed: button.tips && mouse.containsMouse && !mouse.pressed && button.visible && button.enabled
    }

    MouseArea {
        id: mouse
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onContainsMouseChanged: if (!containsMouse) tip.hide()
        onClicked: {
            tip.hide()
            button.clicked()
        }
    }
}
