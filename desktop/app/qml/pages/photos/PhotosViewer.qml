// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// One photo or video large, over the page: its details, Copy, Open, Save,
// and the ones before and after it.
Rectangle {
    id: viewer

    required property int viewerIndex
    required property var viewedItem
    required property string viewedDay
    required property string saveFolderName

    signal closeRequested()
    signal stepRequested(int delta)
    signal saveToFolderRequested(string id)

    readonly property bool opened: viewer.viewerIndex >= 0 && viewer.viewedItem !== null
    visible: opacity > 0
    opacity: opened ? 1.0 : 0.0
    Behavior on opacity { enabled: !Theme.reduceMotion; NumberAnimation { duration: Theme.fadeFast; easing.type: Easing.OutCubic } }
    color: Theme.surface
    function formatBytes(bytes) {
        if (!bytes || bytes <= 0) return ""
        if (bytes < 1024) return qsTr("%1 B").arg(Math.round(bytes))
        const units = [qsTr("%1 KB"), qsTr("%1 MB"), qsTr("%1 GB"), qsTr("%1 TB")]
        let value = bytes / 1024
        let unit = 0
        while (value >= 1024 && unit < units.length - 1) { value /= 1024; unit++ }
        return units[unit].arg(unit === 0 ? Math.round(value) : (value < 10 ? Qt.locale().toString(value, "f", 1) : Math.round(value)))
    }

    // Absorb background clicks.
    TapHandler { onTapped: {} }

    Item {
        id: viewerBar
        width: parent.width
        height: 48

        IconButton {
            id: closeViewerBtn
            anchors.left: parent.left
            anchors.leftMargin: 10
            anchors.verticalCenter: parent.verticalCenter
            iconPath: Icons.back
            label: qsTr("Back to the photos")
            onClicked: viewer.closeRequested()
        }
        Txt {
            id: viewerName
            anchors.left: closeViewerBtn.right
            anchors.leftMargin: 8
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(implicitWidth, (viewerActions.x - x) * 0.5)
            weight: 500
            elide: Text.ElideMiddle
            text: viewer.viewedItem ? viewer.viewedItem.name : ""
        }
        Txt {
            anchors.left: viewerName.right
            anchors.leftMargin: 10
            anchors.right: viewerActions.left
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            role: "bodySmall"
            muted: true
            text: {
                if (!viewer.viewedItem) return ""
                const parts = []
                parts.push((viewer.viewerIndex + 1) + " / " + Photos.count)
                if (viewer.viewedItem.date > 0) {
                    const d = new Date(viewer.viewedItem.date)
                    parts.push(viewer.viewedDay + " " + d.toLocaleTimeString(Qt.locale(), Locale.ShortFormat))
                }
                if (viewer.viewedItem.width > 0 && viewer.viewedItem.height > 0)
                    parts.push(viewer.viewedItem.width + " × " + viewer.viewedItem.height)
                if (viewer.viewedItem.size > 0)
                    parts.push(viewer.formatBytes(viewer.viewedItem.size))
                return parts.join(" · ")
            }
        }

        Row {
            id: viewerActions
            anchors.right: parent.right
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            spacing: 8

            PhotosCopyButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: viewer.viewedItem !== null && !viewer.viewedItem.isVideo
                itemId: viewer.viewedItem !== null && !viewer.viewedItem.isVideo ? viewer.viewedItem.id : ""
                enabled: !copying
            }
            Button {
                anchors.verticalCenter: parent.verticalCenter
                variant: "outline"
                size: "sm"
                text: viewer.viewedItem && viewer.viewedItem.isVideo ? qsTr("Play video") : qsTr("Open in Photos")
                enabled: !Photos.saving
                onClicked: if (viewer.viewedItem) Photos.openItem(viewer.viewedItem.id)
            }
            Button {
                anchors.verticalCenter: parent.verticalCenter
                size: "sm"
                busy: Photos.saving
                enabled: !Photos.saving
                text: viewer.saveFolderName.length > 0 ? qsTr("Save to %1").arg(viewer.saveFolderName) : qsTr("Save")
                onClicked: if (viewer.viewedItem) Photos.saveItems([viewer.viewedItem.id], "")
            }
            IconButton {
                anchors.verticalCenter: parent.verticalCenter
                iconPath: Icons.folder
                label: qsTr("Save to folder…")
                enabled: !Photos.saving
                onClicked: {
                    if (viewer.viewedItem)
                        viewer.saveToFolderRequested(viewer.viewedItem.id)
                }
            }
        }

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: 1
            color: Theme.line
        }
    }

    Item {
        anchors.top: viewerBar.bottom
        anchors.bottom: parent.bottom
        width: parent.width

        Image {
            id: stageImage
            anchors.fill: parent
            anchors.margins: 24
            asynchronous: true
            fillMode: Image.PreserveAspectFit
            smooth: true
            mipmap: true
            source: {
                if (!viewer.viewedItem) return ""
                if (viewer.viewedItem.fullUrl && viewer.viewedItem.fullUrl.length > 0)
                    return viewer.viewedItem.fullUrl
                return viewer.viewedItem.thumb || ""
            }
        }

        // Full resolution still on its way.
        Rectangle {
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 16
            anchors.horizontalCenter: parent.horizontalCenter
            visible: viewer.viewedItem !== null
                && !viewer.viewedItem.isVideo
                && (!viewer.viewedItem.fullUrl || viewer.viewedItem.fullUrl.length === 0)
                && Photos.busyItem === viewer.viewedItem.id
            height: 28
            width: loadingRow.implicitWidth + 20
            radius: Theme.rowRadius
            color: Theme.raised
            Row {
                id: loadingRow
                anchors.centerIn: parent
                spacing: 8
                Spinner { width: 14; height: 14; anchors.verticalCenter: parent.verticalCenter }
                Txt {
                    anchors.verticalCenter: parent.verticalCenter
                    role: "bodySmall"
                    muted: true
                    text: qsTr("Loading full resolution…")
                }
            }
        }

        // Play a video in the default player.
        Rectangle {
            id: playOverlayBtn
            anchors.centerIn: parent
            visible: viewer.viewedItem !== null && !!viewer.viewedItem.isVideo
            width: 64; height: 64
            radius: 32
            color: Qt.rgba(0, 0, 0, 0.62)
            activeFocusOnTab: true
            Accessible.role: Accessible.Button
            Accessible.name: qsTr("Play video")
            Accessible.onPressAction: if (viewer.viewedItem) Photos.openItem(viewer.viewedItem.id)
            Keys.onPressed: (event) => {
                if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                    if (viewer.viewedItem)
                        Photos.openItem(viewer.viewedItem.id)
                    event.accepted = true
                }
            }
            border.width: Theme.focusVisible(playOverlayBtn) ? 2 : 0
            border.color: Theme.focusRing
            Icon {
                anchors.centerIn: parent
                width: 26; height: 26
                path: Icons.play
                color: "#ffffff"
            }
            HoverHandler { cursorShape: Qt.PointingHandCursor }
            TapHandler {
                onTapped: if (viewer.viewedItem) Photos.openItem(viewer.viewedItem.id)
            }
        }

        IconButton {
            anchors.left: parent.left
            anchors.leftMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            tonal: true
            visible: viewer.viewerIndex > 0
            iconPath: Icons.chevronLeft
            label: qsTr("Previous photo")
            onClicked: viewer.stepRequested(-1)
        }
        IconButton {
            anchors.right: parent.right
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            tonal: true
            visible: viewer.viewerIndex + 1 < Photos.count
            iconPath: Icons.chevronRight
            label: qsTr("Next photo")
            onClicked: viewer.stepRequested(1)
        }
    }
}
