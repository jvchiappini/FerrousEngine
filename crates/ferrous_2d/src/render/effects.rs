//! Layer effects: separable blur, drop shadow and glow.
//!
//! Effects are a property of an offscreen [`Layer2d`](crate::render::Layer2d):
//! the layer's draws render into its texture as usual, then the effect chain
//! runs in order over that texture and the result is composited into the parent
//! with the layer's opacity and
//! [`CompositeMode2d`](crate::render::CompositeMode2d).
//!
//! Every effect is deterministic: the Gaussian kernel is a pure function of the
//! radius (see [`gaussian_kernel`]), there is no randomness and no wall clock,
//! and the same document always produces the same pixels on the same adapter.
//!
//! The chain semantics are "each effect transforms the current image":
//!
//! - [`Effect2d::Blur`] replaces the image with its Gaussian blur.
//! - [`Effect2d::DropShadow`] blurs the image, tints it, offsets it and puts it
//!   behind the image.
//! - [`Effect2d::Glow`] blurs the image, tints it and adds it as light around
//!   the image (an outer glow: the content itself is not lit).
//!
//! Textures are linear and premultiplied throughout, exactly like layer
//! textures.
//!
//! Finishing passes (colour grading, grain, lens and displacement) are also
//! [`Effect2d`] variants; see [`crate::render::finishing`] for their ranges,
//! defaults and the curve / LUT side tables.

use crate::render::finishing::{CurveLutId2d, LutId2d};

/// Largest one-sided tap count of the Gaussian kernel.
///
/// The kernel is symmetric, so a blur performs `2 * taps - 1` samples per
/// pixel and direction.  This bounds the cost of a single pass.
pub const MAX_BLUR_TAPS: usize = 76;

// The blur uniform packs the weights four per `vec4`.
const _: () = assert!(MAX_BLUR_TAPS.is_multiple_of(4));

/// Largest finite blur radius supported by [`gaussian_kernel`], in pixels.
///
/// Larger radii are clamped: beyond this point the kernel would need more taps
/// than [`MAX_BLUR_TAPS`] to stay a faithful Gaussian.
pub const MAX_BLUR_RADIUS: f32 = 48.0;

/// Largest number of effects a single layer may carry.
pub const MAX_EFFECTS_PER_LAYER: usize = 8;

/// Numerator of the adaptive layer-resolution scale.
///
/// A layer whose chain starts with a Gaussian blur of radius `r` is rendered
/// at `min(1, ADAPTIVE_LAYER_SCALE_K / r)` (clamped to
/// [`MIN_ADAPTIVE_LAYER_SCALE`]).  `9` is measured against the golden
/// tolerance: a 9 px blurred layer still renders at `1.0` and stays
/// byte-identical to the committed still, while an 18 px blur renders at `0.5`
/// and a 36 px blur at `0.25` (at `4` the 9 px golden moved by 8/255, i.e.
/// outside the 2/255 tolerance).
pub const ADAPTIVE_LAYER_SCALE_K: f32 = 9.0;

/// Smallest adaptive layer-resolution scale.
///
/// A hard backstop: with `ADAPTIVE_LAYER_SCALE_K = 9` the largest kernel radius
/// (48 px) already renders at `0.1875`, so the floor is never reached today; it
/// keeps a future larger radius from shrinking a layer into nothing.
pub const MIN_ADAPTIVE_LAYER_SCALE: f32 = 0.125;

/// Resolution factor for a layer whose effect chain starts with a blur.
///
/// Only a **leading** [`Effect2d::Blur`] shrinks the layer: it is the effect
/// that discards high frequencies first, so the layer can be rasterized at a
/// fraction of the target resolution without a visible loss.  Any other chain
/// (empty, drop shadow first, glow first, blur later) returns `1.0`.
///
/// The formula is `min(1, ADAPTIVE_LAYER_SCALE_K / r)` clamped to
/// [`MIN_ADAPTIVE_LAYER_SCALE`]; invalid radii fall back to `1.0`.  The renderer
/// also scales the blur radius and drop-shadow offset by this factor, so the
/// screen-space result keeps the document's radius.
#[must_use]
pub fn adaptive_layer_scale(effects: &[Effect2d]) -> f32 {
    let Some(Effect2d::Blur { radius }) = effects.first() else {
        return 1.0;
    };
    let radius = if radius.is_finite() {
        radius.clamp(0.0, MAX_BLUR_RADIUS)
    } else {
        0.0
    };
    if radius <= 0.0 {
        return 1.0;
    }
    (ADAPTIVE_LAYER_SCALE_K / radius).clamp(MIN_ADAPTIVE_LAYER_SCALE, 1.0)
}

/// A normalized, symmetric Gaussian kernel.
///
/// `taps` counts the samples on one side of the centre, including the centre
/// itself: the kernel covers offsets `-(taps - 1)..=(taps - 1)` at one-pixel
/// spacing.  `weights[i]` is the weight of offset `±i`; `weights[taps..]` is
/// zero.  The weights sum to 1 (centre plus both wings), so a blur preserves
/// the total coverage of the image.
///
/// The radius maps to `sigma = radius / 2`, the convention of CSS
/// `box-shadow` and canvas `shadowBlur`, and the kernel spans three standard
/// deviations (`taps = ceil(1.5 * radius) + 1`).  A radius of zero (or any
/// non-finite value) yields the identity kernel: `taps == 1`,
/// `weights[0] == 1`.
#[derive(Debug, Clone, PartialEq)]
pub struct BlurKernel2d {
    /// One-sided tap count, including the centre.
    pub taps: u32,
    /// Weights for offsets `0..MAX_BLUR_TAPS` (zero past `taps`).
    pub weights: [f32; MAX_BLUR_TAPS],
}

impl BlurKernel2d {
    /// The kernel for `radius` pixels.
    ///
    /// `radius` is clamped to `0.0..=`
    /// [`MAX_BLUR_RADIUS`]; a non-finite value is treated as `0.0`.
    #[must_use]
    pub fn new(radius: f32) -> Self {
        let radius = if radius.is_finite() {
            radius.clamp(0.0, MAX_BLUR_RADIUS)
        } else {
            0.0
        };
        let taps = ((radius * 1.5).ceil() as usize + 1).clamp(1, MAX_BLUR_TAPS);
        let mut weights = [0.0_f32; MAX_BLUR_TAPS];
        if taps <= 1 || radius <= 0.0 {
            weights[0] = 1.0;
            return Self { taps: 1, weights };
        }
        let sigma = radius / 2.0;
        let two_sigma_squared = 2.0 * sigma * sigma;
        let mut total = 0.0_f32;
        for (i, slot) in weights.iter_mut().take(taps).enumerate() {
            let offset = i as f32;
            let weight = (-(offset * offset) / two_sigma_squared).exp();
            *slot = weight;
            total += if i == 0 { weight } else { 2.0 * weight };
        }
        if total > 0.0 {
            for weight in weights.iter_mut().take(taps) {
                *weight /= total;
            }
        } else {
            weights[0] = 1.0;
        }
        Self {
            taps: taps as u32,
            weights,
        }
    }

    /// Weight of offset `i`, or zero when `i >= taps`.
    #[must_use]
    pub fn weight(&self, i: usize) -> f32 {
        self.weights.get(i).copied().unwrap_or(0.0)
    }
}

/// The kernel for `radius` pixels; shorthand for [`BlurKernel2d::new`].
#[must_use]
pub fn gaussian_kernel(radius: f32) -> BlurKernel2d {
    BlurKernel2d::new(radius)
}

/// One post-process effect in a layer's effect chain.
///
/// Effects run in slice order; each one reads the previous result and produces
/// the next image.  See the [module docs](self) for the exact semantics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect2d {
    /// Gaussian blur of the whole layer.
    Blur {
        /// Radius in pixels, clamped to `0.0..=MAX_BLUR_RADIUS`.
        radius: f32,
    },
    /// A tinted, offset, blurred copy of the layer drawn behind it.
    DropShadow {
        /// Straight linear RGBA tint (alpha scales the shadow).
        color: [f32; 4],
        /// Offset in pixels, `[x, y]`, with Y down (screen space).
        offset: [f32; 2],
        /// Blur radius in pixels, clamped to `0.0..=MAX_BLUR_RADIUS`.
        blur: f32,
        /// Extra opacity in `0.0..=1.0`, multiplied into the shadow's alpha.
        opacity: f32,
    },
    /// A tinted, blurred copy of the layer added as light around it (outer
    /// glow: it lights only where the content is not opaque).
    Glow {
        /// Straight linear RGBA tint (alpha scales the glow).
        color: [f32; 4],
        /// Blur radius in pixels, clamped to `0.0..=MAX_BLUR_RADIUS`.
        radius: f32,
        /// Strength of the added light; values above 1 are allowed (HDR).
        intensity: f32,
    },
    /// Input/output levels with a per-channel gamma.
    ///
    /// For each channel `c`:
    /// `t = clamp((c - input_black) / (input_white - input_black), 0, 1)`;
    /// `out = output_black + pow(t, 1 / gamma) * (output_white - output_black)`.
    /// Alpha is preserved.  Ranges: the in/out bounds in `0.0..=1.0` with
    /// `input_white > input_black`, and `gamma > 0`.
    Levels {
        /// Input black point per RGB.
        input_black: [f32; 3],
        /// Input white point per RGB (strictly above the black point).
        input_white: [f32; 3],
        /// Gamma per RGB (strictly positive; `1.0` is the identity).
        gamma: [f32; 3],
        /// Output black point per RGB.
        output_black: [f32; 3],
        /// Output white point per RGB.
        output_white: [f32; 3],
    },
    /// Four monotone curves: a master curve then one curve per channel,
    /// packed into one registered table.
    ///
    /// The id is registered with the renderer's curve registration API
    /// (master, red, green, blue); [`CurveLutId2d::IDENTITY`] is the
    /// always-available identity table.  An unknown non-zero id is rejected at
    /// push time.
    Curves {
        /// Registered four-channel curve table.
        curves: CurveLutId2d,
    },
    /// Hue rotation, saturation scale and lightness offset.
    ///
    /// Ranges: `hue_degrees` any finite angle, `saturation >= 0.0` (`1.0`
    /// neutral), `lightness` in `-1.0..=1.0` (`0.0` neutral).  Alpha is
    /// preserved.
    HueSaturation {
        /// Hue rotation in degrees.
        hue_degrees: f32,
        /// Saturation multiplier (`0.0` is greyscale).
        saturation: f32,
        /// Additive lightness offset.
        lightness: f32,
    },
    /// Exposure shift in stops, applied as `2^ev` in linear light.
    ///
    /// Range: `ev` in `-10.0..=10.0` (`0.0` is the identity).  Alpha is
    /// preserved.
    Exposure {
        /// Exposure value in stops.
        ev: f32,
    },
    /// A simple temperature / tint white balance.
    ///
    /// `temperature` is in kelvin in `1000.0..=40000.0`, normalized around
    /// `6500.0` (`6500, 0` is the identity); positive temperatures warm the
    /// image and negatives cool it.  `tint` is in `-1.0..=1.0`.  Alpha is
    /// preserved.
    WhiteBalance {
        /// Colour temperature in kelvin.
        temperature: f32,
        /// Green/magenta tint.
        tint: f32,
    },
    /// A registered 3-D LUT with tetrahedral interpolation.
    ///
    /// [`LutId2d::IDENTITY`] is the always-available identity table.  `amount`
    /// blends between the input and the LUT output in `0.0..=1.0`.  An unknown
    /// non-zero id is rejected at push time.
    Lut {
        /// Registered LUT id.
        lut: LutId2d,
        /// Blend amount in `0.0..=1.0`.
        amount: f32,
    },
    /// Deterministic monochrome film grain.
    ///
    /// `size` is the cell size in pixels (`1.0..=8.0`), `amount` is in
    /// `0.0..=1.0` (`0.0` is the identity).  The pattern is a pure hash of
    /// `(x, y, seed)`, so the same seed reproduces exactly.  Alpha is
    /// preserved.
    Grain {
        /// Integer seed (used as raw bits in the hash).
        seed: u32,
        /// Cell size in pixels.
        size: f32,
        /// Grain strength.
        amount: f32,
    },
    /// Deterministic value noise.
    ///
    /// `scale` is the noise cell size in pixels (`1.0..=256.0`), `amount` is in
    /// `0.0..=1.0` (`0.0` is the identity).  `monochrome` uses one value for
    /// RGB; otherwise each channel gets an independent value.  Alpha is
    /// preserved.
    Noise {
        /// Integer seed (used as raw bits in the hash).
        seed: u32,
        /// Noise cell size in pixels.
        scale: f32,
        /// Noise strength.
        amount: f32,
        /// Use one luminance-like value for all channels.
        monochrome: bool,
    },
    /// Radial smooth-falloff darkening with an optional tint.
    ///
    /// `amount` in `0.0..=1.0`, `radius` and `softness` in normalized
    /// half-diagonal units (`radius >= 0`, `softness >= 0`; `0.0` amount is the
    /// identity).  The falloff is `0` at the centre, so the centre pixel is
    /// exact.  Alpha is preserved.
    Vignette {
        /// Darkening strength.
        amount: f32,
        /// Radius where the falloff starts.
        radius: f32,
        /// Width of the smooth transition.
        softness: f32,
        /// Optional straight linear RGB tint multiplied in at full falloff.
        tint: Option<[f32; 3]>,
    },
    /// Radial red/blue channel split.
    ///
    /// `offset_px` is the channel offset at the edge in pixels
    /// (`>= 0.0`), `amount` is in `0.0..=1.0` (`0.0` is the identity).  The
    /// offset scales with distance from the centre, so the centre pixel is
    /// exact.  The pass operates on premultiplied values and keeps the centre
    /// alpha.
    ChromaticAberration {
        /// Maximum radial offset in pixels.
        offset_px: f32,
        /// Strength in `0.0..=1.0`.
        amount: f32,
    },
    /// Gaussian blur along one direction.
    ///
    /// `angle_degrees` is any finite angle (0 = +X, 90 = +Y down) and
    /// `distance_px` is the extent in pixels (`0.0..=MAX_BLUR_RADIUS`; `0.0`
    /// is the identity).  This reuses the separable blur pipeline as one pass.
    DirectionalBlur {
        /// Direction in degrees.
        angle_degrees: f32,
        /// Blur extent in pixels.
        distance_px: f32,
    },
    /// Zoom blur around a normalized centre.
    ///
    /// `center` is in `0.0..=1.0` normalized layer coordinates, `strength` is
    /// in `0.0..=1.0` (`0.0` is the identity).  The sample count is fixed, and
    /// the centre pixel is exact.
    RadialBlur {
        /// Centre in normalized layer coordinates.
        center: [f32; 2],
        /// Zoom strength.
        strength: f32,
    },
    /// Displace the layer by sampling the red/green channels of another layer.
    ///
    /// `map_layer` must be a layer index already pushed this frame.  The map
    /// value `(r, g)` in `0.0..=1.0` becomes an offset of
    /// `(2 * r - 1, 2 * g - 1) * amount * scale` pixels.  `amount >= 0` and
    /// each `scale` component is finite and `>= 0`.  Sampling clamps at the
    /// texture edge.
    Displacement {
        /// Index of an already-pushed layer used as the displacement map.
        map_layer: u32,
        /// Offset scale in pixels.
        amount: f32,
        /// Per-axis multiplier for the offset.
        scale: [f32; 2],
    },
}

impl Effect2d {
    /// The reason this effect is invalid, or `None` when every parameter is in
    /// range.
    ///
    /// Non-finite or out-of-range parameters are rejected instead of silently
    /// clamped so a document error surfaces at push time with a typed error.
    /// The reason strings are stable and used by
    /// [`LayerError::InvalidEffect`](crate::render::LayerError::InvalidEffect).
    #[must_use]
    pub fn validation_error(&self) -> Option<&'static str> {
        match *self {
            Self::Blur { radius } => {
                (!(radius.is_finite() && radius >= 0.0))
                    .then_some("blur radius must be finite and non-negative")
            }
            Self::DropShadow {
                color,
                offset,
                blur,
                opacity,
            } => (!(color.iter().all(|c| c.is_finite())
                && offset.iter().all(|o| o.is_finite())
                && blur.is_finite()
                && blur >= 0.0
                && opacity.is_finite()
                && opacity >= 0.0))
                .then_some(
                    "drop shadow color, offset and opacity must be finite, and the radius non-negative",
                ),
            Self::Glow {
                color,
                radius,
                intensity,
            } => (!(color.iter().all(|c| c.is_finite())
                && radius.is_finite()
                && radius >= 0.0
                && intensity.is_finite()
                && intensity >= 0.0))
                .then_some(
                    "glow color, radius and intensity must be finite, and the radius non-negative",
                ),
            Self::Levels {
                input_black,
                input_white,
                gamma,
                output_black,
                output_white,
            } => {
                let bounded = |c: f32| c.is_finite() && (0.0..=1.0).contains(&c);
                let ok = input_black.iter().all(|&c| bounded(c))
                    && input_white.iter().all(|&c| bounded(c))
                    && output_black.iter().all(|&c| bounded(c))
                    && output_white.iter().all(|&c| bounded(c))
                    && (0..3).all(|i| input_white[i] > input_black[i])
                    && gamma.iter().all(|&g| g.is_finite() && g > 0.0);
                (!ok).then_some(
                    "levels bounds must be finite in 0..=1 with white > black, and gamma positive",
                )
            }
            Self::Curves { .. } => None,
            Self::HueSaturation {
                hue_degrees,
                saturation,
                lightness,
            } => (!(hue_degrees.is_finite()
                && saturation.is_finite()
                && saturation >= 0.0
                && lightness.is_finite()
                && (-1.0..=1.0).contains(&lightness)))
            .then_some("hue must be finite, saturation non-negative and lightness in -1..=1"),
            Self::Exposure { ev } => (!(ev.is_finite() && (-10.0..=10.0).contains(&ev)))
                .then_some("exposure must be finite and in -10..=10 stops"),
            Self::WhiteBalance { temperature, tint } => {
                let ok = temperature.is_finite()
                    && (1000.0..=40000.0).contains(&temperature)
                    && tint.is_finite()
                    && (-1.0..=1.0).contains(&tint);
                (!ok).then_some("white balance temperature must be in 1000..=40000 K and tint in -1..=1")
            }
            Self::Lut { amount, .. } => {
                (!(amount.is_finite() && (0.0..=1.0).contains(&amount)))
                    .then_some("LUT amount must be finite and in 0..=1")
            }
            Self::Grain { size, amount, .. } => {
                let ok = size.is_finite()
                    && (1.0..=8.0).contains(&size)
                    && amount.is_finite()
                    && (0.0..=1.0).contains(&amount);
                (!ok).then_some("grain size must be in 1..=8 px and amount in 0..=1")
            }
            Self::Noise {
                scale,
                amount,
                ..
            } => {
                let ok = scale.is_finite()
                    && (1.0..=256.0).contains(&scale)
                    && amount.is_finite()
                    && (0.0..=1.0).contains(&amount);
                (!ok).then_some("noise scale must be in 1..=256 px and amount in 0..=1")
            }
            Self::Vignette {
                amount,
                radius,
                softness,
                tint,
            } => {
                let ok = amount.is_finite()
                    && (0.0..=1.0).contains(&amount)
                    && radius.is_finite()
                    && radius >= 0.0
                    && softness.is_finite()
                    && softness >= 0.0
                    && tint.is_none_or(|t| t.iter().all(|c| c.is_finite()));
                (!ok).then_some(
                    "vignette amount must be in 0..=1, radius/softness non-negative and tint finite",
                )
            }
            Self::ChromaticAberration { offset_px, amount } => {
                let ok = offset_px.is_finite()
                    && offset_px >= 0.0
                    && amount.is_finite()
                    && (0.0..=1.0).contains(&amount);
                (!ok).then_some("chromatic aberration offset must be non-negative and amount in 0..=1")
            }
            Self::DirectionalBlur {
                angle_degrees,
                distance_px,
            } => {
                let ok = angle_degrees.is_finite()
                    && distance_px.is_finite()
                    && (0.0..=MAX_BLUR_RADIUS).contains(&distance_px);
                (!ok).then_some("directional blur needs a finite angle and distance in 0..=MAX_BLUR_RADIUS")
            }
            Self::RadialBlur { center, strength } => {
                let ok = center.iter().all(|&c| c.is_finite() && (0.0..=1.0).contains(&c))
                    && strength.is_finite()
                    && (0.0..=1.0).contains(&strength);
                (!ok).then_some("radial blur center must be in 0..=1 and strength in 0..=1")
            }
            Self::Displacement {
                amount,
                scale,
                map_layer: _,
            } => {
                let ok = amount.is_finite()
                    && amount >= 0.0
                    && scale.iter().all(|&s| s.is_finite() && s >= 0.0);
                (!ok).then_some("displacement amount and scale must be finite and non-negative")
            }
        }
    }

    /// `true` when every parameter is valid.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.validation_error().is_none()
    }

    /// The blur radius this effect needs, clamped to the kernel limit.
    ///
    /// Finishing effects return `0.0`; [`Effect2d::DirectionalBlur`] carries its
    /// own distance and is handled by the renderer separately.
    #[must_use]
    pub fn blur_radius(&self) -> f32 {
        let radius = match *self {
            Self::Blur { radius } | Self::Glow { radius, .. } => radius,
            Self::DropShadow { blur, .. } => blur,
            _ => 0.0,
        };
        if radius.is_finite() {
            radius.clamp(0.0, MAX_BLUR_RADIUS)
        } else {
            0.0
        }
    }
}

/// GPU uniform for one blur pass (host-side layout; internal).
///
/// Mirrors `BlurParams` in `effect_blur_2d.wgsl`; `weights` packs
/// [`MAX_BLUR_TAPS`] scalars four per `vec4`.
#[doc(hidden)]
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BlurUniform2d {
    /// Horizontal `(1, 0)` or vertical `(0, 1)` pass.
    pub direction: [f32; 2],
    /// One-sided tap count, including the centre.
    pub taps: f32,
    /// Effective radius in pixels (diagnostic; the shader uses the weights).
    pub radius: f32,
    /// Kernel weights, four per `vec4`.
    pub weights: [[f32; 4]; MAX_BLUR_TAPS / 4],
}

impl BlurUniform2d {
    /// Uniform for `kernel` in `direction`.
    #[must_use]
    pub fn new(kernel: &BlurKernel2d, direction: [f32; 2]) -> Self {
        let mut weights = [[0.0_f32; 4]; MAX_BLUR_TAPS / 4];
        for (i, weight) in kernel.weights.iter().enumerate() {
            weights[i / 4][i % 4] = *weight;
        }
        Self {
            direction,
            taps: kernel.taps as f32,
            radius: 0.0,
            weights,
        }
    }

    /// Uniform bytes for `queue.write_buffer`.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(self)
    }
}

/// GPU uniform for one drop-shadow or glow composite pass (internal).
///
/// Mirrors `EffectParams` in `effect_composite_2d.wgsl`.
#[doc(hidden)]
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct EffectUniform2d {
    /// Straight linear RGBA tint.
    pub color: [f32; 4],
    /// Blur sample offset in pixels, `[x, y]` (Y down).
    pub offset: [f32; 2],
    /// `0` = drop shadow behind, `1` = glow added.
    pub mode: f32,
    /// Shadow opacity or glow intensity.
    pub strength: f32,
    /// Blend-space code (`0` linear, `1` sRGB); the shader encodes the tint
    /// with the exact piecewise sRGB curve when it is `1`.
    pub space: f32,
    /// Padding to a 16-byte std140 stride.
    pub _pad: [f32; 3],
}

impl EffectUniform2d {
    /// Uniform bytes for `queue.write_buffer`.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(kernel: &BlurKernel2d) -> f32 {
        let mut total = kernel.weight(0);
        for i in 1..kernel.taps as usize {
            total += 2.0 * kernel.weight(i);
        }
        total
    }

    #[test]
    fn zero_radius_is_the_identity() {
        let kernel = gaussian_kernel(0.0);
        assert_eq!(kernel.taps, 1);
        assert_eq!(kernel.weight(0), 1.0);
        assert_eq!(kernel.weight(1), 0.0);
    }

    #[test]
    fn negative_and_non_finite_radii_fall_back_to_identity() {
        for radius in [-3.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let kernel = gaussian_kernel(radius);
            assert_eq!(kernel.taps, 1, "radius {radius}");
            assert_eq!(kernel.weight(0), 1.0, "radius {radius}");
        }
    }

    #[test]
    fn kernel_is_normalized_for_every_supported_radius() {
        for radius in [0.5, 1.0, 2.0, 3.5, 8.0, 16.0, 32.0, 48.0, 1000.0] {
            let kernel = gaussian_kernel(radius);
            let total = sum(&kernel);
            assert!(
                (total - 1.0).abs() < 1e-5,
                "radius {radius} sums to {total}"
            );
        }
    }

    #[test]
    fn kernel_is_symmetric_and_monotonically_decreasing() {
        let kernel = gaussian_kernel(12.0);
        assert!(kernel.taps > 2);
        for i in 1..kernel.taps as usize {
            assert!(
                kernel.weight(i) < kernel.weight(i - 1),
                "weight {i} is not below the centre"
            );
        }
        assert!(kernel.weight(0) > kernel.weight(1));
    }

    #[test]
    fn taps_scale_with_the_radius_and_clamp_at_the_limit() {
        assert_eq!(gaussian_kernel(1.0).taps, 3);
        assert_eq!(gaussian_kernel(2.0).taps, 4);
        assert_eq!(gaussian_kernel(10.0).taps, 16);
        assert_eq!(gaussian_kernel(48.0).taps, 73);
        assert!(gaussian_kernel(MAX_BLUR_RADIUS).taps as usize <= MAX_BLUR_TAPS);
        assert_eq!(gaussian_kernel(10_000.0), gaussian_kernel(MAX_BLUR_RADIUS));
    }

    #[test]
    fn weights_round_trip_through_the_public_accessor() {
        let kernel = gaussian_kernel(6.0);
        assert_eq!(kernel.weight(3), kernel.weights[3]);
        assert_eq!(kernel.weight(MAX_BLUR_TAPS + 4), 0.0);
    }

    #[test]
    fn effect_validation_rejects_non_finite_parameters() {
        assert!(Effect2d::Blur { radius: 4.0 }.is_valid());
        assert!(!Effect2d::Blur { radius: f32::NAN }.is_valid());
        assert!(!Effect2d::Blur { radius: -1.0 }.is_valid());
        assert!(!Effect2d::DropShadow {
            color: [1.0, 1.0, 1.0, 1.0],
            offset: [0.0, f32::INFINITY],
            blur: 4.0,
            opacity: 1.0,
        }
        .is_valid());
        assert!(!Effect2d::Glow {
            color: [1.0, 1.0, 1.0, 1.0],
            radius: 4.0,
            intensity: f32::NAN,
        }
        .is_valid());
    }

    #[test]
    fn blur_radius_reads_the_right_field() {
        assert_eq!(
            Effect2d::DropShadow {
                color: [0.0; 4],
                offset: [1.0, 2.0],
                blur: 7.0,
                opacity: 1.0,
            }
            .blur_radius(),
            7.0
        );
        assert_eq!(
            Effect2d::Glow {
                color: [0.0; 4],
                radius: 999.0,
                intensity: 1.0,
            }
            .blur_radius(),
            MAX_BLUR_RADIUS
        );
    }

    #[test]
    fn adaptive_layer_scale_is_a_table() {
        let cases: [(&str, Vec<Effect2d>, f32); 7] = [
            ("no effect", Vec::new(), 1.0),
            ("blur 0.5", vec![Effect2d::Blur { radius: 0.5 }], 1.0),
            ("blur 4", vec![Effect2d::Blur { radius: 4.0 }], 1.0),
            ("blur 9", vec![Effect2d::Blur { radius: 9.0 }], 1.0),
            ("blur 18", vec![Effect2d::Blur { radius: 18.0 }], 0.5),
            ("blur 36", vec![Effect2d::Blur { radius: 36.0 }], 0.25),
            (
                "shadow first",
                vec![Effect2d::DropShadow {
                    color: [0.0; 4],
                    offset: [0.0, 4.0],
                    blur: 16.0,
                    opacity: 1.0,
                }],
                1.0,
            ),
        ];
        for (label, effects, expected) in cases {
            let scale = adaptive_layer_scale(&effects);
            assert!(
                (scale - expected).abs() < 1e-6,
                "{label}: scale {scale}, expected {expected}"
            );
        }
    }

    #[test]
    fn adaptive_layer_scale_only_looks_at_the_first_effect() {
        let effects = [
            Effect2d::Glow {
                color: [1.0; 4],
                radius: 16.0,
                intensity: 1.0,
            },
            Effect2d::Blur { radius: 16.0 },
        ];
        assert_eq!(adaptive_layer_scale(&effects), 1.0);
    }

    #[test]
    fn adaptive_layer_scale_clamps_invalid_radii() {
        assert_eq!(adaptive_layer_scale(&[Effect2d::Blur { radius: 0.0 }]), 1.0);
        assert_eq!(
            adaptive_layer_scale(&[Effect2d::Blur {
                radius: f32::INFINITY
            }]),
            1.0
        );
        // The largest kernel radius still renders above the hard floor: with
        // K = 9 the smallest factor is 9 / 48.
        assert!(
            (adaptive_layer_scale(&[Effect2d::Blur {
                radius: MAX_BLUR_RADIUS
            }]) - ADAPTIVE_LAYER_SCALE_K / MAX_BLUR_RADIUS)
                .abs()
                < 1e-6
        );
        assert!(
            adaptive_layer_scale(&[Effect2d::Blur {
                radius: MAX_BLUR_RADIUS
            }]) >= MIN_ADAPTIVE_LAYER_SCALE
        );
    }
}
