// SPDX-License-Identifier: GPL-3.0-or-later
pragma Singleton
import QtQuick

// Stands in for the Rust Recorder in QML tests: a test sets what it says, and
// what the windows ask for is kept in `asks` (`[name, value...]`).
QtObject {
    property int asked: 0
    property int called: 0
    property string phase: "idle"
    property int count: 0
    property bool locked: false
    property int seconds: 0
    property bool muted: false
    property string camera: ""
    property bool hears: false
    property bool apart: false
    property bool canDraw: false
    property string ground: ""
    property bool notesOpen: false
    property string written: ""
    property bool keeps: true
    property string trouble: ""
    property bool barWanted: true
    property bool barMissing: false
    signal barClicked(string act)
    property real loud: 0
    property string setup: "{}"
    property string ended: ""
    property string question: ""
    property string pen: ""
    property var asks: []

    function note(name, args) { asks.push([name].concat(args)) }
    function last() { return asks.length > 0 ? asks[asks.length - 1] : null }

    function open() { note("open", []) }
    function clear() { note("clear", []) }
    function lookAt(width, height) { note("lookAt", [width, height]) }
    function start() { note("start", []) }
    function pause() { note("pause", []) }
    function resume() { note("resume", []) }
    function stop() { note("stop", []) }
    function cancel() { note("cancel", []) }
    function restart() { note("restart", []) }
    function mute(on) { note("mute", [on]) }
    function setWhat(what) { note("setWhat", [what]) }
    function showPicture() { note("showPicture", []) }
    function choosePart(x, y, width, height) { note("choosePart", [x, y, width, height]) }
    function chooseSpot(index) { note("chooseSpot", [index]) }
    function forgetPart() { note("forgetPart", []) }
    function setMicrophone(on) { note("setMicrophone", [on]) }
    function chooseMicrophone(id) { note("chooseMicrophone", [id]) }
    function showLevel(on) { note("showLevel", [on]) }
    function loudness() { return loud }
    function useCamera(on) { note("useCamera", [on]) }
    function chooseCamera(id) { note("chooseCamera", [id]) }
    function showPreview(on) { note("showPreview", [on]) }
    function setMirrored(on) { note("setMirrored", [on]) }
    function setBubbleForm(form) { note("setBubbleForm", [form]) }
    function setBubbleSize(size) { note("setBubbleSize", [size]) }
    function moveBubble(x, y) { note("moveBubble", [x, y]) }
    function nextCamera() { note("nextCamera", []) }
    function showCamera(shown) { note("showCamera", [shown]) }
    function setPcSound(on) { note("setPcSound", [on]) }
    function setPointer(on) { note("setPointer", [on]) }
    function setLessNoise(on) { note("setLessNoise", [on]) }
    function draw(on) { note("draw", [on]) }
    function choosePen(color) { note("choosePen", [color]) }
    function notes() { return written }
    function keepNotes(text) {
        note("keepNotes", [text])
        if (keeps)
            written = text
        return keeps
    }
    function setNotesLook(size, speed) { note("setNotesLook", [size, speed]) }
    function showBehind() { note("showBehind", []) }
    function setClicks(on) { note("setClicks", [on]) }
    function setQuiet(on) { note("setQuiet", [on]) }
    function setAutoZoom(on) { note("setAutoZoom", [on]) }
    function setBar(on) { note("setBar", [on]) }
    function showBar(bar) { note("showBar", [bar]) }
    function hideBar() { note("hideBar", []) }
    function setCountdown(seconds) { note("setCountdown", [seconds]) }
    function setSide(side) { note("setSide", [side]) }
    function setRate(fps) { note("setRate", [fps]) }
    function setLevel(level) { note("setLevel", [level]) }
    function setFormat(format) { note("setFormat", [format]) }
    function forgetScreen() { note("forgetScreen", []) }
    function playSaved() { note("playSaved", []) }
    function showSaved() { note("showSaved", []) }
    function cutSaved() { note("cutSaved", []) }
    function seen() { note("seen", []) }
}
