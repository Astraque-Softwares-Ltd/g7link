// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The theme, light or dark, and the app's size.
Column {
    id: section

    // The themes to pick from: G7's own colors, G7 Linux's, then the palettes.
    readonly property var themeChoices: [
        { id: "quiet", name: "G7", detail: qsTr("Default · light and dark") },
        {
            id: "g7linux",
            name: qsTr("Match G7 Linux"),
            detail: qsTr("Now %1 · follows the launcher").arg(Theme.launcherNow ? Theme.launcherNow.name : "G7 Linux")
        }
    ].concat(Palettes.families.map((f) => ({
        id: f.id,
        name: f.name,
        detail: f.light ? qsTr("Light and dark") : qsTr("Dark only")
    })))

    spacing: 14

    SettingGroup {
        width: parent.width
        title: qsTr("Theme")
        Txt {
            x: Theme.rowPadding
            width: parent.width - 2 * Theme.rowPadding
            bottomPadding: 6
            text: qsTr("Colors only: every theme keeps the same layout.")
            role: "bodySmall"
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Repeater {
            model: section.themeChoices
            delegate: SettingsThemeRow {}
        }
    }

    SettingGroup {
        width: parent.width
        title: qsTr("Look")
        SettingRow {
            width: parent.width
            iconPath: Icons.moon
            title: qsTr("Mode")
            Segmented {
                options: [
                    { value: "system", label: qsTr("System") },
                    { value: "light", label: qsTr("Light") },
                    { value: "dark", label: qsTr("Dark") }
                ]
                value: Preferences.colorMode
                onPicked: (value) => Preferences.colorMode = value
            }
        }
        SettingRow {
            width: parent.width
            iconPath: Icons.text
            title: qsTr("App size")
            description: qsTr("After a restart")
            Segmented {
                options: [
                    { value: 100, label: "100%" },
                    { value: 110, label: "110%" },
                    { value: 125, label: "125%" },
                    { value: 150, label: "150%" }
                ]
                value: Preferences.uiScale
                onPicked: (value) => Preferences.uiScale = value
            }
        }
    }
}
