//! Finishing passes: colour grading, texture, lens and displacement effects.
//!
//! These are the "look" passes that run after the content of a layer is drawn
//! and before the layer composites into its parent.  They are ordinary
//! [`Effect2d`] variants, so they chain with blur, drop shadow and glow in
//! slice order (see [`super::effects`]).
//!
//! The per-pixel families share one full-screen shader
//! (`assets/shaders/effect_finishing_2d.wgsl`) selected by
//! [`FinishingMode2d`]; `directional_blur` reuses the separable blur pipeline
//! and `displacement` uses a two-input shader because it samples another
//! layer.
//!
//! # Parameters that need a side table
//!
//! [`Effect2d`] is `Copy` and small, so a per-channel curve or a 3-D LUT is
//! stored as a lightweight id:
//!
//! - [`CurveLutId2d`] refers to a 4x256 curve table registered with the
//!   renderer ([`Curve2d`] describes the CPU curve; monotone cubic is used).
//! - [`LutId2d`] refers to a registered 3-D LUT built from a validated
//!   [`Lut3dData2d`] (or `ferrous_assets::Lut3d` for a `.cube` file).
//!
//! Id `0` is reserved for the identity table of each kind, so a pass that does
//! not use a side table shares the same bind layout without registering
//! anything.  Unknown non-zero ids are rejected at layer-push time with
//! [`LayerError::InvalidEffect`](crate::render::LayerError::InvalidEffect),
//! never by a panic in the frame.
//!
//! # Blend space
//!
//! Colour passes receive the layer image in the frame's blend space
//! ([`BlendSpace2d`](crate::render::BlendSpace2d)).  In `Linear` the stored
//! premultiplied value is already linear.  In `Srgb` the stored value is
//! display-referred, so the pass decodes to linear, computes, and re-encodes on
//! write.  Alpha is coverage in both spaces and is preserved by every colour
//! pass: the image is unpremultiplied before the colour maths and premultiplied
//! again on output.
//!
//! # Determinism
//!
//! Grain and noise are pure integer hashes of `(x, y, seed)` (see
//! [`grain_hash`]); there is no clock, no RNG state and no platform float in the
//! hash.  Curve sampling and LUT parsing are deterministic CPU code.

use crate::render::BlendSpace2d;

use super::effects::Effect2d;

/// Number of samples in each channel of a registered curve LUT.
pub const CURVE_LUT_SAMPLES: usize = 256;

/// Smallest accepted 3-D LUT edge length.
pub const MIN_LUT_3D_SIZE: u32 = 2;

/// Largest accepted 3-D LUT edge length.
pub const MAX_LUT_3D_SIZE: u32 = 64;

/// Handle to a curve table registered with the renderer.
///
/// [`CurveLutId2d::IDENTITY`] (`0`) is always available and maps every channel
/// to itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct CurveLutId2d(pub u32);

impl CurveLutId2d {
    /// The identity curve table (always present).
    pub const IDENTITY: Self = Self(0);

    /// The raw id value.
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// Handle to a 3-D LUT registered with the renderer.
///
/// [`LutId2d::IDENTITY`] (`0`) is always available and is a 2x2x2 identity
/// table on the `0..=1` domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct LutId2d(pub u32);

impl LutId2d {
    /// The identity 3-D LUT (always present).
    pub const IDENTITY: Self = Self(0);

    /// The raw id value.
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// One control point of a [`Curve2d`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurvePoint2d {
    /// Input value in `0.0..=1.0`.
    pub x: f32,
    /// Output value, finite (clamped to `0.0..=1.0` when sampled).
    pub y: f32,
}

impl CurvePoint2d {
    /// Builds a point.
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Errors raised while validating a [`Curve2d`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveError {
    /// Fewer than two control points were provided.
    TooFewPoints,
    /// A coordinate was NaN or infinite.
    NonFinite {
        /// Index of the offending point.
        index: usize,
    },
    /// A point's `x` was outside `0.0..=1.0`.
    PointOutOfRange {
        /// Index of the offending point.
        index: usize,
    },
    /// Two consecutive points do not have strictly increasing `x`.
    NotStrictlyIncreasing {
        /// Index of the first point that is not above its predecessor.
        index: usize,
    },
}

impl std::fmt::Display for CurveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooFewPoints => write!(f, "a curve needs at least two control points"),
            Self::NonFinite { index } => write!(f, "curve point {index} is not finite"),
            Self::PointOutOfRange { index } => {
                write!(f, "curve point {index} must be in 0..=1")
            }
            Self::NotStrictlyIncreasing { index } => write!(
                f,
                "curve point {index} must have x strictly greater than the previous point"
            ),
        }
    }
}

impl std::error::Error for CurveError {}

/// A per-channel transfer curve, sampled into a 256-entry LUT.
///
/// The curve is a Fritsch-Carlson monotone cubic through the control points,
/// which guarantees that a monotone set of points yields a monotone curve.
/// The control points must be sorted with strictly increasing `x` in
/// `0.0..=1.0`; input outside the point range is clamped to the endpoints.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve2d {
    points: Vec<CurvePoint2d>,
}

impl Curve2d {
    /// The identity curve `(0, 0) -> (1, 1)`.
    #[must_use]
    pub fn identity() -> Self {
        Self {
            points: vec![CurvePoint2d::new(0.0, 0.0), CurvePoint2d::new(1.0, 1.0)],
        }
    }

    /// Builds a curve from control points, validating them.
    ///
    /// # Errors
    ///
    /// Returns [`CurveError::TooFewPoints`], [`CurveError::NonFinite`],
    /// [`CurveError::PointOutOfRange`] or
    /// [`CurveError::NotStrictlyIncreasing`].
    pub fn new(points: Vec<CurvePoint2d>) -> Result<Self, CurveError> {
        if points.len() < 2 {
            return Err(CurveError::TooFewPoints);
        }
        for (index, point) in points.iter().enumerate() {
            if !point.x.is_finite() || !point.y.is_finite() {
                return Err(CurveError::NonFinite { index });
            }
            if !(0.0..=1.0).contains(&point.x) {
                return Err(CurveError::PointOutOfRange { index });
            }
            if index > 0 && point.x <= points[index - 1].x {
                return Err(CurveError::NotStrictlyIncreasing { index });
            }
        }
        Ok(Self { points })
    }

    /// Builds a curve from `(x, y)` pairs.
    ///
    /// # Errors
    ///
    /// Same as [`Curve2d::new`].
    pub fn from_points(points: &[(f32, f32)]) -> Result<Self, CurveError> {
        Self::new(
            points
                .iter()
                .map(|&(x, y)| CurvePoint2d::new(x, y))
                .collect(),
        )
    }

    /// The validated control points.
    #[must_use]
    pub fn points(&self) -> &[CurvePoint2d] {
        &self.points
    }

    /// Evaluates the curve at `x`, clamped to the point range.
    ///
    /// The result is clamped to `0.0..=1.0`.
    #[must_use]
    pub fn sample(&self, x: f32) -> f32 {
        let tangents = self.tangents();
        self.sample_with_tangents(x, &tangents)
    }

    /// Samples the curve at `CURVE_LUT_SAMPLES` evenly spaced inputs.
    ///
    /// Entry `i` is the curve at `i / (CURVE_LUT_SAMPLES - 1)`, clamped to
    /// `0.0..=1.0`.
    #[must_use]
    pub fn sample_256(&self) -> [f32; CURVE_LUT_SAMPLES] {
        let tangents = self.tangents();
        let mut out = [0.0_f32; CURVE_LUT_SAMPLES];
        for (index, slot) in out.iter_mut().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let x = index as f32 / (CURVE_LUT_SAMPLES - 1) as f32;
            *slot = self.sample_with_tangents(x, &tangents);
        }
        out
    }

    fn tangents(&self) -> Vec<f32> {
        let n = self.points.len();
        let mut delta = vec![0.0_f32; n.saturating_sub(1)];
        for (i, slot) in delta.iter_mut().enumerate() {
            let dx = self.points[i + 1].x - self.points[i].x;
            let dy = self.points[i + 1].y - self.points[i].y;
            *slot = if dx > 0.0 { dy / dx } else { 0.0 };
        }
        let mut m = vec![0.0_f32; n];
        m[0] = delta[0];
        m[n - 1] = delta[n - 2];
        for i in 1..n - 1 {
            if delta[i - 1] * delta[i] <= 0.0 {
                m[i] = 0.0;
            } else {
                m[i] = 0.5 * (delta[i - 1] + delta[i]);
            }
        }
        for i in 0..n - 1 {
            if delta[i].abs() <= f32::EPSILON {
                m[i] = 0.0;
                m[i + 1] = 0.0;
                continue;
            }
            let a = m[i] / delta[i];
            let b = m[i + 1] / delta[i];
            let s = a * a + b * b;
            if s > 9.0 {
                let t = 3.0 / s.sqrt();
                m[i] = t * a * delta[i];
                m[i + 1] = t * b * delta[i];
            }
        }
        m
    }

    fn sample_with_tangents(&self, x: f32, tangents: &[f32]) -> f32 {
        let n = self.points.len();
        let x = x.clamp(self.points[0].x, self.points[n - 1].x);
        let mut segment = 0usize;
        while segment + 1 < n - 1 && x > self.points[segment + 1].x {
            segment += 1;
        }
        let p0 = self.points[segment];
        let p1 = self.points[segment + 1];
        let h = p1.x - p0.x;
        if h <= 0.0 {
            return p0.y.clamp(0.0, 1.0);
        }
        let t = (x - p0.x) / h;
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        let value =
            h00 * p0.y + h10 * h * tangents[segment] + h01 * p1.y + h11 * h * tangents[segment + 1];
        value.clamp(0.0, 1.0)
    }
}

/// Errors raised while validating a [`Lut3dData2d`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LutDataError {
    /// The edge length is outside `MIN_LUT_3D_SIZE..=MAX_LUT_3D_SIZE`.
    InvalidSize {
        /// The rejected size.
        size: u32,
    },
    /// The data length is not `size * size * size`.
    DataCount {
        /// The expected number of entries.
        expected: usize,
        /// The number actually present.
        found: usize,
    },
    /// A data component was NaN or infinite.
    NonFiniteValue {
        /// Index of the offending entry.
        index: usize,
    },
    /// A domain bound was non-finite, or `max <= min` on some channel.
    InvalidDomain,
}

impl std::fmt::Display for LutDataError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSize { size } => write!(
                f,
                "a 3-D LUT edge must be {MIN_LUT_3D_SIZE}..={MAX_LUT_3D_SIZE}, got {size}"
            ),
            Self::DataCount { expected, found } => {
                write!(f, "a 3-D LUT needs {expected} entries, got {found}")
            }
            Self::NonFiniteValue { index } => {
                write!(f, "3-D LUT entry {index} is not finite")
            }
            Self::InvalidDomain => write!(f, "a 3-D LUT domain must be finite with max > min"),
        }
    }
}

impl std::error::Error for LutDataError {}

/// CPU-side 3-D LUT ready for GPU upload.
///
/// Data uses the Adobe `.cube` order: red varies fastest, then green, then
/// blue (`index = r + size * g + size * size * b`).  That is exactly the texel
/// order of a `size`-cubed 3-D texture with `x = red`, `y = green`,
/// `z = blue`, so the renderer uploads it verbatim as `Rgba16Float`.
#[derive(Debug, Clone, PartialEq)]
pub struct Lut3dData2d {
    size: u32,
    data: Vec<[f32; 3]>,
    domain_min: [f32; 3],
    domain_max: [f32; 3],
}

impl Lut3dData2d {
    /// Builds and validates a 3-D LUT.
    ///
    /// # Errors
    ///
    /// Returns [`LutDataError::InvalidSize`], [`LutDataError::DataCount`],
    /// [`LutDataError::NonFiniteValue`] or [`LutDataError::InvalidDomain`].
    pub fn new(
        size: u32,
        data: Vec<[f32; 3]>,
        domain_min: [f32; 3],
        domain_max: [f32; 3],
    ) -> Result<Self, LutDataError> {
        if !(MIN_LUT_3D_SIZE..=MAX_LUT_3D_SIZE).contains(&size) {
            return Err(LutDataError::InvalidSize { size });
        }
        let expected = (size as usize)
            .saturating_mul(size as usize)
            .saturating_mul(size as usize);
        if data.len() != expected {
            return Err(LutDataError::DataCount {
                expected,
                found: data.len(),
            });
        }
        if let Some(index) = data
            .iter()
            .position(|c| c.iter().any(|component| !component.is_finite()))
        {
            return Err(LutDataError::NonFiniteValue { index });
        }
        for channel in 0..3 {
            if !domain_min[channel].is_finite()
                || !domain_max[channel].is_finite()
                || domain_max[channel] <= domain_min[channel]
            {
                return Err(LutDataError::InvalidDomain);
            }
        }
        Ok(Self {
            size,
            data,
            domain_min,
            domain_max,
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
        }
    }

    /// The edge length.
    #[must_use]
    pub const fn size(&self) -> u32 {
        self.size
    }

    /// The output entries in `.cube` order (red fastest).
    #[must_use]
    pub fn data(&self) -> &[[f32; 3]] {
        &self.data
    }

    /// The lower input-domain bound per channel.
    #[must_use]
    pub const fn domain_min(&self) -> [f32; 3] {
        self.domain_min
    }

    /// The upper input-domain bound per channel.
    #[must_use]
    pub const fn domain_max(&self) -> [f32; 3] {
        self.domain_max
    }
}

/// The per-pixel finishing shader's mode switch.
///
/// The numeric values are the shader's stable mode ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum FinishingMode2d {
    /// Input/output levels with gamma.
    Levels = 0,
    /// Per-channel monotone curves.
    Curves = 1,
    /// Hue rotate, saturation scale and lightness offset.
    HueSaturation = 2,
    /// Exposure in stops.
    Exposure = 3,
    /// Temperature / tint white balance.
    WhiteBalance = 4,
    /// 3-D LUT with tetrahedral interpolation.
    Lut = 5,
    /// Deterministic grain.
    Grain = 6,
    /// Value noise.
    Noise = 7,
    /// Radial smooth falloff darkening.
    Vignette = 8,
    /// Radial red/blue channel split.
    ChromaticAberration = 9,
    /// Zoom blur around a centre.
    RadialBlur = 10,
}

impl FinishingMode2d {
    /// The stable shader id.
    #[must_use]
    pub const fn shader_id(self) -> u32 {
        self as u32
    }
}

/// The thirteen finishing passes, for defaults, docs and cost rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FinishingKind2d {
    /// [`Effect2d::Levels`].
    Levels,
    /// [`Effect2d::Curves`].
    Curves,
    /// [`Effect2d::HueSaturation`].
    HueSaturation,
    /// [`Effect2d::Exposure`].
    Exposure,
    /// [`Effect2d::WhiteBalance`].
    WhiteBalance,
    /// [`Effect2d::Lut`].
    Lut,
    /// [`Effect2d::Grain`].
    Grain,
    /// [`Effect2d::Noise`].
    Noise,
    /// [`Effect2d::Vignette`].
    Vignette,
    /// [`Effect2d::ChromaticAberration`].
    ChromaticAberration,
    /// [`Effect2d::DirectionalBlur`].
    DirectionalBlur,
    /// [`Effect2d::RadialBlur`].
    RadialBlur,
    /// [`Effect2d::Displacement`].
    Displacement,
}

impl FinishingKind2d {
    /// Every finishing pass, in documentation order.
    pub const ALL: [Self; 13] = [
        Self::Levels,
        Self::Curves,
        Self::HueSaturation,
        Self::Exposure,
        Self::WhiteBalance,
        Self::Lut,
        Self::Grain,
        Self::Noise,
        Self::Vignette,
        Self::ChromaticAberration,
        Self::DirectionalBlur,
        Self::RadialBlur,
        Self::Displacement,
    ];

    /// A stable, human-readable name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Levels => "levels",
            Self::Curves => "curves",
            Self::HueSaturation => "hue_saturation",
            Self::Exposure => "exposure",
            Self::WhiteBalance => "white_balance",
            Self::Lut => "lut",
            Self::Grain => "grain",
            Self::Noise => "noise",
            Self::Vignette => "vignette",
            Self::ChromaticAberration => "chromatic_aberration",
            Self::DirectionalBlur => "directional_blur",
            Self::RadialBlur => "radial_blur",
            Self::Displacement => "displacement",
        }
    }
}

/// The neutral (identity) effect for a finishing pass.
///
/// A neutral chain leaves the layer visually unchanged.  The GPU path is
/// within the documented 2/255 tolerance rather than byte-identical: the
/// `Rgba16Float` curve table and the unpremultiply/premultiply round trip can
/// move a code or two, so identity is not a fast path today.
#[must_use]
pub fn finishing_default(kind: FinishingKind2d) -> Effect2d {
    match kind {
        FinishingKind2d::Levels => Effect2d::Levels {
            input_black: [0.0; 3],
            input_white: [1.0; 3],
            gamma: [1.0; 3],
            output_black: [0.0; 3],
            output_white: [1.0; 3],
        },
        FinishingKind2d::Curves => Effect2d::Curves {
            curves: CurveLutId2d::IDENTITY,
        },
        FinishingKind2d::HueSaturation => Effect2d::HueSaturation {
            hue_degrees: 0.0,
            saturation: 1.0,
            lightness: 0.0,
        },
        FinishingKind2d::Exposure => Effect2d::Exposure { ev: 0.0 },
        FinishingKind2d::WhiteBalance => Effect2d::WhiteBalance {
            temperature: 6500.0,
            tint: 0.0,
        },
        FinishingKind2d::Lut => Effect2d::Lut {
            lut: LutId2d::IDENTITY,
            amount: 1.0,
        },
        FinishingKind2d::Grain => Effect2d::Grain {
            seed: 0,
            size: 1.0,
            amount: 0.0,
        },
        FinishingKind2d::Noise => Effect2d::Noise {
            seed: 0,
            scale: 1.0,
            amount: 0.0,
            monochrome: true,
        },
        FinishingKind2d::Vignette => Effect2d::Vignette {
            amount: 0.0,
            radius: 0.5,
            softness: 0.25,
            tint: None,
        },
        FinishingKind2d::ChromaticAberration => Effect2d::ChromaticAberration {
            offset_px: 0.0,
            amount: 0.0,
        },
        FinishingKind2d::DirectionalBlur => Effect2d::DirectionalBlur {
            angle_degrees: 0.0,
            distance_px: 0.0,
        },
        FinishingKind2d::RadialBlur => Effect2d::RadialBlur {
            center: [0.5, 0.5],
            strength: 0.0,
        },
        FinishingKind2d::Displacement => Effect2d::Displacement {
            map_layer: 0,
            amount: 0.0,
            scale: [1.0, 1.0],
        },
    }
}

/// Host uniform for the finishing shader (`effect_finishing_2d.wgsl`).
///
/// Mirrors `FinishingParams`: four scalars followed by four `vec4`s (80 bytes,
/// 16-byte aligned).  The meaning of `p0..p3` depends on `mode`; see the shader
/// and [the finishing docs](../../docs/finishing-effects.md).
#[doc(hidden)]
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FinishingUniform2d {
    /// [`FinishingMode2d::shader_id`].
    pub mode: f32,
    /// `1.0` when the frame blends in sRGB, `0.0` in linear.
    pub space: f32,
    /// Grain/noise seed as raw bits (`f32::from_bits`).
    pub seed: f32,
    /// Reserved for future modes and 16-byte alignment.
    pub reserved: f32,
    /// Mode parameters 0.
    pub p0: [f32; 4],
    /// Mode parameters 1.
    pub p1: [f32; 4],
    /// Mode parameters 2.
    pub p2: [f32; 4],
    /// Mode parameters 3.
    pub p3: [f32; 4],
}

impl FinishingUniform2d {
    /// The uniform bytes to upload.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(self)
    }
}

fn space_code(space: BlendSpace2d) -> f32 {
    if space.is_srgb() {
        1.0
    } else {
        0.0
    }
}

#[allow(clippy::cast_precision_loss)]
fn mode_uniform(mode: FinishingMode2d, space: BlendSpace2d) -> FinishingUniform2d {
    FinishingUniform2d {
        mode: mode.shader_id() as f32,
        space: space_code(space),
        seed: 0.0,
        reserved: 0.0,
        p0: [0.0; 4],
        p1: [0.0; 4],
        p2: [0.0; 4],
        p3: [0.0; 4],
    }
}

fn finite_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Builds the finishing uniform for a per-pixel pass.
///
/// Returns `None` for [`Effect2d::Blur`], [`Effect2d::DropShadow`],
/// [`Effect2d::Glow`], [`Effect2d::DirectionalBlur`] and
/// [`Effect2d::Displacement`], which use other pipelines.  `scale` is the
/// layer's resolution factor; pixel-sized parameters are multiplied by it so
/// the on-screen result matches the unscaled path.
#[must_use]
pub fn finishing_uniform(
    effect: &Effect2d,
    space: BlendSpace2d,
    scale: f32,
) -> Option<FinishingUniform2d> {
    let scale = finite_scale(scale);
    let uniform = match *effect {
        Effect2d::Levels {
            input_black,
            input_white,
            gamma,
            output_black,
            output_white,
        } => {
            let mut u = mode_uniform(FinishingMode2d::Levels, space);
            // `output_white` has no dedicated vec4 left, so its three channels
            // ride in the free `.w` slots of p0..p2.  The shader documents the
            // exact packing.
            u.p0 = [
                input_black[0],
                input_black[1],
                input_black[2],
                output_white[0],
            ];
            u.p1 = [
                input_white[0],
                input_white[1],
                input_white[2],
                output_white[1],
            ];
            u.p2 = [gamma[0], gamma[1], gamma[2], output_white[2]];
            u.p3 = [output_black[0], output_black[1], output_black[2], 0.0];
            u
        }
        Effect2d::Curves { .. } => mode_uniform(FinishingMode2d::Curves, space),
        Effect2d::HueSaturation {
            hue_degrees,
            saturation,
            lightness,
        } => {
            let mut u = mode_uniform(FinishingMode2d::HueSaturation, space);
            u.p0 = [hue_degrees, saturation, lightness, 0.0];
            u
        }
        Effect2d::Exposure { ev } => {
            let mut u = mode_uniform(FinishingMode2d::Exposure, space);
            u.p0 = [ev, 0.0, 0.0, 0.0];
            u
        }
        Effect2d::WhiteBalance { temperature, tint } => {
            let mut u = mode_uniform(FinishingMode2d::WhiteBalance, space);
            u.p0 = [temperature, tint, 0.0, 0.0];
            u
        }
        Effect2d::Lut { amount, .. } => {
            // The renderer replaces this uniform with `lut_uniform` once it has
            // looked up the registered LUT's size and domain.
            let mut u = mode_uniform(FinishingMode2d::Lut, space);
            u.p2 = [2.0, amount, 0.0, 0.0];
            u
        }
        Effect2d::Grain { seed, size, amount } => {
            let mut u = mode_uniform(FinishingMode2d::Grain, space);
            u.seed = f32::from_bits(seed);
            u.p0 = [size * scale, amount, 0.0, 0.0];
            u
        }
        Effect2d::Noise {
            seed,
            scale: feature_scale,
            amount,
            monochrome,
        } => {
            let mut u = mode_uniform(FinishingMode2d::Noise, space);
            u.seed = f32::from_bits(seed);
            u.p0 = [
                feature_scale * scale,
                amount,
                if monochrome { 1.0 } else { 0.0 },
                0.0,
            ];
            u
        }
        Effect2d::Vignette {
            amount,
            radius,
            softness,
            tint,
        } => {
            let mut u = mode_uniform(FinishingMode2d::Vignette, space);
            u.p0 = [
                amount,
                radius,
                softness,
                if tint.is_some() { 1.0 } else { 0.0 },
            ];
            if let Some(tint) = tint {
                u.p1 = [tint[0], tint[1], tint[2], 0.0];
            }
            u
        }
        Effect2d::ChromaticAberration { offset_px, amount } => {
            let mut u = mode_uniform(FinishingMode2d::ChromaticAberration, space);
            u.p0 = [offset_px * scale, amount, 0.0, 0.0];
            u
        }
        Effect2d::RadialBlur { center, strength } => {
            let mut u = mode_uniform(FinishingMode2d::RadialBlur, space);
            u.p0 = [center[0], center[1], strength, 0.0];
            u
        }
        Effect2d::Blur { .. }
        | Effect2d::DropShadow { .. }
        | Effect2d::Glow { .. }
        | Effect2d::DirectionalBlur { .. }
        | Effect2d::Displacement { .. } => return None,
    };
    Some(uniform)
}

/// Builds the uniform for [`Effect2d::Lut`] once its GPU metadata is known.
///
/// The shader reads `p0.xyz` = domain min, `p1.xyz` = domain max,
/// `p2.x` = edge length and `p2.y` = blend amount.
#[must_use]
pub fn lut_uniform(
    space: BlendSpace2d,
    size: u32,
    domain_min: [f32; 3],
    domain_max: [f32; 3],
    amount: f32,
) -> FinishingUniform2d {
    let mut uniform = mode_uniform(FinishingMode2d::Lut, space);
    uniform.p0 = [domain_min[0], domain_min[1], domain_min[2], 0.0];
    uniform.p1 = [domain_max[0], domain_max[1], domain_max[2], 0.0];
    #[allow(clippy::cast_precision_loss)]
    let size_f = size as f32;
    uniform.p2 = [size_f, amount, 0.0, 0.0];
    uniform
}

/// Builds the uniform for [`Effect2d::Displacement`].
///
/// Returns `None` for every other effect.  `scale` is the layer resolution
/// factor, applied to the pixel offset.
#[must_use]
pub fn displacement_uniform(
    effect: &Effect2d,
    space: BlendSpace2d,
    scale: f32,
) -> Option<FinishingUniform2d> {
    let Effect2d::Displacement {
        amount,
        scale: axis,
        ..
    } = *effect
    else {
        return None;
    };
    let scale = finite_scale(scale);
    let mut uniform = mode_uniform(FinishingMode2d::Lut, space);
    uniform.p0 = [amount * scale, axis[0], axis[1], 0.0];
    Some(uniform)
}

/// The pure integer hash used by grain and noise.
///
/// It is the 32-bit "lowbias32" finalizer combined with the two pixel
/// coordinates and the seed.  The shader implements exactly this function, so
/// the two spaces produce the same pattern on every platform.  The CPU test
/// pins the value for `(0, 0, 0)` and a handful of samples.
#[must_use]
pub fn grain_hash(x: u32, y: u32, seed: u32) -> u32 {
    let mixed = x
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add(y.wrapping_mul(0x85EB_CA77))
        .wrapping_add(seed);
    let mut h = mixed;
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^= h >> 16;
    h
}

/// The grain/noise value in `[0, 1)` for a lattice point.
///
/// Uses the top 24 bits of [`grain_hash`] so the mapping is exact in `f32`.
#[must_use]
pub fn grain_unit(x: u32, y: u32, seed: u32) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let value = (grain_hash(x, y, seed) >> 8) as f32;
    value / 16_777_216.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_curve_is_monotone_and_exact_at_the_endpoints() {
        let samples = Curve2d::identity().sample_256();
        assert_eq!(samples[0], 0.0);
        assert_eq!(samples[CURVE_LUT_SAMPLES - 1], 1.0);
        for pair in samples.windows(2) {
            assert!(pair[1] >= pair[0], "identity curve is not monotone");
        }
        let midpoint = samples[CURVE_LUT_SAMPLES / 2];
        #[allow(clippy::cast_precision_loss)]
        let expected = (CURVE_LUT_SAMPLES / 2) as f32 / (CURVE_LUT_SAMPLES - 1) as f32;
        assert!((midpoint - expected).abs() < 1e-5);
    }

    #[test]
    fn monotone_cubic_passes_through_its_control_points() {
        let curve =
            Curve2d::from_points(&[(0.0, 0.0), (0.5, 0.75), (1.0, 1.0)]).expect("valid curve");
        assert!((curve.sample(0.0) - 0.0).abs() < 1e-6);
        assert!((curve.sample(0.5) - 0.75).abs() < 1e-6);
        assert!((curve.sample(1.0) - 1.0).abs() < 1e-6);
        let samples = curve.sample_256();
        for pair in samples.windows(2) {
            assert!(pair[1] >= pair[0], "curve is not monotone");
        }
    }

    #[test]
    fn curve_validation_rejects_bad_points() {
        assert_eq!(
            Curve2d::from_points(&[(0.0, 0.0)]),
            Err(CurveError::TooFewPoints)
        );
        assert!(matches!(
            Curve2d::from_points(&[(0.0, 0.0), (f32::NAN, 1.0)]),
            Err(CurveError::NonFinite { index: 1 })
        ));
        assert!(matches!(
            Curve2d::from_points(&[(0.0, 0.0), (1.5, 1.0)]),
            Err(CurveError::PointOutOfRange { index: 1 })
        ));
        assert!(matches!(
            Curve2d::from_points(&[(0.0, 0.0), (0.0, 1.0)]),
            Err(CurveError::NotStrictlyIncreasing { index: 1 })
        ));
    }

    #[test]
    fn identity_lut_is_the_identity_on_its_corners() {
        let lut = Lut3dData2d::identity();
        assert_eq!(lut.size(), 2);
        assert_eq!(lut.data().len(), 8);
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    let index = r + 2 * g + 4 * b;
                    #[allow(clippy::cast_precision_loss)]
                    let expected = [r as f32, g as f32, b as f32];
                    assert_eq!(lut.data()[index], expected);
                }
            }
        }
    }

    #[test]
    fn lut_validation_rejects_bad_sizes_counts_and_values() {
        assert_eq!(
            Lut3dData2d::new(1, vec![[0.0; 3]], [0.0; 3], [1.0; 3]),
            Err(LutDataError::InvalidSize { size: 1 })
        );
        assert!(matches!(
            Lut3dData2d::new(2, vec![[0.0; 3]; 7], [0.0; 3], [1.0; 3]),
            Err(LutDataError::DataCount {
                expected: 8,
                found: 7
            })
        ));
        let mut data = vec![[0.0; 3]; 8];
        data[3][1] = f32::NAN;
        assert!(matches!(
            Lut3dData2d::new(2, data, [0.0; 3], [1.0; 3]),
            Err(LutDataError::NonFiniteValue { index: 3 })
        ));
        assert_eq!(
            Lut3dData2d::new(2, vec![[0.0; 3]; 8], [0.0; 3], [0.0; 3]),
            Err(LutDataError::InvalidDomain)
        );
    }

    #[test]
    fn grain_hash_is_pinned_and_stable() {
        // These values are the contract the shader mirrors.  Changing the hash
        // changes every grain/noise frame, so pin it here.
        assert_eq!(grain_hash(0, 0, 0), 0);
        assert_eq!(grain_hash(3, 5, 7), 0x7BFC_FF25);
        assert_eq!(grain_hash(1, 0, 0), 0x6D52_3710);
        assert_eq!(grain_hash(0, 1, 0), 0xC4A0_E45C);
        assert_eq!(grain_hash(0, 0, 1), 0x6889_90C0);
        assert_ne!(grain_hash(0, 0, 0), grain_hash(1, 0, 0));
        assert_ne!(grain_hash(0, 0, 0), grain_hash(0, 0, 1));
        for x in 0..8 {
            for y in 0..8 {
                let unit = grain_unit(x, y, 7);
                assert!((0.0..1.0).contains(&unit), "grain unit out of range");
            }
        }
    }

    #[test]
    fn every_finishing_default_is_a_valid_neutral_effect() {
        for kind in FinishingKind2d::ALL {
            let effect = finishing_default(kind);
            assert!(effect.is_valid(), "{kind:?} default is invalid");
        }
        assert_eq!(
            finishing_default(FinishingKind2d::Exposure),
            Effect2d::Exposure { ev: 0.0 }
        );
    }

    #[test]
    fn finishing_uniform_covers_only_the_per_pixel_passes() {
        for kind in FinishingKind2d::ALL {
            let effect = finishing_default(kind);
            let has = finishing_uniform(&effect, BlendSpace2d::Linear, 1.0).is_some();
            let expected = !matches!(
                kind,
                FinishingKind2d::DirectionalBlur | FinishingKind2d::Displacement
            );
            assert_eq!(has, expected, "{kind:?}");
        }
        assert!(displacement_uniform(
            &finishing_default(FinishingKind2d::Displacement),
            BlendSpace2d::Linear,
            1.0
        )
        .is_some());
    }
}
