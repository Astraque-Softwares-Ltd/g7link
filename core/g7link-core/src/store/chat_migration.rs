// SPDX-License-Identifier: MPL-2.0
//! Moving stored conversations to one row per conversation (schema v11).

use g7link_protocol::chat_identity::{conversation_key, strip_count};
use rusqlite::{Connection, params};

use super::chats::chat_thread_id;

/// Why v11 left the chat rows as they were.
#[derive(Debug)]
enum MergeFailure {
    /// The merge would lose a message, or two conversations would share a thread.
    Check {
        expected: usize,
        found: usize,
    },
    Sql(rusqlite::Error),
}

impl From<rusqlite::Error> for MergeFailure {
    fn from(e: rusqlite::Error) -> Self {
        MergeFailure::Sql(e)
    }
}

/// The v11 step after its SQL: one row per conversation ([`merge_chat_rows`]),
/// then every chat retired with nothing unread, so the first snapshot brings
/// back the ones that are on the phone. If the merge can't be made safely it's
/// undone, and only the retiring happens. Touches `chat_threads` and
/// `chat_messages` only, and sends nothing.
pub(super) fn migrate_chat_rows(tx: &mut rusqlite::Transaction<'_>, now_ms: i64) -> rusqlite::Result<()> {
    let mut merge = tx.savepoint()?;
    match merge_chat_rows(&merge, now_ms) {
        Ok(()) => merge.commit()?,
        Err(failure) => {
            merge.rollback()?;
            merge.finish()?;
            match failure {
                MergeFailure::Check { expected, found } => {
                    tracing::warn!(expected, found, "conversations left unmerged: the check failed");
                }
                MergeFailure::Sql(e) => tracing::warn!(error = %e, "conversations left unmerged"),
            }
        }
    }
    tx.execute("UPDATE chat_threads SET unread = 0, active = 0, retired_ms = ?1", [now_ms])?;
    Ok(())
}

/// Merges the chat rows of one conversation into one, keyed by its title
/// without the count (`chat:<app>:t:<title>`), with every distinct message
/// once. Fails, having written what it wrote, when two conversations would
/// share a thread or the messages after it aren't exactly the distinct ones
/// before.
fn merge_chat_rows(c: &Connection, now_ms: i64) -> std::result::Result<(), MergeFailure> {
    struct Row {
        peer: String,
        thread_id: String,
        app: String,
        app_name: String,
        notification_key: String,
        reply_action_id: Option<String>,
        title: String,
        is_group: i64,
        snippet: String,
        last_sender: Option<String>,
        updated_ms: i64,
        avatar: Option<Vec<u8>>,
        app_icon: Option<Vec<u8>>,
    }
    let rows: Vec<Row> = {
        let mut stmt = c.prepare(
            "SELECT peer, thread_id, app, app_name, notification_key, reply_action_id, title, is_group,
                    snippet, last_sender, updated_ms, avatar, app_icon
             FROM chat_threads ORDER BY peer, thread_id",
        )?;
        stmt.query_map([], |r| {
            Ok(Row {
                peer: r.get(0)?,
                thread_id: r.get(1)?,
                app: r.get(2)?,
                app_name: r.get(3)?,
                notification_key: r.get(4)?,
                reply_action_id: r.get(5)?,
                title: r.get(6)?,
                is_group: r.get(7)?,
                snippet: r.get(8)?,
                last_sender: r.get(9)?,
                updated_ms: r.get(10)?,
                avatar: r.get(11)?,
                app_icon: r.get(12)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    if rows.is_empty() {
        return Ok(());
    }

    // 1. One group per (peer, app, title without its count, lowercased).
    let mut groups: std::collections::BTreeMap<(String, String, String), Vec<usize>> = Default::default();
    for (i, row) in rows.iter().enumerate() {
        let key = (row.peer.clone(), row.app.trim().to_owned(), conversation_key(None, &row.title));
        groups.entry(key).or_default().push(i);
    }
    let groups: Vec<(String, Vec<usize>)> = groups
        .into_values()
        .map(|members| {
            let first = &rows[members[0]];
            (chat_thread_id(&first.app, None, &first.title), members)
        })
        .collect();
    // 2. Each group its own thread.
    let distinct_ids: std::collections::HashSet<(&str, &str)> =
        groups.iter().map(|(tid, members)| (rows[members[0]].peer.as_str(), tid.as_str())).collect();
    if distinct_ids.len() != groups.len() {
        return Err(MergeFailure::Check { expected: groups.len(), found: distinct_ids.len() });
    }

    let in_list = |n: usize| vec!["?"; n].join(", ");
    let count = |sql: &str, args: Vec<&dyn rusqlite::ToSql>| -> rusqlite::Result<usize> {
        let n: i64 = c.query_row(sql, args.as_slice(), |r| r.get(0))?;
        Ok(usize::try_from(n).unwrap_or(usize::MAX))
    };

    // The distinct messages, as they'll be keyed after the merge, and whether
    // each group holds one sent from the phone's side.
    let mut expected = count(
        "SELECT COUNT(*) FROM (
             SELECT DISTINCT peer, thread_id, IFNULL(sender, ''), text, time_ms, self_sent
             FROM chat_messages m
             WHERE NOT EXISTS (
                 SELECT 1 FROM chat_threads t WHERE t.peer = m.peer AND t.thread_id = m.thread_id
             )
         )",
        Vec::new(),
    )?;
    let mut kept = Vec::with_capacity(groups.len());
    for (_, members) in &groups {
        let peer = &rows[members[0]].peer;
        let mut args: Vec<&dyn rusqlite::ToSql> = vec![peer as &dyn rusqlite::ToSql];
        args.extend(members.iter().map(|&i| &rows[i].thread_id as &dyn rusqlite::ToSql));
        let olds = in_list(members.len());
        expected += count(
            &format!(
                "SELECT COUNT(*) FROM (
                     SELECT DISTINCT IFNULL(sender, ''), text, time_ms, self_sent FROM chat_messages
                     WHERE peer = ?1 AND thread_id IN ({olds})
                 )"
            ),
            args.clone(),
        )?;
        // 5. Kept when it holds a message sent from the phone's side: v10 can't
        // tell a reply from this PC from one sent on the phone.
        kept.push(
            count(
                &format!(
                    "SELECT EXISTS(SELECT 1 FROM chat_messages
                                   WHERE peer = ?1 AND thread_id IN ({olds}) AND self_sent != 0)"
                ),
                args,
            )? > 0,
        );
    }

    // 4. Every message of a group to its new thread, through a name no thread
    // has, so that no group's new ID catches another's messages on the way.
    for (g, (_, members)) in groups.iter().enumerate() {
        for &i in members {
            c.execute(
                "UPDATE chat_messages SET thread_id = ?3 WHERE peer = ?1 AND thread_id = ?2",
                params![rows[i].peer, rows[i].thread_id, format!("\u{1}v11:{g}")],
            )?;
        }
    }
    c.execute("DELETE FROM chat_threads", [])?;
    // 3. The survivor: the newest row's header, the newest avatar and icon.
    for (g, (thread_id, members)) in groups.iter().enumerate() {
        let mut by_age: Vec<&Row> = members.iter().map(|&i| &rows[i]).collect();
        by_age.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms).then_with(|| b.thread_id.cmp(&a.thread_id)));
        let newest = by_age[0];
        let avatar = by_age.iter().find_map(|r| r.avatar.as_ref());
        let app_icon = by_age.iter().find_map(|r| r.app_icon.as_ref());
        c.execute(
            "INSERT INTO chat_threads (
                peer, thread_id, app, app_name, notification_key, reply_action_id, title, is_group,
                snippet, last_sender, updated_ms, unread, active, avatar, app_icon, conv_id, kept, retired_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, 0, ?12, ?13, NULL, ?14, ?15)",
            params![
                newest.peer,
                thread_id,
                newest.app,
                newest.app_name,
                newest.notification_key,
                newest.reply_action_id,
                strip_count(&newest.title),
                newest.is_group,
                newest.snippet,
                newest.last_sender,
                newest.updated_ms,
                avatar,
                app_icon,
                i64::from(kept[g]),
                now_ms,
            ],
        )?;
        c.execute(
            "UPDATE chat_messages SET thread_id = ?3 WHERE peer = ?1 AND thread_id = ?2",
            params![newest.peer, format!("\u{1}v11:{g}"), thread_id],
        )?;
    }
    // Exact duplicates only, keeping the first stored.
    c.execute(
        "DELETE FROM chat_messages WHERE id NOT IN (
             SELECT MIN(id) FROM chat_messages
             GROUP BY peer, thread_id, IFNULL(sender, ''), text, time_ms, self_sent
         )",
        [],
    )?;
    let found = count("SELECT COUNT(*) FROM chat_messages", Vec::new())?;
    if found != expected {
        return Err(MergeFailure::Check { expected, found });
    }
    Ok(())
}
