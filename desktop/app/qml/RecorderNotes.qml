// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Window
import app.g7link

// What the user means to say, to read while recording. It rolls by if they
// like, and goes away wherever it would be in the video.
Window {
    id: win

    readonly property var look: {
        try { return JSON.parse(Recorder.setup) || ({}) } catch (e) { return ({}) }
    }
    readonly property int size: look.notesSize || 20
    readonly property int speed: look.notesSpeed || 0
    readonly property bool filming: Recorder.phase === "countdown" || Recorder.phase === "recording"
    // Another screen than the recorded one isn't in the video either.
    readonly property bool elsewhere: ground.screen !== null && ground.screen.name !== screen.name
    readonly property bool seen: !filming || Recorder.apart || elsewhere
    // Tried out while nothing is recorded.
    property bool trying: false
    readonly property bool rolling: speed > 0 && (Recorder.phase === "recording" || trying)
    property bool unsaved: false
    property bool failed: false
    property string phaseBefore

    title: qsTr("Speaker notes")
    flags: Qt.Window | Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint
    color: "transparent"
    width: Math.min(460, Screen.desktopAvailableWidth - 40)
    height: Math.min(420, Screen.desktopAvailableHeight - 40)
    minimumWidth: 320
    minimumHeight: 220
    visible: seen
    // Without this it waits for a window around its Loader, and never shows.
    transientParent: null

    function keep() {
        saving.stop()
        if (!unsaved)
            return
        failed = !Recorder.keepNotes(input.text)
        unsaved = failed
    }
    function bringToFront() {
        raise()
        requestActivate()
    }
    function toTop() {
        page.contentY = 0
    }

    Component.onCompleted: {
        input.text = Recorder.notes()
        unsaved = false
        phaseBefore = Recorder.phase
        input.forceActiveFocus()
    }
    Component.onDestruction: keep()
    onClosing: Recorder.notesOpen = false

    RecorderGround { id: ground }

    Connections {
        target: Recorder
        function onPhaseChanged() {
            // A recording begins at the top, and goes on where it was.
            if (win.filming) {
                win.trying = false
                if (win.phaseBefore !== "paused" && win.phaseBefore !== "recording")
                    win.toTop()
            }
            win.phaseBefore = Recorder.phase
        }
    }
    Timer {
        id: saving
        interval: 800
        onTriggered: win.keep()
    }
    FrameAnimation {
        running: win.rolling && win.visible && !page.moving && !bar.grabbed
        onTriggered: {
            const end = Math.max(0, page.contentHeight - page.height)
            page.contentY = Math.min(end, page.contentY + win.size * win.speed * 0.1 * Math.min(frameTime, 0.1))
            if (page.contentY >= end)
                win.trying = false
        }
    }

    Shortcut { sequences: [StandardKey.Close, StandardKey.Cancel]; onActivated: win.close() }
    Shortcut { sequences: [StandardKey.ZoomIn, "Ctrl+="]; onActivated: sizes.stepped(win.size + sizes.step) }
    Shortcut { sequences: [StandardKey.ZoomOut]; onActivated: sizes.stepped(win.size - sizes.step) }

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusXl
        color: Theme.surface
        border.width: 1
        border.color: Theme.line

        Item {
            id: titleBar
            width: parent.width
            height: Theme.topBarHeight
            DragHandler {
                target: null
                onActiveChanged: if (active) win.startSystemMove()
            }
            Icon {
                id: mark
                x: 18
                anchors.verticalCenter: parent.verticalCenter
                width: 16; height: 16
                path: Icons.text
                color: Theme.tintLavender
            }
            Txt {
                anchors.left: mark.right
                anchors.leftMargin: 10
                anchors.right: closer.left
                anchors.verticalCenter: parent.verticalCenter
                elide: Text.ElideRight
                weight: 500
                text: win.title
            }
            IconButton {
                id: closer
                objectName: "close"
                anchors.right: parent.right
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                iconPath: Icons.close
                label: qsTr("Close")
                onClicked: win.close()
            }
        }

        Flickable {
            id: page
            objectName: "page"
            anchors.top: titleBar.bottom
            anchors.bottom: tools.top
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: 18
            anchors.rightMargin: 18
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            contentHeight: Math.max(height, input.implicitHeight + 24)

            function follow(cursor) {
                if (win.rolling)
                    return
                if (cursor.y < contentY)
                    contentY = cursor.y
                else if (cursor.y + cursor.height > contentY + height)
                    contentY = cursor.y + cursor.height - height
            }

            TextEdit {
                id: input
                objectName: "notes"
                width: page.width
                height: page.contentHeight
                wrapMode: TextEdit.Wrap
                textFormat: TextEdit.PlainText
                selectByMouse: true
                font.family: Theme.fontUi
                font.pixelSize: win.size
                color: Theme.surfaceContent
                selectionColor: Theme.selection
                selectedTextColor: Theme.surfaceContent
                Accessible.name: qsTr("Speaker notes")
                onTextChanged: {
                    win.unsaved = true
                    saving.restart()
                }
                onCursorRectangleChanged: page.follow(cursorRectangle)
                Txt {
                    objectName: "hint"
                    visible: input.length === 0
                    width: parent.width
                    muted: true
                    wrapMode: Text.WordWrap
                    elide: Text.ElideNone
                    text: qsTr("Write what you want to say. Only you see it: it never gets into the video.")
                }
            }

            TouchpadGlide { view: page }
        }
        G7ScrollBar { id: bar; flickable: page; anchors.top: page.top; anchors.bottom: page.bottom; anchors.right: parent.right; anchors.rightMargin: 4 }

        Column {
            id: tools
            anchors.bottom: parent.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.margins: 18
            anchors.bottomMargin: 12
            topPadding: 10
            spacing: 8

            Txt {
                objectName: "warning"
                visible: text.length > 0
                width: parent.width
                role: "bodySmall"
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
                color: win.failed ? Theme.tintRed : Theme.surfaceContentVariant
                text: win.failed ? qsTr("Your notes can't be saved. They're gone when you close this.")
                    : win.hides ? (Qt.application.screens.length > 1
                        ? qsTr("They hide while this screen is recorded. Move them to another screen to read them.")
                        : qsTr("They hide while the screen is recorded, or they'd be in the video. Record a window or the camera to read them.")) : ""
            }
            Row {
                width: parent.width
                height: 30
                spacing: 10
                Txt {
                    id: sizeWord
                    anchors.verticalCenter: parent.verticalCenter
                    role: "bodySmall"
                    muted: true
                    text: qsTr("Size")
                }
                ValueSlider {
                    id: sizes
                    objectName: "size"
                    width: (parent.width - 30 - sizeWord.width - speedWord.width - 4 * parent.spacing) / 2
                    anchors.verticalCenter: parent.verticalCenter
                    from: 14; to: 60; step: 2
                    value: win.size
                    label: qsTr("Text size")
                    onMoved: (value) => Recorder.setNotesLook(value, win.speed)
                }
                Txt {
                    id: speedWord
                    anchors.verticalCenter: parent.verticalCenter
                    role: "bodySmall"
                    muted: true
                    text: qsTr("Rolling")
                }
                ValueSlider {
                    objectName: "speed"
                    width: sizes.width
                    anchors.verticalCenter: parent.verticalCenter
                    from: 0; to: 10; step: 1
                    value: win.speed
                    label: qsTr("Rolling speed")
                    valueText: value > 0 ? String(value) : qsTr("Off")
                    onMoved: (value) => Recorder.setNotesLook(win.size, value)
                }
                IconButton {
                    objectName: "try"
                    enabled: win.speed > 0 && !win.filming
                    iconPath: win.trying ? Icons.pause : Icons.play
                    label: win.trying ? qsTr("Stop rolling") : qsTr("Try the rolling speed")
                    onClicked: {
                        if (!win.trying && page.contentY >= page.contentHeight - page.height - 1)
                            win.toTop()
                        win.trying = !win.trying
                    }
                }
            }
        }
    }

    // They won't be there for a recording like the one that's set up.
    readonly property bool hides: Recorder.phase === "paused" ? !Recorder.apart && !elsewhere
        : look.what === "screen" || look.what === "area"

    component Edge: MouseArea {
        required property int edges
        acceptedButtons: Qt.LeftButton
        onPressed: win.startSystemResize(edges)
    }
    Edge { edges: Qt.LeftEdge; width: 5; height: parent.height; cursorShape: Qt.SizeHorCursor }
    Edge { edges: Qt.RightEdge; x: parent.width - width; width: 5; height: parent.height; cursorShape: Qt.SizeHorCursor }
    Edge { edges: Qt.BottomEdge; y: parent.height - height; width: parent.width; height: 5; cursorShape: Qt.SizeVerCursor }
    Edge { edges: Qt.BottomEdge | Qt.LeftEdge; y: parent.height - height; width: 12; height: 12; cursorShape: Qt.SizeBDiagCursor }
    Edge { edges: Qt.BottomEdge | Qt.RightEdge; x: parent.width - width; y: parent.height - height; width: 12; height: 12; cursorShape: Qt.SizeFDiagCursor }
}
