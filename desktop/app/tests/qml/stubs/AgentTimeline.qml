// SPDX-License-Identifier: GPL-3.0-or-later
pragma Singleton
import QtQuick

// Stands in for the Rust AgentTimeline in QML tests: one row of each kind,
// every role set, as the model gives them.
ListModel {
    // Around a batch of changes, as the model has them.
    signal rowsChanging()
    signal rowsSettled()

    function keyAt(row) {
        return row >= 0 && row < count ? get(row).key : ""
    }
    function rowOfKey(key) {
        for (let i = 0; i < count; ++i) {
            if (get(i).key === key)
                return i
        }
        return -1
    }
    // The model's own lookup: a row's item ("" past the ends).
    function itemIdAt(row) {
        return row >= 0 && row < count ? get(row).itemId : ""
    }

    // A row with the roles in `given` set and all the others empty
    // (Role::ALL in src/agents/rows.rs, with each one's empty value).
    function row(given) {
        const roles = {}
        for (const role of ["key", "kind", "view", "itemId", "text", "styled", "blockKind", "marker", "lang",
                            "phase", "table", "label", "status", "summary", "files", "diff", "detailKind",
                            "markKind", "by", "liveLabel", "from", "planPart", "via", "note", "why", "notice",
                            "actFork", "actRewind", "actEdit", "actRestore"])
            roles[role] = ""
        for (const role of ["turn", "depth", "level", "quote", "markerNumber", "count", "hidden", "adds", "dels",
                            "more", "edit", "edits", "lines", "images", "workedMs", "ms", "sinceMs", "whenMs"])
            roles[role] = 0
        for (const role of ["open", "last", "hasDetail", "hasOutput", "isOpen", "failed", "cut", "denyOf",
                            "streaming", "hasText", "truncated", "wrapped", "recorded", "undo", "loading"])
            roles[role] = false
        // A row's view is its kind, but for the blocks drawn in their own way.
        return Object.assign(roles, { view: given.kind }, given)
    }

    Component.onCompleted: append([
        { key: "i:u1", kind: "user", itemId: "u1", text: "Fix the flaky test", turn: 1, images: 1,
          actFork: "on", actRewind: "on", actEdit: "latest_only" },
        { key: "f:1", kind: "fold", turn: 1, hidden: 3, workedMs: 134000, isOpen: true },
        { key: "l:3", kind: "left_out", turn: 1, depth: 1, count: 212 },
        { key: "t:r1", kind: "thought", itemId: "r1", turn: 1, depth: 1, count: 2 },
        { key: "g:t1", kind: "group", itemId: "t1", turn: 1, depth: 1, count: 5, failed: true,
          summary: JSON.stringify({ first: { class: "command", count: 3 }, second: { class: "edit", count: 2 }, others: 0 }) },
        { key: "i:t9", kind: "tool", itemId: "t9", turn: 1, depth: 1, styled: "cargo&nbsp;test", status: "ok", ms: 4000,
          label: JSON.stringify({ class: "command", object: "cargo test", more: 0 }), hasDetail: true, isOpen: true },
        { key: "d:t9:c", kind: "detail", itemId: "t9", turn: 1, depth: 2, detailKind: "command", text: "cargo test" },
        { key: "d:t9:o", kind: "detail", itemId: "t9", turn: 1, depth: 2, detailKind: "output", text: "test result: ok", cut: true },
        { key: "m:t9", kind: "mark", itemId: "t9", turn: 1, depth: 1, markKind: "allowed", by: "Pixel 8 Pro" },
        { key: "b:m1:0", kind: "block", itemId: "m1", turn: 1, blockKind: "heading", level: 2, phase: "final",
          text: "Why it failed", styled: "Why it <b>failed</b>" },
        { key: "b:m1:1", kind: "block", itemId: "m1", turn: 1, blockKind: "item", marker: "bullet", phase: "final",
          text: "A link", styled: "A <a href=\"0\">link</a>" },
        { key: "b:m1:2", kind: "block", view: "code", itemId: "m1", turn: 1, blockKind: "code", lang: "rust", lines: 1,
          phase: "final", text: "fn main()", styled: "fn&nbsp;main()" },
        { key: "b:m1:3", kind: "block", view: "table", itemId: "m1", turn: 1, blockKind: "table", phase: "final",
          whenMs: 1795000000000, last: true, truncated: true, actFork: "on",
          table: JSON.stringify({ columns: 2, align: ["", "right"], more: 208, cells: [
              { styled: "Test", header: true }, { styled: "Runs", header: true },
              { styled: "a", header: false }, { styled: "50", header: false }] }) },
        { key: "c:1", kind: "changes", turn: 1, adds: 1, dels: 1,
          files: JSON.stringify([{ path: "src/a.rs", adds: 1, dels: 1, open: true }]) },
        { key: "d:t9:e0", kind: "detail", itemId: "t9", turn: 1, depth: 1, detailKind: "diff", adds: 1, dels: 1, edit: 1, edits: 2,
          diff: JSON.stringify({ files: [{ path: "src/a.rs", adds: 1, dels: 1, numbered: true, rows: [
              { k: "hunk", o: 0, n: 0, s: "@@&nbsp;-1&nbsp;+1&nbsp;@@" }, { k: "del", o: 1, n: 0, s: "a" },
              { k: "add", o: 0, n: 1, s: "<b>b</b>" }] }], adds: 1, dels: 1, more: false }) },
        { key: "i:n1", kind: "notice", itemId: "n1", turn: 2, text: "Your reply wasn't sent." },
        { key: "cn:2", kind: "changes_note", turn: 2, note: "missing", why: "busy" },
        { key: "i:p1", kind: "plan", itemId: "p1", turn: 3, status: "proposed", planPart: "head", count: 1, more: 4 },
        { key: "b:p1:0", kind: "block", itemId: "p1", turn: 3, blockKind: "paragraph", planPart: "body",
          text: "Hold the lock", styled: "Hold the lock" },
        { key: "pf:p1", kind: "plan_foot", itemId: "p1", turn: 3, status: "proposed", planPart: "foot", more: 4 },
        { key: "i:q1", kind: "question", itemId: "q1", turn: 3, status: "answered", count: 1, by: "Pixel 8 Pro", hasText: true },
        { key: "i:n2", kind: "notice", itemId: "n2", turn: 4, notice: "rewound", undo: true },
        { key: "left:n2", kind: "left", itemId: "n2", turn: 4, count: 1,
          files: JSON.stringify([{ path: "src/b.rs", why: "Changed since" }]) },
        { key: "live", kind: "live", turn: 5, liveLabel: "thinking", text: "Checking the lock", sinceMs: 1 }
    ].map(row))
}
