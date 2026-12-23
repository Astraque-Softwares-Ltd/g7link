// SPDX-License-Identifier: GPL-3.0-or-later
//! The open conversation as the rows of `Messages`' list model, and the steps
//! from the rows shown to the new ones, so that the page keeps the bubbles
//! that stay the same.

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::bridge::{Edit, diff};

/// A message as QML reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MessageRow {
    pub(super) id: String,
    /// The message (JSON).
    pub(super) json: String,
    /// The `date` and `sender` of the message above (JSON), "" for the first.
    /// The bubble decides by them whether to show the day and the sender.
    pub(super) previous: String,
}

impl MessageRow {
    pub(super) fn new(message: &Value, previous: String) -> MessageRow {
        MessageRow { id: id_of(message).to_owned(), json: message.to_string(), previous }
    }
}

/// One change to the rows. Each counts from the rows the ones before it left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Remove(usize),
    /// Takes `first..=last` of the new messages, to the same places.
    Insert {
        first: usize,
        last: usize,
    },
    Change(usize),
}

fn id_of(message: &Value) -> &str {
    message["id"].as_str().unwrap_or_default()
}

/// The messages in `list`, a JSON array.
pub(super) fn messages_in(list: &Value) -> &[Value] {
    list.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// Whether two messages have the same ID: rows can't be told apart by it then.
pub(super) fn repeats_an_id(messages: &[Value]) -> bool {
    let mut seen = HashSet::new();
    !messages.iter().all(|message| seen.insert(id_of(message)))
}

/// The steps from `old` to `new`. Neither may [repeat an ID](repeats_an_id), unless
/// `old` is empty. Messages that come in together are one step: loading older
/// ones is one insert.
pub(super) fn row_steps(old: &[Value], new: &[Value]) -> Vec<Step> {
    let mut steps = Vec::new();
    for edit in diff(old, new, |message| id_of(message).to_owned()) {
        match edit {
            Edit::Remove(row) => steps.push(Step::Remove(row)),
            Edit::Change(row) => steps.push(Step::Change(row)),
            Edit::Insert(row) => match steps.last_mut() {
                Some(Step::Insert { last, .. }) if row == *last + 1 => *last = row,
                _ => steps.push(Step::Insert { first: row, last: row }),
            },
        }
    }
    steps
}

/// Each row's [`MessageRow::previous`].
pub(super) fn previous_of(messages: &[Value]) -> Vec<String> {
    let above = |message: &Value| json!({ "date": message["date"], "sender": message["sender"] }).to_string();
    std::iter::once(String::new()).chain(messages.iter().map(above)).take(messages.len()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: usize, status: &str) -> Value {
        json!({ "id": id.to_string(), "date": id * 1000, "sender": null, "status": status, "images": [] })
    }

    fn conversation(ids: std::ops::Range<usize>) -> Vec<Value> {
        ids.map(|id| message(id, "")).collect()
    }

    /// Applies the steps the way the model does.
    fn applied(old: &[Value], new: &[Value]) -> Vec<Value> {
        let mut rows = old.to_vec();
        for step in row_steps(old, new) {
            match step {
                Step::Remove(row) => {
                    rows.remove(row);
                }
                Step::Insert { first, last } => {
                    rows.splice(first..first, new[first..=last].iter().cloned());
                }
                Step::Change(row) => rows[row] = new[row].clone(),
            }
        }
        rows
    }

    #[test]
    fn a_new_message_is_one_insert_at_the_end() {
        let (old, new) = (conversation(100..400), conversation(100..401));
        assert_eq!(row_steps(&old, &new), [Step::Insert { first: 300, last: 300 }]);
        assert_eq!(applied(&old, &new), new);
    }

    #[test]
    fn older_messages_are_one_insert_at_the_top() {
        let (old, new) = (conversation(100..400), conversation(0..400));
        assert_eq!(row_steps(&old, &new), [Step::Insert { first: 0, last: 99 }]);
        assert_eq!(applied(&old, &new), new);
    }

    /// Before, this rebuilt every bubble of the 300 and printed them all as JSON.
    #[test]
    fn a_status_or_a_picture_changes_its_own_row_only() {
        let old = conversation(0..300);
        let mut sent = old.clone();
        sent[299] = message(299, "failed");
        assert_eq!(row_steps(&old, &sent), [Step::Change(299)]);
        assert_eq!(applied(&old, &sent), sent);

        let mut pictured = old.clone();
        pictured[7]["images"] = json!(["file:///a.jpg"]);
        assert_eq!(row_steps(&old, &pictured), [Step::Change(7)]);
        assert_eq!(applied(&old, &pictured), pictured);
    }

    #[test]
    fn a_pending_message_that_got_its_id_is_replaced_alone() {
        let old = conversation(0..5);
        let mut new = old.clone();
        new[4] = message(77, "");
        assert_eq!(row_steps(&old, &new), [Step::Remove(4), Step::Insert { first: 4, last: 4 }]);
        assert_eq!(applied(&old, &new), new);
    }

    #[test]
    fn rows_end_in_the_order_of_the_conversation() {
        let whole = conversation(0..6);
        let cases = [
            // Removed at the top, in the middle and at the end.
            vec![1, 2, 4],
            // One that moved, and new ones in two places.
            vec![9, 0, 1, 5, 2, 3, 4, 8, 7],
            vec![5, 4, 3, 2, 1, 0],
            vec![],
        ];
        for ids in cases {
            let new: Vec<Value> = ids.iter().map(|id| message(*id, "")).collect();
            assert_eq!(applied(&whole, &new), new, "to {ids:?}");
            assert_eq!(applied(&new, &whole), whole, "from {ids:?}");
        }
        assert_eq!(row_steps(&[], &[]), []);
        assert_eq!(row_steps(&[], &whole), [Step::Insert { first: 0, last: 5 }]);
        assert_eq!(row_steps(&whole, &whole), []);
    }

    #[test]
    fn messages_that_share_an_id_are_noticed() {
        assert!(!repeats_an_id(&[]));
        assert!(!repeats_an_id(&conversation(0..3)));
        assert!(repeats_an_id(&[message(1, ""), message(2, ""), message(1, "pending")]));
        assert!(repeats_an_id(&[json!({}), json!({})]), "no ID is no way to tell them apart either");

        // The model starts over from no rows then, which takes them as they are.
        let new = [message(1, ""), message(2, ""), message(1, "pending")];
        assert_eq!(row_steps(&[], &new), [Step::Insert { first: 0, last: 2 }]);
        assert_eq!(applied(&[], &new), new);
    }

    #[test]
    fn a_row_knows_the_date_and_sender_above_it() {
        assert_eq!(previous_of(&[]), Vec::<String>::new());
        let mut messages = conversation(1..4);
        let before = previous_of(&messages);
        assert_eq!(before.len(), 3);
        assert_eq!(before[0], "");
        let above: Value = serde_json::from_str(&before[1]).expect("JSON");
        assert_eq!(above, json!({ "date": 1000, "sender": null }));

        // Something else about the row above: nothing to tell the bubble.
        messages[0]["status"] = json!("failed");
        assert_eq!(previous_of(&messages), before);
        messages[0]["sender"] = json!("Ada");
        let after = previous_of(&messages);
        assert_ne!(after[1], before[1]);
        assert_eq!(after[2], before[2]);
        messages[1]["date"] = json!(5);
        assert_ne!(previous_of(&messages)[2], before[2]);

        // Older messages above the first one.
        let older = previous_of(&conversation(0..4));
        assert_eq!(older[0], "");
        assert_ne!(older[1], before[0], "the row that was first has one above it now");
        assert_eq!(older[2..], before[1..]);
    }

    #[test]
    fn a_row_has_the_whole_message() {
        let row = MessageRow::new(&message(3, "pending"), "above".into());
        assert_eq!((row.id.as_str(), row.previous.as_str()), ("3", "above"));
        let shown: Value = serde_json::from_str(&row.json).expect("JSON");
        assert_eq!(shown, message(3, "pending"));
    }

    #[test]
    fn only_a_list_has_messages() {
        assert_eq!(messages_in(&json!([1, 2])), [json!(1), json!(2)]);
        assert!(messages_in(&Value::Null).is_empty());
    }
}
