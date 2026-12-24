// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// A setting: its glyph in its tint, the title, a short muted detail
// after it (or under it when it doesn't fit), and the control on the
// right (or under the text when the control is wide).
Item {
    id: sr
    property string iconPath
    property string title
    property string description
    property bool stackBelow: false
    property color iconColor: sr.tintFor(iconPath)
    default property alias trailing: srTrailing.data
    readonly property bool stackTrailing: stackBelow || (srTrailing.childrenRect.width > sr.width * 0.6 && sr.width > 0)
    readonly property real textX: srIcon.visible ? Theme.rowPadding + 30 : Theme.rowPadding
    readonly property real textRoom: Math.max(0, (stackTrailing ? sr.width - Theme.rowPadding
                                                                : srTrailing.x - 12) - textX)
    readonly property bool inlineDetail: description.length === 0
        || srTitle.implicitWidth + 12 + srDetail.implicitWidth <= textRoom
    readonly property real textHeight: srTitle.height + (inlineDetail ? 0 : 2 + srDetail.height)
    readonly property real textY: stackTrailing ? 9 : Math.round((height - textHeight) / 2)

    // Each setting's glyph draws in its own tint.
    function tintFor(path) {
        if (path === Icons.bell || path === Icons.messages || path === Icons.wifi || path === Icons.globe
            || path === Icons.signal || path === Icons.desktop || path === Icons.hotspot || path === Icons.bellOff
            || path === Icons.doctor)
            return Theme.tintBlue
        if (path === Icons.call || path === Icons.person || path === Icons.speaker || path === Icons.lock
            || path === Icons.deck || path === Icons.laptop)
            return Theme.tintTeal
        if (path === Icons.photo || path === Icons.camera || path === Icons.video)
            return Theme.tintCoral
        if (path === Icons.mirror || path === Icons.music || path === Icons.island || path === Icons.screenOff
            || path === Icons.phone || path === Icons.flip)
            return Theme.tintPink
        if (path === Icons.folder || path === Icons.send || path === Icons.download || path === Icons.copy
            || path === Icons.openExternal || path === Icons.lightbulb)
            return Theme.tintAmber
        if (path === Icons.battery || path === Icons.bolt || path === Icons.terminal || path === Icons.refresh
            || path === Icons.usb)
            return Theme.tintGreen
        if (path === Icons.mic || path === Icons.power || path === Icons.trash || path === Icons.soundOff
            || path === Icons.pause)
            return Theme.tintRed
        if (path.length > 0)
            return Theme.tintLavender
        return Theme.surfaceContentVariant
    }

    implicitHeight: stackTrailing
        ? Math.max(Theme.rowHeight, textHeight + 18) + srTrailing.height + 8
        : Math.max(Theme.rowHeight, textHeight + 18, srTrailing.height + 8)

    Icon {
        id: srIcon
        visible: sr.iconPath.length > 0
        x: Theme.rowPadding
        y: sr.textY + Math.round((srTitle.lineHeight - height) / 2)
        width: 18; height: 18
        path: sr.iconPath
        color: sr.iconColor
    }
    Txt {
        id: srTitle
        x: sr.textX
        y: sr.textY
        width: Math.min(implicitWidth, sr.textRoom)
        text: sr.title
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
        maximumLineCount: 3
    }
    Txt {
        id: srDetail
        visible: sr.description.length > 0
        x: sr.inlineDetail ? srTitle.x + srTitle.width + 12 : sr.textX
        y: sr.inlineDetail ? sr.textY + 1 : sr.textY + srTitle.height + 2
        width: sr.inlineDetail ? Math.max(0, sr.textRoom - srTitle.width - 12) : sr.textRoom
        text: sr.description
        role: "bodySmall"
        muted: true
        wrapMode: sr.inlineDetail ? Text.NoWrap : Text.WordWrap
        elide: sr.inlineDetail ? Text.ElideRight : Text.ElideNone
    }
    Item {
        id: srTrailing
        x: sr.stackTrailing ? sr.textX : sr.width - width - Theme.rowPadding
        y: sr.stackTrailing ? sr.textY + sr.textHeight + 8 : Math.round((sr.height - height) / 2)
        width: childrenRect.width
        height: childrenRect.height
    }
}
