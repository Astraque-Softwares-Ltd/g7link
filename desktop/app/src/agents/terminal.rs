// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs a command in the user's terminal.

use crate::i18n::tr;

/// `xdg-terminal-exec` (the desktop's preferred terminal) runs it in
/// `cwd`; without one the command is copied to paste in a terminal.
pub(super) fn open(argv: Vec<String>, cwd: String) {
    if argv.is_empty() {
        return;
    }
    let Some(launcher) = find("xdg-terminal-exec") else {
        let line =
            format!("cd {} && {}", quote(&cwd), argv.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" "));
        crate::copy::copy_text(line);
        crate::bridge::app::show_message(tr!("Agents", "The command is copied. Paste it in a terminal."));
        return;
    };
    let child = std::process::Command::new(launcher)
        .args(&argv)
        .current_dir(&cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    match child {
        // Reaped when the launcher exits (it hands the terminal off).
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => {
            tracing::debug!(error = %e, "the terminal didn't start");
            crate::bridge::app::show_message(tr!("Agents", "Couldn't open a terminal"));
        }
    }
}

fn find(name: &str) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

/// `s` as one word for a POSIX shell.
pub(super) fn quote(s: &str) -> String {
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./=:@%+,".contains(&b)) {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}
