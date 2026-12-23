// SPDX-License-Identifier: GPL-3.0-or-later

use super::bus::{STATE_EDITABLE, STATE_MULTI_LINE, STATE_SHOWING, has_state};
use super::read::{cut, cut_front};
use super::tabs::{Page, pick_action, selected_among};
use super::terminal::{FoundTerminal, shown_terminal};
use super::typing::free_after;
use super::*;

#[test]
fn editable_is_read_from_the_state_set() {
    // A focused, editable text box: FOCUSABLE, FOCUSED, EDITABLE and more.
    assert!(has_state(&[0b1_1000_1000_0000, 0], STATE_EDITABLE));
    // A button: focused, not editable.
    assert!(!has_state(&[0b1_1000_0000_0000, 0], STATE_EDITABLE));
    assert!(!has_state(&[], STATE_EDITABLE));
    // A state in the second word.
    assert!(has_state(&[0, 1 << 3], 35));
    assert!(has_state(&[1 << STATE_MULTI_LINE], STATE_MULTI_LINE));
}

#[test]
fn the_phones_own_typing_isnt_someone_at_the_pc() {
    let t0 = Instant::now();
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let since = Some(at(0));
    let quiet = Bursts { active: 0, started: None, ended: None };
    assert!(quiet.someone_else(at(100), since));
    assert!(!quiet.someone_else(at(100), Some(at(200))), "before the phone watched");
    assert!(!quiet.someone_else(at(100), None));
    let typing = Bursts { active: 1, started: Some(at(1000)), ended: None };
    assert!(!typing.someone_else(at(5000), since), "nothing is judged while the phone types");
    let burst = Bursts { active: 0, started: Some(at(1000)), ended: Some(at(1040)) };
    assert!(!burst.someone_else(at(960), since), "just before it started");
    assert!(!burst.someone_else(at(1020), since), "while it was typed");
    assert!(!burst.someone_else(at(1400), since), "a key a busy compositor handled late");
    assert!(burst.someone_else(at(1500), since));
    assert!(burst.someone_else(at(900), since), "well before it");
}

#[test]
fn a_reply_tells_the_phones_input_from_someone_at_the_pc() {
    let t0 = Instant::now();
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let quiet = Bursts { active: 0, started: None, ended: None };
    assert!(!quiet.holds(at(100)));
    let typing = Bursts { active: 1, started: Some(at(1000)), ended: None };
    assert!(typing.holds(at(5000)));
    let burst = Bursts { active: 0, started: Some(at(1000)), ended: Some(at(1040)) };
    assert!(burst.holds(at(960)) && burst.holds(at(1020)) && burst.holds(at(1400)));
    assert!(!burst.holds(at(1500)));
    assert!(!burst.holds(at(900)));
}

#[test]
fn a_window_shows_one_terminal() {
    let terminal = |path: &str, showing: bool| FoundTerminal {
        terminal: Object { sender: ":1.5".into(), path: path.into() },
        states: if showing { vec![1 << STATE_SHOWING] } else { vec![0] },
    };
    let path = |t: Option<FoundTerminal>| t.map(|t| t.terminal.path);
    // Ptyxis: the selected tab's only, whatever its states say.
    assert_eq!(path(shown_terminal(vec![terminal("/a", false)])), Some("/a".into()));
    // GNOME Terminal: every tab's, one showing.
    let tabs = vec![terminal("/a", false), terminal("/b", true), terminal("/c", false)];
    assert_eq!(path(shown_terminal(tabs)), Some("/b".into()));
    assert_eq!(path(shown_terminal(vec![terminal("/a", true), terminal("/b", true)])), None, "split");
    assert_eq!(path(shown_terminal(vec![terminal("/a", false), terminal("/b", false)])), None);
    assert_eq!(path(shown_terminal(Vec::new())), None);
}

#[test]
fn the_pc_is_free_once_nobody_used_it_for_a_while() {
    let s = Duration::from_secs;
    let ms = Duration::from_millis;
    assert_eq!(free_after(s(7), s(5), false), Duration::ZERO);
    assert_eq!(free_after(s(5), s(5), false), Duration::ZERO);
    assert_eq!(free_after(ms(1200), s(5), false), ms(3800));
    assert_eq!(free_after(Duration::ZERO, s(5), false), s(5));
    assert_eq!(free_after(ms(300), s(5), true), Duration::ZERO, "the phone's own input");
}

#[test]
fn only_a_page_action_found_by_its_name_is_run() {
    // Ptyxis 50.1's frame: 23 actions, not in name order.
    let mut names: Vec<String> = (0..23).map(|i| format!("win.action-{i}")).collect();
    names[3] = "page.close".into();
    names[4] = "page.close-others".into();
    names[7] = "page.detach".into();
    names[9] = "window.close".into();
    names[11] = "page.previous".into();
    names[15] = "page.next".into();
    assert_eq!(pick_action(&names, Page::Next), Some(15));
    assert_eq!(pick_action(&names, Page::Previous), Some(11));

    let mut twice = names.clone();
    twice[20] = "page.next".into();
    assert_eq!(pick_action(&twice, Page::Next), None, "duplicates");
    assert_eq!(pick_action(&twice, Page::Previous), None);
    let mut one_way = names.clone();
    one_way[11] = "page.move-left".into();
    assert_eq!(pick_action(&one_way, Page::Next), None, "both or none");
    assert_eq!(pick_action(&[], Page::Next), None);
}

#[test]
fn steps_go_one_tab_at_a_time_toward_the_tab() {
    assert_eq!(Page::toward(0, 2), Some(Page::Next));
    assert_eq!(Page::toward(3, 1), Some(Page::Previous));
    assert_eq!(Page::toward(2, 2), None);
    assert_eq!(Page::Next.after(1), Some(2));
    assert_eq!(Page::Previous.after(1), Some(0));
    assert_eq!(Page::Previous.after(0), None, "never past the first");
}

#[test]
fn one_tab_is_the_selected_one() {
    assert_eq!(selected_among(&[false, true, false]), Some(1));
    assert_eq!(selected_among(&[true]), Some(0));
    assert_eq!(selected_among(&[true, false, true]), None);
    assert_eq!(selected_among(&[false, false]), None);
    assert_eq!(selected_among(&[]), None);
}

#[test]
fn a_tab_spot_shows_no_title_in_logs() {
    let spot = TabSpot { frame_title: "G7 0123456789abcdef — claude".into(), at: 2, selected: 0, tabs: 3 };
    let shown = format!("{spot:?}");
    assert!(!shown.contains("G7") && !shown.contains("claude"), "{shown}");
}

#[test]
fn text_is_cut_on_character_boundaries() {
    assert_eq!(cut("héllo", 2), "h");
    assert_eq!(cut("héllo", 3), "hé");
    assert_eq!(cut("hi", 64), "hi");
    assert_eq!(cut_front("héllo", 4), ("llo".to_owned(), 2));
    assert_eq!(cut_front("hello", 9), ("hello".to_owned(), 0));
    assert_eq!(cut_front("🐝🐝", 5), ("🐝".to_owned(), 1));
}
