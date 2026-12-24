// SPDX-License-Identifier: MPL-2.0

use super::{address::STREET_DESIGNATORS, *};

#[test]
fn street_designators_are_sorted_for_binary_search() {
    assert!(STREET_DESIGNATORS.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn web_links_vs_file_paths_and_text() {
    let positives = [
        ("https://g7.astraque.io/docs?tab=1#top", "https://g7.astraque.io/docs?tab=1#top"),
        ("  http://example.com/path/to/page  ", "http://example.com/path/to/page"),
        (
            "HTTPS://github.com/Astraque-Softwares-Ltd/g7link",
            "https://github.com/Astraque-Softwares-Ltd/g7link",
        ),
        (
            "www.wikipedia.org/wiki/Rust_(programming_language)",
            "https://www.wikipedia.org/wiki/Rust_(programming_language)",
        ),
        ("http://192.168.1.1:8080/admin", "http://192.168.1.1:8080/admin"),
        ("http://localhost:3000/api/health", "http://localhost:3000/api/health"),
    ];
    for (input, expected) in positives {
        let got = classify_clip(input);
        assert_eq!(
            got,
            Some(ClipSuggestion { kind: ClipKind::WebLink, target: expected.into() }),
            "expected WebLink for {input:?}"
        );
    }

    let negatives = [
        r"C:\Users\Alice\Documents\report.pdf",
        "C:/Users/Alice/Documents/report.pdf",
        r"\\server\share\folder\file.txt",
        "/usr/local/bin/g7link",
        "~/Downloads/photo.jpg",
        "file:///C:/Users/Alice/test.html",
        "ftp://files.example.com/pub/archive.zip",
        "https://",
        "http://not_a_host",
        "Check out https://example.com and let me know",
    ];
    for input in negatives {
        let got = classify_clip(input);
        assert_ne!(
            got.as_ref().map(|s| s.kind),
            Some(ClipKind::WebLink),
            "should not classify {input:?} as WebLink"
        );
    }
}

#[test]
fn emails_vs_handles_and_filenames() {
    let positives = [
        ("alex.chen+work@example.com", "alex.chen+work@example.com"),
        ("  support@g7link.dev  ", "support@g7link.dev"),
        ("mailto:billing@company.co.uk?subject=Invoice", "billing@company.co.uk"),
    ];
    for (input, expected) in positives {
        let got = classify_clip(input);
        assert_eq!(
            got,
            Some(ClipSuggestion { kind: ClipKind::Email, target: expected.into() }),
            "expected Email for {input:?}"
        );
    }

    let negatives = [
        "@username",
        "git@github.com:Astraque-Softwares-Ltd/g7link.git",
        "banner@2x.png",
        "user@localhost",
        "user@@example.com",
        ".user@example.com",
        "user@example",
    ];
    for input in negatives {
        let got = classify_clip(input);
        assert_eq!(got, None, "expected None for {input:?}, got {got:?}");
    }
}

#[test]
fn phone_numbers_vs_amounts_dates_and_otps() {
    let positives = [
        ("+1 (415) 555-0199", "+14155550199"),
        ("+15550100", "+15550100"),
        ("+44 20 7946 0958", "+442079460958"),
        ("+91 98765 43210", "+919876543210"),
        ("+49 30 901820", "+4930901820"),
        ("(415) 555-0199", "4155550199"),
        ("415-555-0199", "4155550199"),
        ("415.555.0199", "4155550199"),
        ("1-800-555-0199", "18005550199"),
        ("020 7946 0958", "02079460958"),
        ("9845012345", "9845012345"),
        ("tel:+1-800-555-0130", "+18005550130"),
    ];
    for (input, expected) in positives {
        let got = classify_clip(input);
        assert_eq!(
            got,
            Some(ClipSuggestion { kind: ClipKind::PhoneNumber, target: expected.into() }),
            "expected PhoneNumber for {input:?}"
        );
    }

    let negatives = [
        // One-time codes (must get no chip!)
        "482910",
        "739-201",
        "G-582910",
        "Your verification code is 839201",
        // Hyphenated 8-digit non-OTP
        "1234-5678",
        // SSN
        "123-45-6789",
        // Dates & times
        "2026-10-08",
        "08-10-2026",
        "2026.10.08",
        "10/08/2026",
        // Currency amounts & decimals
        "$1,234,567.89",
        "12,345,678",
        "€49.99",
        "₹1,50,000",
        "123456.78",
        // IPv4 & versions
        "192.168.1.100",
        "10.0.0.1",
        // Unix timestamps / bare 10-digit starting with 1 / round or sequential numbers
        "1700000000",
        "2000000000",
        "1234567890",
        "9876543210",
        "0000000000",
    ];
    for input in negatives {
        let got = classify_clip(input);
        assert_eq!(got, None, "expected None for {input:?}, got {got:?}");
    }
}

#[test]
fn tracking_numbers_vs_ordinary_long_numbers() {
    let positives = [
        // UPS
        ("1Z999AA10123456784", "1Z999AA10123456784"),
        ("1z 999 aa1 01 2345 6784", "1Z999AA10123456784"),
        // USPS 20-22 digits
        ("9400 1000 0000 0000 0000 12", "9400100000000000000012"),
        ("9205590175547700001234", "9205590175547700001234"),
        // UPU S10 international (US, UK, DE, IN, CA, JP)
        ("EA123456789US", "EA123456789US"),
        ("RR 987 654 321 GB", "RR987654321GB"),
        ("CE123456789DE", "CE123456789DE"),
        ("EE123456789IN", "EE123456789IN"),
        ("LX123456789CA", "LX123456789CA"),
        // Amazon Logistics
        ("TBA123456789012", "TBA123456789012"),
        // FedEx Door Tag & Ground 22-digit
        ("DT123456789012", "DT123456789012"),
        ("9612019999999999999912", "9612019999999999999912"),
        // DHL Germany / eCommerce
        ("JJD0003900012345678", "JJD0003900012345678"),
    ];
    for (input, expected) in positives {
        let got = classify_clip(input);
        assert_eq!(
            got,
            Some(ClipSuggestion { kind: ClipKind::TrackingNumber, target: expected.into() }),
            "expected TrackingNumber for {input:?}"
        );
    }

    let negatives = [
        // Ordinary long numbers, credit cards, bank accounts, IMEI
        "123456789012",
        "123456789012345",
        "4111 1111 1111 1111",
        "4532-0151-1283-0366",
        "12345678901234567890",
        // Random 13-char string with non-country suffix
        "AB123456789ZZ",
        "XY123456789US",
    ];
    for input in negatives {
        let got = classify_clip(input);
        assert_eq!(got, None, "expected None for {input:?}, got {got:?}");
    }
}

#[test]
fn street_addresses_across_countries_vs_sentences() {
    let positives = [
        // US
        "1600 Amphitheatre Parkway, Mountain View, CA 94043",
        "350 Fifth Avenue\nNew York, NY 10118",
        "742 Evergreen Terrace",
        // UK
        "221B Baker Street, London NW1 6XE",
        "10 Downing Street, London, SW1A 2AA",
        // Canada
        "100 Queen St W, Toronto, ON M5H 2N2",
        // Germany
        "Friedrichstraße 123, 10117 Berlin",
        "Marienplatz 1, 80331 München",
        // France
        "24 Rue de Rivoli, 75004 Paris",
        // India
        "42 MG Road, Bengaluru, Karnataka 560001",
        // Australia
        "300 George St, Sydney NSW 2000",
    ];
    for input in positives {
        let got = classify_clip(input);
        assert_eq!(
            got.as_ref().map(|s| s.kind),
            Some(ClipKind::StreetAddress),
            "expected StreetAddress for {input:?}, got {got:?}"
        );
    }

    let negatives = [
        "I drove 2 miles down the road",
        "3rd place winner in the tournament",
        "Please wait 5 minutes on the way",
        "Meeting at 3pm tomorrow",
        "let x = 100; // main street variable",
        "Error at line 42: connection reset by peer",
    ];
    for input in negatives {
        let got = classify_clip(input);
        assert_eq!(got, None, "expected None for {input:?}, got {got:?}");
    }
}

#[test]
fn debug_does_not_leak_target() {
    let s = ClipSuggestion { kind: ClipKind::PhoneNumber, target: "+14155550199".into() };
    let dbg = format!("{s:?}");
    assert!(dbg.contains("PhoneNumber"));
    assert!(!dbg.contains("4155550199"), "Debug leaked target: {dbg}");
}

#[test]
fn fuzz_clip_kind_classify_arbitrary_unicode_10k() {
    let mut seed = 0x6C62_272E_07BB_0142u64;
    let mut next_u64 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    let fragments: &[&str] = &[
        "https://",
        "http://",
        "www.",
        "mailto:",
        "tel:",
        "@",
        ".com",
        ".de",
        "1Z999AA10123456784",
        "EA123456789US",
        "TBA123456789012",
        "+1 (415) 555-0199",
        "1600 Amphitheatre Parkway, Mountain View, CA 94043",
        "Friedrichstraße 123, 10117 Berlin",
        "G-482913",
        "482913",
        "İ",
        "München",
        "🦀",
        "\u{200B}\u{FEFF}",
        "://",
        "[]",
        "()",
        "...",
        "---",
    ];

    let mut s = String::with_capacity(256);
    for _ in 0..10_000usize {
        s.clear();
        let pieces = (next_u64() % 10) as usize;
        for _ in 0..pieces {
            let r = next_u64();
            match r % 4 {
                0 => s.push_str(fragments[(r as usize >> 8) % fragments.len()]),
                1 => {
                    let cp = (r as u32) % 0x11_0000;
                    if let Some(ch) = char::from_u32(cp) {
                        s.push(ch);
                    }
                }
                2 => {
                    let len = 1 + ((r >> 12) % 16) as usize;
                    for _ in 0..len {
                        let b = 0x20u8 + ((next_u64() % 95) as u8);
                        s.push(b as char);
                    }
                }
                _ => {
                    let raw_bytes = r.to_le_bytes();
                    s.push_str(&String::from_utf8_lossy(&raw_bytes));
                }
            }
        }

        if let Some(suggestion) = classify_clip(&s) {
            assert!(!suggestion.target.is_empty());
            assert!(!suggestion.action_label().is_empty());
            assert!(!suggestion.kind.as_str().is_empty());
            // OTP clips must never produce a suggestion chip.
            assert!(!crate::otp::is_otp_clip(s.trim()));
            // Debug must never leak target string when target is non-trivial.
            if suggestion.target.len() >= 6
                && !"ClipSuggestionWebLinkStreetAddressPhoneNumberTrackingNumberEmail"
                    .contains(&suggestion.target)
            {
                assert!(!format!("{suggestion:?}").contains(&suggestion.target));
            }
            match suggestion.kind {
                ClipKind::WebLink => {
                    assert!(
                        suggestion.target.starts_with("http://") || suggestion.target.starts_with("https://")
                    );
                }
                ClipKind::Email => {
                    assert!(suggestion.target.contains('@'));
                }
                ClipKind::PhoneNumber => {
                    assert!(suggestion.target.bytes().all(|b| b.is_ascii_digit() || b == b'+'));
                }
                ClipKind::TrackingNumber => {
                    assert!((12..=26).contains(&suggestion.target.len()));
                    assert!(!tracking_search_url(&suggestion.target).is_empty());
                }
                ClipKind::StreetAddress => {
                    assert!(!maps_web_url(&suggestion.target).is_empty());
                }
            }
        }
        let _ = percent_encode(&s);
    }
}
