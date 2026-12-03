//! Adobe `.cube` 3-D LUT parsing and validation.
//!
//! The parser accepts the common `.cube` keywords (`TITLE`, `LUT_3D_SIZE`,
//! `DOMAIN_MIN`, `DOMAIN_MAX`), skips comments and blank lines, tolerates a
//! UTF-8 BOM and Windows line endings, and stores the table in the file's
//! native order: red changes fastest, then green, then blue
//! (`index = r + size * g + size * size * b`).
//!
//! The 3-D edge is restricted to `MIN_LUT_3D_SIZE..=MAX_LUT_3D_SIZE` (the spec
//! allows up to 256; the renderer caps at 64 to bound the texture).  Values are
//! not clamped: the specification allows outputs outside `0.0..=1.0`.
//!
//! The parser is pure `std`, so `crates/ferrous_renderer/tests/pure2d_finishing.rs`
//! includes this file directly with `#[path]` to test the real implementation
//! without depending on the optional `assets` feature.

/// Smallest accepted 3-D edge length.
pub const MIN_LUT_3D_SIZE: u32 = 2;

/// Largest accepted 3-D edge length.
pub const MAX_LUT_3D_SIZE: u32 = 64;

/// A parsed and validated 3-D LUT.
#[derive(Debug, Clone, PartialEq)]
pub struct Lut3d {
    size: u32,
    data: Vec<[f32; 3]>,
    domain_min: [f32; 3],
    domain_max: [f32; 3],
    title: Option<String>,
}

/// Errors returned by [`Lut3d::parse_cube`] and [`Lut3d::from_parts`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LutError {
    /// No `LUT_3D_SIZE` keyword was found before the table data.
    MissingSize,
    /// A one-dimensional `LUT_1D_SIZE` table was found; only 3-D is supported.
    Unsupported1D,
    /// The edge length is outside `MIN_LUT_3D_SIZE..=MAX_LUT_3D_SIZE`.
    InvalidSize {
        /// The rejected size.
        size: u32,
    },
    /// The number of table rows is not `size * size * size`.
    DataCount {
        /// Expected row count.
        expected: usize,
        /// Rows present.
        found: usize,
    },
    /// A table row was not exactly three numbers.
    MalformedDataLine {
        /// 1-based line number in the input.
        line: usize,
    },
    /// A table component was NaN or infinite.
    NonFiniteValue {
        /// Index of the offending row.
        index: usize,
    },
    /// A domain keyword was malformed, non-finite, or `max <= min`.
    InvalidDomain,
}

impl std::fmt::Display for LutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingSize => write!(f, "missing LUT_3D_SIZE"),
            Self::Unsupported1D => write!(f, "1-D cube tables are not supported"),
            Self::InvalidSize { size } => write!(
                f,
                "3-D LUT size must be {MIN_LUT_3D_SIZE}..={MAX_LUT_3D_SIZE}, got {size}"
            ),
            Self::DataCount { expected, found } => {
                write!(f, "expected {expected} LUT rows, got {found}")
            }
            Self::MalformedDataLine { line } => {
                write!(f, "line {line} is not three numbers")
            }
            Self::NonFiniteValue { index } => {
                write!(f, "LUT row {index} is not finite")
            }
            Self::InvalidDomain => {
                write!(f, "LUT domain must be finite with max > min")
            }
        }
    }
}

impl std::error::Error for LutError {}

impl Lut3d {
    /// Parses a `.cube` 3-D LUT.
    ///
    /// # Errors
    ///
    /// Returns a [`LutError`] for a missing size, a 1-D table, an out-of-range
    /// size, a wrong row count, a malformed row, a non-finite value or an
    /// invalid domain.  It never panics on malformed text.
    pub fn parse_cube(text: &str) -> Result<Self, LutError> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut size: Option<u32> = None;
        let mut domain_min = [0.0_f32; 3];
        let mut domain_max = [1.0_f32; 3];
        let mut domain_min_seen = false;
        let mut domain_max_seen = false;
        let mut title = None;
        let mut data: Vec<[f32; 3]> = Vec::new();
        let mut reading_data = false;

        for (line_index, raw_line) in text.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let tokens: Vec<&str> = line.split_whitespace().collect();
            if !reading_data {
                match tokens.first().copied() {
                    Some("TITLE") => {
                        title = Some(line["TITLE".len()..].trim().trim_matches('"').to_string());
                        continue;
                    }
                    Some("LUT_3D_SIZE") => {
                        let value = tokens
                            .get(1)
                            .and_then(|token| token.parse::<u32>().ok())
                            .ok_or(LutError::MissingSize)?;
                        size = Some(value);
                        continue;
                    }
                    Some("LUT_1D_SIZE") => return Err(LutError::Unsupported1D),
                    Some("DOMAIN_MIN") => {
                        domain_min = parse_triplet(&tokens, true).ok_or(LutError::InvalidDomain)?;
                        domain_min_seen = true;
                        continue;
                    }
                    Some("DOMAIN_MAX") => {
                        domain_max = parse_triplet(&tokens, true).ok_or(LutError::InvalidDomain)?;
                        domain_max_seen = true;
                        continue;
                    }
                    _ => {}
                }
                // A line that is exactly three numbers starts the table; a
                // line whose first token is numeric but is not a triplet is a
                // malformed row; any other line is an unknown keyword.
                if size.is_some() {
                    if let Some(row) = parse_triplet(&tokens, false) {
                        reading_data = true;
                        data.push(row);
                        continue;
                    }
                    if tokens
                        .first()
                        .is_some_and(|token| token.parse::<f32>().is_ok())
                    {
                        return Err(LutError::MalformedDataLine {
                            line: line_index + 1,
                        });
                    }
                }
                continue;
            }
            let row = parse_triplet(&tokens, false).ok_or(LutError::MalformedDataLine {
                line: line_index + 1,
            })?;
            data.push(row);
        }

        let size = size.ok_or(LutError::MissingSize)?;
        if domain_min_seen && domain_min.iter().any(|value| !value.is_finite()) {
            return Err(LutError::InvalidDomain);
        }
        if domain_max_seen && domain_max.iter().any(|value| !value.is_finite()) {
            return Err(LutError::InvalidDomain);
        }
        Self::from_parts(size, data, domain_min, domain_max, title)
    }

    /// Validates already-split LUT parts.
    ///
    /// # Errors
    ///
    /// Same validation as [`Lut3d::parse_cube`], without the text parsing.
    pub fn from_parts(
        size: u32,
        data: Vec<[f32; 3]>,
        domain_min: [f32; 3],
        domain_max: [f32; 3],
        title: Option<String>,
    ) -> Result<Self, LutError> {
        if !(MIN_LUT_3D_SIZE..=MAX_LUT_3D_SIZE).contains(&size) {
            return Err(LutError::InvalidSize { size });
        }
        let expected = (size as usize)
            .saturating_mul(size as usize)
            .saturating_mul(size as usize);
        if data.len() != expected {
            return Err(LutError::DataCount {
                expected,
                found: data.len(),
            });
        }
        if let Some(index) = data
            .iter()
            .position(|c| c.iter().any(|component| !component.is_finite()))
        {
            return Err(LutError::NonFiniteValue { index });
        }
        for channel in 0..3 {
            if !domain_min[channel].is_finite()
                || !domain_max[channel].is_finite()
                || domain_max[channel] <= domain_min[channel]
            {
                return Err(LutError::InvalidDomain);
            }
        }
        Ok(Self {
            size,
            data,
            domain_min,
            domain_max,
            title,
        })
    }

    /// The identity LUT on the `0..=1` domain.
    #[must_use]
    pub fn identity() -> Self {
        let mut data = Vec::with_capacity(8);
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    #[allow(clippy::cast_precision_loss)]
                    data.push([r as f32, g as f32, b as f32]);
                }
            }
        }
        Self {
            size: 2,
            data,
            domain_min: [0.0; 3],
            domain_max: [1.0; 3],
            title: None,
        }
    }

    /// The edge length.
    #[must_use]
    pub const fn size(&self) -> u32 {
        self.size
    }

    /// The table rows, red fastest.
    #[must_use]
    pub fn data(&self) -> &[[f32; 3]] {
        &self.data
    }

    /// The lower input-domain bound.
    #[must_use]
    pub const fn domain_min(&self) -> [f32; 3] {
        self.domain_min
    }

    /// The upper input-domain bound.
    #[must_use]
    pub const fn domain_max(&self) -> [f32; 3] {
        self.domain_max
    }

    /// The optional `TITLE` string.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }
}

fn parse_triplet(tokens: &[&str], has_keyword: bool) -> Option<[f32; 3]> {
    let values = if has_keyword {
        tokens.get(1..4)?
    } else {
        if tokens.len() != 3 {
            return None;
        }
        tokens
    };
    let r = values[0].parse::<f32>().ok()?;
    let g = values[1].parse::<f32>().ok()?;
    let b = values[2].parse::<f32>().ok()?;
    Some([r, g, b])
}

#[cfg(test)]
mod tests {
    use super::*;

    const TINY: &str = "\u{feff}# A tiny 2x2x2 identity cube.
TITLE \"tiny\"
LUT_3D_SIZE 2
DOMAIN_MIN 0 0 0
DOMAIN_MAX 1 1 1
0 0 0
1 0 0
0 1 0
1 1 0
0 0 1
1 0 1
0 1 1
1 1 1
";

    #[test]
    fn parses_a_tiny_identity_cube() {
        let lut = Lut3d::parse_cube(TINY).expect("valid cube");
        assert_eq!(lut.size(), 2);
        assert_eq!(lut.data().len(), 8);
        assert_eq!(lut.data()[0], [0.0, 0.0, 0.0]);
        assert_eq!(lut.data()[1], [1.0, 0.0, 0.0]);
        assert_eq!(lut.data()[7], [1.0, 1.0, 1.0]);
        assert_eq!(lut.domain_min(), [0.0; 3]);
        assert_eq!(lut.domain_max(), [1.0; 3]);
        assert_eq!(lut.title(), Some("tiny"));
    }

    #[test]
    fn defaults_the_domain_when_omitted() {
        let text = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
        let lut = Lut3d::parse_cube(text).expect("valid cube");
        assert_eq!(lut.domain_min(), [0.0; 3]);
        assert_eq!(lut.domain_max(), [1.0; 3]);
    }

    #[test]
    fn rejects_bad_sizes_counts_and_values() {
        assert_eq!(
            Lut3d::parse_cube("LUT_3D_SIZE 1\n0 0 0\n"),
            Err(LutError::InvalidSize { size: 1 })
        );
        let too_few = "LUT_3D_SIZE 2\n0 0 0\n1 1 1\n";
        assert!(matches!(
            Lut3d::parse_cube(too_few),
            Err(LutError::DataCount {
                expected: 8,
                found: 2
            })
        ));
        let mut rows = String::from("LUT_3D_SIZE 2\n");
        for _ in 0..7 {
            rows.push_str("0 0 0\n");
        }
        rows.push_str("NaN 0 0\n");
        assert!(matches!(
            Lut3d::parse_cube(&rows),
            Err(LutError::NonFiniteValue { index: 7 })
        ));
        assert_eq!(
            Lut3d::parse_cube("LUT_3D_SIZE 2\n0 0 0\n"),
            Err(LutError::DataCount {
                expected: 8,
                found: 1
            })
        );
    }

    #[test]
    fn rejects_malformed_rows_and_missing_size() {
        assert_eq!(
            Lut3d::parse_cube("0 0 0\n1 1 1\n"),
            Err(LutError::MissingSize)
        );
        assert!(matches!(
            Lut3d::parse_cube("LUT_3D_SIZE 2\n0 0\n"),
            Err(LutError::MalformedDataLine { line: 2 })
        ));
        assert_eq!(
            Lut3d::parse_cube("LUT_1D_SIZE 4\n0 0 0\n"),
            Err(LutError::Unsupported1D)
        );
    }

    #[test]
    fn rejects_an_inverted_domain() {
        let text = "LUT_3D_SIZE 2\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 1 1 0\n\
                    0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
        assert_eq!(Lut3d::parse_cube(text), Err(LutError::InvalidDomain));
    }

    #[test]
    fn identity_is_the_identity() {
        let lut = Lut3d::identity();
        assert_eq!(lut.size(), 2);
        assert_eq!(lut.data()[0], [0.0, 0.0, 0.0]);
        assert_eq!(lut.data()[7], [1.0, 1.0, 1.0]);
    }
}
