// SPDX-License-Identifier: GPL-3.0-or-later
pragma Singleton
import QtQuick

// Stands in for the Rust AppController in QML tests: still, light, no
// G7 Linux theme.
QtObject {
    property bool laserActive: false
    property real laserX: 0
    property real laserY: 0
    property list<string> ringingDevices
    property string deviceName: "studio-laptop"
    property string distro: "ubuntu"
    property string osLabel: "Ubuntu 26.04"
    property bool systemDark: false
    property bool reduceMotion: true
    // KDE's animation speed (1: as designed).
    property real motionFactor: 1
    property bool powerSaver: false
    property string launcherTheme: ""
    property string currentPage: "home"
    property string highlightTarget: ""
    property bool doctorBusy: false
    property var doctorChecks: []
    property string doctorDrops: ""
    property var commandPaletteResults: []
    property double commandPaletteOpenMs: 0
    signal activateRequested()
    function workArea() { return null }
    function triggerHighlight(target) { highlightTarget = target }
    function styleShelfWindow(window) {}
    property int capsRevision: 0
    // What featureState answers, by feature, where a test sets it.
    property var features: ({})
    function featureState(device, feature) { return features[feature] || ({}) }
    function closeCommandPalette() {}
    function noteCommandPaletteShown() {}
    function runCommandPalette(id) {}
    function searchCommandPalette(query) {}
    function runDoctor() {}
    function doctorFix(id) {}
}
