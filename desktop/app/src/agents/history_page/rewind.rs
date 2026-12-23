// SPDX-License-Identifier: GPL-3.0-or-later
//! Rewind, edit from here, undo and fork.

use std::time::Duration;

use g7_agents::api::{
    self, ErrorCode, Origin, RewindApplyParams, RewindPreviewParams, ThreadForkParams, ThreadInfo,
};

use super::*;
use crate::{core_host, i18n::tr};

// ---- Rewind, edit from here, undo, fork ----

/// The text of the message that started turn `turn` of the open view.
fn prompt_of(open: &OpenView, turn: u32) -> String {
    open.entries
        .iter()
        .find(|e| {
            e.item.turn == Some(turn)
                && e.item.kind == api::ItemKind::User
                && e.item.via.is_none()
                && e.item.deny_of.is_none()
        })
        .map(|e| e.text().to_owned())
        .unwrap_or_default()
}

/// Opens the dialog that asks before rewinding to before turn `turn`.
pub fn rewind_open(turn: u32) {
    let seq = {
        let mut s = lock();
        let Some(open) = s.open.as_ref().filter(|o| o.kind == OpenKind::Thread) else { return };
        let info = open.turns.iter().find(|t| t.turn == turn);
        let files = info.is_some_and(|t| t.can_restore);
        let why = match info.map(|t| t.checkpoint) {
            _ if files => "",
            Some(api::Checkpoint::NotGit) => "not_git",
            _ => "no_restore_point",
        };
        let mut rewind =
            history::Rewind::new(open.id.clone(), turn, prompt_of(open, turn), files, why.to_owned());
        let seq = rewind.ask();
        s.rewind = Some(rewind);
        seq
    };
    changed();
    preview(seq, true);
}

/// Asks the host what the dialog's choice would do.
fn preview(seq: u64, first: bool) {
    if core_host::try_host().is_none() {
        return;
    }
    core_host::spawn(async move {
        let params = {
            let s = lock();
            let Some(rewind) = s.rewind.as_ref().filter(|r| r.seq == seq) else { return };
            let (conversation, files) = rewind.choice.parts();
            RewindPreviewParams {
                thread_id: rewind.thread_id.clone(),
                turn: rewind.turn,
                conversation,
                files,
                by: None,
            }
        };
        let plan = match connected_client().await {
            Some(client) => {
                client.rewind_preview(params).await.map_err(|e| request_error(&e, Request::Rewind))
            }
            None => Err(tr!("Agents", "Couldn't reach the agent host")),
        };
        if let Some(rewind) = lock().rewind.as_mut() {
            rewind.previewed(seq, plan, first);
        }
        changed();
    });
}

/// "both", "conversation" or "files".
pub fn rewind_choose(word: &str) {
    let Some(choice) = history::Choice::parse(word) else { return };
    let seq = lock().rewind.as_mut().and_then(|r| r.choose(choice));
    changed();
    if let Some(seq) = seq {
        preview(seq, false);
    }
}

/// "Also undo N changes made after <agent> finished".
pub fn rewind_later(on: bool) {
    if let Some(rewind) = lock().rewind.as_mut() {
        rewind.include_later = on;
    }
    changed();
}

/// The Rewind button gained or lost the keyboard.
pub fn rewind_focus(focused: bool) {
    if let Some(rewind) = lock().rewind.as_mut() {
        rewind.button_focused = focused;
    }
}

pub fn rewind_close() {
    let closed = lock().rewind.take().is_some();
    if closed {
        changed();
    }
}

/// Rewind, as the dialog shows it: `how` is "click", or "key" (Enter or
/// Space), which counts only on the Rewind button reached with Tab.
pub fn rewind_apply(how: &str) {
    let how = if how == "click" { history::Confirm::Click } else { history::Confirm::Key };
    let Some((token, include_later)) = lock().rewind.as_mut().and_then(|r| r.confirm(how)) else { return };
    changed();
    if core_host::try_host().is_none() {
        return;
    }
    core_host::spawn(async move {
        let Some(client) = connected_client().await else {
            if let Some(rewind) = lock().rewind.as_mut() {
                rewind.applying = false;
            }
            crate::bridge::app::show_message(tr!("Agents", "Couldn't reach the agent host"));
            changed();
            return;
        };
        let params = RewindApplyParams { token, include_later, refill: false, by: Origin::launcher() };
        match client.rewind_apply(params).await {
            Ok(result) => {
                bridge().remember(&result.thread);
                let left: Vec<(String, String)> =
                    result.left.iter().map(|l| (l.path.clone(), history::left_reason(&l.why))).collect();
                {
                    let mut s = lock();
                    s.rewind = None;
                    if let Some(open) = s.open.as_mut().filter(|o| o.is(OpenKind::Thread, &result.thread.id))
                    {
                        open.left = left;
                    }
                }
                rerender();
                lists_changed();
                changed();
            }
            Err(e) => {
                let again = matches!(e.code(), Some(ErrorCode::Conflict | ErrorCode::NotFound));
                let seq = {
                    let mut s = lock();
                    let Some(rewind) = s.rewind.as_mut() else { return };
                    rewind.applying = false;
                    if again {
                        // The files changed, or the plan lapsed: the lists are read again.
                        rewind.conflict = e.code() == Some(ErrorCode::Conflict);
                        Some(rewind.ask())
                    } else {
                        None
                    }
                };
                changed();
                match seq {
                    Some(seq) => preview(seq, false),
                    None => crate::bridge::app::show_message(request_error(&e, Request::Rewind)),
                }
            }
        }
    });
}

/// Edit from here: the conversation goes back to before turn `turn`, and
/// its message returns to the composer. Undo puts it all back.
pub fn edit_from_here(turn: u32) {
    let Some(thread_id) = ({
        let mut s = lock();
        s.open.as_mut().filter(|o| o.kind == OpenKind::Thread).map(|open| {
            open.composer.refill = true;
            open.left.clear();
            open.id.clone()
        })
    }) else {
        return;
    };
    page_request(
        Request::Rewind,
        move |client| async move {
            let params = RewindPreviewParams { thread_id, turn, conversation: true, files: false, by: None };
            let plan = client.rewind_preview(params).await?;
            let params = RewindApplyParams {
                token: plan.token,
                include_later: false,
                refill: true,
                by: Origin::launcher(),
            };
            client.rewind_apply(params).await
        },
        |result: api::RewindApplyResult| {
            bridge().remember(&result.thread);
            rerender();
            changed();
            lists_changed();
        },
    );
    // A refill that never comes doesn't keep taking the composer.
    if core_host::try_host().is_some() {
        core_host::spawn(async {
            tokio::time::sleep(Duration::from_secs(15)).await;
            if let Some(open) = lock().open.as_mut() {
                open.composer.refill = false;
            }
        });
    }
}

/// Undoes the open thread's last rewind; after Edit from here the composer
/// gives its message back too.
pub fn undo_rewind() {
    let Some((thread_id, editing)) = ({
        let s = lock();
        s.open
            .as_ref()
            .filter(|o| o.kind == OpenKind::Thread)
            .and_then(|o| Some((o.id.clone(), super::super::editing(o, s.threads.get(&o.id)?))))
    }) else {
        return;
    };
    page_request(
        Request::Rewind,
        move |client| async move { client.rewind_undo(thread_id, Origin::launcher()).await },
        move |info: ThreadInfo| {
            bridge().remember(&info);
            {
                let mut s = lock();
                if let Some(open) = s.open.as_mut().filter(|o| o.is(OpenKind::Thread, &info.id)) {
                    open.left.clear();
                    open.composer.refill = false;
                    if editing {
                        open.composer.put(String::new());
                    }
                }
            }
            rerender();
            changed();
            lists_changed();
        },
    );
}

/// A new thread from the open one, through turn `turn`; it opens.
pub fn fork_turn(turn: u32) {
    let Some(thread_id) = open_id(OpenKind::Thread) else { return };
    page_request(
        Request::Fork,
        move |client| async move {
            client.thread_fork(ThreadForkParams { thread_id, turn: Some(turn), by: Origin::launcher() }).await
        },
        |info: ThreadInfo| {
            bridge().remember(&info);
            lists_changed();
            open_thread(info.id);
        },
    );
}
