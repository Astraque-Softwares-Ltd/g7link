// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    ffi::{CString, OsString},
    fs,
    os::unix::ffi::OsStrExt,
    time::Duration,
};

use g7link_core::remote_limits;

use super::{
    cache::MAX_KNOWN,
    entry::{
        MAX_ENTRY_BYTES, Parsed, application_dirs_in, locale_candidates, parse_entry, read_capped, valid_id,
    },
    icon::{PNG_SIGNATURE, Rendered, icon_key, make_icon},
    unit::cgroup_app_id,
    *,
};

struct Fixture {
    root: tempfile::TempDir,
    dirs: Vec<PathBuf>,
    proc: PathBuf,
    cache: Cache,
    render: fn(&str, u32) -> Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let dirs = vec![root.path().join("user"), root.path().join("system")];
        let proc = root.path().join("proc");
        for dir in dirs.iter().chain([&proc]) {
            fs::create_dir_all(dir).unwrap();
        }
        Self { root, dirs, proc, cache: Cache::default(), render: stub_png }
    }

    fn write(&self, folder: usize, id: &str, text: &str) {
        fs::write(self.dirs[folder].join(format!("{id}.desktop")), text).unwrap();
    }

    fn cgroup(&self, pid: u32, unit: &str) {
        let dir = self.proc.join(pid.to_string());
        fs::create_dir_all(&dir).unwrap();
        let line = format!("0::/user.slice/user-1000.slice/user@1000.service/app.slice/{unit}\n");
        fs::write(dir.join("cgroup"), line).unwrap();
    }

    fn identify_at(&self, class: &str, pid: u32, now: Instant) -> Option<Arc<AppIdentity>> {
        let languages = ["de_DE".to_owned(), "de".to_owned()];
        let src = Sources { dirs: &self.dirs, proc: &self.proc, languages: &languages, render: self.render };
        identify_in(&self.cache, &src, class, pid, now)
    }

    fn identify(&self, class: &str, pid: u32) -> Option<Arc<AppIdentity>> {
        self.identify_at(class, pid, Instant::now())
    }

    fn id(&self, class: &str, pid: u32) -> Option<String> {
        self.identify(class, pid).map(|app| app.id.clone())
    }

    fn name(&self, class: &str, pid: u32) -> Option<String> {
        self.identify(class, pid).map(|app| app.name.clone())
    }
}

fn app(name: &str, extra: &str) -> String {
    format!("[Desktop Entry]\nType=Application\nName={name}\nIcon=app\n{extra}")
}

fn stub_png(icon: &str, edge: u32) -> Vec<u8> {
    let mut png = PNG_SIGNATURE.to_vec();
    png.extend_from_slice(format!("{icon}@{edge}").as_bytes());
    png
}

fn no_png(_: &str, _: u32) -> Vec<u8> {
    Vec::new()
}

fn entry(text: &str, languages: &[&str]) -> Option<Parsed> {
    let languages: Vec<String> = languages.iter().map(|&l| l.to_owned()).collect();
    parse_entry(text, &languages)
}

fn name_of(text: &str, languages: &[&str]) -> String {
    match entry(text, languages) {
        Some(Parsed::App(entry)) => entry.name,
        other => panic!("not an app: {other:?}"),
    }
}

#[test]
fn finds_an_entry_by_its_id() {
    let fx = Fixture::new();
    fx.write(1, "com.anthropic.Claude", &app("Claude", ""));
    fx.write(1, "chrome-kelvin", &app("Kelvin - Chrome", ""));
    fx.write(1, "gimp", &app("GIMP", ""));
    fx.write(0, "org.example.Mine", &app("Mine", ""));
    fx.write(1, "org.example.Mine", &app("Theirs", ""));

    let claude = fx.identify("com.anthropic.Claude", 0).unwrap();
    assert_eq!((claude.id.as_str(), claude.name.as_str()), ("com.anthropic.Claude", "Claude"));
    assert_eq!(fx.name("chrome-kelvin", 0).as_deref(), Some("Kelvin - Chrome"));
    assert_eq!(fx.id("Gimp", 0).as_deref(), Some("gimp"), "the class in lowercase");
    assert_eq!(fx.name("org.example.Mine", 0).as_deref(), Some("Mine"), "the first folder wins");
    assert_eq!(fx.identify("org.example.Missing", 0), None);
    assert_eq!(fx.identify("", 0), None);
}

#[test]
fn finds_an_entry_by_startup_wm_class_ignoring_case() {
    let fx = Fixture::new();
    fx.write(1, "chrome-profile-1", &app("Kelvin", "StartupWMClass=Chrome-Kelvin\n"));
    fx.write(1, "org.example.Plain", &app("Plain", ""));
    assert_eq!(fx.id("chrome-KELVIN", 0).as_deref(), Some("chrome-profile-1"));
    assert_eq!(fx.id("CHROME-KELVIN", 0).as_deref(), Some("chrome-profile-1"));
    assert_eq!(fx.identify("Plain", 0), None);
}

#[test]
fn the_wm_class_index_is_rebuilt_at_most_once_a_minute() {
    let fx = Fixture::new();
    let start = Instant::now();
    assert_eq!(fx.identify_at("Later", 0, start), None);
    fx.write(0, "later-app", &app("Later", "StartupWMClass=Later\n"));
    fx.write(0, "other-app", &app("Other", "StartupWMClass=Other\n"));
    assert_eq!(fx.identify_at("Other", 0, start + Duration::from_secs(10)), None, "not rebuilt yet");
    let later = fx.identify_at("Later", 0, start + Duration::from_secs(61));
    assert_eq!(later.map(|app| app.id.clone()).as_deref(), Some("later-app"));
    let other = fx.identify_at("Other", 0, start + Duration::from_secs(71));
    assert_eq!(other.map(|app| app.id.clone()).as_deref(), Some("other-app"));
}

#[test]
fn finds_an_entry_by_the_unit_the_process_runs_in() {
    let fx = Fixture::new();
    fx.write(1, "chrome-kelvin", &app("Kelvin", ""));
    fx.write(1, "org.mozilla.firefox", &app("Firefox", ""));
    fx.cgroup(4242, r"app-gnome-chrome\x2dkelvin-4242.scope");
    fx.cgroup(5000, "app-flatpak-org.mozilla.firefox-12.scope");
    assert_eq!(fx.id("", 4242).as_deref(), Some("chrome-kelvin"));
    assert_eq!(fx.id("electron", 4242).as_deref(), Some("chrome-kelvin"));
    assert_eq!(fx.id("electron", 5000).as_deref(), Some("org.mozilla.firefox"), "per process");
    assert_eq!(fx.identify("electron", 6000), None, "no such process");
}

#[test]
fn reads_the_app_id_from_a_cgroup_line() {
    let id = |unit: &str| {
        cgroup_app_id(&format!("0::/user.slice/user-1000.slice/user@1000.service/app.slice/{unit}"))
    };
    assert_eq!(id(r"app-gnome-chrome\x2dkelvin-60921.scope").as_deref(), Some("chrome-kelvin"));
    assert_eq!(id("app-gnome-com.anthropic.Claude-7096.scope").as_deref(), Some("com.anthropic.Claude"));
    assert_eq!(id("app-flatpak-org.mozilla.firefox-1234.scope").as_deref(), Some("org.mozilla.firefox"));
    assert_eq!(id("app-dex-org.kde.konsole-8a1f2c.scope").as_deref(), Some("org.kde.konsole"));
    assert_eq!(id("app-com.anthropic.Claude-7096.scope").as_deref(), Some("com.anthropic.Claude"));
    assert_eq!(
        id(r"app-org.gnome.Evolution\x2dalarm\x2dnotify@autostart.service").as_deref(),
        Some("org.gnome.Evolution-alarm-notify")
    );
    assert_eq!(id("app-kde-org.kde.dolphin@a1b2.service").as_deref(), Some("org.kde.dolphin"));
    assert_eq!(id("app-org.gnome.Calculator.service").as_deref(), Some("org.gnome.Calculator"));
    assert_eq!(
        id("app-g7linux-g7link-f980c7374cbe46bc9a3ddaada2478590.service").as_deref(),
        Some("g7link"),
        "G7 Linux's own launches"
    );
    assert_eq!(id(r"app-gnome-org.gnome.Ptyxis-77.scope/sub.scope").as_deref(), Some("org.gnome.Ptyxis"));
    assert_eq!(
        cgroup_app_id(
            "1:name=systemd:/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-gimp-77.scope"
        )
        .as_deref(),
        Some("gimp")
    );

    for unit in [
        "",
        "app.slice",
        "session-2.scope",
        r"app-gnome\x2dsession\x2dmanager.slice",
        "app-gnome-a-b-c-1.scope",
        "app-gnome-foo-.scope",
        r"app-gnome-bad\x2-1.scope",
        r"app-gnome-bad\q2d-1.scope",
        r"app-gnome-..\x2f..\x2fetc\x2fpasswd-1.scope",
        r"app-gnome-a\x2fb-1.scope",
        "app-gnome-..-1.scope",
        "app-gnome-.hidden-1.scope",
        r"app-gnome-a\x00b-1.scope",
    ] {
        assert_eq!(id(unit), None, "{unit}");
    }
    assert_eq!(cgroup_app_id("4:cpu:/user.slice/app-gnome-gimp-77.scope"), None, "not systemd's hierarchy");
    assert_eq!(cgroup_app_id("garbage"), None);
}

#[test]
fn picks_the_name_in_the_users_language() {
    let text = "# A comment\n[Desktop Entry]\nName=Files\nName[de]=Dateien\nName[de_DE]=Dateien (DE)\n\
                Name[fr]=Fichiers\nName[es]=\n\n[Desktop Action new]\nName[de_DE]=Neues Fenster\n";
    assert_eq!(name_of(text, &["de_DE", "de"]), "Dateien (DE)");
    assert_eq!(name_of(text, &["de_AT", "de"]), "Dateien");
    assert_eq!(name_of(text, &["fr_FR", "fr"]), "Fichiers");
    assert_eq!(name_of(text, &["es_ES", "es"]), "Files", "empty translations don't count");
    assert_eq!(name_of(text, &[]), "Files");
    assert_eq!(name_of("[Desktop Entry]\nName= Tab\\tName\\s2 \n", &[]), "Tab Name 2");

    let long = name_of(&format!("[Desktop Entry]\nName={}\n", "é".repeat(40)), &[]);
    assert_eq!(long, "é".repeat(32));
    assert!(long.len() <= remote_limits::MAX_STATE_APP);

    assert_eq!(entry("Name=Files\n", &[]), None, "no group");
    assert_eq!(entry("[Desktop Entry]\nIcon=x\n", &[]), None, "no name");

    assert_eq!(locale_candidates("de_DE.UTF-8"), ["de_DE", "de"]);
    assert_eq!(locale_candidates("pt_BR:pt:en_US"), ["pt_BR", "pt", "en_US", "en"]);
    assert_eq!(locale_candidates("sr_RS@latin"), ["sr_RS", "sr"]);
    assert!(locale_candidates("C.UTF-8").is_empty());
    assert!(locale_candidates("POSIX").is_empty());
}

#[test]
fn hidden_entries_count_as_removed() {
    let fx = Fixture::new();
    fx.write(0, "org.example.Gone", "[Desktop Entry]\nHidden=true\n");
    fx.write(1, "org.example.Gone", &app("Gone", "StartupWMClass=GoneClass\n"));
    fx.write(1, "org.example.Kept", &app("Kept", "StartupWMClass=KeptClass\nHidden=false\n"));
    assert_eq!(fx.identify("org.example.Gone", 0), None);
    assert_eq!(fx.identify("GoneClass", 0), None);
    assert_eq!(fx.name("keptclass", 0).as_deref(), Some("Kept"));
    assert_eq!(entry("[Desktop Entry]\nName=A\nHidden=true\n", &[]), Some(Parsed::Hidden));
}

#[test]
fn ids_never_leave_the_application_folders() {
    let fx = Fixture::new();
    fs::write(fx.root.path().join("outside.desktop"), app("Outside", "")).unwrap();
    for class in ["../outside", "..", "user/../../outside", ".hidden", "a\0b", r"..\outside"] {
        assert_eq!(fx.identify(class, 0), None, "{class:?}");
    }
    fx.cgroup(9, r"app-gnome-..\x2foutside-9.scope");
    assert_eq!(fx.identify("", 9), None);
    assert!(!valid_id("../outside"));
    assert!(!valid_id(&"a".repeat(MAX_ID_LEN + 1)));
    assert!(valid_id("org.gnome.Nautilus"));
}

#[test]
fn oversized_entries_are_passed_over() {
    let fx = Fixture::new();
    let padding = "x".repeat(usize::try_from(MAX_ENTRY_BYTES).unwrap());
    let big = format!("{}# {padding}\n", app("Big", "StartupWMClass=BigClass\n"));
    fx.write(0, "org.example.Big", &big);
    fx.write(1, "org.example.Big", &app("Small", ""));
    assert_eq!(fx.name("org.example.Big", 0).as_deref(), Some("Small"));
    assert_eq!(fx.identify("BigClass", 0), None);

    let path = fx.root.path().join("exact");
    fs::write(&path, vec![b'a'; 100]).unwrap();
    assert_eq!(read_capped(&path, 100).map(|bytes| bytes.len()), Some(100));
    assert_eq!(read_capped(&path, 99), None);
    assert_eq!(read_capped(fx.root.path(), 100), None, "a folder");
}

#[test]
fn a_fifo_in_place_of_an_entry_does_not_hang() {
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let fx = Fixture::new();
        let fifo = fx.dirs[0].join("org.example.Fifo.desktop");
        let path = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: `path` is a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        fx.write(1, "org.example.Other", &app("Other", "StartupWMClass=OtherClass\n"));
        let _ = done.send((fx.identify("org.example.Fifo", 0), fx.name("OtherClass", 0)));
    });
    let (fifo, other) = finished.recv_timeout(Duration::from_secs(10)).expect("lookups finish");
    assert_eq!(fifo, None);
    assert_eq!(other.as_deref(), Some("Other"));
}

#[test]
fn icon_keys_are_16_lowercase_hex_digits_of_blake3() {
    assert_eq!(icon_key(b""), "af1349b9f5f9a1a6");
    let key = icon_key(&stub_png("app", 96));
    assert_eq!(key.len(), remote_limits::ICON_KEY_LEN);
    assert!(key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{key}");

    let fx = Fixture::new();
    fx.write(0, "org.example.App", &app("App", ""));
    let icon = fx.identify("org.example.App", 0).unwrap().icon.clone().unwrap();
    assert_eq!(*icon.png, stub_png("app", 96));
    assert_eq!(icon.key, icon_key(&icon.png));
}

#[test]
fn icons_fit_the_phones_limit() {
    fn big_at_96(icon: &str, edge: u32) -> Vec<u8> {
        let mut png = stub_png(icon, edge);
        if edge == 96 {
            png.resize(remote_limits::MAX_ICON_BYTES + 1, 0);
        }
        png
    }
    fn always_big(_: &str, _: u32) -> Vec<u8> {
        let mut png = PNG_SIGNATURE.to_vec();
        png.resize(remote_limits::MAX_ICON_BYTES + 1, 0);
        png
    }
    fn not_png(_: &str, _: u32) -> Vec<u8> {
        b"GIF89a".to_vec()
    }
    let png = |rendered: Rendered| match rendered {
        Rendered::Icon(icon) => Some(icon.png.to_vec()),
        _ => None,
    };
    assert_eq!(png(make_icon(big_at_96, "app")), Some(stub_png("app", 64)));
    assert_eq!(make_icon(always_big, "app"), Rendered::Missing);
    assert_eq!(make_icon(not_png, "app"), Rendered::Missing);
    assert_eq!(make_icon(no_png, "app"), Rendered::Failed);
    assert_eq!(png(make_icon(stub_png, "org.gnome.Foo.svg")), Some(stub_png("org.gnome.Foo", 96)));
    for hostile in ["../icon", "icons/app", "", ".hidden", "/nonexistent/g7link/icon.png", "a\nb"] {
        assert_eq!(make_icon(stub_png, hostile), Rendered::Missing, "{hostile:?}");
    }
}

#[test]
fn a_media_players_desktop_entry_gives_its_apps_icon() {
    let fx = Fixture::new();
    fx.write(0, "org.example.Player", &app("Player", ""));
    fx.write(1, "com.example.Flat", &app("Flat", "StartupWMClass=FlatPlayer\n"));
    fx.write(0, "org.example.Plain", "[Desktop Entry]\nType=Application\nName=Plain\n");
    let languages: Vec<String> = Vec::new();
    let src = Sources { dirs: &fx.dirs, proc: &fx.proc, languages: &languages, render: stub_png };
    let icon = |entry: &str| icon_for_entry_in(&fx.cache, &src, entry, Instant::now());

    let (key, png) = icon("org.example.Player").unwrap();
    assert_eq!(png, stub_png("app", 96));
    assert_eq!(key, icon_key(&png));
    assert_eq!(key.len(), remote_limits::ICON_KEY_LEN);
    assert!(key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{key}");
    assert_eq!(icon(" org.example.Player.desktop ").map(|(k, _)| k), Some(key), "with its extension");
    assert!(icon("flatplayer").is_some(), "by the entry's StartupWMClass");
    assert_eq!(icon("org.example.Plain"), None, "an entry without an icon");
    for hostile in ["", "../org.example.Player", "org.example.Missing", "a\nb"] {
        assert_eq!(icon(hostile), None, "{hostile:?}");
    }
}

#[test]
fn an_icon_that_could_not_be_drawn_is_tried_again() {
    let mut fx = Fixture::new();
    fx.write(0, "org.example.App", &app("App", ""));
    fx.render = no_png;
    let start = Instant::now();
    assert_eq!(fx.identify_at("org.example.App", 0, start).unwrap().icon, None);
    fx.render = stub_png;
    assert_eq!(fx.identify_at("org.example.App", 0, start + Duration::from_secs(10)).unwrap().icon, None);
    let later = fx.identify_at("org.example.App", 0, start + Duration::from_secs(61)).unwrap();
    assert!(later.icon.is_some());
}

#[test]
fn misses_are_remembered_for_a_minute() {
    let fx = Fixture::new();
    let start = Instant::now();
    assert_eq!(fx.identify_at("org.example.App", 0, start), None);
    fx.write(0, "org.example.App", &app("App", ""));
    assert_eq!(fx.identify_at("org.example.App", 0, start + Duration::from_secs(30)), None);
    assert!(
        fx.identify_at("org.example.App", 7, start + Duration::from_secs(30)).is_some(),
        "another process"
    );
    assert!(fx.identify_at("org.example.App", 0, start + Duration::from_secs(61)).is_some());
}

#[test]
fn identities_are_cached_and_bounded() {
    let fx = Fixture::new();
    fx.write(0, "org.example.App", &app("App", ""));
    let first = fx.identify("org.example.App", 0).unwrap();
    fs::remove_file(fx.dirs[0].join("org.example.App.desktop")).unwrap();
    let again = fx.identify("org.example.App", 0).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
    for n in 0..MAX_KNOWN {
        fx.write(0, &format!("org.example.App{n}"), &app("App", ""));
        assert!(fx.identify(&format!("org.example.App{n}"), 0).is_some());
    }
    assert_eq!(fx.cache.lock().apps.len(), MAX_KNOWN);
    assert_eq!(fx.identify("org.example.App", 0), None, "forgotten, and its file is gone");
}

#[test]
fn lists_the_application_folders_in_order() {
    let dirs = application_dirs_in(
        Some("/home/u/.local/share".into()),
        Some("/usr/share:relative:/var/lib/flatpak/exports/share/".into()),
        Some("/home/u".into()),
    );
    let want: Vec<PathBuf> = [
        "/home/u/.local/share/applications",
        "/usr/share/applications",
        "/var/lib/flatpak/exports/share/applications",
        "/home/u/.local/share/flatpak/exports/share/applications",
        "/var/lib/snapd/desktop/applications",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect();
    assert_eq!(dirs, want);
    let defaults = application_dirs_in(None, Some(OsString::new()), None);
    assert_eq!(
        defaults[..2],
        [PathBuf::from("/usr/local/share/applications"), "/usr/share/applications".into()]
    );
}
