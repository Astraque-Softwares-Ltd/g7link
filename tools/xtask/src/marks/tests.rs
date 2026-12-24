// SPDX-License-Identifier: GPL-3.0-or-later

use super::{check::names_file, manifest::raster_name, render::kotlin_text, *};

fn sample() -> Value {
    serde_json::json!({
        "makers": [
            { "token": "google", "name": "Google", "brands": ["google"], "manufacturers": ["google"],
              "symbol": { "light": "google.svg", "dark": "google.svg", "aspect": 1.0 },
              "wordmark": null, "source": "…", "notes": "" },
            { "token": "redmi", "name": "Redmi", "brands": ["redmi"], "manufacturers": [],
              "symbol": null,
              "wordmark": { "light": "redmi.wordmark.svg", "dark": null, "aspect": 3.5 },
              "source": "…", "notes": "unverified" }
        ],
        "no_mark_brands": ["oneplus", "iqoo"],
        "distros": [
            { "token": "debian", "name": "Debian", "ids": ["debian"],
              "symbol": { "light": "debian.svg", "dark": null, "aspect": 0.8 },
              "wordmark": null, "source": "…", "notes": "" },
            { "token": "popos", "name": "Pop!_OS", "ids": ["pop"],
              "symbol": null,
              "wordmark": { "light": "popos.wordmark.svg", "dark": "popos.wordmark.dark.png", "aspect": 4.25 },
              "source": "…", "notes": "" }
        ],
        "fallback_distro": { "name": "Tux", "symbol": { "light": "tux.svg", "dark": "tux.svg", "aspect": 0.84 },
                             "source": "…" }
    })
}

/// The problems found in `json`.
fn problems(json: &Value) -> Vec<String> {
    validate(&parse(json).unwrap())
}

/// The sample with one value replaced, and the problems it has.
fn with(pointer: &str, value: Value) -> String {
    let mut json = sample();
    *json.pointer_mut(pointer).unwrap_or_else(|| panic!("{pointer}")) = value;
    problems(&json).join("\n")
}

#[test]
fn the_checked_in_marks_are_valid_and_generated() {
    let root = crate::repo_root();
    let json: Value = serde_json::from_str(&fs::read_to_string(root.join(MANIFEST)).unwrap()).unwrap();
    let manifest = parse(&json).unwrap();
    assert_eq!(validate(&manifest), Vec::<String>::new());
    assert_eq!(check_files(&root, &manifest), Vec::<String>::new());
    for (path, content) in [
        (RUST_OUT, render_rust(&manifest)),
        (QML_OUT, render_qml(&manifest)),
        (KOTLIN_OUT, render_kotlin(&manifest)),
    ] {
        let on_disk = fs::read_to_string(root.join(path)).unwrap_or_default();
        assert!(on_disk == content, "{path} is out of date: run `cargo xtask marks`");
    }
}

#[test]
fn a_manifest_in_the_contracts_shape_renders_all_three_tables() {
    let manifest = parse(&sample()).unwrap();
    assert_eq!(validate(&manifest), Vec::<String>::new());
    assert_eq!(manifest.tux.token, "tux");
    assert_eq!(manifest.makers[1].mark.symbol, None);

    let rust = render_rust(&manifest);
    assert!(rust.starts_with("// SPDX-License-Identifier: MPL-2.0\n"));
    for line in [
        "pub(crate) const MAKERS: &[&str] = &[\n    \"google\",\n    \"redmi\",\n];",
        "    (\"redmi\", \"redmi\"),",
        "pub(crate) const MAKER_MANUFACTURERS: &[(&str, &str)] = &[\n    (\"google\", \"google\"),\n];",
        "    \"iqoo\",",
        "    (\"pop\", \"popos\"),",
    ] {
        assert!(rust.contains(line), "{line}\n{rust}");
    }
    assert_eq!(rust.matches("#[rustfmt::skip]").count(), 6);

    let qml = render_qml(&manifest);
    assert!(qml.starts_with("// SPDX-License-Identifier: GPL-3.0-or-later\n"));
    for line in [
        "symbol: { light: \"qrc:/marks/makers/google.svg\", dark: \"qrc:/marks/makers/google.svg\", aspect: 1 }",
        "wordmark: { light: \"qrc:/marks/makers/redmi.wordmark.svg\", dark: null, aspect: 3.5 }",
        "        \"popos\": {\n            name: \"Pop!_OS\",",
        "symbol: { light: \"qrc:/marks/distros/tux.svg\", dark: \"qrc:/marks/distros/tux.svg\", aspect: 0.84 }",
    ] {
        assert!(qml.contains(line), "{line}\n{qml}");
    }

    let kotlin = render_kotlin(&manifest);
    for line in [
        "symbol = MarkSlot(0.8f, R.drawable.mark_distro_debian, null),",
        "wordmark = MarkSlot(4.25f, R.drawable.mark_distro_popos_wordmark, R.drawable.mark_distro_popos_wordmark_dark),",
        "symbol = MarkSlot(0.84f, R.drawable.mark_distro_tux, R.drawable.mark_distro_tux),",
        "        \"popos\",\n                \"Pop!_OS\",",
    ] {
        assert!(kotlin.contains(line), "{line}\n{kotlin}");
    }
    assert!(!kotlin.contains("google"), "the phone carries no maker");
    assert_eq!(kotlin_text("A \"b\" $c\\"), "\"A \\\"b\\\" \\$c\\\\\"");
}

#[test]
fn tokens_are_short_lowercase_names_listed_once() {
    assert!(with("/makers/0/token", "Google".into()).contains("a token is 1 to 24"));
    assert!(with("/makers/0/token", "x".repeat(25).into()).contains("a token is 1 to 24"));
    assert!(with("/distros/1/token", "pop-os".into()).contains("a token is 1 to 24"));
    assert!(with("/makers/1/token", "google".into()).contains("maker `google` is listed twice"));
    assert!(with("/distros/0/token", "tux".into()).contains("no distribution can be `tux`"));
}

#[test]
fn an_alias_leads_to_one_token_only() {
    assert!(
        with("/makers/1/brands", serde_json::json!(["redmi", "google"]))
            .contains("brand `google` leads to both")
    );
    assert!(
        with("/distros/1/ids", serde_json::json!(["pop", "debian"])).contains("ID `debian` leads to both")
    );
    assert!(with("/no_mark_brands/0", "redmi".into()).contains("brand `redmi` is also in no_mark_brands"));
    assert!(with("/makers/1/brands/0", "Redmi".into()).contains("\"Redmi\" is not normalised"));
    assert!(with("/makers/1/brands/0", "red mi".into()).contains("is not normalised"));
    assert!(with("/distros/1/ids/0", "Pop".into()).contains("not a lowercase os-release ID"));
    assert!(with("/distros/1/ids", serde_json::json!([])).contains("no os-release ID leads to it"));
    assert!(with("/makers/1/brands", serde_json::json!([])).contains("no brand or manufacturer leads to it"));
    assert!(with("/no_mark_brands/1", "oneplus".into()).contains("`oneplus` is listed twice"));
}

#[test]
fn every_slot_names_a_file_of_its_own_token_and_a_sane_aspect() {
    assert!(with("/makers/1/wordmark/light", Value::Null).contains("names no file for either theme"));
    assert!(with("/makers/1/wordmark", Value::Null).contains("neither a symbol nor a wordmark"));
    assert!(with("/makers/1/wordmark/aspect", 8.5.into()).contains("aspect 8.5 is outside 0.2 to 8"));
    assert!(with("/distros/0/symbol/aspect", 0.1.into()).contains("aspect 0.1 is outside"));
    assert!(with("/fallback_distro/symbol/aspect", 0.0.into()).contains("`tux`'s symbol: aspect 0"));
    for file in
        ["google.svg", "../redmi.svg", "redmi.svg.gz", "Redmi.svg", "redmi..svg", "redmi_dark.svg", "redmi"]
    {
        assert!(with("/makers/1/wordmark/light", file.into()).contains("must be named `redmi"), "{file}");
    }
    assert!(with("/makers/1/name", " Redmi".into()).contains("must be plain text"));
    assert!(with("/makers/1/name", "".into()).contains("must be plain text"));
    // A malformed manifest is an error, not a guess.
    let mut json = sample();
    json["makers"][0]["symbol"]["aspect"] = "wide".into();
    assert!(parse(&json).is_err());
    json = sample();
    json["distros"][0]["symbol"]["dark"] = 1.into();
    assert!(parse(&json).is_err());
    json = sample();
    json.as_object_mut().unwrap().remove("fallback_distro");
    assert!(parse(&json).is_err());
}

#[test]
fn a_file_is_named_as_a_whole_word() {
    let text = "| Google | `assets/marks/makers/google.svg` |\nTux: tux.svg.\n";
    assert!(names_file(text, "google.svg"));
    assert!(names_file(text, "tux.svg"));
    assert!(!names_file("xgoogle.svg", "google.svg"));
    assert!(!names_file("google.svgz", "google.svg"));
    assert!(!names_file("redmi.google.svg", "google.svg"));
    assert!(!names_file("", "google.svg"));
    assert_eq!(raster_name("ubuntu.wordmark.dark.svg"), "mark_distro_ubuntu_wordmark_dark");
    assert_eq!(raster_name("tux.svg"), "mark_distro_tux");
}

/// A scratch repository holding the sample's files, removed when dropped.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let root = std::env::temp_dir().join(format!("xtask-marks-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for dir in [MAKER_DIR, DISTRO_DIR, RASTER_DIR] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    let manifest = parse(&sample()).unwrap();
    let mut credits = String::from("# Trademarks\n");
    for (dir, mark) in manifest
        .makers
        .iter()
        .map(|x| (MAKER_DIR, &x.mark))
        .chain(manifest.distro_marks().map(|mark| (DISTRO_DIR, mark)))
    {
        for file in mark.files() {
            fs::write(root.join(dir).join(file), "<svg/>").unwrap();
            credits.push_str(&format!("| {} | `{dir}/{file}` |\n", mark.name));
            if dir == DISTRO_DIR {
                fs::write(root.join(RASTER_DIR).join(format!("{}.webp", raster_name(file))), "RIFF").unwrap();
            }
        }
    }
    fs::write(root.join(RASTER_DIR).join("ic_launcher.webp"), "RIFF").unwrap();
    fs::write(root.join(TRADEMARKS), credits).unwrap();
    Scratch(root)
}

#[test]
fn every_named_file_ships_credited_and_within_its_cap() {
    let manifest = parse(&sample()).unwrap();
    let repo = scratch("files");
    let root = repo.0.as_path();
    assert_eq!(check_files(root, &manifest), Vec::<String>::new());

    fs::remove_file(root.join(MAKER_DIR).join("redmi.wordmark.svg")).unwrap();
    fs::write(root.join(DISTRO_DIR).join("debian.svg"), vec![b' '; 65 * 1024]).unwrap();
    fs::write(root.join(DISTRO_DIR).join("popos.wordmark.dark.png"), vec![b' '; 49 * 1024]).unwrap();
    fs::write(root.join(MAKER_DIR).join("samsung.svg"), "<svg/>").unwrap();
    fs::remove_file(root.join(RASTER_DIR).join("mark_distro_tux.webp")).unwrap();
    fs::write(root.join(RASTER_DIR).join("mark_distro_debian.png"), "PNG").unwrap();
    fs::write(root.join(RASTER_DIR).join("mark_distro_popos_wordmark.webp"), vec![b' '; 25 * 1024]).unwrap();
    fs::write(root.join(RASTER_DIR).join("mark_distro_zorin.webp"), "RIFF").unwrap();
    let credits = fs::read_to_string(root.join(TRADEMARKS)).unwrap().replace("google.svg", "google-g.svg");
    fs::write(root.join(TRADEMARKS), credits).unwrap();

    let found = check_files(root, &manifest).join("\n");
    for problem in [
        "assets/marks/makers/redmi.wordmark.svg is missing",
        "assets/marks/distros/debian.svg: 65 KB, over the 64 KB cap",
        "assets/marks/distros/popos.wordmark.dark.png: 49 KB, over the 48 KB cap",
        "assets/marks/makers/samsung.svg ships, but",
        "mark_distro_tux.webp (rendered from tux.svg) is missing",
        "mark_distro_debian is there more than once",
        "mark_distro_popos_wordmark.webp: 25 KB, over the 24 KB cap",
        "mark_distro_zorin.webp ships, but",
        "TRADEMARKS.md doesn't name google.svg",
    ] {
        assert!(found.contains(problem), "{problem}\n{found}");
    }
    assert!(!found.contains("ic_launcher"), "{found}");
}

#[test]
fn the_totals_have_caps() {
    let manifest = parse(&sample()).unwrap();
    let repo = scratch("totals");
    let root = repo.0.as_path();
    // Files each within its own cap, past the total's.
    let mut json = sample();
    let distros = json["distros"].as_array_mut().unwrap();
    for i in 0..22 {
        let token = format!("d{i}");
        distros.push(serde_json::json!({ "token": token, "name": token, "ids": [token],
            "symbol": { "light": format!("{token}.svg"), "dark": null, "aspect": 1.0 } }));
        fs::write(root.join(DISTRO_DIR).join(format!("{token}.svg")), vec![b' '; 40 * 1024]).unwrap();
        fs::write(root.join(RASTER_DIR).join(format!("mark_distro_{token}.webp")), vec![b' '; 24 * 1024])
            .unwrap();
    }
    let bigger = parse(&json).unwrap();
    assert_eq!(validate(&bigger), Vec::<String>::new());
    let found = check_files(root, &bigger).join("\n");
    assert!(found.contains("KB in all, over the 600 KB cap"), "{found}");
    assert!(found.contains("KB in all, over the 500 KB cap"), "{found}");
    assert!(!check_files(root, &manifest).is_empty(), "the extra files ship unnamed");
}
