// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// An update: its version, how large it is and what's new, with Update or
// Later; then its download; Relaunch once it's installed; and in the new version,
// what came with it.
Sheet {
    id: sheet
    cardWidth: 420

    // "found", "loading", "ready" (installed, to relaunch into) or "done".
    property string step: "found"
    // The version it's about: `AppController.updateDetails` or, once it's
    // installed, `updated`. Kept while the dialog closes.
    property var about: ({})
    readonly property var news: about.news || []
    // What a relaunch would stop now, or "".
    readonly property string stops: Recorder.phase !== "idle" ? qsTr("Relaunching ends your screen recording and saves it.")
        : PhoneCall.active ? qsTr("Relaunching takes your call off this PC.")
        : TransferList.active > 0 ? qsTr("Relaunching interrupts the files on their way.") : ""

    function read(json) {
        try {
            return JSON.parse(json || "{}") || ({})
        } catch (e) {
            return ({})
        }
    }
    // Shows what there is to say now; false when there's nothing.
    function refresh() {
        const offer = read(AppController.updateDetails)
        const installed = read(AppController.updated)
        if (offer.title) {
            about = offer
            step = AppController.updateBusy && AppController.updateStatus.length > 0 ? "loading"
                : offer.installed ? "ready" : "found"
        } else if (installed.version) {
            about = installed
            step = "done"
        } else {
            return false
        }
        return true
    }
    function show() {
        if (refresh())
            open()
    }
    // Relaunches into the version installed, after asking when that stops something.
    function relaunch() {
        if (stops.length > 0)
            show()
        else
            AppController.installUpdate()
    }

    onOpenedChanged: if (!opened && step === "done") AppController.seenUpdated()
    Connections {
        target: AppController
        enabled: sheet.opened
        function onUpdateDetailsChanged() { sheet.follow() }
        function onUpdatedChanged() { sheet.follow() }
        function onUpdateBusyChanged() { sheet.follow() }
        function onUpdateStatusChanged() { sheet.follow() }
    }
    function follow() {
        if (!refresh())
            close()
    }

    Column {
        width: parent.width
        spacing: 18

        Item {
            width: parent.width
            height: names.height
            Icon {
                id: mark
                x: 4
                anchors.verticalCenter: parent.verticalCenter
                width: 30
                height: 30
                path: Icons.mark
                color: Theme.accent
                stroke: 2
            }
            Column {
                id: names
                anchors.left: mark.right
                anchors.leftMargin: 14
                anchors.right: closer.left
                anchors.rightMargin: 8
                spacing: 1
                Txt {
                    objectName: "title"
                    width: parent.width
                    text: sheet.step === "done" ? qsTr("Updated to %1").arg(sheet.about.version || "")
                        : qsTr("G7 Link %1").arg(sheet.about.title || "")
                    role: "title"
                    weight: 600
                }
                Txt {
                    objectName: "detail"
                    width: parent.width
                    text: sheet.step === "done" ? qsTr("You had %1").arg(sheet.about.from || "")
                        : sheet.step === "ready" ? qsTr("Installed. You're still using %1.").arg(AppController.version)
                        : [qsTr("You have %1").arg(AppController.version), sheet.about.size || ""]
                            .filter(part => part.length > 0).join(" · ")
                    role: "bodySmall"
                    muted: true
                }
            }
            IconButton {
                id: closer
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.topMargin: -4
                iconSize: 14
                iconPath: Icons.close
                label: qsTr("Close")
                onClicked: sheet.close()
            }
        }

        Column {
            x: 4
            width: parent.width - 2 * x
            spacing: 10
            visible: sheet.news.length > 0
            Repeater {
                model: sheet.news
                Item {
                    id: line
                    required property var modelData
                    width: parent.width
                    height: words.height
                    Icon {
                        y: 2
                        width: 16
                        height: 16
                        path: line.modelData.kind === "fixed" ? Icons.check
                            : line.modelData.kind === "changed" ? Icons.sparkle : Icons.plus
                        color: line.modelData.kind === "fixed" ? Theme.tintTeal
                            : line.modelData.kind === "changed" ? Theme.tintBlue : Theme.tintGreen
                    }
                    Txt {
                        id: words
                        x: 26
                        width: parent.width - x
                        text: line.modelData.text
                        wrapMode: Text.WordWrap
                        elide: Text.ElideNone
                    }
                }
            }
        }

        // What installing it does, how far it is, or why it didn't work: one
        // place, so the buttons stay where they are.
        Item {
            x: 4
            width: parent.width - 2 * x
            height: Math.max(30, note.implicitHeight)
            visible: sheet.step !== "done"
            Txt {
                id: note
                objectName: "note"
                readonly property bool problem: AppController.updateProblem.length > 0
                visible: sheet.step === "found" || sheet.step === "ready"
                width: parent.width
                anchors.verticalCenter: parent.verticalCenter
                text: problem ? AppController.updateProblem
                    : sheet.step === "ready" ? (sheet.stops || qsTr("G7 Link closes for a moment and opens again."))
                    : sheet.about.password ? qsTr("It asks for your password, then G7 Link reopens by itself.")
                    : qsTr("G7 Link reopens by itself when it's done.")
                role: "bodySmall"
                muted: !problem
                color: problem ? Theme.warning : Theme.surfaceContentVariant
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Column {
                visible: sheet.step === "loading"
                width: parent.width
                anchors.verticalCenter: parent.verticalCenter
                spacing: 8
                Rectangle {
                    readonly property real reached: Math.max(0, Math.min(1, AppController.updateProgress))
                    visible: AppController.updateProgress >= 0
                    width: parent.width
                    height: 4
                    radius: 2
                    color: Theme.selection
                    Accessible.role: Accessible.ProgressBar
                    Accessible.name: qsTr("Update download")
                    Rectangle {
                        objectName: "bar"
                        width: parent.width * parent.reached
                        height: parent.height
                        radius: parent.radius
                        color: Theme.accent
                    }
                }
                Row {
                    spacing: 8
                    Spinner {
                        visible: AppController.updateProgress < 0
                        anchors.verticalCenter: parent.verticalCenter
                        width: 14
                        height: 14
                    }
                    Txt {
                        objectName: "status"
                        anchors.verticalCenter: parent.verticalCenter
                        text: AppController.updateStatus
                        role: "bodySmall"
                        muted: true
                    }
                }
            }
        }

        Item {
            width: parent.width
            height: buttons.height
            TextAction {
                x: -4
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("All changes")
                iconPath: Icons.openExternal
                iconColor: Theme.surfaceContentVariant
                onClicked: Qt.openUrlExternally(sheet.about.notes)
            }
            Row {
                id: buttons
                anchors.right: parent.right
                spacing: 6
                Button {
                    objectName: "later"
                    visible: sheet.step === "found" || sheet.step === "ready"
                    variant: "text"
                    text: qsTr("Later")
                    onClicked: sheet.close()
                }
                Button {
                    objectName: "act"
                    variant: sheet.step === "loading" ? "tonal" : "fill"
                    enabled: (sheet.step !== "found" && sheet.step !== "ready") || !AppController.updateBusy
                    text: sheet.step === "loading" ? qsTr("Hide") : sheet.step === "done" ? qsTr("Done")
                        : note.problem ? qsTr("Try again") : sheet.step === "ready" ? qsTr("Relaunch") : qsTr("Update")
                    onClicked: {
                        if (sheet.step === "found" || sheet.step === "ready")
                            AppController.installUpdate()
                        else
                            sheet.close()
                    }
                }
            }
        }
    }
}
