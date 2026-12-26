// SPDX-License-Identifier: GPL-3.0-or-later
//! The sound devices of this PC: which microphones there are, and which
//! device is meant when a recording says "the default one".

use std::time::Duration;

const ASK_WAIT: Duration = Duration::from_secs(1);
/// More microphones than this aren't listed.
const MOST: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// What the PC plays.
    Pc,
    Microphone,
}

/// A microphone that can be chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Microphone {
    /// The sound server's name for it, which stays the same.
    pub(crate) id: String,
    /// What people call it.
    pub(crate) name: String,
    /// It's switched off in the desktop's sound settings.
    pub(crate) muted: bool,
}

/// Where a sound comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Device {
    Named(String),
    /// The sound server's default, as nothing here can say its name.
    Default,
    /// This PC has none now.
    Missing,
}

/// What `pactl` answers. It translates even what programs read, so it's asked
/// to speak English.
fn pactl(args: &[&str]) -> Option<String> {
    let args: Vec<&str> = ["LC_ALL=C", "pactl"].into_iter().chain(args.iter().copied()).collect();
    crate::sys::run_cmd_timeout("env", &args, ASK_WAIT)
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// A name that can be given to a program as it is.
fn is_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('-') && !name.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Whether it's a source that only repeats what the PC plays.
fn is_monitor(name: &str) -> bool {
    name.ends_with(".monitor")
}

impl Device {
    /// From what `pactl get-default-sink` or `get-default-source` answered.
    fn from_answer(kind: Kind, answer: Option<&str>) -> Device {
        match answer.map(str::trim).filter(|name| is_name(name)) {
            None => Device::Default,
            // Without a microphone the default source is what the PC plays,
            // which would be recorded twice.
            Some(name) if kind == Kind::Microphone && is_monitor(name) => Device::Missing,
            Some(name) => Device::Named(name.to_owned()),
        }
    }

    /// Asks which one it is now: the `wanted` microphone while it's there,
    /// and else the default.
    pub(super) fn ask(kind: Kind, wanted: Option<&str>) -> Device {
        let question = match kind {
            Kind::Pc => "get-default-sink",
            Kind::Microphone => "get-default-source",
        };
        if kind == Kind::Pc {
            return Device::from_answer(kind, pactl(&[question]).as_deref());
        }
        let wanted = wanted.filter(|name| is_name(name));
        let there = wanted.and_then(|_| pactl(&["list", "short", "sources"])).unwrap_or_default();
        if let Some(wanted) = wanted.filter(|wanted| names(&there).any(|name| name == *wanted)) {
            return Device::Named(wanted.to_owned());
        }
        match Device::from_answer(kind, pactl(&[question]).as_deref()) {
            // The default can be what the PC plays although there's a microphone.
            Device::Missing => {
                let there = pactl(&["list", "short", "sources"]).unwrap_or_default();
                let first = names(&there).find(|name| is_name(name) && !is_monitor(name));
                first.map_or(Device::Missing, |name| Device::Named(name.to_owned()))
            }
            device => device,
        }
    }

    /// Opening a Bluetooth headset's microphone switches all of it to the
    /// poor sound of a call.
    pub(super) fn is_bluetooth(&self) -> bool {
        matches!(self, Device::Named(name) if name.starts_with("bluez_"))
    }
}

/// The second column of `pactl list short`.
fn names(list: &str) -> impl Iterator<Item = &str> {
    list.lines().filter_map(|line| line.split('\t').nth(1))
}

/// The microphones in what `pactl list sources` prints.
fn parse(list: &str) -> Vec<Microphone> {
    let mut found: Vec<Microphone> = Vec::new();
    // Each source is a paragraph, with its own fields one tab in.
    for source in list.split("\n\n") {
        let field = |key: &str| {
            let own = source.lines().filter_map(|line| line.strip_prefix('\t'));
            own.filter_map(|line| line.strip_prefix(key)).map(str::trim).find(|value| !value.is_empty())
        };
        let Some(id) = field("Name:").filter(|id| is_name(id) && !is_monitor(id)) else { continue };
        if field("Monitor of Sink:").is_some_and(|sink| sink != "n/a") {
            continue;
        }
        let name = field("Description:").unwrap_or(id).to_owned();
        found.push(Microphone { id: id.to_owned(), name, muted: field("Mute:") == Some("yes") });
    }
    found.truncate(MOST);
    found.sort_by_cached_key(|microphone| microphone.name.to_lowercase());
    found
}

/// What there is to choose from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Microphones {
    pub(crate) list: Vec<Microphone>,
    /// The one that's meant when none is chosen.
    pub(crate) default: Option<String>,
    /// There's something to record, or it can't be told.
    pub(crate) any: bool,
}

impl Microphones {
    pub(crate) fn find() -> Self {
        let list = pactl(&["list", "sources"]).map(|list| parse(&list)).unwrap_or_default();
        let device = Device::ask(Kind::Microphone, None);
        let any = device != Device::Missing;
        let default = if let Device::Named(name) = device { Some(name) } else { None };
        Self { list, default, any }
    }

    /// The one that's recorded when `chosen` was chosen.
    pub(crate) fn current(&self, chosen: Option<&str>) -> Option<&Microphone> {
        let named = |id: Option<&str>| self.list.iter().find(|m| Some(m.id.as_str()) == id);
        named(chosen).or_else(|| named(self.default.as_deref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pc_without_a_microphone_isnt_recorded_twice() {
        let mic = |answer| Device::from_answer(Kind::Microphone, answer);
        assert_eq!(mic(Some("alsa_input.usb-Yeti\n")), Device::Named("alsa_input.usb-Yeti".into()));
        assert_eq!(mic(Some("alsa_output.pci.monitor\n")), Device::Missing);
        assert_eq!(mic(Some("\n")), Device::Default);
        assert_eq!(mic(None), Device::Default, "no pactl here");
        assert_eq!(mic(Some("--help")), Device::Default, "never an option");
        assert_eq!(mic(Some("two words")), Device::Default);
    }

    #[test]
    fn microphones_are_listed_without_what_the_pc_plays() {
        let list = "\
Source #58
\tState: SUSPENDED
\tName: alsa_output.pci.analog-stereo.monitor
\tDescription: Monitor of Built-in Audio
\tMonitor of Sink: alsa_output.pci.analog-stereo
\tProperties:
\t\tdevice.class = \"monitor\"

Source #59
\tState: SUSPENDED
\tName: alsa_input.usb-Mic
\tDescription: USB Mikrofon f\u{fc}r St\u{fc}hle
\tMute: yes
\tMonitor of Sink: n/a
\tProperties:
\t\tdevice.description = \"another text\"
\t\tName: not this one

Source #60
\tName: combined
\tDescription: Everything played
\tMonitor of Sink: combined_sink

Source #61
\tName: --server=elsewhere
\tDescription: Not a name

Source #62
\tName: bluez_input.AA
\tMute: no
";
        let found = parse(list);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!((found[0].id.as_str(), found[0].name.as_str()), ("bluez_input.AA", "bluez_input.AA"));
        assert_eq!(found[1].name, "USB Mikrofon f\u{fc}r St\u{fc}hle");
        assert!(found[1].muted && !found[0].muted);
        assert!(parse("").is_empty());
    }

    #[test]
    fn a_microphone_thats_gone_gives_way_to_the_default() {
        let microphone = |id: &str| Microphone { id: id.into(), name: id.to_uppercase(), muted: false };
        let microphones = Microphones {
            list: vec![microphone("desk"), microphone("lid")],
            default: Some("lid".into()),
            any: true,
        };
        let current = |chosen| microphones.current(chosen).map(|m| m.id.as_str());
        assert_eq!(current(Some("desk")), Some("desk"));
        assert_eq!(current(Some("unplugged")), Some("lid"));
        assert_eq!(current(None), Some("lid"));
        assert_eq!(Microphones::default().current(None), None);
    }

    #[test]
    fn a_headsets_microphone_is_known_by_its_name() {
        assert!(Device::Named("bluez_input.AA_BB.0".into()).is_bluetooth());
        assert!(!Device::Named("alsa_input.usb".into()).is_bluetooth());
        assert!(!Device::Default.is_bluetooth());
        let short = "58\tspeakers.monitor\tPipeWire\ts32le\tIDLE\n59\tdesk\tPipeWire\n\nodd line\n";
        assert_eq!(names(short).collect::<Vec<_>>(), ["speakers.monitor", "desk"]);
    }
}
