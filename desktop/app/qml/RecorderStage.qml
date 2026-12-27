// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// The camera as it will be in the video: a bubble that can be dragged about, or
// all of the picture. `setup` is `Recorder.setup`, taken apart.
Column {
    id: root

    required property var setup
    // Nothing but the camera is recorded.
    property bool alone: false
    // "bubble", "whole" or "nothing", as `Recorder.camera`.
    property string shown: "bubble"
    // How tall the picture can be.
    property int most: 176

    readonly property var video: setup.stage || ({ width: 16, height: 9 })
    readonly property var bubble: video.bubble || ({ x: 0, y: 0, width: 0, height: 0, roundness: 0 })
    readonly property bool whole: alone || shown === "whole"
    readonly property string trouble: setup.cameraTrouble || ""

    spacing: 8

    Item {
        width: parent.width
        height: box.height
        Rectangle {
            id: box
            objectName: "box"
            readonly property real shape: root.video.width / Math.max(1, root.video.height)
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.round(Math.min(parent.width, root.most * shape))
            height: Math.round(width / shape)
            color: root.whole ? "#0e0e10" : Theme.raised
            clip: true

            Picture {
                objectName: "wholePicture"
                visible: root.whole && root.trouble.length === 0
                anchors.fill: parent
            }

            FocusScope {
                id: held
                objectName: "bubble"
                // Where it's dragged to, until the recorder says where it is.
                property bool dragged: false
                readonly property real homeX: root.bubble.x * box.width
                readonly property real homeY: root.bubble.y * box.height
                function drop() {
                    Recorder.moveBubble((x + width / 2) / box.width, (y + height / 2) / box.height)
                    settle.restart()
                }
                function nudge(dx, dy) {
                    Recorder.moveBubble(root.bubble.x + root.bubble.width / 2 + dx, root.bubble.y + root.bubble.height / 2 + dy)
                }
                visible: !root.whole && root.shown === "bubble"
                width: Math.round(root.bubble.width * box.width)
                height: Math.round(root.bubble.height * box.height)
                activeFocusOnTab: true
                Accessible.role: Accessible.Slider
                Accessible.name: qsTr("Place of the camera. The arrow keys move it.")
                Keys.onLeftPressed: nudge(-0.1, 0)
                Keys.onRightPressed: nudge(0.1, 0)
                Keys.onUpPressed: nudge(0, -0.1)
                Keys.onDownPressed: nudge(0, 0.1)

                Binding {
                    held.x: held.homeX
                    held.y: held.homeY
                    when: !held.dragged
                    restoreMode: Binding.RestoreNone
                }
                Behavior on x { enabled: !held.dragged && !Theme.reduceMotion; NumberAnimation { duration: Theme.quickIn } }
                Behavior on y { enabled: !held.dragged && !Theme.reduceMotion; NumberAnimation { duration: Theme.quickIn } }
                Timer {
                    id: settle
                    interval: 60
                    onTriggered: held.dragged = false
                }

                Rectangle {
                    anchors.fill: parent
                    radius: round.inner
                    color: "#0e0e10"
                }
                Picture {
                    visible: root.trouble.length === 0
                    anchors.fill: parent
                }
                // What's around it covers the corners of the picture.
                Rectangle {
                    id: round
                    readonly property real inner: root.bubble.roundness * Math.min(held.width, held.height)
                    readonly property real thick: Math.ceil(inner * 0.42) + 1
                    anchors.fill: parent
                    anchors.margins: -thick
                    radius: inner + thick
                    color: "transparent"
                    border.width: thick
                    border.color: box.color
                }
                Rectangle {
                    anchors.fill: parent
                    anchors.margins: -3
                    radius: round.inner + 3
                    color: "transparent"
                    border.width: 2
                    border.color: Theme.focusRing
                    visible: Theme.focusVisible(held)
                }
                MouseArea {
                    objectName: "handle"
                    anchors.fill: parent
                    cursorShape: pressed ? Qt.ClosedHandCursor : Qt.OpenHandCursor
                    preventStealing: true
                    drag.target: held
                    drag.threshold: 2
                    drag.minimumX: 0
                    drag.maximumX: box.width - held.width
                    drag.minimumY: 0
                    drag.maximumY: box.height - held.height
                    onPressed: {
                        settle.stop()
                        held.dragged = true
                    }
                    onReleased: held.drop()
                    onCanceled: held.dragged = false
                }
            }

            Txt {
                objectName: "cameraTrouble"
                visible: text.length > 0 && root.shown !== "nothing"
                anchors.centerIn: parent
                width: parent.width - 24
                horizontalAlignment: Text.AlignHCenter
                role: "bodySmall"
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
                color: root.whole ? "#e8e8ea" : Theme.surfaceContentVariant
                text: root.trouble
            }
            // The box's own round corners, over whatever is in it.
            Rectangle {
                anchors.fill: parent
                anchors.margins: -5
                radius: Theme.rowRadius + 5
                color: "transparent"
                border.width: 5
                border.color: Theme.surface
            }
            Rectangle {
                anchors.fill: parent
                radius: Theme.rowRadius
                color: "transparent"
                border.width: 1
                border.color: Theme.line
            }
        }
    }

    Flow {
        id: choices
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.min(parent.width, root.whole ? mirror.width : forms.width + sizes.width + mirror.width + 2 * spacing)
        spacing: 6
        Row {
            id: forms
            visible: !root.whole
            height: 30
            Repeater {
                model: [
                    { form: "circle", label: qsTr("Circle"), width: 16, height: 16, radius: 8 },
                    { form: "square", label: qsTr("Square"), width: 15, height: 15, radius: 4 },
                    { form: "wide", label: qsTr("Wide"), width: 19, height: 12, radius: 3 },
                    { form: "tall", label: qsTr("Tall"), width: 12, height: 19, radius: 3 }
                ]
                FormButton {}
            }
        }
        Segmented {
            id: sizes
            objectName: "bubbleSize"
            visible: !root.whole
            options: [
                { value: "small", label: qsTr("Small") }, { value: "medium", label: qsTr("Medium") },
                { value: "large", label: qsTr("Large") }
            ]
            value: root.bubble.size || ""
            onPicked: (size) => Recorder.setBubbleSize(size)
        }
        IconButton {
            id: mirror
            objectName: "mirror"
            iconPath: Icons.flip
            iconSize: 16
            label: qsTr("Mirror image")
            checked: root.setup.mirrored === true
            onClicked: Recorder.setMirrored(root.setup.mirrored !== true)
        }
    }

    // The camera, filling this without bars if little is cut off then.
    component Picture: Item {
        id: picture
        clip: true
        VideoView {
            readonly property real shape: frameSize.height > 0 ? frameSize.width / frameSize.height : 16 / 9
            readonly property real around: picture.width / Math.max(1, picture.height)
            // The bubble is always full, whatever its shape.
            readonly property bool fills: !root.whole || Math.min(shape / around, around / shape) >= 0.75
            anchors.centerIn: parent
            width: fills ? Math.max(picture.width, picture.height * shape) : Math.min(picture.width, picture.height * shape)
            height: width / shape
            stream: "recorder-camera"
        }
    }

    component FormButton: FocusScope {
        id: button
        required property var modelData
        readonly property bool chosen: root.bubble.form === modelData.form
        objectName: "form-" + modelData.form
        width: 28
        height: 30
        activeFocusOnTab: true
        Accessible.role: Accessible.RadioButton
        Accessible.name: modelData.label
        Accessible.checked: chosen
        Accessible.onPressAction: Recorder.setBubbleForm(modelData.form)
        Keys.onPressed: (event) => {
            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) {
                Recorder.setBubbleForm(modelData.form)
                event.accepted = true
            }
        }
        StateFill {
            anchors.fill: parent
            radius: Theme.radiusSm
            color: button.chosen ? Theme.selection : Theme.raised
            on: button.chosen || area.containsMouse
        }
        Rectangle {
            anchors.centerIn: parent
            width: button.modelData.width
            height: button.modelData.height
            radius: button.modelData.radius
            color: "transparent"
            border.width: 1.5
            border.color: button.chosen ? Theme.surfaceContent : Theme.surfaceContentVariant
        }
        Rectangle {
            anchors.fill: parent
            radius: Theme.radiusSm
            color: "transparent"
            border.width: 2
            border.color: Theme.focusRing
            visible: Theme.focusVisible(button)
        }
        MouseArea {
            id: area
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: Recorder.setBubbleForm(button.modelData.form)
        }
    }
}
