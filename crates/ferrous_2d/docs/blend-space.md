# Blend space

Pure2D can blend and interpolate colour in either of two spaces. The choice is
per frame (`Renderer::set_blend_space_2d`) and independent of the per-draw
`BlendMode2d`: it applies to every colour the frame produces — shapes, sprites,
text, textured meshes, gradients, the layer composite, the effect chain, masks
and every `CompositeMode2d`.

| `BlendSpace2d` | what a 50 % edge of black on white stores | where the blend happens |
|---|---|---|
| `Linear` (engine default) | sRGB 188 | linear light |
| `Srgb` | sRGB 128 | display-referred sRGB |

`Linear` is the historical behaviour and keeps every existing engine consumer
byte-identical. Motioner selects `Srgb` by default from the composition's
`blend_space` setting (Motioner D-0065); the designer-facing default in After
Effects, Figma, browsers and SVG renderers is display-referred sRGB.

## How it is implemented

A frame takes one of three paths:

- **Linear:** draw straight into the sRGB target exactly as before. No root,
  no present, no extra memory; the hardware encodes on store.
- **Srgb, layer-free, with a non-sRGB view:** draw into a non-sRGB view of the
  target (declared with `view_formats`), so the shaders write display-referred
  bytes and the fixed-function blender works in gamma space. No root, no
  present, no extra memory. This is the default for a simple editor frame.
- **Srgb with offscreen layers, or without a view:** render into an
  `Rgba16Float` root (16-bit layer compositing) and present once. The root is
  created lazily on the first such frame and released after eight frames that
  do not need it, so switching back to linear pays nothing.

The encoded view is deliberately not used for frames with layers: compositing
a layer into an 8-bit target moves some golden pixels by up to three codes,
while the 16-bit root keeps the previous bytes exactly. The root is also the
fallback for `render_to_view` callers that cannot hand the texture (only a
view), or for an adapter that cannot blend `Rgba16Float` (which then falls back
to linear rather than double-encoding).

In `Srgb` the fragment shaders encode each straight colour with the exact
piecewise sRGB curve, premultiply it by coverage and let the fixed-function
blend states work on the encoded values. In `Linear` the shaders write linear
values and the hardware does the conversion. The root present decodes the
premultiplied encoded values with the exact sRGB EOTF and lets the sRGB target
encode back to the same bytes.

### Exact curves

```text
encode(x) = x <= 0.0031308 ? 12.92*x : 1.055*x^(1/2.4) - 0.055
decode(x) = x <= 0.04045   ? x/12.92   : ((x + 0.055)/1.055)^2.4
```

Both are clamped to `0..=1`. No 2.2 approximation is used.

### Alpha

Premultiplied alpha is defined per space: the straight blend-space colour times
coverage. Alpha itself is linear coverage in both spaces. A 50 % coverage source
is therefore premultiplied the same way in either space; only the RGB value
that gets multiplied changes.

## Gradients and keyed colour

Gradients store their stops linear. In `Srgb` the shader encodes each stop
before the mix, so a ramp interpolates in the same space the frame blends in.
The gradient dither stays in encoded space (it always did); in `Srgb` it is
applied directly to the encoded mix, in `Linear` it still round-trips through
the encoded domain so the linear path is byte-identical to before.

## Effects and masks

- Blur, drop shadow and glow operate on the layer texture as-is, so in `Srgb`
  they filter display-referred values (an 8-bit display-space blur, the
  After Effects default). Shadow and glow tints are authored linear and are
  encoded before compositing when the frame blends in sRGB.
- Alpha masks multiply coverage and do not depend on the space. Luma masks
  decode the mask's display-referred colour to linear before applying the
  Rec.709 weights, so the mask's coverage means the same in both spaces.

## Requirements

- The adapter must be able to blend `Rgba16Float`. When it cannot (some GL
  configurations), the Pure2D path draws directly into the output target and
  `set_blend_space_2d(Srgb)` falls back to `Linear`.
- The present pass reads the root 1:1 with a nearest-neighbour sampler; the
  root and the target are the same size.

## Tests

`crates/ferrous_renderer/tests/pure2d_blend_space.rs` pins, for both spaces:

- a 50 % coverage black-on-white edge at 128 ± 1 (sRGB) and 188 ± 1 (linear);
- a 50 % coverage white-on-black edge at 128 ± 1 (sRGB) and 188 ± 1 (linear);
- every per-draw `BlendMode2d` against its formula;
- every `CompositeMode2d` on an opaque layer pair against its formula.
