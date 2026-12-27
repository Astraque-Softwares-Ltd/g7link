// SPDX-License-Identifier: GPL-3.0-or-later
//! What the desktop let G7 Link have as shortcuts, and what the user said no
//! to: it's asked for once, and a no costs none of the others.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::super::hotkeys::canonical;

/// A shortcut the user has keys for, as [`canonical`] writes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wanted {
    pub(super) id: &'static str,
    pub(super) keys: String,
}

/// One to have the desktop bind, by the name it knows it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Bound {
    pub(super) id: &'static str,
    pub(super) name: String,
    pub(super) keys: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Plan {
    pub(super) bind: Vec<Bound>,
    /// Some of them are new to the desktop, so it asks the user.
    pub(super) asks: bool,
    /// Some the user has keys for aren't among them.
    pub(super) left_out: bool,
}

/// The keys the desktop says a shortcut has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Keys {
    These(String),
    None,
    /// It has some, in words that can't be read.
    Unread,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Granted {
    name: String,
    keys: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Answers {
    /// What the desktop has, by what it's for.
    granted: BTreeMap<String, Granted>,
    /// The keys the user said no to.
    declined: BTreeMap<String, String>,
}

impl Answers {
    /// What to bind now. Without `may_ask` that's only what the desktop knows,
    /// which it binds without a word. One that `keeps_keys` goes on with a
    /// shortcut's first keys whatever it's told, so others need a new name.
    pub(super) fn plan(&self, wanted: &[Wanted], may_ask: bool, keeps_keys: bool) -> Plan {
        let mut plan = Plan::default();
        for Wanted { id, keys } in wanted {
            let granted = self.granted.get(*id);
            let known = granted.filter(|granted| !keeps_keys || granted.keys == *keys);
            let name = match known {
                Some(known) => known.name.clone(),
                None if may_ask && self.declined.get(*id) != Some(keys) => {
                    plan.asks = true;
                    new_name(id, keys, granted)
                }
                None => {
                    plan.left_out = true;
                    continue;
                }
            };
            plan.bind.push(Bound { id, name, keys: keys.clone() });
        }
        plan
    }

    /// The desktop bound `asked` and now `has` these, the only ones if it
    /// `keeps_keys`: another may not say. Returns the ones whose keys the user
    /// chose there, with those keys: empty for none.
    pub(super) fn bound(
        &mut self,
        asked: &[Bound],
        has: &[(String, Keys)],
        keeps_keys: bool,
    ) -> Vec<(&'static str, String)> {
        self.granted.retain(|id, _| asked.iter().any(|one| one.id == id));
        for one in asked.iter().filter(|one| !has.iter().any(|(name, _)| *name == one.name)) {
            if keeps_keys {
                self.decline(one);
            } else {
                self.grant(one, one.keys.clone());
            }
        }
        self.changed(asked, has, keeps_keys)
    }

    /// The desktop says its shortcuts are now these. Returns as [`Self::bound`].
    pub(super) fn changed(
        &mut self,
        asked: &[Bound],
        has: &[(String, Keys)],
        keeps_keys: bool,
    ) -> Vec<(&'static str, String)> {
        let mut chosen = Vec::new();
        for (name, keys) in has {
            let Some(one) = asked.iter().find(|one| one.name == *name) else { continue };
            let keys = match keys {
                Keys::These(keys) if keeps_keys => keys.clone(),
                Keys::None if keeps_keys => String::new(),
                _ => one.keys.clone(),
            };
            if keys != one.keys {
                chosen.push((one.id, keys.clone()));
            }
            if keys.is_empty() {
                self.granted.remove(one.id);
            } else {
                self.grant(one, keys);
            }
        }
        chosen
    }

    fn grant(&mut self, one: &Bound, keys: String) {
        self.declined.remove(one.id);
        self.granted.insert(one.id.to_owned(), Granted { name: one.name.clone(), keys });
    }

    fn decline(&mut self, one: &Bound) {
        self.granted.remove(one.id);
        self.declined.insert(one.id.to_owned(), one.keys.clone());
    }

    /// The user said no to what was new in `plan`. When nothing was, the desktop
    /// had forgotten them all, and asked about them again.
    pub(super) fn refused(&mut self, plan: &Plan) {
        for one in &plan.bind {
            let had = self.granted.get(one.id).is_some_and(|granted| granted.name == one.name);
            if !had || !plan.asks {
                self.decline(one);
            }
        }
    }

    /// What was declined may be asked for again.
    pub(super) fn ask_again(&mut self) {
        self.declined.clear();
    }

    /// What GNOME has for G7 Link, from its `shortcuts` setting: versions
    /// before this file was kept asked for theirs too.
    pub(super) fn from_gnome(setting: &str, ids: impl Iterator<Item = &'static str>) -> Self {
        let mut answers = Self::default();
        for id in ids {
            let Some((_, rest)) = setting.split_once(&format!("('{id}', ")) else { continue };
            let one = rest.split("}), (").next().unwrap_or(rest);
            let keys = one.split_once("<['").and_then(|(_, keys)| keys.split_once('\''));
            if let Some(keys) = keys.and_then(|(keys, _)| keys_in(keys)) {
                answers.granted.insert(id.to_owned(), Granted { name: id.to_owned(), keys });
            }
        }
        answers
    }
}

/// A name the desktop doesn't have for this one yet.
fn new_name(id: &str, keys: &str, granted: Option<&Granted>) -> String {
    let own = format!("{id}:{}", keys.to_ascii_lowercase());
    match granted {
        Some(granted) if granted.name != own => own,
        _ => id.to_owned(),
    }
}

/// What a name [`new_name`] gave is for.
pub(super) fn id_of(name: &str) -> &str {
    name.split_once(':').map_or(name, |(id, _)| id)
}

/// The keys in what a desktop calls them: "Press <Control><Alt>s" on GNOME,
/// "Meta+Ctrl+R" on KDE.
fn keys_in(text: &str) -> Option<String> {
    let Some(start) = text.find('<') else { return canonical(text) };
    let mut rest = &text[start..];
    let mut parts = Vec::new();
    while let Some((modifier, after)) = rest.strip_prefix('<').and_then(|rest| rest.split_once('>')) {
        parts.push(match modifier.to_ascii_lowercase().as_str() {
            "control" | "ctrl" | "primary" => "Ctrl",
            "alt" | "mod1" => "Alt",
            "shift" => "Shift",
            "super" | "meta" | "logo" | "mod4" => "Super",
            _ => return None,
        });
        rest = after;
    }
    let key = match rest.trim() {
        "Page_Up" => "PageUp",
        "Page_Down" => "PageDown",
        "equal" => "=",
        key => key,
    };
    parts.push(key);
    canonical(&parts.join("+"))
}

/// What the desktop says about a shortcut's keys, as [`Keys`].
pub(super) fn keys_said(description: &str) -> Keys {
    match description.trim() {
        "" => Keys::None,
        text => keys_in(text).map_or(Keys::Unread, Keys::These),
    }
}

#[cfg(test)]
mod tests {
    use super::{super::super::hotkeys::hotkey_to_portal_trigger, *};

    fn want(list: &[(&'static str, &str)]) -> Vec<Wanted> {
        list.iter().map(|&(id, keys)| Wanted { id, keys: keys.into() }).collect()
    }

    fn names(plan: &Plan) -> Vec<&str> {
        plan.bind.iter().map(|one| one.name.as_str()).collect()
    }

    fn yes(plan: &Plan) -> Vec<(String, Keys)> {
        plan.bind.iter().map(|one| (one.name.clone(), Keys::These(one.keys.clone()))).collect()
    }

    /// Asks for `wanted` and hears yes.
    fn agreed(answers: &mut Answers, wanted: &[Wanted]) {
        let plan = answers.plan(wanted, true, true);
        assert!(answers.bound(&plan.bind, &yes(&plan), true).is_empty());
    }

    #[test]
    fn new_shortcuts_wait_until_the_user_can_be_asked() {
        let mut answers = Answers::default();
        let first = want(&[("shelf", "Ctrl+Alt+S")]);
        assert_eq!(answers.plan(&first, false, true), Plan { left_out: true, ..Plan::default() });
        agreed(&mut answers, &first);

        // One more came with an update: the first goes on without it.
        let both = want(&[("shelf", "Ctrl+Alt+S"), ("record-screen", "Ctrl+Alt+R")]);
        let plan = answers.plan(&both, false, true);
        assert_eq!((names(&plan), plan.asks, plan.left_out), (vec!["shelf"], false, true));
        let plan = answers.plan(&both, true, true);
        assert_eq!((names(&plan), plan.asks, plan.left_out), (vec!["shelf", "record-screen"], true, false));
    }

    #[test]
    fn a_no_is_kept_and_costs_none_of_the_others() {
        let mut answers = Answers::default();
        agreed(&mut answers, &want(&[("shelf", "Ctrl+Alt+S")]));
        let both = want(&[("shelf", "Ctrl+Alt+S"), ("record-screen", "Ctrl+Alt+R")]);
        let plan = answers.plan(&both, true, true);
        answers.refused(&plan);

        let after = answers.plan(&both, true, true);
        assert_eq!((names(&after), after.asks, after.left_out), (vec!["shelf"], false, true));
        // Other keys are another question, and so is asking for it again.
        let other = want(&[("shelf", "Ctrl+Alt+S"), ("record-screen", "Ctrl+Alt+Y")]);
        assert!(answers.plan(&other, true, true).asks);
        answers.ask_again();
        assert!(answers.plan(&both, true, true).asks);
    }

    #[test]
    fn a_desktop_that_keeps_keys_gets_others_by_another_name() {
        let mut answers = Answers::default();
        for keys in ["Ctrl+Alt+S", "Ctrl+Alt+Z", "Ctrl+Alt+S", "Ctrl+Alt+S", "Super+S"] {
            let before =
                answers.granted.get("shelf").map(|granted| (granted.name.clone(), granted.keys.clone()));
            let wanted = want(&[("shelf", keys)]);
            let plan = answers.plan(&wanted, true, true);
            assert_eq!(id_of(&plan.bind[0].name), "shelf");
            if let Some((name, had)) = before {
                assert_eq!(name == plan.bind[0].name, had == keys, "{keys}");
            }
            agreed(&mut answers, &wanted);
        }
        // Elsewhere the name stays, as people bind keys to it.
        let plan = Answers::default().plan(&want(&[("shelf", "Ctrl+Alt+S")]), true, false);
        let mut answers = Answers::default();
        assert!(answers.bound(&plan.bind, &[("shelf".into(), Keys::None)], false).is_empty());
        let plan = answers.plan(&want(&[("shelf", "Ctrl+Alt+Z")]), false, false);
        assert_eq!((names(&plan), plan.asks), (vec!["shelf"], false));
    }

    #[test]
    fn keys_chosen_in_the_desktop_are_taken_over() {
        let mut answers = Answers::default();
        let wanted =
            want(&[("shelf", "Ctrl+Alt+S"), ("record-screen", "Ctrl+Alt+R"), ("take-photo", "Ctrl+Alt+C")]);
        let plan = answers.plan(&wanted, true, true);
        let has = [
            ("shelf".to_owned(), Keys::These("Ctrl+Alt+Z".into())),
            ("record-screen".to_owned(), Keys::None),
            ("take-photo".to_owned(), Keys::Unread),
        ];
        let chosen = answers.bound(&plan.bind, &has, true);
        assert_eq!(chosen, [("shelf", "Ctrl+Alt+Z".to_owned()), ("record-screen", String::new())]);

        // Taken over, they are what the desktop has: nothing to ask.
        let now = want(&[("shelf", "Ctrl+Alt+Z"), ("take-photo", "Ctrl+Alt+C")]);
        let plan = answers.plan(&now, true, true);
        assert_eq!((names(&plan), plan.asks, plan.left_out), (vec!["shelf", "take-photo"], false, false));
        // Back to the first keys, which the desktop has under this name no more.
        let plan = answers.plan(&wanted[..1], true, true);
        assert_eq!((names(&plan), plan.asks), (vec!["shelf:ctrl+alt+s"], true));
    }

    #[test]
    fn what_the_desktop_leaves_out_was_declined() {
        let mut answers = Answers::default();
        let wanted = want(&[("shelf", "Ctrl+Alt+S"), ("record-screen", "Ctrl+Alt+R")]);
        let plan = answers.plan(&wanted, true, true);
        answers.bound(&plan.bind, &yes(&plan)[..1], true);
        let plan = answers.plan(&wanted, true, true);
        assert_eq!((names(&plan), plan.asks, plan.left_out), (vec!["shelf"], false, true));

        // It forgot them all, and the user doesn't want them back.
        answers.refused(&plan);
        assert_eq!(answers.plan(&wanted, true, true), Plan { left_out: true, ..Plan::default() });
        // A desktop that doesn't say which it took has them all.
        let mut answers = Answers::default();
        let plan = answers.plan(&wanted, true, false);
        assert!(answers.bound(&plan.bind, &[], false).is_empty());
        assert!(!answers.plan(&wanted, false, false).left_out);
    }

    #[test]
    fn the_desktops_own_words_for_keys_are_read() {
        for (said, keys) in [
            ("Press <Control><Alt>s", "Ctrl+Alt+S"),
            ("<Shift><Super>F9", "Shift+Super+F9"),
            ("Press <Control><Alt>space", "Ctrl+Alt+Space"),
            ("Press <Alt>Page_Up", "Alt+PageUp"),
            ("Meta+Ctrl+R", "Ctrl+Super+R"),
        ] {
            assert_eq!(keys_said(said), Keys::These(keys.into()), "{said}");
        }
        // GNOME has the names the portal is told.
        let keys = "A 7 F12 Space Tab Enter Escape Insert Delete Home End PageUp PageDown Left Up Right Down = - , .";
        for key in keys.split(' ') {
            let keys = format!("Ctrl+Alt+{key}");
            let trigger = hotkey_to_portal_trigger(&keys).unwrap();
            let said = format!("Press <Control><Alt>{}", trigger.rsplit('+').next().unwrap());
            assert_eq!(keys_said(&said), Keys::These(keys), "{said}");
        }
        assert_eq!(keys_said(" "), Keys::None);
        for said in ["Press Print", "Strg+Alt+S", "Press <Hyper>s", "<Control", "Press <Control>"] {
            assert_eq!(keys_said(said), Keys::Unread, "{said}");
        }
    }

    #[test]
    fn what_gnome_already_has_is_not_asked_for_again() {
        let setting = "[('take-photo', {'shortcuts': <['<Control><Alt>c']>, 'description': <'Take photo'>}), \
                       ('shelf', {'shortcuts': <['<Control><Alt>z']>, 'description': <'Open File Shelf'>}), \
                       ('command-palette', {'description': <'Open'>, 'shortcuts': <@as []>}), \
                       ('scan-document', {'shortcuts': <['<Control><Alt>d']>, 'description': <'Scan'>})]";
        let ids = ["take-photo", "shelf", "command-palette", "scan-document", "record-screen"];
        let answers = Answers::from_gnome(setting, ids.into_iter());
        let wanted =
            want(&[("take-photo", "Ctrl+Alt+C"), ("shelf", "Ctrl+Alt+Z"), ("record-screen", "Ctrl+Alt+R")]);
        let plan = answers.plan(&wanted, false, true);
        assert_eq!(names(&plan), ["take-photo", "shelf"]);
        assert!(!answers.granted.contains_key("command-palette"));
        assert_eq!(Answers::from_gnome("@a(sa{sv}) []", ids.into_iter()), Answers::default());
    }
}
