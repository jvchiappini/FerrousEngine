//! Real text layout over `ferrous_font`.
//!
//! [`FerrousTextSystem`] implements [`guimaker::text::TextSystem`] with the
//! CPU-only `ferrous_font` layout tables: real advances, `kern` and `GPOS` pair
//! kerning, letter tracking and line wrapping. It never creates a GPU atlas, so
//! measurement works in headless tests and in a windowless gallery.
//!
//! # Faces and fallback
//!
//! A font face is selected by `(FontFamily, FontWeight)`. A [`GlyphSource`]
//! supplies the bytes for a face; [`BundledGlyphs`] returns the engine's
//! `Roboto-Regular` for every request, so a host that does not register Inter
//! still gets deterministic metrics. Register your own source with
//! [`FerrousTextSystem::with_source`] to supply the real D-0002 faces.
//!
//! A face is a starting point, not a guarantee: CJK, Arabic, symbols and emoji
//! are not in a Latin face. Shaping resolves a face **per character**:
//!
//! 1. the primary face for the run's family and weight;
//! 2. each family in [`FerrousTextSystem::set_fallback_chain`], in order;
//! 3. the operating system's fonts, as a last resort, loaded lazily by
//!    `ferrous_font::system` the first time a character needs one.
//!
//! A line is split into runs wherever the resolved face changes; each run is
//! laid out with its own metrics and the pen advances by the run's width.
//! Kerning is applied inside a run, never across a face boundary. Nothing here
//! runs until a character the primary face lacks appears, so cold start never
//! opens a fallback font.

use std::collections::HashMap;
use std::ops::Range;

use ferrous_font::layout::{layout_block, TextAlign, TextStyle as FontTextStyle};
use ferrous_font::{charset, system, GlyphLayout, LayoutData};
use guimaker::text::{
    Ellipsis, FaceSpan, Glyph, Line, TextFace, TextShape, TextStyle as UiTextStyle, TextSystem,
    MONO_SPACE,
};
use guimaker::theme::{FontFamily, FontWeight};

/// The font embedded in the engine repository, used when no source provides a
/// face: Roboto Regular plus its bold, italic and mono letters. A host passes
/// the same bytes to the engine, so text is painted with what was measured.
pub const UI_FONT: &[u8] = include_bytes!("../../../assets/fonts/Roboto-UI.ttf");
const BUNDLED_BYTES: &[u8] = UI_FONT;

/// Advance used for a character no face has a glyph for, in em units.
///
/// It matches the core's `MetricsTextSystem` fallback so a missing glyph is
/// visible in layout rather than silently ignored.
const MISSING_ADVANCE_EM: f32 = 0.5;

/// Supplies the font bytes for a `GUIMaker` text face.
///
/// Implement this to hand [`FerrousTextSystem`] the real Inter and `JetBrains`
/// Mono files (per weight). Returning `None` lets the system try its bundled
/// fallback.
pub trait GlyphSource {
    /// The TTF/OTF bytes for `family` at `weight`, if available.
    fn bytes(&self, family: FontFamily, weight: FontWeight) -> Option<&[u8]>;
}

/// A [`GlyphSource`] that returns the bundled engine font for every face.
///
/// The bundled file has a single weight, so `Medium`, `SemiBold` and `Bold`
/// measure with the regular outlines until a host installs a richer source.
#[derive(Clone, Copy, Debug, Default)]
pub struct BundledGlyphs;

impl GlyphSource for BundledGlyphs {
    fn bytes(&self, _family: FontFamily, _weight: FontWeight) -> Option<&[u8]> {
        Some(BUNDLED_BYTES)
    }
}

/// The `ferrous_font`-backed [`TextSystem`] for the `FerrousEngine` backend.
///
/// The system is deterministic: the same text, style and width always produce
/// the same lines, advances and width. It is GPU-free and safe to keep for the
/// life of a UI.
pub struct FerrousTextSystem {
    source: Box<dyn GlyphSource>,
    faces: HashMap<(u8, u16), LayoutData>,
    /// The same faces with their emphasis letters, built on first use.
    styled: HashMap<(u8, u16), LayoutData>,
    fallback: Vec<FontFamily>,
    extras: Vec<LayoutData>,
    lazy_loads: usize,
}

impl Default for FerrousTextSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl FerrousTextSystem {
    /// Builds a text system over the bundled engine font.
    #[must_use]
    pub fn new() -> Self {
        Self::with_source(Box::new(BundledGlyphs))
    }

    /// Builds a text system over an application-provided face source.
    #[must_use]
    pub fn with_source(source: Box<dyn GlyphSource>) -> Self {
        Self {
            source,
            faces: HashMap::new(),
            styled: HashMap::new(),
            fallback: Vec::new(),
            extras: Vec::new(),
            lazy_loads: 0,
        }
    }

    /// Sets the family chain tried after the primary face (theme tokens).
    pub fn set_fallback_chain(&mut self, families: Vec<FontFamily>) {
        if self.fallback != families {
            self.fallback = families;
            self.extras.clear();
        }
    }

    /// The chain tried after the primary face.
    #[must_use]
    pub fn fallback_chain(&self) -> &[FontFamily] {
        &self.fallback
    }

    /// The number of face tables built so far (diagnostics and tests).
    #[must_use]
    pub fn face_count(&self) -> usize {
        self.faces.len() + self.extras.len()
    }

    /// Whether any loaded face has a real outline for `ch`.
    #[must_use]
    pub fn covers(&self, ch: char) -> bool {
        self.faces.values().any(|face| face.supports(ch))
            || self.extras.iter().any(|face| face.supports(ch))
    }

    /// How many faces were loaded lazily from the fallback chain or the OS.
    ///
    /// A UI whose text the primary face covers keeps this at 0, which is the
    /// "no fallback font is opened at startup" contract.
    #[must_use]
    pub fn lazy_loads(&self) -> usize {
        self.lazy_loads
    }

    fn key(family: FontFamily, weight: FontWeight) -> (u8, u16) {
        (family_byte(family), weight.value())
    }

    /// Builds the face on first use. Returns `false` when the source and the
    /// bundled font both fail to parse.
    fn ensure_face(&mut self, family: FontFamily, weight: FontWeight) -> bool {
        let key = Self::key(family, weight);
        if self.faces.contains_key(&key) {
            return true;
        }
        let bytes = self
            .source
            .bytes(family, weight)
            .or_else(|| self.source.bytes(FontFamily::Sans, FontWeight::Regular))
            .unwrap_or(BUNDLED_BYTES);
        match LayoutData::from_bytes(bytes, charset::latin_western()) {
            Ok(data) => {
                self.faces.insert(key, data);
                true
            }
            Err(_) => false,
        }
    }

    /// Loads faces for characters the primary does not cover.
    ///
    /// The theme chain is tried first, then the OS. Each loaded face is kept
    /// for the life of the system; `lazy_loads` counts them.
    fn load_fallbacks(&mut self, missing: &[char]) {
        let mut missing: Vec<char> = missing.to_vec();
        missing.sort_unstable();
        missing.dedup();
        let mut seen: Vec<FontFamily> = Vec::new();
        for family in self.fallback.clone() {
            if seen.contains(&family) {
                continue;
            }
            seen.push(family);
            let Some(bytes) = self.source.bytes(family, FontWeight::Regular) else {
                continue;
            };
            let Ok(data) = LayoutData::from_bytes(
                bytes,
                charset::latin_western()
                    .into_iter()
                    .chain(missing.iter().copied()),
            ) else {
                continue;
            };
            if missing.iter().any(|ch| data.supports(*ch)) {
                self.extras.push(data);
                self.lazy_loads += 1;
            }
            missing.retain(|ch| {
                !self
                    .extras
                    .last()
                    .is_some_and(|face: &LayoutData| face.supports(*ch))
            });
            if missing.is_empty() {
                return;
            }
        }
        for (bytes, covered) in system::find_for(&missing) {
            let Ok(data) =
                LayoutData::from_bytes(&bytes, charset::latin_western().into_iter().chain(covered))
            else {
                continue;
            };
            self.extras.push(data);
            self.lazy_loads += 1;
            missing.retain(|ch| {
                !self
                    .extras
                    .last()
                    .is_some_and(|face: &LayoutData| face.supports(*ch))
            });
            if missing.is_empty() {
                break;
            }
        }
    }

    /// Ensures the primary face exists and every character has a face.
    fn prepare(&mut self, text: &str, style: UiTextStyle) -> Option<(u8, u16)> {
        let weight = weight_enum(style.weight);
        if !self.ensure_face(style.family, weight) {
            return None;
        }
        let key = Self::key(style.family, weight);
        let primary = &self.faces[&key];
        let mut missing: Vec<char> = Vec::new();
        for ch in text.chars() {
            if ch.is_whitespace() {
                continue;
            }
            if !primary.supports(ch)
                && !self.extras.iter().any(|face| face.supports(ch))
                && !missing.contains(&ch)
            {
                missing.push(ch);
            }
        }
        if !missing.is_empty() {
            self.load_fallbacks(&missing);
        }
        Some(key)
    }

    /// Builds the face with its emphasis letters on first use.
    fn ensure_styled(&mut self, family: FontFamily, weight: FontWeight) -> bool {
        let key = Self::key(family, weight);
        if self.styled.contains_key(&key) {
            return true;
        }
        let bytes = self.source.bytes(family, weight).unwrap_or(BUNDLED_BYTES);
        let chars = charset::latin_western()
            .into_iter()
            .chain(TextFace::charset());
        let Ok(data) = LayoutData::from_bytes(bytes, chars) else {
            return false;
        };
        self.styled.insert(key, data);
        true
    }

    /// The primary face plus the lazily loaded extras, primary first.
    fn all_faces(&self, key: (u8, u16)) -> Vec<&LayoutData> {
        let mut faces = Vec::with_capacity(1 + self.extras.len());
        faces.push(&self.faces[&key]);
        faces.extend(self.extras.iter());
        faces
    }
}

impl TextSystem for FerrousTextSystem {
    fn shape(&mut self, text: &str, style: UiTextStyle, max_width: Option<f32>) -> TextShape {
        let Some(key) = self.prepare(text, style) else {
            return guimaker::text::MetricsTextSystem::new().shape(text, style, max_width);
        };
        let faces = self.all_faces(key);
        shape_wrapped(&faces, text, style, max_width)
    }

    fn shape_clamped(
        &mut self,
        text: &str,
        style: UiTextStyle,
        max_width: Option<f32>,
        max_lines: Option<u16>,
        ellipsis: Ellipsis,
    ) -> TextShape {
        let Some(key) = self.prepare(text, style) else {
            return guimaker::text::MetricsTextSystem::new()
                .shape_clamped(text, style, max_width, max_lines, ellipsis);
        };
        let faces = self.all_faces(key);
        let mut shape = shape_wrapped(&faces, text, style, max_width);
        clamp_shape(
            &faces, &mut shape, style, max_width, max_lines, ellipsis, text,
        );
        shape
    }

    fn shape_faces(
        &mut self,
        text: &str,
        spans: &[FaceSpan],
        style: UiTextStyle,
        max_width: Option<f32>,
        max_lines: Option<u16>,
        ellipsis: Ellipsis,
    ) -> TextShape {
        let key = (!spans.is_empty())
            .then(|| self.prepare(text, style))
            .flatten()
            .filter(|_| self.ensure_styled(style.family, weight_enum(style.weight)));
        let Some(key) = key else {
            return self.shape_clamped(text, style, max_width, max_lines, ellipsis);
        };
        let mut faces = vec![&self.styled[&key]];
        faces.extend(self.extras.iter());
        let mapped = MappedText::new(text, spans, faces[0]);
        let mut shape = shape_wrapped(&faces, &mapped.text, style, max_width);
        clamp_shape(
            &faces,
            &mut shape,
            style,
            max_width,
            max_lines,
            ellipsis,
            &mapped.text,
        );
        mapped.restore(&mut shape);
        shape
    }
}

/// A text with its emphasised letters replaced by their code points in the
/// face, and the way back to the original bytes.
struct MappedText {
    text: String,
    /// `(mapped byte, original byte, original character)`, in order.
    starts: Vec<(usize, usize, char)>,
    len: usize,
}

impl MappedText {
    fn new(text: &str, spans: &[FaceSpan], font: &LayoutData) -> Self {
        let mut mapped = String::with_capacity(text.len());
        let mut starts = Vec::with_capacity(text.len());
        for (byte, ch) in text.char_indices() {
            let letter = TextFace::at(spans, byte).map(ch);
            starts.push((mapped.len(), byte, ch));
            mapped.push(if font.supports(letter) { letter } else { ch });
        }
        Self {
            text: mapped,
            starts,
            len: text.len(),
        }
    }

    fn original(&self, byte: usize) -> usize {
        let index = self.starts.partition_point(|(mapped, ..)| *mapped < byte);
        self.starts
            .get(index)
            .map_or(self.len, |(_, original, _)| *original)
    }

    fn restore(&self, shape: &mut TextShape) {
        for glyph in &mut shape.glyphs {
            // The appended ellipsis covers no text and keeps its character.
            if glyph.byte_start < glyph.byte_end {
                let index = self
                    .starts
                    .partition_point(|(mapped, ..)| *mapped < glyph.byte_start);
                if let Some((.., ch)) = self.starts.get(index) {
                    glyph.ch = *ch;
                }
            }
            glyph.byte_start = self.original(glyph.byte_start);
            glyph.byte_end = self.original(glyph.byte_end);
        }
        for line in &mut shape.lines {
            line.start = self.original(line.start);
            line.end = self.original(line.end);
        }
    }
}

fn family_byte(family: FontFamily) -> u8 {
    match family {
        FontFamily::Sans => 0,
        FontFamily::Mono => 1,
    }
}

/// Converts a line count to `f32`.
///
/// A shaped run has at most one line per input byte, and UI strings are far
/// shorter than `2^24` bytes, so the conversion is exact for every real input.
#[allow(clippy::cast_precision_loss)]
fn count_f32(count: usize) -> f32 {
    count as f32
}

/// Maps a numeric weight to the nearest token weight.
fn weight_enum(weight: u16) -> FontWeight {
    match weight {
        0..=450 => FontWeight::Regular,
        451..=550 => FontWeight::Medium,
        551..=650 => FontWeight::SemiBold,
        _ => FontWeight::Bold,
    }
}

/// The face index that covers `ch`, or 0 for whitespace/uncovered characters.
fn char_face(faces: &[&LayoutData], ch: char) -> usize {
    if ch.is_whitespace() {
        return 0;
    }
    faces.iter().position(|face| face.supports(ch)).unwrap_or(0)
}

/// Splits `text` into runs of the same resolved face.
fn resolve_runs(faces: &[&LayoutData], text: &str) -> Vec<(usize, Range<usize>)> {
    let mut runs: Vec<(usize, Range<usize>)> = Vec::new();
    for (start, ch) in text.char_indices() {
        let end = start + ch.len_utf8();
        let face = char_face(faces, ch);
        match runs.last_mut() {
            Some((last, range)) if *last == face => range.end = end,
            _ => runs.push((face, start..end)),
        }
    }
    runs
}

/// The glyph index and advance of `ch` in `face`, with kerning from `previous`
/// when it is in the same face.
fn advance(
    faces: &[&LayoutData],
    face_index: usize,
    previous: Option<(usize, u16)>,
    ch: char,
    style: UiTextStyle,
) -> (u16, f32) {
    let layout = faces[face_index].layout_font();
    let glyph = layout.glyph_indices.get(&ch).copied().unwrap_or(0);
    let mut width = layout
        .metrics
        .get(&ch)
        .map_or(MISSING_ADVANCE_EM, |metric| metric.advance);
    if let Some((previous_face, left)) = previous {
        if previous_face == face_index {
            let kerning = layout
                .gpos
                .pair(left, glyph)
                .or_else(|| layout.kerning.get(&(left, glyph)).copied())
                .unwrap_or(0.0);
            width += kerning + style.tracking;
        } else {
            width += style.tracking;
        }
    }
    (glyph, width * style.size)
}

/// Width of `text` at `style`, including `kern`/`GPOS` and tracking, in logical
/// pixels.
///
/// Tracking is inserted between characters, never after the last one, matching
/// `ferrous_font::layout::layout_block`.
fn line_width(faces: &[&LayoutData], text: &str, style: UiTextStyle) -> f32 {
    let mut width = 0.0;
    let mut previous: Option<(usize, u16)> = None;
    for ch in text.chars() {
        let face = char_face(faces, ch);
        let (glyph, add) = advance(faces, face, previous, ch, style);
        width += add;
        previous = Some((face, glyph));
    }
    width
}

/// Wraps one paragraph (no newlines) and returns its `(start, end)` byte ranges.
fn wrap_paragraph(
    faces: &[&LayoutData],
    text: &str,
    style: UiTextStyle,
    limit: Option<f32>,
) -> Vec<(usize, usize)> {
    if text.is_empty() {
        return vec![(0, 0)];
    }
    let Some(limit) = limit else {
        return vec![(0, text.len())];
    };
    let mut lines = Vec::new();
    let mut start = 0usize;
    while start < text.len() {
        let mut cursor = start;
        let mut end = start;
        let mut last_space_end = None;
        let mut width = 0.0f32;
        let mut previous: Option<(usize, u16)> = None;
        let mut first = true;
        let mut overflowed = false;
        while cursor < text.len() {
            let ch = text[cursor..].chars().next().expect("char boundary");
            let next = cursor + ch.len_utf8();
            let face = char_face(faces, ch);
            let (glyph, add) = advance(faces, face, previous, ch, style);
            if width + add > limit + 0.01 && !first {
                overflowed = true;
                break;
            }
            width += add;
            first = false;
            previous = Some((face, glyph));
            end = next;
            if ch == ' ' || ch == MONO_SPACE {
                last_space_end = Some(next);
            }
            cursor = next;
        }
        if overflowed {
            if let Some(space_end) = last_space_end {
                if space_end > start {
                    end = space_end;
                }
            }
        }
        if end <= start {
            let ch = text[start..].chars().next().expect("char boundary");
            end = start + ch.len_utf8();
        }
        lines.push((start, end));
        start = end;
    }
    lines
}

/// Shapes a whole run: wraps each newline-separated paragraph and lays every
/// resulting line out run by run with `ferrous_font`.
fn shape_wrapped(
    faces: &[&LayoutData],
    text: &str,
    style: UiTextStyle,
    max_width: Option<f32>,
) -> TextShape {
    if text.is_empty() {
        return TextShape::empty(style);
    }
    let font_style = FontTextStyle {
        size_px: style.size,
        align: TextAlign::Left,
        tracking: style.tracking,
        line_height: 1.0,
    };
    let limit = max_width.filter(|width| width.is_finite() && *width > 0.0);
    let mut shape = TextShape::default();
    let mut scratch: Vec<GlyphLayout> = Vec::new();
    let mut line_index = 0usize;
    let mut base = 0usize;
    for paragraph in text.split('\n') {
        for (start, end) in wrap_paragraph(faces, paragraph, style, limit) {
            let line_text = &paragraph[start..end];
            let glyph_start = shape.glyphs.len();
            let mut pen = 0.0f32;
            for (face, range) in resolve_runs(faces, line_text) {
                let run = &line_text[range.clone()];
                if run.is_empty() {
                    continue;
                }
                let metrics =
                    layout_block(faces[face].layout_font(), run, font_style, &mut scratch);
                for glyph in &scratch {
                    shape.glyphs.push(Glyph {
                        ch: glyph.ch,
                        x: pen + glyph.x,
                        advance: glyph.advance,
                        byte_start: base + start + range.start + glyph.byte_range.start,
                        byte_end: base + start + range.start + glyph.byte_range.end,
                    });
                }
                pen += metrics.width;
            }
            shape.lines.push(Line {
                start: base + start,
                end: base + end,
                width: pen,
                baseline: style.line_baseline(line_index),
                glyph_start,
                glyph_end: shape.glyphs.len(),
            });
            line_index += 1;
        }
        base += paragraph.len() + 1;
    }
    shape.width = shape
        .lines
        .iter()
        .map(|line| line.width)
        .fold(0.0_f32, f32::max);
    shape.height = count_f32(shape.lines.len()) * style.line_height;
    shape
}

/// Applies a line clamp and ellipsis to an already shaped run.
///
/// `Ellipsis::Middle` degrades to `End`: the display list does not carry the
/// shortened string, so a middle marker could not be drawn by the adapter
/// without new core data. The shaped width is still clamped so layout is
/// correct.
fn clamp_shape(
    faces: &[&LayoutData],
    shape: &mut TextShape,
    style: UiTextStyle,
    max_width: Option<f32>,
    max_lines: Option<u16>,
    ellipsis: Ellipsis,
    text: &str,
) {
    let limit = max_lines.map_or(usize::MAX, |lines| usize::from(lines.max(1)));
    if shape.lines.len() > limit {
        shape.truncated = true;
        shape.lines.truncate(limit);
        let last_glyph = shape.lines.last().map_or(0, |line| line.glyph_end);
        shape.glyphs.truncate(last_glyph);
        if ellipsis != Ellipsis::None {
            append_ellipsis(faces, shape, style, max_width, text);
        }
        shape.height = count_f32(shape.lines.len()) * style.line_height;
        shape.width = shape
            .lines
            .iter()
            .map(|line| line.width)
            .fold(0.0_f32, f32::max);
    } else if ellipsis != Ellipsis::None && max_width.is_some_and(|width| width > 0.0) {
        shape.truncated = shape.width > max_width.unwrap_or(f32::INFINITY) + 0.01;
    }
}

/// Shortens the last line until the end ellipsis fits, then appends it to the
/// shape's glyph list.
fn append_ellipsis(
    faces: &[&LayoutData],
    shape: &mut TextShape,
    style: UiTextStyle,
    max_width: Option<f32>,
    text: &str,
) {
    let ellipsis = '\u{2026}';
    let ellipsis_width = line_width(faces, "\u{2026}", style);
    let Some(line) = shape.lines.last_mut() else {
        return;
    };
    let width_limit = max_width.filter(|width| width.is_finite() && *width > 0.0);
    let mut kept_end = line.end;
    loop {
        let too_wide = width_limit.is_some_and(|limit| {
            let kept = text
                .get(line.start.min(text.len())..kept_end.min(text.len()))
                .unwrap_or("");
            line_width(faces, kept, style) + ellipsis_width > limit + 0.01
        });
        if !too_wide || shape.glyphs.len() <= line.glyph_start {
            break;
        }
        let removed = shape.glyphs.pop().expect("checked non-empty");
        kept_end = removed.byte_start;
    }
    // The ellipsis follows the last visible character: "Open …" reads as a
    // gap, "Open…" as a cut word.
    let start = line.start.min(text.len());
    let trimmed = text
        .get(start..kept_end.min(text.len()))
        .map_or(kept_end, |kept| start + kept.trim_end().len());
    while shape.glyphs.len() > line.glyph_start
        && shape
            .glyphs
            .last()
            .is_some_and(|glyph| glyph.byte_start >= trimmed)
    {
        shape.glyphs.pop();
    }
    kept_end = kept_end.min(trimmed);
    let kept = text
        .get(line.start.min(text.len())..kept_end.min(text.len()))
        .unwrap_or("");
    line.end = kept_end;
    line.glyph_end = shape.glyphs.len();
    line.width = line_width(faces, kept, style) + ellipsis_width;
    shape.glyphs.push(Glyph {
        ch: ellipsis,
        x: line.width - ellipsis_width,
        advance: ellipsis_width,
        byte_start: line.end,
        byte_end: line.end,
    });
    line.glyph_end = shape.glyphs.len();
}

#[cfg(test)]
mod tests {
    use super::{count_f32, FerrousTextSystem, GlyphSource};
    use guimaker::text::{Ellipsis, TextFace, TextStyle, TextSystem};
    use guimaker::theme::{FontFamily, FontWeight};

    fn style(size: f32) -> TextStyle {
        TextStyle {
            size,
            weight: FontWeight::Regular.value(),
            line_height: size * 1.4,
            tracking: 0.0,
            family: FontFamily::Sans,
            tabular: false,
        }
    }

    #[test]
    fn shapes_with_real_advances_and_kerning() {
        let mut system = FerrousTextSystem::new();
        let shape = system.shape("AV", style(14.0), None);
        assert_eq!(shape.lines.len(), 1);
        assert_eq!(shape.glyphs.len(), 2);
        let separate =
            system.shape("A", style(14.0), None).width + system.shape("V", style(14.0), None).width;
        assert!(
            shape.width < separate,
            "kerned AV ({}) should be narrower than A + V ({})",
            shape.width,
            separate
        );
        assert_eq!(system.face_count(), 1);
        assert_eq!(system.lazy_loads(), 0, "ASCII opens no fallback face");
    }

    /// Every face span is measured with its own letters, and the result speaks
    /// about the original text: selection and carets work on it unchanged.
    #[test]
    fn measures_each_span_with_its_face() {
        let mut system = FerrousTextSystem::new();
        let text = "muro ancho i\u{f1}i i\u{f1}i fin";
        let bold = text.find("ancho").expect("bold");
        let mono = text.find("i\u{f1}i").expect("mono");
        let spans = [
            (bold, TextFace::Regular),
            (bold + 5, TextFace::Bold),
            (mono, TextFace::Regular),
            (mono + 4, TextFace::Mono),
            (text.len(), TextFace::Regular),
        ];
        let plain = system.shape(text, style(14.0), None);
        let shape = system.shape_faces(text, &spans, style(14.0), None, None, Ellipsis::None);
        let letters = |shape: &guimaker::text::TextShape| -> String {
            let glyphs = shape.glyphs.iter();
            glyphs
                .map(|glyph| format!("{}{}-{} ", glyph.ch, glyph.byte_start, glyph.byte_end))
                .collect()
        };
        assert_eq!(letters(&shape), letters(&plain));
        assert_eq!((shape.lines[0].start, shape.lines[0].end), (0, text.len()));
        // Mono letters share one advance; the plain ones after them do not.
        let advances: Vec<f32> = shape.glyphs.iter().map(|glyph| glyph.advance).collect();
        let first = text[..mono].chars().count();
        assert!((advances[first] - advances[first + 1]).abs() < 1e-3);
        assert!((advances[first + 4] - advances[first + 5]).abs() > 1.0);
        assert!(shape.width > plain.width + 5.0);
        // Wrapping keeps every line inside the width and loses no text.
        let wrapped =
            system.shape_faces(text, &spans, style(14.0), Some(60.0), None, Ellipsis::None);
        assert!(wrapped.lines.len() > 1);
        assert!(wrapped.lines.iter().all(|line| line.width <= 60.1));
        let joined: String = wrapped
            .lines
            .iter()
            .map(|line| &text[line.start..line.end])
            .collect();
        assert_eq!(joined, text);
    }

    #[test]
    fn a_font_without_emphasis_letters_measures_as_regular() {
        struct Plain;
        impl GlyphSource for Plain {
            fn bytes(&self, _family: FontFamily, _weight: FontWeight) -> Option<&[u8]> {
                Some(include_bytes!("../../../assets/fonts/Roboto-Regular.ttf"))
            }
        }
        let mut system = FerrousTextSystem::with_source(Box::new(Plain));
        let spans = [(4, TextFace::Bold)];
        let bold = system.shape_faces("muro", &spans, style(14.0), None, None, Ellipsis::None);
        assert_eq!(bold, system.shape("muro", style(14.0), None));
    }

    #[test]
    fn the_ui_font_has_every_emphasis_letter() {
        let data = ferrous_font::LayoutData::from_bytes(super::UI_FONT, TextFace::charset());
        let data = data.expect("font");
        let missing: Vec<char> = TextFace::charset()
            .filter(|ch| !data.supports(*ch))
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn wraps_words_at_a_width() {
        let mut system = FerrousTextSystem::new();
        let shape = system.shape("The quick brown fox", style(14.0), Some(60.0));
        assert!(shape.lines.len() > 1, "{shape:?}");
        assert!(shape.lines.iter().all(|line| line.width <= 60.1));
        assert!(shape.width <= 60.1);
        assert!((shape.height - count_f32(shape.lines.len()) * 19.6).abs() < 1e-4);
    }

    #[test]
    fn clamps_with_an_end_marker() {
        let mut system = FerrousTextSystem::new();
        let shape = system.shape_clamped(
            "one two three four five six",
            style(14.0),
            Some(60.0),
            Some(2),
            Ellipsis::End,
        );
        assert_eq!(shape.lines.len(), 2);
        assert!(shape.truncated);
        assert_eq!(shape.glyphs.last().map(|glyph| glyph.ch), Some('\u{2026}'));
    }

    /// A cut that lands after a space puts the ellipsis right after the word.
    #[test]
    fn the_end_ellipsis_follows_the_last_visible_character() {
        let mut system = FerrousTextSystem::new();
        let full = system.shape("Open externally", style(14.0), None).width;
        let word = system.shape("Open ", style(14.0), None).width;
        let dots = system.shape("\u{2026}", style(14.0), None).width;
        // Room for "Open " and the ellipsis, not for the next letter.
        let limit = (word + dots + 1.0).min(full - 1.0);
        let shape = system.shape_clamped(
            "Open externally",
            style(14.0),
            Some(limit),
            Some(1),
            Ellipsis::End,
        );
        assert!(shape.truncated);
        let line = &shape.lines[0];
        assert_eq!(&"Open externally"[line.start..line.end], "Open");
        let ellipsis = shape.glyphs.last().expect("glyphs");
        assert_eq!(ellipsis.ch, '\u{2026}');
        let open = system.shape("Open", style(14.0), None).width;
        assert!((ellipsis.x - open).abs() < 0.5, "{} vs {open}", ellipsis.x);
    }

    #[test]
    fn tracks_between_characters() {
        let mut system = FerrousTextSystem::new();
        let plain = system.shape("xxxx", style(14.0), None).width;
        let mut tracked = style(14.0);
        tracked.tracking = 0.1;
        let spaced = system.shape("xxxx", tracked, None).width;
        assert!(
            (spaced - (plain + 3.0 * 1.4)).abs() < 0.01,
            "{spaced} vs {plain}"
        );
    }

    #[test]
    fn falls_back_to_the_bundled_face_for_an_unknown_weight() {
        struct NoBold;
        impl GlyphSource for NoBold {
            fn bytes(&self, _family: FontFamily, weight: FontWeight) -> Option<&[u8]> {
                (weight == FontWeight::Regular).then_some(super::BUNDLED_BYTES)
            }
        }
        let mut system = FerrousTextSystem::with_source(Box::new(NoBold));
        let mut bold = style(14.0);
        bold.weight = FontWeight::Bold.value();
        let shape = system.shape("Hello", bold, None);
        assert_eq!(shape.lines.len(), 1);
        assert!(!shape.glyphs.is_empty());
    }

    #[test]
    fn arabic_has_no_bidi_reordering_and_no_joined_forms() {
        // G-0008: the logical string "?????" (ta, jeem, reh, beh, ta marbuta) is
        // drawn in logical order, left to right, with one isolated glyph per
        // character: no UAX #9 reordering and no GSUB init/medi/fina/isol.
        // This pins the gap; the day bidi and joining land, the drawn order is
        // the visual (reversed) order and there are fewer, joined glyphs.
        let mut system = FerrousTextSystem::new();
        let text = "\u{062A}\u{062C}\u{0631}\u{0628}\u{0629}";
        let shape = system.shape(text, style(16.0), None);
        assert_eq!(
            shape.glyphs.len(),
            text.chars().count(),
            "one glyph per character means no joined forms"
        );
        let shaped: String = shape.glyphs.iter().map(|glyph| glyph.ch).collect();
        assert_eq!(shaped, text, "the drawn order is the logical order");
        assert_ne!(
            shaped,
            text.chars().rev().collect::<String>(),
            "no visual (RTL) reordering yet"
        );
    }

    #[test]
    fn a_mixed_script_string_has_no_notdef() {
        // Intro (Latin) + film emoji + Japanese + Arabic + a check mark. The
        // primary Roboto face covers only the first word; the rest resolve
        // through the OS chain, one run per face.
        let mut system = FerrousTextSystem::new();
        let text =
            "Intro \u{1F3AC} \u{52D5}\u{753B} \u{0629}\u{0628}\u{0631}\u{062C}\u{062A} \u{2713}";
        let shape = system.shape(text, style(16.0), None);
        assert!(!shape.glyphs.is_empty());
        let uncovered: Vec<char> = text
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .filter(|ch| !system.covers(*ch))
            .collect();
        assert!(
            uncovered.is_empty(),
            "unresolved glyphs: {uncovered:?} (lazy loads: {})",
            system.lazy_loads()
        );
        assert!(
            system.lazy_loads() > 0,
            "the mixed string needs at least one fallback face"
        );
        assert!(
            shape.glyphs.len() >= text.chars().filter(|ch| *ch != ' ').count(),
            "{} glyphs for {} characters",
            shape.glyphs.len(),
            text.chars().count()
        );
        assert_eq!(shape.lines.len(), 1);
    }
}
