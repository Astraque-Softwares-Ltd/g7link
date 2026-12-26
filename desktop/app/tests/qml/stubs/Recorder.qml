// SPDX-License-Identifier: GPL-3.0-or-later
pragma Singleton
import QtQuick

// Stands in for the Rust Recorder in QML tests: a test sets what it says, and
// what the windows ask for is kept in `asks` (`[name, value...]`).
QtObject {
    property int asked: 0
    property string phase: "idle"
    property int count: 0
    property bool locked: false
    property int seconds: 0
    property bool muted: false
    property string setup: "{}"
    property string ended: ""
    property var asks: []

    function note(name, args) { asks.push([name].concat(args)) }
    function last() { return asks.length > 0 ? asks[asks.length - 1] : null }

    function open() { note("open", []) }
    function lookAt(width, height) { note("lookAt", [width, height]) }
    function start() { note("start", []) }
    function resume() { note("resume", []) }
    function stop() { note("stop", []) }
    function cancel() { note("cancel", []) }
    function restart() { note("restart", []) }
    function mute(on) { note("mute", [on]) }
    function setMicrophone(on) { note("setMicrophone", [on]) }
    function setPcSound(on) { note("setPcSound", [on]) }
    function setPointer(on) { note("setPointer", [on]) }
    function setCountdown(seconds) { note("setCountdown", [seconds]) }
    function setSide(side) { note("setSide", [side]) }
    function setRate(fps) { note("setRate", [fps]) }
    function setLevel(level) { note("setLevel", [level]) }
    function forgetScreen() { note("forgetScreen", []) }
    function playSaved() { note("playSaved", []) }
    function showSaved() { note("showSaved", []) }
    function seen() { note("seen", []) }
}
