# Mapa de Ferrous Engine

Generado por `mapa/mapa.py`; no editar a mano. Antes de agregar algo, buscalo acá.

## Dibujo y luz

| Módulo | Líneas | Hace | Decisión | Usa | Lo usan |
|---|---:|---|---|---|---|
| `ferrous_2d` (queda) | 13500 | Todo el dibujo del plano. | Queda. Juntar las funciones de color que están copiadas. | core, ecs, font | engine, renderer, web |
| `ferrous_pathtracer` (juntar) | rama `feat/path-tracer` | Calcula la luz real. | Queda solo para calcular la luz y la imagen del PDF. Sus formas y materiales de obra pasan a KONCRETA. | — | — |
| `ferrous_render_graph` (queda) | 200 | Ordena los pasos del dibujo. | Queda. | core | renderer, voxels |
| `ferrous_renderer` (juntar) | 29600 | Dibujo 3D: formas, PBR, sombras, transparencia, piezas repetidas. | Ampliar para recibir la luz guardada. Juntar materiales y fórmulas, y dejar de depender de los paneles. | 2d, assets, core, ecs, font, gpu, gui, render_graph, ui_render | bim, engine, web, guimaker_gallery |
| `ferrous_ui_render` (queda) | 9500 | Dibuja los paneles en pantalla. | Queda. Lo usan los dos sistemas de paneles. | assets, core, svg, ui_core | engine, gui, renderer, guimaker_ferrous, guimaker_gallery |
| `ferrous_voxels` (queda) | 2800 | Mundos de bloques. | Nadie lo usa hoy, pero no está repetido. Se deja quieto. | render_graph | — |

## Archivos y letras

| Módulo | Líneas | Hace | Decisión | Usa | Lo usan |
|---|---:|---|---|---|---|
| `ferrous_asset_types` (queda) | 200 | Tipos básicos de archivos. | Queda. | — | assets |
| `ferrous_assets` (queda) | 2600 | Carga imágenes, letras y modelos. | Queda. | asset_types, font | editor, engine, gui, renderer, ui_core, ui_render, web |
| `ferrous_font` (queda) | 7900 | Letras y textos nítidos. | Queda. | — | 2d, assets, engine, gui, renderer, guimaker_ferrous, guimaker_gallery |
| `ferrous_svg` (queda) | 900 | Íconos SVG. | Queda. | — | ui_core, ui_render, guimaker_ferrous |

## Obra

| Módulo | Líneas | Hace | Decisión | Usa | Lo usan |
|---|---:|---|---|---|---|
| `ferrous_bim` (juntar) | 3700 | Obra en 3D: cortes rellenos, selección, aristas, cámara y sombras. | Base del visor. Falta: funcionar sin WebGPU, usar la fórmula de luz del dibujo 3D, transparencia y bordes suaves. | core, gpu, renderer | — |

## Base

| Módulo | Líneas | Hace | Decisión | Usa | Lo usan |
|---|---:|---|---|---|---|
| `ferrous_core` (queda) | 8200 | Lo común: color, posición, cámara, material, teclado y mouse. | Queda. Es la única definición de cámara y material para todos. | — | 2d, bim, editor, engine, gui, render_graph, renderer, ui_render, web, guimaker |
| `ferrous_ecs` (queda) | 3800 | Organiza muchos objetos y sus datos. | Queda. | ecs_macros | 2d, engine, renderer, web |
| `ferrous_ecs_macros` (queda) | 0 | Ayuda a escribir objetos del módulo anterior. | Queda. | — | ecs |
| `ferrous_gpu` (queda) | 300 | Abre la placa de video. | Queda. | — | bim, engine, renderer |

## Entradas

| Módulo | Líneas | Hace | Decisión | Usa | Lo usan |
|---|---:|---|---|---|---|
| `ferrous_editor` (queda) | 1500 | Editor propio del motor. | Queda quieto; KONCRETA no lo usa. | assets, core, engine, gui | — |
| `ferrous_engine` (queda) | 13800 | Junta todo: ventana, tiempo y dibujo. | Queda. KONCRETA entra por aquí. | 2d, assets, core, ecs, font, gpu, gui, renderer, ui_core, ui_render | editor, web, guimaker_designer, guimaker_gallery |
| `ferrous_pathtracer_web` (juntar) | rama `feat/path-tracer` | Muestra el trazador en una página. | Unir con la salida web cuando el visor use el dibujo 3D. | — | — |
| `ferrous_web` (juntar) | 2000 | El motor para páginas web. | Queda. Tiene medidas y colores definidos dos veces, y ninguna prueba. | 2d, assets, core, ecs, engine, gui, renderer | — |

## Sin uso

| Módulo | Líneas | Hace | Decisión | Usa | Lo usan |
|---|---:|---|---|---|---|
| `ferrous_events` (sin-uso) | 400 | Teclado y mouse. | Nadie lo usa. El módulo común y GUIMaker ya lo tienen. | — | — |
| `ferrous_reflection` (sin-uso) | 0 | Lista las propiedades de un objeto. | Está declarado, pero ningún código lo usa. | — | ui_core |
| `ferrous_state` (sin-uso) | 100 | Avisa cuando un dato cambia. | Nadie lo usa. Los paneles viejos ya tienen esa función. | — | — |

## Paneles viejos

| Módulo | Líneas | Hace | Decisión | Usa | Lo usan |
|---|---:|---|---|---|---|
| `ferrous_gui` (juntar) | 1100 | Arma y muestra los paneles viejos. | Sacarlo del dibujo 3D: es lo que lo obliga a cargar paneles. | assets, core, font, layout, ui_core, ui_render | editor, engine, renderer, web |
| `ferrous_layout` (juntar) | 400 | Acomoda los paneles viejos. | GUIMaker ya tiene el suyo. | ui_core | gui |
| `ferrous_ui_core` (juntar) | 11100 | El sistema de paneles viejo. | Pasar de a poco a GUIMaker lo que falte y dejar aquí solo los tipos básicos. | assets, reflection, svg, ui_macros | engine, gui, layout, ui_render |
| `ferrous_ui_macros` (juntar) | 300 | Ayuda a escribir paneles viejos. | Se va junto con los paneles viejos. | — | ui_core |

## Paneles nuevos

| Módulo | Líneas | Hace | Decisión | Usa | Lo usan |
|---|---:|---|---|---|---|
| `guimaker` (queda) | 28900 | El sistema de paneles nuevo, el que usa KONCRETA. | Queda. Es el único sistema de paneles a futuro. | core | guimaker_designer, guimaker_ferrous, guimaker_gallery |
| `guimaker_designer` (queda) | 800 | Diseñador visual de paneles. | Queda. | engine, guimaker, guimaker_gallery | — |
| `guimaker_ferrous` (queda) | 2500 | Conecta los paneles nuevos con el dibujo. | Queda. | font, svg, ui_render, guimaker | guimaker_gallery |
| `guimaker_gallery` (queda) | 5200 | Muestrario y pruebas de los paneles. | Queda. | engine, font, renderer, ui_render, guimaker, guimaker_ferrous | guimaker_designer |

## Dependencias declaradas que ningún código usa

- `ferrous_gui`: ferrous_core, ferrous_font
- `ferrous_ui_core`: ferrous_reflection
- `ferrous_web`: ferrous_ecs, ferrous_gui

## Funciones de sombreado copiadas

- `bayer4`: assets/shaders/gui.wgsl, assets/shaders/gui_web.wgsl
- `distribution_ggx`: assets/shaders/instanced.wgsl, assets/shaders/pbr.wgsl
- `fresnel_schlick`: assets/shaders/instanced.wgsl, assets/shaders/pbr.wgsl
- `fs_main`: assets/shaders/prepass.wgsl, assets/shaders/prepass_instanced.wgsl
- `geometry_schlick_ggx_direct`: assets/shaders/instanced.wgsl, assets/shaders/pbr.wgsl
- `geometry_smith`: assets/shaders/instanced.wgsl, assets/shaders/pbr.wgsl
- `hammersley`: assets/shaders/brdf.wgsl, assets/shaders/prefilter.wgsl
- `hsv2rgb`: assets/shaders/gui.wgsl, assets/shaders/gui_web.wgsl
- `p2d_encode_rgb`: assets/shaders/pure2d_common.wgsl, assets/shaders/sprite_2d.wgsl, assets/shaders/textured_mesh_2d.wgsl
- `p2d_linear_to_srgb`: assets/shaders/effect_composite_2d.wgsl, assets/shaders/pure2d_common.wgsl, assets/shaders/sprite_2d.wgsl, assets/shaders/textured_mesh_2d.wgsl
- `p2d_srgb_to_linear`: assets/shaders/mask_2d.wgsl, assets/shaders/present_2d.wgsl
- `point_attenuation`: assets/shaders/instanced.wgsl, assets/shaders/pbr.wgsl
- `radicalInverse_VdC`: assets/shaders/brdf.wgsl, assets/shaders/prefilter.wgsl
- `sdf_rounded_rect`: assets/shaders/gui.wgsl, assets/shaders/gui_web.wgsl, assets/shaders/id_buffer.wgsl
- `shadow_alpha`: assets/shaders/gui.wgsl, assets/shaders/gui_web.wgsl
- `tbn_from_normal`: assets/shaders/ssao.wgsl, assets/shaders/ssao_compute.wgsl
- `texel_dir`: assets/shaders/equirect_to_cubemap.wgsl, assets/shaders/irradiance.wgsl, assets/shaders/prefilter.wgsl
- `vs_main`: assets/shaders/effect_blur_2d.wgsl, assets/shaders/effect_composite_2d.wgsl, assets/shaders/effect_displacement_2d.wgsl, assets/shaders/effect_finishing_2d.wgsl, assets/shaders/gui.wgsl, assets/shaders/gui_overdraw.wgsl, assets/shaders/gui_web.wgsl, assets/shaders/mask_2d.wgsl, assets/shaders/present_2d.wgsl, assets/shaders/ssao.wgsl, assets/shaders/ssao_blur.wgsl

## Tipos públicos con el mismo nombre

El mismo nombre no siempre es una copia; hay que mirarlo.

- `Aabb`: crates/ferrous_core/src/spatial.rs, crates/ferrous_renderer/src/scene/culling.rs
- `AlphaMode`: crates/ferrous_assets/src/gltf_loader.rs, crates/ferrous_core/src/scene/material.rs
- `CameraUniform`: crates/ferrous_bim/src/uniforms.rs, crates/ferrous_renderer/src/resources/camera.rs
- `Clipboard`: crates/ferrous_events/src/lib.rs, crates/guimaker/src/input/text_editor.rs
- `Color`: crates/ferrous_core/src/color.rs, crates/ferrous_ui_core/src/theme.rs, crates/guimaker/src/theme/color.rs
- `ColorConfig`: crates/ferrous_web/src/engine/api_primitives_dx.rs, crates/ferrous_web/src/engine/api_shared.rs
- `Component`: crates/ferrous_ecs/src/component.rs, crates/ferrous_ui_core/src/context.rs, crates/guimaker_gallery/src/components.rs
- `DrawContext`: crates/ferrous_engine/src/traits.rs, crates/ferrous_ui_core/src/context.rs
- `Easing`: crates/ferrous_ui_core/src/animation.rs, crates/guimaker/src/theme/tokens.rs
- `Element`: crates/ferrous_core/src/scene/world/types.rs, crates/guimaker/src/view.rs
- `EngineConfig`: crates/ferrous_engine/src/config.rs, crates/ferrous_web/src/config.rs
- `FnSystem`: crates/ferrous_ecs/src/fn_system.rs, crates/ferrous_ecs/src/system.rs
- `FuiNode`: crates/ferrous_ui_core/src/fui_loader.rs, crates/ferrous_ui_core/src/reflect.rs
- `GradientStop`: crates/ferrous_ui_core/src/background.rs, crates/guimaker/src/display_list.rs
- `GuiBatch`: crates/ferrous_renderer/src/lib.rs, crates/ferrous_ui_render/src/gui_batch.rs
- `Handle`: crates/ferrous_2d/src/handle.rs, crates/ferrous_core/src/scene/world/types.rs
- `Icon`: crates/ferrous_ui_core/src/widgets/icon.rs, crates/guimaker/src/icons.rs
- `ImageFit`: crates/ferrous_ui_core/src/widgets/image.rs, crates/guimaker/src/display_list.rs
- `InputState`: crates/ferrous_core/src/input.rs, crates/guimaker/src/input/mod.rs
- `InspectorProp`: crates/ferrous_reflection/src/prop.rs, crates/ferrous_ui_core/src/reflect.rs
- `LayoutEngine`: crates/ferrous_layout/src/lib.rs, crates/guimaker/src/layout.rs
- `LazyPipeline`: crates/ferrous_2d/src/render/pipeline.rs, crates/ferrous_ui_render/src/gui_renderer.rs
- `Material`: crates/ferrous_core/src/scene/material.rs, crates/ferrous_renderer/src/resources/material.rs
- `MaterialRegistry`: crates/ferrous_renderer/src/materials.rs, crates/ferrous_renderer/src/renderer_resource.rs
- `Modifiers`: crates/ferrous_events/src/lib.rs, crates/guimaker/src/input/mod.rs, crates/guimaker/src/input/text_editor.rs
- `MouseButton`: crates/ferrous_core/src/key.rs, crates/ferrous_ui_core/src/events.rs
- `Node`: crates/ferrous_ui_core/src/ui_tree.rs, crates/guimaker/src/view.rs, crates/guimaker_designer/src/design.rs
- `NodeId`: crates/ferrous_core/src/api/types.rs, crates/guimaker/src/view.rs
- `Observable`: crates/ferrous_state/src/observable.rs, crates/ferrous_ui_core/src/reactive.rs
- `OffscreenTarget`: crates/ferrous_engine/src/windows.rs, crates/ferrous_renderer/src/headless.rs
- `PathCommand`: crates/ferrous_2d/src/components/path.rs, crates/ferrous_core/src/scene/world/types.rs
- `Placement`: crates/guimaker/src/components/overlays.rs, crates/guimaker/src/overlay.rs
- `PointerButton`: crates/ferrous_events/src/lib.rs, crates/guimaker/src/input/mod.rs
- `PropValue`: crates/ferrous_reflection/src/prop.rs, crates/ferrous_ui_core/src/reflect.rs
- `ReactivitySystem`: crates/ferrous_state/src/reactivity.rs, crates/ferrous_ui_core/src/reactive.rs
- `Rect`: crates/ferrous_ui_core/src/primitives.rs, crates/guimaker/src/geom.rs
- `Renderer`: crates/ferrous_engine/src/renderer.rs, crates/ferrous_renderer/src/renderer_core.rs
- `ScrollKind`: crates/ferrous_events/src/lib.rs, crates/guimaker/src/input/scroll.rs
- `Span`: crates/ferrous_core/src/startup.rs, crates/guimaker/src/style.rs
- `Stage`: crates/ferrous_core/src/frame_trace.rs, crates/ferrous_ecs/src/system.rs
- `Style`: crates/ferrous_ui_core/src/primitives.rs, crates/guimaker/src/style.rs
- `Subsystem`: crates/ferrous_core/src/memory.rs, crates/ferrous_font/src/inventory.rs
- `TableColumn`: crates/ferrous_ui_core/src/widgets/data_table.rs, crates/guimaker/src/components/containers.rs, crates/guimaker/src/patterns.rs
- `TextAlign`: crates/ferrous_font/src/layout.rs, crates/ferrous_ui_core/src/primitives.rs
- `TextMetrics`: crates/ferrous_font/src/layout.rs, crates/guimaker/src/input/text_editor.rs
- `TextStyle`: crates/ferrous_font/src/layout.rs, crates/guimaker/src/text/mod.rs
- `Theme`: crates/ferrous_ui_core/src/theme.rs, crates/guimaker/src/theme/mod.rs
- `Toast`: crates/ferrous_gui/src/toaster.rs, crates/ferrous_ui_core/src/widgets/toast.rs, crates/guimaker/src/components/overlays.rs
- `Tooltip`: crates/ferrous_ui_core/src/widgets/tooltip.rs, crates/guimaker/src/style.rs
- `Transform`: crates/ferrous_core/src/scene/skinning.rs, crates/ferrous_core/src/transform.rs
- `Tree`: crates/guimaker/src/input/tree.rs, crates/guimaker/src/view.rs
- `Vector3Config`: crates/ferrous_web/src/engine/api_primitives_dx.rs, crates/ferrous_web/src/engine/api_shared.rs
- `World`: crates/ferrous_core/src/scene/world/scene.rs, crates/ferrous_ecs/src/world.rs
