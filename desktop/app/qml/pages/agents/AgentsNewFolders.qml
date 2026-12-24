// SPDX-License-Identifier: GPL-3.0-or-later
pragma ComponentBehavior: Bound
import QtQuick
import app.g7link

// Where a new thread works: your folders as cards, a filter over them, and
// the rest of this PC's folders as a tree.
//
// Both columns hold every row (the folder tree can be long), so
// they must clip. Qt's software renderer (no GPU, and offscreen
// renders) draws the icons' shapes past a plain clip, over the
// status bar; a layer there keeps them inside.
Flickable {
    id: whereView
    required property AgentsState view
    // The one chosen, by id.
    required property string folder
    required property bool twoColumns
    readonly property bool filterInUse: filterField.input.activeFocus && filterField.text.length > 0

    signal folderChosen(string id)
    // A folder was chosen with Enter: the task box is next.
    signal taskRequested()
    signal folderDialogRequested()

    function focusFilter() { filterField.input.forceActiveFocus() }

    // The cards' order when the form opened: they don't move while it's open.
    property var order: []
    property bool allCards: false
    // The card the filter's Up and Down are on (-1: none).
    property int cursor: -1

    // The form opens.
    function opened() {
        order = whereView.view.usableFolders.map((f) => f.id)
        allCards = false
        cursor = -1
        filterField.text = ""
        placeTree.reset()
    }

    // A folder the filter finds: its label or path holds the words in
    // order, ranked label first, then a run of letters, then scattered.
    function rank(f, q) {
        const label = (f.label || "").toLowerCase()
        const path = (f.shownPath || "").toLowerCase()
        if (label.startsWith(q)) return 0
        if (label.includes(q)) return 1
        if (path.includes(q)) return 2
        const scattered = (s) => {
            let at = 0
            for (const c of s) {
                if (at < q.length && c === q[at])
                    at++
            }
            return at === q.length
        }
        if (scattered(label)) return 3
        return scattered(path) ? 4 : -1
    }
    readonly property string query: filterField.text.trim().toLowerCase()
    readonly property var cards: {
        const position = (id) => whereView.order.indexOf(id)
        // A folder added while the form is open comes first.
        return whereView.view.usableFolders.slice().sort((a, b) => position(a.id) - position(b.id))
    }
    readonly property var shownCards: {
        if (query.length > 0) {
            return cards.map((f) => ({ f: f, r: whereView.rank(f, whereView.query) }))
                .filter((x) => x.r >= 0).sort((a, b) => a.r - b.r).map((x) => x.f)
        }
        if (allCards)
            return cards
        const first = cards.slice(0, 6)
        const chosen = cards.find((f) => f.id === whereView.folder)
        return chosen && !first.includes(chosen) ? first.concat([chosen]) : first
    }
    readonly property int hiddenCards: query.length > 0 || allCards ? 0 : cards.length - shownCards.length
    onShownCardsChanged: cursor = Math.min(cursor, shownCards.length - 1)

    contentHeight: whereColumn.height + 32
    boundsBehavior: Flickable.StopAtBounds
    clip: true
    layer.enabled: GraphicsInfo.api === GraphicsInfo.Software
    Column {
        id: whereColumn
        x: 16
        y: 16
        width: whereView.width - (whereView.twoColumns ? 24 : 32)
        spacing: 8

        Field {
            id: filterField
            width: parent.width
            iconPath: Icons.search
            placeholder: qsTr("Find a folder")
            onTextChanged: whereView.cursor = text.trim().length > 0 && whereView.shownCards.length > 0 ? 0 : -1
            onAccepted: {
                const f = whereView.shownCards[Math.max(0, whereView.cursor)]
                if (f) {
                    whereView.folderChosen(f.id)
                    filterField.text = ""
                    Qt.callLater(() => whereView.taskRequested())
                }
            }
            Keys.onDownPressed: whereView.cursor = Math.min(whereView.cursor + 1, whereView.shownCards.length - 1)
            Keys.onUpPressed: whereView.cursor = Math.max(whereView.cursor - 1, whereView.query.length > 0 ? 0 : -1)
            Keys.onEscapePressed: (event) => {
                event.accepted = filterField.text.length > 0
                filterField.text = ""
            }
        }

        Repeater {
            model: whereView.shownCards
            delegate: AgentFolderCard {
                id: card
                required property var modelData
                required property int index
                width: whereColumn.width
                folder: modelData
                when: modelData.last ? whereView.view.ago(modelData.usedMs || 0) : ""
                selected: whereView.folder === modelData.id
                current: whereView.cursor === index
                onPicked: whereView.folderChosen(card.modelData.id)
            }
        }
        Txt {
            visible: whereView.query.length > 0 && whereView.shownCards.length === 0
            width: parent.width
            text: qsTr("No folder of yours matches. Browse below, or open the folder dialog.")
            role: "bodySmall"
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        TextAction {
            visible: whereView.hiddenCards > 0 || (whereView.allCards && whereView.query.length === 0 && whereView.cards.length > 6)
            iconPath: whereView.allCards ? Icons.chevronUp : Icons.chevronDown
            text: whereView.allCards ? qsTr("Show less") : qsTr("%n more folder(s)", "", whereView.hiddenCards)
            onClicked: whereView.allCards = !whereView.allCards
        }

        Txt {
            width: parent.width
            topPadding: 8
            text: (AppController.deviceName || "").trim().length > 0
                ? qsTr("All folders on %1").arg(AppController.deviceName)
                : qsTr("All folders on this PC")
            role: "label"
            muted: true
            maximumLineCount: 1
        }
        AgentPlaceTree {
            id: placeTree
            width: parent.width
            places: whereView.view.parse(Agents.places, ({}))
            flickable: whereView
            onUse: (place, folderId) => {
                if (folderId.length > 0)
                    whereView.folderChosen(folderId)
                else
                    Agents.addPlace(place)
            }
        }
        TextAction {
            iconPath: Icons.folder
            iconColor: Theme.tintAmber
            text: qsTr("Open the folder dialog…")
            onClicked: whereView.folderDialogRequested()
        }
        Txt {
            visible: whereView.folder.length > 0 && whereView.view.newPicker.added === whereView.folder
            width: parent.width
            text: qsTr("Agents can read, change and run things here; its own hooks run too.")
            role: "bodySmall"
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
    TouchpadGlide { view: whereView }
}
