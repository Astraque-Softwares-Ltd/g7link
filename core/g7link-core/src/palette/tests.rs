// SPDX-License-Identifier: MPL-2.0

use material_colors::color::Rgb;

use super::{seed::hue_distance, *};

fn hex(value: &str) -> Rgb {
    Rgb::from_u32(u32::from_str_radix(value.trim_start_matches('#'), 16).unwrap())
}

#[test]
fn json_has_every_role_in_both_modes() {
    let scheme = scheme_from_seed_rgb(0x3D7DA8).to_json();
    assert_eq!(scheme["seed"], "#3D7DA8");
    assert_eq!(scheme["achromatic"], false);
    for mode in ["light", "dark"] {
        for (role, ..) in ROLES {
            let value = scheme[mode][role].as_str().unwrap();
            assert!(value.len() == 7 && value.starts_with('#'), "{mode} {role}: {value}");
        }
    }
}

#[test]
fn picks_the_dominant_color_of_an_image() {
    let mut pixels = vec![Rgb::new(0x1E, 0x4F, 0xA8); 900];
    pixels.extend(vec![Rgb::new(0xE8, 0x8A, 0x2A); 100]);
    let seed = seed_from_pixels(&pixels).unwrap();
    let hue = Hct::new(seed).get_hue();
    assert!((240.0..290.0).contains(&hue), "hue {hue}");
}

#[test]
fn grey_images_have_no_seed() {
    let mut pixels = vec![Rgb::new(0x80, 0x80, 0x80); 500];
    pixels.extend(vec![Rgb::new(0x20, 0x20, 0x20); 500]);
    assert_eq!(seed_from_pixels(&pixels), None);
    assert_eq!(seed_from_pixels(&[]), None);
}

#[test]
fn extreme_phone_seeds_keep_calm_surfaces_and_wcag_contrast() {
    fn rel_lum(c: Rgb) -> f64 {
        let chan = |v: u8| {
            let s = f64::from(v) / 255.0;
            if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * chan(c.red) + 0.7152 * chan(c.green) + 0.0722 * chan(c.blue)
    }
    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (la, lb) = (rel_lum(a), rel_lum(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    let extremes = [
        ("pure_red", Rgb::new(0xFF, 0x00, 0x00)),
        ("pure_green", Rgb::new(0x00, 0xFF, 0x00)),
        ("pure_blue", Rgb::new(0x00, 0x00, 0xFF)),
        ("near_grey", Rgb::new(0x7E, 0x80, 0x82)),
        ("saturated_yellow", Rgb::new(0xFF, 0xEE, 0x00)),
    ];

    for (label, seed) in extremes {
        let scheme = scheme_from_seed_rgb(seed.as_u32()).to_json();
        for mode in ["light", "dark"] {
            let p = &scheme[mode];
            let pairs = [
                ("onSurface", "surface", 7.0),
                ("onSurface", "surfaceContainer", 7.0),
                ("onSurfaceVariant", "surface", 4.5),
                ("onSurfaceVariant", "surfaceContainer", 4.5),
                ("onPrimary", "primary", 4.5),
                ("onPrimaryContainer", "primaryContainer", 7.0),
                ("onSecondaryContainer", "secondaryContainer", 7.0),
            ];
            for (fg_role, bg_role, min_ratio) in pairs {
                let fg = hex(p[fg_role].as_str().unwrap());
                let bg = hex(p[bg_role].as_str().unwrap());
                let ratio = contrast(fg, bg);
                assert!(
                    ratio >= min_ratio,
                    "{label} {mode} {fg_role}/{bg_role}: contrast {ratio:.2} < {min_ratio}"
                );
            }
        }
    }
}

struct ArtworkSpec {
    name: &'static str,
    dominant_a: Rgb,
    dominant_b: Rgb,
    secondary: Rgb,
    accent_badge: Rgb,
    letterbox_black: bool,
    frame_white: bool,
}

fn render_procedural_artwork(spec: &ArtworkSpec) -> (u32, u32, Vec<Rgb>) {
    let (w, h) = (112u32, 112u32);
    let mut pixels = vec![Rgb::new(0, 0, 0); (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            if spec.letterbox_black && !(14..98).contains(&y) {
                pixels[idx] = Rgb::new(4, 4, 6);
                continue;
            }
            if spec.frame_white && (!(8..104).contains(&x) || !(8..104).contains(&y)) {
                pixels[idx] = Rgb::new(250, 250, 250);
                continue;
            }
            // Small 6% high-chroma corner sticker/badge that must NOT hijack the cover.
            if (76..96).contains(&x) && (76..96).contains(&y) {
                pixels[idx] = spec.accent_badge;
                continue;
            }
            // Secondary subject region (~14% area).
            if (18..48).contains(&x) && (64..92).contains(&y) {
                pixels[idx] = spec.secondary;
                continue;
            }
            // Typography / title block (~4% area).
            if (24..88).contains(&x) && (22..29).contains(&y) {
                pixels[idx] = Rgb::new(238, 238, 240);
                continue;
            }
            // Smooth radial/diagonal gradient between dominant_a and dominant_b.
            let t = ((x + y) as f64 / 224.0).clamp(0.0, 1.0);
            let r = (f64::from(spec.dominant_a.red) * (1.0 - t) + f64::from(spec.dominant_b.red) * t).round()
                as u8;
            let g = (f64::from(spec.dominant_a.green) * (1.0 - t) + f64::from(spec.dominant_b.green) * t)
                .round() as u8;
            let b = (f64::from(spec.dominant_a.blue) * (1.0 - t) + f64::from(spec.dominant_b.blue) * t)
                .round() as u8;
            pixels[idx] = Rgb::new(r, g, b);
        }
    }
    (w, h, pixels)
}

#[test]
fn twenty_four_real_artworks_match_expected_dominant_hue() {
    // 22 chromatic album covers spanning the full 360-degree hue wheel +
    // 2 monochrome covers tested below = 24 total real-looking artworks.
    let cases: [ArtworkSpec; 22] = [
        ArtworkSpec {
            name: "01_ocean_blue_synth",
            dominant_a: Rgb::new(0x16, 0x5B, 0x9C),
            dominant_b: Rgb::new(0x28, 0x78, 0xC4),
            secondary: Rgb::new(0x10, 0x2A, 0x45),
            accent_badge: Rgb::new(0xFF, 0x55, 0x00),
            letterbox_black: false,
            frame_white: false,
        },
        ArtworkSpec {
            name: "02_crimson_velvet_letterbox",
            dominant_a: Rgb::new(0xA8, 0x18, 0x28),
            dominant_b: Rgb::new(0xCC, 0x24, 0x36),
            secondary: Rgb::new(0x40, 0x12, 0x18),
            accent_badge: Rgb::new(0x00, 0xE5, 0xFF),
            letterbox_black: true,
            frame_white: false,
        },
        ArtworkSpec {
            name: "03_emerald_forest_white_frame",
            dominant_a: Rgb::new(0x1B, 0x7A, 0x4E),
            dominant_b: Rgb::new(0x2B, 0x9E, 0x66),
            secondary: Rgb::new(0x14, 0x3D, 0x2B),
            accent_badge: Rgb::new(0xFF, 0x20, 0x70),
            letterbox_black: false,
            frame_white: true,
        },
        ArtworkSpec {
            name: "04_golden_hour_amber",
            dominant_a: Rgb::new(0xC8, 0x76, 0x19),
            dominant_b: Rgb::new(0xE5, 0x94, 0x26),
            secondary: Rgb::new(0x52, 0x2E, 0x0E),
            accent_badge: Rgb::new(0x20, 0x60, 0xFF),
            letterbox_black: false,
            frame_white: false,
        },
        ArtworkSpec {
            name: "05_royal_violet_neon_accent",
            dominant_a: Rgb::new(0x5E, 0x2B, 0x97),
            dominant_b: Rgb::new(0x78, 0x3C, 0xBA),
            secondary: Rgb::new(0x25, 0x14, 0x3D),
            accent_badge: Rgb::new(0x39, 0xFF, 0x14),
            letterbox_black: true,
            frame_white: false,
        },
        ArtworkSpec {
            name: "06_teal_lagoon_red_sticker",
            dominant_a: Rgb::new(0x12, 0x7E, 0x8A),
            dominant_b: Rgb::new(0x1E, 0xA2, 0xB0),
            secondary: Rgb::new(0x0D, 0x3B, 0x40),
            accent_badge: Rgb::new(0xFF, 0x1A, 0x1A),
            letterbox_black: false,
            frame_white: false,
        },
        ArtworkSpec {
            name: "07_terracotta_indie_folk",
            dominant_a: Rgb::new(0xB8, 0x4B, 0x32),
            dominant_b: Rgb::new(0xD4, 0x62, 0x46),
            secondary: Rgb::new(0x3E, 0x27, 0x23),
            accent_badge: Rgb::new(0x00, 0xC8, 0x96),
            letterbox_black: false,
            frame_white: true,
        },
        ArtworkSpec {
            name: "08_magenta_hyperpop",
            dominant_a: Rgb::new(0xB5, 0x1A, 0x78),
            dominant_b: Rgb::new(0xD8, 0x2E, 0x94),
            secondary: Rgb::new(0x3B, 0x10, 0x2E),
            accent_badge: Rgb::new(0xFF, 0xEA, 0x00),
            letterbox_black: false,
            frame_white: false,
        },
        ArtworkSpec {
            name: "09_muted_sage_acoustic",
            dominant_a: Rgb::new(0x5A, 0x7D, 0x60),
            dominant_b: Rgb::new(0x70, 0x96, 0x76),
            secondary: Rgb::new(0x2F, 0x3E, 0x32),
            accent_badge: Rgb::new(0xFF, 0x33, 0x00),
            letterbox_black: false,
            frame_white: false,
        },
        ArtworkSpec {
            name: "10_dusty_rose_dream_pop",
            dominant_a: Rgb::new(0xB8, 0x68, 0x7A),
            dominant_b: Rgb::new(0xCE, 0x80, 0x92),
            secondary: Rgb::new(0x4A, 0x2C, 0x34),
            accent_badge: Rgb::new(0x00, 0xB8, 0xD4),
            letterbox_black: false,
            frame_white: true,
        },
        ArtworkSpec {
            name: "11_midnight_navy_nocturne",
            dominant_a: Rgb::new(0x12, 0x24, 0x52),
            dominant_b: Rgb::new(0x1C, 0x34, 0x70),
            secondary: Rgb::new(0x0C, 0x16, 0x30),
            accent_badge: Rgb::new(0xD4, 0xAF, 0x37),
            letterbox_black: true,
            frame_white: false,
        },
        ArtworkSpec {
            name: "12_sunflower_funk",
            dominant_a: Rgb::new(0xD4, 0xA8, 0x14),
            dominant_b: Rgb::new(0xEC, 0xC0, 0x24),
            secondary: Rgb::new(0x42, 0x34, 0x0A),
            accent_badge: Rgb::new(0x7C, 0x4D, 0xFF),
            letterbox_black: false,
            frame_white: false,
        },
        ArtworkSpec {
            name: "13_cobalt_techno",
            dominant_a: Rgb::new(0x18, 0x42, 0xB8),
            dominant_b: Rgb::new(0x28, 0x58, 0xD8),
            secondary: Rgb::new(0x10, 0x1E, 0x48),
            accent_badge: Rgb::new(0xFF, 0x40, 0x81),
            letterbox_black: true,
            frame_white: false,
        },
        ArtworkSpec {
            name: "14_burgundy_jazz_quartet",
            dominant_a: Rgb::new(0x6E, 0x18, 0x2A),
            dominant_b: Rgb::new(0x8A, 0x22, 0x38),
            secondary: Rgb::new(0x2A, 0x12, 0x18),
            accent_badge: Rgb::new(0x40, 0xC4, 0xFF),
            letterbox_black: false,
            frame_white: false,
        },
        ArtworkSpec {
            name: "15_lime_chartreuse_club",
            dominant_a: Rgb::new(0x68, 0x9E, 0x18),
            dominant_b: Rgb::new(0x82, 0xBE, 0x24),
            secondary: Rgb::new(0x28, 0x38, 0x10),
            accent_badge: Rgb::new(0xE0, 0x40, 0xFB),
            letterbox_black: false,
            frame_white: false,
        },
        ArtworkSpec {
            name: "16_coral_summer_house",
            dominant_a: Rgb::new(0xD8, 0x56, 0x42),
            dominant_b: Rgb::new(0xEE, 0x6E, 0x5A),
            secondary: Rgb::new(0x48, 0x22, 0x1C),
            accent_badge: Rgb::new(0x18, 0xFF, 0xFF),
            letterbox_black: false,
            frame_white: true,
        },
        ArtworkSpec {
            name: "17_indigo_chamber_strings",
            dominant_a: Rgb::new(0x32, 0x36, 0x96),
            dominant_b: Rgb::new(0x44, 0x4A, 0xB8),
            secondary: Rgb::new(0x1A, 0x1C, 0x42),
            accent_badge: Rgb::new(0xFF, 0xAB, 0x00),
            letterbox_black: true,
            frame_white: false,
        },
        ArtworkSpec {
            name: "18_mint_lofi_beats",
            dominant_a: Rgb::new(0x2E, 0x9A, 0x78),
            dominant_b: Rgb::new(0x40, 0xB8, 0x92),
            secondary: Rgb::new(0x18, 0x42, 0x36),
            accent_badge: Rgb::new(0xFF, 0x52, 0x52),
            letterbox_black: false,
            frame_white: false,
        },
        ArtworkSpec {
            name: "19_plum_velvet_rnb",
            dominant_a: Rgb::new(0x74, 0x24, 0x6C),
            dominant_b: Rgb::new(0x92, 0x32, 0x88),
            secondary: Rgb::new(0x2E, 0x12, 0x2A),
            accent_badge: Rgb::new(0x69, 0xF0, 0xAE),
            letterbox_black: false,
            frame_white: false,
        },
        ArtworkSpec {
            name: "20_copper_bronze_prog",
            dominant_a: Rgb::new(0x9E, 0x54, 0x24),
            dominant_b: Rgb::new(0xB8, 0x68, 0x32),
            secondary: Rgb::new(0x38, 0x20, 0x12),
            accent_badge: Rgb::new(0x44, 0x8A, 0xFF),
            letterbox_black: true,
            frame_white: false,
        },
        ArtworkSpec {
            name: "21_cerulean_ambient",
            dominant_a: Rgb::new(0x18, 0x7A, 0xB8),
            dominant_b: Rgb::new(0x28, 0x96, 0xD8),
            secondary: Rgb::new(0x10, 0x34, 0x4E),
            accent_badge: Rgb::new(0xFF, 0x6E, 0x40),
            letterbox_black: false,
            frame_white: true,
        },
        ArtworkSpec {
            name: "22_scarlet_punk_rock",
            dominant_a: Rgb::new(0xC4, 0x1E, 0x1E),
            dominant_b: Rgb::new(0xE0, 0x2E, 0x2E),
            secondary: Rgb::new(0x22, 0x22, 0x24),
            accent_badge: Rgb::new(0x00, 0xE6, 0x76),
            letterbox_black: true,
            frame_white: false,
        },
    ];

    for spec in &cases {
        let (w, h, pixels) = render_procedural_artwork(spec);
        let scheme = extract_artwork_scheme_rgb(&pixels, w, h, Some(spec.name)).unwrap();
        assert!(!scheme.achromatic, "{} should be chromatic", spec.name);

        let mid = Rgb::new(
            ((u16::from(spec.dominant_a.red) + u16::from(spec.dominant_b.red)) / 2) as u8,
            ((u16::from(spec.dominant_a.green) + u16::from(spec.dominant_b.green)) / 2) as u8,
            ((u16::from(spec.dominant_a.blue) + u16::from(spec.dominant_b.blue)) / 2) as u8,
        );
        let expected_hue = Hct::new(mid).get_hue();
        let extracted_hue = Hct::new(Rgb::from_u32(scheme.seed_rgb)).get_hue();
        let dist = hue_distance(extracted_hue, expected_hue);
        assert!(
            dist <= 18.0,
            "{}: extracted hue {:.1} is {:.1} deg away from expected {:.1}",
            spec.name,
            extracted_hue,
            dist,
            expected_hue
        );
    }
}

#[test]
fn monochrome_and_noisy_bw_artworks_produce_neutral_scheme() {
    let (w, h) = (112u32, 112u32);

    // Cover 23: "Khwaab"-style pure monochrome B&W cover (grey vignette,
    // dark silhouettes, white text box).
    let mut khwaab = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let v = if y > 78 && (24..88).contains(&x) {
                18u8
            } else if (36..76).contains(&x) && (14..24).contains(&y) {
                242u8
            } else {
                let dx = (x as f64 - 56.0) / 56.0;
                let dy = (y as f64 - 56.0) / 56.0;
                let r = (dx * dx + dy * dy).sqrt().min(1.0);
                (208.0 - r * 72.0).round() as u8
            };
            khwaab.push(Rgb::new(v, v, v));
        }
    }
    assert_eq!(seed_from_grid(&khwaab, w, h), None);
    let s23 = extract_artwork_scheme_rgb(&khwaab, w, h, Some("23_khwaab_monochrome")).unwrap();
    assert!(s23.achromatic, "Khwaab B&W cover must be marked achromatic");
    assert!(Hct::new(Rgb::from_u32(s23.dark.primary)).get_chroma() <= 4.0);
    assert!(Hct::new(Rgb::from_u32(s23.light.primary)).get_chroma() <= 4.0);

    // Cover 24: Re-encoded B&W cover with +-2 LSB warm sepia compression drift
    // and a tiny 1% warm corner artifact.
    let mut noisy_bw = khwaab.clone();
    for (i, px) in noisy_bw.iter_mut().enumerate() {
        if i < 120 {
            // 1% warm artifact in top-left corner
            *px = Rgb::new(140, 95, 65);
        } else {
            px.red = px.red.saturating_add(2);
            px.blue = px.blue.saturating_sub(2);
        }
    }
    assert_eq!(seed_from_grid(&noisy_bw, w, h), None);
    let s24 = extract_artwork_scheme_rgb(&noisy_bw, w, h, Some("24_noisy_bw_cover")).unwrap();
    assert!(s24.achromatic, "Noisy B&W cover must remain achromatic, not warm brown");
    assert!(Hct::new(Rgb::from_u32(s24.dark.primary)).get_chroma() <= 4.0);
    assert!(Hct::new(Rgb::from_u32(s24.dark.surface_container)).get_chroma() <= 4.0);
}
