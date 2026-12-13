//! Colour themes for the overview panel and the snap picker.

use crate::Theme;
use slint::Color;

pub struct Preset {
    pub name: &'static str,
    pub dark: bool,
    // 0xAARRGGBB
    panel: u32,
    tile: u32,
    tile_hover: u32,
    tile_current: u32,
    border: u32,
    text: u32,
    faint: u32,
    pill: u32,
    cell: u32,
    cell_hover: u32,
    heading: u32,
    blossom: bool,
    /// The overlay windows' background (see-through for the glass themes)
    window: u32,
    /// Windows' material behind the panel: 0 none, 1 Mica, 2 Acrylic, 3 Blur (src/win.rs)
    pub backdrop: u8,
}

const fn p(
    name: &'static str,
    dark: bool,
    panel: u32,
    tile: u32,
    tile_hover: u32,
    tile_current: u32,
    border: u32,
    text: u32,
    faint: u32,
    pill: u32,
    cell: u32,
    cell_hover: u32,
) -> Preset {
    // titles: a bit brighter than the faint text
    Preset { name, dark, panel, tile, tile_hover, tile_current, border, text, faint, pill, cell, cell_hover, heading: faint, blossom: false, window: panel, backdrop: 0 }
}

/// A theme with its own title colour (and optionally blossoms)
const fn with(mut t: Preset, heading: u32, blossom: bool) -> Preset {
    t.heading = heading;
    t.blossom = blossom;
    t
}

// Each theme is one hue: surfaces step up in lightness (panel → tile → hover → current) rather
// than leaning on borders, and the accent colour (Settings > Look) does the talking.
// p(name, dark, panel, tile, tile_hover, tile_current, border, text, faint, pill, cell, cell_hover), heading
pub const PRESETS: &[Preset] = &[
    // warm stone charcoal, sandstone headings
    with(p("Basalt", true, 0xFF181614, 0xFF211F1C, 0xFF2A2724, 0xFF2E2A26, 0xFF34302B, 0xFFEDE6DC, 0xFF9A9184, 0xFF2E2A26, 0xFF221F1C, 0xFF302C28), 0xFFD9B98C, false),
    // deep green-grey, lichen headings
    with(p("Moss", true, 0xFF111814, 0xFF18211C, 0xFF1F2A24, 0xFF223026, 0xFF2A3A30, 0xFFE3EDE6, 0xFF86998C, 0xFF243229, 0xFF19231D, 0xFF263429), 0xFF9FD3A8, false),
    // indigo turning plum, lavender headings
    with(p("Dusk", true, 0xFF14121F, 0xFF1C1930, 0xFF24203B, 0xFF2A2545, 0xFF332D52, 0xFFE9E6F7, 0xFF948DB3, 0xFF2B2648, 0xFF1D1A32, 0xFF2A2546), 0xFFC6B3FF, false),
    // dark amber-brown, gold headings
    with(p("Ember", true, 0xFF1A120E, 0xFF241913, 0xFF2E2018, 0xFF35241A, 0xFF402C20, 0xFFF5E8DD, 0xFFA88F7C, 0xFF3A281D, 0xFF261A14, 0xFF34241B), 0xFFFFB36B, false),
    // true black for OLED screens; only hover, the current desktop and edges glow deep teal
    with(p("Abyss", true, 0xFF000000, 0xFF000000, 0xFF071413, 0xFF0A1C1B, 0xFF12302D, 0xFFE8F4F2, 0xFF6F8F8B, 0xFF0D2422, 0xFF000000, 0xFF0C1F1D), 0xFF5FD4C4, false),
    // icy blue light
    with(p("Glacier", false, 0xFFEEF3F8, 0xFFFFFFFF, 0xFFF4F8FC, 0xFFE2ECF6, 0xFFD3DEE9, 0xFF15212E, 0xFF5D6E80, 0xFFDCE6F0, 0xFFF7FAFD, 0xFFE6EEF6), 0xFF2F6EA8, false),
    // warm paper light
    with(p("Linen", false, 0xFFF5F0E8, 0xFFFFFDF9, 0xFFFAF5EE, 0xFFEDE4D6, 0xFFE0D5C4, 0xFF2A2118, 0xFF7A6B5A, 0xFFE8DECF, 0xFFFFFBF5, 0xFFF0E7DA), 0xFF9A5B2A, false),
];

pub fn find(name: &str) -> &'static Preset {
    PRESETS.iter().find(|t| t.name.eq_ignore_ascii_case(name)).unwrap_or(&PRESETS[0])
}

fn c(argb: u32) -> Color {
    Color::from_argb_encoded(argb)
}

impl Preset {
    pub fn to_ui(&self) -> Theme {
        Theme {
            panel: c(self.panel),
            tile: c(self.tile),
            tile_hover: c(self.tile_hover),
            tile_current: c(self.tile_current),
            border: c(self.border),
            text: c(self.text),
            faint: c(self.faint),
            pill: c(self.pill),
            cell: c(self.cell),
            cell_hover: c(self.cell_hover),
            dark: self.dark,
            heading: c(self.heading),
            blossom: self.blossom,
            window: c(self.window),
        }
    }

    /// Panel colour as 0x00BBGGRR (for Win32).
    pub fn panel_bgr(&self) -> u32 {
        let (r, g, b) = ((self.panel >> 16) & 0xFF, (self.panel >> 8) & 0xFF, self.panel & 0xFF);
        (b << 16) | (g << 8) | r
    }

    /// The panel's outline, blended onto the panel colour, as 0x00BBGGRR.
    pub fn border_bgr(&self) -> u32 {
        let a = ((self.border >> 24) & 0xFF) as f32 / 255.0;
        let mix = |shift: u32| {
            let top = ((self.border >> shift) & 0xFF) as f32;
            let bottom = ((self.panel >> shift) & 0xFF) as f32;
            ((top * a + bottom * (1.0 - a)).round() as u32).min(255)
        };
        (mix(0) << 16) | (mix(8) << 8) | mix(16)
    }
}

pub fn choices() -> Vec<crate::ThemeChoice> {
    PRESETS
        .iter()
        .map(|t| crate::ThemeChoice { name: t.name.into(), panel: c(t.panel), tile: c(t.tile_current), text: c(t.text) })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::PRESETS;

    /// WCAG contrast ratio of two opaque 0xAARRGGBB colours
    fn contrast(a: u32, b: u32) -> f64 {
        let lum = |c: u32| {
            let ch = |s: u32| {
                let v = ((c >> s) & 0xFF) as f64 / 255.0;
                if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn every_theme_is_readable() {
        for t in PRESETS {
            for bg in [t.panel, t.tile, t.cell] {
                assert!(contrast(t.text, bg) >= 7.0, "{}: text", t.name);
                assert!(contrast(t.faint, bg) >= 4.5, "{}: faint text", t.name);
                assert!(contrast(t.heading, bg) >= 4.5, "{}: headings", t.name);
            }
        }
        assert_eq!(super::find("abyss").panel, 0xFF000000);
        assert_eq!(super::find("Midnight").name, "Basalt"); // old names fall back to the first
    }
}
