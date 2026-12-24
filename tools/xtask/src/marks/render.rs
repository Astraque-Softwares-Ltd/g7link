// SPDX-License-Identifier: GPL-3.0-or-later
//! The tables made from the manifest: Rust, QML and Kotlin.

use serde_json::Value;

use super::manifest::{Manifest, Mark, Slot, raster_name};

const GENERATED: &str = "Generated from assets/marks/marks.json by `cargo xtask marks`. Do not edit.";

pub(super) fn render_rust(m: &Manifest) -> String {
    let mut out = format!(
        "// SPDX-License-Identifier: MPL-2.0\n// {GENERATED}\n\
         //! The device marks' tokens and the names that lead to them, for [`crate::marks`].\n"
    );
    let makers = || m.makers.iter();
    rust_list(
        &mut out,
        "Phone and tablet makers with a mark.",
        "MAKERS",
        makers().map(|x| x.mark.token.as_str()),
    );
    rust_pairs(
        &mut out,
        "A phone's `Build.BRAND`, normalised, and its maker.",
        "MAKER_BRANDS",
        makers().flat_map(|x| x.brands.iter().map(move |b| (b.as_str(), x.mark.token.as_str()))),
    );
    rust_pairs(
        &mut out,
        "A phone's `Build.MANUFACTURER`, normalised, and its maker: read only when the brand has no entry.",
        "MAKER_MANUFACTURERS",
        makers().flat_map(|x| x.manufacturers.iter().map(move |b| (b.as_str(), x.mark.token.as_str()))),
    );
    rust_list(
        &mut out,
        "Brands known to have no mark: their phones have none, whoever made them.",
        "NO_MARK_BRANDS",
        m.no_mark_brands.iter().map(String::as_str),
    );
    rust_list(
        &mut out,
        "Linux distributions with a mark.",
        "DISTROS",
        m.distros.iter().map(|d| d.mark.token.as_str()),
    );
    rust_pairs(
        &mut out,
        "An os-release `ID`, lowercased, and its distribution.",
        "DISTRO_IDS",
        m.distros.iter().flat_map(|d| d.ids.iter().map(move |id| (id.as_str(), d.mark.token.as_str()))),
    );
    out
}

fn rust_list<'a>(out: &mut String, doc: &str, name: &str, items: impl Iterator<Item = &'a str>) {
    out.push_str(&format!("\n/// {doc}\n#[rustfmt::skip]\npub(crate) const {name}: &[&str] = &[\n"));
    for item in items {
        out.push_str(&format!("    {item:?},\n"));
    }
    out.push_str("];\n");
}

fn rust_pairs<'a>(out: &mut String, doc: &str, name: &str, items: impl Iterator<Item = (&'a str, &'a str)>) {
    out.push_str(&format!("\n/// {doc}\n#[rustfmt::skip]\npub(crate) const {name}: &[(&str, &str)] = &[\n"));
    for (alias, token) in items {
        out.push_str(&format!("    ({alias:?}, {token:?}),\n"));
    }
    out.push_str("];\n");
}

pub(super) fn render_qml(m: &Manifest) -> String {
    let makers = qml_marks(m.makers.iter().map(|x| &x.mark), "makers");
    let distros = qml_marks(m.distros.iter().map(|x| &x.mark), "distros");
    let tux = qml_mark(&m.tux, "distros", "    ");
    format!(
        "// SPDX-License-Identifier: GPL-3.0-or-later\n\
         // {GENERATED}\n\
         pragma Singleton\n\
         import QtQuick\n\
         \n\
         // The phone makers' and Linux distributions' marks (plans/device-marks.md),\n\
         // drawn by DeviceMark. For each token: its owner's name for it, never\n\
         // translated, and its two slots. A slot is null, or the file for each theme\n\
         // (null where that theme has none: the other theme's file is then drawn on\n\
         // a plate) and the drawn file's width over height.\n\
         QtObject {{\n    \
         readonly property var makers: ({makers})\n    \
         readonly property var distros: ({distros})\n    \
         // Linux's own mark, for a Linux PC whose distribution has none here.\n    \
         readonly property var tux: ({tux})\n\
         \n    \
         // A maker's entry, or null for \"\" or an unlisted token.\n    \
         function maker(token) {{\n        \
         return Object.prototype.hasOwnProperty.call(makers, token) ? makers[token] : null\n    \
         }}\n\
         \n    \
         // A distribution's entry, or null for \"\" or an unlisted token.\n    \
         function distro(token) {{\n        \
         return Object.prototype.hasOwnProperty.call(distros, token) ? distros[token] : null\n    \
         }}\n\
         }}\n"
    )
}

fn qml_marks<'a>(marks: impl Iterator<Item = &'a Mark>, dir: &str) -> String {
    let entries: Vec<String> = marks
        .map(|mark| format!("        {}: {}", json_text(&mark.token), qml_mark(mark, dir, "        ")))
        .collect();
    format!("{{\n{}\n    }}", entries.join(",\n"))
}

fn qml_mark(mark: &Mark, dir: &str, indent: &str) -> String {
    format!(
        "{{\n{indent}    name: {},\n{indent}    symbol: {},\n{indent}    wordmark: {}\n{indent}}}",
        json_text(&mark.name),
        qml_slot(mark.symbol.as_ref(), dir),
        qml_slot(mark.wordmark.as_ref(), dir),
    )
}

fn qml_slot(slot: Option<&Slot>, dir: &str) -> String {
    let file =
        |file: Option<&str>| file.map_or("null".to_owned(), |f| json_text(&format!("qrc:/marks/{dir}/{f}")));
    slot.map_or("null".to_owned(), |s| {
        format!(
            "{{ light: {}, dark: {}, aspect: {} }}",
            file(s.light.as_deref()),
            file(s.dark.as_deref()),
            s.aspect
        )
    })
}

fn json_text(text: &str) -> String {
    Value::from(text).to_string()
}

pub(super) fn render_kotlin(m: &Manifest) -> String {
    let distros: Vec<String> = m
        .distros
        .iter()
        .map(|d| format!("            {},\n", kotlin_mark(&d.mark, "            ")))
        .collect();
    format!(
        "// SPDX-License-Identifier: GPL-3.0-or-later\n\
         // {GENERATED}\n\
         package app.g7link.android.ui.marks\n\
         \n\
         import androidx.annotation.DrawableRes\n\
         import app.g7link.android.R\n\
         \n\
         /**\n \
         * One of a mark's two slots, its symbol or its wordmark: the drawable for each theme, null where\n \
         * that theme has no file (the other theme's is then drawn on a plate), and the drawn file's width\n \
         * over height.\n \
         */\n\
         internal class MarkSlot(\n    \
         val aspect: Float,\n    \
         @DrawableRes private val light: Int?,\n    \
         @DrawableRes private val dark: Int?,\n\
         ) {{\n    \
         /** The drawable for a dark or a light theme, or null when that theme has no file. */\n    \
         @DrawableRes\n    \
         fun drawable(dark: Boolean): Int? = if (dark) this.dark else light\n\
         }}\n\
         \n\
         /**\n \
         * A Linux distribution's official mark (plans/device-marks.md), rendered from assets/marks/distros.\n \
         * [token] is a PC's `distro` on the wire; [TUX], for a Linux PC without one, never is. [name] is the\n \
         * owner's, never translated.\n \
         */\n\
         internal class DistroMark private constructor(\n    \
         val token: String,\n    \
         val name: String,\n    \
         val symbol: MarkSlot?,\n    \
         val wordmark: MarkSlot?,\n\
         ) {{\n    \
         companion object {{\n        \
         /** Linux's own mark, for a Linux PC whose distribution has none here. */\n        \
         val TUX = {}\n\
         \n        \
         /** Every distribution with a mark. */\n        \
         val ALL: List<DistroMark> = listOf(\n\
         {}        )\n\
         \n        \
         private val byToken: Map<String, DistroMark> = ALL.associateBy {{ it.token }}\n\
         \n        \
         /** The mark for a PC's `distro` token, or null for none or an unlisted one. */\n        \
         fun of(token: String?): DistroMark? = token?.let {{ byToken[it] }}\n    \
         }}\n\
         }}\n",
        kotlin_mark(&m.tux, "        "),
        distros.concat(),
    )
}

fn kotlin_mark(mark: &Mark, indent: &str) -> String {
    format!(
        "DistroMark(\n{indent}    {},\n{indent}    {},\n{indent}    symbol = {},\n{indent}    wordmark = {},\n{indent})",
        kotlin_text(&mark.token),
        kotlin_text(&mark.name),
        kotlin_slot(mark.symbol.as_ref()),
        kotlin_slot(mark.wordmark.as_ref()),
    )
}

fn kotlin_slot(slot: Option<&Slot>) -> String {
    let drawable =
        |file: Option<&str>| file.map_or("null".to_owned(), |f| format!("R.drawable.{}", raster_name(f)));
    slot.map_or("null".to_owned(), |s| {
        format!("MarkSlot({}f, {}, {})", s.aspect, drawable(s.light.as_deref()), drawable(s.dark.as_deref()))
    })
}

pub(super) fn kotlin_text(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' | '\\' | '$' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
