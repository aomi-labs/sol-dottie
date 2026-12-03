//! The bundled brand fonts: measured and drawn here with `ttf-parser`, as
//! glyph outlines, so a width that fits here fits on the card. Drawing the
//! outlines ourselves keeps resvg's text stack (and its font-file loading,
//! which a package without a filesystem cannot link) out of the build.
use std::fmt::Write as _;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    /// Archivo Black: symbols and big numbers.
    Display,
    Mono,
    MonoBold,
    BodyBold,
    Italic,
    SemiItalic,
}

const FILES: [(&[u8], &str, u16, &str); 6] = [
    (
        include_bytes!("../../assets/card/fonts/ArchivoBlack-Regular.ttf"),
        "Archivo Black",
        400,
        "normal",
    ),
    (
        include_bytes!("../../assets/card/fonts/SpaceMono-Regular.ttf"),
        "Space Mono",
        400,
        "normal",
    ),
    (
        include_bytes!("../../assets/card/fonts/SpaceMono-Bold.ttf"),
        "Space Mono",
        700,
        "normal",
    ),
    (
        include_bytes!("../../assets/card/fonts/WorkSans-Bold.ttf"),
        "Work Sans",
        700,
        "normal",
    ),
    (
        include_bytes!("../../assets/card/fonts/WorkSans-MediumItalic.ttf"),
        "Work Sans",
        500,
        "italic",
    ),
    (
        include_bytes!("../../assets/card/fonts/WorkSans-SemiBoldItalic.ttf"),
        "Work Sans",
        600,
        "italic",
    ),
];

impl Font {
    fn index(self) -> usize {
        self as usize
    }
}

struct Metrics {
    face: ttf_parser::Face<'static>,
    upem: f32,
    /// Fallback advance for a glyph the font lacks.
    missing: f32,
}

struct Fonts {
    metrics: Vec<Metrics>,
}

fn fonts() -> &'static Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(|| {
        let metrics = FILES
            .iter()
            .map(|(bytes, ..)| {
                let face = ttf_parser::Face::parse(bytes, 0).expect("bundled font parses");
                let upem = f32::from(face.units_per_em());
                Metrics {
                    face,
                    upem,
                    missing: upem * 0.6,
                }
            })
            .collect();
        Fonts { metrics }
    })
}

/// Advance width of `text` at `size` px with `ls` em of letter spacing.
pub fn width(font: Font, text: &str, size: f32, ls: f32) -> f32 {
    let m = &fonts().metrics[font.index()];
    let units: f32 = text
        .chars()
        .map(|c| {
            m.face
                .glyph_index(c)
                .and_then(|g| m.face.glyph_hor_advance(g))
                .map_or(m.missing, f32::from)
        })
        .sum();
    units * size / m.upem + ls * size * text.chars().count() as f32
}

/// Ascender and descender (positive) as fractions of the font size.
pub fn extents(font: Font) -> (f32, f32) {
    let m = &fonts().metrics[font.index()];
    (
        f32::from(m.face.ascender()) / m.upem,
        -f32::from(m.face.descender()) / m.upem,
    )
}

/// SVG path data for `text` set in `font` at `size` px, its baseline
/// starting at (`x`, `y`), with `ls` px after every glyph (SVG
/// `letter-spacing`). Advances are the ones [`width`] measures. A glyph the
/// font lacks (CJK, emoji) is drawn from Work Sans, else as the font's
/// missing-glyph box, so it shows rather than vanishes.
pub fn path(font: Font, text: &str, x: f32, y: f32, size: f32, ls: f32) -> String {
    let all = &fonts().metrics;
    let m = &all[font.index()];
    let fallback = &all[Font::BodyBold.index()];
    let mut pen = Pen {
        d: String::new(),
        x,
        y,
        scale: 0.0,
    };
    let mut cx = x;
    for c in text.chars() {
        let own = m.face.glyph_index(c);
        let (face, glyph) = match own {
            Some(g) => (m, g),
            None => match fallback.face.glyph_index(c) {
                Some(g) => (fallback, g),
                None => (m, ttf_parser::GlyphId(0)),
            },
        };
        pen.x = cx;
        pen.scale = size / face.upem;
        face.face.outline_glyph(glyph, &mut pen);
        let advance = own
            .and_then(|g| m.face.glyph_hor_advance(g))
            .map_or(m.missing, f32::from);
        cx += advance * size / m.upem + ls;
    }
    pen.d
}

/// Writes glyph outlines (font units, y up) as SVG path data (px, y down).
struct Pen {
    d: String,
    x: f32,
    y: f32,
    scale: f32,
}

impl Pen {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.scale, self.y - y * self.scale)
    }
}

impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        let _ = write!(self.d, "M{x:.2} {y:.2}");
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        let _ = write!(self.d, "L{x:.2} {y:.2}");
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (x1, y1) = self.at(x1, y1);
        let (x, y) = self.at(x, y);
        let _ = write!(self.d, "Q{x1:.2} {y1:.2} {x:.2} {y:.2}");
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x1, y1) = self.at(x1, y1);
        let (x2, y2) = self.at(x2, y2);
        let (x, y) = self.at(x, y);
        let _ = write!(self.d, "C{x1:.2} {y1:.2} {x2:.2} {y2:.2} {x:.2} {y:.2}");
    }

    fn close(&mut self) {
        self.d.push('Z');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_is_monospaced_and_display_is_wide() {
        let a = width(Font::MonoBold, "1111", 100.0, 0.0);
        let b = width(Font::MonoBold, "WWWW", 100.0, 0.0);
        assert!((a - b).abs() < 0.01);
        assert!(
            width(Font::Display, "TADA", 100.0, 0.0) > width(Font::BodyBold, "TADA", 100.0, 0.0)
        );
        assert!(width(Font::Mono, "AB", 10.0, 0.1) > width(Font::Mono, "AB", 10.0, 0.0));
    }

    #[test]
    fn text_draws_as_outlines_even_without_the_glyph() {
        let d = path(Font::Display, "TADA", 10.0, 50.0, 40.0, 0.0);
        assert!(d.starts_with('M') && d.ends_with('Z'), "{d}");
        // A space has no outline; CJK falls back to a box, never nothing.
        assert!(path(Font::Mono, " ", 0.0, 0.0, 10.0, 0.0).is_empty());
        assert!(!path(Font::Mono, "猫", 0.0, 0.0, 10.0, 0.0).is_empty());
    }
}
