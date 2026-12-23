// SPDX-License-Identifier: GPL-3.0-or-later
pragma Singleton
import QtQuick

// Stands in for the Rust Messages in QML tests: the open conversation's rows
// (messageId, json, previousJson), which a test changes as the model does and
// then emits rowsSettled. For another conversation the model resets; a
// ListModel can only clear().
ListModel {
    property string status: "ready"
    property string threads: "[]"
    property int liveCount: 1
    property int unreadCount: 0
    property bool online: true
    property string thread: ""
    property string current: "null"
    property bool more: false
    property bool loadingOlder: false
    property bool sending: false
    property string composeTo: ""
    property string appFilter: ""
    property string availableApps: "[]"
    property bool hasChatThreads: true
    property bool currentIsChat: true
    property string currentAppName: "Chat"
    property bool currentCanReply: true
    property bool hasAttachment: false
    property string attachmentPreview: ""
    property string attachmentName: ""
    property string attachmentSize: ""
    property string attachmentError: ""
    // How often older messages were asked for.
    property int olderAsked: 0
    signal rowsSettled()

    function rowOfId(id) {
        for (let i = 0; i < count; ++i) {
            if (get(i).messageId === id)
                return i
        }
        return -1
    }
    function idAt(row) {
        return row >= 0 && row < count ? get(row).messageId : ""
    }
    function loadOlder() { olderAsked += 1 }
    function open(device) {}
    function openThread(thread) {}
    function startChat(device, number, name) {}
    function closeThread() {}
    function send(body) {}
    function sendTo(to, body) {}
    function refresh() {}
    function copy(text) {}
    function filterByApp(app) {}
    function deleteChatThread(thread) {}
    function setKept(thread, kept) {}
    function attachFile(file) { return false }
    function pasteClipboardImage() { return false }
    function clearAttachment() {}
}
