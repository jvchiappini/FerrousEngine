# FerrousEngine

**FerrousEngine** is a modular Rust framework for building desktop applications,
editors, and tools. Documentation lives at
[jvchiappini.github.io/FerrousEngine](https://jvchiappini.github.io/FerrousEngine/).

> To build a **UI/GUI desktop application** start with
> [Getting Started](ferrous_engine/getting-started.md) and the
> [ferrous_ui_core widget reference](ferrous_ui_core/README.md).

---

**FerrousEngine** is a modular Rust framework for building desktop applications,
editors, and games. It has a strict multi-crate architecture that keeps the
application lifecycle, rendering, UI, and asset management fully decoupled.

## Crate map

| Crate | Purpose | Key types |
|-------|---------|-----------|
| `ferrous_engine` | **Application shell** — window, event loop, frame callbacks | `App<T>`, `FerrousApp`, `AppContext`, `RenderContext` |
| `ferrous_2d` | 2D shapes, sprites and 2D ECS components | `ShapeInstance`, `SpriteInstance`, `Transform2d` |
| `ferrous_ui_core` | UI widget toolkit and layout primitives | `Widget`, `Button`, `Slider`, `UiTree` |
| `ferrous_gui` | UI facade (widgets + layout + rendering) | `UiSystem`, `GuiBatch` |
| `ferrous_layout` | Layout engine | `Style`, `Node` |
| `ferrous_renderer` | GPU rendering (wgpu) | `Renderer`, `RenderPass`, `RenderStyle`, `MaterialDescriptor` |
| `ferrous_core` | Headless math/ECS primitives | `World`, `Transform`, `Color`, `InputState`, `KeyCode` |
| `ferrous_assets` | Asset loading & caching | `AssetServer`, `Font`, `GltfModel`, `Texture2d` |
| `ferrous_ecs` | Entity-Component-System | `Entity`, `Stage`, `StagedScheduler`, `System` |

The GUIMaker design-system crates (`guimaker`, `guimaker_ferrous`,
`guimaker_gallery`, `guimaker_designer`) may depend on engine crates, but no
engine crate may depend on them. Run `python scripts/check_boundaries.py` to
enforce the rule; tests live in `scripts/tests/test_check_boundaries.py`.

## Building a UI application — minimum viable recipe

```toml
# Cargo.toml
[dependencies]
ferrous_engine = { path = "path/to/FerrousEngine/crates/ferrous_engine" }
ferrous_gui    = { path = "path/to/FerrousEngine/crates/ferrous_gui"    }
```

```rust
use ferrous_engine::{App, AppContext, Color, FerrousApp, KeyCode};
use ferrous_assets::Font;
use ferrous_gui::{Button, GuiBatch, Slider, TextBatch, Ui};

struct MyApp {
    counter: u32,
    btn: Button,
    slider: Slider,
}

impl Default for MyApp {
    fn default() -> Self {
        Self {
            counter: 0,
            btn:    Button::new(20.0, 20.0, 160.0, 40.0).with_radius(6.0),
            slider: Slider::new(20.0, 80.0, 300.0, 24.0, 0.5),
        }
    }
}

impl FerrousApp for MyApp {
    // configure_ui is called once; add persistent widgets here
    fn configure_ui(&mut self, ui: &mut Ui) {
        ui.add(self.btn.clone());
        ui.add(self.slider.clone());
    }

    fn update(&mut self, ctx: &mut AppContext) {
        if ctx.input.just_pressed(KeyCode::Escape) {
            ctx.request_exit();
        }
        if self.btn.pressed {
            self.counter += 1;
            self.btn.pressed = false;   // consume the click
        }
    }

    fn draw_ui(
        &mut self,
        gui: &mut GuiBatch,
        text: &mut TextBatch,
        font: Option<&Font>,
        _ctx: &mut AppContext,
    ) {
        self.btn.draw(gui);
        self.slider.draw(gui);
        if let Some(f) = font {
            text.push_str(
                &format!("clicks: {}  slider: {:.2}", self.counter, self.slider.value),
                10.0, 130.0, 18.0, [1.0; 4], f,
            );
        }
    }
}

fn main() {
    App::new(MyApp::default())
        .with_title("My UI App")
        .with_size(800, 600)
        .with_background_color(Color::rgb(0.08, 0.08, 0.10))
        .with_font("assets/fonts/Roboto-Regular.ttf")
        .run();
}
```

## Documentation sections

- **[Getting Started](ferrous_engine/getting-started.md)** — step-by-step from zero to running app
- **[App Builder](ferrous_engine/app-builder.md)** — `App<T>` fluent API, all `with_*` options
- **[FerrousApp Trait](ferrous_engine/ferrous-app-trait.md)** — the frame callbacks
- **[AppContext](ferrous_engine/app-context.md)** — everything inside `ctx`
- **[UI Overview](ferrous_ui_core/README.md)** — widgets and the UI tree
- **[Widgets](ferrous_ui_core/widgets/button.md)** — Button, Slider, TextInput, ColorPicker, Panel
- **[Layout](ferrous_layout/LAYOUT.md)** — layout system reference
- **[2D Rendering](ferrous_2d/README.md)** — shapes, sprites and 2D components
- **[Renderer](ferrous_renderer/README.md)** — materials, camera, custom passes

## How the documentation site is built

Every crate in `crates/*/docs/` is aggregated by `scripts/build_docs.sh` into a
root `docs/` folder, then rendered with
[MkDocs Material](https://squidfunk.github.io/mkdocs-material/) and deployed to
GitHub Pages on every push to `main`.

<!-- PHASE9D-PERFORMANCE:START -->

## Performance (Phase 9D)

### Measurement setup

| Field | Value |
|---|---|
| Measured | 2026-11-29T15:27:40+00:00 .. 2026-11-29T20:31:29+00:00 |
| Sessions | `20261129T152723Z`, `20261129T203000Z` |
| Host | IngChiappini |
| OS | Windows 10 Home 25H2 (build 26200) |
| CPU | AMD Ryzen 5 8645HS w/ Radeon 760M Graphics |
| GPU / driver | AMD Radeon(TM) Graphics - driver 32.0.32029.2010<br>NVIDIA GeForce RTX 4050 Laptop GPU - driver 32.0.15.9282 |
| Display | 1920x1080 @ 144 Hz |
| Display scale | 1.25x |
| Python | 3.13.1 |
| Protocol | [PROTOCOL.md](bench/guimaker_compare/PROTOCOL.md) |
| Reproduce | `python bench/guimaker_compare/run_compare.py --confirmed-host-free --runs 5 --scenario idle6 --scenario idle30 --scenario hover_body --scenario hover_button --scenario typing --scenario resize --scenario menu --tier vulkan --tier dx12 --tier gl --interactive-tier vulkan --write-readme` |

Measured on a 144 Hz panel. All numbers below are **medians over five alternating runs**, with the range in brackets. Presents and startup come from the OS (PresentMon or `wpr` ETW), not from the apps. Every row, including rows where GUIMaker does not win, carries a measured `reason`. Each cell comes from the newest session that measured it.

### Library versions

| App | Versions |
|---|---|
| `guimaker` | ferrous_engine 0.1.0 (workspace), wgpu 23.0.1, winit 0.30.13 |
| `egui` | eframe 0.29.1, egui 0.29.1, glow 0.13.1, winit 0.30.13 |
| `egui-wgpu` | eframe 0.29.1, egui-wgpu 0.29.1, wgpu 22.1.0, winit 0.30.13 |
| `iced` | iced 0.13.1, iced_wgpu 0.13.5, wgpu 22.1.0, winit 0.30.13 |
| `slint` | i-slint-renderer-femtovg 1.7.2, slint 1.7.2, winit 0.30.13 |
| `imgui` | imgui 0.12.0, imgui-wgpu 0.28.0, imgui-winit-support 0.13.0, wgpu 29.0.4, winit 0.30.13 |
| `floor-wgpu23-vulkan` | wgpu 23.0.1, winit 0.30.13 |
| `floor-wgpu23-dx12` | wgpu 23.0.1, winit 0.30.13 |
| `floor-wgpu23-gl` | wgpu 23.0.1, winit 0.30.13 |
| `floor-wgpu22-vulkan` | wgpu 22.1.0, winit 0.30.13 |
| `floor-wgpu22-dx12` | wgpu 22.1.0, winit 0.30.13 |
| `floor-wgpu22-gl` | wgpu 22.1.0, winit 0.30.13 |
| `floor-wgpu-vulkan` | wgpu 29.0.4, winit 0.30.13 |
| `floor-wgpu-dx12` | wgpu 29.0.4, winit 0.30.13 |
| `floor-wgpu-gl` | wgpu 29.0.4, winit 0.30.13 |
| `floor-glow` | glow 0.13.1, glutin 0.32.3, glutin-winit 0.5.0, winit 0.30.13 |

### Per-tier results

#### Vulkan / wgpu - idle 6 s

| App | Startup ms | Idle CPU % | Presents | RSS MB | GPU MB | Pixel diff % | Reason |
|---|---|---|---|---|---|---|---|
| guimaker | 520 [498..888] | 0.00 [0.00..0.03] | 2 [2..2] † | 222.0 [221.1..222.9] | 102.0 [95.8..102.0] | 0.00 [0.00..0.06] | not the winner (imgui wins); idle CPU 0.00%; 2 presents; RSS 222.0 MB; startup 520 ms; GPU 102.0 MB; pixel diff 0.00% vs GUIMaker; imgui wins with idle 0.03% and 2 presents. Above its own API floor `floor-wgpu23-vulkan`: -5 ms startup, -0.03 pp CPU, +0 presents, +35.8 MB RSS, +18.1 MB GPU. |
| egui-wgpu | 473 [470..477] | 0.03 [0.00..0.06] | 15 [15..15] | 324.2 [324.1..324.3] | 79.9 [79.9..79.9] | 14.48 [14.43..14.48] | measured against GUIMaker; idle CPU 0.03% (+0.03 pp vs GUIMaker); 15 presents (+13 vs GUIMaker); RSS 324.2 MB (+102.2 MB vs GUIMaker); startup 473 ms (-47 ms); GPU 79.9 MB (-22.1 MB); pixel diff 14.48% vs GUIMaker. Above its own API floor `floor-wgpu22-vulkan`: -51 ms startup, +0.00 pp CPU, +13 presents, +139.5 MB RSS, -10.4 MB GPU. |
| iced | 536 [527..551] | 0.00 [0.00..0.00] | 3 [3..3] † | 209.9 [209.7..210.2] | 71.5 [71.5..71.5] | 13.22 [13.22..13.22] | measured against GUIMaker; idle CPU 0.00% (+0.00 pp vs GUIMaker); 3 presents (+1 vs GUIMaker); RSS 209.9 MB (-12.1 MB vs GUIMaker); startup 536 ms (+16 ms); GPU 71.5 MB (-30.6 MB); pixel diff 13.22% vs GUIMaker. Above its own API floor `floor-wgpu22-vulkan`: +11 ms startup, -0.03 pp CPU, +1 presents, +25.2 MB RSS, -18.8 MB GPU. |
| imgui | 535 [529..567] | 0.03 [0.00..0.03] | 2 [2..2] † | 189.2 [189.2..189.4] | 272.1 [261.6..282.5] | 24.61 [24.61..24.61] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.03% (+0.03 pp vs GUIMaker); 2 presents (+0 vs GUIMaker); RSS 189.2 MB (-32.8 MB vs GUIMaker); startup 535 ms (+15 ms); GPU 272.1 MB (+170.0 MB); pixel diff 24.61% vs GUIMaker. Above its own API floor `floor-wgpu-vulkan`: +3 ms startup, +0.03 pp CPU, +0 presents, +2.4 MB RSS, +4.2 MB GPU. |
| **floor-wgpu23-vulkan** (floor) | 524 [514..545] | 0.03 [0.00..0.03] | 2 [2..2] † | 186.2 [186.0..186.3] | 83.9 [77.7..109.0] | 94.48 [94.47..94.48] | raw-API floor (clear-only, no UI or text); idle 0.03%, n/a presents, RSS 186.2 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu22-vulkan** (floor) | 524 [516..531] | 0.03 [0.00..0.09] | 2 [2..2] † | 184.8 [184.7..184.9] | 90.3 [75.7..98.6] | 94.48 [94.47..94.48] | raw-API floor (clear-only, no UI or text); idle 0.03%, n/a presents, RSS 184.8 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu-vulkan** (floor) | 532 [519..565] | 0.00 [0.00..0.03] | 2 [2..2] † | 186.8 [186.8..187.0] | 267.9 [261.6..280.5] | 94.48 [94.46..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 186.8 MB, pixel diff 94.48% vs GUIMaker. |

#### Vulkan / wgpu - idle 30 s tail (top thread named)

| App | Tail CPU % | Tail top thread | Presents | Reason |
|---|---|---|---|---|
| guimaker | 0.00 [0.00..0.02] | tid 14832 main (guimaker-compare-guimaker.exe) | 2 [2..3] † | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.01%; 2 presents; RSS 221.7 MB; startup 505 ms; GPU 96.0 MB; pixel diff 0.00% vs GUIMaker. Above its own API floor `floor-wgpu23-vulkan`: -21 ms startup, +0.00 pp CPU, +0 presents, +35.8 MB RSS, +7.7 MB GPU. |
| egui-wgpu | 0.07 [0.02..0.09] | tid 24016 nvoglv64.dll (driver) | 15 [15..15] | measured against GUIMaker; idle CPU 0.03% (+0.02 pp vs GUIMaker); 15 presents (+13 vs GUIMaker); RSS 324.2 MB (+102.5 MB vs GUIMaker); startup 494 ms (-11 ms); GPU 79.9 MB (-16.1 MB); pixel diff 14.48% vs GUIMaker. Above its own API floor `floor-wgpu22-vulkan`: -27 ms startup, +0.01 pp CPU, +13 presents, +139.4 MB RSS, -8.5 MB GPU. |
| iced | 0.02 [0.00..0.04] | tid 17696 main (guimaker-compare-iced.exe) | 3 [3..3] † | measured against GUIMaker; idle CPU 0.01% (+0.00 pp vs GUIMaker); 3 presents (+1 vs GUIMaker); RSS 210.0 MB (-11.7 MB vs GUIMaker); startup 524 ms (+20 ms); GPU 71.5 MB (-24.6 MB); pixel diff 13.22% vs GUIMaker. Above its own API floor `floor-wgpu22-vulkan`: +3 ms startup, -0.01 pp CPU, +1 presents, +25.1 MB RSS, -16.9 MB GPU. |
| imgui | 0.00 [0.00..0.02] | tid 26512 nvoglv64.dll (driver) | 2 [2..2] † | measured against GUIMaker; idle CPU 0.01% (+0.01 pp vs GUIMaker); 2 presents (+0 vs GUIMaker); RSS 189.0 MB (-32.7 MB vs GUIMaker); startup 532 ms (+28 ms); GPU 272.3 MB (+176.3 MB); pixel diff 24.61% vs GUIMaker. Above its own API floor `floor-wgpu-vulkan`: -2 ms startup, +0.00 pp CPU, +0 presents, +2.6 MB RSS, +0.0 MB GPU. |
| **floor-wgpu23-vulkan** (floor) | 0.02 [0.00..0.07] | tid 28324 main (floor-wgpu23-vulkan.exe) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 185.9 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu22-vulkan** (floor) | 0.02 [0.00..0.07] | tid 19036 main (floor-wgpu22-vulkan.exe) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.01%, n/a presents, RSS 184.8 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu-vulkan** (floor) | 0.00 [0.00..0.02] | tid 20672 main (floor-wgpu-vulkan.exe) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.01%, n/a presents, RSS 186.4 MB, pixel diff 94.48% vs GUIMaker. |

#### DX12 / wgpu - idle 6 s

| App | Startup ms | Idle CPU % | Presents | RSS MB | GPU MB | Pixel diff % | Reason |
|---|---|---|---|---|---|---|---|
| guimaker | 709 [685..736] | 0.00 [0.00..0.00] | 2 [2..7] † | 164.9 [160.8..167.9] | 101.6 [101.6..101.7] | 0.00 [0.00..0.18] | not the winner (imgui wins); idle CPU 0.00%; 2 presents; RSS 164.9 MB; startup 709 ms; GPU 101.6 MB; pixel diff 0.00% vs GUIMaker; imgui wins with idle 0.00% and 2 presents. Above its own API floor `floor-wgpu23-dx12`: +240 ms startup, +0.00 pp CPU, +0 presents, +30.5 MB RSS, -240.0 MB GPU. |
| egui-wgpu | not measured | not measured | not measured | not measured | not measured | not measured | rejected by the floor check: median startup 408 ms is more than 10 % below the fastest run of its floor `floor-wgpu22-dx12` (457 ms on dx12): the app's startup is external (PresentMon) while the floor's is its own clock, measured in another session (20261129T152723Z); re-measure the floor in the app's session before comparing. |
| iced | 591 [587..592] | 0.00 [0.00..0.00] | 3 [3..3] † | 203.0 [202.7..203.3] | 329.2 [329.2..329.2] | 13.22 [13.22..13.22] | measured against GUIMaker; idle CPU 0.00% (+0.00 pp vs GUIMaker); 3 presents (+1 vs GUIMaker); RSS 203.0 MB (+38.1 MB vs GUIMaker); startup 591 ms (-118 ms); GPU 329.2 MB (+227.6 MB); pixel diff 13.22% vs GUIMaker. Above its own API floor `floor-wgpu22-dx12`: +129 ms startup, -0.03 pp CPU, +1 presents, +71.0 MB RSS, -12.4 MB GPU. |
| imgui | 505 [502..569] | 0.00 [0.00..0.03] | 2 [2..2] † | 214.9 [214.7..216.5] | 218.1 [213.9..222.2] | 24.64 [24.61..24.64] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.00% (+0.00 pp vs GUIMaker); 2 presents (+0 vs GUIMaker); RSS 214.9 MB (+50.0 MB vs GUIMaker); startup 505 ms (-204 ms); GPU 218.1 MB (+116.4 MB); pixel diff 24.64% vs GUIMaker. Above its own API floor `floor-wgpu-dx12`: +14 ms startup, +0.00 pp CPU, +0 presents, +9.5 MB RSS, +4.2 MB GPU. |
| **floor-wgpu23-dx12** (floor) | 469 [456..508] | 0.00 [0.00..0.03] | 2 [2..2] † | 134.4 [134.1..142.6] | 341.6 [341.6..341.6] | 94.48 [94.47..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 134.4 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu22-dx12** (floor) | 462 [457..543] | 0.03 [0.00..0.03] | 2 [2..2] † | 132.0 [131.8..141.5] | 341.6 [341.6..341.6] | 94.48 [94.47..94.48] | raw-API floor (clear-only, no UI or text); idle 0.03%, n/a presents, RSS 132.0 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu-dx12** (floor) | 491 [476..525] | 0.00 [0.00..0.03] | 2 [2..2] † | 205.5 [205.4..213.7] | 213.9 [213.9..213.9] | 94.48 [94.47..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 205.5 MB, pixel diff 94.48% vs GUIMaker. |

#### DX12 / wgpu - idle 30 s tail (top thread named)

| App | Tail CPU % | Tail top thread | Presents | Reason |
|---|---|---|---|---|
| guimaker | 0.00 [0.00..0.02] | tid 17228 main (guimaker-compare-guimaker.exe) | 3 [3..23] † | not the winner (imgui wins); idle CPU 0.01%; 3 presents; RSS 164.1 MB; startup 682 ms; GPU 101.9 MB; pixel diff 0.00% vs GUIMaker; imgui wins with idle 0.00% and 2 presents. Above its own API floor `floor-wgpu23-dx12`: +222 ms startup, +0.00 pp CPU, +1 presents, +29.9 MB RSS, -240.0 MB GPU. |
| egui-wgpu | 0.00 [0.00..0.00] | tid 20184 main (guimaker-compare-egui-wgpu.exe) | 7 [7..7] | measured against GUIMaker; idle CPU 0.00% (-0.01 pp vs GUIMaker); 7 presents (+4 vs GUIMaker); RSS 239.2 MB (+75.2 MB vs GUIMaker); startup 423 ms (-259 ms); GPU 343.9 MB (+242.0 MB); pixel diff 14.47% vs GUIMaker. Above its own API floor `floor-wgpu22-dx12`: -30 ms startup, +0.00 pp CPU, +5 presents, +107.4 MB RSS, +2.1 MB GPU. |
| iced | 0.00 [0.00..0.00] | tid 3896 main (guimaker-compare-iced.exe) | 3 [3..3] † | measured against GUIMaker; idle CPU 0.00% (-0.01 pp vs GUIMaker); 3 presents (+0 vs GUIMaker); RSS 202.9 MB (+38.9 MB vs GUIMaker); startup 593 ms (-89 ms); GPU 329.2 MB (+227.3 MB); pixel diff 13.25% vs GUIMaker. Above its own API floor `floor-wgpu22-dx12`: +139 ms startup, +0.00 pp CPU, +1 presents, +71.1 MB RSS, -12.7 MB GPU. |
| imgui | 0.00 [0.00..0.04] | tid 28676 main (guimaker-compare-imgui.exe) | 2 [2..2] † | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.00% (-0.01 pp vs GUIMaker); 2 presents (-1 vs GUIMaker); RSS 208.6 MB (+44.6 MB vs GUIMaker); startup 492 ms (-190 ms); GPU 214.1 MB (+112.2 MB); pixel diff 24.61% vs GUIMaker. Above its own API floor `floor-wgpu-dx12`: +19 ms startup, -0.01 pp CPU, +0 presents, +3.3 MB RSS, +0.0 MB GPU. |
| **floor-wgpu23-dx12** (floor) | 0.02 [0.00..0.04] | tid 17428 main (floor-wgpu23-dx12.exe) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.01%, n/a presents, RSS 134.1 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu22-dx12** (floor) | 0.00 [0.00..0.04] | tid 27488 main (floor-wgpu22-dx12.exe) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 131.9 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu-dx12** (floor) | 0.02 [0.00..0.02] | tid 23768 main (floor-wgpu-dx12.exe) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.01%, n/a presents, RSS 205.3 MB, pixel diff 94.48% vs GUIMaker. |

#### OpenGL - idle 6 s

| App | Startup ms | Idle CPU % | Presents | RSS MB | GPU MB | Pixel diff % | Reason |
|---|---|---|---|---|---|---|---|
| guimaker | 447 [437..504] | 0.09 [0.06..0.09] | 2 [2..2] † | 152.9 [152.3..153.3] | 72.8 [72.8..72.8] | 0.00 [0.00..0.00] | not the winner (slint wins); idle CPU 0.09%; 2 presents; RSS 152.9 MB; startup 447 ms; GPU 72.8 MB; pixel diff 0.00% vs GUIMaker; slint wins with idle 0.00% and 1 presents. Above its own API floor `floor-wgpu23-gl`: +181 ms startup, +0.09 pp CPU, +0 presents, +26.1 MB RSS, +6.9 MB GPU. |
| egui | 249 [232..258] | 0.00 [0.00..0.03] | 5 [5..6] † | 135.6 [135.4..135.7] | 58.5 [58.5..58.5] | 14.48 [14.43..14.48] | measured against GUIMaker; idle CPU 0.00% (-0.09 pp vs GUIMaker); 5 presents (+3 vs GUIMaker); RSS 135.6 MB (-17.3 MB vs GUIMaker); startup 249 ms (-198 ms); GPU 58.5 MB (-14.2 MB); pixel diff 14.48% vs GUIMaker. Above its own API floor `floor-glow`: +66 ms startup, +0.00 pp CPU, +3 presents, +23.0 MB RSS, +1.6 MB GPU. |
| slint | 259 [254..292] | 0.00 [0.00..0.03] | 1 [1..1] † | 132.6 [132.3..134.0] | 62.6 [62.4..62.6] | 38.01 [38.01..38.01] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.00% (-0.09 pp vs GUIMaker); 1 presents (-1 vs GUIMaker); RSS 132.6 MB (-20.3 MB vs GUIMaker); startup 259 ms (-188 ms); GPU 62.6 MB (-10.2 MB); pixel diff 38.01% vs GUIMaker. Above its own API floor `floor-glow`: +76 ms startup, +0.00 pp CPU, -1 presents, +20.0 MB RSS, +5.6 MB GPU. |
| **floor-wgpu23-gl** (floor) | 265 [253..291] | 0.00 [0.00..0.03] | 2 [2..2] † | 126.8 [126.6..128.9] | 65.9 [65.9..65.9] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 126.8 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-glow** (floor) | 183 [176..309] | 0.00 [0.00..0.03] | 2 [2..2] † | 112.7 [112.6..112.9] | 57.0 [57.0..57.0] | 20.07 [20.07..20.07] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 112.7 MB, pixel diff 20.07% vs GUIMaker. |

#### OpenGL - idle 30 s tail (top thread named)

| App | Tail CPU % | Tail top thread | Presents | Reason |
|---|---|---|---|---|
| guimaker | 0.00 [0.00..0.00] | tid 29116 main (guimaker-compare-guimaker.exe) | 3 [3..4] † | not the winner (slint wins); idle CPU 0.00%; 3 presents; RSS 158.3 MB; startup 435 ms; GPU 79.1 MB; pixel diff 0.00% vs GUIMaker; slint wins with idle 0.01% and 1 presents. Above its own API floor `floor-wgpu23-gl`: +174 ms startup, -0.02 pp CPU, +1 presents, +31.7 MB RSS, +13.2 MB GPU. |
| egui | 0.04 [0.04..0.06] | tid 37636 nvoglv64.dll (driver) | 5 [5..5] † | measured against GUIMaker; idle CPU 0.01% (+0.01 pp vs GUIMaker); 5 presents (+2 vs GUIMaker); RSS 135.6 MB (-22.7 MB vs GUIMaker); startup 240 ms (-195 ms); GPU 58.5 MB (-20.5 MB); pixel diff 14.48% vs GUIMaker. Above its own API floor `floor-glow`: +61 ms startup, -0.01 pp CPU, +3 presents, +22.7 MB RSS, +1.6 MB GPU. |
| slint | 0.04 [0.04..0.06] | tid 31288 nvoglv64.dll (driver) | 1 [1..1] † | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.01% (+0.01 pp vs GUIMaker); 1 presents (-2 vs GUIMaker); RSS 132.5 MB (-25.8 MB vs GUIMaker); startup 255 ms (-180 ms); GPU 62.6 MB (-16.5 MB); pixel diff 38.01% vs GUIMaker. Above its own API floor `floor-glow`: +76 ms startup, -0.00 pp CPU, -1 presents, +19.6 MB RSS, +5.6 MB GPU. |
| **floor-wgpu23-gl** (floor) | 0.07 [0.04..0.08] | tid 20304 nvoglv64.dll (driver) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.02%, n/a presents, RSS 126.6 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-glow** (floor) | 0.06 [0.04..0.08] | tid 35800 nvoglv64.dll (driver) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.02%, n/a presents, RSS 112.9 MB, pixel diff 20.07% vs GUIMaker. |

### Overhead above each library's own API floor (idle 6 s)

Each app minus the clear-only floor built with the **same wgpu (or glow) version**. A negative delta is measurement noise, not a win.

#### Vulkan / wgpu

| App | Own floor | Δ Startup ms | Δ Idle CPU pp | Δ Presents | Δ RSS MB | Δ GPU MB |
|---|---|---|---|---|---|---|
| guimaker | `floor-wgpu23-vulkan` | -5 | -0.03 | +0 | +35.8 | +18.1 |
| egui-wgpu | `floor-wgpu22-vulkan` | -51 | +0.00 | +13 | +139.5 | -10.4 |
| iced | `floor-wgpu22-vulkan` | +11 | -0.03 | +1 | +25.2 | -18.8 |
| imgui | `floor-wgpu-vulkan` | +3 | +0.03 | +0 | +2.4 | +4.2 |

#### DX12 / wgpu

| App | Own floor | Δ Startup ms | Δ Idle CPU pp | Δ Presents | Δ RSS MB | Δ GPU MB |
|---|---|---|---|---|---|---|
| guimaker | `floor-wgpu23-dx12` | +240 | +0.00 | +0 | +30.5 | -240.0 |
| egui-wgpu | `floor-wgpu22-dx12` | not measured | not measured | not measured | not measured | not measured |
| iced | `floor-wgpu22-dx12` | +129 | -0.03 | +1 | +71.0 | -12.4 |
| imgui | `floor-wgpu-dx12` | +14 | +0.00 | +0 | +9.5 | +4.2 |

#### OpenGL

| App | Own floor | Δ Startup ms | Δ Idle CPU pp | Δ Presents | Δ RSS MB | Δ GPU MB |
|---|---|---|---|---|---|---|
| guimaker | `floor-wgpu23-gl` | +181 | +0.09 | +0 | +26.1 | +6.9 |
| egui | `floor-glow` | +66 | +0.00 | +3 | +23.0 | +1.6 |
| slint | `floor-glow` | +76 | +0.00 | -1 | +20.0 | +5.6 |

† PresentMon emitted no per-frame row for a single startup present presented while the window was still hidden (the engine's first frame, and the clear-only floors' one present), so those cells show the app's own frame count; the JSON records `frames_source: self`. The interactive tables are PresentMon counts.

### Raw-API floor (clear only, no UI/text)

| Floor | Tier | Runtime | Startup ms | Idle CPU % | Presents | RSS MB | GPU MB | Pixel diff % | Reason |
|---|---|---|---|---|---|---|---|---|---|
| `floor-wgpu23-vulkan` | vulkan | wgpu 23.0.1 | 524 [514..545] | 0.03 [0.00..0.03] | 2 [2..2] † | 186.2 [186.0..186.3] | 83.9 [77.7..109.0] | 94.48 [94.47..94.48] | raw-API floor (clear-only, no UI or text); idle 0.03%, n/a presents, RSS 186.2 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu23-dx12` | dx12 | wgpu 23.0.1 | 469 [456..508] | 0.00 [0.00..0.03] | 2 [2..2] † | 134.4 [134.1..142.6] | 341.6 [341.6..341.6] | 94.48 [94.47..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 134.4 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu23-gl` | gl | wgpu 23.0.1 | 265 [253..291] | 0.00 [0.00..0.03] | 2 [2..2] † | 126.8 [126.6..128.9] | 65.9 [65.9..65.9] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 126.8 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu22-vulkan` | vulkan | wgpu 22.1.0 | 524 [516..531] | 0.03 [0.00..0.09] | 2 [2..2] † | 184.8 [184.7..184.9] | 90.3 [75.7..98.6] | 94.48 [94.47..94.48] | raw-API floor (clear-only, no UI or text); idle 0.03%, n/a presents, RSS 184.8 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu22-dx12` | dx12 | wgpu 22.1.0 | 462 [457..543] | 0.03 [0.00..0.03] | 2 [2..2] † | 132.0 [131.8..141.5] | 341.6 [341.6..341.6] | 94.48 [94.47..94.48] | raw-API floor (clear-only, no UI or text); idle 0.03%, n/a presents, RSS 132.0 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu22-gl` | gl | wgpu 22.1.0 | not measured | not measured | not measured | not measured | not measured | not measured | not measured in this session. |
| `floor-wgpu-vulkan` | vulkan | wgpu 29.0.4 | 532 [519..565] | 0.00 [0.00..0.03] | 2 [2..2] † | 186.8 [186.8..187.0] | 267.9 [261.6..280.5] | 94.48 [94.46..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 186.8 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu-dx12` | dx12 | wgpu 29.0.4 | 491 [476..525] | 0.00 [0.00..0.03] | 2 [2..2] † | 205.5 [205.4..213.7] | 213.9 [213.9..213.9] | 94.48 [94.47..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 205.5 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu-gl` | gl | wgpu 29.0.4 | not measured | not measured | not measured | not measured | not measured | not measured | not measured in this session. |
| `floor-glow` | gl | glow 0.13.1 | 183 [176..309] | 0.00 [0.00..0.03] | 2 [2..2] † | 112.7 [112.6..112.9] | 57.0 [57.0..57.0] | 20.07 [20.07..20.07] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 112.7 MB, pixel diff 20.07% vs GUIMaker. |

### Floor check

No app may start below its own raw-API floor (same tier, same wgpu/glow version). A cell whose median startup is more than 10 % below the fastest run of its floor means the app's clock starts too late; it is not a win. Such a cell is rejected: it is listed here and never enters a table or a winner. The 10 % is measured, not chosen: the same GUIMaker binary's median startup spans 485..520 ms across the scenarios of one session. The floors create instance, window, surface, adapter and device in sequence, so an engine that overlaps them (GUIMaker's GPU probe thread) may land inside that band, never far below it.

| Scenario | Tier | App | Rejected because |
|---|---|---|---|
| idle6 | dx12 | egui-wgpu | median startup 408 ms is more than 10 % below the fastest run of its floor `floor-wgpu22-dx12` (457 ms on dx12): the app's startup is external (PresentMon) while the floor's is its own clock, measured in another session (20261129T152723Z); re-measure the floor in the app's session before comparing |

### Best backend per library on this OS

Chosen from each library's idle-6 s cells on every measured tier. One rule picks every winner (each scenario/tier table and each library's best backend), from the candidates' medians: keep the candidates within the noise band of the lowest value on each key in turn - presents (band 0), CPU % (band 0.05 pp), startup (band 5 %), RSS (band 1 %), GPU memory (band 1 %). The first sole survivor wins; if several survive every key, the lowest median startup wins. A missing value never survives a key that another candidate measured.

| App | Best tier | Idle CPU % | Presents | Startup ms | RSS MB | Reason |
|---|---|---|---|---|---|---|
| `guimaker` | vulkan | 0.00 [0.00..0.03] | 2 [2..2] † | 520 [498..888] | 222.0 [221.1..222.9] | best of the measured tiers (vulkan, dx12, gl) by the one rule (PROTOCOL.md section 4.1); chosen from the JSON. |
| `egui` | gl | 0.00 [0.00..0.03] | 5 [5..6] † | 249 [232..258] | 135.6 [135.4..135.7] | best of the measured tiers (gl) by the one rule (PROTOCOL.md section 4.1); chosen from the JSON. |
| `egui-wgpu` | vulkan | 0.03 [0.00..0.06] | 15 [15..15] | 473 [470..477] | 324.2 [324.1..324.3] | best of the measured tiers (vulkan) by the one rule (PROTOCOL.md section 4.1); chosen from the JSON. Not a candidate: dx12 (rejected by the floor check). |
| `iced` | vulkan | 0.00 [0.00..0.00] | 3 [3..3] † | 536 [527..551] | 209.9 [209.7..210.2] | best of the measured tiers (vulkan, dx12) by the one rule (PROTOCOL.md section 4.1); chosen from the JSON. |
| `slint` | gl | 0.00 [0.00..0.03] | 1 [1..1] † | 259 [254..292] | 132.6 [132.3..134.0] | best of the measured tiers (gl) by the one rule (PROTOCOL.md section 4.1); chosen from the JSON. |
| `imgui` | dx12 | 0.00 [0.00..0.03] | 2 [2..2] † | 505 [502..569] | 214.9 [214.7..216.5] | best of the measured tiers (vulkan, dx12) by the one rule (PROTOCOL.md section 4.1); chosen from the JSON. |
| `floor-wgpu23-vulkan` | vulkan | 0.03 [0.00..0.03] | 2 [2..2] † | 524 [514..545] | 186.2 [186.0..186.3] | floor measured only on vulkan. |
| `floor-wgpu23-dx12` | dx12 | 0.00 [0.00..0.03] | 2 [2..2] † | 469 [456..508] | 134.4 [134.1..142.6] | floor measured only on dx12. |
| `floor-wgpu23-gl` | gl | 0.00 [0.00..0.03] | 2 [2..2] † | 265 [253..291] | 126.8 [126.6..128.9] | floor measured only on gl. |
| `floor-wgpu22-vulkan` | vulkan | 0.03 [0.00..0.09] | 2 [2..2] † | 524 [516..531] | 184.8 [184.7..184.9] | floor measured only on vulkan. |
| `floor-wgpu22-dx12` | dx12 | 0.03 [0.00..0.03] | 2 [2..2] † | 462 [457..543] | 132.0 [131.8..141.5] | floor measured only on dx12. |
| `floor-wgpu22-gl` | not measured | not measured | not measured | not measured | not measured | not measured. |
| `floor-wgpu-vulkan` | vulkan | 0.00 [0.00..0.03] | 2 [2..2] † | 532 [519..565] | 186.8 [186.8..187.0] | floor measured only on vulkan. |
| `floor-wgpu-dx12` | dx12 | 0.00 [0.00..0.03] | 2 [2..2] † | 491 [476..525] | 205.5 [205.4..213.7] | floor measured only on dx12. |
| `floor-wgpu-gl` | not measured | not measured | not measured | not measured | not measured | not measured. |
| `floor-glow` | gl | 0.00 [0.00..0.03] | 2 [2..2] † | 183 [176..309] | 112.7 [112.6..112.9] | floor measured only on gl. |

### Interactive scenarios (tier vulkan)

Every interactive row is listed; no scenario is cherry-picked.

#### Body hover sweep (6 s)

| App | CPU % | Presents | RSS MB | Pixel diff % | Reason |
|---|---|---|---|---|---|
| guimaker | 0.09 [0.00..0.12] | 15 [7..15] | 222.2 [221.6..227.3] | 0.00 [0.00..0.00] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.09%; 15 presents; RSS 222.2 MB; startup 489 ms; GPU 96.0 MB; pixel diff 0.00% vs GUIMaker. |
| egui-wgpu | 1.08 [0.88..1.09] | 800 [792..800] | 326.5 [326.3..326.9] | 14.48 [14.48..14.48] | measured against GUIMaker; idle CPU 1.08% (+0.99 pp vs GUIMaker); 800 presents (+785 vs GUIMaker); RSS 326.5 MB (+104.3 MB vs GUIMaker); startup 482 ms (-7 ms); GPU 86.4 MB (-9.6 MB); pixel diff 14.48% vs GUIMaker. |
| iced | 0.76 [0.65..0.91] | 580 [580..585] | 210.5 [210.2..210.7] | 13.26 [13.26..13.26] | measured against GUIMaker; idle CPU 0.76% (+0.67 pp vs GUIMaker); 580 presents (+565 vs GUIMaker); RSS 210.5 MB (-11.7 MB vs GUIMaker); startup 536 ms (+47 ms); GPU 78.0 MB (-18.1 MB); pixel diff 13.26% vs GUIMaker. |
| imgui | 0.83 [0.63..0.86] | 586 [578..586] | 190.1 [190.0..190.2] | 24.64 [24.64..24.64] | measured against GUIMaker; idle CPU 0.83% (+0.74 pp vs GUIMaker); 586 presents (+571 vs GUIMaker); RSS 190.1 MB (-32.1 MB vs GUIMaker); startup 515 ms (+26 ms); GPU 278.6 MB (+182.6 MB); pixel diff 24.64% vs GUIMaker. |

#### Button hover (6 s)

| App | CPU % | Presents | RSS MB | Pixel diff % | Reason |
|---|---|---|---|---|---|
| guimaker | 0.06 [0.00..0.09] | 12 [12..13] | 222.6 [222.3..223.6] | 0.00 [0.00..0.00] | not the winner (imgui wins); idle CPU 0.06%; 12.00 presents; RSS 222.6 MB; startup 485 ms; GPU 102.3 MB; pixel diff 0.00% vs GUIMaker; imgui wins with idle 0.00% and 2 presents. |
| egui-wgpu | 0.00 [0.00..0.03] | 15 [15..15] | 323.8 [323.7..324.2] | 14.85 [14.85..14.85] | measured against GUIMaker; idle CPU 0.00% (-0.06 pp vs GUIMaker); 15 presents (+3 vs GUIMaker); RSS 323.8 MB (+101.3 MB vs GUIMaker); startup 484 ms (-1 ms); GPU 86.4 MB (-15.9 MB); pixel diff 14.85% vs GUIMaker. |
| iced | 0.00 [0.00..0.03] | 3 [3..4] † | 210.0 [209.9..210.4] | 13.59 [13.55..13.59] | measured against GUIMaker; idle CPU 0.00% (-0.06 pp vs GUIMaker); 3 presents (-9 vs GUIMaker); RSS 210.0 MB (-12.6 MB vs GUIMaker); startup 550 ms (+65 ms); GPU 71.5 MB (-30.8 MB); pixel diff 13.59% vs GUIMaker. |
| imgui | 0.00 [0.00..0.03] | 2 [2..2] † | 189.0 [189.0..189.4] | 24.96 [24.96..24.96] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.00% (-0.06 pp vs GUIMaker); 2 presents (-10 vs GUIMaker); RSS 189.0 MB (-33.5 MB vs GUIMaker); startup 533 ms (+48 ms); GPU 274.4 MB (+172.1 MB); pixel diff 24.96% vs GUIMaker. |

#### Typing at 10 chars/s after a real click (10 s)

| App | CPU % | Presents | RSS MB | Typing chars | Pixel diff % | Reason |
|---|---|---|---|---|---|---|
| guimaker | 0.23 [0.21..0.36] | 200 [200..200] | 225.5 [225.4..226.9] | 58 [58..58] | 0.00 [0.00..0.00] | not the winner (iced wins); idle CPU 0.23%; 200.00 presents; RSS 225.5 MB; startup 494 ms; GPU 95.8 MB; pixel diff 0.00% vs GUIMaker; iced wins with idle 0.15% and 119 presents. |
| egui-wgpu | 0.41 [0.32..0.55] | 419 [419..421] | 327.4 [327.1..327.5] | 58 [58..58] | 15.64 [15.64..15.64] | measured against GUIMaker; idle CPU 0.41% (+0.18 pp vs GUIMaker); 419 presents (+219 vs GUIMaker); RSS 327.4 MB (+101.8 MB vs GUIMaker); startup 487 ms (-7 ms); GPU 79.9 MB (-15.9 MB); pixel diff 15.64% vs GUIMaker. |
| iced | 0.15 [0.10..0.19] | 119 [119..120] | 211.4 [211.3..211.8] | 58 [58..58] | 13.37 [13.37..13.37] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.15% (-0.09 pp vs GUIMaker); 119 presents (-81 vs GUIMaker); RSS 211.4 MB (-14.1 MB vs GUIMaker); startup 546 ms (+52 ms); GPU 71.5 MB (-24.3 MB); pixel diff 13.37% vs GUIMaker. |
| imgui | 0.31 [0.11..0.44] | 119 [119..119] | 190.7 [190.3..190.7] | 58 [58..58] | 24.90 [24.90..24.90] | measured against GUIMaker; idle CPU 0.31% (+0.07 pp vs GUIMaker); 119 presents (-81 vs GUIMaker); RSS 190.7 MB (-34.8 MB vs GUIMaker); startup 522 ms (+28 ms); GPU 270.0 MB (+174.2 MB); pixel diff 24.90% vs GUIMaker. |

#### Resize (8 s)

| App | CPU % | Presents | RSS MB | Pixel diff % | Reason |
|---|---|---|---|---|---|
| guimaker | 0.08 [0.02..0.21] | 8 [7..14] | 230.5 [230.1..235.3] | 0.00 [0.00..0.00] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.08%; 8 presents; RSS 230.5 MB; startup 498 ms; GPU 108.9 MB; pixel diff 0.00% vs GUIMaker. |
| egui-wgpu | 0.21 [0.18..0.49] | 222 [214..229] | 325.7 [324.7..326.6] | 14.95 [14.95..14.95] | measured against GUIMaker; idle CPU 0.21% (+0.12 pp vs GUIMaker); 222 presents (+214 vs GUIMaker); RSS 325.7 MB (+95.2 MB vs GUIMaker); startup 492 ms (-5 ms); GPU 88.7 MB (-20.3 MB); pixel diff 14.95% vs GUIMaker. |
| iced | 0.14 [0.08..0.27] | 15 [15..15] † | 218.1 [217.8..218.2] | 15.15 [15.15..15.15] | measured against GUIMaker; idle CPU 0.14% (+0.06 pp vs GUIMaker); 15 presents (+7 vs GUIMaker); RSS 218.1 MB (-12.4 MB vs GUIMaker); startup 541 ms (+43 ms); GPU 86.5 MB (-22.4 MB); pixel diff 15.15% vs GUIMaker. |
| imgui | 0.10 [0.06..0.29] | 8 [8..8] † | 197.0 [196.9..197.4] | 25.93 [25.93..26.17] | measured against GUIMaker; idle CPU 0.10% (+0.02 pp vs GUIMaker); 8 presents (+0 vs GUIMaker); RSS 197.0 MB (-33.5 MB vs GUIMaker); startup 555 ms (+58 ms); GPU 281.0 MB (+172.1 MB); pixel diff 25.93% vs GUIMaker. |

#### Open + close a menu (8 s)

| App | CPU % | Presents | RSS MB | Pixel diff % | Reason |
|---|---|---|---|---|---|
| guimaker | 0.05 [0.00..0.12] | 46 [46..53] | 225.1 [222.5..227.6] | 0.00 [0.00..0.00] | not the winner (imgui wins); idle CPU 0.05%; 46 presents; RSS 225.1 MB; startup 486 ms; GPU 102.3 MB; pixel diff 0.00% vs GUIMaker; imgui wins with idle 0.02% and 6 presents. |
| egui-wgpu | 0.02 [0.00..0.06] | 46 [38..46] | 324.0 [323.9..324.2] | 14.81 [14.81..14.81] | measured against GUIMaker; idle CPU 0.02% (-0.03 pp vs GUIMaker); 46 presents (+0 vs GUIMaker); RSS 324.0 MB (+98.9 MB vs GUIMaker); startup 485 ms (-1 ms); GPU 86.4 MB (-15.9 MB); pixel diff 14.81% vs GUIMaker. |
| iced | 0.00 [0.00..0.04] | 8 [8..8] † | 210.7 [210.4..211.0] | 13.56 [13.56..13.56] | measured against GUIMaker; idle CPU 0.00% (-0.05 pp vs GUIMaker); 8 presents (-38 vs GUIMaker); RSS 210.7 MB (-14.4 MB vs GUIMaker); startup 546 ms (+60 ms); GPU 71.5 MB (-30.8 MB); pixel diff 13.56% vs GUIMaker. |
| imgui | 0.02 [0.00..0.02] | 6 [6..6] † | 189.7 [189.5..189.9] | 24.97 [24.97..24.97] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.02% (-0.03 pp vs GUIMaker); 6 presents (-40 vs GUIMaker); RSS 189.7 MB (-35.4 MB vs GUIMaker); startup 537 ms (+51 ms); GPU 274.4 MB (+172.1 MB); pixel diff 24.97% vs GUIMaker. |

### Not measured in this session

`floor-wgpu22-gl`, `floor-wgpu-gl` - no JSON for those apps. Nothing is omitted silently.

<!-- PHASE9D-PERFORMANCE:END -->
