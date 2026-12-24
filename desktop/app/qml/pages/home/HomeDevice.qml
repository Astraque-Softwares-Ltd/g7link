// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// A phone as Home shows it: who it is, how it's connected and what it can
// do now. HomePhone is one, and hands itself to its parts as this.
Item {
    id: home
    required property string deviceId
    required property string name
    required property string rawName
    required property bool hasNickname
    required property string kind
    required property string maker
    required property string osVersion
    required property string model
    required property bool online
    required property string path
    required property int rttMs
    required property int battery
    required property bool charging
    required property string batteryPlugged
    required property int batteryFullIn
    required property int cellBars
    required property string cellType
    required property int wifiBars
    required property string power
    required property real lastSeen
    // Why it is offline, in words, or "".
    required property string why
    required property real pairedAt
    required property string accent
    required property string screen
    required property bool reconnect

    // Re-read capabilities whenever any matrix changes.
    function feature(id) {
        return AppController.capsRevision >= 0 ? AppController.featureState(deviceId, id) : ({})
    }
    // A feature can be used now: available, partly, or worth queuing for
    // later (files and clips wait for an offline phone), or a webcam whose
    // add-on is missing (it walks through setting it up).
    function featureUsable(f, online, queueable, addonOk) {
        const s = f || {}
        return s.state === "available" || s.state === "partial"
            || (addonOk && s.state === "locked" && s.action === "enableAddon")
            || (queueable && (!online || s.state === "unknown") && s.state !== "locked" && s.state !== "unsupported")
    }
    function usable(id, queueable, addonOk) {
        return home.featureUsable(feature(id), home.online, queueable === true, addonOk === true)
    }

    // Ringing until it stops on the phone, wherever it's stopped.
    readonly property bool ringing: AppController.ringingDevices.includes(home.deviceId)

    readonly property bool callHere: PhoneCall.active && PhoneCall.device === home.deviceId
    readonly property bool ringingHere: callHere && PhoneCall.ringing
    readonly property bool mirroring: {
        try {
            return JSON.parse(Mirror.windows).some(w => w.device === home.deviceId && w.session === 0
                                                       && w.phase !== "ended")
        } catch (e) {
            return false
        }
    }
    readonly property bool webcamHere: (Webcam.phase === "streaming" || Webcam.phase === "asking")
                                       && Webcam.activeDevice === home.deviceId
    readonly property bool typingHere: Mirror.keyboardDevice === home.deviceId
    readonly property string phoneSound: MediaList.revision >= 0 ? MediaList.phoneSoundState(home.deviceId) : "off"

    function mirror() { Mirror.start(home.deviceId) }
    function findPhone() {
        AppController.ring(home.deviceId, !home.ringing)
    }
    function toggleWebcam() {
        if (home.webcamHere)
            Webcam.stop()
        else
            Webcam.start(home.deviceId)
    }
}
