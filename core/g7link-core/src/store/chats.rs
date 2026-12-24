// SPDX-License-Identifier: MPL-2.0
//! Conversations from chat notifications: threads, their messages and how long they stay.

use g7link_protocol::{
    DeviceId,
    chat_identity::{conversation_key, is_conversation_id, strip_count},
    messages::Notification,
};
use rusqlite::{Connection, OptionalExtension, params};

use super::Store;
use crate::Result;

/// How long a chat whose notification left the phone, and that isn't kept,
/// stays stored (unlisted): long enough for a notification listener that
/// rebinds (an empty snapshot, then a full one) to bring it back whole.
pub const CHAT_RETIRED_GRACE_SECS: i64 = 86_400;
/// How long a kept chat whose notification left the phone stays with nothing new.
pub const CHAT_KEPT_IDLE_SECS: i64 = 30 * 86_400;
/// Maximum persisted notification-backed chat threads per paired phone.
pub const MAX_CHAT_THREADS_PER_PEER: usize = 200;
/// Maximum persisted messages per notification-backed chat thread.
pub const MAX_CHAT_MESSAGES_PER_THREAD: usize = 200;

/// The schema version that keys chats by conversation and gives them a lifetime.
pub(super) const CHAT_IDENTITY_VERSION: usize = 11;

/// The thread ID of an app's conversation: `chat:<app>:` and its
/// [`conversation_key`] (`i:<id>`, or `t:<title without its count, lowercased>`).
pub fn chat_thread_id(app: &str, conversation_id: Option<&str>, title: &str) -> String {
    format!("chat:{}:{}", app.trim(), conversation_key(conversation_id, title))
}

/// A persisted conversation from a messaging app notification (`MessagingStyle`).
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChatThreadRecord {
    pub peer: DeviceId,
    pub thread_id: String,
    pub app: String,
    pub app_name: String,
    pub notification_key: String,
    pub reply_action_id: Option<String>,
    pub title: String,
    pub is_group: bool,
    pub snippet: String,
    pub last_sender: Option<String>,
    pub updated_ms: i64,
    pub unread: u32,
    /// Its notification is on the phone now ("live"). Always `retired_ms.is_none()`.
    pub active: bool,
    pub avatar: Option<Vec<u8>>,
    pub app_icon: Option<Vec<u8>>,
    /// Replied to from this PC, or pinned: listed after its notification
    /// leaves the phone, until [`CHAT_KEPT_IDLE_SECS`] pass with nothing new.
    pub kept: bool,
    /// When its notification left the phone, Unix ms on this PC's clock;
    /// `None` while live.
    pub retired_ms: Option<i64>,
}

/// Never prints conversation titles, snippets, or sender names (protocol v1 §11).
/// The thread ID holds a title or a conversation ID, so it isn't printed either.
impl std::fmt::Debug for ChatThreadRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatThreadRecord")
            .field("peer", &self.peer)
            .field("app", &self.app)
            .field("is_group", &self.is_group)
            .field("updated_ms", &self.updated_ms)
            .field("unread", &self.unread)
            .field("active", &self.active)
            .field("kept", &self.kept)
            .field("retired_ms", &self.retired_ms)
            .finish_non_exhaustive()
    }
}

impl ChatThreadRecord {
    /// Whether this conversation's latest notification is still active and has
    /// an inline reply action.
    pub fn can_reply(&self) -> bool {
        self.active && self.reply_action_id.is_some()
    }
}

/// One persisted message inside a [`ChatThreadRecord`].
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChatMessageRecord {
    pub id: i64,
    pub peer: DeviceId,
    pub thread_id: String,
    pub sender: Option<String>,
    pub text: String,
    pub time_ms: i64,
    pub self_sent: bool,
    pub avatar: Option<Vec<u8>>,
}

/// Never prints message text or sender names (protocol v0 §11).
impl std::fmt::Debug for ChatMessageRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatMessageRecord")
            .field("id", &self.id)
            .field("peer", &self.peer)
            .field("thread_id", &self.thread_id)
            .field("time_ms", &self.time_ms)
            .field("self_sent", &self.self_sent)
            .finish_non_exhaustive()
    }
}

impl Store {
    // ---- Unified conversations (`MessagingStyle` notifications) ----

    /// Stores a chat notification's conversation (`None` when it has none):
    /// the thread it belongs to, now live, and the messages it hasn't seen.
    /// Returns the thread's ID.
    pub fn upsert_chat_notification(
        &self,
        peer: &DeviceId,
        n: &Notification,
        app_icon: Option<&[u8]>,
        is_snapshot: bool,
    ) -> Result<Option<String>> {
        let peer_str = peer.to_string();
        let now_ms = crate::now_unix_ms();
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let thread_id = upsert_chat_conn(&tx, &peer_str, n, app_icon, is_snapshot)?;
            if let Some(tid) = &thread_id {
                prune_chat_messages_conn(&tx, &peer_str, tid)?;
                prune_chat_conn(&tx, &peer_str, now_ms)?;
            }
            tx.commit()?;
            Ok(thread_id)
        })
    }

    /// A phone's `notify.snapshot`, in one transaction: stores each item's
    /// conversation, then, unless the phone said it left some out, retires
    /// every live chat whose notification isn't in it (with a conversation or
    /// not), then prunes.
    pub fn apply_chat_snapshot(
        &self,
        peer: &DeviceId,
        items: &[(&Notification, Option<&[u8]>)],
        truncated: bool,
    ) -> Result<ChatSnapshotChanges> {
        let peer_str = peer.to_string();
        let now_ms = crate::now_unix_ms();
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let mut changes = ChatSnapshotChanges::default();
            for (n, icon) in items {
                if let Some(tid) = upsert_chat_conn(&tx, &peer_str, n, *icon, true)? {
                    prune_chat_messages_conn(&tx, &peer_str, &tid)?;
                    changes.stored.push(tid);
                }
            }
            if !truncated {
                let present: std::collections::HashSet<&str> =
                    items.iter().map(|(n, _)| n.key.as_str()).collect();
                let live: Vec<(String, String)> = {
                    let mut stmt = tx.prepare_cached(
                        "SELECT thread_id, notification_key FROM chat_threads
                         WHERE peer = ?1 AND active = 1 ORDER BY thread_id",
                    )?;
                    stmt.query_map([&peer_str], |r| Ok((r.get(0)?, r.get(1)?)))?
                        .collect::<rusqlite::Result<Vec<_>>>()?
                };
                for (tid, key) in live {
                    if !present.contains(key.as_str()) {
                        tx.execute(
                            "UPDATE chat_threads SET active = 0, unread = 0, retired_ms = ?3
                             WHERE peer = ?1 AND thread_id = ?2",
                            params![peer_str, tid, now_ms],
                        )?;
                        changes.retired.push(tid);
                    }
                }
            }
            prune_chat_conn(&tx, &peer_str, now_ms)?;
            tx.commit()?;
            Ok(changes)
        })
    }

    /// Stores a reply sent from this PC, which keeps the chat.
    pub fn append_chat_reply(
        &self,
        peer: &DeviceId,
        thread_id: &str,
        text: &str,
        time_ms: i64,
    ) -> Result<bool> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(false);
        }
        let peer_str = peer.to_string();
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let exists_thread: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM chat_threads WHERE peer = ?1 AND thread_id = ?2",
                    params![peer_str, thread_id],
                    |r| r.get(0),
                )
                .optional()?;
            if exists_thread.is_none() {
                return Ok(false);
            }
            let dup: Option<i64> = tx
                .query_row(
                    "SELECT id FROM chat_messages
                     WHERE peer = ?1 AND thread_id = ?2 AND self_sent = 1
                       AND text = ?3 AND ABS(time_ms - ?4) <= 2000
                     LIMIT 1",
                    params![peer_str, thread_id, trimmed, time_ms],
                    |r| r.get(0),
                )
                .optional()?;
            if dup.is_none() {
                tx.execute(
                    "INSERT INTO chat_messages (peer, thread_id, sender, text, time_ms, self_sent, avatar)
                     VALUES (?1, ?2, NULL, ?3, ?4, 1, NULL)",
                    params![peer_str, thread_id, trimmed, time_ms],
                )?;
            }
            let snippet = format!("You: {trimmed}");
            tx.execute(
                "UPDATE chat_threads
                 SET snippet = ?3,
                     last_sender = NULL,
                     updated_ms = MAX(updated_ms, ?4),
                     unread = 0,
                     kept = 1
                 WHERE peer = ?1 AND thread_id = ?2",
                params![peer_str, thread_id, snippet, time_ms],
            )?;
            prune_chat_messages_conn(&tx, &peer_str, thread_id)?;
            tx.commit()?;
            Ok(true)
        })
    }

    pub fn append_chat_reply_by_key(
        &self,
        peer: &DeviceId,
        notification_key: &str,
        text: &str,
        time_ms: i64,
    ) -> Result<Option<String>> {
        let peer_str = peer.to_string();
        let thread_id: Option<String> = self.with(|c| {
            c.query_row(
                "SELECT thread_id FROM chat_threads
                 WHERE peer = ?1 AND notification_key = ?2
                 ORDER BY active DESC, updated_ms DESC LIMIT 1",
                params![peer_str, notification_key],
                |r| r.get(0),
            )
            .optional()
        })?;
        let Some(tid) = thread_id else {
            return Ok(None);
        };
        if self.append_chat_reply(peer, &tid, text, time_ms)? { Ok(Some(tid)) } else { Ok(None) }
    }

    /// The phone's notification `notification_key` left: retires every live
    /// thread it belonged to, then prunes. Returns the threads it retired.
    pub fn mark_chat_notification_removed(
        &self,
        peer: &DeviceId,
        notification_key: &str,
    ) -> Result<Vec<String>> {
        let peer_str = peer.to_string();
        let now_ms = crate::now_unix_ms();
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let retired: Vec<String> = {
                let mut stmt = tx.prepare_cached(
                    "SELECT thread_id FROM chat_threads
                     WHERE peer = ?1 AND notification_key = ?2 AND active = 1
                     ORDER BY thread_id",
                )?;
                stmt.query_map(params![peer_str, notification_key], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            tx.execute(
                "UPDATE chat_threads SET active = 0, unread = 0, retired_ms = ?3
                 WHERE peer = ?1 AND notification_key = ?2 AND active = 1",
                params![peer_str, notification_key, now_ms],
            )?;
            prune_chat_conn(&tx, &peer_str, now_ms)?;
            tx.commit()?;
            Ok(retired)
        })
    }

    /// The threads the Messages list shows, newest first: live ones, and
    /// kept ones whose notification left the phone.
    pub fn chat_threads(&self, peer: &DeviceId) -> Result<Vec<ChatThreadRecord>> {
        let peer_str = peer.to_string();
        let peer_id = *peer;
        self.with(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "{SELECT_CHAT_THREADS} WHERE peer = ?1 AND (active = 1 OR kept != 0)
                 ORDER BY updated_ms DESC, thread_id ASC"
            ))?;
            stmt.query_map([&peer_str], |r| row_to_chat_thread(&peer_id, r))?.collect()
        })
    }

    /// Any stored thread, listed or not (a cleared chat still open on the PC).
    pub fn chat_thread(&self, peer: &DeviceId, thread_id: &str) -> Result<Option<ChatThreadRecord>> {
        let peer_str = peer.to_string();
        let peer_id = *peer;
        self.with(|c| {
            c.query_row(
                &format!("{SELECT_CHAT_THREADS} WHERE peer = ?1 AND thread_id = ?2"),
                params![peer_str, thread_id],
                |r| row_to_chat_thread(&peer_id, r),
            )
            .optional()
        })
    }

    pub fn chat_messages(
        &self,
        peer: &DeviceId,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<ChatMessageRecord>> {
        let peer_str = peer.to_string();
        let peer_id = *peer;
        let capped = limit.clamp(1, MAX_CHAT_MESSAGES_PER_THREAD) as i64;
        self.with(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, thread_id, sender, text, time_ms, self_sent, avatar
                 FROM chat_messages
                 WHERE peer = ?1 AND thread_id = ?2
                 ORDER BY time_ms DESC, id DESC
                 LIMIT ?3",
            )?;
            stmt.query_map(params![peer_str, thread_id, capped], |r| row_to_chat_message(&peer_id, r))?
                .collect()
        })
    }

    pub fn mark_chat_thread_read(&self, peer: &DeviceId, thread_id: &str) -> Result<bool> {
        let peer_str = peer.to_string();
        self.with(|c| {
            c.execute(
                "UPDATE chat_threads SET unread = 0 WHERE peer = ?1 AND thread_id = ?2 AND unread != 0",
                params![peer_str, thread_id],
            )
            .map(|n| n > 0)
        })
    }

    pub fn delete_chat_thread(&self, peer: &DeviceId, thread_id: &str) -> Result<bool> {
        let peer_str = peer.to_string();
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute(
                "DELETE FROM chat_messages WHERE peer = ?1 AND thread_id = ?2",
                params![peer_str, thread_id],
            )?;
            let removed = tx.execute(
                "DELETE FROM chat_threads WHERE peer = ?1 AND thread_id = ?2",
                params![peer_str, thread_id],
            )? > 0;
            tx.commit()?;
            Ok(removed)
        })
    }

    /// Removes a thread and its messages, returning what it was.
    pub fn take_chat_thread(&self, peer: &DeviceId, thread_id: &str) -> Result<Option<ChatThreadRecord>> {
        let peer_str = peer.to_string();
        let peer_id = *peer;
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let thread = tx
                .query_row(
                    &format!("{SELECT_CHAT_THREADS} WHERE peer = ?1 AND thread_id = ?2"),
                    params![peer_str, thread_id],
                    |r| row_to_chat_thread(&peer_id, r),
                )
                .optional()?;
            if thread.is_some() {
                tx.execute(
                    "DELETE FROM chat_messages WHERE peer = ?1 AND thread_id = ?2",
                    params![peer_str, thread_id],
                )?;
                tx.execute(
                    "DELETE FROM chat_threads WHERE peer = ?1 AND thread_id = ?2",
                    params![peer_str, thread_id],
                )?;
            }
            tx.commit()?;
            Ok(thread)
        })
    }

    /// Pins (`kept`) or unpins a thread. True when it changed. An unpinned
    /// chat whose notification left the phone goes at the next prune.
    pub fn set_chat_kept(&self, peer: &DeviceId, thread_id: &str, kept: bool) -> Result<bool> {
        let peer_str = peer.to_string();
        self.with(|c| {
            c.execute(
                "UPDATE chat_threads SET kept = ?3 WHERE peer = ?1 AND thread_id = ?2 AND kept != ?3",
                params![peer_str, thread_id, i64::from(kept)],
            )
            .map(|n| n > 0)
        })
    }

    /// Applies the chat lifetimes to every device's threads (at startup).
    pub fn prune_chats(&self) -> Result<()> {
        let now_ms = crate::now_unix_ms();
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let peers: Vec<String> = {
                let mut stmt =
                    tx.prepare("SELECT peer FROM chat_threads UNION SELECT peer FROM chat_messages")?;
                stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?
            };
            for peer in &peers {
                prune_chat_conn(&tx, peer, now_ms)?;
            }
            tx.commit()
        })
    }

    pub fn clear_chat_threads(&self) -> Result<usize> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute("DELETE FROM chat_messages", [])?;
            let removed = tx.execute("DELETE FROM chat_threads", [])?;
            tx.commit()?;
            Ok(removed)
        })
    }

    pub fn chat_cache_counts(&self) -> Result<(u32, u32)> {
        self.with(|c| {
            let threads: i64 = c.query_row("SELECT COUNT(*) FROM chat_threads", [], |r| r.get(0))?;
            let msgs: i64 = c.query_row("SELECT COUNT(*) FROM chat_messages", [], |r| r.get(0))?;
            Ok((
                u32::try_from(threads.max(0)).unwrap_or(u32::MAX),
                u32::try_from(msgs.max(0)).unwrap_or(u32::MAX),
            ))
        })
    }
}

pub(super) const SELECT_CHAT_THREADS: &str = "SELECT thread_id, app, app_name, notification_key, reply_action_id, \
     title, is_group, snippet, last_sender, updated_ms, unread, active, avatar, app_icon, kept, retired_ms \
     FROM chat_threads";

/// What a snapshot changed: the threads it stored, and the live ones it retired.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ChatSnapshotChanges {
    pub stored: Vec<String>,
    pub retired: Vec<String>,
}

/// Stores `n`'s conversation in the thread it belongs to (contract §1.2) and
/// makes that thread live; `kept` is left as it is. Neither prunes nor commits.
fn upsert_chat_conn(
    c: &Connection,
    peer_str: &str,
    n: &Notification,
    app_icon: Option<&[u8]>,
    is_snapshot: bool,
) -> rusqlite::Result<Option<String>> {
    let Some(conv) = &n.conversation else {
        return Ok(None);
    };
    let title = strip_count(&conv.title);
    if title.is_empty() {
        return Ok(None);
    }
    let Some(latest) = conv.messages.last() else {
        return Ok(None);
    };
    let conv_id = conv.id.as_deref().filter(|id| is_conversation_id(id));
    let title_thread_id = chat_thread_id(&n.app, None, title);
    let thread_id = match conv_id {
        Some(id) => {
            let thread_id = chat_thread_id(&n.app, Some(id), title);
            adopt_conversation_id(c, peer_str, &title_thread_id, &thread_id, id)?;
            thread_id
        }
        None => title_thread_id,
    };
    let reply_action_id = n.actions.iter().find(|a| a.reply).map(|a| a.id.clone());
    let snippet = latest.text.clone();
    let last_sender = if latest.self_sent { None } else { latest.sender.clone() };
    let updated_ms = conv.messages.iter().map(|m| m.time).max().unwrap_or(n.when).max(n.when);
    let icon_bytes = app_icon.or(n.icon.as_deref());

    let existing: Vec<(String, String, bool)> = {
        let mut stmt = c.prepare_cached(
            "SELECT IFNULL(sender, ''), text, self_sent
             FROM (
                 SELECT id, sender, text, time_ms, self_sent
                 FROM chat_messages
                 WHERE peer = ?1 AND thread_id = ?2
                 ORDER BY time_ms DESC, id DESC
                 LIMIT 50
             )
             ORDER BY time_ms ASC, id ASC",
        )?;
        stmt.query_map(params![peer_str, thread_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)? != 0))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };

    let incoming_keys: Vec<(String, String, bool)> = conv
        .messages
        .iter()
        .map(|m| (m.sender.clone().unwrap_or_default(), m.text.clone(), m.self_sent))
        .collect();

    let mut matched_prefix = 0usize;
    for p in (1..=incoming_keys.len().min(existing.len())).rev() {
        let prefix = &incoming_keys[..p];
        if existing.windows(p).any(|w| w == prefix) {
            matched_prefix = p;
            break;
        }
    }

    // Only messages inserted now count towards `unread`: a re-post of what's
    // stored, or a thread moved to its ID, adds nothing.
    let mut new_incoming_count = 0i64;
    for msg in conv.messages.iter().skip(matched_prefix) {
        let exists: Option<i64> = c
            .query_row(
                "SELECT id FROM chat_messages
                 WHERE peer = ?1 AND thread_id = ?2
                   AND IFNULL(sender, '') = IFNULL(?3, '')
                   AND text = ?4
                   AND self_sent = ?5
                   AND (time_ms = ?6 OR (self_sent != 0 AND ABS(time_ms - ?6) <= 5000))
                 LIMIT 1",
                params![peer_str, thread_id, msg.sender, msg.text, i64::from(msg.self_sent), msg.time],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            c.execute(
                "INSERT INTO chat_messages (peer, thread_id, sender, text, time_ms, self_sent, avatar)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    peer_str,
                    thread_id,
                    msg.sender,
                    msg.text,
                    msg.time,
                    i64::from(msg.self_sent),
                    msg.avatar,
                ],
            )?;
            if !msg.self_sent {
                new_incoming_count += 1;
            }
        }
    }

    let snapshot_unread = new_incoming_count.min(conv.messages.len() as i64);
    let initial_unread = if is_snapshot { snapshot_unread } else { new_incoming_count };
    c.execute(
        "INSERT INTO chat_threads (
            peer, thread_id, app, app_name, notification_key, reply_action_id,
            title, is_group, snippet, last_sender, updated_ms, unread, active, avatar, app_icon,
            conv_id, retired_ms
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 1, ?13, ?14, ?18, NULL)
         ON CONFLICT(peer, thread_id) DO UPDATE SET
            app = excluded.app,
            app_name = excluded.app_name,
            notification_key = CASE WHEN excluded.updated_ms >= chat_threads.updated_ms
                THEN excluded.notification_key ELSE chat_threads.notification_key END,
            reply_action_id = CASE WHEN excluded.updated_ms >= chat_threads.updated_ms
                THEN excluded.reply_action_id ELSE chat_threads.reply_action_id END,
            -- A renamed group stays one thread, under its newest name.
            title = CASE WHEN excluded.updated_ms >= chat_threads.updated_ms
                THEN excluded.title ELSE chat_threads.title END,
            is_group = excluded.is_group,
            -- An older notification (a replay after reconnecting) doesn't
            -- replace what the newest one said.
            snippet = CASE WHEN excluded.updated_ms >= chat_threads.updated_ms
                THEN excluded.snippet ELSE chat_threads.snippet END,
            last_sender = CASE WHEN excluded.updated_ms >= chat_threads.updated_ms
                THEN excluded.last_sender ELSE chat_threads.last_sender END,
            updated_ms = MAX(chat_threads.updated_ms, excluded.updated_ms),
            unread = CASE
                WHEN ?15 != 0 THEN CASE
                    WHEN ?16 > 0 THEN ?16
                    ELSE chat_threads.unread
                END
                ELSE chat_threads.unread + ?17
            END,
            active = 1,
            retired_ms = NULL,
            conv_id = COALESCE(excluded.conv_id, chat_threads.conv_id),
            avatar = COALESCE(excluded.avatar, chat_threads.avatar),
            app_icon = COALESCE(excluded.app_icon, chat_threads.app_icon)",
        params![
            peer_str,
            thread_id,
            n.app,
            n.app_name,
            n.key,
            reply_action_id,
            title,
            i64::from(conv.group),
            snippet,
            last_sender,
            updated_ms,
            initial_unread,
            conv.avatar,
            icon_bytes,
            i64::from(is_snapshot),
            snapshot_unread,
            new_incoming_count,
            conv_id,
        ],
    )?;
    Ok(Some(thread_id))
}

/// Moves a thread first seen by its title (or kept apart by the v11 merge)
/// to its conversation's ID, with its messages and `kept`, the first time a
/// notification brings that ID and no thread has it yet.
fn adopt_conversation_id(
    c: &Connection,
    peer_str: &str,
    title_thread_id: &str,
    id_thread_id: &str,
    conv_id: &str,
) -> rusqlite::Result<()> {
    let has_id_thread: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM chat_threads WHERE peer = ?1 AND thread_id = ?2)",
        params![peer_str, id_thread_id],
        |r| r.get(0),
    )?;
    if has_id_thread {
        return Ok(());
    }
    let moved = c.execute(
        "UPDATE chat_threads SET thread_id = ?3, conv_id = ?4
         WHERE peer = ?1 AND thread_id = ?2 AND conv_id IS NULL",
        params![peer_str, title_thread_id, id_thread_id, conv_id],
    )?;
    if moved > 0 {
        c.execute(
            "UPDATE chat_messages SET thread_id = ?3 WHERE peer = ?1 AND thread_id = ?2",
            params![peer_str, title_thread_id, id_thread_id],
        )?;
    }
    Ok(())
}

fn prune_chat_messages_conn(c: &Connection, peer_str: &str, thread_id: &str) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM chat_messages
         WHERE peer = ?1 AND thread_id = ?2
           AND id NOT IN (
               SELECT id FROM chat_messages
               WHERE peer = ?1 AND thread_id = ?2
               ORDER BY time_ms DESC, id DESC
               LIMIT ?3
           )",
        params![peer_str, thread_id, MAX_CHAT_MESSAGES_PER_THREAD as i64],
    )?;
    Ok(())
}

/// Applies the chat lifetimes to `peer`'s threads, on this PC's clock: a
/// retired chat that isn't kept goes [`CHAT_RETIRED_GRACE_SECS`] after it
/// retired, a retired kept one [`CHAT_KEPT_IDLE_SECS`] after its latest
/// message or retirement, and a live one never by age. Then the thread cap,
/// and the messages of every thread that's gone.
fn prune_chat_conn(c: &Connection, peer_str: &str, now_ms: i64) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM chat_threads
         WHERE peer = ?1 AND active = 0 AND retired_ms IS NOT NULL
           AND ((kept = 0 AND ?2 - retired_ms > ?3)
             OR (kept != 0 AND ?2 - MAX(updated_ms, retired_ms) > ?4))",
        params![peer_str, now_ms, CHAT_RETIRED_GRACE_SECS * 1000, CHAT_KEPT_IDLE_SECS * 1000],
    )?;
    c.execute(
        "DELETE FROM chat_threads
         WHERE peer = ?1
           AND thread_id NOT IN (
               SELECT thread_id FROM chat_threads
               WHERE peer = ?1
               ORDER BY updated_ms DESC, thread_id ASC
               LIMIT ?2
           )",
        params![peer_str, MAX_CHAT_THREADS_PER_PEER as i64],
    )?;
    c.execute(
        "DELETE FROM chat_messages
         WHERE peer = ?1
           AND thread_id NOT IN (
               SELECT thread_id FROM chat_threads WHERE peer = ?1
           )",
        [peer_str],
    )?;
    Ok(())
}

pub(super) fn row_to_chat_thread(
    peer: &DeviceId,
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<ChatThreadRecord> {
    let is_group: i64 = row.get(6)?;
    let unread: i64 = row.get(10)?;
    let active: i64 = row.get(11)?;
    Ok(ChatThreadRecord {
        peer: *peer,
        thread_id: row.get(0)?,
        app: row.get(1)?,
        app_name: row.get(2)?,
        notification_key: row.get(3)?,
        reply_action_id: row.get(4)?,
        title: row.get(5)?,
        is_group: is_group != 0,
        snippet: row.get(7)?,
        last_sender: row.get(8)?,
        updated_ms: row.get(9)?,
        unread: u32::try_from(unread.max(0)).unwrap_or(0),
        active: active != 0,
        avatar: row.get(12)?,
        app_icon: row.get(13)?,
        kept: row.get::<_, i64>(14)? != 0,
        retired_ms: row.get(15)?,
    })
}

fn row_to_chat_message(peer: &DeviceId, row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatMessageRecord> {
    let self_sent: i64 = row.get(5)?;
    Ok(ChatMessageRecord {
        id: row.get(0)?,
        peer: *peer,
        thread_id: row.get(1)?,
        sender: row.get(2)?,
        text: row.get(3)?,
        time_ms: row.get(4)?,
        self_sent: self_sent != 0,
        avatar: row.get(6)?,
    })
}
