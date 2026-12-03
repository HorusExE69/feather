//! A PDF page's text, for selecting and copying: each character with its box
//! (in PDF points, y downward), in reading order, line by line.
//!
//! The characters come from the PDF itself (hayro's interpreter, through a
//! device that only listens to glyphs). PDFs rarely store spaces between
//! words: where the next glyph starts clearly after this one's advance, a
//! space is put in.

use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache,
    InterpreterSettings, SoftMask,
    font::{Glyph, GlyphRun}, hayro_cmap::BfString, hayro_syntax::page::Page, interpret_page,
    util::TransformExt as _,
};
use hayro::kurbo::{BezPath, Point, Rect};

/// One character on the page.
#[derive(Debug, Clone, PartialEq)]
pub struct Char {
    pub text: String,
    /// Left edge and top of its box, in PDF points from the page's top left.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub line: usize,
}

/// A page's characters, in reading order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageText {
    pub chars: Vec<Char>,
}

/// A glyph as the interpreter draws it: its baseline origin, size and, when
/// the font tells it, its advance (all in points).
struct Raw {
    text: String,
    x: f32,
    baseline: f32,
    size: f32,
    advance: Option<f32>,
}

#[derive(Default)]
struct Collector {
    raws: Vec<Raw>,
}

impl<'a> Device<'a> for Collector {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let text = match glyph.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(s)) => s,
                None => continue,
            };
            let transform = props.transform * glyph.transform();
            let origin = transform * Point::ZERO;
            // The transform takes glyph units (thousandths of an em, as the
            // advances) to points: an em is a thousand units.
            let [a, b, c, d, _, _] = transform.as_coeffs();
            let size = (c * c + d * d).sqrt() as f32 * 1000.;
            let advance = match &**glyph {
                Glyph::Outline(outline) => outline.advance_width(),
                Glyph::Type3(_) => None,
            }
            .map(|units| units * (a * a + b * b).sqrt() as f32)
            .filter(|w| *w > 0.);
            if size > 0. {
                self.raws.push(Raw { text, x: origin.x as f32, baseline: origin.y as f32, size, advance });
            }
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// Reads a page's characters (in points, as `render_dimensions`).
pub fn extract(page: &Page<'_>) -> PageText {
    let cache = InterpreterCache::new();
    let (width, height) = page.render_dimensions();
    let mut context = Context::new(
        page.initial_transform(true).to_kurbo(),
        Rect::new(0., 0., width as f64, height as f64),
        &cache,
        page.xref(),
        InterpreterSettings::default(),
    );
    let mut collector = Collector::default();
    interpret_page(page, &mut context, &mut collector);
    layout(collector.raws)
}

/// Lines (glyphs at about the same baseline), left to right, with spaces in
/// the gaps: past the glyph's advance by a fifth of an em, or, without an
/// advance, a step clearly wider than the line's usual one.
fn layout(mut raws: Vec<Raw>) -> PageText {
    raws.sort_by(|a, b| a.baseline.total_cmp(&b.baseline).then(a.x.total_cmp(&b.x)));
    let mut lines: Vec<Vec<Raw>> = Vec::new();
    for raw in raws {
        match lines.last_mut() {
            Some(line) if (line[0].baseline - raw.baseline).abs() <= line[0].size.max(raw.size) * 0.4 => line.push(raw),
            _ => lines.push(vec![raw]),
        }
    }
    let mut chars = Vec::new();
    for (number, mut line) in lines.into_iter().enumerate() {
        line.sort_by(|a, b| a.x.total_cmp(&b.x));
        let steps: Vec<f32> = line.windows(2).map(|w| w[1].x - w[0].x).filter(|s| *s > 0.).collect();
        let usual = median(&steps).unwrap_or(line[0].size * 0.5);
        for (i, raw) in line.iter().enumerate() {
            let step = line.get(i + 1).map(|next| next.x - raw.x);
            let gap_follows = match raw.advance {
                Some(advance) => step.is_some_and(|s| s - advance > raw.size * 0.2),
                None => step.is_some_and(|s| s > usual * 1.45 && s > raw.size * 0.3),
            };
            let w = match (raw.advance, step) {
                (Some(advance), _) => advance,
                (None, Some(s)) if s > 0. && !gap_follows => s,
                _ => usual.min(raw.size),
            };
            let (top, h) = (raw.baseline - raw.size * 0.8, raw.size);
            chars.push(Char { text: raw.text.clone(), x: raw.x, y: top, w, h, line: number });
            let blank = |t: &str| t.chars().all(char::is_whitespace);
            if gap_follows && !blank(&raw.text) && !line.get(i + 1).is_some_and(|n| blank(&n.text)) {
                let next = &line[i + 1];
                chars.push(Char { text: " ".into(), x: raw.x + w, y: top, w: (next.x - raw.x - w).max(0.), h, line: number });
            }
        }
    }
    PageText { chars }
}

fn median(values: &[f32]) -> Option<f32> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    Some(sorted[sorted.len() / 2])
}

impl PageText {
    /// Where a point of the page falls in the text: the index of the
    /// character it is before (0..=len), on the nearest line.
    pub fn hit(&self, x: f32, y: f32) -> usize {
        let Some(nearest) = self
            .chars
            .iter()
            .min_by(|a, b| distance_to_line(a, y).total_cmp(&distance_to_line(b, y)))
            .map(|c| c.line)
        else {
            return 0;
        };
        let mut last = 0;
        for (ix, c) in self.chars.iter().enumerate().filter(|(_, c)| c.line == nearest) {
            if x < c.x + c.w / 2. {
                return ix;
            }
            last = ix + 1;
        }
        last
    }

    /// The text of characters `range`, lines joined by newlines.
    pub fn text(&self, range: std::ops::Range<usize>) -> String {
        let mut out = String::new();
        let mut line = None;
        for c in self.chars.get(range).into_iter().flatten() {
            if line.is_some_and(|l| l != c.line) {
                out.push('\n');
            }
            line = Some(c.line);
            out.push_str(&c.text);
        }
        out
    }

    /// The boxes to highlight for `range`: one per line.
    pub fn boxes(&self, range: std::ops::Range<usize>) -> Vec<(f32, f32, f32, f32)> {
        let mut boxes: Vec<(usize, f32, f32, f32, f32)> = Vec::new();
        for c in self.chars.get(range).into_iter().flatten() {
            match boxes.last_mut() {
                Some(b) if b.0 == c.line => {
                    let right = (b.1 + b.3).max(c.x + c.w);
                    b.1 = b.1.min(c.x);
                    b.3 = right - b.1;
                    b.2 = b.2.min(c.y);
                    b.4 = b.4.max(c.h);
                }
                _ => boxes.push((c.line, c.x, c.y, c.w, c.h)),
            }
        }
        boxes.into_iter().map(|(_, x, y, w, h)| (x, y, w, h)).collect()
    }
}

fn distance_to_line(c: &Char, y: f32) -> f32 {
    if y < c.y {
        c.y - y
    } else if y > c.y + c.h {
        y - c.y - c.h
    } else {
        0.
    }
}

#[cfg(test)]
mod tests {
    use super::{Raw, layout};

    fn raw(text: &str, x: f32, baseline: f32) -> Raw {
        Raw { text: text.into(), x, baseline, size: 10., advance: None }
    }

    #[test]
    fn advances_tell_wide_letters_from_word_gaps() {
        // "mi ne": a wide m right against i, then a word gap before n.
        let glyph = |text: &str, x: f32, advance: f32| Raw { text: text.into(), x, baseline: 10., size: 10., advance: Some(advance) };
        let page = layout(vec![glyph("m", 0., 8.), glyph("i", 8., 2.), glyph("n", 13., 5.), glyph("e", 18., 5.)]);
        assert_eq!(page.text(0..page.chars.len()), "mi ne");
    }

    #[test]
    fn lines_come_top_to_bottom_and_gaps_become_spaces() {
        // "ab cd" on one line (a wide gap, no space glyph), "ef" below.
        let page = layout(vec![raw("e", 0., 30.), raw("c", 20., 10.), raw("a", 0., 10.), raw("b", 5., 10.), raw("d", 25., 10.), raw("f", 5., 30.)]);
        assert_eq!(page.text(0..page.chars.len()), "ab cd\nef");
    }

    #[test]
    fn a_point_finds_its_place_and_ranges_give_text_and_boxes() {
        let page = layout(vec![raw("a", 0., 10.), raw("b", 5., 10.), raw("c", 10., 10.), raw("x", 0., 30.)]);
        assert_eq!(page.hit(-5., 8.), 0);
        assert_eq!(page.hit(6., 8.), 1, "before b's middle");
        assert_eq!(page.hit(100., 8.), 3, "past the line's end");
        assert_eq!(page.hit(1., 26.), 3, "the second line");
        assert_eq!(page.text(1..4), "bc\nx");
        assert_eq!(page.boxes(0..4).len(), 2, "one box per line");
    }
}
