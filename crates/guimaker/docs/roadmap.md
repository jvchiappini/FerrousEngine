# Roadmap

This page records what exists, not what is hoped for. A phase is done only when
its tests and its documentation are in the repository.

## Done

| Phase | What landed |
|---|---|
| 0 | G-0001 crate layout, the executable boundary rule, the docs section |
| 1 | `theme`: one linear `Color`, OKLCH seeds, 29 roles, dark/light/high-contrast, WCAG tests, RON files (G-0002, G-0003) |
| 2 | view tree in an arena, token styling, taffy 0.7.7 layout memoised by hash, display list with node ids, pointer routing, inspect/explain/debug |
| 3 | container breakpoints, `resp!` values, fluid clamps, auto-fill grids, `priority`, adaptive patterns, the 40-case responsive sweep |
| 4 | gestures, cached routing, focus scopes, shortcuts, momentum scroll, O(1) virtual list, tree navigation, grapheme-correct text editor (G-0004) |
| 5 | `guimaker_ferrous` mapping and text, the gallery CLI, the `FerrousApp` host adapter, tolerance goldens |
| 6 | 50 component stories and the component library: actions, inputs, display, containers, overlays |
| 7 | motion machinery, anchored overlays, table tracks, backdrop source, icon tone and size |
| 8 | the design lint and diagnostics; engine font fallback and multi-face atlas; real popup windows, popup correctness and cost, the layered present backend (G-0010) |
| 9 | the documentation set (getting started, concepts, components, theming, the backend contract, screenshots and lint, the design guide), the eight recipes with their stories and goldens, and the HTML + CSS comparison |
| 9B | the instrumentation, the comparison bench apps (egui, iced, Slint, Dear ImGui, WebView2), the CPU/memory reductions, the async layered readback and the shared screenshot target |
| 9C | damage-driven pointer moves, one idle frame, the shared release profile, `opt-level` 3 and `s` sizes, the DX12 compiler switch and the like-for-like bench field and button |
| 9D | the apples-to-apples harness (`PROTOCOL.md`, external presents, the raw-API floor apps), the per-backend startup table, the default backend per OS (G-0013), the Flat2D static build, and the Part B pipeline and memory cuts that closed GUIMaker's measured gaps against its own floor |
| 10 | Motioner's controllers on GUIMaker: the gesture recognizer with Motioner's 420 ms / 3 px config, the `TextEditor` adapter, the theme from a GUIMaker `Theme` with the exact D-0021 roles, and canvas selection through `ferrous_2d::picking` (D-0064, Motioner): the screens and goldens did not change |
| 11 | `guimaker_designer`: the palette, the live preview, the token inspector and deterministic `Element` builder codegen; the generated reference views compile as an example target and render identically to the preview, and the designer's own screen passes the design lint |

## In progress

**Phase 12 — the report.** The final report collects the per-phase changes, the
screenshots, the comparison and measurement tables, the decisions (G-0013,
G-0014, Motioner D-0064), the engine commits waiting for a push and pin bump,
the gates and the free space.

Open from earlier phases and recorded rather than hidden:

- **9B performance revisit.** The responsive cold frame pays a second taffy pass
  (0.497 ms on the start screen vs 0.300 ms before Phase 3). It is inside the
  Phase 3 acceptance and is only revisited if the first-frame budget needs the
  0.2 ms back; the candidates are recorded in
  [responsive.md](responsive.md).
- **Popup pre-warming.** It stays opt-in: about +10.6 MB of idle RSS and 69.8 ms
  of idle work for a 23x lower first-open latency, with the pool capped at two.
  The measurement and the interaction with the pool are in
  [prewarming.md](prewarming.md).
- **Engine gaps.** Rounded clips, gradient borders, arbitrary SVG paths and a
  real off-screen opacity layer remain documented fallbacks in
  [guimaker_ferrous/backend.md](../guimaker_ferrous/backend.md). The GUIMaker
  API does not change when they land.

## Deferred (not scheduled)

From the Phase 9D Part C list. Each has a measured reason and no phase owns it
yet:

- **DX12 first-frame pipelines.** After Part B, `transparent` (42 ms of FXC),
  `text` and `svg` are still compiled on the first frame. The candidates are
  DXC where `dxcompiler.dll` ships, or compiling those pipelines on a worker
  overlapped with surface configuration. Deferred because it is below the
  current +25 ms over the DX12 floor.
- **RSS breakdown by module and heap.** GUIMaker's RSS is +20 to +35 MB over
  its wgpu floor, and the engine inventory (7.6 MB of GPU memory) does not
  explain it. A per-module and per-heap breakdown (ETW / VMMap-style) is the
  next step before cutting anything. Deferred because the cost is outside the
  engine's own allocation and needs host tooling.
- **iced's post-present signal in the bench.** iced stops its startup clock at
  its first real draw, before its present, and is the one known early stop in
  `bench/guimaker_compare`. A post-present hook for iced would make its
  startup cell exactly like the others. Deferred because the effect is inside
  the current floor check and does not change a winner.

## Not started

The designer's remaining scope (what the library proves today is in
`crates/guimaker_designer`):

- **Click-selection on the canvas** — **S.** The preview is static today; a
  click should select the node under the pointer, which needs the canvas element
  in the designer's own tree.
- **The full component catalogue** — **M.** The palette covers columns, rows,
  cards, text and buttons; the rest of `components` (inputs, overlays, lists,
  tables, tabs) should be insertable with their props.
- **Multi-element documents** — **M.** One root today; documents with several
  roots and reorder-by-drag need a document store.
- **Per-node text editing** — **S.** The inspector edits spacing and tone; text
  needs a `TextFieldModel` bound to the selected node.

## How a phase closes

A phase closes only when its tests pass, its `file:line` references resolve,
its architecture page and decisions are current, and its commands in this
documentation set have been run on the committed tree.
