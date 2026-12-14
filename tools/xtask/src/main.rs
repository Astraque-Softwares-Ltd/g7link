// SPDX-License-Identifier: GPL-3.0-or-later
//! Repository automation. Run as `cargo xtask <task>`.
//!
//! - `tokens`: generates the desktop theme's tokens (`desktop/app/qml/Tokens.qml`),
//!   the phone's agent palette and tints (`AgentPalette.kt`) and the launcher's
//!   agent palette (`docs/design/agent-palette.json`) from
//!   `docs/design/tokens.json`, the single source of truth, after checking its
//!   contrast.
//! - `tokens --check`: fails if a generated file is out of date (CI).
//! - `notices <out>`: the third-party notices shipped with the desktop app.
//! - `strings [--check]`: the desktop app's Rust-built text for Qt's
//!   translation tools (`desktop/app/i18n/rust_strings.h`).
//! - `marks [--check]`: the device marks' tables for the protocol crate, the
//!   desktop app and the phone, from `assets/marks/marks.json`, after checking
//!   it and the files it names.

mod marks;
mod notices;
mod palette;
mod strings;

use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

const TOKENS: &str = "docs/design/tokens.json";
const QML_OUT: &str = "desktop/app/qml/Tokens.qml";
const KOTLIN_OUT: &str = "android/app/src/main/kotlin/app/g7link/android/ui/theme/AgentPalette.kt";
const LAUNCHER_OUT: &str = "docs/design/agent-palette.json";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["tokens"] => tokens(false),
        ["tokens", "--check"] => tokens(true),
        ["notices", rest @ ..] => notices::run(rest),
        ["strings"] => strings::run(false),
        ["strings", "--check"] => strings::run(true),
        ["marks"] => marks::run(false),
        ["marks", "--check"] => marks::run(true),
        _ => {
            eprintln!(
                "usage: cargo xtask tokens [--check] | strings [--check] | marks [--check] | notices <out> [--target <triple>]"
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn repo_root() -> PathBuf {
    // tools/xtask → repository root.
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("xtask lives two levels deep").to_owned()
}

fn tokens(check: bool) -> Result<()> {
    let root = repo_root();
    let source = fs::read_to_string(root.join(TOKENS)).with_context(|| format!("reading {TOKENS}"))?;
    let tokens: Value = serde_json::from_str(&source).with_context(|| format!("parsing {TOKENS}"))?;
    validate(&tokens)?;
    let outputs = [
        (QML_OUT, render_qml(&tokens)?),
        (KOTLIN_OUT, palette::render_kotlin(&tokens)?),
        (LAUNCHER_OUT, palette::render_launcher(&tokens)?),
    ];
    write_generated(&root, &outputs, check, "tokens")?;
    if check {
        println!("generated theme files are up to date");
    }
    Ok(())
}

/// Writes each generated file (path from the repository root, content), or
/// with `check` fails naming those that differ from it; `task` is the
/// `cargo xtask` task that writes them.
fn write_generated(root: &Path, outputs: &[(&str, String)], check: bool, task: &str) -> Result<()> {
    let mut stale = Vec::new();
    for (path, content) in outputs {
        let out = root.join(path);
        if check {
            if fs::read_to_string(&out).unwrap_or_default() != *content {
                stale.push(*path);
            }
        } else {
            if let Some(dir) = out.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::write(&out, content).with_context(|| format!("writing {path}"))?;
            println!("wrote {path}");
        }
    }
    if !stale.is_empty() {
        bail!("out of date: {}; run `cargo xtask {task}`", stale.join(", "));
    }
    Ok(())
}

/// Color roles every palette must define (Material You names).
const ROLES: &[&str] = &[
    "primary",
    "onPrimary",
    "primaryContainer",
    "onPrimaryContainer",
    "secondaryContainer",
    "onSecondaryContainer",
    "surface",
    "surfaceContainerLow",
    "surfaceContainer",
    "surfaceContainerHigh",
    "surfaceContainerHighest",
    "onSurface",
    "onSurfaceVariant",
    "outline",
    "outlineVariant",
];

/// Catches mistakes in the token file before they reach the theme.
fn validate(tokens: &Value) -> Result<()> {
    let variants = tokens
        .pointer("/themes/quiet/variants")
        .and_then(Value::as_object)
        .context("missing quiet variants")?;
    // The G7 theme carries its own status colors.
    for (variant, palette) in variants {
        let name = format!("quiet.{variant}");
        check_palette(Some(palette), &name)?;
        check_contrast(Some(palette), Some(palette), &name)?;
    }
    palette::check(tokens)
}

fn check_palette(palette: Option<&Value>, name: &str) -> Result<()> {
    let palette = palette.and_then(Value::as_object).with_context(|| format!("{name}: missing palette"))?;
    for role in ROLES {
        let color =
            palette.get(*role).and_then(Value::as_str).with_context(|| format!("{name}: missing {role}"))?;
        if !is_hex_color(color) {
            bail!("{name}.{role}: {color:?} is not a #RRGGBB color");
        }
    }
    Ok(())
}

fn parse_rgb(hex: &str) -> Result<(u8, u8, u8)> {
    if !is_hex_color(hex) {
        bail!("{hex:?} is not a #RRGGBB color");
    }
    let r = u8::from_str_radix(&hex[1..3], 16)?;
    let g = u8::from_str_radix(&hex[3..5], 16)?;
    let b = u8::from_str_radix(&hex[5..7], 16)?;
    Ok((r, g, b))
}

fn relative_luminance((r, g, b): (u8, u8, u8)) -> f64 {
    let chan = |c: u8| {
        let s = f64::from(c) / 255.0;
        if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * chan(r) + 0.7152 * chan(g) + 0.0722 * chan(b)
}

fn contrast_ratio(fg: &str, bg: &str) -> Result<f64> {
    let l1 = relative_luminance(parse_rgb(fg)?);
    let l2 = relative_luminance(parse_rgb(bg)?);
    let (bright, dark) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    Ok((bright + 0.05) / (dark + 0.05))
}

/// Enforces WCAG 2.1 AA (>= 4.5:1) contrast for all text and status pairs.
fn check_contrast(palette: Option<&Value>, status: Option<&Value>, name: &str) -> Result<()> {
    let p = palette.and_then(Value::as_object).with_context(|| format!("{name}: missing palette"))?;
    let s = status.and_then(Value::as_object).with_context(|| format!("{name}: missing status"))?;
    let get_p = |k: &str| p.get(k).and_then(Value::as_str).with_context(|| format!("{name}: missing {k}"));
    let get_s = |k: &str| s.get(k).and_then(Value::as_str).with_context(|| format!("{name}: missing {k}"));

    let surfaces = [
        "surface",
        "surfaceContainerLow",
        "surfaceContainer",
        "surfaceContainerHigh",
        "surfaceContainerHighest",
    ];
    for bg_key in surfaces {
        let bg = get_p(bg_key)?;
        for fg_key in ["onSurface", "onSurfaceVariant", "primary"] {
            let fg = get_p(fg_key)?;
            let ratio = contrast_ratio(fg, bg)?;
            if ratio < 4.5 {
                bail!("{name}: {fg_key} ({fg}) on {bg_key} ({bg}) has contrast {ratio:.2}:1 (< 4.5:1)");
            }
        }
        for st_key in ["warning", "error"] {
            let fg = get_s(st_key)?;
            let ratio = contrast_ratio(fg, bg)?;
            if ratio < 4.5 {
                bail!("{name}: {st_key} ({fg}) on {bg_key} ({bg}) has contrast {ratio:.2}:1 (< 4.5:1)");
            }
        }
    }
    for (fg_key, bg_key) in [
        ("onPrimary", "primary"),
        ("onPrimaryContainer", "primaryContainer"),
        ("onSecondaryContainer", "secondaryContainer"),
    ] {
        let fg = get_p(fg_key)?;
        let bg = get_p(bg_key)?;
        let ratio = contrast_ratio(fg, bg)?;
        if ratio < 4.5 {
            bail!("{name}: {fg_key} ({fg}) on {bg_key} ({bg}) has contrast {ratio:.2}:1 (< 4.5:1)");
        }
    }
    let on_err = get_s("onError")?;
    let err = get_s("error")?;
    let err_ratio = contrast_ratio(on_err, err)?;
    if err_ratio < 4.5 {
        bail!("{name}: onError ({on_err}) on error ({err}) has contrast {err_ratio:.2}:1 (< 4.5:1)");
    }
    Ok(())
}

fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// Drops documentation keys (`$description`, `$note`, …).
fn strip_docs(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(k, _)| !k.starts_with('$'))
                .map(|(k, v)| (k.clone(), strip_docs(v)))
                .collect::<Map<_, _>>(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(strip_docs).collect()),
        other => other.clone(),
    }
}

fn render_qml(tokens: &Value) -> Result<String> {
    let data = serde_json::to_string_pretty(&strip_docs(tokens))?;
    let data = data.replace('\n', "\n    ");
    Ok(format!(
        "// SPDX-License-Identifier: GPL-3.0-or-later\n\
         // Generated from docs/design/tokens.json by `cargo xtask tokens`. Do not edit.\n\
         pragma Singleton\n\
         import QtQuick\n\
         \n\
         QtObject {{\n    \
         readonly property var data: ({data})\n\
         }}\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checked_in_tokens_are_valid() {
        let source = fs::read_to_string(repo_root().join(TOKENS)).unwrap();
        validate(&serde_json::from_str(&source).unwrap()).unwrap();
    }

    #[test]
    fn rejects_bad_colors_and_missing_roles() {
        let mut palette = serde_json::Map::new();
        for role in ROLES {
            palette.insert((*role).into(), "#123456".into());
        }
        assert!(check_palette(Some(&Value::Object(palette.clone())), "ok").is_ok());
        palette.insert("primary".into(), "red".into());
        assert!(check_palette(Some(&Value::Object(palette.clone())), "bad").is_err());
        palette.remove("primary");
        assert!(check_palette(Some(&Value::Object(palette)), "missing").is_err());
    }

    #[test]
    fn documentation_keys_are_dropped() {
        let v: Value = serde_json::json!({"$note": 1, "a": {"$x": 2, "b": [ {"$y": 3, "c": 4} ]}});
        assert_eq!(strip_docs(&v), serde_json::json!({"a": {"b": [{"c": 4}]}}));
    }

    fn checked_in() -> Value {
        serde_json::from_str(&fs::read_to_string(repo_root().join(TOKENS)).unwrap()).unwrap()
    }

    /// The checked-in tokens with one value replaced, and the error it gives.
    fn rejected(pointer: &str, value: Value) -> String {
        let mut tokens = checked_in();
        *tokens.pointer_mut(pointer).unwrap_or_else(|| panic!("{pointer}")) = value;
        validate(&tokens).unwrap_err().to_string()
    }

    #[test]
    fn agent_syntax_needs_contrast_on_code_and_chips() {
        // The light glyph teal is 4.35:1 on code: a glyph, not text.
        let err = rejected("/themes/quiet/agents/light/syntax/string", "#1E7F64".into());
        assert!(err.contains("syntax.string on ground.code"), "{err}");
    }

    #[test]
    fn agent_pairs_must_differ_in_lightness() {
        // Red at the light glyph step sits at amber's lightness.
        let err = rejected("/themes/quiet/agents/light/status/failed", "#B3322D".into());
        assert!(err.contains("mustDiffer status.needsYou"), "{err}");
    }

    #[test]
    fn the_added_row_is_the_lighter_one() {
        let err = rejected("/themes/quiet/agents/dark/diff/addRow/alpha", 0.05.into());
        assert!(err.contains("must be lighter"), "{err}");
    }

    #[test]
    fn only_links_and_lavender_glyphs_are_the_accent() {
        let err = rejected("/themes/quiet/agents/dark/syntax/function", "#B292D0".into());
        assert!(err.contains("syntax.function is the accent"), "{err}");
    }

    #[test]
    fn every_class_has_a_colour_and_the_grounds_are_the_themes() {
        let mut tokens = checked_in();
        tokens
            .pointer_mut("/themes/quiet/agents/dark/syntax")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("pos");
        assert!(validate(&tokens).unwrap_err().to_string().contains("syntax.pos"));
        let err = rejected("/themes/quiet/agents/light/ground/code", "#FFFFFF".into());
        assert!(err.contains("ground.code must be the variant's surfaceContainer"), "{err}");
    }

    #[test]
    fn diff_inks_hold_on_their_washes() {
        let err = rejected("/themes/quiet/agents/dark/diff/lineNo", "#6F6F78".into());
        assert!(err.contains("diff.lineNo on diff.addRow"), "{err}");
    }

    #[test]
    fn oklab_lightness_matches_the_plan() {
        let l = |hex| palette::oklab_l(hex).unwrap();
        assert!((l("#000000")).abs() < 1e-6 && (l("#FFFFFF") - 1.0).abs() < 1e-3);
        assert!((l("#97C459") - 0.765).abs() < 0.002 && (l("#E5736F") - 0.687).abs() < 0.002);
    }

    #[test]
    fn generated_palettes_carry_every_role() {
        let tokens = checked_in();
        let kotlin = palette::render_kotlin(&tokens).unwrap();
        for class in palette::SYNTAX_CLASSES {
            let name = format!("syntax{}{}", class[..1].to_ascii_uppercase(), &class[1..]);
            assert_eq!(kotlin.matches(&format!("{name} = Color(")).count(), 2, "{name}");
        }
        assert!(kotlin.contains("diffAddRow = AgentWash(Color(0xFF97C459), 0.24f)"));
        assert!(kotlin.contains("val lightText = G7Tints("));
        let launcher: Value = serde_json::from_str(&palette::render_launcher(&tokens).unwrap()).unwrap();
        assert_eq!(launcher.pointer("/dark/syntax/keyword"), Some(&Value::from("#ED93B1")));
        assert_eq!(launcher.pointer("/tintsTextLight/teal"), Some(&Value::from("#1C755C")));
        assert!(launcher.get("$note").is_none());
    }

    #[test]
    fn rejects_low_contrast_palette() {
        let source = fs::read_to_string(repo_root().join(TOKENS)).unwrap();
        let mut tokens: Value = serde_json::from_str(&source).unwrap();
        tokens.pointer_mut("/themes/quiet/variants/light").unwrap()["warning"] = "#D0B000".into();
        let err = validate(&tokens).unwrap_err().to_string();
        assert!(err.contains("warning"), "{err}");
    }
}
