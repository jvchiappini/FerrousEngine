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
| Measured | 2026-11-29T15:59:35+00:00 .. 2026-11-29T23:36:58+00:00 |
| Sessions | `20261129T152723Z`, `20261129T203000Z`, `20261130T003000Z`, `20261130T013000Z` |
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
| guimaker | 489 [474..513] | 0.00 [0.00..0.00] | 2 [2..2] † | 221.4 [220.5..221.8] | 93.8 [93.8..93.8] | 0.00 [0.00..0.00] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.00%; 2 presents; RSS 221.4 MB; startup 489 ms; GPU 93.8 MB; pixel diff 0.00% vs GUIMaker. Above its own API floor `floor-wgpu23-vulkan`: -12 ms startup, +0.00 pp CPU, +0 presents, +35.0 MB RSS, +16.1 MB GPU. |
| egui-wgpu | 484 [467..493] | 0.00 [0.00..0.03] | 15 [15..15] | 324.1 [323.9..324.3] | 79.9 [79.9..79.9] | 14.48 [14.43..14.48] | measured against GUIMaker; idle CPU 0.00% (+0.00 pp vs GUIMaker); 15 presents (+13 vs GUIMaker); RSS 324.1 MB (+102.7 MB vs GUIMaker); startup 484 ms (-5 ms); GPU 79.9 MB (-13.9 MB); pixel diff 14.48% vs GUIMaker. Above its own API floor `floor-wgpu22-vulkan`: -23 ms startup, +0.00 pp CPU, +13 presents, +139.3 MB RSS, +0.0 MB GPU. |
| iced | 533 [531..540] | 0.00 [0.00..0.06] | 3 [3..3] † | 210.0 [209.9..210.1] | 71.5 [71.5..71.5] | 13.22 [13.22..13.22] | measured against GUIMaker; idle CPU 0.00% (+0.00 pp vs GUIMaker); 3 presents (+1 vs GUIMaker); RSS 210.0 MB (-11.4 MB vs GUIMaker); startup 533 ms (+44 ms); GPU 71.5 MB (-22.3 MB); pixel diff 13.22% vs GUIMaker. Above its own API floor `floor-wgpu22-vulkan`: +26 ms startup, +0.00 pp CPU, +1 presents, +25.2 MB RSS, -8.4 MB GPU. |
| imgui | 524 [516..528] | 0.03 [0.00..0.09] | 2 [2..2] † | 189.4 [189.2..189.5] | 270.0 [261.6..280.5] | 24.61 [24.61..24.64] | measured against GUIMaker; idle CPU 0.03% (+0.03 pp vs GUIMaker); 2 presents (+0 vs GUIMaker); RSS 189.4 MB (-32.0 MB vs GUIMaker); startup 524 ms (+35 ms); GPU 270.0 MB (+176.2 MB); pixel diff 24.61% vs GUIMaker. Above its own API floor `floor-wgpu-vulkan`: +11 ms startup, +0.03 pp CPU, +0 presents, +2.4 MB RSS, +8.4 MB GPU. |
| **floor-wgpu23-vulkan** (floor) | 501 [496..516] | 0.00 [0.00..0.03] | 2 [2..2] † | 186.4 [186.4..186.9] | 77.7 [77.7..83.9] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 186.4 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu22-vulkan** (floor) | 507 [498..524] | 0.00 [0.00..0.06] | 2 [2..2] † | 184.9 [184.6..185.1] | 79.9 [75.7..86.1] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 184.9 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu-vulkan** (floor) | 512 [494..518] | 0.00 [0.00..0.09] | 2 [2..2] † | 187.0 [186.8..187.1] | 261.6 [261.6..267.9] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 187.0 MB, pixel diff 94.48% vs GUIMaker. |

#### Vulkan / wgpu - idle 30 s tail (top thread named)

| App | Tail CPU % | Tail top thread | Presents | Reason |
|---|---|---|---|---|
| guimaker | 0.00 [0.00..0.02] | tid 37440 main (guimaker-compare-guimaker.exe) | 2 [2..2] † | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.01%; 2 presents; RSS 220.9 MB; startup 468 ms; GPU 93.8 MB; pixel diff 0.00% vs GUIMaker. Above its own API floor `floor-wgpu23-vulkan`: -58 ms startup, +0.00 pp CPU, +0 presents, +35.0 MB RSS, +5.4 MB GPU. |
| egui-wgpu | 0.07 [0.02..0.09] | tid 24016 nvoglv64.dll (driver) | 15 [15..15] | measured against GUIMaker; idle CPU 0.03% (+0.02 pp vs GUIMaker); 15 presents (+13 vs GUIMaker); RSS 324.2 MB (+103.3 MB vs GUIMaker); startup 494 ms (+26 ms); GPU 79.9 MB (-13.9 MB); pixel diff 14.48% vs GUIMaker. Above its own API floor `floor-wgpu22-vulkan`: -27 ms startup, +0.01 pp CPU, +13 presents, +139.4 MB RSS, -8.5 MB GPU. |
| iced | 0.02 [0.00..0.04] | tid 17696 main (guimaker-compare-iced.exe) | 3 [3..3] † | measured against GUIMaker; idle CPU 0.01% (+0.00 pp vs GUIMaker); 3 presents (+1 vs GUIMaker); RSS 210.0 MB (-10.9 MB vs GUIMaker); startup 524 ms (+56 ms); GPU 71.5 MB (-22.3 MB); pixel diff 13.22% vs GUIMaker. Above its own API floor `floor-wgpu22-vulkan`: +3 ms startup, -0.01 pp CPU, +1 presents, +25.1 MB RSS, -16.9 MB GPU. |
| imgui | 0.00 [0.00..0.02] | tid 26512 nvoglv64.dll (driver) | 2 [2..2] † | measured against GUIMaker; idle CPU 0.01% (+0.01 pp vs GUIMaker); 2 presents (+0 vs GUIMaker); RSS 189.0 MB (-31.9 MB vs GUIMaker); startup 532 ms (+64 ms); GPU 272.3 MB (+178.6 MB); pixel diff 24.61% vs GUIMaker. Above its own API floor `floor-wgpu-vulkan`: -2 ms startup, +0.00 pp CPU, +0 presents, +2.6 MB RSS, +0.0 MB GPU. |
| **floor-wgpu23-vulkan** (floor) | 0.02 [0.00..0.07] | tid 28324 main (floor-wgpu23-vulkan.exe) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 185.9 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu22-vulkan** (floor) | 0.02 [0.00..0.07] | tid 19036 main (floor-wgpu22-vulkan.exe) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.01%, n/a presents, RSS 184.8 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu-vulkan** (floor) | 0.00 [0.00..0.02] | tid 20672 main (floor-wgpu-vulkan.exe) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.01%, n/a presents, RSS 186.4 MB, pixel diff 94.48% vs GUIMaker. |

#### DX12 / wgpu - idle 6 s

| App | Startup ms | Idle CPU % | Presents | RSS MB | GPU MB | Pixel diff % | Reason |
|---|---|---|---|---|---|---|---|
| guimaker | 502 [500..523] | 0.00 [0.00..0.00] | 2 [2..2] † | 162.3 [160.2..163.9] | 93.6 [93.6..93.6] | 0.00 [0.00..0.00] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.00%; 2 presents; RSS 162.3 MB; startup 502 ms; GPU 93.6 MB; pixel diff 0.00% vs GUIMaker. Above its own API floor `floor-wgpu23-dx12`: +25 ms startup, +0.00 pp CPU, +0 presents, +21.8 MB RSS, -248.0 MB GPU. |
| egui-wgpu | 418 [411..427] | 0.00 [0.00..0.00] | 7 [7..7] | 239.1 [238.9..239.2] | 343.9 [343.9..343.9] | 14.47 [14.47..14.47] | measured against GUIMaker; idle CPU 0.00% (+0.00 pp vs GUIMaker); 7 presents (+5 vs GUIMaker); RSS 239.1 MB (+76.8 MB vs GUIMaker); startup 418 ms (-84 ms); GPU 343.9 MB (+250.3 MB); pixel diff 14.47% vs GUIMaker. Above its own API floor `floor-wgpu22-dx12`: -55 ms startup, -0.03 pp CPU, +5 presents, +101.0 MB RSS, +2.3 MB GPU. |
| iced | 608 [596..614] | 0.00 [0.00..0.03] | 3 [3..3] † | 202.9 [201.1..203.0] | 329.2 [329.2..329.2] | 13.22 [13.22..13.22] | measured against GUIMaker; idle CPU 0.00% (+0.00 pp vs GUIMaker); 3 presents (+1 vs GUIMaker); RSS 202.9 MB (+40.7 MB vs GUIMaker); startup 608 ms (+106 ms); GPU 329.2 MB (+235.6 MB); pixel diff 13.22% vs GUIMaker. Above its own API floor `floor-wgpu22-dx12`: +135 ms startup, -0.03 pp CPU, +1 presents, +64.8 MB RSS, -12.4 MB GPU. |
| imgui | 511 [508..523] | 0.00 [0.00..0.03] | 2 [2..2] † | 215.0 [214.6..215.0] | 213.9 [213.9..226.4] | 24.61 [24.61..24.64] | measured against GUIMaker; idle CPU 0.00% (+0.00 pp vs GUIMaker); 2 presents (+0 vs GUIMaker); RSS 215.0 MB (+52.7 MB vs GUIMaker); startup 511 ms (+10 ms); GPU 213.9 MB (+120.2 MB); pixel diff 24.61% vs GUIMaker. Above its own API floor `floor-wgpu-dx12`: +12 ms startup, +0.00 pp CPU, +0 presents, +3.4 MB RSS, +0.0 MB GPU. |
| **floor-wgpu23-dx12** (floor) | 477 [475..478] | 0.00 [0.00..0.03] | 2 [2..2] † | 140.4 [140.4..140.5] | 341.6 [341.6..341.6] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 140.4 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu22-dx12** (floor) | 473 [470..486] | 0.03 [0.00..0.03] | 2 [2..2] † | 138.1 [138.1..138.3] | 341.6 [341.6..345.8] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.03%, n/a presents, RSS 138.1 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu-dx12** (floor) | 499 [487..520] | 0.00 [0.00..0.03] | 2 [2..2] † | 211.6 [211.5..211.8] | 213.9 [213.9..213.9] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 211.6 MB, pixel diff 94.48% vs GUIMaker. |

#### DX12 / wgpu - idle 30 s tail (top thread named)

| App | Tail CPU % | Tail top thread | Presents | Reason |
|---|---|---|---|---|
| guimaker | 0.00 [0.00..0.02] | tid 33424 main (guimaker-compare-guimaker.exe) | 2 [2..2] † | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.00%; 2 presents; RSS 162.3 MB; startup 493 ms; GPU 93.6 MB; pixel diff 0.00% vs GUIMaker. Above its own API floor `floor-wgpu23-dx12`: +33 ms startup, -0.01 pp CPU, +0 presents, +28.1 MB RSS, -248.2 MB GPU. |
| egui-wgpu | 0.00 [0.00..0.00] | tid 20184 main (guimaker-compare-egui-wgpu.exe) | 7 [7..7] | measured against GUIMaker; idle CPU 0.00% (+0.00 pp vs GUIMaker); 7 presents (+5 vs GUIMaker); RSS 239.2 MB (+76.9 MB vs GUIMaker); startup 423 ms (-70 ms); GPU 343.9 MB (+250.3 MB); pixel diff 14.47% vs GUIMaker. Above its own API floor `floor-wgpu22-dx12`: -30 ms startup, +0.00 pp CPU, +5 presents, +107.4 MB RSS, +2.1 MB GPU. |
| iced | 0.00 [0.00..0.00] | tid 3896 main (guimaker-compare-iced.exe) | 3 [3..3] † | measured against GUIMaker; idle CPU 0.00% (+0.00 pp vs GUIMaker); 3 presents (+1 vs GUIMaker); RSS 202.9 MB (+40.7 MB vs GUIMaker); startup 593 ms (+100 ms); GPU 329.2 MB (+235.6 MB); pixel diff 13.25% vs GUIMaker. Above its own API floor `floor-wgpu22-dx12`: +139 ms startup, +0.00 pp CPU, +1 presents, +71.1 MB RSS, -12.7 MB GPU. |
| imgui | 0.00 [0.00..0.04] | tid 28676 main (guimaker-compare-imgui.exe) | 2 [2..2] † | measured against GUIMaker; idle CPU 0.00% (+0.00 pp vs GUIMaker); 2 presents (+0 vs GUIMaker); RSS 208.6 MB (+46.3 MB vs GUIMaker); startup 492 ms (-2 ms); GPU 214.1 MB (+120.5 MB); pixel diff 24.61% vs GUIMaker. Above its own API floor `floor-wgpu-dx12`: +19 ms startup, -0.01 pp CPU, +0 presents, +3.3 MB RSS, +0.0 MB GPU. |
| **floor-wgpu23-dx12** (floor) | 0.02 [0.00..0.04] | tid 17428 main (floor-wgpu23-dx12.exe) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.01%, n/a presents, RSS 134.1 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu22-dx12** (floor) | 0.00 [0.00..0.04] | tid 27488 main (floor-wgpu22-dx12.exe) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 131.9 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-wgpu-dx12** (floor) | 0.02 [0.00..0.02] | tid 23768 main (floor-wgpu-dx12.exe) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.01%, n/a presents, RSS 205.3 MB, pixel diff 94.48% vs GUIMaker. |

#### OpenGL - idle 6 s

| App | Startup ms | Idle CPU % | Presents | RSS MB | GPU MB | Pixel diff % | Reason |
|---|---|---|---|---|---|---|---|
| guimaker | 401 [395..420] | 0.09 [0.06..0.15] | 2 [2..2] † | 152.5 [152.4..153.2] | 72.5 [72.5..72.5] | 0.00 [0.00..0.00] | not the winner (slint wins); idle CPU 0.09%; 2 presents; RSS 152.5 MB; startup 401 ms; GPU 72.5 MB; pixel diff 0.00% vs GUIMaker; slint wins with idle 0.00% and 2 presents. Above its own API floor `floor-wgpu23-gl`: +2 ms startup, +0.09 pp CPU, +0 presents, +19.5 MB RSS, +6.9 MB GPU. |
| egui | 220 [213..223] | 0.00 [0.00..0.00] | 5 [5..5] † | 135.5 [135.4..135.7] | 58.5 [58.5..58.5] | 14.48 [14.48..14.48] | measured against GUIMaker; idle CPU 0.00% (-0.09 pp vs GUIMaker); 5 presents (+3 vs GUIMaker); RSS 135.5 MB (-17.0 MB vs GUIMaker); startup 220 ms (-182 ms); GPU 58.5 MB (-14.0 MB); pixel diff 14.48% vs GUIMaker. Above its own API floor `floor-glow`: +40 ms startup, +0.00 pp CPU, +3 presents, +16.4 MB RSS, +1.8 MB GPU. |
| slint | 468 [463..470] | 0.00 [0.00..0.00] | 2 [2..2] † | 138.9 [138.8..139.1] | 62.4 [62.4..62.4] | 38.01 [38.01..38.01] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.00% (-0.09 pp vs GUIMaker); 2 presents (+0 vs GUIMaker); RSS 138.9 MB (-13.6 MB vs GUIMaker); startup 468 ms (+67 ms); GPU 62.4 MB (-10.2 MB); pixel diff 38.01% vs GUIMaker. Above its own API floor `floor-glow`: +288 ms startup, +0.00 pp CPU, +0 presents, +19.7 MB RSS, +5.6 MB GPU. |
| **floor-wgpu23-gl** (floor) | 400 [394..402] | 0.00 [0.00..0.03] | 2 [2..2] † | 133.0 [133.0..133.2] | 65.7 [65.7..65.7] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 133.0 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-glow** (floor) | 180 [173..185] | 0.00 [0.00..0.03] | 2 [2..2] † | 119.2 [119.1..119.4] | 56.7 [56.7..56.7] | 20.07 [20.07..20.07] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 119.2 MB, pixel diff 20.07% vs GUIMaker. |

#### OpenGL - idle 30 s tail (top thread named)

| App | Tail CPU % | Tail top thread | Presents | Reason |
|---|---|---|---|---|
| guimaker | 0.07 [0.04..0.09] | tid 2020 nvoglv64.dll (driver) | 2 [2..2] † | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.02%; 2 presents; RSS 153.0 MB; startup 394 ms; GPU 72.5 MB; pixel diff 0.00% vs GUIMaker. Above its own API floor `floor-wgpu23-gl`: +132 ms startup, +0.00 pp CPU, +0 presents, +26.3 MB RSS, +6.6 MB GPU. |
| egui | 0.04 [0.04..0.06] | tid 37636 nvoglv64.dll (driver) | 5 [5..5] † | measured against GUIMaker; idle CPU 0.01% (-0.01 pp vs GUIMaker); 5 presents (+3 vs GUIMaker); RSS 135.6 MB (-17.4 MB vs GUIMaker); startup 240 ms (-154 ms); GPU 58.5 MB (-14.0 MB); pixel diff 14.48% vs GUIMaker. Above its own API floor `floor-glow`: +61 ms startup, -0.01 pp CPU, +3 presents, +22.7 MB RSS, +1.6 MB GPU. |
| slint | 0.06 [0.04..0.06] | tid 23192 nvoglv64.dll (driver) | 2 [2..2] † | measured against GUIMaker; idle CPU 0.01% (-0.01 pp vs GUIMaker); 2 presents (+0 vs GUIMaker); RSS 138.9 MB (-14.0 MB vs GUIMaker); startup 459 ms (+65 ms); GPU 62.4 MB (-10.2 MB); pixel diff 38.01% vs GUIMaker. Above its own API floor `floor-glow`: +280 ms startup, -0.00 pp CPU, +0 presents, +26.0 MB RSS, +5.4 MB GPU. |
| **floor-wgpu23-gl** (floor) | 0.07 [0.04..0.08] | tid 20304 nvoglv64.dll (driver) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.02%, n/a presents, RSS 126.6 MB, pixel diff 94.48% vs GUIMaker. |
| **floor-glow** (floor) | 0.06 [0.04..0.08] | tid 35800 nvoglv64.dll (driver) | 2 [2..2] † | raw-API floor (clear-only, no UI or text); idle 0.02%, n/a presents, RSS 112.9 MB, pixel diff 20.07% vs GUIMaker. |

### Overhead above each library's own API floor (idle 6 s)

Each app minus the clear-only floor built with the **same wgpu (or glow) version**. A negative delta is measurement noise, not a win.

#### Vulkan / wgpu

| App | Own floor | Δ Startup ms | Δ Idle CPU pp | Δ Presents | Δ RSS MB | Δ GPU MB |
|---|---|---|---|---|---|---|
| guimaker | `floor-wgpu23-vulkan` | -12 | +0.00 | +0 | +35.0 | +16.1 |
| egui-wgpu | `floor-wgpu22-vulkan` | -23 | +0.00 | +13 | +139.3 | +0.0 |
| iced | `floor-wgpu22-vulkan` | +26 | +0.00 | +1 | +25.2 | -8.4 |
| imgui | `floor-wgpu-vulkan` | +11 | +0.03 | +0 | +2.4 | +8.4 |

#### DX12 / wgpu

| App | Own floor | Δ Startup ms | Δ Idle CPU pp | Δ Presents | Δ RSS MB | Δ GPU MB |
|---|---|---|---|---|---|---|
| guimaker | `floor-wgpu23-dx12` | +25 | +0.00 | +0 | +21.8 | -248.0 |
| egui-wgpu | `floor-wgpu22-dx12` | -55 | -0.03 | +5 | +101.0 | +2.3 |
| iced | `floor-wgpu22-dx12` | +135 | -0.03 | +1 | +64.8 | -12.4 |
| imgui | `floor-wgpu-dx12` | +12 | +0.00 | +0 | +3.4 | +0.0 |

#### OpenGL

| App | Own floor | Δ Startup ms | Δ Idle CPU pp | Δ Presents | Δ RSS MB | Δ GPU MB |
|---|---|---|---|---|---|---|
| guimaker | `floor-wgpu23-gl` | +2 | +0.09 | +0 | +19.5 | +6.9 |
| egui | `floor-glow` | +40 | +0.00 | +3 | +16.4 | +1.8 |
| slint | `floor-glow` | +288 | +0.00 | +0 | +19.7 | +5.6 |

† PresentMon emitted no per-frame row for a single startup present presented while the window was still hidden (the engine's first frame, and the clear-only floors' one present), so those cells show the app's own frame count; the JSON records `frames_source: self`. The interactive tables are PresentMon counts.

### Raw-API floor (clear only, no UI/text)

| Floor | Tier | Runtime | Startup ms | Idle CPU % | Presents | RSS MB | GPU MB | Pixel diff % | Reason |
|---|---|---|---|---|---|---|---|---|---|
| `floor-wgpu23-vulkan` | vulkan | wgpu 23.0.1 | 501 [496..516] | 0.00 [0.00..0.03] | 2 [2..2] † | 186.4 [186.4..186.9] | 77.7 [77.7..83.9] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 186.4 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu23-dx12` | dx12 | wgpu 23.0.1 | 477 [475..478] | 0.00 [0.00..0.03] | 2 [2..2] † | 140.4 [140.4..140.5] | 341.6 [341.6..341.6] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 140.4 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu23-gl` | gl | wgpu 23.0.1 | 400 [394..402] | 0.00 [0.00..0.03] | 2 [2..2] † | 133.0 [133.0..133.2] | 65.7 [65.7..65.7] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 133.0 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu22-vulkan` | vulkan | wgpu 22.1.0 | 507 [498..524] | 0.00 [0.00..0.06] | 2 [2..2] † | 184.9 [184.6..185.1] | 79.9 [75.7..86.1] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 184.9 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu22-dx12` | dx12 | wgpu 22.1.0 | 473 [470..486] | 0.03 [0.00..0.03] | 2 [2..2] † | 138.1 [138.1..138.3] | 341.6 [341.6..345.8] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.03%, n/a presents, RSS 138.1 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu22-gl` | gl | wgpu 22.1.0 | not measured | not measured | not measured | not measured | not measured | not measured | not measured in this session. |
| `floor-wgpu-vulkan` | vulkan | wgpu 29.0.4 | 512 [494..518] | 0.00 [0.00..0.09] | 2 [2..2] † | 187.0 [186.8..187.1] | 261.6 [261.6..267.9] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 187.0 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu-dx12` | dx12 | wgpu 29.0.4 | 499 [487..520] | 0.00 [0.00..0.03] | 2 [2..2] † | 211.6 [211.5..211.8] | 213.9 [213.9..213.9] | 94.48 [94.48..94.48] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 211.6 MB, pixel diff 94.48% vs GUIMaker. |
| `floor-wgpu-gl` | gl | wgpu 29.0.4 | not measured | not measured | not measured | not measured | not measured | not measured | not measured in this session. |
| `floor-glow` | gl | glow 0.13.1 | 180 [173..185] | 0.00 [0.00..0.03] | 2 [2..2] † | 119.2 [119.1..119.4] | 56.7 [56.7..56.7] | 20.07 [20.07..20.07] | raw-API floor (clear-only, no UI or text); idle 0.00%, n/a presents, RSS 119.2 MB, pixel diff 20.07% vs GUIMaker. |

### Floor check

No app may start below its own raw-API floor (same tier, same wgpu/glow version), compared on the apps' own clocks, which all start at the top of `main` and stop when the first present returns. A cell whose median startup is more than 10 % below the fastest run of its floor means the app's clock starts too late; it is not a win. Such a cell is rejected: it is listed here and never enters a table or a winner. The 10 % is measured, not chosen: the same GUIMaker binary's median startup spans 485..520 ms across the scenarios of one session. The floors create instance, window, surface, adapter and device in sequence, so an engine that overlaps them (GUIMaker's GPU probe thread) may land inside that band, never far below it.

Every measured cell passes.

### Best backend per library on this OS

Chosen from each library's idle-6 s cells on every measured tier. One rule picks every winner (each scenario/tier table and each library's best backend), from the candidates' medians: keep the candidates within the noise band of the lowest value on each key in turn - presents (band 0), CPU % (band 0.05 pp), startup (band 5 %), RSS (band 1 %), GPU memory (band 1 %). The first sole survivor wins; if several survive every key, the lowest median startup wins. A missing value never survives a key that another candidate measured.

| App | Best tier | Idle CPU % | Presents | Startup ms | RSS MB | Reason |
|---|---|---|---|---|---|---|
| `guimaker` | dx12 | 0.00 [0.00..0.00] | 2 [2..2] † | 502 [500..523] | 162.3 [160.2..163.9] | best of the measured tiers (vulkan, dx12, gl) by the one rule (PROTOCOL.md section 4.1); chosen from the JSON. |
| `egui` | gl | 0.00 [0.00..0.00] | 5 [5..5] † | 220 [213..223] | 135.5 [135.4..135.7] | best of the measured tiers (gl) by the one rule (PROTOCOL.md section 4.1); chosen from the JSON. |
| `egui-wgpu` | dx12 | 0.00 [0.00..0.00] | 7 [7..7] | 418 [411..427] | 239.1 [238.9..239.2] | best of the measured tiers (vulkan, dx12) by the one rule (PROTOCOL.md section 4.1); chosen from the JSON. |
| `iced` | vulkan | 0.00 [0.00..0.06] | 3 [3..3] † | 533 [531..540] | 210.0 [209.9..210.1] | best of the measured tiers (vulkan, dx12) by the one rule (PROTOCOL.md section 4.1); chosen from the JSON. |
| `slint` | gl | 0.00 [0.00..0.00] | 2 [2..2] † | 468 [463..470] | 138.9 [138.8..139.1] | best of the measured tiers (gl) by the one rule (PROTOCOL.md section 4.1); chosen from the JSON. |
| `imgui` | vulkan | 0.03 [0.00..0.09] | 2 [2..2] † | 524 [516..528] | 189.4 [189.2..189.5] | best of the measured tiers (vulkan, dx12) by the one rule (PROTOCOL.md section 4.1); chosen from the JSON. |
| `floor-wgpu23-vulkan` | vulkan | 0.00 [0.00..0.03] | 2 [2..2] † | 501 [496..516] | 186.4 [186.4..186.9] | floor measured only on vulkan. |
| `floor-wgpu23-dx12` | dx12 | 0.00 [0.00..0.03] | 2 [2..2] † | 477 [475..478] | 140.4 [140.4..140.5] | floor measured only on dx12. |
| `floor-wgpu23-gl` | gl | 0.00 [0.00..0.03] | 2 [2..2] † | 400 [394..402] | 133.0 [133.0..133.2] | floor measured only on gl. |
| `floor-wgpu22-vulkan` | vulkan | 0.00 [0.00..0.06] | 2 [2..2] † | 507 [498..524] | 184.9 [184.6..185.1] | floor measured only on vulkan. |
| `floor-wgpu22-dx12` | dx12 | 0.03 [0.00..0.03] | 2 [2..2] † | 473 [470..486] | 138.1 [138.1..138.3] | floor measured only on dx12. |
| `floor-wgpu22-gl` | not measured | not measured | not measured | not measured | not measured | not measured. |
| `floor-wgpu-vulkan` | vulkan | 0.00 [0.00..0.09] | 2 [2..2] † | 512 [494..518] | 187.0 [186.8..187.1] | floor measured only on vulkan. |
| `floor-wgpu-dx12` | dx12 | 0.00 [0.00..0.03] | 2 [2..2] † | 499 [487..520] | 211.6 [211.5..211.8] | floor measured only on dx12. |
| `floor-wgpu-gl` | not measured | not measured | not measured | not measured | not measured | not measured. |
| `floor-glow` | gl | 0.00 [0.00..0.03] | 2 [2..2] † | 180 [173..185] | 119.2 [119.1..119.4] | floor measured only on gl. |

### Interactive scenarios (tier vulkan)

Every interactive row is listed; no scenario is cherry-picked.

#### Body hover sweep (6 s)

| App | CPU % | Presents | RSS MB | Pixel diff % | Reason |
|---|---|---|---|---|---|
| guimaker | 0.06 [0.00..0.12] | 15 [15..15] | 222.1 [221.5..222.6] | 0.00 [0.00..0.00] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.06%; 15 presents; RSS 222.1 MB; startup 448 ms; GPU 93.8 MB; pixel diff 0.00% vs GUIMaker. |
| egui-wgpu | 0.92 [0.91..1.05] | 792 [792..800] | 327.1 [326.4..327.3] | 14.48 [14.43..14.48] | measured against GUIMaker; idle CPU 0.92% (+0.85 pp vs GUIMaker); 792 presents (+777 vs GUIMaker); RSS 327.1 MB (+105.0 MB vs GUIMaker); startup 461 ms (+14 ms); GPU 79.9 MB (-13.9 MB); pixel diff 14.48% vs GUIMaker. |
| iced | 0.71 [0.59..0.81] | 580 [580..581] | 210.7 [210.3..211.3] | 13.26 [13.26..13.26] | measured against GUIMaker; idle CPU 0.71% (+0.65 pp vs GUIMaker); 580 presents (+565 vs GUIMaker); RSS 210.7 MB (-11.5 MB vs GUIMaker); startup 512 ms (+64 ms); GPU 71.5 MB (-22.3 MB); pixel diff 13.26% vs GUIMaker. |
| imgui | 0.80 [0.77..0.97] | 586 [581..593] | 190.5 [190.4..191.2] | 24.64 [24.64..24.64] | measured against GUIMaker; idle CPU 0.80% (+0.74 pp vs GUIMaker); 586 presents (+571 vs GUIMaker); RSS 190.5 MB (-31.6 MB vs GUIMaker); startup 493 ms (+45 ms); GPU 265.8 MB (+172.1 MB); pixel diff 24.64% vs GUIMaker. |

#### Button hover (6 s)

| App | CPU % | Presents | RSS MB | Pixel diff % | Reason |
|---|---|---|---|---|---|
| guimaker | 0.03 [0.00..0.09] | 12 [12..12] | 223.0 [221.4..223.6] | 0.00 [0.00..0.06] | not the winner (imgui wins); idle CPU 0.03%; 12 presents; RSS 223.0 MB; startup 445 ms; GPU 93.8 MB; pixel diff 0.00% vs GUIMaker; imgui wins with idle 0.00% and 3 presents. |
| egui-wgpu | 0.03 [0.00..0.08] | 15 [4..61] | 324.4 [324.2..324.6] | 14.80 [14.80..14.85] | measured against GUIMaker; idle CPU 0.03% (+0.00 pp vs GUIMaker); 15 presents (+3 vs GUIMaker); RSS 324.4 MB (+101.5 MB vs GUIMaker); startup 461 ms (+16 ms); GPU 79.9 MB (-13.9 MB); pixel diff 14.80% vs GUIMaker. |
| iced | 0.00 [0.00..0.06] | 4 [4..4] † | 210.4 [210.2..210.5] | 13.55 [13.55..13.59] | measured against GUIMaker; idle CPU 0.00% (-0.03 pp vs GUIMaker); 4 presents (-8 vs GUIMaker); RSS 210.4 MB (-12.5 MB vs GUIMaker); startup 535 ms (+91 ms); GPU 71.5 MB (-22.3 MB); pixel diff 13.55% vs GUIMaker. |
| imgui | 0.00 [0.00..0.06] | 3 [3..3] † | 189.8 [189.7..189.8] | 24.96 [24.96..25.00] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.00% (-0.03 pp vs GUIMaker); 3 presents (-9 vs GUIMaker); RSS 189.8 MB (-33.2 MB vs GUIMaker); startup 520 ms (+76 ms); GPU 265.8 MB (+172.1 MB); pixel diff 24.96% vs GUIMaker. |

#### Typing at 10 chars/s after a real click (10 s)

| App | CPU % | Presents | RSS MB | Typing chars | Pixel diff % | Reason |
|---|---|---|---|---|---|---|
| guimaker | 0.25 [0.10..0.40] | 178 [171..178] | 224.9 [222.2..226.2] | 58 [58..58] | 0.00 [0.00..0.00] | not the winner (iced wins); idle CPU 0.25%; 178 presents; RSS 224.9 MB; startup 449 ms; GPU 95.8 MB; pixel diff 0.00% vs GUIMaker; iced wins with idle 0.15% and 119 presents. |
| egui-wgpu | 0.41 [0.32..0.55] | 419 [419..421] | 327.4 [327.1..327.5] | 58 [58..58] | 15.64 [15.64..15.64] | measured against GUIMaker; idle CPU 0.41% (+0.16 pp vs GUIMaker); 419 presents (+241 vs GUIMaker); RSS 327.4 MB (+102.4 MB vs GUIMaker); startup 487 ms (+38 ms); GPU 79.9 MB (-15.9 MB); pixel diff 15.64% vs GUIMaker. |
| iced | 0.15 [0.10..0.19] | 119 [119..120] | 211.4 [211.3..211.8] | 58 [58..58] | 13.37 [13.37..13.37] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.15% (-0.10 pp vs GUIMaker); 119 presents (-59 vs GUIMaker); RSS 211.4 MB (-13.5 MB vs GUIMaker); startup 546 ms (+97 ms); GPU 71.5 MB (-24.3 MB); pixel diff 13.37% vs GUIMaker. |
| imgui | 0.31 [0.11..0.44] | 119 [119..119] | 190.7 [190.3..190.7] | 58 [58..58] | 24.90 [24.90..24.90] | measured against GUIMaker; idle CPU 0.31% (+0.06 pp vs GUIMaker); 119 presents (-59 vs GUIMaker); RSS 190.7 MB (-34.2 MB vs GUIMaker); startup 522 ms (+73 ms); GPU 270.0 MB (+174.2 MB); pixel diff 24.90% vs GUIMaker. |

#### Resize (8 s)

| App | CPU % | Presents | RSS MB | Pixel diff % | Reason |
|---|---|---|---|---|---|
| guimaker | 0.12 [0.08..0.17] | 8 [7..8] | 230.7 [229.4..230.8] | 0.00 [0.00..0.00] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.12%; 8 presents; RSS 230.7 MB; startup 443 ms; GPU 115.0 MB; pixel diff 0.00% vs GUIMaker. |
| egui-wgpu | 0.21 [0.18..0.49] | 222 [214..229] | 325.7 [324.7..326.6] | 14.95 [14.95..14.95] | measured against GUIMaker; idle CPU 0.21% (+0.08 pp vs GUIMaker); 222 presents (+214 vs GUIMaker); RSS 325.7 MB (+95.0 MB vs GUIMaker); startup 492 ms (+50 ms); GPU 88.7 MB (-26.4 MB); pixel diff 14.95% vs GUIMaker. |
| iced | 0.14 [0.08..0.27] | 15 [15..15] † | 218.1 [217.8..218.2] | 15.15 [15.15..15.15] | measured against GUIMaker; idle CPU 0.14% (+0.02 pp vs GUIMaker); 15 presents (+7 vs GUIMaker); RSS 218.1 MB (-12.6 MB vs GUIMaker); startup 541 ms (+98 ms); GPU 86.5 MB (-28.5 MB); pixel diff 15.15% vs GUIMaker. |
| imgui | 0.10 [0.06..0.29] | 8 [8..8] † | 197.0 [196.9..197.4] | 25.93 [25.93..26.17] | measured against GUIMaker; idle CPU 0.10% (-0.02 pp vs GUIMaker); 8 presents (+0 vs GUIMaker); RSS 197.0 MB (-33.7 MB vs GUIMaker); startup 555 ms (+112 ms); GPU 281.0 MB (+166.0 MB); pixel diff 25.93% vs GUIMaker. |

#### Open + close a menu (8 s)

| App | CPU % | Presents | RSS MB | Pixel diff % | Reason |
|---|---|---|---|---|---|
| guimaker | 0.06 [0.02..0.10] | 40 [40..53] | 223.1 [222.6..229.5] | 0.00 [0.00..0.06] | not the winner (imgui wins); idle CPU 0.06%; 40 presents; RSS 223.1 MB; startup 443 ms; GPU 93.8 MB; pixel diff 0.00% vs GUIMaker; imgui wins with idle 0.02% and 7 presents. |
| egui-wgpu | 0.08 [0.02..0.14] | 46 [46..46] | 324.5 [324.2..324.6] | 14.85 [14.85..14.85] | measured against GUIMaker; idle CPU 0.08% (+0.02 pp vs GUIMaker); 46 presents (+6 vs GUIMaker); RSS 324.5 MB (+101.5 MB vs GUIMaker); startup 455 ms (+12 ms); GPU 79.9 MB (-13.9 MB); pixel diff 14.85% vs GUIMaker. |
| iced | 0.00 [0.00..0.06] | 8 [8..8] † | 210.6 [210.2..210.8] | 13.60 [13.60..13.60] | measured against GUIMaker; idle CPU 0.00% (-0.06 pp vs GUIMaker); 8 presents (-32 vs GUIMaker); RSS 210.6 MB (-12.4 MB vs GUIMaker); startup 543 ms (+99 ms); GPU 71.5 MB (-22.3 MB); pixel diff 13.60% vs GUIMaker. |
| imgui | 0.02 [0.00..0.04] | 7 [7..7] † | 189.9 [189.7..189.9] | 25.01 [25.01..25.01] | winner (the one rule, PROTOCOL.md section 4.1); idle CPU 0.02% (-0.04 pp vs GUIMaker); 7 presents (-33 vs GUIMaker); RSS 189.9 MB (-33.1 MB vs GUIMaker); startup 520 ms (+77 ms); GPU 270.0 MB (+176.2 MB); pixel diff 25.01% vs GUIMaker. |

### Not measured in this session

`floor-wgpu22-gl`, `floor-wgpu-gl` - no JSON for those apps. Nothing is omitted silently.

<!-- PHASE9D-PERFORMANCE:END -->
