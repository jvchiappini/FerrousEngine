# ferrous_viewer_web

Minimal browser entry point on top of `ferrous_bim`: it receives a JSON scene
description in metres, builds the BIM scene and draws it on an HTML canvas,
using WebGPU when the browser exposes it and WebGL2 otherwise.

## What it receives

`load(json)` takes a versioned description (`version: 1`); unknown fields are
rejected at every level:

- `materials`: `{ name, color: [r,g,b], metallic?, roughness?, opacity? }` in
  linear RGB and `0..=1`.
- `pieces`: `{ id, layer, material, position: [x,y,z], rotation?: [x,y,z,w],
  shape }` where `shape` is one of:
  - `{ "kind": "box", "size": [x,y,z] }` (full extents in metres),
  - `{ "kind": "tube", "points": [[x,y,z], ...], "radius": r, ... }` (circle
    swept along a polyline with rounded bends and caps),
  - `{ "kind": "mesh", "vertices": [...], "normals"?: [...], "indices": [...] }`.

The engine only knows these generic shapes; it has no knowledge of footings,
bars or other building semantics. The page supplies every visible text.

## What it does

- Chooses WebGPU or WebGL2; if neither yields an adapter it throws an error
  whose message starts with `NO_GRAPHICS_BACKEND`.
- Draws only when something changed (`render()` returns `false` and does no
  GPU work when the view is idle).
- Offers layers (visibility/opacity), clip planes with filled cut faces,
  asynchronous picking through the id buffer, framing, standard views, camera
  orbit/pan/zoom, MSAA edges/shadow quality toggles, resize, deterministic
  `dispose()` and a device-lost callback (`onDeviceLost`).

## What it does not do

- It does not depend on `ferrous_web`, `ferrous_engine`, `ferrous_gui`,
  `ferrous_2d` or the path tracer, and it contains no UI or visible strings.
- It does not manage gestures: the page calls `orbit`, `pan`, `zoom` and
  `pick` from pointer/wheel/touch events.

## Errors

Errors are JavaScript `Error`s whose message starts with a stable code:
`NO_GRAPHICS_BACKEND`, `SURFACE_UNAVAILABLE`, `DEVICE_UNAVAILABLE`,
`DEVICE_LOST`, `INVALID_DESCRIPTION`, `UNSUPPORTED_VERSION`, `INVALID_OPTIONS`,
`INVALID_CLIP`, `INVALID_VIEW`, `INVALID_ZOOM`, `INVALID_OPACITY`,
`INVALID_PICK`, `UNKNOWN_LAYER`, `UNKNOWN_ELEMENT`, `PICK_FAILED`,
`PICK_TIMEOUT`, `DISPOSED`.

## Build

```bash
crates/ferrous_viewer_web/build.sh
# or, with a matching CARGO_TARGET_DIR:
CARGO_TARGET_DIR=target crates/ferrous_viewer_web/build.sh
```

The script builds `--profile viewer-web` (`opt-level = "z"`, LTO, one codegen
unit, `panic = "abort"`, stripped) and writes the bindings plus `viewer.d.ts`
into `crates/ferrous_viewer_web/pkg/`.

TypeScript definitions live in `viewer.d.ts`; a browser test page is in
`examples/index.html` (serve the crate directory over HTTP after building).
