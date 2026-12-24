// SPDX-License-Identifier: MPL-2.0

use rusqlite::params;

use super::super::chats::{SELECT_CHAT_THREADS, row_to_chat_thread};
use super::chats::{T0, assert_live_and_retired_agree, chat_note, said};
use super::*;

// ---- Schema v11: one row per conversation ----

type OldMessage<'a> = (Option<&'a str>, &'a str, i64);
type Message = (String, String, Option<String>, String, i64, bool);

/// A store as 0.1.18 left it (schema v10).
fn v10(conn: Connection) -> Connection {
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    for sql in &MIGRATIONS[..10] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 10).unwrap();
    conn
}

/// A v10 chat row, keyed as v10 keyed it, with its messages (no sender: sent from the phone's side).
fn old_chat(
    c: &Connection,
    peer: &str,
    app: &str,
    title: &str,
    key: &str,
    updated_ms: i64,
    messages: &[OldMessage<'_>],
) -> String {
    let thread_id = format!("chat:{app}:{}", title.trim().to_lowercase());
    c.execute(
        "INSERT INTO chat_threads (peer, thread_id, app, app_name, notification_key, reply_action_id,
             title, is_group, snippet, last_sender, updated_ms, unread, active, avatar, app_icon)
         VALUES (?1, ?2, ?3, 'Chat', ?4, ?5, ?6, 1, ?7, NULL, ?8, 7, 1, NULL, NULL)",
        params![
            peer,
            thread_id,
            app,
            key,
            format!("reply-{updated_ms}"),
            title,
            format!("snippet {updated_ms}"),
            updated_ms
        ],
    )
    .unwrap();
    for (sender, text, time) in messages {
        c.execute(
            "INSERT INTO chat_messages (peer, thread_id, sender, text, time_ms, self_sent, avatar)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)",
            params![peer, thread_id, sender, text, time, i64::from(sender.is_none())],
        )
        .unwrap();
    }
    thread_id
}

fn messages(c: &Connection) -> Vec<Message> {
    let mut stmt = c
        .prepare(
            "SELECT peer, thread_id, sender, text, time_ms, self_sent FROM chat_messages
             ORDER BY peer, thread_id, time_ms, text, IFNULL(sender, '')",
        )
        .unwrap();
    stmt.query_map([], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get::<_, i64>(5)? != 0))
    })
    .unwrap()
    .collect::<rusqlite::Result<Vec<_>>>()
    .unwrap()
}

fn dump(c: &Connection, table: &str) -> Vec<Vec<rusqlite::types::Value>> {
    let mut stmt = c.prepare(&format!("SELECT * FROM {table} ORDER BY rowid")).unwrap();
    let columns = stmt.column_count();
    stmt.query_map([], |r| (0..columns).map(|i| r.get(i)).collect::<rusqlite::Result<Vec<_>>>())
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
}

fn version(store: &Store) -> i64 {
    store.with(|c| c.pragma_query_value(None, "user_version", |r| r.get(0))).unwrap()
}

fn expect(peer: &str, thread_id: &str, list: &[OldMessage<'_>]) -> Vec<Message> {
    list.iter()
        .map(|(sender, text, time)| {
            (
                peer.to_owned(),
                thread_id.to_owned(),
                sender.map(String::from),
                (*text).to_owned(),
                *time,
                sender.is_none(),
            )
        })
        .collect()
}

#[test]
fn v11_merges_count_titled_rows_without_losing_a_message() {
    let conn = v10(Connection::open_in_memory().unwrap());
    let peer = DeviceId([41; 32]);
    let p = peer.to_string();
    let other = DeviceId([42; 32]).to_string();
    let wa = "com.whatsapp";
    let m1 = (Some("Ana"), "Bring snacks", T0);
    let m2 = (Some("Ben"), "On it", T0 + 2_000);
    let m2b = (Some("Ben"), "On it", T0 + 2_500);
    let m3 = (Some("Ana"), "Thanks", T0 + 3_000);
    let m4 = (Some("Cy"), "Late", T0 + 4_000);
    let m5 = (Some("Ana"), "Starting", T0 + 5_000);
    let bare = old_chat(&conn, &p, wa, "Book Club", "wa|club", T0 + 1_000, &[m1]);
    old_chat(&conn, &p, wa, "Book Club (2 messages)", "wa|club", T0 + 2_000, &[m1, m2]);
    let three = old_chat(&conn, &p, wa, "Book Club (3 messages)", "wa|club", T0 + 3_000, &[m1, m2, m2b, m3]);
    old_chat(&conn, &p, wa, "book club (4 messages)", "wa|club", T0 + 4_000, &[m2b, m3, m4]);
    old_chat(&conn, &p, wa, "Book Club (5 messages)", "wa|club", T0 + 5_000, &[m1, m2, m3, m4, m5]);
    conn.execute("UPDATE chat_threads SET avatar = x'03' WHERE thread_id = ?1", [&three]).unwrap();
    conn.execute("UPDATE chat_threads SET app_icon = x'09' WHERE thread_id = ?1", [&bare]).unwrap();
    let lunch = [(Some("Maya"), "Lunch?", T0), (Some("Maya"), "12:30", T0 + 1)];
    old_chat(&conn, &p, wa, "Maya", "wa|maya", T0, &lunch);
    let tea = (None, "I'll bring tea", T0 + 10);
    old_chat(
        &conn,
        &p,
        wa,
        "Hiking (2 messages)",
        "wa|hike",
        T0 + 20,
        &[(Some("Dee"), "Saturday?", T0), tea],
    );
    old_chat(&conn, &p, wa, "Hiking", "wa|hike", T0 + 10, &[tea]);
    old_chat(&conn, &p, "org.telegram.messenger", "Book Club (2 messages)", "tg|club", T0, &[m1]);
    old_chat(&conn, &other, wa, "Book Club (2 messages)", "wa|club", T0, &[m1]);
    assert_eq!(messages(&conn).len(), 22);

    let before = crate::now_unix_ms();
    let store = Store::init(conn).unwrap();
    assert_eq!(version(&store), MIGRATIONS.len() as i64);

    let club = "chat:com.whatsapp:t:book club";
    let mut expected = expect(&p, club, &[m1, m2, m2b, m3, m4, m5]);
    expected.extend(expect(&p, "chat:com.whatsapp:t:hiking", &[(Some("Dee"), "Saturday?", T0), tea]));
    expected.extend(expect(&p, "chat:com.whatsapp:t:maya", &lunch));
    expected.extend(expect(&p, "chat:org.telegram.messenger:t:book club", &[m1]));
    expected.extend(expect(&other, club, &[m1]));
    expected.sort_by(|a, b| (&a.0, &a.1, a.4, &a.3, &a.2).cmp(&(&b.0, &b.1, b.4, &b.3, &b.2)));
    assert_eq!(store.with(|c| Ok(messages(c))).unwrap(), expected, "every distinct message, once");

    let rows: Vec<(String, String, String, bool)> = store
        .with(|c| {
            let mut stmt =
                c.prepare("SELECT peer, thread_id, title, kept FROM chat_threads ORDER BY peer, thread_id")?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0)))?.collect()
        })
        .unwrap();
    let mut want = vec![
        (p.clone(), club.to_owned(), "Book Club".to_owned(), false),
        (p.clone(), "chat:com.whatsapp:t:hiking".to_owned(), "Hiking".to_owned(), true),
        (p.clone(), "chat:com.whatsapp:t:maya".to_owned(), "Maya".to_owned(), false),
        (p.clone(), "chat:org.telegram.messenger:t:book club".to_owned(), "Book Club".to_owned(), false),
        (other.clone(), club.to_owned(), "Book Club".to_owned(), false),
    ];
    want.sort();
    assert_eq!(rows, want, "one row per conversation; kept only with a message sent from the phone's side");

    let merged = store.chat_thread(&peer, club).unwrap().unwrap();
    assert_eq!(merged.snippet, format!("snippet {}", T0 + 5_000), "the newest row's header");
    assert_eq!(merged.reply_action_id, Some(format!("reply-{}", T0 + 5_000)));
    assert_eq!(merged.updated_ms, T0 + 5_000);
    assert_eq!(merged.notification_key, "wa|club");
    assert_eq!(merged.avatar, Some(vec![3]), "the newest avatar there is");
    assert_eq!(merged.app_icon, Some(vec![9]));
    for t in store
        .with(|c| {
            let mut stmt = c.prepare(&format!("{SELECT_CHAT_THREADS} WHERE peer = ?1"))?;
            stmt.query_map([&p], |r| row_to_chat_thread(&peer, r))?.collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap()
    {
        assert!(!t.active && t.unread == 0, "{t:?}");
        assert!(t.retired_ms.is_some_and(|at| at >= before), "{t:?}");
    }
    assert_live_and_retired_agree(&store);
    let listed: Vec<String> = store.chat_threads(&peer).unwrap().into_iter().map(|t| t.thread_id).collect();
    assert_eq!(listed, ["chat:com.whatsapp:t:hiking"], "only the kept chat until the first snapshot");

    // The first notification with an ID takes the merged thread over.
    let note = chat_note(
        "wa|club",
        Some("g1"),
        "Book Club (6 messages)",
        vec![said("Ana", "Starting", T0 + 5_000), said("Ben", "Here", T0 + 6_000)],
    );
    let items = [(&note, None)];
    let changes = store.apply_chat_snapshot(&peer, &items, false).unwrap();
    assert_eq!(changes.stored, ["chat:com.whatsapp:i:g1"]);
    assert!(store.chat_thread(&peer, club).unwrap().is_none());
    let live = store.chat_thread(&peer, "chat:com.whatsapp:i:g1").unwrap().unwrap();
    assert!(live.active);
    assert_eq!(live.unread, 1);
    assert_eq!(store.chat_messages(&peer, "chat:com.whatsapp:i:g1", 200).unwrap().len(), 7);
}

#[test]
fn v11_leaves_every_other_table_byte_for_byte() {
    let conn = v10(Connection::open_in_memory().unwrap());
    let peer = DeviceId([43; 32]);
    conn.execute(
        "INSERT INTO peers (id, name, kind, os, os_ver, model, accent, paired_at, last_seen, last_addrs,
             caps, power, wake_info, screen, install_id, link_secret)
         VALUES (?1, 'Pixel', 'phone', 'android', '16', 'Pixel 9', 7, 1700000000, 1700000100,
             '192.168.1.10:42718', 'notify.mirror,notify.reply', 'assist', '', '', 'abc123', x'0102030405')",
        [peer.as_bytes().as_slice()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO peer_toggles (peer, toggle, enabled, changed_ms) VALUES (?1, 'notifications', 1, 1700000200000),
             (?1, 'bt_media', 0, NULL)",
        [peer.as_bytes().as_slice()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO timeline (kind, device_id, device_name, incoming, timestamp, title, detail, target,
             size_bytes, duration_secs, ref_id)
         VALUES ('file', ?1, 'Pixel', 1, 1700000300, 'photo.jpg', 'Saved', '/tmp/photo.jpg', 4096, 0, 'x-1')",
        [peer.as_bytes().as_slice()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO send_queue (id, seq, peer_id, kind, status, created_at, expires_at, title, detail,
             payload_json, payload_blob)
         VALUES ('q-1', 1, ?1, 'link', 'waiting', 1, 2, 'Link', 'example', 'sealed1:AAAA', x'00ff')",
        [peer.to_string()],
    )
    .unwrap();
    conn.execute("INSERT INTO meta (key, value) VALUES ('timeline_max_days', '45')", []).unwrap();
    old_chat(
        &conn,
        &peer.to_string(),
        "com.whatsapp",
        "Book Club (2 messages)",
        "wa|club",
        T0,
        &[(Some("Ana"), "Hi", T0)],
    );
    old_chat(
        &conn,
        &peer.to_string(),
        "com.whatsapp",
        "Book Club",
        "wa|club",
        T0 + 1,
        &[(Some("Ana"), "Hi", T0)],
    );

    let tables = ["peers", "peer_toggles", "timeline", "send_queue", "meta"];
    let before: Vec<_> = tables.iter().map(|t| dump(&conn, t)).collect();
    assert!(before.iter().all(|rows| !rows.is_empty()), "every table has something to keep");
    let store = Store::init(conn).unwrap();
    let after: Vec<_> = store.with(|c| Ok(tables.iter().map(|t| dump(c, t)).collect())).unwrap();
    for (table, (before, after)) in tables.iter().zip(before.iter().zip(&after)) {
        // Later migrations add columns at the end: what was there stays byte for byte.
        let width = before.first().map_or(0, Vec::len);
        let kept: Vec<_> = after.iter().map(|row| row[..width.min(row.len())].to_vec()).collect();
        assert_eq!(before, &kept, "{table}");
    }
    let columns: Vec<String> = store
        .with(|c| {
            let mut stmt = c.prepare("SELECT name FROM pragma_table_info('chat_threads')")?;
            stmt.query_map([], |r| r.get(0))?.collect()
        })
        .unwrap();
    assert!(["conv_id", "kept", "retired_ms"].iter().all(|c| columns.iter().any(|n| n == c)), "{columns:?}");
    assert_eq!(store.chat_cache_counts().unwrap(), (1, 1));
}

#[test]
fn v11_falls_back_to_retiring_unmerged_rows_when_the_check_fails() {
    // Two conversations that would share a thread: nothing is merged.
    let conn = v10(Connection::open_in_memory().unwrap());
    let peer = DeviceId([44; 32]);
    let p = peer.to_string();
    let first = old_chat(&conn, &p, "a:t", "x", "k1", T0, &[(Some("Ana"), "Hi", T0)]);
    let second =
        old_chat(&conn, &p, "a", "t:x (2 messages)", "k2", T0, &[(Some("Ben"), "Yo", T0), (None, "Hey", T0)]);
    let messages_before = messages(&conn);
    let store = Store::init(conn).unwrap();
    assert_eq!(version(&store), MIGRATIONS.len() as i64, "it opens, at the latest version");
    for tid in [&first, &second] {
        let t = store.chat_thread(&peer, tid).unwrap().expect("left as it was");
        assert!(!t.active && t.unread == 0 && t.retired_ms.is_some() && !t.kept, "{t:?}");
    }
    assert_eq!(store.with(|c| Ok(messages(c))).unwrap(), messages_before);
    assert_live_and_retired_agree(&store);

    // A merge that would lose a message (one already stored under the merged thread's
    // name, with no thread of its own): undone after it ran.
    let conn = v10(Connection::open_in_memory().unwrap());
    let club = old_chat(
        &conn,
        &p,
        "com.whatsapp",
        "Book Club (2 messages)",
        "wa|club",
        T0,
        &[(Some("Ana"), "Hi", T0), (None, "Hello", T0 + 1)],
    );
    conn.execute(
        "INSERT INTO chat_messages (peer, thread_id, sender, text, time_ms, self_sent)
         VALUES (?1, 'chat:com.whatsapp:t:book club', 'Ana', 'Hi', ?2, 0)",
        params![p, T0],
    )
    .unwrap();
    let messages_before = messages(&conn);
    let store = Store::init(conn).unwrap();
    assert_eq!(version(&store), MIGRATIONS.len() as i64);
    let t = store.chat_thread(&peer, &club).unwrap().expect("its old ID");
    assert!(!t.active && t.unread == 0 && t.retired_ms.is_some(), "{t:?}");
    assert!(!t.kept, "the merge's kept was undone with it");
    assert_eq!(store.with(|c| Ok(messages(c))).unwrap(), messages_before, "no message lost or moved");
    assert_eq!(store.chat_cache_counts().unwrap(), (1, 3));

    // And the store goes on working.
    let new = store
        .upsert_chat_notification(
            &peer,
            &chat_note("wa|maya", None, "Maya", vec![said("Maya", "Hi", T0)]),
            None,
            false,
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        store.chat_threads(&peer).unwrap().into_iter().map(|t| t.thread_id).collect::<Vec<_>>(),
        [new]
    );
}

#[test]
fn v11_runs_once() {
    let dir = tempfile::tempdir().unwrap();
    let peer = DeviceId([45; 32]);
    {
        let conn = v10(Connection::open(dir.path().join(FILE_NAME)).unwrap());
        let p = peer.to_string();
        old_chat(
            &conn,
            &p,
            "com.whatsapp",
            "Book Club (2 messages)",
            "wa|club",
            T0,
            &[(Some("Ana"), "Hi", T0)],
        );
        old_chat(
            &conn,
            &p,
            "com.whatsapp",
            "Book Club (3 messages)",
            "wa|club",
            T0 + 1,
            &[(Some("Ana"), "Hi", T0), (None, "Hello", T0 + 1)],
        );
    }
    let chats = |store: &Store| {
        store
            .with(|c| {
                Ok((
                    dump(c, "chat_threads"),
                    dump(c, "chat_messages"),
                    c.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?,
                ))
            })
            .unwrap()
    };
    let first = chats(&Store::open(dir.path()).unwrap());
    assert_eq!(first.2, MIGRATIONS.len() as i64);
    assert_eq!((first.0.len(), first.1.len()), (1, 2));
    std::thread::sleep(std::time::Duration::from_millis(5));
    let again = chats(&Store::open(dir.path()).unwrap());
    assert_eq!(again, first, "opening a v11 store again changes nothing");
}
