// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Shapes
import app.g7link

// The Home card's pair: the phone and this PC side by side, each in a tile
// with its mark (DeviceMark), joined by a line, teal while linked and dashed
// while not. The link's control sits on a chip in the middle of the line when
// it fits between the tiles, else just under them. Under each tile: its name,
// then one muted line. The page gives the texts and controls, so their
// wording stays the page's.
Item {
    id: pair
    property string maker
    property string kind: "phone"
    property bool online: false
    property string phoneName
    property string phoneDetail
    property string distro
    property string pcName
    property string pcDetail
    // The link's control (a TextAction), drawn on the chip.
    default property alias link: linkSlot.data
    // Controls right after the phone's name (its nickname button).
    property alias nameActions: nameActionsSlot.data

    readonly property int tileSize: 64
    readonly property real column: Math.floor(width / 2)
    // Between the two tiles' edges.
    readonly property real gap: column - tileSize
    readonly property bool linkOnLine: chip.width <= gap - 12
    // The marks, for whoever needs their state (and tests).
    readonly property alias phoneMark: phoneMark
    readonly property alias pcMark: pcMark

    implicitHeight: names.y + names.height

    component Tile: Rectangle {
        required property DeviceMark mark
        width: pair.tileSize
        height: pair.tileSize
        radius: 18
        color: mark.needsPlate ? mark.plateColor : Theme.surfaceContainer
        border.width: 1
        border.color: Theme.outlineVariant
    }

    // A mark fits 34 px high and 52 px wide, keeping its aspect: wide enough
    // that a wordmark-only brand (Samsung) still reads.
    component TileMark: DeviceMark {
        anchors.centerIn: parent
        plate: false
        width: Math.min(52, Math.round(34 * aspect))
        height: Math.round(width / aspect)
    }

    Shape {
        id: line
        x: phoneTile.x + phoneTile.width
        y: Math.round(pair.tileSize / 2) - 1
        width: pcTile.x - x
        height: 2
        ShapePath {
            strokeWidth: 2
            strokeColor: pair.online ? Theme.tintTeal : Theme.surfaceContentVariant
            strokeStyle: pair.online ? ShapePath.SolidLine : ShapePath.DashLine
            dashPattern: [2, 2]
            capStyle: ShapePath.FlatCap
            fillColor: "transparent"
            startX: 0
            startY: 1
            PathLine { x: line.width; y: 1 }
        }
    }

    Tile {
        id: phoneTile
        objectName: "phoneTile"
        x: Math.round(pair.column / 2 - width / 2)
        mark: phoneMark
        TileMark {
            id: phoneMark
            maker: pair.maker
            kind: pair.kind
            dimmed: !pair.online
            fallbackColor: pair.online ? Theme.accent : Theme.surfaceContentVariant
        }
    }
    Tile {
        id: pcTile
        objectName: "pcTile"
        x: Math.round(pair.column + pair.column / 2 - width / 2)
        mark: pcMark
        TileMark {
            id: pcMark
            distro: pair.distro
            linuxPc: true
            kind: "desktop"
        }
    }

    Rectangle {
        id: chip
        objectName: "chip"
        x: Math.round(pair.linkOnLine ? pair.column - width / 2 : (pair.width - width) / 2)
        y: pair.linkOnLine ? Math.round(pair.tileSize / 2 - height / 2) : pair.tileSize + 6
        width: linkSlot.width + 16
        height: Math.max(28, linkSlot.height + 4)
        radius: height / 2
        color: Theme.surfaceContainer
        Item {
            id: linkSlot
            anchors.centerIn: parent
            width: childrenRect.width
            height: childrenRect.height
        }
    }

    Row {
        id: names
        y: (pair.linkOnLine ? pair.tileSize : chip.y + chip.height) + 8
        width: pair.width

        Column {
            width: pair.column
            Row {
                id: phoneNameRow
                anchors.horizontalCenter: parent.horizontalCenter
                height: Math.max(phoneNameText.implicitHeight, nameActionsSlot.height)
                spacing: 4
                Txt {
                    id: phoneNameText
                    objectName: "phoneName"
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, pair.column - 8 - nameActionsSlot.width - parent.spacing)
                    text: pair.phoneName
                    weight: 500
                }
                Item {
                    id: nameActionsSlot
                    anchors.verticalCenter: parent.verticalCenter
                    width: childrenRect.width
                    height: childrenRect.height
                }
            }
            Txt {
                objectName: "phoneDetail"
                x: 4
                width: parent.width - 8
                visible: text.length > 0
                horizontalAlignment: Text.AlignHCenter
                role: "bodySmall"
                muted: true
                text: pair.phoneDetail
            }
        }
        Column {
            width: pair.width - pair.column
            Txt {
                objectName: "pcName"
                x: 4
                width: parent.width - 8
                height: phoneNameRow.height
                horizontalAlignment: Text.AlignHCenter
                text: pair.pcName
                weight: 500
            }
            Txt {
                objectName: "pcDetail"
                x: 4
                width: parent.width - 8
                visible: text.length > 0
                horizontalAlignment: Text.AlignHCenter
                role: "bodySmall"
                muted: true
                text: pair.pcDetail
            }
        }
    }
}
