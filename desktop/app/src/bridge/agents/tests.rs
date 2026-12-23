// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests of the roles, the row a hand-off opens at, and links.

use std::sync::Arc;

use cxx_qt_lib::QString;
use g7_agents_render::{Row, RowKind, RowStatus, ToolClass, ToolLabel};

use super::*;
use crate::agents::{self, ModelRow, Role};

#[test]
fn roles_cover_the_row() {
    let row = Row {
        key: "i:toolu_1".into(),
        kind: RowKind::Tool {
            label: ToolLabel {
                class: ToolClass::Command,
                object: "cargo test".into(),
                more: 0,
                toks: Default::default(),
            },
            status: RowStatus::Running,
            has_detail: true,
            has_output: false,
            open: false,
            adds: 0,
            dels: 0,
            ms: 0,
        },
        turn: 3,
        depth: 1,
        item_id: "toolu_1".into(),
        seq: (1 << 40) | 3,
        acts: Default::default(),
    };
    let row =
        agents::model_row(&row, agents::Extra::default(), "cargo test", &agents::CodePalette::default());
    let get = |role| role_value(&row, role);
    assert_eq!(get(Role::Key).value::<QString>().map(String::from).as_deref(), Some("i:toolu_1"));
    assert_eq!(get(Role::Status).value::<QString>().map(String::from).as_deref(), Some("running"));
    assert_eq!(get(Role::HasDetail).value::<bool>(), Some(true));
    assert_eq!(get(Role::Turn).value::<i32>(), Some(3));
    assert_eq!(get(Role::Ms).value::<f64>(), Some(0.0));
    assert_eq!(get(Role::Styled).value::<QString>().map(String::from).as_deref(), Some("cargo&nbsp;test"));
    assert_eq!(role_id(Role::Key), USER_ROLE);
    assert_eq!(role_id(Role::Text), USER_ROLE + 6);
    let names: std::collections::HashSet<_> = Role::ALL.iter().map(|r| r.name()).collect();
    assert_eq!(names.len(), Role::ALL.len(), "every role has its own name");
    assert!(Role::ALL.iter().enumerate().all(|(i, r)| r.index() == i));
}

#[test]
fn a_hand_off_opens_at_the_first_message_on_screen() {
    let user = |item_id: &str| Row {
        key: format!("i:{item_id}"),
        kind: RowKind::User {
            text: "hi".into(),
            from: String::new(),
            deny_of: false,
            via: Default::default(),
        },
        turn: 1,
        depth: 0,
        item_id: item_id.into(),
        seq: 1,
        acts: Default::default(),
    };
    let rows: Vec<Arc<ModelRow>> = [user(""), user("u1"), user("u2")]
        .iter()
        .map(|r| {
            Arc::new(agents::model_row(r, agents::Extra::default(), "", &agents::CodePalette::default()))
        })
        .collect();
    assert_eq!(first_item(&rows, 0), Some("u1"), "a row of no item gives the next one's");
    assert_eq!(first_item(&rows, 2), Some("u2"));
    assert_eq!(first_item(&rows, 3), None);
}

#[test]
fn links_open_with_their_host_in_ascii() {
    assert_eq!(ascii_url("https://bücher.example/a b"), "https://xn--bcher-kva.example/a%20b");
    assert_eq!(ascii_url("mailto:someone@example.com"), "mailto:someone@example.com");
}
