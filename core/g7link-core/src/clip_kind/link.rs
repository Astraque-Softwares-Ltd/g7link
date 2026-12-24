// SPDX-License-Identifier: MPL-2.0
//! Web links and email addresses.

pub(super) fn detect_web_link(s: &str) -> Option<String> {
    if s.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return None;
    }
    // Reject drive-letter paths (`C:/foo`), UNC paths, and Unix paths.
    if s.starts_with('/') || s.starts_with('~') {
        return None;
    }
    if s.len() >= 3
        && s.as_bytes()[0].is_ascii_alphabetic()
        && s.as_bytes()[1] == b':'
        && s.as_bytes()[2] == b'/'
    {
        return None;
    }

    let (normalized, rest) = if let Some(r) = strip_ascii_case_prefix(s, "https://") {
        (format!("https://{r}"), r)
    } else if let Some(r) = strip_ascii_case_prefix(s, "http://") {
        (format!("http://{r}"), r)
    } else {
        let r = strip_ascii_case_prefix(s, "www.")?;
        (format!("https://www.{r}"), s)
    };

    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host_port.split('@').next_back().unwrap_or(host_port);
    let host = if host.starts_with('[') {
        // IPv6 literal
        host.split(']').next().map(|h| &h[1..]).unwrap_or("")
    } else {
        host.split(':').next().unwrap_or("")
    };
    if !is_valid_url_host(host) {
        return None;
    }
    Some(normalized)
}

pub(super) fn strip_ascii_case_prefix<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

fn is_valid_url_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if host.starts_with('.') || host.ends_with('.') || !host.contains('.') {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let all_digits = labels.iter().all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_digit()));
    if all_digits {
        // IPv4 address: 4 octets 0..=255
        return labels.len() == 4 && labels.iter().all(|l| l.parse::<u8>().is_ok());
    }
    for label in &labels {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return false;
        }
    }
    let tld = labels.last().copied().unwrap_or("");
    tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic())
}

pub(super) fn detect_email(s: &str) -> Option<String> {
    let raw = strip_ascii_case_prefix(s, "mailto:").unwrap_or(s);
    // Strip optional mailto query string if mailto: was used.
    let candidate = if s.len() != raw.len() { raw.split('?').next().unwrap_or(raw) } else { raw };
    if candidate.is_empty()
        || candidate.len() > 254
        || candidate.chars().any(|c| c.is_whitespace() || c.is_control())
        || candidate.contains('/')
        || candidate.contains('\\')
        || candidate.contains(':')
    {
        return None;
    }
    let (local, domain) = candidate.split_once('@')?;
    if domain.contains('@') {
        return None;
    }
    if local.is_empty()
        || local.len() > 64
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || !local.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-'))
    {
        return None;
    }
    if !is_valid_url_host(domain) || domain.eq_ignore_ascii_case("localhost") {
        return None;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    let tld = labels.last().copied().unwrap_or("");
    if tld.len() < 2 || !tld.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    // Reject common image/source filenames like `icon@2x.png` or `photo@3x.jpg`.
    if matches!(
        tld.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "pdf" | "zip" | "exe" | "dll"
    ) {
        return None;
    }
    Some(candidate.to_owned())
}
