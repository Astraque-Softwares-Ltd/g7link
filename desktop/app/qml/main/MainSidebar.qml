// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import app.g7link

// The main window's pages, with what waits on each, and an update below them.
Item {
    id: sidebar

    required property string page
    // { page, icon, tint, name } for each.
    required property var navItems
    required property string currentDeviceId
    required property int windowWidth

    signal pagePicked(string page)
    signal updateRequested()
    signal relaunchRequested()

    readonly property real fullWidth: sidebar.windowWidth < 1000 ? 52 : Theme.sidebarWidth
    readonly property bool hidden: sidebar.page === "agents" && Agents.navHidden
    // How much of it shows, sliding as it hides and comes back.
    property real shown: hidden ? 0 : 1
    Behavior on shown {
        enabled: !Theme.reduceMotion
        NumberAnimation {
            duration: sidebar.hidden ? Theme.largeOut : Theme.largeIn
            easing.type: Easing.BezierSpline
            easing.bezierCurve: sidebar.hidden ? Theme.easeExit : Theme.easeEnter
        }
    }
    width: Math.round(fullWidth * shown)
    clip: true
    readonly property bool iconsOnly: fullWidth < Theme.sidebarWidth

    // Unread messages and missed calls on the phone on screen, for the sidebar.
    readonly property var homeSummary: {
        AppController.homeSummaryRevision
        if (sidebar.currentDeviceId.length === 0)
            return ({})
        try {
            return JSON.parse(AppController.homeSummary(sidebar.currentDeviceId) || "{}")
        } catch (e) {
            return ({})
        }
    }
    function navCount(page) {
        const n = page === "messages" ? sidebar.homeSummary.unreadMessages
            : (page === "calls" ? sidebar.homeSummary.missedCalls : 0)
        return n > 0 ? String(n) : ""
    }

    Column {
        x: sidebar.iconsOnly ? 4 : 8
        y: x
        width: sidebar.fullWidth - 2 * x
        height: parent.height - 2 * y
        spacing: 2
        Repeater {
            model: sidebar.navItems
            ActionRow {
                id: navRow
                required property var modelData
                // Agents counts what certainly needs you, in the warning colour.
                readonly property bool agents: modelData.page === "agents"
                readonly property int needsYou: agents ? Agents.needsYou : 0
                width: parent.width
                iconPath: modelData.icon
                tint: modelData.tint
                title: sidebar.iconsOnly ? "" : modelData.name
                accessibleName: navRow.needsYou === 1 ? qsTr("%1, 1 needs you").arg(modelData.name)
                    : navRow.needsYou > 1 ? qsTr("%1, %2 need you").arg(modelData.name).arg(navRow.needsYou)
                    : modelData.name
                meta: sidebar.iconsOnly || navRow.agents ? "" : sidebar.navCount(modelData.page)
                selected: sidebar.page === modelData.page
                onClicked: sidebar.pagePicked(modelData.page)
                Txt {
                    visible: !sidebar.iconsOnly && navRow.needsYou > 0
                    anchors.verticalCenter: parent.verticalCenter
                    text: String(navRow.needsYou)
                    role: "bodySmall"
                    weight: 600
                    color: Theme.warning
                }
                // Icons only: an amber dot on the glyph.
                Rectangle {
                    parent: navRow
                    visible: sidebar.iconsOnly && navRow.needsYou > 0
                    x: Theme.rowPadding + 14
                    y: Math.round(navRow.height / 2) - 10
                    width: 6
                    height: 6
                    radius: 3
                    color: Theme.tintAmber
                }
            }
        }
    }
    UpdateRow {
        x: sidebar.iconsOnly ? 4 : 8
        width: sidebar.fullWidth - 2 * x
        height: implicitHeight
        anchors.bottom: parent.bottom
        anchors.bottomMargin: x
        iconsOnly: sidebar.iconsOnly
        onClicked: sidebar.updateRequested()
        onRelaunchRequested: sidebar.relaunchRequested()
    }
    Rectangle {
        anchors.right: parent.right
        width: 1
        height: parent.height
        color: Theme.line
    }
}
