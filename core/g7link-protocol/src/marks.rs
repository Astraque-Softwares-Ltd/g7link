// SPDX-License-Identifier: MPL-2.0
//! Which logo stands for a device (`DeviceInfo.maker` and `.distro`,
//! `docs/protocol/v1.md` §6): a phone's maker, chosen on the phone from its
//! build properties, and a Linux PC's distribution, chosen on the PC from its
//! os-release `ID`. Both are tokens from a closed list (`[a-z0-9]{1,24}`), so
//! the same token names the app's file for it; a receiver keeps only a listed
//! one. The lists are generated from `assets/marks/marks.json` by
//! `cargo xtask marks`.

use crate::marks_table::{DISTRO_IDS, DISTROS, MAKER_BRANDS, MAKER_MANUFACTURERS, MAKERS, NO_MARK_BRANDS};

/// A token's length, at most.
pub const MAX_TOKEN_LEN: usize = 24;

/// The longest name the tables hold (`cargo xtask marks` keeps every alias
/// within it): a longer one is never looked up.
const MAX_ALIAS_LEN: usize = 64;

/// `text` as the maker tables hold names: ASCII letters lowercased and digits
/// kept, everything else dropped, so "TECNO MOBILE LIMITED" is
/// `tecnomobilelimited`. `None` when nothing is left, or more than any table
/// holds.
pub fn normalize(text: &str) -> Option<String> {
    let mut out = String::new();
    for c in text.chars().filter(char::is_ascii_alphanumeric) {
        if out.len() == MAX_ALIAS_LEN {
            return None;
        }
        out.push(c.to_ascii_lowercase());
    }
    (!out.is_empty()).then_some(out)
}

/// The phone maker's token for Android's `Build.BRAND` and
/// `Build.MANUFACTURER`: the brand's, matched exactly once normalised; only
/// when the brand has none, and isn't one known to have no mark, the
/// manufacturer's. So a Redmi is `redmi`, not `xiaomi`, and an iQOO (made by
/// vivo) has none. No substring is ever matched.
pub fn maker_token(brand: &str, manufacturer: &str) -> Option<&'static str> {
    if let Some(brand) = normalize(brand) {
        if let Some(token) = lookup(MAKER_BRANDS, &brand) {
            return Some(token);
        }
        if NO_MARK_BRANDS.iter().any(|b| *b == brand) {
            return None;
        }
    }
    lookup(MAKER_MANUFACTURERS, &normalize(manufacturer)?)
}

/// The distribution's token for an os-release `ID` ("ubuntu",
/// "opensuse-tumbleweed"), lowercased and matched exactly. `ID_LIKE` is never
/// read: a derivative without a mark of its own has none, not its parent's.
pub fn distro_token(id: &str) -> Option<&'static str> {
    let id = id.trim();
    if id.is_empty() || id.len() > MAX_ALIAS_LEN {
        return None;
    }
    lookup(DISTRO_IDS, &id.to_ascii_lowercase())
}

/// Whether `token` is exactly a listed maker's.
pub fn is_maker(token: &str) -> bool {
    MAKERS.contains(&token)
}

/// Whether `token` is exactly a listed distribution's.
pub fn is_distro(token: &str) -> bool {
    DISTROS.contains(&token)
}

fn lookup(table: &[(&str, &'static str)], name: &str) -> Option<&'static str> {
    table.iter().find(|(alias, _)| *alias == name).map(|(_, token)| *token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brand_wins_over_its_maker() {
        assert_eq!(maker_token("google", "Google"), Some("google"));
        assert_eq!(maker_token("Redmi", "Xiaomi"), Some("redmi"));
        assert_eq!(maker_token("POCO", "Xiaomi"), Some("poco"));
        assert_eq!(maker_token("Xiaomi", "Xiaomi"), Some("xiaomi"));
        assert_eq!(maker_token("Nokia", "HMD Global"), Some("nokia"));
        // A carrier's own brand on a Samsung.
        assert_eq!(maker_token("verizon", "samsung"), Some("samsung"));
    }

    /// A sub-brand made by another maker: its own mark when one ships, and
    /// never its maker's, so a mark-less one must be in `no_mark_brands`.
    fn own_mark_or_none(brand: &str, manufacturer: &str, token: &str) {
        let own = is_maker(token).then_some(token);
        assert_eq!(maker_token(brand, manufacturer), own, "{brand} / {manufacturer}");
        if own.is_none() {
            assert!(
                NO_MARK_BRANDS.contains(&token),
                "{brand} without a mark must not fall to {manufacturer}'s"
            );
        }
    }

    #[test]
    fn a_brand_without_a_mark_never_falls_to_its_maker() {
        own_mark_or_none("iQOO", "vivo", "iqoo");
        own_mark_or_none("OnePlus", "OnePlus", "oneplus");
        own_mark_or_none("OnePlus", "OPPO", "oneplus");
        assert_eq!(maker_token("vivo", "vivo"), Some("vivo"));
        for brand in NO_MARK_BRANDS {
            for (manufacturer, _) in MAKER_MANUFACTURERS {
                assert_eq!(maker_token(brand, manufacturer), None, "{brand} / {manufacturer}");
            }
        }
    }

    #[test]
    fn a_maker_is_named_by_its_full_company_name_only_where_listed() {
        assert_eq!(maker_token("TECNO", "TECNO MOBILE LIMITED"), Some("tecno"));
        assert_eq!(maker_token("", "TECNO MOBILE LIMITED"), Some("tecno"));
        assert_eq!(maker_token("Infinix", "INFINIX MOBILITY LIMITED"), Some("infinix"));
        // Parent companies have no mark: their brands do.
        assert_eq!(maker_token("unknown", "HMD Global"), None);
        assert_eq!(maker_token("unknown", "TRANSSION"), None);
    }

    #[test]
    fn odd_input_gives_none_without_panicking() {
        for (brand, manufacturer) in [
            ("", ""),
            ("   ", "\t\n"),
            ("サムスン", "华为"),
            ("xgooglex", "xgooglex"),
            ("googl", "oogle"),
            ("-", "_"),
        ] {
            assert_eq!(maker_token(brand, manufacturer), None, "{brand:?} / {manufacturer:?}");
        }
        let long = "google".repeat(2_000);
        assert_eq!(maker_token(&long, &long), None);
        assert_eq!(
            maker_token(&"x".repeat(10_000), "samsung"),
            Some("samsung"),
            "only the brand is too long"
        );
        assert_eq!(normalize(&"é".repeat(10_000)), None);
        assert_eq!(normalize(" Moto-G "), Some("motog".into()));
    }

    #[test]
    fn a_distribution_is_its_exact_id() {
        assert_eq!(distro_token("ubuntu"), Some("ubuntu"));
        assert_eq!(distro_token("Ubuntu"), Some("ubuntu"));
        assert_eq!(distro_token("opensuse-tumbleweed"), Some("opensuse"));
        assert_eq!(distro_token("opensuse-leap"), Some("opensuse"));
        assert_eq!(distro_token("pop"), Some("popos"));
        assert_eq!(distro_token("archarm"), Some("arch"));
        for id in ["", "  ", "nosuch", "ubuntu-like", "ubunt", "debian ubuntu", "popos "] {
            assert_eq!(distro_token(id), None, "{id:?}");
        }
        assert_eq!(distro_token(&"ubuntu".repeat(2_000)), None);
    }

    #[test]
    fn every_alias_leads_to_a_listed_token() {
        for (alias, token) in MAKER_BRANDS.iter().chain(MAKER_MANUFACTURERS) {
            assert!(is_maker(token), "{alias} → {token}");
            assert_eq!(normalize(alias).as_deref(), Some(*alias), "{alias} is held normalised");
        }
        for (alias, token) in MAKER_BRANDS {
            assert_eq!(maker_token(alias, ""), Some(*token), "{alias}");
        }
        for (alias, token) in DISTRO_IDS {
            assert!(is_distro(token), "{alias} → {token}");
            assert_eq!(distro_token(alias), Some(*token), "{alias}");
        }
        for brand in NO_MARK_BRANDS {
            assert_eq!(maker_token(brand, "samsung"), None, "{brand}");
        }
    }

    #[test]
    fn tokens_are_short_lowercase_names() {
        for token in MAKERS.iter().chain(DISTROS) {
            assert!(
                (1..=MAX_TOKEN_LEN).contains(&token.len())
                    && token.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()),
                "{token}"
            );
        }
        assert!(is_maker("google") && !is_maker("Google") && !is_maker(" google") && !is_maker(""));
        assert!(is_distro("ubuntu") && !is_distro("Ubuntu") && !is_distro("tux"));
    }
}
