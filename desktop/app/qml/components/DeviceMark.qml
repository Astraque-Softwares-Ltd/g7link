// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// What a device is, by its owner's logo (DeviceMarks; plans/device-marks.md):
// a phone's maker, or a Linux PC's distribution (Tux for one without a mark
// here). The official file is drawn as it is, never tinted. When the theme on
// screen has no file of its own, the other theme's file is drawn on a neutral
// plate. Without a mark, or when the file can't be drawn, today's glyph shows.
Item {
    id: mark
    // Exactly one of these says what to draw.
    // A phone's maker token, or "".
    property string maker
    // A PC's distribution token, or "".
    property string distro
    // A Linux PC: an empty or unknown `distro` draws Tux.
    property bool linuxPc: false

    // DeviceList "kind", for the fallback glyph.
    property string kind: "phone"
    // "symbol" or "wordmark".
    property string prefer: "symbol"
    // Draw `prefer` or the fallback, never the other slot.
    property bool strict: false
    property bool dimmed: false
    // False: the caller's tile is the plate (it takes `plateColor`).
    property bool plate: true
    property color fallbackColor: Theme.accent
    // Empty: ignored by assistive tech.
    property string accessibleName

    // "symbol", "wordmark", or "none" when the fallback glyph is drawn.
    readonly property string shape: slot !== null && !failed ? slotName : "none"
    // Width over height of what is drawn.
    readonly property real aspect: shape === "none" ? 1 : slot.aspect
    // The owner's name for it ("Google", "Ubuntu", "Tux"); "" for the fallback.
    readonly property string brandName: shape === "none" ? "" : entry.name
    readonly property bool hasWordmark: entry !== null && entry.wordmark !== null
    // The theme's file is missing, so the other theme's is drawn.
    readonly property bool needsPlate: shape !== "none" && (Theme.dark ? slot.dark : slot.light) === null
    // The neutral to put behind it: white under a light-theme file, near-black
    // under a dark-theme one.
    readonly property color plateColor: !needsPlate ? "transparent" : Theme.dark ? "#FFFFFF" : "#1D1D1F"

    readonly property var entry: {
        if (maker.length > 0)
            return DeviceMarks.maker(maker)
        const own = distro.length > 0 ? DeviceMarks.distro(distro) : null
        return own !== null ? own : (linuxPc ? DeviceMarks.tux : null)
    }
    readonly property string slotName: {
        if (entry === null)
            return "none"
        const other = prefer === "wordmark" ? "symbol" : "wordmark"
        if (entry[prefer])
            return prefer
        return !strict && entry[other] ? other : "none"
    }
    readonly property var slot: slotName === "none" ? null : entry[slotName]
    readonly property string file: slot === null ? ""
        : (Theme.dark ? (slot.dark !== null ? slot.dark : slot.light)
                      : (slot.light !== null ? slot.light : slot.dark))
    // A file that failed to load stays failed, so a size change doesn't
    // bring the mark back and forth.
    property string failedFile
    readonly property bool failed: file.length > 0 && failedFile === file
    // The plate stays inside the mark's box, as on the phone, so nothing moves
    // between themes: the mark is drawn at 0.8 of the height, the plate pads
    // it by an eighth of that, its corners a quarter of its height.
    readonly property bool plated: plate && needsPlate
    readonly property real platePad: plated ? height * 0.1 : 0

    implicitHeight: 20
    implicitWidth: Math.round(implicitHeight * aspect)
    opacity: dimmed ? 0.4 : 1

    Accessible.ignored: accessibleName.length === 0
    Accessible.role: Accessible.Graphic
    Accessible.name: accessibleName

    Rectangle {
        visible: mark.plated
        anchors.centerIn: parent
        width: image.paintedWidth + 2 * mark.platePad
        height: image.paintedHeight + 2 * mark.platePad
        radius: height / 4
        color: mark.plateColor
    }
    Image {
        id: image
        anchors.fill: parent
        anchors.margins: mark.platePad
        visible: mark.shape !== "none"
        source: mark.file
        sourceSize: Qt.size(Math.max(1, Math.ceil(width * Screen.devicePixelRatio)),
                            Math.max(1, Math.ceil(height * Screen.devicePixelRatio)))
        fillMode: Image.PreserveAspectFit
        asynchronous: false
        smooth: true
        onStatusChanged: if (status === Image.Error) mark.failedFile = mark.file
    }
    Icon {
        visible: mark.shape === "none"
        anchors.centerIn: parent
        width: Math.min(mark.width, mark.height)
        height: width
        path: mark.kind === "phone" || mark.kind === "tablet" ? Icons.phone : Icons.laptop
        color: mark.fallbackColor
    }
}
