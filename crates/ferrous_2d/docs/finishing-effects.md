# Finishing effects

Finishing effects are [`Effect2d`](effects.md) variants that shape the look of
a finished layer: colour grading, texture, lens and displacement.  They chain
in slice order with blur, drop shadow and glow, and they run **after** the
layer's draws and **before** it composites into its parent.  The types live in
`crates/ferrous_2d/src/render/finishing.rs`; the per-pixel families share
`assets/shaders/effect_finishing_2d.wgsl`, displacement uses
`assets/shaders/effect_displacement_2d.wgsl`, and `directional_blur` reuses the
separable blur pipeline.

```rust,ignore
renderer.push_layer_2d_with_effects(
    Layer2d::new(1.0, CompositeMode2d::Normal, depth),
    &[
        Effect2d::Exposure { ev: 0.5 },
        Effect2d::Vignette { amount: 0.6, radius: 0.35, softness: 0.3, tint: None },
    ],
)?;
```

Every pass is `Copy`; only curves and 3-D LUTs use a renderer-registered side
table (see below).  A layer still carries at most `MAX_EFFECTS_PER_LAYER` (8)
effects.

## Side tables: curves and LUTs

`Effect2d::Curves` stores a `CurveLutId2d`.  Build the four curves on the CPU
and register them with `Renderer::register_curve_lut_2d`:

| curve | role |
|---|---|
| master | applied to every channel first |
| red, green, blue | applied to that channel after the master |

`Curve2d` is a Fritsch-Carlson monotone cubic through sorted control points in
`0..=1`; `Curve2d::sample_256()` produces the packed 4x256 table the renderer
uploads (`r` = master, `g` = red, `b` = green, `a` = blue).  Id `0`
(`CurveLutId2d::IDENTITY`) is always available.

`Effect2d::Lut` stores a `LutId2d`.  `ferrous_assets::Lut3d::parse_cube` reads
an Adobe `.cube` file (size `2..=64`, `DOMAIN_MIN`/`DOMAIN_MAX`, red fastest),
then `Renderer::register_lut_3d_2d` uploads it as an `Rgba16Float` 3-D texture
and the shader interpolates tetrahedrally.  Id `0` (`LutId2d::IDENTITY`) is the
identity table.

Unknown non-zero ids are rejected at `push_layer_2d_with_effects` time with
`LayerError::InvalidEffect`; they never panic in the frame.

## Blend space and alpha

Colour passes read the layer in the frame's blend space
(`BlendSpace2d::Linear` or `::Srgb`).  The stored image is premultiplied:

1. unpremultiply to straight colour;
2. in `Srgb`, decode the encoded value to linear;
3. apply the pass;
4. in `Srgb`, re-encode; premultiply again with the unchanged alpha.

Alpha is coverage and is preserved by every colour pass.  Chromatic aberration
and radial blur are spatial passes: they sample the premultiplied image
directly and keep the centre alpha.  `effect_finishing_2d.wgsl` and
`pipeline.rs`'s module docs are the reference.

## Colour passes

| pass | parameters (range) | default | formula |
|---|---|---|---|
| `Levels` | `input_black`, `input_white` (0..=1, white > black per channel), `gamma` (>0), `output_black`, `output_white` (0..=1) | `0, 1, 1, 0, 1` | `t = clamp((c - in_b)/(in_w - in_b)); out = out_b + t^(1/gamma) (out_w - out_b)` |
| `Curves` | registered table id | identity | `c = channel(master(c))` per channel |
| `HueSaturation` | `hue_degrees` (finite), `saturation` (>=0), `lightness` (-1..=1) | `0, 1, 0` | hue-rotation matrix, then `mix(luma, rgb, sat) + lightness` |
| `Exposure` | `ev` (-10..=10 stops) | `0` | `rgb * 2^ev` in linear light |
| `WhiteBalance` | `temperature` (1000..=40000 K), `tint` (-1..=1) | `6500, 0` | `t = (temp-6500)/6500`; gains `(1+0.35t+0.05k, 1-0.10k, 1-0.35t+0.05k)` |
| `Lut` | registered 3-D LUT id, `amount` (0..=1) | identity, `1` | tetrahedral interpolation, mixed with the input by `amount` |

The white-balance model is deliberately small: it is a normalized warm/cool
gain plus a green/magenta tint, not a full CCT solver.

## Texture passes

| pass | parameters (range) | default | formula |
|---|---|---|---|
| `Grain` | `seed` (u32), `size` (1..=8 px), `amount` (0..=1) | `0, 1, 0` | monochrome `n = 2*hash(x/size, y/size, seed)-1`, weighted by luma, added to RGB |
| `Noise` | `seed` (u32), `scale` (1..=256 px), `amount` (0..=1), `monochrome` | `0, 1, 0, true` | smooth value noise from the same hash; per-channel when `monochrome` is false |

Both use a pure 32-bit integer hash of `(x, y, seed)`
(`ferrous_2d::render::grain_hash`, mirrored in the shader and pinned by a CPU
test), so the same seed is byte-identical across frames and platforms.  There
is no clock and no RNG state.

## Lens passes

| pass | parameters (range) | default | formula |
|---|---|---|---|
| `Vignette` | `amount` (0..=1), `radius` (>=0), `softness` (>=0), `tint: Option<[f32;3]>` | `0, 0.5, 0.25, None` | `v = amount * smoothstep(r, r+s, d)`; `rgb = mix(rgb, rgb*tint, v)` (black when no tint) |
| `ChromaticAberration` | `offset_px` (>=0), `amount` (0..=1) | `0, 0` | red/blue sampled at `+/- offset_px * amount * d/dmax`, centre exact |
| `DirectionalBlur` | `angle_degrees` (finite), `distance_px` (0..=`MAX_BLUR_RADIUS`) | `0, 0` | one Gaussian pass along `(cos, sin)`, `sigma = distance/2` |
| `RadialBlur` | `center` (0..=1 normalized), `strength` (0..=1) | `0.5,0.5, 0` | fixed 12-sample zoom blur toward the centre, centre exact |

## Displacement

`Effect2d::Displacement` samples the red/green channels of **another layer
already pushed this frame**:

```text
offset_px = (2*map.r - 1, 2*map.g - 1) * amount * scale
out       = source(uv + offset_px / texture_size)
```

`amount >= 0` and each `scale` component is finite and `>= 0`.  Sampling uses
the clamp-to-edge sampler.  `map_layer` must be a live layer index; otherwise
the push returns `LayerError::InvalidEffect`.  An easy way to build a map
without showing it is a layer with `opacity: 0.0`.

## Cost

`crates/ferrous_renderer/examples/pure2d_finishing_cost.rs` renders one
1920x1080 layer per pass for 30 frames, waits for the GPU
(`render_frame_blocking`) and prints the median milliseconds plus the existing
blur chain as a reference.  Run it from the repository root:

```text
cargo run -p ferrous_renderer --example pure2d_finishing_cost --release
```

It has no golden output; the values are comparative.

## Tests

`crates/ferrous_renderer/tests/pure2d_finishing.rs` asserts the exact identity
of every pass at neutral parameters, exact endpoints (levels, exposure,
identity LUT, centre-exact lens passes), grain determinism and seed
sensitivity, side-table typed errors, displacement validation, both blend
spaces for a colour and a lens pass, and the `.cube` parser.  The parser is
included from `crates/ferrous_assets/src/lut.rs` with `#[path]`, so the real
implementation is tested without the optional `assets` feature.
