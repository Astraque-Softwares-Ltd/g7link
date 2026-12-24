// SPDX-License-Identifier: GPL-3.0-or-later
//! One-time codes in notifications: found, copied to the clipboard, and wiped from it
//! again.

use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use g7link_core::{DeviceId, Notification};

use super::toasts::toast_title;
use crate::{
    core_host,
    i18n::tr,
    sys::toast::{self, Toast},
};

/// Local toast action ID for copying a detected one-time code.
pub const ACTION_COPY_OTP: &str = "copy_otp";

/// Whether incoming one-time codes are copied to the PC clipboard automatically.
static AUTO_COPY_OTP: AtomicBool = AtomicBool::new(true);
/// How long a copied one-time code stays on the clipboard before it's wiped.
const OTP_CLIPBOARD_LIFETIME: Duration = Duration::from_secs(120);
/// The pending wipe of the latest copied code: a newer copy replaces it.
static OTP_CLEAR: Mutex<Option<tokio::task::AbortHandle>> = Mutex::new(None);

/// Detected OTP codes by `(device, notification_key)` for active toasts, so
/// the code never needs to be placed in notification action arguments.
static OTP_CODES: Mutex<Option<HashMap<(DeviceId, String), String>>> = Mutex::new(None);

/// Last auto-copied OTP and when it was copied, to avoid copying the same code
/// twice when both a notification and an SMS sync event arrive for one text.
static LAST_AUTO_OTP: Mutex<Option<(String, Instant)>> = Mutex::new(None);

pub(super) fn otp_codes<T>(f: impl FnOnce(&mut HashMap<(DeviceId, String), String>) -> T) -> T {
    f(OTP_CODES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

pub fn set_auto_copy_otp(on: bool) {
    AUTO_COPY_OTP.store(on, Ordering::Relaxed);
}

pub fn auto_copy_otp_enabled() -> bool {
    AUTO_COPY_OTP.load(Ordering::Relaxed)
}

/// Extracts a one-time code from a phone notification, if present.
///
/// Checks the notification body first. If the keyword is in the title and the
/// code is in the body (e.g. title `"Verification code"`, body `"482913"`),
/// matches the combined text only when the extracted digits come from the body
/// (so a phone number in the title is never mistaken for a code).
pub fn notification_otp(n: &Notification) -> Option<String> {
    let text = n.text.as_deref().unwrap_or_default();
    if let Some(code) = g7link_core::otp::one_time_code(text) {
        return Some(code);
    }
    if let Some(title) = n.title.as_deref().filter(|t| !t.trim().is_empty())
        && !text.trim().is_empty()
    {
        let combined = format!("{title}: {text}");
        if let Some(code) = g7link_core::otp::one_time_code(&combined)
            && (text.contains(&code)
                || (code.len() == 6 && text.contains(&format!("{}-{}", &code[..3], &code[3..]))))
        {
            return Some(code);
        }
    }
    None
}

/// Copies a one-time code to the PC clipboard without syncing it back to any
/// phone or keeping it in any clipboard history (ours or the desktop's). Never
/// logs the code.
pub fn copy_otp(code: &str) {
    let trimmed = code.trim();
    if !trimmed.is_empty() && put_otp_on_clipboard(trimmed) {
        crate::bridge::app::show_message(tr!("Notifications", "Code copied"));
    }
}

/// Puts a code on the clipboard privately, to be wiped after
/// [`OTP_CLIPBOARD_LIFETIME`] unless something else was copied since.
fn put_otp_on_clipboard(code: &str) -> bool {
    if let Err(reason) = crate::sys::clipboard::write_code(code) {
        tracing::warn!(reason, "can't put a one-time code on the clipboard");
        return false;
    }
    let code = code.to_owned();
    let clear = core_host::host().runtime.spawn(async move {
        tokio::time::sleep(OTP_CLIPBOARD_LIFETIME).await;
        let _ = tokio::task::spawn_blocking(move || crate::sys::clipboard::clear_private(&code)).await;
    });
    // The clipboard holds only the newest code, so an older one's wipe has nothing left to do.
    let replaced = OTP_CLEAR.lock().unwrap_or_else(|e| e.into_inner()).replace(clear.abort_handle());
    if let Some(replaced) = replaced {
        replaced.abort();
    }
    true
}

/// Automatically copies `code` when the "Copy codes automatically" setting is
/// enabled, deduplicating identical codes within 10 seconds. Whether the code
/// is on the clipboard now, copied by this call or by one moments before.
pub fn maybe_auto_copy_otp(code: &str) -> bool {
    if !AUTO_COPY_OTP.load(Ordering::Relaxed) {
        return false;
    }
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut last = LAST_AUTO_OTP.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((prev, when)) = last.as_ref()
        && prev == trimmed
        && when.elapsed() < Duration::from_secs(10)
    {
        return true;
    }
    // Remembered only once it's there: a code that couldn't be copied isn't
    // claimed copied when its notification comes a moment later.
    let copied = put_otp_on_clipboard(trimmed);
    if copied {
        *last = Some((trimmed.to_owned(), Instant::now()));
    }
    copied
}

/// The notification key a code sent over Bluetooth is toasted under.
const BLE_CODE_KEY: &str = "ble.otp";

/// A one-time code a phone sent over Bluetooth because it shares no network
/// with this PC: copied as one from its notification would be, with the same
/// toast (or a Copy button when copying codes is off).
pub(super) fn code_over_bluetooth(device: DeviceId, code: &str, source: Option<&str>) {
    otp_codes(|c| c.insert((device, BLE_CODE_KEY.to_owned()), code.to_owned()));
    let copied = maybe_auto_copy_otp(code);
    let phone = core_host::host().hub.read(|s| s.name_of(&device)).unwrap_or_default();
    let from = toast_title(source, &phone, None);
    let (title, body, actions) = if copied {
        (
            tr!("Notifications", "Code %1 copied", code),
            tr!("Notifications", "Press Ctrl+V to paste · %1", from),
            Vec::new(),
        )
    } else {
        (from, code.to_owned(), vec![(ACTION_COPY_OTP.to_owned(), tr!("Notifications", "Copy code"))])
    };
    toast::show(Toast {
        device: device.to_string(),
        key: BLE_CODE_KEY.to_owned(),
        title,
        body,
        attribution: phone,
        icon: None,
        image: None,
        actions,
        reply: None,
        silent: false,
        progress: None,
        call: false,
    });
}
