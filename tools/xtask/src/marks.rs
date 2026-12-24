// SPDX-License-Identifier: GPL-3.0-or-later
//! `marks [--check]`: the device marks' tables, from `assets/marks/marks.json`
//! (plans/device-marks.md): the tokens and the names that lead to them for the
//! protocol crate, each mark's files for the desktop app, and each
//! distribution's drawables for the phone. Both check the manifest and the
//! files it names first: token and alias forms, aspects, the files' presence
//! and sizes, and their credit in `TRADEMARKS.md`. `--check` also fails when a
//! generated file is out of date (CI).

use std::fs;

use anyhow::{Context, Result, bail};
use serde_json::Value;

mod check;
mod manifest;
mod render;
#[cfg(test)]
mod tests;

use check::{check_files, validate};
use manifest::parse;
use render::{render_kotlin, render_qml, render_rust};

const MANIFEST: &str = "assets/marks/marks.json";
const MAKER_DIR: &str = "assets/marks/makers";
const DISTRO_DIR: &str = "assets/marks/distros";
const RASTER_DIR: &str = "android/app/src/main/res/drawable-nodpi";
const RASTER_PREFIX: &str = "mark_distro_";
const TRADEMARKS: &str = "TRADEMARKS.md";
const RUST_OUT: &str = "core/g7link-protocol/src/marks_table.rs";
const QML_OUT: &str = "desktop/app/qml/components/DeviceMarks.qml";
const KOTLIN_OUT: &str = "android/app/src/main/kotlin/app/g7link/android/ui/marks/DistroMarks.kt";

/// The fallback distribution's token in file and resource names; never one on the wire.
const TUX: &str = "tux";
const MAX_TOKEN_LEN: usize = 24;
/// As `g7link_protocol::marks`: a longer name is never looked up.
const MAX_ALIAS_LEN: usize = 64;

pub fn run(check: bool) -> Result<()> {
    let root = crate::repo_root();
    let source = fs::read_to_string(root.join(MANIFEST)).with_context(|| format!("reading {MANIFEST}"))?;
    let json: Value = serde_json::from_str(&source).with_context(|| format!("parsing {MANIFEST}"))?;
    let manifest = parse(&json).with_context(|| format!("in {MANIFEST}"))?;
    let mut problems = validate(&manifest);
    // Only names that passed reach the file system.
    if problems.is_empty() {
        problems = check_files(&root, &manifest);
    }
    if !problems.is_empty() {
        bail!("{MANIFEST}:\n  {}", problems.join("\n  "));
    }
    let outputs = [
        (RUST_OUT, render_rust(&manifest)),
        (QML_OUT, render_qml(&manifest)),
        (KOTLIN_OUT, render_kotlin(&manifest)),
    ];
    crate::write_generated(&root, &outputs, check, "marks")?;
    if check {
        println!(
            "the marks' generated files are up to date ({} makers, {} distributions)",
            manifest.makers.len(),
            manifest.distros.len()
        );
    }
    Ok(())
}
