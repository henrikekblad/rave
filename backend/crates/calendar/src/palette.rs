//! Rave's event colours.

/// Rave's event colours (Tailwind 500 shades) and the nearest one to a calendar colour.
pub const PALETTE: [(&str, (i32, i32, i32)); 8] = [
    ("blue", (0x3b, 0x82, 0xf6)),
    ("red", (0xef, 0x44, 0x44)),
    ("green", (0x22, 0xc5, 0x5e)),
    ("yellow", (0xea, 0xb3, 0x08)),
    ("purple", (0xa8, 0x55, 0xf7)),
    ("pink", (0xec, 0x48, 0x99)),
    ("orange", (0xf9, 0x73, 0x16)),
    ("teal", (0x14, 0xb8, 0xa6)),
];

/// A palette name as it is, or the nearest palette colour to `#rrggbb`.
pub fn nearest_color(color: &str) -> &'static str {
    if let Some((name, _)) = PALETTE.iter().find(|(n, _)| *n == color) {
        return name;
    }
    let h = color.trim_start_matches('#');
    if h.len() != 6 {
        return "blue";
    }
    let (Ok(r), Ok(g), Ok(b)) = (
        i32::from_str_radix(h.get(0..2).unwrap_or("0"), 16),
        i32::from_str_radix(h.get(2..4).unwrap_or("0"), 16),
        i32::from_str_radix(h.get(4..6).unwrap_or("0"), 16),
    ) else {
        return "blue";
    };
    PALETTE
        .iter()
        .min_by_key(|(_, (pr, pg, pb))| (r - pr).pow(2) + (g - pg).pow(2) + (b - pb).pow(2))
        .map_or("blue", |(name, _)| name)
}
