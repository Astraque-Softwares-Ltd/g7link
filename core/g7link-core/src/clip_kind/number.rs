// SPDX-License-Identifier: MPL-2.0
//! Parcel tracking numbers and phone numbers.

use super::link::strip_ascii_case_prefix;

/// ISO-3166-1 alpha-2 country codes commonly used at the end of UPU S10 tracking numbers.
const S10_COUNTRY_CODES: &[&str] = &[
    "AD", "AE", "AR", "AT", "AU", "BE", "BG", "BR", "BY", "CA", "CH", "CL", "CN", "CO", "CY", "CZ", "DE",
    "DK", "EE", "EG", "ES", "FI", "FR", "GB", "GR", "HK", "HR", "HU", "ID", "IE", "IL", "IN", "IS", "IT",
    "JP", "KR", "LT", "LU", "LV", "MC", "MT", "MX", "MY", "NL", "NO", "NZ", "PE", "PH", "PK", "PL", "PT",
    "RO", "RS", "RU", "SA", "SE", "SG", "SI", "SK", "TH", "TR", "TW", "UA", "US", "UY", "VN", "ZA",
];

pub(super) fn detect_tracking_number(s: &str) -> Option<String> {
    if s.contains('\n') || s.contains('\r') {
        return None;
    }
    // Allow only ASCII alphanumeric, spaces, and hyphens, with at most 4 separator runs.
    if !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ' || b == b'-') {
        return None;
    }
    if s.starts_with('-') || s.ends_with('-') {
        return None;
    }
    let compact: String =
        s.bytes().filter(|b| b.is_ascii_alphanumeric()).map(|b| (b as char).to_ascii_uppercase()).collect();
    if compact.len() < 12 || compact.len() > 26 {
        return None;
    }

    // 1. UPS: `1Z` + 16 alphanumeric characters (total 18), containing at least 8 digits.
    if compact.len() == 18
        && compact.starts_with("1Z")
        && compact[2..].bytes().all(|b| b.is_ascii_alphanumeric())
        && compact[2..].bytes().filter(|b| b.is_ascii_digit()).count() >= 8
    {
        return Some(compact);
    }

    // 2. UPU S10 international postal format: 2 letters + 9 digits + 2-letter ISO country code (total 13).
    // Valid S10 service indicator first letters: A..=Z (standard postal services use C, E, H, L, R, S, U, V).
    if compact.len() == 13 {
        let bytes = compact.as_bytes();
        let first_two_alpha = bytes[0].is_ascii_uppercase() && bytes[1].is_ascii_uppercase();
        let middle_nine_digits = bytes[2..11].iter().all(|b| b.is_ascii_digit());
        let country = &compact[11..13];
        let service = bytes[0];
        if first_two_alpha
            && middle_nine_digits
            && matches!(service, b'C' | b'E' | b'H' | b'L' | b'R' | b'S' | b'U' | b'V')
            && S10_COUNTRY_CODES.binary_search(&country).is_ok()
        {
            return Some(compact);
        }
    }

    // 3. Amazon Logistics: `TBA` + 12 digits (15 chars).
    if compact.len() == 15 && compact.starts_with("TBA") && compact[3..].bytes().all(|b| b.is_ascii_digit()) {
        return Some(compact);
    }

    // 4. FedEx Door Tag: `DT` + 12 digits (14 chars), or LaserShip `1LS` + 12 digits (15 chars).
    if (compact.len() == 14 && compact.starts_with("DT") && compact[2..].bytes().all(|b| b.is_ascii_digit()))
        || (compact.len() == 15
            && compact.starts_with("1LS")
            && compact[3..].bytes().all(|b| b.is_ascii_digit()))
    {
        return Some(compact);
    }

    // 5. DHL Germany / Europe parcel (`JJD` + 10..=18 digits) or DHL eCommerce (`GM` + 16..=18 digits).
    if let Some(rest) = compact.strip_prefix("JJD")
        && (10..=18).contains(&rest.len())
        && rest.bytes().all(|b| b.is_ascii_digit())
    {
        return Some(compact);
    }
    if let Some(rest) = compact.strip_prefix("GM")
        && (16..=18).contains(&rest.len())
        && rest.bytes().all(|b| b.is_ascii_digit())
    {
        return Some(compact);
    }

    // 6. USPS domestic (20..=22 digits starting with known USPS prefixes 92, 93, 94, 95)
    //    and FedEx Ground / SmartPost 20..=22 digits starting with 9611, 9612, 9622, 6129.
    if (20..=22).contains(&compact.len()) && compact.bytes().all(|b| b.is_ascii_digit()) {
        let known_prefix = compact.starts_with("940")
            || compact.starts_with("941")
            || compact.starts_with("947")
            || compact.starts_with("920")
            || compact.starts_with("927")
            || compact.starts_with("930")
            || compact.starts_with("936")
            || compact.starts_with("937")
            || compact.starts_with("950")
            || compact.starts_with("9611")
            || compact.starts_with("9612")
            || compact.starts_with("9622")
            || compact.starts_with("6129");
        // Reject trivially repetitive digit strings like `94000000000000000000` if all trailing digits are identical.
        let non_trivial = compact.as_bytes()[4..].windows(2).any(|w| w[0] != w[1]);
        if known_prefix && non_trivial {
            return Some(compact);
        }
    }

    None
}

pub(super) fn detect_phone_number(s: &str) -> Option<String> {
    if s.contains('\n') || s.contains('\r') {
        return None;
    }
    let raw = strip_ascii_case_prefix(s, "tel:").map(str::trim).unwrap_or(s);
    if raw.is_empty() || raw.len() > 32 {
        return None;
    }

    // Reject anything with letters, currency symbols, slashes, colons, commas, or percent signs.
    for ch in raw.chars() {
        if !(ch.is_ascii_digit() || matches!(ch, '+' | '-' | ' ' | '(' | ')' | '.')) {
            return None;
        }
    }

    let has_plus = raw.starts_with('+');
    // `+` is only valid as the very first character.
    if raw[usize::from(has_plus)..].contains('+') {
        return None;
    }

    // Parentheses must be balanced and contain 2..=5 digits (area code).
    let open_parens = raw.bytes().filter(|&b| b == b'(').count();
    let close_parens = raw.bytes().filter(|&b| b == b')').count();
    if open_parens != close_parens || open_parens > 1 {
        return None;
    }
    if open_parens == 1 {
        let after_open = raw.split_once('(')?.1;
        let (inside, _) = after_open.split_once(')')?;
        let inside_digits = inside.bytes().filter(|b| b.is_ascii_digit()).count();
        if !(2..=5).contains(&inside_digits) || !inside.bytes().all(|b| b.is_ascii_digit() || b == b' ') {
            return None;
        }
    }

    // Dots are only allowed in NANP `NNN.NNN.NNNN` or `+1.NNN.NNN.NNNN`, never decimals/IPs/dates.
    let dot_count = raw.bytes().filter(|&b| b == b'.').count();
    if dot_count > 0 {
        let parts: Vec<&str> = raw.trim_start_matches('+').split('.').collect();
        let valid_dot_nanp = match parts.as_slice() {
            [a, b, c] => a.len() == 3 && b.len() == 3 && c.len() == 4,
            ["1", a, b, c] => a.len() == 3 && b.len() == 3 && c.len() == 4,
            _ => false,
        } && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit()));
        if !valid_dot_nanp {
            return None;
        }
    }

    // Reject ISO or numeric dates like `2026-10-08` or `10-08-2026`.
    let hyphen_parts: Vec<&str> = raw.split('-').collect();
    if hyphen_parts.len() == 3
        && hyphen_parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit()))
        && ((hyphen_parts[0].len() == 4 && hyphen_parts[1].len() <= 2 && hyphen_parts[2].len() <= 2)
            || (hyphen_parts[0].len() <= 2 && hyphen_parts[1].len() <= 2 && hyphen_parts[2].len() == 4))
    {
        return None;
    }

    // Reject SSN-like `NNN-NN-NNNN` (9 digits) and 8-digit hyphenated codes `NNNN-NNNN`.
    if !has_plus
        && hyphen_parts.len() == 3
        && hyphen_parts[0].len() == 3
        && hyphen_parts[1].len() == 2
        && hyphen_parts[2].len() == 4
    {
        return None;
    }
    if !has_plus && hyphen_parts.len() == 2 && hyphen_parts[0].len() == 4 && hyphen_parts[1].len() == 4 {
        return None;
    }

    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    let digit_count = digits.len();

    if has_plus {
        // International E.164: country code starts with 1..=9, total 8..=15 digits.
        if !(8..=15).contains(&digit_count) || digits.starts_with('0') {
            return None;
        }
        return Some(format!("+{digits}"));
    }

    let has_separators = raw.bytes().any(|b| matches!(b, b'-' | b' ' | b'(' | b')' | b'.'));
    if has_separators {
        // Formatted national / domestic number: 10..=11 digits (e.g. `(415) 555-0199`, `1-800-555-0199`, `020 7946 0958`).
        if !(10..=11).contains(&digit_count) {
            return None;
        }
        if digit_count == 11 && !digits.starts_with(['0', '1']) {
            return None;
        }
        if digit_count == 10 && digits.starts_with('1') {
            // 10-digit national numbers in NANP/IN start with 2..=9, or 0 in UK/EU/AU/JP.
            return None;
        }
        return Some(digits);
    }

    // Bare unseparated digits: only accept unambiguous 10-digit national numbers starting with 2..=9
    // (or 11-digit UK/domestic numbers starting with `07` / `01` / `02` / `03` / `04`),
    // and reject all-identical digit runs or sequential runs.
    let all_same = digits.as_bytes().windows(2).all(|w| w[0] == w[1]);
    if all_same || digits == "0123456789" || digits == "1234567890" || digits == "9876543210" {
        return None;
    }
    if digit_count == 10 && matches!(digits.as_bytes()[0], b'2'..=b'9') {
        // NANP / India 10-digit mobile/landline: second-to-fourth digit should not make it look like a round integer `2000000000`.
        let trailing_zeros = digits.bytes().rev().take_while(|&b| b == b'0').count();
        if trailing_zeros >= 6 {
            return None;
        }
        return Some(digits);
    }
    if digit_count == 11 && matches!(&digits[..2], "01" | "02" | "03" | "04" | "07" | "08" | "09") {
        let trailing_zeros = digits.bytes().rev().take_while(|&b| b == b'0').count();
        if trailing_zeros >= 6 {
            return None;
        }
        return Some(digits);
    }

    None
}
