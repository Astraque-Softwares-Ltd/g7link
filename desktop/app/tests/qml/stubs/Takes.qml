// SPDX-License-Identifier: GPL-3.0-or-later
pragma Singleton
import QtQuick

// Stands in for the Rust Takes in QML tests: a test sets what it says, and
// what the window asks for is kept in `asks` (`[name, value...]`).
QtObject {
    property int asked: 0
    property string wanted: ""
    property string list: "[]"
    property bool known: true
    property string current: ""
    property bool opening: false
    property bool playing: false
    property real making: -1
    property string said: ""
    property real place: 0
    property string badName: ""
    property bool discards: true
    property var asks: []

    function note(name, args) { asks.push([name].concat(args)) }
    function last() { return asks.length > 0 ? asks[asks.length - 1] : null }

    function ask() { note("ask", []) }
    function look() { note("look", []) }
    function openTake(path, wide) { note("openTake", [path, wide]) }
    function closeTake() { note("closeTake", []) }
    function play(on) { note("play", [on]); playing = on }
    function go(at) { note("go", [at]); place = at }
    function goBy(pictures) { note("goBy", [pictures]) }
    function at() { return place }
    function cut(from, to) { note("cut", [from, to]) }
    function putBack(at) { note("putBack", [at]) }
    function beginAt(at) { note("beginAt", [at]) }
    function endAt(at) { note("endAt", [at]) }
    function autoZoom(on) { note("autoZoom", [on]) }
    function zoom(from, to) { note("zoom", [from, to]) }
    function unzoom(n) { note("unzoom", [n]) }
    function putZoom(n, from, to) { note("putZoom", [n, from, to]) }
    function deepen(n, depth) { note("deepen", [n, depth]) }
    function pan(n, x, y) { note("pan", [n, x, y]) }
    function letGo() { note("letGo", []) }
    function follow(n) { note("follow", [n]) }
    function undo() { note("undo", []) }
    function redo() { note("redo", []) }
    function save(beside) { note("save", [beside]) }
    function stopMaking() { note("stopMaking", []) }
    function join(paths) { note("join", [paths]) }
    function rename(path, name) { note("rename", [path, name]); return badName }
    function discard(paths) { note("discard", [paths]); return discards }
    function copy(paths) { note("copy", [paths]); return true }
    function showInFolder(path) { note("showInFolder", [path]) }
    function playOutside(path) { note("playOutside", [path]) }
}
