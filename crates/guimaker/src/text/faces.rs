//! Emphasis inside one text run: which face each character is drawn with.
//!
//! The GUI pass binds one glyph atlas, so a run cannot switch fonts. The UI
//! font instead carries its bold, italic and mono letters at private-use code
//! points (`assets/fonts/build_ui_font.py` writes them). [`TextFace::map`]
//! turns a character into its code point in a face; the shaper and the painter
//! both use it, so what is measured is what is drawn. A font without those
//! letters falls back to the regular ones.

/// The face of a span of text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextFace {
    /// The run's own face.
    #[default]
    Regular,
    /// Bold.
    Bold,
    /// Italic.
    Italic,
    /// Monospace.
    Mono,
}

/// A span's end (exclusive byte offset) and its face.
pub type FaceSpan = (usize, TextFace);

/// Punctuation outside Latin-1 that every face carries.
const PUNCTUATION: [char; 21] = [
    '\u{2013}', '\u{2014}', '\u{2015}', '\u{2017}', '\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}',
    '\u{201C}', '\u{201D}', '\u{201E}', '\u{2020}', '\u{2021}', '\u{2022}', '\u{2025}', '\u{2026}',
    '\u{2030}', '\u{2032}', '\u{2033}', '\u{2039}', '\u{203A}',
];

/// The space of the mono face: as wide as its letters, and a place to wrap.
pub const MONO_SPACE: char = '\u{E420}';

impl TextFace {
    /// Every face that has its own letters.
    pub const EMPHASIS: [Self; 3] = [Self::Bold, Self::Italic, Self::Mono];

    /// The face for a combination of marks. Code wins over bold and bold over
    /// italic: there is one face per mark, not one per combination.
    #[must_use]
    pub const fn from_marks(strong: bool, italic: bool, mono: bool) -> Self {
        if mono {
            Self::Mono
        } else if strong {
            Self::Bold
        } else if italic {
            Self::Italic
        } else {
            Self::Regular
        }
    }

    const fn base(self) -> Option<u32> {
        match self {
            Self::Regular => None,
            Self::Bold => Some(0xE000),
            Self::Italic => Some(0xE200),
            Self::Mono => Some(0xE400),
        }
    }

    /// The code point of `ch` in this face; `ch` itself when it has none.
    #[must_use]
    pub fn map(self, ch: char) -> char {
        let Some(base) = self.base() else {
            return ch;
        };
        let offset = match ch {
            ' ' if matches!(self, Self::Mono) => ch as u32,
            '!'..='~' | '\u{A1}'..='\u{FF}' => ch as u32,
            _ if PUNCTUATION.contains(&ch) => ch as u32 - 0x2000 + 0xF0,
            _ => return ch,
        };
        char::from_u32(base + offset).unwrap_or(ch)
    }

    /// Every code point of the emphasis faces, to bake them in one go.
    pub fn charset() -> impl Iterator<Item = char> {
        Self::EMPHASIS
            .into_iter()
            .flat_map(|face| {
                ('!'..='~')
                    .chain('\u{A1}'..='\u{FF}')
                    .chain(PUNCTUATION)
                    .map(move |ch| face.map(ch))
            })
            .chain([MONO_SPACE])
    }

    /// The face at a byte offset.
    #[must_use]
    pub fn at(spans: &[FaceSpan], byte: usize) -> Self {
        let index = spans.partition_point(|(end, _)| *end <= byte);
        spans.get(index).map_or(Self::Regular, |(_, face)| *face)
    }
}
