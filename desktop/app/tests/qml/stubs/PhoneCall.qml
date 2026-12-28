// SPDX-License-Identifier: GPL-3.0-or-later
pragma Singleton
import QtQuick

// Stands in for the Rust PhoneCall in QML tests: no call.
QtObject {
    property bool active: false
    property bool ringing: false
    property bool held: false
    property bool muted: false
    property bool canEnd: false
    property bool controls: false
    property string caller: ""
    property string number: ""
    property string logStatus: "ready"
    property string contactsStatus: "ready"
    property bool moreLog: false
    property bool loadingOlder: false
    property bool canDial: true
    property bool dialing: false
    function answer() {}
    function end() {}
    function setMute(on) {}
    function refresh() {}
    function loadOlder() {}
}
