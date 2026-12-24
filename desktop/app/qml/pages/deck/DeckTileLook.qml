// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// How a Deck tile looks: its color, its glyph, and whether what it does is
// on right now.
QtObject {
    // A tile's own color, as one of the glyph tints.
    function tileTint(name) {
        switch (name) {
        case "violet": return Theme.tintLavender
        case "slate": return Theme.surfaceContentVariant
        case "amber": case "coral": case "red": case "teal": case "green": case "blue":
            return Theme.tint(name)
        default: return Theme.tintAmber
        }
    }

    function iconPathFor(name, kind) {
        if (kind === "media_play_pause" && DeckController.playing)
            return Icons.pause
        if (kind === "mic_mute" && DeckController.micState === 1)
            return Icons.micOff
        if ((kind === "volume_mute" || kind === "volume_up" || kind === "volume_down") && DeckController.muted)
            return Icons.soundOff
        switch (name) {
        case "play": return Icons.play
        case "pause": return Icons.pause
        case "skip_next":
        case "next": return Icons.skipNext
        case "skip_previous":
        case "prev": return Icons.skipPrevious
        case "volume_up": return Icons.volumeUp
        case "volume_down": return Icons.volumeDown
        case "volume_off":
        case "volume_mute": return Icons.soundOff
        case "mic": return Icons.mic
        case "mic_off": return Icons.micOff
        case "lock": return Icons.lock
        case "desktop": return Icons.desktop
        case "switch_window":
        case "window": return Icons.window
        case "screenshot": return Icons.screenshot
        case "camera": return Icons.camera
        case "shortcut":
        case "keyboard": return Icons.keyboard
        case "globe": return Icons.globe
        case "text": return Icons.text
        case "app": return Icons.apps
        case "terminal": return Icons.terminal
        case "sparkle": return Icons.sparkle
        case "bolt": return Icons.bolt
        case "star": return Icons.star
        case "music": return Icons.music
        case "folder": return Icons.folder
        case "video": return Icons.video
        case "bell": return Icons.bell
        default: return Icons.deck
        }
    }

    function isTileHighlighted(kind) {
        if (kind === "media_play_pause") return DeckController.playing
        if (kind === "volume_mute") return DeckController.muted
        if (kind === "mic_mute") return DeckController.micState === 1
        return false
    }
}
