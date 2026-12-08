//! `ferrous_renderer::renderer_core` -- Core Renderer struct and lifecycle methods.
//!
//! This module contains the fundamental Renderer struct definition and its core
//! lifecycle and state management methods. The Renderer is the top-level GPU
//! rendering context that holds all GPU resources and executes render passes.
use ferrous_core::frame_trace::{self, Stage};
use std::collections::HashMap;
use std::sync::Arc;

// Re-export types needed for the Renderer struct
// Module declarations
// Module re-exports from the crate root (since files are located in src/)
pub use crate::camera;
pub use crate::camera_system;
pub use crate::frame_builder;
pub use crate::gizmo_system;
pub use crate::pipeline;
pub use crate::render_stats;

// Re-export types needed for the Renderer struct
pub use crate::geometry::{compute_tangents, Mesh, Vertex};
pub use crate::graph::frame_packet::Viewport;
pub use crate::graph::RenderPass;
#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
pub use crate::passes::{
    CelShadedPass, FlatShadedPass, OutlinePass, ParticleSystem, PostProcessPass, PrePass,
    ProceduralSkyPass, SkinningPass, SkyMode, SsaoBlurPass, SsaoPass, WorldPass,
};
pub use crate::render_target::{RenderTarget, RenderTargetHandle};
pub use crate::resources::InstanceBuffer;
pub use camera::{Camera, Controller, GpuCamera};
pub use camera_system::CameraSystem;
pub use ferrous_core::scene::{MaterialDescriptor, RenderStyle};
pub use ferrous_core::Color;
pub use frame_builder::FrameBuilder;
#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
pub use frame_builder::WorldBuilder;
pub use gizmo_system::GizmoSystem;
pub use pipeline::PipelineLayouts;
pub use render_stats::RenderStats;

#[cfg(feature = "gui")]
pub use crate::passes::UiPass;

/// Optional per-frame GUI batch consumed by [`Renderer::render_to_view`].
///
/// With the `gui` feature this is `ferrous_gui::GuiBatch`; without it, it is an
/// uninhabited-in-practice placeholder so the renderer and the Pure2D headless
/// harness build with `default-features = false`.  Callers always pass `None`
/// in that configuration.
#[cfg(feature = "gui")]
pub use ferrous_gui::GuiBatch as UiBatch;
/// Placeholder GUI batch used when the `gui` feature is disabled.
#[cfg(not(feature = "gui"))]
#[derive(Debug, Default, Clone, Copy)]
pub struct UiBatch;

#[cfg(feature = "gpu-driven")]
pub use crate::passes::CullPass;

// Internal imports needed for method implementations
#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
use crate::materials::MaterialRegistry;
#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
use crate::resources::SsaoResources;
use camera::controller::OrbitState;
pub use pipeline::InstancingPipeline;

use ferrous_2d::handle::SlotRegistry;
use ferrous_2d::render::{
    BlendMode2d, BlendSpace2d, BlurEffectPipeline, BlurKernel2d, BlurUniform2d, CompositeInstance,
    CompositePipeline, Curve2d, CurveLutId2d, DisplacementEffectPipeline, DrawCommand2d, Effect2d,
    EffectCompositePipeline, EffectUniform2d, FinishingEffectPipeline, FinishingUniform2d,
    FontId2d, GlyphDraw2d, Layer2d, LayerError, Lut3dData2d, LutId2d, Mask2d, MaskPipeline,
    MaskUniform2d, MeshBatcher2d, MeshDraw2d, MeshVertex2d, PresentPipeline, PresentTarget,
    Renderer2d, ShapeBatcher, ShapePipeline, SpriteBatchEntry, SpritePipeline, Text2dPipeline,
    TextInstance, TextStyle2d, TexturedMeshPipeline, MAX_EFFECTS_PER_LAYER, MAX_LAYER_DEPTH_2D,
};
use ferrous_font::{FontError, GlyphLayout, LineMetrics, TextAlign, TextMetrics};

use crate::render_config::Render2dConfig;
use crate::static_2d::{Static2dBatch, Static2dBatchId, Static2dBatchSlot};

use crate::graph::frame_packet::CameraPacket;
#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
use crate::scene::culling::Frustum;
use crate::scene::scene_data::SceneData;
use ferrous_core::context::EngineContext;

/// Frames without an sRGB root after which the root is released.
///
/// A composition that switches back to linear (or to the encoded-view path)
/// stops paying the 16 MB root after this many frames.  Eight frames cover a
/// short A/B toggle without churning the allocation.
const ROOT_RETIRE_FRAMES_2D: u32 = 8;

/// Controls which passes are executed each frame.
///
/// | Mode | World / Post-process | UI |
/// |------|----------------------|----|
enum RenderDest<'a> {
    Target,
    View(&'a wgpu::TextureView),
    /// External texture plus its view.  The texture is needed by backdrop-aware
    /// layer compositing, which snapshots the destination before blending.
    Texture(&'a wgpu::Texture, &'a wgpu::TextureView),
}

/// A maximal run of consecutive same-key commands in the Pure2D painter-order
/// command stream.  `start`/`count` index the coalesced painter-order uploads
/// produced by the Pure2D path, not the batchers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coalesced2dDraw {
    /// `ShapeBatcher` SDF pipeline, `[start, start+count)` in the shape upload.
    Shapes {
        start: u32,
        count: u32,
        blend: BlendMode2d,
    },
    /// Sprite pipeline bound to `texture_id`, `[start, start+count)` in the
    /// sprite upload.
    Sprites {
        texture_id: u32,
        start: u32,
        count: u32,
        blend: BlendMode2d,
    },
    /// Mesh pipeline bound to `texture_id`, `[start, start+count)` in the mesh
    /// index upload.
    Meshes {
        texture_id: u32,
        start: u32,
        count: u32,
        blend: BlendMode2d,
    },
    /// Text pipeline bound to `font`'s atlas, `[start, start+count)` in the
    /// text upload.
    Text {
        font: FontId2d,
        start: u32,
        count: u32,
        blend: BlendMode2d,
    },
}

/// One recording-order command in the layered Pure2D path.
///
/// The non-layered path keeps using the batchers and the coalesced stream; this
/// log is only built once a frame uses [`Renderer::push_layer_2d`].  Instances
/// are copied by value so the log is self-contained and can be z-sorted per
/// layer at render time.
enum FrameCmd2d {
    /// One shape instance.
    Shape {
        /// Shape instance (straight linear RGBA).
        instance: ferrous_2d::render::ShapeInstance,
        /// Per-draw blend mode.
        blend: BlendMode2d,
    },
    /// One sprite instance.
    Sprite {
        /// Registered texture id.
        texture_id: u32,
        /// Sprite instance.
        instance: ferrous_2d::render::SpriteInstance,
        /// Per-draw blend mode.
        blend: BlendMode2d,
    },
    /// One textured mesh draw: a range in the renderer's mesh arena.
    Mesh {
        /// Registered texture id.
        texture_id: u32,
        /// Painter-order depth from the draw transform.
        depth: f32,
        /// Per-draw blend mode.
        blend: BlendMode2d,
        /// First arena vertex.
        first_vertex: u32,
        /// Number of arena vertices.
        vertex_count: u32,
        /// First arena index.
        first_index: u32,
        /// Number of arena indices.
        index_count: u32,
    },
    /// One MSDF glyph quad.
    Text {
        /// Font the glyph belongs to.
        font: FontId2d,
        /// Glyph instance.
        instance: TextInstance,
        /// Per-draw blend mode.
        blend: BlendMode2d,
    },
    /// A finished child layer, composited at its `depth` in this stream.
    Layer {
        /// Index into `Renderer::layers_2d`.
        index: u32,
    },
}

impl FrameCmd2d {
    /// Painter-order key.
    fn depth(&self, layers: &[LayerRecord]) -> f32 {
        match self {
            Self::Shape { instance, .. } => instance.transform_c3[2],
            Self::Sprite { instance, .. } => instance.transform_c3[2],
            Self::Mesh { depth, .. } => *depth,
            Self::Text { instance, .. } => instance.depth(),
            Self::Layer { index } => layers[*index as usize].desc.depth,
        }
    }

    /// Variant tie-break for equal depth (shapes, sprites/meshes, text,
    /// layers).  Meshes share the sprite slot so a mesh and a sprite at the
    /// same depth stay in submission order.
    fn kind_order(&self) -> u8 {
        match self {
            Self::Shape { .. } => 0,
            Self::Sprite { .. } | Self::Mesh { .. } => 1,
            Self::Text { .. } => 2,
            Self::Layer { .. } => 3,
        }
    }
}

/// What an offscreen layer is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum LayerRole {
    /// A normal layer that composites into its parent.
    #[default]
    Content,
    /// The mask source of the enclosing masked layer: rendered into its own
    /// texture and never composited directly.
    MaskSource,
}

/// One recorded layer: its description, its command stream, its effect
/// chain and its optional mask.
struct LayerRecord {
    desc: Layer2d,
    cmds: Vec<FrameCmd2d>,
    /// Effects applied to the finished layer texture, in order.
    effects: Vec<Effect2d>,
    /// Mask applied to the finished, effected texture before compositing.
    mask: Option<Mask2d>,
    /// Layer index of the mask source drawn for `mask`.
    mask_source: Option<u32>,
    /// Whether this record is content or a mask source.
    role: LayerRole,
}

/// A pooled offscreen layer texture plus the bind group used to composite it.
struct LayerTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group: std::sync::Arc<wgpu::BindGroup>,
    /// Effective resolution factor used to allocate this texture.
    scale: f32,
    /// Allocated width in texels.
    width: u32,
    /// Allocated height in texels.
    height: u32,
}

/// A destination snapshot used by backdrop-aware layer compositing.
struct BackdropTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// Two full-target scratch textures used by a layer's effect chain.
///
/// The chain ping-pongs between the layer texture and these two, so a pass
/// never reads and writes the same texture.
struct EffectTargets {
    textures: [wgpu::Texture; 2],
    views: [wgpu::TextureView; 2],
}

/// A registered curve table: a 4x256 `Rgba16Float` texture
/// (`r` = master, `g` = red, `b` = green, `a` = blue).
struct CurveLutGpu {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// A registered 3-D LUT plus the metadata the shader needs.
struct Lut3dGpu {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: u32,
    domain_min: [f32; 3],
    domain_max: [f32; 3],
}

/// The renderer-owned finishing side tables.
///
/// Curve LUTs and 3-D LUTs are uploaded once at registration and persist
/// across frames and resizes.  Id `0` of each kind is the identity table, so
/// non-curve / non-LUT passes always have a valid binding.
struct FinishingGpu {
    curve_luts: std::collections::HashMap<u32, CurveLutGpu>,
    lut3d: std::collections::HashMap<u32, Lut3dGpu>,
    identity_curve: CurveLutGpu,
    identity_lut: Lut3dGpu,
    next_curve_id: u32,
    next_lut_id: u32,
}

impl FinishingGpu {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let identity = Curve2d::identity();
        let samples = [
            identity.sample_256(),
            identity.sample_256(),
            identity.sample_256(),
            identity.sample_256(),
        ];
        let identity_curve = create_curve_texture(device, queue, &samples);
        let identity_lut = create_lut3d_texture(device, queue, &Lut3dData2d::identity());
        ferrous_core::memory::register_gpu(
            "2d:curve lut identity",
            ferrous_2d::render::CURVE_LUT_SAMPLES as u64 * 8,
            ferrous_core::memory::Subsystem::Renderer2d,
        );
        ferrous_core::memory::register_gpu(
            "2d:3d lut identity",
            2 * 2 * 2 * 8,
            ferrous_core::memory::Subsystem::Renderer2d,
        );
        Self {
            curve_luts: std::collections::HashMap::new(),
            lut3d: std::collections::HashMap::new(),
            identity_curve,
            identity_lut,
            next_curve_id: 1,
            next_lut_id: 1,
        }
    }

    fn register_curve(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        samples: &[[f32; ferrous_2d::render::CURVE_LUT_SAMPLES]; 4],
    ) -> CurveLutId2d {
        let id = self.next_curve_id;
        self.next_curve_id = self.next_curve_id.saturating_add(1);
        let lut = create_curve_texture(device, queue, samples);
        self.curve_luts.insert(id, lut);
        ferrous_core::memory::register_gpu(
            format!("2d:curve lut {id}"),
            ferrous_2d::render::CURVE_LUT_SAMPLES as u64 * 8,
            ferrous_core::memory::Subsystem::Renderer2d,
        );
        CurveLutId2d(id)
    }

    fn register_lut(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        lut: &Lut3dData2d,
    ) -> LutId2d {
        let id = self.next_lut_id;
        self.next_lut_id = self.next_lut_id.saturating_add(1);
        self.lut3d
            .insert(id, create_lut3d_texture(device, queue, lut));
        ferrous_core::memory::register_gpu(
            format!("2d:3d lut {id}"),
            u64::from(lut.size()) * u64::from(lut.size()) * u64::from(lut.size()) * 8,
            ferrous_core::memory::Subsystem::Renderer2d,
        );
        LutId2d(id)
    }

    fn curve_view(&self, id: CurveLutId2d) -> &wgpu::TextureView {
        self.curve_luts
            .get(&id.raw())
            .map_or(&self.identity_curve.view, |entry| &entry.view)
    }

    fn lut(&self, id: LutId2d) -> &Lut3dGpu {
        self.lut3d.get(&id.raw()).unwrap_or(&self.identity_lut)
    }
}

fn create_curve_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    samples: &[[f32; ferrous_2d::render::CURVE_LUT_SAMPLES]; 4],
) -> CurveLutGpu {
    let size = ferrous_2d::render::CURVE_LUT_SAMPLES;
    let width = u32::try_from(size).unwrap_or(1);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Pure2D Curve LUT"),
        size: wgpu::Extent3d {
            width,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut data = Vec::with_capacity(size * 4);
    for (((r, g), b), a) in samples[0]
        .iter()
        .zip(&samples[1])
        .zip(&samples[2])
        .zip(&samples[3])
    {
        data.push(ferrous_2d::render::f32_to_f16(*r));
        data.push(ferrous_2d::render::f32_to_f16(*g));
        data.push(ferrous_2d::render::f32_to_f16(*b));
        data.push(ferrous_2d::render::f32_to_f16(*a));
    }
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(&data),
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(width * 8),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    CurveLutGpu {
        _texture: texture,
        view,
    }
}

fn create_lut3d_texture(device: &wgpu::Device, queue: &wgpu::Queue, lut: &Lut3dData2d) -> Lut3dGpu {
    let size = lut.size();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Pure2D 3-D LUT"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: size,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut data = Vec::with_capacity(lut.data().len() * 4);
    for entry in lut.data() {
        data.push(ferrous_2d::render::f32_to_f16(entry[0]));
        data.push(ferrous_2d::render::f32_to_f16(entry[1]));
        data.push(ferrous_2d::render::f32_to_f16(entry[2]));
        data.push(ferrous_2d::render::f32_to_f16(1.0));
    }
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(&data),
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(size * 8),
            rows_per_image: Some(size),
        },
        wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: size,
        },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Lut3dGpu {
        _texture: texture,
        view,
        size,
        domain_min: lut.domain_min(),
        domain_max: lut.domain_max(),
    }
}

// Both effect uniforms must fit one pool slot.
const _: () = assert!(
    std::mem::size_of::<BlurUniform2d>() as u64 <= EffectUniformPool::SLOT_SIZE
        && std::mem::size_of::<ferrous_2d::render::EffectUniform2d>() as u64
            <= EffectUniformPool::SLOT_SIZE
        && std::mem::size_of::<FinishingUniform2d>() as u64 <= EffectUniformPool::SLOT_SIZE
);

/// Pooled uniform buffers for the full-target pass of one frame (blur, effect
/// composite, mask).
///
/// Each pass owns its buffer, because `queue.write_buffer` is ordered with
/// respect to submission, not with respect to encoded passes: a single shared
/// buffer would make every pass read the last write.
#[derive(Default)]
struct EffectUniformPool {
    buffers: Vec<wgpu::Buffer>,
    used: usize,
}

impl EffectUniformPool {
    /// Uniform size each slot is created with (a wgpu alignment-friendly
    /// power of two; both effect uniforms fit).
    const SLOT_SIZE: u64 = 512;

    /// Returns the next free buffer, growing the pool on demand.
    fn next(&mut self, device: &wgpu::Device) -> &wgpu::Buffer {
        if self.used == self.buffers.len() {
            self.buffers
                .push(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Pure2D Effect Uniform"),
                    size: Self::SLOT_SIZE,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            ferrous_core::memory::register_gpu(
                "2d:effect uniform pool",
                self.buffers.len() as u64 * Self::SLOT_SIZE,
                ferrous_core::memory::Subsystem::Renderer2d,
            );
        }
        let index = self.used;
        self.used += 1;
        &self.buffers[index]
    }

    /// Rewinds the pool for a new frame.
    fn reset(&mut self) {
        self.used = 0;
    }
}

/// Per-format pipelines and the pooled textures for the layered Pure2D path.
struct LayerResources {
    /// Format the layer textures actually use (`Rgba16Float`, or the target
    /// format when the adapter cannot blend `Rgba16Float`).
    format: wgpu::TextureFormat,
    /// Format the root stream and the root composites write to.  In Pure2D
    /// this is the `Rgba16Float` root when available; elsewhere it is the
    /// renderer's output format.
    target_format: wgpu::TextureFormat,
    /// Pipeline set for the layer format.
    sprite: SpritePipeline,
    shape: ShapePipeline,
    text: Text2dPipeline,
    mesh: TexturedMeshPipeline,
    /// Pipeline set for the target format (root stream drawn after the layers).
    root_sprite: SpritePipeline,
    root_shape: ShapePipeline,
    root_text: Text2dPipeline,
    root_mesh: TexturedMeshPipeline,
    /// Composite pipeline writing into a layer-format texture (nested layers).
    composite_layer: CompositePipeline,
    /// Composite pipeline writing into the target format.
    composite_target: CompositePipeline,
    /// Backdrop-aware composite pipeline for the layer format.
    backdrop_layer: ferrous_2d::render::BackdropCompositePipeline,
    /// Backdrop-aware composite pipeline for the target format.
    backdrop_target: ferrous_2d::render::BackdropCompositePipeline,
    /// Separable Gaussian blur pipeline (layer format).
    blur_effect: BlurEffectPipeline,
    /// Drop-shadow / glow composite pipeline (layer format).
    composite_effect: EffectCompositePipeline,
    /// Alpha / luma mask multiply pipeline (layer format).
    mask: MaskPipeline,
    /// Per-pixel finishing-pass pipeline (layer format).
    finishing_effect: FinishingEffectPipeline,
    /// Two-input displacement pipeline (layer format).
    displacement_effect: DisplacementEffectPipeline,
    /// Destination snapshot for the root plan.
    root_backdrop: Option<BackdropTexture>,
    /// Destination snapshots for nested layers, indexed by layer index.
    layer_backdrops: Vec<Option<BackdropTexture>>,
    /// Effect scratch textures, indexed by layer index.
    effect_targets: Vec<Option<EffectTargets>>,
    /// Linear (or nearest) clamp sampler shared by all layer textures.
    sampler: wgpu::Sampler,
    /// Pooled textures, indexed by layer index (`None` = never used/empty).
    textures: Vec<Option<LayerTexture>>,
    /// Total textures created since the pool was last invalidated.
    textures_allocated: u64,
    /// Target size the pool was built for; a resize invalidates it.
    width: u32,
    height: u32,
}

/// One draw in a layer's render plan, with ranges into the shared uploads.
enum PlanItem {
    /// `[start, start+count)` of the shape upload.
    Shapes {
        start: u32,
        count: u32,
        blend: BlendMode2d,
    },
    /// `[start, start+count)` of the sprite upload for one texture.
    Sprites {
        texture_id: u32,
        start: u32,
        count: u32,
        blend: BlendMode2d,
    },
    /// `[start, start+count)` of the mesh index upload for one texture.
    Meshes {
        texture_id: u32,
        start: u32,
        count: u32,
        blend: BlendMode2d,
    },
    /// `[start, start+count)` of the text upload for one font.
    Text {
        font: FontId2d,
        start: u32,
        count: u32,
        blend: BlendMode2d,
    },
    /// Composite `layer` into the current destination.
    Composite {
        layer: u32,
        blend: ferrous_2d::render::CompositeMode2d,
        /// Index of the opacity instance in the composite instance buffer.
        instance: u32,
    },
}

/// `true` when a layer contains no draw call, directly or through nested layers.
fn layer_subtree_is_empty(layers: &[LayerRecord], index: u32) -> bool {
    let record = &layers[index as usize];
    record.cmds.iter().all(|cmd| match cmd {
        FrameCmd2d::Layer { index } => layer_subtree_is_empty(layers, *index),
        _ => false,
    })
}

/// Plans one layer's own stream and its mask source (if any) into `plans`.
///
/// A masked layer's source is planned first and rendered before it, but is not
/// composited into the layer; the layer multiplies its finished image by the
/// source's coverage instead.  An empty source still gets an empty plan and an
/// order entry, so its texture is cleared to a deterministic transparent black
/// (coverage 0, or 1 when the mask is inverted).
#[allow(clippy::too_many_arguments)]
fn plan_layer_stream(
    layers: &[LayerRecord],
    empty: &[bool],
    index: u32,
    shapes: &mut Vec<ferrous_2d::render::ShapeGpu>,
    sprites: &mut Vec<ferrous_2d::render::SpriteInstance>,
    mesh_vertices: &[MeshVertex2d],
    mesh_indices: &[u32],
    mesh_vertex_upload: &mut Vec<MeshVertex2d>,
    mesh_index_upload: &mut Vec<u32>,
    texts: &mut Vec<TextInstance>,
    premultiplied: &std::collections::HashSet<u32>,
    plans: &mut Vec<Vec<PlanItem>>,
    order: &mut Vec<u32>,
    composites: &mut Vec<CompositeInstance>,
    sort_buffers: &mut Vec<Vec<usize>>,
    depth: usize,
) {
    let record = &layers[index as usize];
    if let Some(source) = record.mask_source {
        while plans.len() <= source as usize {
            plans.push(Vec::new());
        }
        let mut items = std::mem::take(&mut plans[source as usize]);
        items.clear();
        if !empty[source as usize] {
            build_layer_plan(
                &layers[source as usize].cmds,
                layers,
                empty,
                shapes,
                sprites,
                mesh_vertices,
                mesh_indices,
                mesh_vertex_upload,
                mesh_index_upload,
                texts,
                premultiplied,
                plans,
                order,
                composites,
                sort_buffers,
                depth + 1,
                &mut items,
            );
        }
        plans[source as usize] = items;
        order.push(source);
    }
    while plans.len() <= index as usize {
        plans.push(Vec::new());
    }
    let mut items = std::mem::take(&mut plans[index as usize]);
    items.clear();
    build_layer_plan(
        &layers[index as usize].cmds,
        layers,
        empty,
        shapes,
        sprites,
        mesh_vertices,
        mesh_indices,
        mesh_vertex_upload,
        mesh_index_upload,
        texts,
        premultiplied,
        plans,
        order,
        composites,
        sort_buffers,
        depth + 1,
        &mut items,
    );
    plans[index as usize] = items;
    order.push(index);
}

/// Appends one arena mesh draw to the painter-ordered mesh uploads.
///
/// Arena indices are absolute in the arena's vertex list; the upload rebases
/// them on the current upload vertex base so several meshes sharing a texture
/// collapse into one indexed draw.  Out-of-range arena ranges are treated as
/// empty instead of panicking.
fn copy_mesh_draw(
    draw: &MeshDraw2d,
    mesh_vertices: &[MeshVertex2d],
    mesh_indices: &[u32],
    mesh_vertex_upload: &mut Vec<MeshVertex2d>,
    mesh_index_upload: &mut Vec<u32>,
) {
    let vertex_start = usize::try_from(draw.first_vertex).unwrap_or(usize::MAX);
    let vertex_end = vertex_start.saturating_add(usize::try_from(draw.vertex_count).unwrap_or(0));
    let index_start = usize::try_from(draw.first_index).unwrap_or(usize::MAX);
    let index_end = index_start.saturating_add(usize::try_from(draw.index_count).unwrap_or(0));
    if vertex_end > mesh_vertices.len() || index_end > mesh_indices.len() {
        return;
    }
    let Some(base) = u32::try_from(mesh_vertex_upload.len()).ok() else {
        return;
    };
    mesh_vertex_upload.extend_from_slice(&mesh_vertices[vertex_start..vertex_end]);
    mesh_index_upload.extend(
        mesh_indices[index_start..index_end]
            .iter()
            .map(|index| index.wrapping_sub(draw.first_vertex).wrapping_add(base)),
    );
}

/// Builds the z-sorted, run-coalesced plan for one command stream and appends
/// its instances to the shared uploads.
///
/// Nested layers are planned first (post-order) into `plans` (indexed by layer
/// index) and their indices appended to `order`; `out` receives this stream's
/// own items. The per-layer `Vec`s live in `plans` across frames, so steady
/// state does not allocate for them.
#[allow(clippy::too_many_arguments)]
fn build_layer_plan(
    cmds: &[FrameCmd2d],
    layers: &[LayerRecord],
    empty: &[bool],
    shapes: &mut Vec<ferrous_2d::render::ShapeGpu>,
    sprites: &mut Vec<ferrous_2d::render::SpriteInstance>,
    mesh_vertices: &[MeshVertex2d],
    mesh_indices: &[u32],
    mesh_vertex_upload: &mut Vec<MeshVertex2d>,
    mesh_index_upload: &mut Vec<u32>,
    texts: &mut Vec<TextInstance>,
    premultiplied: &std::collections::HashSet<u32>,
    plans: &mut Vec<Vec<PlanItem>>,
    order: &mut Vec<u32>,
    composites: &mut Vec<CompositeInstance>,
    sort_buffers: &mut Vec<Vec<usize>>,
    depth: usize,
    out: &mut Vec<PlanItem>,
) {
    while sort_buffers.len() <= depth {
        sort_buffers.push(Vec::new());
    }
    let mut sort_order = std::mem::take(&mut sort_buffers[depth]);
    sort_order.clear();
    sort_order.extend(0..cmds.len());
    sort_order.sort_by(|&a, &b| {
        cmds[a]
            .depth(layers)
            .total_cmp(&cmds[b].depth(layers))
            .then_with(|| cmds[a].kind_order().cmp(&cmds[b].kind_order()))
            .then_with(|| a.cmp(&b))
    });

    let mut i = 0usize;
    while i < sort_order.len() {
        match &cmds[sort_order[i]] {
            FrameCmd2d::Shape { blend, .. } => {
                let start = shapes.len() as u32;
                let blend = *blend;
                while i < sort_order.len() {
                    match &cmds[sort_order[i]] {
                        FrameCmd2d::Shape {
                            instance,
                            blend: command_blend,
                        } if *command_blend == blend => {
                            shapes.push(ferrous_2d::render::ShapeGpu::pack(instance));
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(PlanItem::Shapes {
                    start,
                    count: shapes.len() as u32 - start,
                    blend,
                });
            }
            FrameCmd2d::Sprite {
                texture_id, blend, ..
            } => {
                let start = sprites.len() as u32;
                let texture_id = *texture_id;
                let blend = *blend;
                while i < sort_order.len() {
                    match &cmds[sort_order[i]] {
                        FrameCmd2d::Sprite {
                            texture_id: command_texture,
                            instance,
                            blend: command_blend,
                        } if *command_texture == texture_id && *command_blend == blend => {
                            let mut instance = *instance;
                            if premultiplied.contains(&texture_id) {
                                instance.properties[3] = 1.0;
                            }
                            sprites.push(instance);
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(PlanItem::Sprites {
                    texture_id,
                    start,
                    count: sprites.len() as u32 - start,
                    blend,
                });
            }
            FrameCmd2d::Mesh {
                texture_id, blend, ..
            } => {
                let start = mesh_index_upload.len() as u32;
                let texture_id = *texture_id;
                let blend = *blend;
                while i < sort_order.len() {
                    match &cmds[sort_order[i]] {
                        FrameCmd2d::Mesh {
                            texture_id: command_texture,
                            blend: command_blend,
                            first_vertex,
                            vertex_count,
                            first_index,
                            index_count,
                            ..
                        } if *command_texture == texture_id && *command_blend == blend => {
                            copy_mesh_draw(
                                &MeshDraw2d {
                                    texture_id: *command_texture,
                                    depth: 0.0,
                                    blend: *command_blend,
                                    first_vertex: *first_vertex,
                                    vertex_count: *vertex_count,
                                    first_index: *first_index,
                                    index_count: *index_count,
                                },
                                mesh_vertices,
                                mesh_indices,
                                mesh_vertex_upload,
                                mesh_index_upload,
                            );
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(PlanItem::Meshes {
                    texture_id,
                    start,
                    count: mesh_index_upload.len() as u32 - start,
                    blend,
                });
            }
            FrameCmd2d::Text { font, blend, .. } => {
                let start = texts.len() as u32;
                let font = *font;
                let blend = *blend;
                while i < sort_order.len() {
                    match &cmds[sort_order[i]] {
                        FrameCmd2d::Text {
                            font: command_font,
                            instance,
                            blend: command_blend,
                        } if *command_font == font && *command_blend == blend => {
                            texts.push(*instance);
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(PlanItem::Text {
                    font,
                    start,
                    count: texts.len() as u32 - start,
                    blend,
                });
            }
            FrameCmd2d::Layer { index } => {
                let index = *index;
                if !empty[index as usize] {
                    plan_layer_stream(
                        layers,
                        empty,
                        index,
                        shapes,
                        sprites,
                        mesh_vertices,
                        mesh_indices,
                        mesh_vertex_upload,
                        mesh_index_upload,
                        texts,
                        premultiplied,
                        plans,
                        order,
                        composites,
                        sort_buffers,
                        depth,
                    );
                    let instance = composites.len() as u32;
                    let blend = layers[index as usize].desc.blend;
                    composites.push(CompositeInstance {
                        opacity: layers[index as usize].desc.opacity,
                        mode: blend.shader_id(),
                    });
                    out.push(PlanItem::Composite {
                        layer: index,
                        blend: layers[index as usize].desc.blend,
                        instance,
                    });
                }
                i += 1;
            }
        }
    }
    sort_buffers[depth] = sort_order;
}

/// A registered 2D font: its baked atlas and the bind group that samples it.
struct Font2dEntry {
    /// Inputs the atlas was baked from; equal keys share one entry.
    key: ferrous_font::FontKey,
    font: std::sync::Arc<ferrous_font::Font>,
    /// The Pure2D text bind group, created on the first Pure2D text draw.
    ///
    /// Building it needs the Pure2D `Renderer2d`'s text layout, and building
    /// that renderer allocates its instance, camera and mesh buffers. A
    /// `Flat2D` app draws text through the GUI renderer and never needs it, so
    /// registering its UI font must not materialize the 2-D renderer (prompt
    /// 15 Phase 9D Part B).
    bind_group: std::sync::OnceLock<std::sync::Arc<wgpu::BindGroup>>,
}

impl Font2dEntry {
    /// The Pure2D text bind group for this atlas, created on first use.
    fn bind_group(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
    ) -> &std::sync::Arc<wgpu::BindGroup> {
        self.bind_group.get_or_init(|| {
            std::sync::Arc::new(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("2D Font Bind Group"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&self.font.atlas.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.font.atlas.sampler),
                    },
                ],
            }))
        })
    }
}

/// World-space axis-aligned bounding box `(min, max)` of a [`ShapeInstance`]'s
/// canonical quad, used by the Pure2D culling pass.
///
/// The instance's `Mat4` maps a canonical local quad to world space.  The
/// shader has two canonical quads:
///
/// - rounded-rect / circle / line family: `[-0.5, 0.5]^2` (`vertex_index`-based
///   corners are re-centred by `0.5` in `shape_2d.wgsl`);
/// - triangle (`params.w > 1.5`, see `SHAPE_KIND_TRIANGLE`): `[0, 1]^2`, with
///   `c0 = b - a`, `c1 = c - a`, `c3 = a` (the triangle itself is contained).
///
/// Transforming the four corners and taking their min/max yields a world-space
/// AABB that contains the rendered geometry.  It is **conservative but not the
/// tight SDF bounds**: for lines the round/square caps sit exactly on the quad
/// edge, so the AABB is tight; the fragment shader's AA band and the sub-pixel
/// line widening extend a few pixels past it, which is why the cull rect is
/// expanded by a margin before testing.  No constructor produces geometry
/// outside its canonical quad.
#[inline]
fn shape_world_aabb(s: &ferrous_2d::render::ShapeInstance) -> (glam::Vec2, glam::Vec2) {
    s.world_aabb()
}

/// World-space AABB of a [`SpriteInstance`].  `sprite_2d.wgsl` maps the
/// canonical `[-0.5, 0.5]^2` quad through the instance matrix (no AA expansion),
/// so this is exact.
#[inline]
fn sprite_world_aabb(s: &ferrous_2d::render::SpriteInstance) -> (glam::Vec2, glam::Vec2) {
    let c0 = glam::Vec2::new(s.transform_c0[0], s.transform_c0[1]);
    let c1 = glam::Vec2::new(s.transform_c1[0], s.transform_c1[1]);
    let c3 = glam::Vec2::new(s.transform_c3[0], s.transform_c3[1]);
    let mut min = glam::Vec2::splat(f32::INFINITY);
    let mut max = glam::Vec2::splat(f32::NEG_INFINITY);
    for (lx, ly) in [(-0.5f32, -0.5f32), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)] {
        let p = c3 + c0 * lx + c1 * ly;
        min = min.min(p);
        max = max.max(p);
    }
    (min, max)
}

/// Standard separating-axis AABB overlap test.  Touching counts as overlap
/// (the cull rect already carries the AA margin).
#[inline]
fn aabb_intersects(
    min: glam::Vec2,
    max: glam::Vec2,
    rect_min: glam::Vec2,
    rect_max: glam::Vec2,
) -> bool {
    min.x <= rect_max.x && max.x >= rect_min.x && min.y <= rect_max.y && max.y >= rect_min.y
}

/// | `Full3D` | yes | yes |
/// | `Flat2D` | no (skipped) | yes (clears to `world_pass.clear_color`) |
///
/// Set via [`Renderer::set_mode`].  The default is [`RendererMode::Full3D`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RendererMode {
    /// Full 3-D pipeline: prepass -> SSAO -> world -> style -> gizmos -> post-process -> UI.
    #[default]
    Full3D,
    /// 2-D GUI-only pipeline: the UI pass clears the surface directly.
    /// WorldPass, render-style passes, gizmos, and post-process are all skipped.
    /// Use this ONLY for pure Dear-ImGui / GUI overlays with no geometric 2D.
    Flat2D,
    /// Pure 2-D pipeline: shapes + sprites rendered directly to the swapchain.
    /// WorldPass, SSAO, prepass, gizmos, particles, and post-process are all skipped.
    /// The camera is automatically configured as orthographic pixel-perfect
    /// (1 world-unit = 1 pixel, origin at screen center) when using `enable_pure_2d()`.
    /// Use this for 2D games, mathematical visualizations, and animation tools.
    Pure2D,
}

/// Why [`Renderer::update_sprite_texture`] rejected an in-place update.
///
/// The error is typed instead of a boolean so a caller can tell a stale id
/// from a resized frame; a resized frame must be freed and registered again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextureUpdateError {
    /// A width or height of zero.
    ZeroSize,
    /// The id was never registered, or it was already freed.
    UnknownTexture {
        /// The rejected id.
        id: u32,
    },
    /// The data is not `width * height * 4` bytes.
    SizeMismatch {
        /// Required length.
        expected: usize,
        /// Supplied length.
        actual: usize,
    },
    /// The registered texture has different dimensions.
    DimensionsMismatch {
        /// Registered dimensions.
        expected: (u32, u32),
        /// Requested dimensions.
        actual: (u32, u32),
    },
}

impl std::fmt::Display for TextureUpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ZeroSize => write!(f, "texture width and height must be at least 1"),
            Self::UnknownTexture { id } => write!(f, "sprite texture {id} is not registered"),
            Self::SizeMismatch { expected, actual } => write!(
                f,
                "texture data is {actual} bytes but {expected} are required (w*h*4)"
            ),
            Self::DimensionsMismatch { expected, actual } => write!(
                f,
                "texture is {}x{} but the update is {}x{}; free and register a new size",
                expected.0, expected.1, actual.0, actual.1
            ),
        }
    }
}

impl std::error::Error for TextureUpdateError {}

/// Top-level renderer.
///
/// Holds GPU resources and executes a list of [`RenderPass`] stages each frame
/// using the two-phase **prepare -> execute** pattern.
///
/// ## Built-in passes
/// `WorldPass` (3-D/2-D geometry) and `UiPass` (GUI overlay) are always present
/// as typed fields, giving direct access without any downcast.
///
/// ## Custom passes
/// Call [`Renderer::add_pass`] to append extra passes. They execute after
/// the built-in ones and receive `on_resize` / `on_attach` automatically.
///
/// ## 2-D / 3-D support
/// Both modes work simultaneously. Use an orthographic camera for 2-D,
/// perspective for 3-D. The pipeline is the same either way.
/// One recorded 2D view (multi-viewport Pure2D path).
#[derive(Clone, Copy, Debug)]
struct View2dCommand {
    /// Pixel rect `[x, y, w, h]` in the render target.
    rect: [f32; 4],
    view_proj: glam::Mat4,
    shape_start: usize,
    shape_end: usize,
    /// Draw the grid + retained static batches for this view (background
    /// views). Overlay-only views skip them so the scene is not drawn twice.
    background: bool,
}

/// Builds `value` and records one startup-trace mark with the builder's name
/// and the wall-clock time it took.
///
/// The trace only exists when `AppConfig::startup_trace` (or
/// `FERROUS_TRACE_STARTUP`) is on; the `format!` cost is paid once per build,
/// never per frame, so a slow shader compile is visible in the report.
fn time_pipeline<T>(name: &str, build: impl FnOnce() -> T) -> T {
    let start = ferrous_core::time::Instant::now();
    let value = build();
    ferrous_core::startup::mark(&format!(
        "pipeline: {name} ({:.1} ms)",
        start.elapsed().as_secs_f64() * 1000.0
    ));
    value
}

/// Lazily constructed [`Renderer2d`] for one output configuration.
///
/// A mode pays only for the 2-D pipeline set it draws: `Flat2D` (GUI only)
/// never builds one, `Pure2D` builds the swapchain variant on the first frame
/// and `Full3D` builds the HDR overlay variant alongside the 3-D group.  The
/// [`Deref`](std::ops::Deref) implementation keeps the historical
/// `renderer.renderer_2d_*` call sites compiling; the inherent methods below
/// shadow the ones the engine calls outside a render path (setters and
/// counters) so they defer to the first materialization instead of forcing it.
pub struct Renderer2dSlot {
    device: Arc<wgpu::Device>,
    format: wgpu::TextureFormat,
    depth_format: Option<wgpu::TextureFormat>,
    sample_count: u32,
    cache: Option<Arc<wgpu::PipelineCache>>,
    label: &'static str,
    /// Interior-mutability cell so `Deref` can build on demand and never panics.
    cell: std::sync::OnceLock<Box<Renderer2d>>,
    /// Pending settings applied when the renderer is first built.
    pending_scratch_reuse: bool,
    pending_pixel_ratio_bits: std::sync::atomic::AtomicU32,
    pending_legacy: std::sync::atomic::AtomicU32,
    pending_blend_space: std::sync::atomic::AtomicU32,
    /// Draw format requested before the slot was built.
    pending_output_format: std::sync::Mutex<Option<wgpu::TextureFormat>>,
    pending_dash: std::sync::Mutex<[[f32; 8]; 16]>,
    pending_gradient: Vec<[f32; 4]>,
    pending_grid: Option<ferrous_2d::render::types::Grid2dParams>,
}

impl Renderer2dSlot {
    /// Creates an unbuilt slot for one output configuration.
    fn new(
        device: Arc<wgpu::Device>,
        format: wgpu::TextureFormat,
        depth_format: Option<wgpu::TextureFormat>,
        sample_count: u32,
        cache: Option<Arc<wgpu::PipelineCache>>,
        label: &'static str,
    ) -> Self {
        Self {
            device,
            format,
            depth_format,
            sample_count,
            cache,
            label,
            cell: std::sync::OnceLock::new(),
            pending_scratch_reuse: true,
            pending_pixel_ratio_bits: std::sync::atomic::AtomicU32::new(1.0f32.to_bits()),
            pending_legacy: std::sync::atomic::AtomicU32::new(0),
            pending_blend_space: std::sync::atomic::AtomicU32::new(0),
            pending_output_format: std::sync::Mutex::new(None),
            pending_dash: std::sync::Mutex::new([[0.0; 8]; 16]),
            pending_gradient: Vec::new(),
            pending_grid: None,
        }
    }

    /// Materializes the renderer on first use, applying every deferred setting.
    ///
    /// `Deref` uses this, so reading a slot never panics: the first read builds
    /// exactly the pipeline banks it needs (the banks themselves stay lazy).
    fn materialize(&self) -> &Renderer2d {
        self.cell.get_or_init(|| {
            let start = ferrous_core::time::Instant::now();
            let format = self
                .pending_output_format
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .unwrap_or(self.format);
            let mut renderer = Renderer2d::new_lazy(
                self.device.clone(),
                format,
                self.depth_format,
                self.sample_count,
                1024,
                self.cache.clone(),
            );
            renderer.set_scratch_reuse(self.pending_scratch_reuse);
            renderer.set_pixel_ratio(f32::from_bits(
                self.pending_pixel_ratio_bits
                    .load(std::sync::atomic::Ordering::Relaxed),
            ));
            renderer.set_legacy_2d(
                self.pending_legacy
                    .load(std::sync::atomic::Ordering::Relaxed)
                    != 0,
            );
            {
                let table = self
                    .pending_dash
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                for id in 1..16 {
                    if table[id][0] > 0.0 {
                        renderer.set_dash_pattern(id as u8, &table[id]);
                    }
                }
            }
            renderer.set_blend_space(
                match self
                    .pending_blend_space
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    1 => BlendSpace2d::Srgb,
                    _ => BlendSpace2d::Linear,
                },
            );
            if !self.pending_gradient.is_empty() {
                renderer.set_gradient_table(&self.pending_gradient);
            }
            if let Some(grid) = self.pending_grid {
                renderer.set_grid(Some(grid));
            }
            ferrous_core::startup::mark(&format!(
                "pipeline: {} 2D set ({:.1} ms)",
                self.label,
                start.elapsed().as_secs_f64() * 1000.0
            ));
            Box::new(renderer)
        })
    }

    /// Sets the blend space of the built renderer, or records it for the build.
    ///
    /// Called from `Renderer::set_blend_space_2d`; the pipelines never change,
    /// only the camera uniform does.
    pub fn set_blend_space(&mut self, space: BlendSpace2d) {
        self.pending_blend_space
            .store(space.code(), std::sync::atomic::Ordering::Relaxed);
        if let Some(renderer) = self.cell.get_mut() {
            renderer.set_blend_space(space);
        }
    }

    /// Requests a draw format, rebuilding the banks if the renderer is built.
    pub fn set_output_format(&mut self, format: wgpu::TextureFormat) {
        if let Some(renderer) = self.cell.get_mut() {
            renderer.set_output_format(format);
        } else {
            *self
                .pending_output_format
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(format);
        }
    }

    /// Builds the 2-D renderer on first use and returns it.
    ///
    /// Safe to call from `&self`; unlike raw field access it can never panic.
    pub fn ensure(&self) -> &Renderer2d {
        self.materialize()
    }

    /// Whether the 2-D renderer (its buffers) has been built.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.cell.get().is_some()
    }

    /// Safe immutable accessor for the built renderer, or `None` if unbuilt.
    #[must_use]
    pub fn renderer(&self) -> Option<&Renderer2d> {
        self.cell.get().map(|renderer| &**renderer)
    }

    /// Enables/disables scratch reuse without forcing materialization.
    pub fn set_scratch_reuse(&mut self, enabled: bool) {
        self.pending_scratch_reuse = enabled;
        if let Some(renderer) = self.cell.get_mut() {
            renderer.set_scratch_reuse(enabled);
        }
    }

    /// Records the device-pixels-per-logical-pixel ratio without forcing
    /// materialization.
    pub fn set_pixel_ratio(&self, ratio: f32) {
        let ratio = if ratio.is_finite() && ratio > 0.0 {
            ratio
        } else {
            1.0
        };
        self.pending_pixel_ratio_bits
            .store(ratio.to_bits(), std::sync::atomic::Ordering::Relaxed);
        if let Some(renderer) = self.cell.get() {
            renderer.set_pixel_ratio(ratio);
        }
    }

    /// Current device-pixels-per-logical-pixel ratio, even while unbuilt.
    #[must_use]
    pub fn pixel_ratio(&self) -> f32 {
        match self.cell.get() {
            Some(renderer) => renderer.pixel_ratio(),
            None => f32::from_bits(
                self.pending_pixel_ratio_bits
                    .load(std::sync::atomic::Ordering::Relaxed),
            ),
        }
    }

    /// Selects the legacy 2-D line stabiliser without forcing materialization.
    pub fn set_legacy_2d(&self, legacy: bool) {
        self.pending_legacy.store(
            if legacy { 1 } else { 0 },
            std::sync::atomic::Ordering::Relaxed,
        );
        if let Some(renderer) = self.cell.get() {
            renderer.set_legacy_2d(legacy);
        }
    }

    /// Registers a shader dash pattern without forcing materialization.
    pub fn set_dash_pattern(&self, id: u8, lengths: &[f32]) {
        if id == 0 {
            return;
        }
        {
            let mut table = self
                .pending_dash
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let slot = &mut table[(id as usize).min(15)];
            *slot = [0.0; 8];
            for (dst, &src) in slot.iter_mut().zip(lengths.iter()) {
                if src.is_finite() && src > 0.0 {
                    *dst = src;
                }
            }
        }
        if let Some(renderer) = self.cell.get() {
            renderer.set_dash_pattern(id, lengths);
        }
    }

    /// Uploads the gradient table without forcing materialization.
    pub fn set_gradient_table(&mut self, table: &[[f32; 4]]) {
        self.pending_gradient.clear();
        self.pending_gradient.extend_from_slice(table);
        if let Some(renderer) = self.cell.get_mut() {
            renderer.set_gradient_table(table);
        }
    }

    /// Enables/disables the procedural grid without forcing materialization.
    pub fn set_grid(&mut self, params: Option<ferrous_2d::render::types::Grid2dParams>) {
        self.pending_grid = params;
        if let Some(renderer) = self.cell.get_mut() {
            renderer.set_grid(params);
        }
    }

    /// Whether a grid pass will be drawn, even while unbuilt.
    #[must_use]
    pub fn has_grid(&self) -> bool {
        match self.cell.get() {
            Some(renderer) => renderer.has_grid(),
            None => self.pending_grid.is_some(),
        }
    }

    /// Resets the frame counters; a no-op while the set is unbuilt.
    pub fn reset_frame_counters(&self) {
        if let Some(renderer) = self.cell.get() {
            renderer.reset_frame_counters();
        }
    }

    /// Snapshots the frame counters; zeroes while the set is unbuilt.
    #[must_use]
    pub fn frame_counters(&self) -> ferrous_2d::render::Frame2dCounters {
        match self.cell.get() {
            Some(renderer) => renderer.frame_counters(),
            None => ferrous_2d::render::Frame2dCounters::default(),
        }
    }
}

impl std::ops::Deref for Renderer2dSlot {
    type Target = Renderer2d;

    fn deref(&self) -> &Renderer2d {
        self.materialize()
    }
}

impl std::ops::DerefMut for Renderer2dSlot {
    fn deref_mut(&mut self) -> &mut Renderer2d {
        self.materialize();
        self.cell
            .get_mut()
            .expect("the 2D renderer was just materialized")
    }
}

/// Lazily built 3-D [`PipelineLayouts`].
///
/// A UI-only `Flat2D` app never creates the bind-group and pipeline layouts the
/// 3-D passes need; `Deref` materializes them on the first 3-D access and the
/// startup mark makes the (layout-only) cost visible.
#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
pub struct PipelineLayoutsSlot {
    device: Arc<wgpu::Device>,
    cell: std::sync::OnceLock<Box<PipelineLayouts>>,
}

#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
impl PipelineLayoutsSlot {
    fn new(device: Arc<wgpu::Device>) -> Self {
        Self {
            device,
            cell: std::sync::OnceLock::new(),
        }
    }

    /// The layouts, built on first access.
    pub fn ensure(&self) -> &PipelineLayouts {
        self.materialize()
    }

    /// Whether the layouts have been built.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.cell.get().is_some()
    }

    /// Safe accessor: `None` until something needs the 3-D layouts.
    #[must_use]
    pub fn get(&self) -> Option<&PipelineLayouts> {
        self.cell.get().map(|layouts| &**layouts)
    }

    fn materialize(&self) -> &PipelineLayouts {
        self.cell.get_or_init(|| {
            let start = ferrous_core::time::Instant::now();
            let layouts = Box::new(PipelineLayouts::new(&self.device));
            ferrous_core::startup::mark(&format!(
                "pipeline: 3D layouts ({:.1} ms)",
                start.elapsed().as_secs_f64() * 1000.0
            ));
            layouts
        })
    }
}

#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
impl std::ops::Deref for PipelineLayoutsSlot {
    type Target = PipelineLayouts;

    fn deref(&self) -> &PipelineLayouts {
        self.materialize()
    }
}

#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
impl std::ops::DerefMut for PipelineLayoutsSlot {
    fn deref_mut(&mut self) -> &mut PipelineLayouts {
        self.materialize();
        self.cell
            .get_mut()
            .expect("the 3-D layouts were just materialized")
    }
}

/// Lazily built [`CameraSystem`] (CPU camera + GPU uniform).
///
/// `Flat2D` frames use an identity camera packet and never touch this slot, so
/// a GUI-only app does not allocate the camera uniform.  `Deref` builds on
/// demand; `set_aspect` records a pending aspect without building, so a resize
/// in `Flat2D` cannot force the camera.
pub struct CameraSlot {
    device: Arc<wgpu::Device>,
    aspect_bits: std::sync::atomic::AtomicU32,
    cell: std::sync::OnceLock<Box<CameraSystem>>,
}

impl CameraSlot {
    fn new(device: Arc<wgpu::Device>, width: u32, height: u32) -> Self {
        let aspect = if width == 0 || height == 0 {
            1.0
        } else {
            width as f32 / height as f32
        };
        Self {
            device,
            aspect_bits: std::sync::atomic::AtomicU32::new(aspect.to_bits()),
            cell: std::sync::OnceLock::new(),
        }
    }

    /// Records an aspect ratio; applies immediately only if the camera exists.
    pub fn set_aspect(&mut self, aspect: f32) {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        self.aspect_bits
            .store(aspect.to_bits(), std::sync::atomic::Ordering::Relaxed);
        if let Some(camera) = self.cell.get_mut() {
            camera.set_aspect(aspect);
        }
    }

    /// The camera system, built on first access.
    pub fn ensure(&self) -> &CameraSystem {
        self.materialize()
    }

    /// Whether the camera system has been built.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.cell.get().is_some()
    }

    /// Safe accessor: `None` until something needs the camera.
    #[must_use]
    pub fn get(&self) -> Option<&CameraSystem> {
        self.cell.get().map(|camera| &**camera)
    }

    fn materialize(&self) -> &CameraSystem {
        self.cell.get_or_init(|| {
            let start = ferrous_core::time::Instant::now();
            let aspect =
                f32::from_bits(self.aspect_bits.load(std::sync::atomic::Ordering::Relaxed));
            let camera = Camera {
                eye: glam::Vec3::new(0.0, 0.0, 5.0),
                target: glam::Vec3::ZERO,
                up: glam::Vec3::Y,
                projection: ferrous_core::scene::camera::Projection::Perspective {
                    fov_y_radians: 45.0f32.to_radians(),
                    aspect_ratio: aspect,
                    z_near: 0.1,
                    z_far: 2000.0,
                },
                controller: {
                    let mut controller = Controller::new();
                    controller.speed = 0.0;
                    controller.mouse_sensitivity = 0.0;
                    controller
                },
            };
            let layout = crate::pipeline::layout::create_camera_bind_group_layout(&self.device);
            let gpu = GpuCamera::new(&self.device, &camera, &layout);
            ferrous_core::startup::mark(&format!(
                "pipeline: camera ({:.1} ms)",
                start.elapsed().as_secs_f64() * 1000.0
            ));
            Box::new(CameraSystem {
                camera,
                orbit: OrbitState::default(),
                gpu,
            })
        })
    }
}

impl std::ops::Deref for CameraSlot {
    type Target = CameraSystem;

    fn deref(&self) -> &CameraSystem {
        self.materialize()
    }
}

impl std::ops::DerefMut for CameraSlot {
    fn deref_mut(&mut self) -> &mut CameraSystem {
        self.materialize();
        self.cell
            .get_mut()
            .expect("the camera system was just materialized")
    }
}

pub struct Renderer {
    pub context: EngineContext,
    /// Internal colour + depth target.
    ///
    /// `Flat2D`/`Pure2D` construct it lazily, so the 11.52 MB at 1600x900 are
    /// only allocated when a pass actually renders into it.  `Full3D` keeps the
    /// eager behaviour.
    pub render_target: RenderTargetHandle,

    // -- Built-in passes (direct typed access, zero-cost) --------------------
    /// 3-D world pass: instancing pipelines, shadow map, HDR target and sky.
    ///
    /// `None` in `Flat2D`/`Pure2D` until the first 3-D use (prompt 17 S4); see
    /// [`Renderer::ensure_three_d`].
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    world_pass: Option<WorldPass>,
    #[cfg(feature = "gui")]
    pub ui_pass: UiPass,
    /// Post-process pass: tone mapping + gamma correction.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    post_process_pass: Option<PostProcessPass>,
    /// Additional user-supplied passes executed after the built-ins.
    pub extra_passes: Vec<Box<dyn RenderPass>>,

    // -- Camera (Fase 3: delegated to CameraSystem) ---------------------------
    /// Camera state: CPU camera, orbit controller and GPU uniform.
    ///
    /// Built on first 3-D/Pure2D use; a `Flat2D` frame uses an identity camera
    /// packet and never allocates it.  See [`CameraSlot::is_ready`].
    pub camera_system: CameraSlot,

    // -- Scene (O(1) lookup by id) --------------------------------------------
    /// CPU-side material descriptor cache for detecting changes during sync_world.
    /// Keyed by entity id (u64).
    pub world_material_descs: HashMap<u64, ferrous_core::scene::MaterialDescriptor>,
    /// Storage buffer for instanced World entities.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    instance_buf: Option<InstanceBuffer>,
    /// The million-particle system. `None` until the first 3-D use; absent
    /// entirely in a Flat2D build.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub particle_system: Option<ParticleSystem>,
    /// A copy of the pipeline bind-group layouts; needed when creating
    /// new materials or other GPU resources that rely on them.
    // Note: shared mesh caches (cube/quad/sphere) and mesh_cache are now
    // owned by `frame_builder` (Phase 8).

    // -- Gizmo system (Phase 3: extracted to GizmoSystem) -------------------
    /// Owns the line-list GPU pipeline and per-frame draw queue.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    gizmo_system: Option<GizmoSystem>,
    pub debug_lines: Vec<DebugLine>,

    // -- Per-frame state ------------------------------------------------------
    /// The always-compiled UI-batch recycler (2D and 3D share it).
    frame_builder: FrameBuilder,
    /// The 3D mesh caches and instanced-command builder (absent in a Flat2D
    /// build, where the 3D modules are not compiled).
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    world_builder: Box<WorldBuilder>,
    /// Separate instance buffer for shadow casters.  Not camera-culled.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    shadow_instance_buf: Option<InstanceBuffer>,

    /// Material manager handling textures and bind groups.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    material_registry: Option<MaterialRegistry>,

    // -- Surface info (for registering passes post-construction) --------------
    format: wgpu::TextureFormat,
    sample_count: u32,

    // -- Pure2D blend space (prompt 20 P0) ------------------------------------
    /// Space the Pure2D frame blends and interpolates in.
    blend_space_2d: BlendSpace2d,
    /// `true` when the adapter can blend `Rgba16Float`, so the Pure2D path
    /// renders into a root and presents it once (needed for sRGB blending).
    pure2d_rooted: bool,
    /// Format the Pure2D draw pipelines target (`Rgba16Float` when rooted).
    pure2d_format: wgpu::TextureFormat,
    /// The `Rgba16Float` root the Pure2D pass draws into when rooted.
    two_d_root: Option<PresentTarget>,
    /// The one-pass present that writes the root to the real target.
    two_d_present: Option<PresentPipeline>,
    /// `true` when the caller can hand a non-sRGB view of the target to the
    /// 2D pass (the cheaper sRGB path). Set by the harness and the runner.
    pure2d_encoded_view: bool,
    /// The format the current Pure2D frame draws into (linear direct target,
    /// non-sRGB encoded view, or the `Rgba16Float` root).
    pure2d_active_format: wgpu::TextureFormat,
    /// Consecutive frames the root was not needed; it is retired after
    /// [`ROOT_RETIRE_FRAMES_2D`] so a linear/encoded editor pays nothing.
    pure2d_root_idle_frames: u32,
    /// The space the current frame actually blends in (after any fallback).
    pure2d_frame_space: BlendSpace2d,

    // -- Deferred 3-D state (prompt 17 S4) -------------------------------------
    /// HDRI path kept so the deferred world pass can build its IBL resources.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    hdri_path: Option<std::path::PathBuf>,
    /// Clear colour of the 2-D clear paths, mirrored into the world pass.
    clear_color: wgpu::Color,
    /// Solid sky requested before the world pass existed (`set_background_color`).
    sky_solid: Option<wgpu::Color>,

    // -- Viewport -------------------------------------------------------------
    pub viewport: Viewport,
    width: u32,
    height: u32,

    // -- Renderer mode --------------------------------------------------------
    /// Controls which passes execute each frame.  Defaults to `Full3D`.
    /// Use `set_mode(RendererMode::Flat2D)` for GUI-only applications.
    pub mode: RendererMode,

    // -- Per-frame render statistics ------------------------------------------
    /// Statistics from the most recently completed frame (vertices, triangles,
    /// draw calls).  Updated by `build_base_packet` every frame.
    pub render_stats: RenderStats,

    // -- Runtime render/performance configuration (audit M4/H8/H3) ------------
    /// Runtime-settable config knobs.  See [`Render2dConfig`].
    pub render_2d_config: Render2dConfig,

    // -- Wall-clock frame timing ---------------------------------------------
    /// Wall-clock duration of the last frame in milliseconds.  Written by the
    /// engine runner around the per-frame work; `0.0` when no runner is used
    /// (e.g. the headless harness).  Only meaningful as a same-machine
    /// relative delta " never an absolute fps claim.
    pub frame_ms: f32,
    /// Exponential moving average of [`Self::frame_ms`] (smoothing factor
    /// `1/60`).  Cheap to update, no allocation.
    pub frame_ms_avg: f32,
    /// Number of frames observed by [`Self::record_frame_time`].
    pub frame_count: u64,

    // -- SSAO -----------------------------------------------------------------
    /// Depth-normal prepass (runs before WorldPass).
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    prepass: Option<PrePass>,
    /// SSAO generation pass (half-resolution).
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    ssao_pass: Option<SsaoPass>,
    /// SSAO bilateral blur pass.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    ssao_blur_pass: Option<SsaoBlurPass>,
    /// CPU-side SSAO resources (kernel, noise, params buffers).
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    ssao_resources: Option<SsaoResources>,
    /// GPU skinning pass.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    skinning_pass: Option<SkinningPass>,
    /// When true, SSAO is computed and applied to the IBL ambient term.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub ssao_enabled: bool,
    /// SSAO parameters kept while the resources are not built yet.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    ssao_params: [f32; 4],

    // -- Render style (Phase 7) -----------------------------------------------
    /// Active render style.  Defaults to `RenderStyle::Pbr`.
    pub render_style: RenderStyle,
    /// Cel-shaded pass (active when `render_style == CelShaded`).
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    cel_pass: Option<CelShadedPass>,
    /// Inverted-hull outline pass (active when `CelShaded { outline_width > 0 }`).
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    outline_pass: Option<OutlinePass>,
    /// Flat-shaded pass (active when `render_style == FlatShaded`).
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    flat_pass: Option<FlatShadedPass>,
    /// 3-D pipeline layouts, built on first 3-D use.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pipeline_layouts: PipelineLayoutsSlot,
    /// Cached directional light for per-frame packet injection.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    current_dir_light: crate::resources::DirectionalLightUniform,

    // -- Phase 11: GPU-Driven Rendering --------------------------------------
    /// When `true`, `sync_world` uploads cull data and `do_render` dispatches
    /// the compute cull pass before `WorldPass`. Defaults to `false`.
    #[cfg(feature = "gpu-driven")]
    pub gpu_culling_enabled: bool,
    /// The GPU frustum-cull compute pass. Created lazily the first time
    /// `enable_gpu_culling(true)` is called.
    #[cfg(feature = "gpu-driven")]
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    cull_pass: Option<CullPass>,

    // -- Antialiasing (Phase AA) ----------------------------------------------
    /// Configurable antialiasing post-process (FXAA / SMAA / None).
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    aa_pass: Option<crate::passes::AntialiasingPass>,

    // -- Technical 2D Rendering -----------------------------------------------
    /// 2-D renderer for the Full3D overlay (HDR format, world MSAA sample count).
    ///
    /// Built on the first 3-D use, never at `Flat2D`/`Pure2D` construction; use
    /// [`Renderer2dSlot::is_ready`] to observe the lazy state.
    pub renderer_2d: Renderer2dSlot,
    /// 2-D renderer for Pure2D (swapchain format, one sample, no HDR overhead).
    ///
    /// Built on the first Pure2D frame, never at `Flat2D`/`Full3D` construction.
    pub renderer_2d_pure: Renderer2dSlot,
    /// Per-pass GPU timestamps (prompt 18 P0).
    pub gpu_timings: crate::gpu_timing::GpuTimings,
    /// Open temporal-accumulation sequence (see `begin_accumulation_2d`).
    accumulation_2d: Option<ferrous_2d::render::Accumulation2d>,
    /// Recorded multi-view segments (`begin_2d_view`/`end_2d_view`).
    views_2d: Vec<View2dCommand>,
    view_2d_open: bool,
    pub shape_batcher: ShapeBatcher,
    /// Batcher de sprites dedicado al modo Pure2D.
    pub sprite_batcher_2d: ferrous_2d::render::SpriteBatcher,
    /// Per-frame textured-mesh arena (vertices, absolute indices and, in the
    /// non-layered path, one draw record per submission).
    pub mesh_batcher_2d: MeshBatcher2d,
    /// Reusable scratch buffer for the per-frame, z-sorted unified 2D draw
    /// list (`(z, DrawCommand2d)`).  Reused when
    /// [`Render2dConfig::scratch_reuse`] is set (default), avoiding one heap
    /// allocation + grow per frame (audit H8/H3).
    draw_list_scratch: Vec<(f32, DrawCommand2d)>,
    /// Reusable bucket-order flat copy of the queued sprite entries, used to
    /// resolve the flat indices stored in `DrawCommand2d::Sprite` while the
    /// coalesced painter-order upload is built.
    sprite_flat_scratch: Vec<SpriteBatchEntry>,
    /// Reusable painter-ordered shape upload for the coalesced Pure2D path.
    shape_upload_scratch: Vec<ferrous_2d::render::ShapeGpu>,
    /// Reusable painter-ordered sprite upload for the coalesced Pure2D path.
    sprite_upload_scratch: Vec<ferrous_2d::render::SpriteInstance>,
    /// Reusable painter-ordered mesh vertex upload for the coalesced Pure2D
    /// path.
    mesh_vertex_upload_scratch: Vec<MeshVertex2d>,
    /// Reusable painter-ordered mesh index upload for the coalesced Pure2D
    /// path.
    mesh_index_upload_scratch: Vec<u32>,
    /// Reusable list of coalesced draw runs, emitted in painter order.
    coalesced_2d_scratch: Vec<Coalesced2dDraw>,

    // -- Retained static 2D batches ------------------------------------------
    /// Persistent per-batch shape buffers.  `None` slots are free; the slot
    /// generation invalidates stale [`Static2dBatchId`]s.
    static_2d_batches: Vec<Static2dBatchSlot>,
    /// Free slot indices, reused before the table grows.
    static_2d_free: Vec<u32>,
    /// Reusable ordering scratch (slot indices sorted by batch `z`).
    static_2d_order_scratch: Vec<u32>,
    /// Reusable list of visible `(start, count)` chunk runs for one batch.
    static_2d_runs_scratch: Vec<(u32, u32)>,

    /// Bind groups de texturas indexados por texture_id para sprites 2D en Pure2D.
    pub sprite_bind_groups: std::collections::HashMap<u32, std::sync::Arc<wgpu::BindGroup>>,
    /// The GPU texture behind each sprite id, so a same-size frame can be
    /// rewritten in place instead of being freed and registered again every
    /// preview frame (see [`Self::update_sprite_texture`]).
    sprite_textures: std::collections::HashMap<u32, wgpu::Texture>,
    /// Dimensions of each registered sprite texture, used to reject a
    /// resizing in-place update instead of silently corrupting the upload.
    sprite_texture_sizes: std::collections::HashMap<u32, (u32, u32)>,
    /// High-water mark: the next never-before-used sprite texture id.
    pub next_sprite_texture_id: u32,
    /// Ids returned by `free_sprite_texture`, reused before allocating a new id.
    /// Without recycling, repeatedly loading plan textures grew
    /// `next_sprite_texture_id` without bound.
    pub freed_sprite_texture_ids: Vec<u32>,
    /// Resident bytes per registered 2D texture, mip levels included.
    sprite_texture_bytes: std::collections::HashMap<u32, u64>,

    // -- Pure2D text ----------------------------------------------------------
    /// Registered 2D fonts (atlas + sampling bind group) in a generational
    /// slot registry, so freed font handles can never address a recycled font.
    fonts_2d: SlotRegistry<Font2dEntry>,
    /// Optional on-disk cache of baked atlases used by font registration.
    ///
    /// Set by the engine from `AppConfig::font_cache`; `None` bakes every font.
    font_cache: Option<Arc<ferrous_font::AtlasCache>>,
    /// Per-frame glyph instances plus the font and blend mode each one belongs
    /// to. `DrawCommand2d::Text { index, .. }` indexes this vector directly, so
    /// submission order is preserved for equal `z`.
    pub text_batcher_2d: Vec<(FontId2d, TextInstance, BlendMode2d)>,
    /// Per-shape blend mode, parallel to [`Self::shape_batcher`].
    pub shape_blend_2d: Vec<BlendMode2d>,
    /// Blend mode applied to subsequent 2D draws until changed; reset to
    /// [`BlendMode2d::Normal`] by [`Self::clear_2d`] every frame.
    current_blend_2d: BlendMode2d,
    /// Sprite texture ids whose texels are already premultiplied (opt-in).
    premultiplied_textures: std::collections::HashSet<u32>,

    // -- Pure2D offscreen layers ----------------------------------------------
    /// Layer records; their command `Vec`s are reused across frames.
    layers_2d: Vec<LayerRecord>,
    /// Number of layer records used this frame (indices `0..layer_next_index`).
    layer_next_index: u32,
    /// Indices of currently open layers; the last one is the draw target.
    layer_stack_2d: Vec<u32>,
    /// Root command log used once the frame uses layers.
    frame_cmds_2d: Vec<FrameCmd2d>,
    /// `true` once the first layer is pushed this frame; every later draw is
    /// recorded in the command log (and no longer in the global batchers).
    frame_uses_layers: bool,
    /// Last typed layer error (unbalanced frame, rejected push, ...).
    layer_error_2d: Option<LayerError>,
    /// Per-format layer pipelines and the pooled offscreen textures.
    layer_res: Option<LayerResources>,
    /// Renderer-owned curve and 3-D LUT side tables for finishing passes.
    finishing_gpu: Option<FinishingGpu>,
    /// Reusable composite instance staging.
    composite_instances: Vec<CompositeInstance>,
    /// Persistent GPU buffer for [`Self::composite_instances`].
    composite_buffer: Option<wgpu::Buffer>,
    /// Capacity of [`Self::composite_buffer`] in instances.
    composite_capacity: u32,
    /// Per-frame uniform buffers for effect passes.
    effect_uniforms: EffectUniformPool,
    /// Number of offscreen passes encoded this frame.
    layer_passes_drawn: u32,
    /// Reusable uploads for the layered path.
    layer_shapes_scratch: Vec<ferrous_2d::render::ShapeGpu>,
    layer_sprites_scratch: Vec<ferrous_2d::render::SpriteInstance>,
    layer_mesh_vertices_scratch: Vec<MeshVertex2d>,
    layer_mesh_indices_scratch: Vec<u32>,
    layer_texts_scratch: Vec<TextInstance>,
    /// Reusable per-layer plans, indexed by layer index.
    layer_plans: Vec<Vec<PlanItem>>,
    /// Post-order list of the layers used this frame.
    layer_plan_order: Vec<u32>,
    /// Reusable root plan.
    layer_root_plan: Vec<PlanItem>,
    /// Reusable emptiness flags per layer.
    layer_empty: Vec<bool>,
    /// Per-recursion-depth index sort buffers for the layered plan builder.
    layer_sort_buffers: Vec<Vec<usize>>,
    /// Reusable CPU layout output for [`Self::draw_text_2d`].
    text_layout_scratch: Vec<GlyphLayout>,
    /// Reusable painter-ordered text upload for the coalesced Pure2D path.
    text_upload_scratch: Vec<TextInstance>,

    // -- Exportacion Headless (Fase 1) ----------------------------------------
    pub readback_manager: Option<crate::resources::readback::ReadbackFrameManager>,
}

impl Renderer {
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    /// Creates a `Renderer` with the default world + UI passes.
    ///
    /// `sample_count`: `1` = no MSAA, `4` = 4x MSAA (recommended).
    ///
    /// This keeps the pre-S4 behaviour: the renderer starts in
    /// [`RendererMode::Full3D`] and every 3-D resource is built now. Use
    /// [`Self::new_with_mode`] with [`RendererMode::Flat2D`] or
    /// [`RendererMode::Pure2D`] to defer them (prompt 17 S4).
    pub fn new(
        context: EngineContext,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        sample_count: u32,
        hdri_path: Option<&std::path::Path>,
    ) -> Self {
        Self::new_with_mode(
            context,
            width,
            height,
            format,
            sample_count,
            hdri_path,
            RendererMode::Full3D,
        )
    }

    /// Creates a `Renderer` in `mode`.
    ///
    /// In [`RendererMode::Flat2D`] and [`RendererMode::Pure2D`] only the 2-D
    /// resources are built: the 3-D pipelines, world pass and shadow map,
    /// material registry, SSAO + prepass, skinning, gizmos and the particle
    /// system are created on the first 3-D use or when switching to
    /// [`RendererMode::Full3D`] (see [`Self::ensure_three_d`]).
    pub fn new_with_mode(
        context: EngineContext,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        sample_count: u32,
        hdri_path: Option<&std::path::Path>,
        mode: RendererMode,
    ) -> Self {
        let device = &context.device;

        log::info!("[WGPU] Creating Renderer with {}x MSAA", sample_count);
        // The 3-D path needs the depth attachment on every frame, so keep the
        // eager allocation there.  The 2-D modes render straight to the surface
        // and only materialize the internal target if a caller renders into it.
        let rt = if mode == RendererMode::Full3D {
            RenderTargetHandle::new_eager(device, width, height, format, sample_count)
        } else {
            RenderTargetHandle::new_lazy(width, height, format, sample_count)
        };

        // The 3-D layouts and the camera are lazy (prompt 15 Phase 9D Lane A):
        // a UI-only `Flat2D` renderer builds neither.  They materialize with a
        // startup mark on the first 3-D/Pure2D access.
        let camera_system = CameraSlot::new(context.device.clone(), width, height);
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        let pipeline_layouts = PipelineLayoutsSlot::new(context.device.clone());
        // Prompt 17 S4: the 3-D passes (world pass, shadow map, SSAO,
        // prepass, skinning, gizmos, particles, post-process and post-AA) are
        // built by `ensure_three_d` on the first 3-D use. The 2-D resources
        // the UI and Pure2D paths need stay here.
        let hdr_format = crate::render_target::HDR_FORMAT;
        // The GUI target format depends on the mode: Full3D composites on the
        // HDR/MSAA world, the 2-D modes present to the swapchain.  Building the
        // matching pipelines once avoids an HDR build+rebuild at start-up (and
        // a Rgba16Float pipeline a GL Flat2D app cannot use).
        #[cfg(feature = "gui")]
        let (ui_format, ui_samples) = if mode == RendererMode::Full3D {
            (hdr_format, sample_count)
        } else {
            (format, 1)
        };
        #[cfg(feature = "gui")]
        let ui_renderer = time_pipeline("gui", || {
            // The 2-D modes never use UI depth (`set_mode` turns it off), so
            // build the pipelines without it: one compile instead of a compile
            // and a rebuild, and no full-size depth target to allocate and
            // free.
            ferrous_gui::GuiRenderer::new_with_depth(
                device.clone(),
                ui_format,
                1024, // initial max instances
                width,
                height,
                ui_samples,
                context.pipeline_cache.clone(),
                mode == RendererMode::Full3D,
            )
        });

        #[cfg(feature = "gui")]
        let ui_pass = UiPass::new(ui_renderer);

        // -- Antialiasing state (the pass itself is 3-D-only) -----------------
        let mut render_2d_config = Render2dConfig::default();
        // Measurement hook for the P5 pass budget: the layered/effect targets
        // can be built at `scale < 1` without a code change.  Invalid or
        // missing values keep the 1.0 identity.
        if let Ok(scale) = std::env::var("FERROUS_LAYER_SCALE") {
            if let Ok(scale) = scale.parse::<f32>() {
                render_2d_config = render_2d_config.with_layer_resolution_scale(scale);
            }
        }
        // `FERROUS_OVERDRAW=1` turns on the diagnostic overdraw view (P5).
        if matches!(
            std::env::var("FERROUS_OVERDRAW").as_deref(),
            Ok("1") | Ok("true") | Ok("on")
        ) {
            render_2d_config = render_2d_config.with_overdraw(true);
        }

        // Both 2-D pipeline sets are lazy (prompt 15 Phase 9D Lane A).  A
        // `Flat2D` renderer draws only the GUI, so it builds neither; `Pure2D`
        // builds the swapchain set on its first frame; `Full3D` builds the HDR
        // overlay set with the rest of the 3-D group in `ensure_three_d`.
        let renderer_2d = Renderer2dSlot::new(
            context.device.clone(),
            hdr_format,
            Some(wgpu::TextureFormat::Depth32Float),
            sample_count,
            context.pipeline_cache.clone(),
            "HDR overlay",
        );
        // Pure2D renders into an `Rgba16Float` root and presents it once, so
        // the chosen blend space applies to the whole frame (prompt 20 P0).
        // A device that cannot blend the root format keeps the direct path and
        // is forced to linear space.
        let root_features = context
            .adapter
            .get_texture_format_features(wgpu::TextureFormat::Rgba16Float);
        let root_usage = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        let pure2d_rooted = root_features.allowed_usages.contains(root_usage)
            && root_features
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::BLENDABLE);
        let pure2d_format = if pure2d_rooted {
            wgpu::TextureFormat::Rgba16Float
        } else {
            format
        };
        let renderer_2d_pure = Renderer2dSlot::new(
            context.device.clone(),
            pure2d_format,
            None,
            1,
            context.pipeline_cache.clone(),
            "Pure2D",
        );
        let shape_batcher = ShapeBatcher::default();

        #[cfg(all(not(feature = "render-3d"), feature = "flat2d"))]
        let _ = hdri_path;
        let mut renderer = Self {
            context,
            render_target: rt,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            world_pass: None,
            #[cfg(feature = "gui")]
            ui_pass,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            post_process_pass: None,
            extra_passes: Vec::new(),
            camera_system,
            world_material_descs: HashMap::new(),
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            instance_buf: None,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            particle_system: None,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            gizmo_system: None,
            debug_lines: Vec::new(),
            frame_builder: FrameBuilder::new(),
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            world_builder: Box::new(WorldBuilder::new()),
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            shadow_instance_buf: None,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            material_registry: None,
            format,
            sample_count,
            blend_space_2d: BlendSpace2d::Linear,
            pure2d_rooted,
            pure2d_format,
            two_d_root: None,
            two_d_present: None,
            pure2d_encoded_view: false,
            pure2d_active_format: format,
            pure2d_root_idle_frames: 0,
            pure2d_frame_space: BlendSpace2d::Linear,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            hdri_path: hdri_path.map(std::path::Path::to_path_buf),
            clear_color: wgpu::Color {
                r: 0.1,
                g: 0.2,
                b: 0.3,
                a: 1.0,
            },
            sky_solid: None,
            viewport: Viewport {
                x: 0,
                y: 0,
                width,
                height,
            },
            width,
            height,
            mode: RendererMode::Full3D,
            render_stats: RenderStats::default(),
            render_2d_config,
            frame_ms: 0.0,
            frame_ms_avg: 0.0,
            frame_count: 0,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            prepass: None,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            ssao_pass: None,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            ssao_blur_pass: None,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            ssao_resources: None,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            skinning_pass: None,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            ssao_enabled: true,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            ssao_params: [
                SsaoResources::DEFAULT_RADIUS,
                SsaoResources::DEFAULT_BIAS,
                SsaoResources::DEFAULT_INTENSITY,
                SsaoResources::DEFAULT_POWER,
            ],
            render_style: RenderStyle::Pbr,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            cel_pass: None,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            outline_pass: None,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            flat_pass: None,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            pipeline_layouts,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            current_dir_light: crate::resources::DirectionalLightUniform::default(),
            #[cfg(feature = "gpu-driven")]
            gpu_culling_enabled: false,
            #[cfg(feature = "gpu-driven")]
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            cull_pass: None,
            #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
            aa_pass: None,
            renderer_2d,
            renderer_2d_pure,
            gpu_timings: crate::gpu_timing::GpuTimings::disabled(),
            accumulation_2d: None,
            views_2d: Vec::new(),
            view_2d_open: false,
            shape_batcher,
            sprite_batcher_2d: ferrous_2d::render::SpriteBatcher::default(),
            mesh_batcher_2d: MeshBatcher2d::default(),
            draw_list_scratch: Vec::new(),
            sprite_flat_scratch: Vec::new(),
            shape_upload_scratch: Vec::new(),
            sprite_upload_scratch: Vec::new(),
            mesh_vertex_upload_scratch: Vec::new(),
            mesh_index_upload_scratch: Vec::new(),
            coalesced_2d_scratch: Vec::new(),
            static_2d_batches: Vec::new(),
            static_2d_free: Vec::new(),
            static_2d_order_scratch: Vec::new(),
            static_2d_runs_scratch: Vec::new(),
            sprite_bind_groups: std::collections::HashMap::new(),
            sprite_textures: std::collections::HashMap::new(),
            sprite_texture_sizes: std::collections::HashMap::new(),
            next_sprite_texture_id: 0,
            freed_sprite_texture_ids: Vec::new(),
            sprite_texture_bytes: std::collections::HashMap::new(),
            fonts_2d: SlotRegistry::new(),
            font_cache: None,
            text_batcher_2d: Vec::new(),
            shape_blend_2d: Vec::new(),
            current_blend_2d: BlendMode2d::Normal,
            premultiplied_textures: std::collections::HashSet::new(),
            layers_2d: Vec::new(),
            layer_next_index: 0,
            layer_stack_2d: Vec::new(),
            frame_cmds_2d: Vec::new(),
            frame_uses_layers: false,
            layer_error_2d: None,
            layer_res: None,
            finishing_gpu: None,
            composite_instances: Vec::new(),
            composite_buffer: None,
            composite_capacity: 0,
            effect_uniforms: EffectUniformPool::default(),
            layer_passes_drawn: 0,
            layer_shapes_scratch: Vec::new(),
            layer_sprites_scratch: Vec::new(),
            layer_mesh_vertices_scratch: Vec::new(),
            layer_mesh_indices_scratch: Vec::new(),
            layer_texts_scratch: Vec::new(),
            layer_plans: Vec::new(),
            layer_plan_order: Vec::new(),
            layer_root_plan: Vec::new(),
            layer_empty: Vec::new(),
            layer_sort_buffers: Vec::new(),
            text_layout_scratch: Vec::new(),
            text_upload_scratch: Vec::new(),
            readback_manager: None,
        };
        renderer.register_render_target_memory();
        // Build the 3-D resources now in `Full3D` (the pre-S4 behaviour); in
        // the 2-D modes they stay `None` until `ensure_three_d`.
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if mode == RendererMode::Full3D {
            renderer.ensure_three_d();
        } else {
            renderer.set_mode(mode);
        }
        // A Flat2D build has no 3-D group to build; `Full3D` degrades to the
        // GUI-only path instead of leaving the renderer in a mode it cannot
        // draw.
        ferrous_core::startup::mark("renderer: state built");
        #[cfg(all(not(feature = "render-3d"), feature = "flat2d"))]
        if mode == RendererMode::Full3D {
            log::warn!(
                "ferrous_renderer was built without the 3-D renderer; Full3D falls back to Flat2D"
            );
            renderer.set_mode(RendererMode::Flat2D);
        } else {
            renderer.set_mode(mode);
        }
        // Apply the startup 2-D debug flags once (the runtime setter does the
        // same for later changes).
        #[cfg(feature = "gui")]
        {
            renderer
                .ui_pass
                .set_overdraw(renderer.render_2d_config.overdraw_enabled);
        }
        ferrous_core::startup::mark("renderer: mode set");
        renderer
    }

    /// Whether the lazily created 3-D resources exist.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    #[must_use]
    pub fn three_d_ready(&self) -> bool {
        self.world_pass.is_some()
    }

    /// Whether the material registry (part of the 3-D group) exists.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    #[must_use]
    pub fn material_registry_ready(&self) -> bool {
        self.material_registry.is_some()
    }

    /// Whether the HDR overlay [`Renderer2d`] pipeline set has been built.
    ///
    /// `false` for a `Flat2D`/`Pure2D` app that never switched to 3-D.
    #[must_use]
    pub fn renderer_2d_ready(&self) -> bool {
        self.renderer_2d.is_ready()
    }

    /// Whether the Pure2D swapchain [`Renderer2d`] pipeline set has been built.
    ///
    /// `false` until the first Pure2D frame (or a manual
    /// [`Self::draw_static_2d_batches`] call).
    #[must_use]
    pub fn renderer_2d_pure_ready(&self) -> bool {
        self.renderer_2d_pure.is_ready()
    }

    /// Whether the 3-D [`CameraSystem`] (CPU + GPU uniform) has been built.
    ///
    /// `false` for a UI-only `Flat2D` app until it switches to 3-D/Pure2D or
    /// calls a camera setter.
    #[must_use]
    pub fn camera_ready(&self) -> bool {
        self.camera_system.is_ready()
    }

    /// Whether the 3-D [`PipelineLayouts`] have been built.
    ///
    /// `false` for a UI-only `Flat2D` app until the first 3-D use.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    #[must_use]
    pub fn pipeline_layouts_ready(&self) -> bool {
        self.pipeline_layouts.is_ready()
    }

    /// Builds every 3-D resource now, when they are still missing.
    ///
    /// Called on the first 3-D use and when switching to [`RendererMode::Full3D`]
    /// from a 2-D mode. In `Flat2D`/`Pure2D` construction this is the only place
    /// that touches PBR/instancing pipelines, the world pass and shadow map, the
    /// material registry, SSAO + prepass, skinning, gizmos, post-process/AA and
    /// the particle system (prompt 17 S4).
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn ensure_three_d(&mut self) {
        if self.world_pass.is_some() {
            return;
        }
        let device = self.context.device.clone();
        // The HDR overlay 2-D set is part of the 3-D group: a Flat2D/Pure2D
        // renderer that never switches does not build it.
        self.renderer_2d.ensure();
        // A renderer built in a 2-D mode starts with an unallocated internal
        // target; the 3-D passes need its depth attachment immediately.
        if self.render_target.ensure_allocated(&device) {
            self.register_render_target_memory();
        }
        let queue = self.context.queue.clone();
        let hdr_format = crate::render_target::HdrTexture::FORMAT;
        let sample_count = self.sample_count;
        self.ensure_material_registry();
        let registry = self.material_registry.as_ref().expect("material registry");
        let table = registry.bind_group_table();

        let instance_buf = InstanceBuffer::new(&device, &self.pipeline_layouts.instance, 64);
        let shadow_instance_buf = InstanceBuffer::new(&device, &self.pipeline_layouts.instance, 64);
        let mut world_pass = time_pipeline("world pass", || {
            WorldPass::new(
                self.camera_system.gpu.bind_group.clone(),
                &device,
                &queue,
                &self.pipeline_layouts,
                self.width,
                self.height,
                sample_count,
                self.hdri_path.as_deref(),
            )
        });
        world_pass.set_material_table(&table, registry);
        world_pass.set_instance_buffer(instance_buf.bind_group.clone());
        world_pass.set_shadow_instance_buffer(shadow_instance_buf.bind_group.clone());
        world_pass.update_light(&queue, self.current_dir_light);
        world_pass.clear_color = self.clear_color;
        if let Some(color) = self.sky_solid {
            world_pass.sky_mode = SkyMode::Solid(color);
        }

        let mut prepass = time_pipeline("depth/normal prepass", || {
            PrePass::new(
                &device,
                self.pipeline_layouts.instance.clone(),
                self.width,
                self.height,
                sample_count,
            )
        });
        prepass.set_instance_buffer(instance_buf.bind_group.clone());
        prepass.set_material_table(&table, registry);

        let mut ssao_resources = time_pipeline("ssao", || SsaoResources::new(&device, &queue));
        ssao_resources.radius = self.ssao_params[0];
        ssao_resources.bias = self.ssao_params[1];
        ssao_resources.intensity = self.ssao_params[2];
        ssao_resources.power = self.ssao_params[3];

        let gizmo_system = time_pipeline("gizmos", || {
            GizmoSystem::new(
                &device,
                hdr_format,
                sample_count,
                PipelineLayouts::clone(&self.pipeline_layouts),
            )
        });

        let mut post_process_pass = PostProcessPass::new();
        post_process_pass.set_camera_layout(self.pipeline_layouts.camera.clone());
        // on_attach builds the bloom pipelines (and the tone-mapping pipeline
        // keyed to the swapchain format); must be called before on_resize.
        time_pipeline("post-process", || {
            post_process_pass.on_attach(&device, &queue, self.format, sample_count);
        });

        let mut aa_pass = time_pipeline("antialiasing", || {
            crate::passes::AntialiasingPass::new(&device)
        });
        time_pipeline("antialiasing pipelines", || {
            aa_pass.on_attach(&device, hdr_format, self.context.pipeline_cache.as_deref());
        });
        aa_pass.on_resize(&device, self.width, self.height);
        // Default policy: no redundant post-AA on top of the SDF analytic AA
        // (audit M4).  Consumers opt back in via `set_antialiasing` or
        // `set_render_2d_config`.
        aa_pass.set_mode(self.render_2d_config.antialiasing.to_mode());

        self.instance_buf = Some(instance_buf);
        self.shadow_instance_buf = Some(shadow_instance_buf);
        self.world_pass = Some(world_pass);
        self.prepass = Some(prepass);
        self.ssao_pass = Some(time_pipeline("ssao pass", || {
            SsaoPass::new(&device, self.width, self.height)
        }));
        self.ssao_blur_pass = Some(time_pipeline("ssao blur", || {
            SsaoBlurPass::new(&device, self.width, self.height)
        }));
        self.ssao_resources = Some(ssao_resources);
        self.skinning_pass = Some(time_pipeline("skinning", || SkinningPass::new(&device)));
        self.gizmo_system = Some(gizmo_system);
        self.post_process_pass = Some(post_process_pass);
        self.aa_pass = Some(aa_pass);
        if self.particle_system.is_none() {
            let particles = time_pipeline("particles", || {
                ParticleSystem::new(
                    &device,
                    &self.pipeline_layouts.camera,
                    1_000_000,
                    sample_count,
                )
            });
            self.particle_system = Some(particles);
        }
        self.apply_style_passes();
        self.register_three_d_memory();
        self.mark_dirty();
    }

    /// Creates the material registry if it does not exist yet.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    fn ensure_material_registry(&mut self) {
        if self.material_registry.is_some() {
            return;
        }
        let registry = MaterialRegistry::new(
            &self.context.device,
            &self.context.queue,
            &self.pipeline_layouts,
        );
        self.material_registry = Some(registry);
    }

    /// Mutable access to the material registry, creating it on first use.
    ///
    /// A 2-D application that never creates a 3-D material never allocates it.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn material_registry(&mut self) -> &mut MaterialRegistry {
        self.ensure_material_registry();
        self.material_registry
            .as_mut()
            .expect("the material registry was just created")
    }

    /// The active antialiasing mode, even while the 3-D AA pass is not built.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    #[must_use]
    pub fn antialiasing_mode(&self) -> crate::passes::AntialiasingMode {
        self.render_2d_config.antialiasing.to_mode()
    }

    /// Rebuilds the render-style passes for the current [`Self::render_style`].
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    fn apply_style_passes(&mut self) {
        let style = self.render_style;
        let hdr_format = crate::render_target::HDR_FORMAT;
        let Some(instance_buf) = self.instance_buf.as_ref() else {
            return;
        };
        let Some(registry) = self.material_registry.as_ref() else {
            return;
        };
        match &style {
            RenderStyle::Pbr => {
                self.cel_pass = None;
                self.outline_pass = None;
                self.flat_pass = None;
            }
            RenderStyle::CelShaded {
                toon_levels,
                outline_width,
            } => {
                let toon_levels = *toon_levels;
                let outline_width = *outline_width;

                let mut cp = time_pipeline("cel-shaded", || {
                    CelShadedPass::new(
                        &self.context.device,
                        &self.pipeline_layouts,
                        self.camera_system.gpu.bind_group.clone(),
                        hdr_format,
                        self.sample_count,
                        toon_levels,
                        outline_width,
                    )
                });
                cp.set_instance_buffer(instance_buf.bind_group.clone());
                cp.set_material_table(&registry.bind_group_table());
                self.cel_pass = Some(cp);

                if outline_width > 0.0 {
                    let mut op = time_pipeline("outline", || {
                        OutlinePass::new(
                            &self.context.device,
                            &self.pipeline_layouts,
                            self.camera_system.gpu.bind_group.clone(),
                            hdr_format,
                            self.sample_count,
                            toon_levels,
                            outline_width,
                            [0.0, 0.0, 0.0, 1.0],
                        )
                    });
                    op.set_instance_buffer(instance_buf.bind_group.clone());
                    op.set_material_table(&registry.bind_group_table());
                    self.outline_pass = Some(op);
                } else {
                    self.outline_pass = None;
                }
                self.flat_pass = None;
            }
            RenderStyle::FlatShaded => {
                let mut fp = time_pipeline("flat-shaded", || {
                    FlatShadedPass::new(
                        &self.context.device,
                        &self.pipeline_layouts,
                        self.camera_system.gpu.bind_group.clone(),
                        hdr_format,
                        self.sample_count,
                    )
                });
                fp.set_instance_buffer(instance_buf.bind_group.clone());
                fp.set_material_table(&registry.bind_group_table());
                self.flat_pass = Some(fp);
                self.cel_pass = None;
                self.outline_pass = None;
            }
        }
    }

    /// Resizes the renderer's internal render target and updates all dependent passes.
    pub fn resize(&mut self, new_width: u32, new_height: u32) {
        if new_width == self.width && new_height == self.height {
            return;
        }
        self.render_target
            .resize(&self.context.device, new_width, new_height);

        if self.viewport.width == self.width && self.viewport.height == self.height {
            self.viewport.width = new_width;
            self.viewport.height = new_height;
            self.camera_system
                .set_aspect(new_width as f32 / new_height as f32);
        }

        self.width = new_width;
        self.height = new_height;
        // Offscreen layer textures are target-sized; a resize invalidates the
        // pool (the next layered frame recreates it at the new size).
        self.layer_res = None;
        Self::unregister_layer_memory();

        // 3-D passes, only when they were built (prompt 17 S4).
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if let Some(world_pass) = self.world_pass.as_mut() {
            world_pass.on_resize(
                &self.context.device,
                &self.context.queue,
                new_width,
                new_height,
            );
        }
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if let Some(prepass) = self.prepass.as_mut() {
            prepass.on_resize(
                &self.context.device,
                &self.context.queue,
                new_width,
                new_height,
            );
        }
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if let Some(ssao_pass) = self.ssao_pass.as_mut() {
            ssao_pass.on_resize(&self.context.device, new_width, new_height);
        }
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if let Some(ssao_blur_pass) = self.ssao_blur_pass.as_mut() {
            ssao_blur_pass.on_resize(&self.context.device, new_width, new_height);
        }
        // post-process pass owns bloom textures which also depend on size
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if let Some(post_process_pass) = self.post_process_pass.as_mut() {
            post_process_pass.on_resize(
                &self.context.device,
                &self.context.queue,
                new_width,
                new_height,
            );
        }
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if let Some(aa_pass) = self.aa_pass.as_mut() {
            aa_pass.on_resize(&self.context.device, new_width, new_height);
        }

        #[cfg(feature = "gui")]
        {
            let (target_format, target_samples) =
                if self.mode == RendererMode::Pure2D || self.mode == RendererMode::Flat2D {
                    (self.format, 1)
                } else {
                    (crate::render_target::HDR_FORMAT, self.sample_count)
                };
            self.ui_pass.update_output_config(
                &self.context.queue,
                new_width,
                new_height,
                target_format,
                target_samples,
            );
        }
        // User passes
        for pass in &mut self.extra_passes {
            pass.on_resize(
                &self.context.device,
                &self.context.queue,
                new_width,
                new_height,
            );
        }

        // Headless readback buffer must match the new resolution
        if let Some(ref mut rb) = self.readback_manager {
            if rb.width != new_width || rb.height != new_height {
                *rb = crate::resources::readback::ReadbackFrameManager::new(
                    &self.context.device,
                    new_width,
                    new_height,
                );
            }
        }

        // En Pure2D recalcular la ortho para mantener 1u=1px con el nuevo tamano.
        if self.mode == RendererMode::Pure2D {
            self.camera_system
                .camera
                .set_mode_2d(true, Some(new_height as f32));
            self.camera_system
                .camera
                .set_aspect(new_width as f32 / new_height as f32);
        }

        self.register_render_target_memory();
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if self.world_pass.is_some() {
            self.register_three_d_memory();
        }
    }

    /// Switch between the full 3-D pipeline and the lightweight 2-D/GUI-only
    /// pipeline.
    ///
    /// In `Flat2D` mode the world pass, render-style passes, gizmos, and
    /// post-process pass are all skipped.  The UI pass clears the surface to
    /// `world_pass.clear_color` instead of compositing on top of a rendered
    /// scene, so the background colour is preserved.
    pub fn set_mode(&mut self, mode: RendererMode) {
        // A Flat2D build cannot draw a 3-D frame; keep the state machine on a
        // mode `render_internal` can actually encode.
        #[cfg(all(not(feature = "render-3d"), feature = "flat2d"))]
        let mode = if mode == RendererMode::Full3D {
            log::warn!("3-D renderer compiled out; Full3D requested, using Flat2D");
            RendererMode::Flat2D
        } else {
            mode
        };
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        // Switching to 3-D builds the deferred resources right away; the 2-D
        // modes never allocate them (prompt 17 S4).
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if mode == RendererMode::Full3D {
            self.ensure_three_d();
        }
        #[cfg(feature = "gui")]
        {
            let clear = if mode == RendererMode::Flat2D {
                Some(self.clear_color)
            } else {
                None
            };
            self.ui_pass.set_clear_color(clear);

            // Sync UI output config: Pure2D/Flat2D render to swapchain (1 sample, surface format),
            // while Full3D renders to HDR target (MSAA sample_count, hdr format).
            let (target_format, target_samples) =
                if mode == RendererMode::Pure2D || mode == RendererMode::Flat2D {
                    (self.format, 1)
                } else {
                    (crate::render_target::HDR_FORMAT, self.sample_count)
                };
            self.ui_pass.update_output_config(
                &self.context.queue,
                self.width,
                self.height,
                target_format,
                target_samples,
            );
            // The GUI pipelines never write depth, so the depth attachment is
            // inert in the 2D modes: disabling it frees a full-size
            // Depth32Float target (5.76 MB at 1600x900) with identical pixels
            // (prompt 18 P5).
            let two_d = matches!(mode, RendererMode::Pure2D | RendererMode::Flat2D);
            self.ui_pass.set_ui_depth(!two_d);
        }
        self.mark_dirty();
    }

    /// Convenience helper to switch to Flat 2D mode with a specific background color.
    pub fn enable_flat_2d(&mut self, background_color: wgpu::Color) {
        self.set_mode(RendererMode::Flat2D);
        self.set_clear_color(background_color);
    }

    /// Activa el modo 2D puro: ortho pixel-perfect, sin pipeline 3D.
    ///
    /// La camara se configura automaticamente:
    /// - 1 world-unit = 1 pixel.
    /// - Origen (0, 0) en el centro de la pantalla.
    /// - Eje Y positivo hacia arriba.
    /// - Rango X: [-width/2, +width/2], rango Y: [-height/2, +height/2].
    ///
    /// El `background` es el color de clear que se aplica cada frame.
    pub fn enable_pure_2d(&mut self, background: wgpu::Color) {
        self.set_mode(RendererMode::Pure2D);
        // Configurar camara ortho pixel-perfect (1u = 1px)
        self.camera_system
            .camera
            .set_mode_2d(true, Some(self.height as f32));
        // Recalcular aspect ratio correcto post-set_mode_2d
        self.camera_system
            .camera
            .set_aspect(self.width as f32 / self.height as f32);
        self.set_clear_color(background);
        self.mark_dirty();
    }

    /// Vuelve al modo 3D completo (PBR / CelShaded / FlatShaded).
    ///
    /// Restaura la camara perspectiva. El `eye` vuelve a `(0, 2, 5)`
    /// y se rehabilita el controlador WASD.
    pub fn enable_full_3d(&mut self) {
        self.set_mode(RendererMode::Full3D);
        self.camera_system.camera.set_mode_2d(false, None);
        self.camera_system
            .set_aspect(self.width as f32 / self.height as f32);
        self.mark_dirty();
    }

    /// Sets the active render style (PBR, CelShaded, or FlatShaded).
    ///
    /// This method creates or destroys the appropriate render passes based on the
    /// selected style. When switching to CelShaded, it also creates an OutlinePass
    /// if the outline width is greater than zero.
    pub fn set_render_style(&mut self, style: RenderStyle) {
        self.render_style = style;
        // Until the 3-D resources exist the style is only recorded; the passes
        // are built by `ensure_three_d` (prompt 17 S4).
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if self.world_pass.is_some() {
            self.apply_style_passes();
        }
        self.mark_dirty();
    }

    /// Explicitly sets the viewport rectangle and updates the camera aspect ratio.
    pub fn set_viewport(&mut self, vp: Viewport) {
        self.viewport = vp;
        self.camera_system
            .set_aspect(vp.width as f32 / vp.height as f32);
        self.mark_dirty();
    }

    /// Set the camera projection type (Perspective or Orthographic).
    pub fn set_projection(&mut self, proj: ferrous_core::scene::camera::Projection) {
        self.camera_system.camera.projection = proj;
        self.mark_dirty();
    }

    /// Set the vertical size for the orthographic projection.
    pub fn set_ortho_size(&mut self, size: f32) {
        let aspect = self.width as f32 / self.height as f32;
        let hh = size / 2.0;
        let hw = hh * aspect;
        self.camera_system.camera.projection =
            ferrous_core::scene::camera::Projection::Orthographic {
                left: -hw,
                right: hw,
                top: hh,
                bottom: -hh,
                z_near: -1000.0,
                z_far: 1000.0,
            };
        self.mark_dirty();
    }

    /// Set the background clear color and switch to Solid sky mode.
    pub fn set_background_color(&mut self, color: wgpu::Color) {
        self.set_clear_color(color);
        self.sky_solid = Some(color);
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if let Some(world_pass) = self.world_pass.as_mut() {
            world_pass.sky_mode = SkyMode::Solid(color);
        }
        self.mark_dirty();
    }

    /// Set the global ambient light for the scene.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn set_ambient_light(&mut self, color: [f32; 3], intensity: f32) {
        crate::renderer_api::set_ambient_light(
            &mut self.camera_system,
            &self.context.queue,
            color,
            intensity,
        );
        self.mark_dirty();
    }

    /// Configure the antialiasing mode applied after the gizmo pass.
    ///
    /// # Examples
    /// ```rust,ignore
    /// // FXAA with default quality (recommended for most use cases)
    /// renderer.set_antialiasing(AntialiasingMode::Fxaa(FxaaParams::default()));
    ///
    /// // SMAA " sharper edges, three sub-passes
    /// renderer.set_antialiasing(AntialiasingMode::Smaa);
    ///
    /// // Disabled " fastest, no blur
    /// renderer.set_antialiasing(AntialiasingMode::None);
    /// ```
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn set_antialiasing(&mut self, mode: crate::passes::AntialiasingMode) {
        if let Some(aa_pass) = self.aa_pass.as_mut() {
            aa_pass.set_mode(mode);
        }
        self.render_2d_config.antialiasing = crate::render_config::Antialiasing2d::from_mode(mode);
        self.mark_dirty();
    }

    /// Returns the current runtime render/performance configuration.
    ///
    /// See [`Render2dConfig`].  Copy it, mutate it, and hand it back to
    /// [`Self::set_render_2d_config`] to A/B compare knobs at runtime.
    pub fn render_2d_config(&self) -> Render2dConfig {
        self.render_2d_config
    }

    /// Applies a runtime render/performance configuration.
    ///
    /// All knobs take effect on the next frame without rebuilding pipelines.
    /// The antialiasing selector is mirrored into the internal
    /// [`AntialiasingPass`](crate::passes::AntialiasingPass); the UI bind-group
    /// cache and scratch-reuse flags are forwarded to the UI pass and the two
    /// `Renderer2d` instances.  `cull_2d` / `cull_margin` are read directly by
    /// the Pure2D pass each frame.
    pub fn set_render_2d_config(&mut self, config: Render2dConfig) {
        self.render_2d_config = config;
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if let Some(aa_pass) = self.aa_pass.as_mut() {
            aa_pass.set_mode(config.antialiasing.to_mode());
        }
        self.renderer_2d.set_scratch_reuse(config.scratch_reuse);
        self.renderer_2d_pure
            .set_scratch_reuse(config.scratch_reuse);
        #[cfg(feature = "gui")]
        self.ui_pass
            .set_bind_group_cache(config.ui_bind_group_cache);
        #[cfg(feature = "gui")]
        self.ui_pass.set_overdraw(config.overdraw_enabled);
        self.mark_dirty();
    }

    /// Sets the device-pixels-per-logical-pixel ratio used by the 2D shape
    /// shader to resolve a per-instance `min_px` (logical) into world units.
    ///
    /// Call this whenever the render scale / DPR changes. The value is stored
    /// in `Uniform2d::padding.x` for both 2D renderers; the shader clamps it to
    /// `>= 1.0` so the minimum stroke width always covers at least one device
    /// pixel.
    pub fn set_2d_pixel_ratio(&mut self, ratio: f32) {
        self.renderer_2d.set_pixel_ratio(ratio);
        self.renderer_2d_pure.set_pixel_ratio(ratio);
    }

    /// A/B switch that restores the pre-Phase-1 2D line behaviour: 4 px
    /// `smoothstep` AA and the thin-line stabiliser that faded sub-1.8 px
    /// strokes. Useful as a fallback switch for comparing render paths.
    pub fn set_2d_legacy(&mut self, legacy: bool) {
        self.renderer_2d.set_legacy_2d(legacy);
        self.renderer_2d_pure.set_legacy_2d(legacy);
    }

    /// Current 2D device-pixels-per-logical-pixel ratio.
    pub fn two_d_pixel_ratio(&self) -> f32 {
        self.renderer_2d_pure.pixel_ratio()
    }

    /// Enables / replaces / disables (`None`) the procedural background grid.
    ///
    /// The grid is a single full-screen triangle evaluated from the inverse
    /// view-projection: infinite, constant-cost, no CPU geometry. Widths are
    /// logical pixels. It is drawn only in the Pure2D path, right after Clear.
    pub fn set_2d_grid(&mut self, params: Option<ferrous_2d::render::Grid2dParams>) {
        self.renderer_2d_pure.set_grid(params);
    }

    /// Starts a 2D view segment: subsequent `draw_2d_shapes` calls until
    /// [`Self::end_2d_view`] are drawn with `view_proj`, clipped to `rect_px`
    /// (physical pixels, top-left origin).
    ///
    /// With one segment per frame the normal single-camera path is used; two or
    /// more segments activate the multi-viewport Pure2D path (per-view camera,
    /// scissor, grid and static batches).
    pub fn begin_2d_view(&mut self, rect_px: [f32; 4], view_proj: glam::Mat4) {
        self.push_2d_view(rect_px, view_proj, true);
    }

    /// Starts an **overlay-only** view segment: shapes are clipped to `rect_px`
    /// and use `view_proj`, but the grid and retained static batches are not
    /// redrawn (used for the editor overlay over the primary viewport).
    pub fn begin_2d_overlay_view(&mut self, rect_px: [f32; 4], view_proj: glam::Mat4) {
        self.push_2d_view(rect_px, view_proj, false);
    }

    fn push_2d_view(&mut self, rect_px: [f32; 4], view_proj: glam::Mat4, background: bool) {
        if self.view_2d_open {
            self.end_2d_view();
        }
        let start = self.shape_batcher.instances.len();
        self.views_2d.push(View2dCommand {
            rect: rect_px,
            view_proj,
            shape_start: start,
            shape_end: start,
            background,
        });
        self.view_2d_open = true;
    }

    /// Closes the current 2D view segment.
    pub fn end_2d_view(&mut self) {
        if !self.view_2d_open {
            return;
        }
        let end = self.shape_batcher.instances.len();
        if let Some(v) = self.views_2d.last_mut() {
            v.shape_end = end;
        }
        self.view_2d_open = false;
    }

    /// Registers a shader dash pattern for joined 2D segments.
    ///
    /// `id` is `1..=15` (`0` = continuous). Lengths alternate dash/gap in world
    /// units and are zero-terminated (up to 8 values). The table lives in the
    /// 2D camera uniform, so it applies to both 2D renderers.
    pub fn set_2d_dash_pattern(&mut self, id: u8, lengths: &[f32]) {
        self.renderer_2d.set_dash_pattern(id, lengths);
        self.renderer_2d_pure.set_dash_pattern(id, lengths);
    }

    /// Uploads the per-view gradient table used by 2D shape instances
    /// The table applies to both 2D renderers; see
    /// [`ferrous_2d::render::Renderer2d::set_gradient_table`] for the layout.
    pub fn set_2d_gradient_table(&mut self, table: &[[f32; 4]]) {
        self.renderer_2d.set_gradient_table(table);
        self.renderer_2d_pure.set_gradient_table(table);
    }

    /// Snapshot of the hardware-independent per-frame 2D counters for the
    /// **live Pure2D path** (`renderer_2d_pure`).
    ///
    /// Counters are reset at the start of every frame and accumulated by the
    /// 2D `prepare`/`render` methods.  Safe and cheap to call every frame; no
    /// allocation.  Returns zeroes before the first 2D frame.
    pub fn frame_2d_stats(&self) -> ferrous_2d::render::Frame2dCounters {
        self.renderer_2d_pure.frame_counters()
    }

    /// Merges the 2-D and GUI counters of this frame into [`Self::render_stats`].
    ///
    /// Called once per frame after the 2-D and UI passes; 3-D draw calls from
    /// the frame builder are kept and the 2-D/GUI calls are added.
    fn merge_gpu_frame_stats(&mut self) {
        let f2 = self.renderer_2d_pure.frame_counters();
        self.render_stats.draw_calls = self.render_stats.draw_calls.saturating_add(f2.draw_calls);
        self.render_stats.gpu_passes = self.render_stats.gpu_passes.saturating_add(f2.passes);
        self.render_stats.pipeline_binds = self
            .render_stats
            .pipeline_binds
            .saturating_add(f2.pipeline_binds);
        self.render_stats.bind_group_binds = self
            .render_stats
            .bind_group_binds
            .saturating_add(f2.bind_group_binds);
        self.render_stats.buffer_binds = self
            .render_stats
            .buffer_binds
            .saturating_add(f2.buffer_binds);
        #[cfg(feature = "gui")]
        {
            let ui = self.ui_pass.frame_counters();
            self.render_stats.draw_calls =
                self.render_stats.draw_calls.saturating_add(ui.draw_calls);
            self.render_stats.gpu_passes = self.render_stats.gpu_passes.saturating_add(ui.passes);
            self.render_stats.pipeline_binds = self
                .render_stats
                .pipeline_binds
                .saturating_add(ui.pipeline_binds);
            self.render_stats.bind_group_binds = self
                .render_stats
                .bind_group_binds
                .saturating_add(ui.bind_group_binds);
            self.render_stats.buffer_binds = self
                .render_stats
                .buffer_binds
                .saturating_add(ui.buffer_binds);
            self.render_stats.scissor_changes = ui.scissor_changes;
            self.render_stats.ui_segments = ui.segments;
        }
    }

    /// GPU and CPU memory registered by the engine subsystems.
    ///
    /// The inventory is filled at resource creation/resize time; call it from
    /// the bench harness after the scene is warm.  `largest` returns the
    /// `largest_count` biggest items so a leak or an oversized atlas is
    /// immediately visible.
    #[must_use]
    pub fn memory_report(&self) -> ferrous_core::memory::Report {
        ferrous_core::memory::report(24)
    }

    /// [`Self::memory_report`] serialised as one JSON object.
    #[must_use]
    pub fn memory_report_json(&self) -> String {
        ferrous_core::memory::report_json(24)
    }

    /// Every registered resource, sorted by label, without the report's
    /// `largest` truncation.
    ///
    /// Use it when one named entry matters (a popup's offscreen target, an
    /// atlas) and it is too small to reach [`Self::memory_report`]'s top list.
    #[must_use]
    pub fn memory_entries(&self) -> Vec<ferrous_core::memory::Entry> {
        ferrous_core::memory::inventory()
    }

    /// Registers (or refreshes) the swapchain-sized render-target attachments.
    ///
    /// Labels are stable, so a resize replaces each byte count instead of
    /// adding a second entry.  A missing MSAA attachment is removed so a future
    /// single-sample target cannot leave a stale entry behind.
    fn register_render_target_memory(&self) {
        use ferrous_core::memory::{register_gpu, unregister_gpu, Subsystem};
        let rt = &self.render_target;
        let Some(color) = rt.color() else {
            // Lazy 2-D target not materialized yet: nothing is resident, and
            // stale labels from a previous allocation must disappear.
            unregister_gpu("rt:color resolve", Subsystem::RenderTarget);
            unregister_gpu("rt:color msaa", Subsystem::RenderTarget);
            unregister_gpu("rt:depth", Subsystem::RenderTarget);
            return;
        };
        register_gpu(
            "rt:color resolve",
            texture_bytes(&color.texture),
            Subsystem::RenderTarget,
        );
        if let Some(texture) = &color.msaa_texture {
            register_gpu(
                "rt:color msaa",
                texture_bytes(texture),
                Subsystem::RenderTarget,
            );
        } else {
            unregister_gpu("rt:color msaa", Subsystem::RenderTarget);
        }
        if let Some(depth) = rt.depth() {
            register_gpu(
                "rt:depth",
                texture_bytes(&depth.texture),
                Subsystem::RenderTarget,
            );
        } else {
            unregister_gpu("rt:depth", Subsystem::RenderTarget);
        }
    }

    /// Registers (or refreshes) the lazily built 3-D group.
    ///
    /// The labels are stable and every call overwrites the previous sizes, so
    /// calling [`Self::ensure_three_d`] twice or resizing cannot double count.
    /// Resources without a persistent GPU allocation (skinning and gizmos
    /// create their vertex buffers per frame) have nothing to register.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    fn register_three_d_memory(&self) {
        use ferrous_core::memory::{register_gpu, unregister_gpu, Subsystem};
        let Some(world_pass) = self.world_pass.as_ref() else {
            return;
        };

        register_gpu(
            "3d:hdr resolve",
            texture_bytes(&world_pass.hdr_texture.texture),
            Subsystem::RenderTarget,
        );
        if let Some(texture) = &world_pass.hdr_texture.multisampled_texture {
            register_gpu(
                "3d:hdr msaa",
                texture_bytes(texture),
                Subsystem::RenderTarget,
            );
        } else {
            unregister_gpu("3d:hdr msaa", Subsystem::RenderTarget);
        }
        register_gpu(
            "3d:shadow map",
            texture_bytes(&world_pass.shadow_resources.texture),
            Subsystem::Renderer,
        );

        if let Some(buffer) = &self.instance_buf {
            register_gpu(
                "3d:instance buffer",
                buffer.buffer.size(),
                Subsystem::Renderer,
            );
        }
        if let Some(buffer) = &self.shadow_instance_buf {
            register_gpu(
                "3d:shadow instance buffer",
                buffer.buffer.size(),
                Subsystem::Renderer,
            );
        }

        if let Some(prepass) = &self.prepass {
            register_gpu(
                "3d:prepass normal-depth resolve",
                texture_bytes(&prepass.normal_depth.texture),
                Subsystem::Renderer,
            );
            if let Some(texture) = &prepass.normal_depth.multisampled_texture {
                register_gpu(
                    "3d:prepass normal-depth msaa",
                    texture_bytes(texture),
                    Subsystem::Renderer,
                );
            } else {
                unregister_gpu("3d:prepass normal-depth msaa", Subsystem::Renderer);
            }
            // The prepass owns a private depth texture with exactly this size
            // (same dimensions, Depth32Float, same sample count).
            register_gpu(
                "3d:prepass depth",
                sized_texture_bytes(self.width, self.height, 4, self.sample_count),
                Subsystem::Renderer,
            );
        }

        if let Some(ssao) = &self.ssao_pass {
            register_gpu(
                "3d:ssao raw",
                texture_bytes(&ssao.ssao_texture.texture),
                Subsystem::Renderer,
            );
        }
        if let Some(blur) = &self.ssao_blur_pass {
            let bytes = texture_bytes(&blur.blurred.texture);
            register_gpu("3d:ssao blurred", bytes, Subsystem::Renderer);
            // The intermediate texture is private but has the same dimensions
            // and format as `blurred`.
            register_gpu("3d:ssao intermediate", bytes, Subsystem::Renderer);
        }
        if let Some(resources) = &self.ssao_resources {
            register_gpu(
                "3d:ssao kernel",
                resources.kernel_buffer.size(),
                Subsystem::Renderer,
            );
            register_gpu(
                "3d:ssao params",
                resources.params_buffer.size(),
                Subsystem::Renderer,
            );
            register_gpu(
                "3d:ssao noise",
                texture_bytes(&resources.noise_texture),
                Subsystem::Renderer,
            );
        }

        if self.particle_system.is_some() {
            // `ParticleSystem` keeps its buffers private and has no size
            // getter; a particle is 8 f32 / 32 bytes and the emitter uniform
            // is 16 f32 / 64 bytes at the 1M capacity `ensure_three_d` uses.
            const PARTICLE_BYTES: u64 = 32;
            const PARTICLES: u64 = 1_000_000;
            const EMITTER_BYTES: u64 = 64;
            register_gpu(
                "3d:particles storage",
                PARTICLES * PARTICLE_BYTES,
                Subsystem::Renderer,
            );
            register_gpu("3d:particles emitter", EMITTER_BYTES, Subsystem::Renderer);
        }

        if let Some(post_process) = &self.post_process_pass {
            if let Some(bloom) = &post_process.bloom_textures {
                let bytes = bloom
                    .textures
                    .iter()
                    .map(texture_bytes)
                    .sum::<u64>()
                    .saturating_add(texture_bytes(&bloom.acc_texture));
                register_gpu("3d:bloom chain", bytes, Subsystem::Renderer);
            } else {
                unregister_gpu("3d:bloom chain", Subsystem::Renderer);
            }
        }

        if self.aa_pass.is_some() {
            // `AntialiasingPass` keeps its textures private; these are the
            // exact allocations `on_resize` makes (AA-out RGBA16Float and the
            // two SMAA RGBA8 textures, both swapchain-sized, plus the 1-1
            // dummy).
            let pixels = u64::from(self.width) * u64::from(self.height);
            register_gpu("3d:aa output", pixels * 8, Subsystem::Renderer);
            register_gpu("3d:aa smaa edge", pixels * 4, Subsystem::Renderer);
            register_gpu("3d:aa smaa blend", pixels * 4, Subsystem::Renderer);
            register_gpu("3d:aa dummy", 8, Subsystem::Renderer);
        }
    }

    /// Registers (or refreshes) the pooled Pure2D layer resources.
    ///
    /// One aggregate entry per pool keeps the label set stable while the number
    /// of layers changes: the byte count is recomputed from the live textures,
    /// so recreation replaces it instead of adding to it.
    fn register_layer_memory(&self) {
        use ferrous_core::memory::{register_gpu, unregister_gpu, Subsystem};
        let Some(res) = self.layer_res.as_ref() else {
            Self::unregister_layer_memory();
            return;
        };
        let layer_textures = res
            .textures
            .iter()
            .flatten()
            .map(|layer| texture_bytes(&layer.texture))
            .sum::<u64>();
        register_gpu("2d:layer textures", layer_textures, Subsystem::Renderer2d);

        let effect_targets = res
            .effect_targets
            .iter()
            .flatten()
            .flat_map(|targets| targets.textures.iter())
            .map(texture_bytes)
            .sum::<u64>();
        register_gpu(
            "2d:layer effect targets",
            effect_targets,
            Subsystem::Renderer2d,
        );

        let mut backdrops = res
            .layer_backdrops
            .iter()
            .flatten()
            .map(|backdrop| texture_bytes(&backdrop.texture))
            .sum::<u64>();
        if let Some(backdrop) = &res.root_backdrop {
            backdrops = backdrops.saturating_add(texture_bytes(&backdrop.texture));
        }
        register_gpu("2d:layer backdrops", backdrops, Subsystem::Renderer2d);

        let uniforms = self
            .effect_uniforms
            .buffers
            .iter()
            .map(wgpu::Buffer::size)
            .sum::<u64>();
        register_gpu("2d:effect uniform pool", uniforms, Subsystem::Renderer2d);

        if let Some(buffer) = &self.composite_buffer {
            register_gpu(
                "2d:composite instances",
                buffer.size(),
                Subsystem::Renderer2d,
            );
        } else {
            unregister_gpu("2d:composite instances", Subsystem::Renderer2d);
        }
    }

    /// Removes the pooled layer entries when the pool is dropped.
    ///
    /// The composite instance buffer and the effect uniform pool survive a
    /// pool invalidation, so their entries stay valid.
    fn unregister_layer_memory() {
        use ferrous_core::memory::{unregister_gpu, Subsystem};
        unregister_gpu("2d:layer textures", Subsystem::Renderer2d);
        unregister_gpu("2d:layer effect targets", Subsystem::Renderer2d);
        unregister_gpu("2d:layer backdrops", Subsystem::Renderer2d);
    }

    /// Enables per-pass GPU timestamps when the frame trace is on and the
    /// adapter exposes `TIMESTAMP_QUERY`.  The engine runner calls this after
    /// constructing the renderer; a headless harness never does, so the
    /// export path cannot create a query set on a software adapter.
    pub fn enable_gpu_timings(&mut self) {
        if !self.gpu_timings.supported() {
            self.gpu_timings =
                crate::gpu_timing::GpuTimings::new(&self.context.device, &self.context.queue);
        }
    }

    /// Starts the non-blocking GPU timestamp readback.  Call **after** the
    /// queue submit of the frame; the next frames poll it without blocking.
    pub fn after_submit(&mut self) {
        self.gpu_timings.after_submit();
    }

    /// Median GPU milliseconds per instrumented pass, plus the unsupported
    /// marker when the adapter cannot timestamp.
    #[must_use]
    pub fn gpu_timings_summary(&self) -> (Vec<(String, f64)>, Vec<String>) {
        self.gpu_timings.summary()
    }

    /// Visible world-space rect `(min, max)` for the current Pure2D camera,
    /// expanded by the effective culling margin.
    ///
    /// Computed by inverting the camera's view-projection and unprojecting the
    /// four NDC corners `(-1, -1)  (1, 1)` at `z = 0`.  For the Pure2D
    /// orthographic camera the `xy` of those points is exactly the world rect
    /// the camera can see (independent of the pan/zoom encoding), so it stays
    /// correct for `set_ortho_size`, `set_camera_eye` and camera-target pan.
    ///
    /// The margin is `max(cull_margin, 4 * world_units_per_pixel)`: the caller's
    /// world-space margin plus a 4-pixel floor that keeps the SDF anti-aliasing
    /// band and sub-pixel line widening from popping at the viewport edge.
    fn pure2d_cull_rect(&self) -> (glam::Vec2, glam::Vec2) {
        let vp = self.camera_system.view_proj();
        let inv = vp.inverse();
        let mut min = glam::Vec2::splat(f32::INFINITY);
        let mut max = glam::Vec2::splat(f32::NEG_INFINITY);
        for (x, y) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let p = inv.project_point3(glam::Vec3::new(x, y, 0.0));
            let xy = glam::Vec2::new(p.x, p.y);
            min = min.min(xy);
            max = max.max(xy);
        }
        // `shape_2d.wgsl` / `sprite_2d.wgsl` derive world_units_per_pixel as
        // `2 / (|view_proj[0][0]| * resolution.x)`.
        let axis = vp.x_axis.x.abs();
        let world_pixel_size = if axis > 1e-9 {
            2.0 / (axis * self.width.max(1) as f32)
        } else {
            0.0
        };
        // The canonical quad AABB does not include the shader's AA expansion
        // nor the per-instance minimum line width (`min_px`). Account for both:
        // 4 px covers the 1.5 px AA padding + slack, and MAX_MIN_PX_LOGICAL in
        // logical px (resolved through the same pixel ratio the shader uses)
        // covers the widest line floor.
        let ratio = self.renderer_2d_pure.pixel_ratio().max(1.0);
        let margin = self
            .render_2d_config
            .cull_margin
            .max(world_pixel_size * (4.0 + ferrous_2d::render::types::MAX_MIN_PX_LOGICAL * ratio));
        (
            min - glam::Vec2::splat(margin),
            max + glam::Vec2::splat(margin),
        )
    }

    // --- Retained static 2D batches ---

    /// Creates a retained static 2D batch from `shapes` and uploads it to GPU
    /// **once**.  Every subsequent frame draws it with a single instanced draw
    /// call and **no** per-frame upload; call [`Self::update_static_2d_batch`]
    /// when the geometry changes.
    ///
    /// Only the SDF shape pipeline is retained here (rect / circle / line /
    /// triangle / polygon_triangle).  Textured sprites stay on the immediate
    /// path.  The buffer is `VERTEX | COPY_DST` and grows to the next power of
    /// two, with a 128-instance minimum.  An empty slice is allowed (the batch
    /// keeps its slot and draws nothing until updated).
    pub fn create_static_2d_batch(
        &mut self,
        shapes: &[ferrous_2d::render::ShapeInstance],
    ) -> Static2dBatchId {
        let batch = Self::build_static_2d_buffer(&self.context.device, &self.context.queue, shapes);
        let index = match self.static_2d_free.pop() {
            Some(i) => i,
            None => {
                self.static_2d_batches.push(Static2dBatchSlot {
                    generation: 0,
                    batch: None,
                });
                (self.static_2d_batches.len() - 1) as u32
            }
        };
        let slot = &mut self.static_2d_batches[index as usize];
        let generation = slot.generation;
        slot.batch = Some(batch);
        Static2dBatchId { index, generation }
    }

    /// Replaces the contents of a retained batch, reusing its GPU buffer when
    /// the new slice fits; otherwise the buffer is recreated with amortized
    /// (next power of two) capacity.
    ///
    /// A stale or unknown `id` is a no-op (see [`Static2dBatchId`]).
    pub fn update_static_2d_batch(
        &mut self,
        id: Static2dBatchId,
        shapes: &[ferrous_2d::render::ShapeInstance],
    ) {
        let Some(slot) = self.static_2d_batches.get_mut(id.index as usize) else {
            return;
        };
        if slot.generation != id.generation {
            return;
        }
        let Some(batch) = slot.batch.as_mut() else {
            return;
        };
        let len = shapes.len() as u32;
        if len > batch.capacity {
            *batch =
                Self::build_static_2d_buffer(&self.context.device, &self.context.queue, shapes);
        } else {
            // Upload only the chunks that changed since the last upload: a
            // local edit (one wall) re-sends a few KB instead of the scene.
            let packed = crate::static_2d::pack_shapes(shapes);
            for (start, end) in crate::static_2d::dirty_ranges(&batch.cpu, &packed) {
                let offset = (start * std::mem::size_of::<ferrous_2d::render::ShapeGpu>()) as u64;
                self.context.queue.write_buffer(
                    &batch.buffer,
                    offset,
                    bytemuck::cast_slice(&packed[start..end]),
                );
            }
            batch.count = len;
            batch.z = crate::static_2d::batch_min_z(shapes);
            batch.chunk_aabbs = crate::static_2d::chunk_aabbs(shapes);
            batch.cpu = packed;
        }
    }

    /// Frees a retained batch's GPU buffer and invalidates its handle.  Unknown
    /// or stale ids are ignored.
    pub fn destroy_static_2d_batch(&mut self, id: Static2dBatchId) {
        let Some(slot) = self.static_2d_batches.get_mut(id.index as usize) else {
            return;
        };
        if slot.generation != id.generation || slot.batch.is_none() {
            return;
        }
        slot.batch = None;
        // Bump the generation so handles issued before destroy can never
        // address the slot once it is reused.
        slot.generation = slot.generation.wrapping_add(1);
        self.static_2d_free.push(id.index);
    }

    /// Number of live retained batches (including empty ones).  Cheap; for
    /// diagnostics.
    pub fn static_2d_batch_count(&self) -> usize {
        self.static_2d_batches
            .iter()
            .filter(|s| s.batch.is_some())
            .count()
    }

    /// Draws all active retained static 2D batches into a **new** render pass
    /// over `view` (`LoadOp::Load`, no depth attachment).
    ///
    /// Normally you do **not** need this: when
    /// [`Render2dConfig::static_batches`] is enabled the Pure2D pass draws the
    /// batches automatically, before the immediate shape/sprite stream.  This
    /// entry point is for consumers that drive their own encoder/compositing;
    /// combining it with the automatic Pure2D path draws the batches twice.
    pub fn draw_static_2d_batches(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) {
        // This escape hatch can run before the first Pure2D frame, so the
        // swapchain 2-D set must exist before any batch is recorded.
        self.renderer_2d_pure.ensure();
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Static2D Batches Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        self.emit_static_2d_batches(&mut rpass, None, false);
    }

    /// Emits the active static batches into an already-open render pass,
    /// ordered by representative `z` (then slot index).  Returns the number of
    /// batches drawn; no-op (0) when [`Render2dConfig::static_batches`] is off.
    fn emit_static_2d_batches(
        &mut self,
        rpass: &mut wgpu::RenderPass<'_>,
        bg_view: Option<usize>,
        no_cull: bool,
    ) -> u32 {
        if !self.render_2d_config.static_batches {
            return 0;
        }
        // Non-allocating ordering via the reusable scratch.
        let mut order = std::mem::take(&mut self.static_2d_order_scratch);
        order.clear();
        for (i, slot) in self.static_2d_batches.iter().enumerate() {
            if let Some(b) = &slot.batch {
                if b.count > 0 {
                    order.push(i as u32);
                }
            }
        }
        order.sort_unstable_by(|&a, &b| {
            let za = self.static_2d_batches[a as usize]
                .batch
                .as_ref()
                .map(|x| x.z)
                .unwrap_or(0.0);
            let zb = self.static_2d_batches[b as usize]
                .batch
                .as_ref()
                .map(|x| x.z)
                .unwrap_or(0.0);
            za.partial_cmp(&zb)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.cmp(&b))
        });
        // Chunk culling: only the runs of chunks that touch the visible rect
        // are drawn, in their original order (painter order is preserved).
        let cull = self.render_2d_config.cull_2d && !no_cull;
        let (rmin, rmax) = if cull {
            self.pure2d_cull_rect()
        } else {
            (
                glam::Vec2::splat(f32::NEG_INFINITY),
                glam::Vec2::splat(f32::INFINITY),
            )
        };
        let mut runs = std::mem::take(&mut self.static_2d_runs_scratch);
        let mut drawn = 0u32;
        let mut culled = 0u32;
        for &idx in &order {
            if let Some(b) = self.static_2d_batches[idx as usize].batch.as_ref() {
                runs.clear();
                let visible = if cull {
                    crate::static_2d::visible_runs(&b.chunk_aabbs, b.count, rmin, rmax, &mut runs)
                } else {
                    runs.push((0, b.count));
                    b.count
                };
                culled += b.count - visible;
                if runs.is_empty() {
                    continue;
                }
                for &(start, count) in &runs {
                    if let Some(i) = bg_view {
                        if let Some(bg) = self.renderer_2d_pure.view_shape_bg(i) {
                            self.renderer_2d_pure
                                .render_static_shapes_range_bg(rpass, bg, &b.buffer, start, count);
                        }
                    } else {
                        self.renderer_2d_pure
                            .render_static_shapes_range(rpass, &b.buffer, start, count);
                    }
                }
                self.renderer_2d_pure.record_static_batch();
                drawn += 1;
            }
        }
        self.renderer_2d_pure.add_culled_instances(culled);
        self.static_2d_runs_scratch = runs;
        self.static_2d_order_scratch = order;
        drawn
    }

    /// Allocates a persistent instance buffer and uploads `shapes` once.
    fn build_static_2d_buffer(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shapes: &[ferrous_2d::render::ShapeInstance],
    ) -> Static2dBatch {
        let len = shapes.len() as u32;
        let capacity = len.next_power_of_two().max(Static2dBatch::MIN_CAPACITY);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Static2D Batch Instance Buffer"),
            size: (capacity as usize * std::mem::size_of::<ferrous_2d::render::ShapeGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cpu = crate::static_2d::pack_shapes(shapes);
        if len > 0 {
            queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&cpu));
        }
        Static2dBatch {
            buffer,
            capacity,
            count: len,
            z: crate::static_2d::batch_min_z(shapes),
            cpu,
            chunk_aabbs: crate::static_2d::chunk_aabbs(shapes),
        }
    }

    /// Wall-clock duration of the last frame in milliseconds (engine runner
    /// only; `0.0` for a manually-driven renderer / headless harness).
    ///
    /// Same-machine relative delta only " never an absolute fps claim.
    pub fn frame_ms(&self) -> f32 {
        self.frame_ms
    }

    /// Rolling (EMA) average of [`Self::frame_ms`] in milliseconds.
    pub fn frame_ms_avg(&self) -> f32 {
        self.frame_ms_avg
    }

    /// Records the wall-clock duration of a frame, updating the rolling
    /// average.  Called by `ferrous_engine`'s runner; cheap and allocation-free.
    pub fn record_frame_time(&mut self, ms: f32) {
        self.frame_ms = ms;
        // EMA with a 60-frame time constant.  `alpha = 1/60`.
        const ALPHA: f32 = 1.0 / 60.0;
        if self.frame_count == 0 {
            self.frame_ms_avg = ms;
        } else {
            self.frame_ms_avg += (ms - self.frame_ms_avg) * ALPHA;
        }
        self.frame_count = self.frame_count.wrapping_add(1);
    }

    /// Human-readable name of the active wgpu backend: `"vulkan"`,
    /// `"webgpu"`, `"gl"`, `"metal"`, `"dx12"` or `"unknown"`.
    ///
    /// Useful for logging which backend a consumer is running on.
    pub fn backend_name(&self) -> &'static str {
        match self.context.backend {
            wgpu::Backend::Vulkan => "vulkan",
            wgpu::Backend::BrowserWebGpu => "webgpu",
            wgpu::Backend::Gl => "gl",
            wgpu::Backend::Metal => "metal",
            wgpu::Backend::Dx12 => "dx12",
            _ => "unknown",
        }
    }

    /// Handles input events, specifically camera control input.
    ///
    /// Delegates input handling to the camera system for orbit controls.
    pub fn handle_input(&mut self, input: &mut ferrous_core::input::InputState, dt: f32) {
        self.camera_system.handle_input(input, dt);
        self.mark_dirty();
    }

    pub fn begin_frame(&self) -> wgpu::CommandEncoder {
        self.context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Renderer Frame Encoder"),
            })
    }

    /// Mutable reference to the 3D frame builder (mesh cache, packets).
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn world_builder_mut(&mut self) -> &mut WorldBuilder {
        &mut self.world_builder
    }

    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn camera(&self) -> &crate::camera::Camera {
        &self.camera_system.camera
    }

    /// Converts a screen-space coordinate (mouse position) into a world-space ray.
    ///
    /// Returns `(origin, direction)`.  `screen_pos` should be in pixels relative
    /// to the top-left of the renderer's viewport.
    pub fn get_ray(&self, screen_pos: (f32, f32)) -> (glam::Vec3, glam::Vec3) {
        let (w, h) = (self.width as f32, self.height as f32);

        // Convert screen pixels to Normalized Device Coordinates (NDC) [-1, 1]
        // WebGPU Y is up in NDC, but screen Y is down.
        let ndc = glam::Vec2::new(
            (screen_pos.0 / w) * 2.0 - 1.0,
            1.0 - (screen_pos.1 / h) * 2.0,
        );

        let inv_vp = self.camera_system.view_proj().inverse();

        // Unproject two points (near and far plane) to find the ray direction
        let n = inv_vp.project_point3(glam::Vec3::new(ndc.x, ndc.y, 0.0));
        let f = inv_vp.project_point3(glam::Vec3::new(ndc.x, ndc.y, 1.0));

        let dir = (f - n).normalize();
        (n, dir)
    }

    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn queue_gizmo(&mut self, gizmo: crate::scene::GizmoDraw) {
        // A gizmo is a 3-D draw: build the deferred resources on first use.
        self.ensure_three_d();
        if let Some(gizmo_system) = self.gizmo_system.as_mut() {
            gizmo_system.queue(gizmo);
        }
        self.mark_dirty();
    }

    /// Creates a GPU mesh from a list of vertices and indices.
    ///
    /// This method automatically calculates the mesh's AABB (bounding box)
    /// and generates tangent vectors for correct normal mapping.
    pub fn create_mesh(&self, name: &str, mut vertices: Vec<Vertex>, indices: Vec<u32>) -> Mesh {
        log::debug!(
            "[Mesh] Creating: {} (V:{}, I:{})",
            name,
            vertices.len(),
            indices.len()
        );

        if indices.is_empty() {
            return Mesh::empty(&self.context.device);
        }

        log::debug!("[Mesh] Computing tangents for {}...", name);

        crate::geometry::compute_tangents(&mut vertices, &indices);

        log::debug!("[Mesh] Uploading {} to GPU...", name);

        // Use full u32 indices for professionalism and to support larger meshes.
        // Previously this was truncated to u16 which caused issues with meshes > 65k vertices.

        // Calculate the Axis-Aligned Bounding Box (AABB) from vertex positions
        let mut min = glam::Vec3::splat(f32::INFINITY);
        let mut max = glam::Vec3::splat(f32::NEG_INFINITY);

        for v in &vertices {
            let p = glam::Vec3::new(v.position[0], v.position[1], v.position[2]);
            min = min.min(p);
            max = max.max(p);
        }

        // Add a small epsilon to Y for perfectly flat meshes like floors to avoid culling issues
        if (max.y - min.y).abs() < 0.01 {
            min.y -= 0.01;
            max.y += 0.01;
        }

        let aabb = crate::scene::culling::Aabb::new(min, max);

        Mesh {
            vertex_buffer: crate::resources::buffer::create_vertex(
                &self.context.device,
                &format!("{} VB", name),
                &vertices,
            ),
            index_buffer: crate::resources::buffer::create_index(
                &self.context.device,
                &format!("{} IB", name),
                &indices,
            ),
            index_count: indices.len() as u32,
            vertex_count: vertices.len() as u32,
            index_format: wgpu::IndexFormat::Uint32,
            aabb,
        }
    }

    /// Sets the background sky mode (Solid, Cubemap, or Procedural).
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn set_sky_mode(&mut self, mode: SkyMode) {
        if let SkyMode::Solid(color) = &mode {
            // A solid sky needs no GPU resources; keep it for `ensure_three_d`.
            self.sky_solid = Some(*color);
            if let Some(world_pass) = self.world_pass.as_mut() {
                world_pass.sky_mode = mode;
            }
        } else {
            self.ensure_three_d();
            if let Some(world_pass) = self.world_pass.as_mut() {
                world_pass.sky_mode = mode;
            }
        }
        self.mark_dirty();
    }

    /// Convenience helper to switch to the procedural atmospheric HDR sky.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn set_sky_procedural(&mut self) {
        self.ensure_three_d();
        let sky = ProceduralSkyPass::new(
            &self.context.device,
            &self.pipeline_layouts,
            self.camera_system.gpu.bind_group.clone(),
            self.world_pass
                .as_ref()
                .expect("the world pass exists after ensure_three_d")
                .environment
                .bind_group
                .clone(),
            crate::render_target::HdrTexture::FORMAT,
            1, // HDR target is always single-sample
        );
        self.set_sky_mode(SkyMode::Procedural(sky));
        self.mark_dirty();
    }

    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn sync_world(&mut self, world: &ferrous_core::scene::World) {
        // World/ECS synchronisation is a 3-D path; a Flat2D/Pure2D frame must
        // not build the deferred resources (prompt 17 S4).
        if self.mode != RendererMode::Full3D {
            return;
        }
        self.ensure_three_d();
        // 0. Sync DirectionalLight ECS component -> GPU uniform (if present)
        {
            use ferrous_core::scene::DirectionalLight;
            let lights: Vec<DirectionalLight> = world
                .ecs
                .query::<DirectionalLight>()
                .map(|(_, l)| *l)
                .collect();
            if let Some(light) = lights.first() {
                self.set_directional_light(
                    [light.direction.x, light.direction.y, light.direction.z],
                    [light.color.r, light.color.g, light.color.b],
                    light.intensity,
                );
            }
        }

        // 0d. Sync ParticleEmitter ECS components -> ParticleSystem
        {
            use ferrous_core::scene::ParticleEmitter;
            use ferrous_ecs::prelude::Query;
            let emitters =
                Query::<(&ferrous_core::scene::GlobalTransform, &ParticleEmitter)>::new(&world.ecs);
            let emitters_data: Vec<_> =
                emitters.iter().map(|(_, (t, e))| (*t, e.clone())).collect();

            if let Some((transform, emitter)) = emitters_data.first() {
                if let Some(ps) = &mut self.particle_system {
                    let (_, _, translation) = transform.0.to_scale_rotation_translation();
                    ps.update(
                        &self.context.queue,
                        0.016, // hardcoded for now, should use TimeSystem
                        [translation.x, translation.y, translation.z],
                        if emitter.active {
                            emitter.spawn_rate
                        } else {
                            0.0
                        },
                    );
                }
            }
        }

        // 0b. Sync Camera3D ECS component -> renderer camera (if present)
        {
            use ferrous_core::scene::Camera3D;
            let cameras: Vec<Camera3D> = world.ecs.query::<Camera3D>().map(|(_, c)| *c).collect();
            if let Some(cam3d) = cameras.first() {
                self.camera_system.camera.eye = cam3d.eye;
                self.camera_system.camera.target = cam3d.target;
                self.camera_system.camera.set_fov_degrees(cam3d.fov_deg);
                self.camera_system
                    .camera
                    .set_near_far(cam3d.near, cam3d.far);
            }
        }

        // 0c. Sync Material ECS components -> MaterialDescriptors
        {
            use ferrous_core::scene::world::MaterialComponent;
            let mat_updates: Vec<(
                u64,
                ferrous_core::scene::MaterialHandle,
                ferrous_core::scene::MaterialDescriptor,
            )> = world
                .ecs
                .query::<MaterialComponent>()
                .map(|(e, m)| (e.index as u64, m.handle, m.descriptor.clone()))
                .collect();

            for (ecs_id, handle, desc) in mat_updates {
                let needs_update = self
                    .world_material_descs
                    .get(&ecs_id)
                    .map(|prev| *prev != desc)
                    .unwrap_or(true);

                if needs_update {
                    self.material_registry
                        .as_mut()
                        .expect("the material registry exists after ensure_three_d")
                        .update_params(&self.context.queue, handle, &desc);
                    self.world_material_descs.insert(ecs_id, desc.clone());
                }
            }
        }

        // 1. Build frustum from current camera (using WGPU-corrected matrices)
        let camera_packet = crate::graph::frame_packet::CameraPacket {
            view_proj: self.camera_system.view_proj(),
            eye: self.camera_system.camera.eye,
        };
        let frustum = Frustum::from_view_proj(&camera_packet.view_proj);

        // 2. ECS query -> populate frame_builder world instanced caches
        {
            let world_pass_ref = self
                .world_pass
                .as_mut()
                .expect("the world pass exists after ensure_three_d");
            let prepass_ref = self
                .prepass
                .as_mut()
                .expect("the prepass exists after ensure_three_d");
            let instance_buf = self
                .instance_buf
                .as_mut()
                .expect("the instance buffer exists after ensure_three_d");
            let shadow_instance_buf = self
                .shadow_instance_buf
                .as_mut()
                .expect("the shadow instance buffer exists after ensure_three_d");
            let vp = self.viewport;
            let vp_mat = camera_packet.view_proj;
            let instance_layout = self.pipeline_layouts.instance.clone();
            self.world_builder.build_world_commands(
                world,
                &self.context.device,
                &frustum,
                self.camera_system.camera.eye,
                vp_mat,
                vp,
                instance_buf,
                &instance_layout,
                shadow_instance_buf,
                &mut |bg: std::sync::Arc<wgpu::BindGroup>,
                      shadow_bg: std::sync::Arc<wgpu::BindGroup>| {
                    world_pass_ref.set_instance_buffer(bg.clone());
                    world_pass_ref.set_shadow_instance_buffer(shadow_bg);
                    prepass_ref.set_instance_buffer(bg);
                },
                &self.context.queue,
            );
            // `build_world_commands` may have grown the instance buffers.
            ferrous_core::memory::register_gpu(
                "3d:instance buffer",
                instance_buf.buffer.size(),
                ferrous_core::memory::Subsystem::Renderer,
            );
            ferrous_core::memory::register_gpu(
                "3d:shadow instance buffer",
                shadow_instance_buf.buffer.size(),
                ferrous_core::memory::Subsystem::Renderer,
            );
        }
        self.world_builder.scene_dirty = true;
    }

    /// Renders the scene into an external texture view.
    ///
    /// Available with and without the `gui` feature; without it, `ui_batch`
    /// must be `None`.  The Pure2D branch does not need any GUI resource.
    pub fn render_to_view(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        ui_batch: Option<UiBatch>,
    ) {
        self.render_internal(encoder, RenderDest::View(view), ui_batch);
    }

    /// Renders the scene into an external texture and view.
    ///
    /// Like [`Self::render_to_view`], but also knows the underlying texture, so
    /// backdrop-aware layer compositing (overlay, darken, lighten) can snapshot
    /// the destination before blending.  The texture must have been created
    /// with [`wgpu::TextureUsages::COPY_SRC`].
    pub fn render_to_texture_view(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        view: &wgpu::TextureView,
        ui_batch: Option<UiBatch>,
    ) {
        self.render_internal(encoder, RenderDest::Texture(texture, view), ui_batch);
    }

    /// Renders the scene to its own internal [`RenderTarget`].
    /// Useful for headless mode or off-screen composition.
    pub fn render_to_internal_target(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        ui_batch: Option<UiBatch>,
    ) {
        self.render_internal(encoder, RenderDest::Target, ui_batch);
    }

    /// Returns the packet's buffers to the frame scratch and keeps the GUI
    /// batch warm.
    ///
    /// A 3-D build hands the packet back to `WorldBuilder` (its instanced
    /// caches); a Flat2D build has no world caches and only reclaims the GUI
    /// batch.
    fn reclaim_frame_packet(&mut self, packet: crate::graph::FramePacket) {
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        {
            if let Some(batch) = self.world_builder.reclaim(packet) {
                self.frame_builder.store_ui_batch(batch);
            }
        }
        #[cfg(all(
            not(any(feature = "render-3d", not(feature = "flat2d"))),
            feature = "gui"
        ))]
        {
            let mut packet = packet;
            if let Some(mut batch) = packet.remove::<UiBatch>() {
                batch.clear();
                self.frame_builder.store_ui_batch(batch);
            }
        }
        #[cfg(all(
            not(any(feature = "render-3d", not(feature = "flat2d"))),
            not(feature = "gui")
        ))]
        let _ = packet;
    }

    fn render_internal(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        dest: RenderDest,
        ui_batch: Option<UiBatch>,
    ) {
        // Frame start: reset the 2D counters so `frame_2d_stats()` reports the
        // counters accumulated by this frame's `prepare_*`/`render_*` calls
        // only.  Cheap (six relaxed atomic stores); done unconditionally so the
        // stats are consistent even when the mode changes between frames.
        self.renderer_2d_pure.reset_frame_counters();
        self.gpu_timings.poll(&self.context.device);
        self.gpu_timings.begin_frame();

        // Materialize the internal target before borrowing it.  A 3-D frame
        // always needs its depth attachment, even when it presents to an
        // external view; a 2-D frame needs it only for `RenderDest::Target`.
        let needs_target = matches!(&dest, RenderDest::Target)
            || !matches!(self.mode, RendererMode::Pure2D | RendererMode::Flat2D);
        if needs_target {
            let device = self.context.device.clone();
            if self.render_target.ensure_allocated(&device) {
                self.register_render_target_memory();
            }
        }

        // Resolve target view. If internal, use a raw pointer to avoid conflicting
        // borrows with &mut self used by passes later.
        let (target_view, target_texture) = match dest {
            RenderDest::View(v) => (v, None),
            RenderDest::Texture(t, v) => (v, Some(t)),
            RenderDest::Target => unsafe {
                // Both references point into `self.render_target`, which is not
                // mutated while the frame is being encoded.  The raw-pointer
                // dance keeps the immutable borrows disjoint from `&mut self`.
                let view = &*(self
                    .render_target
                    .color_view()
                    .expect("the target is allocated before a Target render")
                    as *const wgpu::TextureView);
                let texture = &*(self
                    .render_target
                    .color_texture()
                    .expect("the target is allocated before a Target render")
                    as *const wgpu::Texture);
                (view, Some(texture))
            },
        };

        // Flat2D is a GUI-only frame: it uses an identity camera packet and
        // never materializes the camera system.  Pure2D/Full3D sync the real
        // camera as before.
        let camera_packet = if self.mode == RendererMode::Flat2D {
            CameraPacket {
                view_proj: glam::Mat4::IDENTITY,
                eye: glam::Vec3::ZERO,
            }
        } else {
            self.camera_system.sync_gpu(&self.context.queue);
            CameraPacket {
                view_proj: self.camera_system.view_proj(),
                eye: self.camera_system.camera.eye,
            }
        };
        let _batch = frame_trace::stage(Stage::BatchBuild);
        // A 3-D build gets the world draw commands from `WorldBuilder`; a
        // Flat2D build only needs an empty packet to carry the GUI batch and
        // the camera/viewport, so no 3-D cache or mesh module is involved.
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        let (packet, stats) = self.world_builder.build(self.viewport, camera_packet);
        #[cfg(all(not(feature = "render-3d"), feature = "flat2d"))]
        let (packet, stats) = (
            crate::graph::FramePacket::new(Some(self.viewport), camera_packet),
            RenderStats::default(),
        );
        drop(_batch);

        self.render_stats = stats;

        #[cfg(feature = "gui")]
        let mut packet = packet;
        #[cfg(not(feature = "gui"))]
        let packet = packet;
        #[cfg(feature = "gui")]
        if let Some(b) = ui_batch {
            packet.insert(b);
        }
        #[cfg(not(feature = "gui"))]
        let _ = ui_batch;

        // --- Pure2D fast path ---
        // Pipeline minima: Clear -> Shapes SDF -> Sprites -> UI -> Extra passes.
        // Sin Prepass, SSAO, WorldPass, Gizmos, Particles, PostFX ni tone-mapping.
        // NOTA: camera_system.sync_gpu() ya se llamo arriba, no repetir.
        if self.mode == RendererMode::Pure2D {
            // Three draws are possible for a Pure2D frame:
            // - Linear: straight into the sRGB target as before (no root, no
            //   present, no extra memory);
            // - Srgb with a non-sRGB view of the target: shaders output
            //   encoded values and the fixed-function blender works in gamma
            //   space, again with no root;
            // - Srgb without that view (or `RenderDest::View`): the
            //   `Rgba16Float` root plus one present pass, the universal
            //   fallback.
            let space = self.blend_space_2d;
            let target_is_srgb = self.format.is_srgb();
            let use_encoded = space.is_srgb()
                && self.pure2d_encoded_view
                && target_texture.is_some()
                && target_is_srgb
                // Layer-free frames take the cheap encoded view; a frame with
                // offscreen layers keeps the 16-bit root so the layer
                // composite is not quantised to 8 bits (that moved golden
                // pixels by up to 3 codes in the showcase).
                && !self.frame_uses_layers;
            // A non-sRGB target needs no view and no root: encoded values go
            // straight in.
            let use_direct_encoded = space.is_srgb() && !target_is_srgb;
            let use_root =
                space.is_srgb() && !use_encoded && !use_direct_encoded && self.pure2d_rooted;
            // If neither path exists (an adapter that cannot blend Rgba16Float
            // and only a view, not a texture), fall back to linear rather than
            // double-encoding.
            let effective_space =
                if space.is_srgb() && !use_encoded && !use_direct_encoded && !use_root {
                    BlendSpace2d::Linear
                } else {
                    space
                };
            let draw_format = if use_encoded {
                non_srgb_format(self.format)
            } else if use_root {
                self.pure2d_format
            } else {
                self.format
            };
            self.pure2d_active_format = draw_format;
            self.pure2d_frame_space = effective_space;
            self.renderer_2d_pure.set_blend_space(effective_space);
            self.renderer_2d_pure.set_output_format(draw_format);
            if use_root && self.two_d_root.is_none() {
                self.ensure_pure2d_root();
            }
            // Taking the root out keeps every later `&mut self` (the layer
            // renderer and the GUI pass) free of aliasing tricks.
            let mut root = self.two_d_root.take();
            if use_root {
                self.pure2d_root_idle_frames = 0;
            } else if root.is_some() {
                self.pure2d_root_idle_frames = self.pure2d_root_idle_frames.saturating_add(1);
                if self.pure2d_root_idle_frames >= ROOT_RETIRE_FRAMES_2D {
                    ferrous_core::memory::unregister_gpu(
                        "2d:root",
                        ferrous_core::memory::Subsystem::Renderer2d,
                    );
                    root = None;
                }
            }
            let clear = if effective_space.is_srgb() {
                srgb_clear_color(self.clear_color)
            } else {
                self.clear_color
            };
            let encoded_view = if use_encoded {
                target_texture.map(|texture| {
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        format: Some(draw_format),
                        ..Default::default()
                    })
                })
            } else {
                None
            };
            let (scene_view, scene_texture): (&wgpu::TextureView, Option<&wgpu::Texture>) =
                if let Some(view) = encoded_view.as_ref() {
                    (view, target_texture)
                } else if let Some(root) = root.as_ref() {
                    (root.view(), Some(root.texture()))
                } else {
                    (target_view, target_texture)
                };
            // First Pure2D frame: build the swapchain 2-D pipeline set now.
            self.renderer_2d_pure.ensure();
            // Subir la camara al renderer 2D puro
            let vp = self.camera_system.view_proj();
            let resolution = glam::Vec2::new(self.width as f32, self.height as f32);
            let _upload = frame_trace::stage(Stage::PrepareUpload);
            self.renderer_2d_pure
                .update_camera(&self.context.queue, vp, resolution);

            // Procedural grid uniform (inverse view-projection + world/px).
            if self.renderer_2d_pure.has_grid() {
                let axis = vp.x_axis.x.abs();
                let world_per_px = if axis > 1e-9 {
                    2.0 / (axis * self.width.max(1) as f32)
                } else {
                    1.0
                };
                self.renderer_2d_pure.prepare_grid(
                    &self.context.queue,
                    vp.inverse(),
                    resolution,
                    world_per_px,
                );
            }
            drop(_upload);

            // --- Pure2D painter-order batcher (audit H3) ---
            // Build a painter-order command list **without mutating** the
            // batchers, then reorder the instances into reusable scratch
            // uploads so every (pipeline, texture) run is a contiguous GPU
            // range.  A run is merely a span of consecutive same-key commands
            // " their z may differ " so N distinct-z shapes collapse to one
            // draw call and a texture's sprites collapse to one draw per
            // contiguous span.  Global painter order is preserved exactly.
            //
            // This keeps the path allocation-free once the scratch buffers are
            // warm: `sort_unstable_by` on the total-order `(z, command)` key
            // allocates nothing (the command is a unique tie-break, so
            // stability is not needed), and every `Vec` below is reused across
            // frames when `render_2d_config.scratch_reuse` (default).  With it
            // disabled, fresh `Vec`s reproduce the pre-optimization behaviour
            // for A/B comparison.
            self.layer_passes_drawn = 1;
            // Only this frame's pushes decide the path: layers_2d keeps the
            // pooled records between frames, so testing it would send a frame with
            // no layers down the layered path and drop its batched draws.
            if self.frame_uses_layers {
                self.render_layered_2d(encoder, scene_texture, scene_view);
            } else {
                let n_shapes = self.shape_batcher.instances.len();
                let n_sprites = self.sprite_batcher_2d.total_instances();
                let n_meshes = self.mesh_batcher_2d.draws.len();
                let n_text = self.text_batcher_2d.len();
                let total = n_shapes + n_sprites + n_meshes + n_text;
                let scratch_reuse = self.render_2d_config.scratch_reuse;
                // Two or more recorded views switch to the per-view camera path.
                let multi_view = self.views_2d.len() > 1;

                // --- 2D viewport culling rect ---
                // Instances whose world AABB is fully outside the visible camera
                // rect (expanded by the AA-safe margin) are dropped *before* the
                // sort and the run walk, so they cost neither sorting nor upload,
                // and surviving same-key runs that were separated by them
                // coalesce.  Gated by `Render2dConfig::cull_2d`.
                // Per-view culling is not applied yet; skip global culling when the
                // frame is split so shapes meant for another view are not dropped
                // using the primary camera.
                let cull = self.render_2d_config.cull_2d && !multi_view;
                let (rmin, rmax) = if cull {
                    self.pure2d_cull_rect()
                } else {
                    (
                        glam::Vec2::splat(f32::NEG_INFINITY),
                        glam::Vec2::splat(f32::INFINITY),
                    )
                };

                let mut draw_list: Vec<(f32, DrawCommand2d)> = if scratch_reuse {
                    let mut v = std::mem::take(&mut self.draw_list_scratch);
                    v.clear();
                    v
                } else {
                    Vec::new()
                };
                // Bucket-order flat copy, used to resolve `Sprite(tex, flat_idx)`.
                let mut sprite_flat: Vec<SpriteBatchEntry> = if scratch_reuse {
                    let mut v = std::mem::take(&mut self.sprite_flat_scratch);
                    v.clear();
                    v.reserve(n_sprites);
                    v
                } else {
                    Vec::with_capacity(n_sprites)
                };
                let mut shape_upload: Vec<ferrous_2d::render::ShapeGpu> = if scratch_reuse {
                    let mut v = std::mem::take(&mut self.shape_upload_scratch);
                    v.clear();
                    v.reserve(n_shapes);
                    v
                } else {
                    Vec::with_capacity(n_shapes)
                };
                let mut sprite_upload: Vec<ferrous_2d::render::SpriteInstance> = if scratch_reuse {
                    let mut v = std::mem::take(&mut self.sprite_upload_scratch);
                    v.clear();
                    v.reserve(n_sprites);
                    v
                } else {
                    Vec::with_capacity(n_sprites)
                };
                let mut mesh_vertex_upload: Vec<MeshVertex2d> = if scratch_reuse {
                    let mut v = std::mem::take(&mut self.mesh_vertex_upload_scratch);
                    v.clear();
                    v
                } else {
                    Vec::new()
                };
                let mut mesh_index_upload: Vec<u32> = if scratch_reuse {
                    let mut v = std::mem::take(&mut self.mesh_index_upload_scratch);
                    v.clear();
                    v
                } else {
                    Vec::new()
                };
                let mut text_upload: Vec<TextInstance> = if scratch_reuse {
                    let mut v = std::mem::take(&mut self.text_upload_scratch);
                    v.clear();
                    v.reserve(n_text);
                    v
                } else {
                    Vec::with_capacity(n_text)
                };
                let mut coalesced: Vec<Coalesced2dDraw> = if scratch_reuse {
                    let mut v = std::mem::take(&mut self.coalesced_2d_scratch);
                    v.clear();
                    v
                } else {
                    Vec::new()
                };

                // Fast path: shapes only, already in painter (z) order " the usual
                // CAD case (callers submit in layer order).  No command list and no
                // sort: cull and pack straight into the upload as a single run.
                // In multi-view the shape vector is already grouped per view in
                // submission order; never reorder across view boundaries.
                let shapes_in_order = multi_view
                    || (n_sprites == 0
                        && n_meshes == 0
                        && n_text == 0
                        && self
                            .shape_blend_2d
                            .iter()
                            .all(|blend| *blend == BlendMode2d::Normal)
                        && self.shape_batcher.instances.windows(2).all(|w| {
                            w[1].transform_c3[2].partial_cmp(&w[0].transform_c3[2])
                                != Some(std::cmp::Ordering::Less)
                        }));

                if shapes_in_order {
                    for shape in &self.shape_batcher.instances {
                        if cull {
                            let (amin, amax) = shape_world_aabb(shape);
                            if !aabb_intersects(amin, amax, rmin, rmax) {
                                continue;
                            }
                        }
                        shape_upload.push(ferrous_2d::render::ShapeGpu::pack(shape));
                    }
                    self.renderer_2d_pure
                        .add_culled_instances((n_shapes - shape_upload.len()) as u32);
                    if !shape_upload.is_empty() {
                        coalesced.push(Coalesced2dDraw::Shapes {
                            start: 0,
                            count: shape_upload.len() as u32,
                            blend: BlendMode2d::Normal,
                        });
                    }
                } else {
                    // --- Painter-order batcher (audit H3) ---
                    // Build a painter-order command list without mutating the
                    // batchers, then reorder the instances into the uploads so
                    // every (pipeline, texture) run is a contiguous GPU range.
                    // `sort_unstable_by` on the total-order `(z, command)` key is
                    // deterministic (the command is a unique tie-break) and
                    // allocation-free.
                    draw_list.reserve(total);
                    let mut culled = 0u32;
                    for (i, shape) in self.shape_batcher.instances.iter().enumerate() {
                        if cull {
                            let (amin, amax) = shape_world_aabb(shape);
                            if !aabb_intersects(amin, amax, rmin, rmax) {
                                culled += 1;
                                continue;
                            }
                        }
                        let blend = self
                            .shape_blend_2d
                            .get(i)
                            .copied()
                            .unwrap_or(BlendMode2d::Normal);
                        draw_list.push((
                            shape.transform_c3[2],
                            DrawCommand2d::Shape { index: i, blend },
                        ));
                    }
                    for (&tex_id, entries) in &self.sprite_batcher_2d.batches {
                        for entry in entries {
                            sprite_flat.push(*entry);
                            let inst = &entry.instance;
                            if cull {
                                let (amin, amax) = sprite_world_aabb(inst);
                                if !aabb_intersects(amin, amax, rmin, rmax) {
                                    culled += 1;
                                    continue;
                                }
                            }
                            draw_list.push((
                                inst.transform_c3[2],
                                DrawCommand2d::Sprite {
                                    texture_id: tex_id,
                                    index: sprite_flat.len() - 1,
                                    blend: entry.blend,
                                },
                            ));
                        }
                    }
                    for (index, draw) in self.mesh_batcher_2d.draws.iter().enumerate() {
                        draw_list.push((
                            draw.depth,
                            DrawCommand2d::Mesh {
                                texture_id: draw.texture_id,
                                index,
                                blend: draw.blend,
                            },
                        ));
                    }
                    for (i, (_, inst, blend)) in self.text_batcher_2d.iter().enumerate() {
                        if cull {
                            let (amin, amax) = inst.world_aabb();
                            if !aabb_intersects(amin, amax, rmin, rmax) {
                                culled += 1;
                                continue;
                            }
                        }
                        draw_list.push((
                            inst.depth(),
                            DrawCommand2d::Text {
                                index: i,
                                blend: *blend,
                            },
                        ));
                    }
                    self.renderer_2d_pure.add_culled_instances(culled);

                    draw_list.sort_unstable_by(|a, b| {
                        a.0.partial_cmp(&b.0)
                            .unwrap_or(std::cmp::Ordering::Equal)
                            .then_with(|| a.1.cmp(&b.1))
                    });

                    // Split the painter-order stream into maximal same-key runs.
                    let mut i = 0usize;
                    while i < draw_list.len() {
                        match draw_list[i].1 {
                            DrawCommand2d::Shape { blend, .. } => {
                                let run_start = shape_upload.len() as u32;
                                while i < draw_list.len() {
                                    match draw_list[i].1 {
                                        DrawCommand2d::Shape { index, blend: b } if b == blend => {
                                            shape_upload.push(ferrous_2d::render::ShapeGpu::pack(
                                                &self.shape_batcher.instances[index],
                                            ));
                                            i += 1;
                                        }
                                        _ => break,
                                    }
                                }
                                coalesced.push(Coalesced2dDraw::Shapes {
                                    start: run_start,
                                    count: shape_upload.len() as u32 - run_start,
                                    blend,
                                });
                            }
                            DrawCommand2d::Sprite {
                                texture_id: tex_id,
                                blend,
                                ..
                            } => {
                                let run_start = sprite_upload.len() as u32;
                                while i < draw_list.len() {
                                    match draw_list[i].1 {
                                        DrawCommand2d::Sprite {
                                            texture_id: t,
                                            index,
                                            blend: b,
                                        } if t == tex_id && b == blend => {
                                            let mut inst = sprite_flat[index].instance;
                                            if self.premultiplied_textures.contains(&tex_id) {
                                                inst.properties[3] = 1.0;
                                            }
                                            sprite_upload.push(inst);
                                            i += 1;
                                        }
                                        _ => break,
                                    }
                                }
                                coalesced.push(Coalesced2dDraw::Sprites {
                                    texture_id: tex_id,
                                    start: run_start,
                                    count: sprite_upload.len() as u32 - run_start,
                                    blend,
                                });
                            }
                            DrawCommand2d::Mesh {
                                texture_id: tex_id,
                                blend,
                                ..
                            } => {
                                let run_start = mesh_index_upload.len() as u32;
                                while i < draw_list.len() {
                                    match draw_list[i].1 {
                                        DrawCommand2d::Mesh {
                                            texture_id: t,
                                            index,
                                            blend: b,
                                        } if t == tex_id && b == blend => {
                                            copy_mesh_draw(
                                                &self.mesh_batcher_2d.draws[index],
                                                &self.mesh_batcher_2d.vertices,
                                                &self.mesh_batcher_2d.indices,
                                                &mut mesh_vertex_upload,
                                                &mut mesh_index_upload,
                                            );
                                            i += 1;
                                        }
                                        _ => break,
                                    }
                                }
                                coalesced.push(Coalesced2dDraw::Meshes {
                                    texture_id: tex_id,
                                    start: run_start,
                                    count: mesh_index_upload.len() as u32 - run_start,
                                    blend,
                                });
                            }
                            DrawCommand2d::Text {
                                index: first,
                                blend,
                                ..
                            } => {
                                let font = self.text_batcher_2d[first].0;
                                let run_start = text_upload.len() as u32;
                                while i < draw_list.len() {
                                    match draw_list[i].1 {
                                        DrawCommand2d::Text { index, blend: b }
                                            if self.text_batcher_2d[index].0 == font
                                                && b == blend =>
                                        {
                                            text_upload.push(self.text_batcher_2d[index].1);
                                            i += 1;
                                        }
                                        _ => break,
                                    }
                                }
                                coalesced.push(Coalesced2dDraw::Text {
                                    font,
                                    start: run_start,
                                    count: text_upload.len() as u32 - run_start,
                                    blend,
                                });
                            }
                        }
                    }
                }

                // Upload the painter-ordered coalesced buffers (one write_buffer each).
                self.renderer_2d_pure
                    .prepare_shape_gpu_slice(&self.context.queue, &shape_upload);
                self.renderer_2d_pure
                    .prepare_sprite_slice(&self.context.queue, &sprite_upload);
                self.renderer_2d_pure.prepare_mesh_slice(
                    &self.context.queue,
                    &mesh_vertex_upload,
                    &mesh_index_upload,
                );
                self.renderer_2d_pure
                    .prepare_text_slice(&self.context.queue, &text_upload);

                // Multi-view: upload one camera + grid uniform per view (before the
                // pass; uniform buffers cannot be written while encoding).
                if multi_view {
                    let views = self.views_2d.clone();
                    for (i, v) in views.iter().enumerate() {
                        let rw = v.rect[2].max(1.0);
                        let world_per_px = if v.view_proj.x_axis.x.abs() > 1e-9 {
                            2.0 / (v.view_proj.x_axis.x.abs() * rw)
                        } else {
                            1.0
                        };
                        self.renderer_2d_pure.prepare_view(
                            i,
                            &self.context.queue,
                            v.view_proj,
                            v.rect,
                            v.view_proj.inverse(),
                            world_per_px,
                        );
                    }
                }

                let shape_upload_len = shape_upload.len();

                // Un nico render pass: Clear -> Shapes -> Sprites
                {
                    let timing = self.gpu_timings.pass("Pure2D Main Pass");
                    self.renderer_2d_pure.record_pass();
                    let _encode = frame_trace::stage(Stage::Encode);
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("Pure2D Main Pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: scene_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                // Clear con el color de fondo configurado
                                load: wgpu::LoadOp::Clear(clear),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        // Sin depth en Pure2D: el Z-ordering es CPU-side vA-a z_index
                        depth_stencil_attachment: None,
                        timestamp_writes: timing.as_ref().map(|timing| timing.writes()),
                        occlusion_query_set: None,
                    });

                    if multi_view {
                        // Draw each view into its own scissor with its own camera.
                        let views = self.views_2d.clone();
                        for (i, v) in views.iter().enumerate() {
                            let x = v.rect[0].max(0.0) as u32;
                            let y = v.rect[1].max(0.0) as u32;
                            let w = (v.rect[2].max(1.0)) as u32;
                            let h = (v.rect[3].max(1.0)) as u32;
                            rpass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
                            rpass.set_scissor_rect(x, y, w, h);

                            if v.background {
                                if let Some(gb) = self.renderer_2d_pure.view_grid_bg(i) {
                                    self.renderer_2d_pure.render_grid_bg(&mut rpass, gb);
                                }
                                self.emit_static_2d_batches(&mut rpass, Some(i), true);
                            }
                            if let Some(bg) = self.renderer_2d_pure.view_shape_bg(i) {
                                let start = v.shape_start.min(shape_upload_len) as u32;
                                let end = v.shape_end.min(shape_upload_len) as u32;
                                let mut state = ferrous_2d::render::DrawState2d::new();
                                self.renderer_2d_pure.render_shapes_range_bg_blend_cached(
                                    &mut rpass,
                                    &mut state,
                                    bg,
                                    start,
                                    end.saturating_sub(start),
                                    ferrous_2d::render::BlendMode2d::Normal,
                                );
                            }
                        }
                        // Sprites are not segmented by view yet; draw them once in
                        // the first view so they still appear.
                        if let Some(bg) = self.renderer_2d_pure.view_sprite_bg(0) {
                            let mut state = ferrous_2d::render::DrawState2d::new();
                            let sprite_bgs = &self.sprite_bind_groups;
                            for draw in &coalesced {
                                if let Coalesced2dDraw::Sprites {
                                    texture_id,
                                    start,
                                    count,
                                    blend,
                                } = *draw
                                {
                                    let bg_fn = |id: u32| -> Option<&wgpu::BindGroup> {
                                        sprite_bgs.get(&id).map(|b| b.as_ref())
                                    };
                                    self.renderer_2d_pure.render_sprites_range_bg_blend_cached(
                                        &mut rpass, &mut state, bg, texture_id, start, count,
                                        bg_fn, blend,
                                    );
                                }
                                if let Coalesced2dDraw::Meshes {
                                    texture_id,
                                    start,
                                    count,
                                    blend,
                                } = *draw
                                {
                                    if let Some(texture_bg) = sprite_bgs.get(&texture_id) {
                                        self.renderer_2d_pure.render_meshes_range_blend_cached(
                                            &mut rpass,
                                            &mut state,
                                            texture_bg.as_ref(),
                                            start,
                                            count,
                                            blend,
                                        );
                                    }
                                }
                            }
                        }
                        // Text is not segmented by view yet either; draw it once in
                        // the first view.
                        if let Some(cam_bg) = self.renderer_2d_pure.view_text_bg(0) {
                            let mut state = ferrous_2d::render::DrawState2d::new();
                            for draw in &coalesced {
                                if let Coalesced2dDraw::Text {
                                    font,
                                    start,
                                    count,
                                    blend,
                                } = *draw
                                {
                                    if let Some(entry) = self.fonts_2d.get(font.handle()) {
                                        self.renderer_2d_pure.render_text_range_bg_blend_cached(
                                            &mut rpass,
                                            &mut state,
                                            cam_bg,
                                            entry.bind_group(
                                                &self.context.device,
                                                self.renderer_2d_pure.text_texture_layout(),
                                            ),
                                            start,
                                            count,
                                            blend,
                                        );
                                    }
                                }
                            }
                        }
                    } else {
                        // Procedural background grid: one full-screen triangle right
                        // after Clear, before any retained/immediate geometry.
                        self.renderer_2d_pure.render_grid(&mut rpass);

                        // Retained static batches first: one instanced draw call each,
                        // no per-frame upload.  They are drawn before the immediate
                        // stream (the cross-layer z-ordering contract is documented in
                        // `brain/2d_static_batch.md`).  No-op when the config flag is
                        // off or when there are no active batches.
                        self.emit_static_2d_batches(&mut rpass, None, false);

                        // Emit the runs in painter order.  Texture bind groups are
                        // resolved per sprite run.  One bind-state cache for the
                        // whole pass: consecutive runs of the same kind/texture/
                        // blend skip the redundant `set_*` calls (prompt 18 P5).
                        let mut draw_state = ferrous_2d::render::DrawState2d::new();
                        let sprite_bgs = &self.sprite_bind_groups;
                        for draw in &coalesced {
                            match *draw {
                                Coalesced2dDraw::Shapes {
                                    start,
                                    count,
                                    blend,
                                } => {
                                    self.renderer_2d_pure.render_shapes_range_blend_cached(
                                        &mut rpass,
                                        &mut draw_state,
                                        start,
                                        count,
                                        blend,
                                    );
                                }
                                Coalesced2dDraw::Sprites {
                                    texture_id,
                                    start,
                                    count,
                                    blend,
                                } => {
                                    let bg_fn = |id: u32| -> Option<&wgpu::BindGroup> {
                                        sprite_bgs.get(&id).map(|bg| bg.as_ref())
                                    };
                                    self.renderer_2d_pure.render_sprites_range_blend_cached(
                                        &mut rpass,
                                        &mut draw_state,
                                        texture_id,
                                        start,
                                        count,
                                        bg_fn,
                                        blend,
                                    );
                                }
                                Coalesced2dDraw::Meshes {
                                    texture_id,
                                    start,
                                    count,
                                    blend,
                                } => {
                                    if let Some(texture_bg) = sprite_bgs.get(&texture_id) {
                                        self.renderer_2d_pure.render_meshes_range_blend_cached(
                                            &mut rpass,
                                            &mut draw_state,
                                            texture_bg.as_ref(),
                                            start,
                                            count,
                                            blend,
                                        );
                                    }
                                }
                                Coalesced2dDraw::Text {
                                    font,
                                    start,
                                    count,
                                    blend,
                                } => {
                                    if let Some(entry) = self.fonts_2d.get(font.handle()) {
                                        self.renderer_2d_pure.render_text_range_blend_cached(
                                            &mut rpass,
                                            &mut draw_state,
                                            entry.bind_group(
                                                &self.context.device,
                                                self.renderer_2d_pure.text_texture_layout(),
                                            ),
                                            start,
                                            count,
                                            blend,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }

                // Hand the scratch buffers back for reuse next frame.
                if scratch_reuse {
                    self.draw_list_scratch = draw_list;
                    self.sprite_flat_scratch = sprite_flat;
                    self.shape_upload_scratch = shape_upload;
                    self.sprite_upload_scratch = sprite_upload;
                    self.mesh_vertex_upload_scratch = mesh_vertex_upload;
                    self.mesh_index_upload_scratch = mesh_index_upload;
                    self.text_upload_scratch = text_upload;
                    self.coalesced_2d_scratch = coalesced;
                }
            } // end non-layered Pure2D path

            // Present the root once into the real sRGB target, before the GUI
            // pass draws on top. The root path is the fallback for sRGB when
            // no encoded view is available; linear and encoded-view frames
            // write the target directly.
            if use_root {
                if let Some(root) = root.as_ref() {
                    let present = self
                        .two_d_present
                        .as_ref()
                        .expect("the present pipeline exists with the root");
                    let timing = self.gpu_timings.pass("Pure2D Present Pass");
                    present.encode(encoder, root, target_view, effective_space);
                    drop(timing);
                }
            }
            // Put the root back only while it is still wanted; a retired one
            // stays dropped so a linear/encoded editor pays no memory.
            if root.is_some() {
                self.two_d_root = root;
            }

            // Limpiar el sprite batcher para el siguiente frame
            self.sprite_batcher_2d.clear();

            // UI Pass encima (texto, overlays, debug GUI)
            #[cfg(feature = "gui")]
            {
                let timing = self.gpu_timings.pass("GUI Render Pass");
                let _upload = frame_trace::stage(Stage::PrepareUpload);
                self.ui_pass
                    .prepare(&self.context.device, &self.context.queue, &packet);
                drop(_upload);
                let _encode = frame_trace::stage(Stage::Encode);
                self.ui_pass.execute_timed(
                    &self.context.device,
                    &self.context.queue,
                    encoder,
                    target_view,
                    None,
                    None,
                    &packet,
                    timing.as_ref(),
                );
                drop(_encode);
            }

            // Extra passes del usuario
            for pass in &mut self.extra_passes {
                pass.prepare(&self.context.device, &self.context.queue, &packet);
                pass.execute(
                    &self.context.device,
                    &self.context.queue,
                    encoder,
                    target_view,
                    None,
                    None,
                    &packet,
                );
            }

            self.merge_gpu_frame_stats();
            self.gpu_timings.end_frame(encoder);
            self.reclaim_frame_packet(packet);
            return;
        }

        // --- Flat2D fast path ---
        if self.mode == RendererMode::Flat2D {
            #[cfg(feature = "gui")]
            {
                let timing = self.gpu_timings.pass("GUI Render Pass");
                let _upload = frame_trace::stage(Stage::PrepareUpload);
                self.ui_pass
                    .prepare(&self.context.device, &self.context.queue, &packet);
                drop(_upload);
                let _encode = frame_trace::stage(Stage::Encode);
                self.ui_pass.execute_timed(
                    &self.context.device,
                    &self.context.queue,
                    encoder,
                    target_view,
                    None,
                    None,
                    &packet,
                    timing.as_ref(),
                );
                drop(_encode);
            }
            for pass in &mut self.extra_passes {
                pass.prepare(&self.context.device, &self.context.queue, &packet);
                pass.execute(
                    &self.context.device,
                    &self.context.queue,
                    encoder,
                    target_view,
                    None,
                    None,
                    &packet,
                );
            }
            self.merge_gpu_frame_stats();
            self.gpu_timings.end_frame(encoder);
            self.reclaim_frame_packet(packet);
            return;
        }

        // Reaching here means a 3-D frame: hand it to the 3-D encoder. A
        // Flat2D build compiles that method out, so the two 2-D paths above are
        // the entire renderer.
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        self.render_three_d(encoder, target_view, packet);
        #[cfg(all(not(feature = "render-3d"), feature = "flat2d"))]
        let _ = (encoder, target_view, packet);
    }

    /// Encodes a full 3-D frame (prepass, SSAO, world, style passes, UI
    /// overlay, AA, tone mapping and post-process) into `target_view`.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    fn render_three_d(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        mut packet: crate::graph::FramePacket,
    ) {
        // Build the deferred resources on first use (prompt 17 S4) and
        // propagate the current instance buffer and material table to every
        // pass that draws geometry.
        self.ensure_three_d();
        {
            let bg = self
                .instance_buf
                .as_ref()
                .expect("the instance buffer exists for a 3-D frame")
                .bind_group
                .clone();
            if let Some(p) = &mut self.cel_pass {
                p.set_instance_buffer(bg.clone());
            }
            if let Some(p) = &mut self.outline_pass {
                p.set_instance_buffer(bg.clone());
            }
            if let Some(p) = &mut self.flat_pass {
                p.set_instance_buffer(bg);
            }
        }
        {
            let registry = self
                .material_registry
                .as_ref()
                .expect("the material registry exists for a 3-D frame");
            let material_table = registry.bind_group_table();
            self.world_pass
                .as_mut()
                .expect("the world pass exists for a 3-D frame")
                .set_material_table(&material_table, registry);
            self.prepass
                .as_mut()
                .expect("the prepass exists for a 3-D frame")
                .set_material_table(&material_table, registry);
            if let Some(p) = &mut self.cel_pass {
                p.set_material_table(&material_table);
            }
            if let Some(p) = &mut self.outline_pass {
                p.set_material_table(&material_table);
            }
            if let Some(p) = &mut self.flat_pass {
                p.set_material_table(&material_table);
            }
        }

        let dummy_view = self
            .render_target
            .color_texture()
            .expect("the 3-D path has an allocated colour target")
            .create_view(&wgpu::TextureViewDescriptor::default());

        // -- 1. Depth-Normal Prepass (required by SSAO) ------------------------
        {
            let v = self.camera_system.view_matrix();
            let p = self.camera_system.proj_matrix();
            let prepass = self
                .prepass
                .as_mut()
                .expect("the prepass exists for a 3-D frame");
            prepass.update_camera(&self.context.queue, v, p, self.camera_system.camera.eye);
            prepass.prepare(&self.context.device, &self.context.queue, &packet);
            prepass.execute(
                &self.context.device,
                &self.context.queue,
                encoder,
                &dummy_view,
                None,
                Some(
                    self.render_target
                        .depth_view()
                        .expect("the 3-D path has a depth attachment"),
                ), // share main depth buffer
                &packet,
            );
        }

        // -- 2. SSAO passes (only when enabled) --------------------------------
        if self.ssao_enabled {
            let p = self.camera_system.proj_matrix();
            let (ssao_w, ssao_h) = {
                let ssao_pass = self
                    .ssao_pass
                    .as_ref()
                    .expect("the SSAO pass exists for a 3-D frame");
                (ssao_pass.ssao_texture.width, ssao_pass.ssao_texture.height)
            };
            let ssao_resources = self
                .ssao_resources
                .as_ref()
                .expect("the SSAO resources exist for a 3-D frame");
            ssao_resources.update_params(&self.context.queue, ssao_w, ssao_h, p, p.inverse());

            {
                let ssao_pass = self
                    .ssao_pass
                    .as_ref()
                    .expect("the SSAO pass exists for a 3-D frame");
                let ssao_blur_pass = self
                    .ssao_blur_pass
                    .as_ref()
                    .expect("the SSAO blur pass exists for a 3-D frame");
                let prepass = self
                    .prepass
                    .as_ref()
                    .expect("the prepass exists for a 3-D frame");
                ssao_pass.run(
                    &self.context.device,
                    encoder,
                    ssao_resources,
                    &prepass.normal_depth,
                );
                ssao_blur_pass.run(
                    &self.context.device,
                    encoder,
                    &ssao_pass.ssao_texture,
                    &prepass.normal_depth,
                );
            }

            let ssao_view = Arc::new(
                self.ssao_blur_pass
                    .as_ref()
                    .expect("the SSAO blur pass exists for a 3-D frame")
                    .blurred
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default()),
            );
            let ssao_sampler = Arc::new(self.context.device.create_sampler(
                &wgpu::SamplerDescriptor {
                    label: Some("SSAO Result Sampler"),
                    mag_filter: wgpu::FilterMode::Nearest,
                    min_filter: wgpu::FilterMode::Nearest,
                    address_mode_u: wgpu::AddressMode::ClampToEdge,
                    address_mode_v: wgpu::AddressMode::ClampToEdge,
                    ..Default::default()
                },
            ));
            self.world_pass
                .as_mut()
                .expect("the world pass exists for a 3-D frame")
                .update_ssao(&self.context.device, ssao_view, ssao_sampler);
        }

        // -- 3. Phase 11: GPU cull compute dispatch (if enabled) --------------
        #[cfg(feature = "gpu-driven")]
        {
            if self.gpu_culling_enabled {
                if let Some(cp) = &self.cull_pass {
                    cp.dispatch(encoder);
                    cp.copy_counters_to_staging(encoder);
                }
            }
        }

        // -- 4. World Pass (Opaque + Blended) ----------------------------------
        {
            let world_pass = self
                .world_pass
                .as_mut()
                .expect("the world pass exists for a 3-D frame");
            world_pass.prepare(&self.context.device, &self.context.queue, &packet);
            world_pass.execute(
                &self.context.device,
                &self.context.queue,
                encoder,
                &dummy_view,
                None,
                Some(
                    self.render_target
                        .depth_view()
                        .expect("the 3-D path has a depth attachment"),
                ),
                &packet,
            );
        }

        let world_pass = self
            .world_pass
            .as_ref()
            .expect("the world pass exists for a 3-D frame");
        let (scene_view, scene_rt) = if let Some(m_view) = &world_pass.hdr_texture.multisampled_view
        {
            (m_view, Some(&world_pass.hdr_texture.view))
        } else {
            (&world_pass.hdr_texture.view, None)
        };
        if let Some(ps) = &self.particle_system {
            ps.run_compute(encoder);

            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Particle Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_view,
                    resolve_target: scene_rt,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: self
                        .render_target
                        .depth_view()
                        .expect("the 3-D path has a depth attachment"),
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            ps.run_render(&mut rpass, &self.camera_system.gpu.bind_group);
        }

        // -- 5. Render Style Passes ------------------------------------------

        match &self.render_style {
            RenderStyle::CelShaded {
                toon_levels,
                outline_width,
            } => {
                let toon_levels = *toon_levels;
                let outline_width = *outline_width;
                packet.insert(crate::passes::CelFrameData {
                    light: self.current_dir_light,
                    toon_levels,
                    outline_width,
                });
                if outline_width > 0.0 {
                    packet.insert(crate::passes::OutlineFrameData {
                        light: self.current_dir_light,
                        toon_levels,
                        outline_width,
                        color: [0.0, 0.0, 0.0, 1.0],
                    });
                }
                if let Some(p) = &mut self.cel_pass {
                    p.prepare(&self.context.device, &self.context.queue, &packet);
                    p.execute(
                        &self.context.device,
                        &self.context.queue,
                        encoder,
                        scene_view,
                        scene_rt,
                        Some(
                            self.render_target
                                .depth_view()
                                .expect("the 3-D path has a depth attachment"),
                        ),
                        &packet,
                    );
                }
                if outline_width > 0.0 {
                    if let Some(p) = &mut self.outline_pass {
                        p.prepare(&self.context.device, &self.context.queue, &packet);
                        p.execute(
                            &self.context.device,
                            &self.context.queue,
                            encoder,
                            scene_view,
                            scene_rt,
                            Some(
                                self.render_target
                                    .depth_view()
                                    .expect("the 3-D path has a depth attachment"),
                            ),
                            &packet,
                        );
                    }
                }
            }
            RenderStyle::FlatShaded => {
                packet.insert(crate::passes::FlatFrameData {
                    light: self.current_dir_light,
                });
                if let Some(p) = &mut self.flat_pass {
                    p.prepare(&self.context.device, &self.context.queue, &packet);
                    p.execute(
                        &self.context.device,
                        &self.context.queue,
                        encoder,
                        scene_view,
                        scene_rt,
                        Some(
                            self.render_target
                                .depth_view()
                                .expect("the 3-D path has a depth attachment"),
                        ),
                        &packet,
                    );
                }
            }
            RenderStyle::Pbr => {}
        }

        // -- 6. Gizmo Pass -----------------------------------------------------
        {
            let gizmo_system = self
                .gizmo_system
                .as_mut()
                .expect("the gizmo system exists for a 3-D frame");
            for line in self.debug_lines.drain(..) {
                gizmo_system.draw_line(line);
            }

            gizmo_system.execute(
                &self.context.device,
                encoder,
                scene_view,
                scene_rt,
                self.render_target
                    .depth_view()
                    .expect("the 3-D path has a depth attachment"),
                &self.camera_system.gpu.bind_group,
            );
        }

        // -- 6a. Technical 2D Pass (Walls, etc.) -------------------------------
        // The 2D overlay is a screen-space pass: it must receive an independent
        // orthographic projection (origin centred, 1 world-unit = 1 pixel, y up),
        // identical to the one `set_mode_2d` produces in Pure2D.  Feeding the 3D
        // perspective view-proj here produces a wrong `world_pixel_size` in
        // shape_2d.wgsl (world_pixel_size = 2 / |view_proj[0][0]| * res.x, only
        // valid for ortho) which breaks the anti-aliasing width.
        // TODO(overlay-camera): support dedicated 2D pan/zoom on the overlay by
        // pre-multiplying a 2D camera transform; for now the projection is fixed.
        self.renderer_2d.update_camera(
            &self.context.queue,
            self.overlay_2d_view_proj(),
            glam::Vec2::new(self.width as f32, self.height as f32),
        );

        // Sync components from the world if we are in a mode that supports it
        // (This is a bridge for newer Path2d components)
        // Note: For now we only sync if we have a source of truth for the world.
        // In the full game loop, this happens during sync_world, but we can do it here too
        // if we want to support immediate-mode style draw_2d_path.

        self.renderer_2d
            .prepare_shapes(&self.context.queue, &self.shape_batcher);

        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Technical 2D Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_view,
                    resolve_target: scene_rt,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: self
                        .render_target
                        .depth_view()
                        .expect("the 3-D path has a depth attachment"),
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            self.renderer_2d
                .render_shapes(&mut rpass, &self.shape_batcher);
        }

        // -- 6b. UI Pass (Hardware MSAA) ---------------------------------------
        // By rendering UI to the MSAA target before resolve, we get perfect edges.
        #[cfg(feature = "gui")]
        {
            self.ui_pass
                .prepare(&self.context.device, &self.context.queue, &packet);
            self.ui_pass.execute(
                &self.context.device,
                &self.context.queue,
                encoder,
                scene_view,
                scene_rt,
                None, // UI doesn't need depth resolve
                &packet,
            );
        }

        // -- 6c. Antialiasing Pass (between gizmos and tone-mapping) -----------

        {
            let aa_pass = self
                .aa_pass
                .as_mut()
                .expect("the antialiasing pass exists for a 3-D frame");
            aa_pass.update_params(&self.context.queue, self.width, self.height);
            aa_pass.run_aa(&self.context.device, encoder, &world_pass.hdr_texture);
        }

        // -- 7. Post-Process (Tone Mapping) ------------------------------------
        // Route through AA output when a mode is active; fall back to raw HDR.
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        use crate::passes::AntialiasingMode;
        let aa_mode = self
            .aa_pass
            .as_ref()
            .expect("the antialiasing pass exists for a 3-D frame")
            .mode;
        match aa_mode {
            AntialiasingMode::None => {
                self.post_process_pass
                    .as_mut()
                    .expect("the post-process pass exists for a 3-D frame")
                    .render(
                        &self.context.device,
                        encoder,
                        &world_pass.hdr_texture,
                        target_view,
                        &self.camera_system.gpu.bind_group,
                    );
            }
            _ => {
                // aa_pass.output() borrows self.aa_pass and the world pass's HDR
                // texture. We pass the views by raw ptr to avoid conflicting
                // borrows with the encoder.  This is sound because the textures
                // outlive the render pass scope and are never moved during the
                // blit.
                let aa_pass = self
                    .aa_pass
                    .as_ref()
                    .expect("the antialiasing pass exists for a 3-D frame");
                let aa_view = aa_pass.output(&world_pass.hdr_texture) as *const _;
                let aa_sampler = aa_pass.output_sampler(&world_pass.hdr_texture) as *const _;
                // SAFETY: views & samplers are GPU-side descriptors stored in
                // self.aa_pass / self.world_pass which cannot be deallocated
                // while self is alive.
                let aa_view = unsafe { &*aa_view };
                let aa_sampler = unsafe { &*aa_sampler };
                self.post_process_pass
                    .as_mut()
                    .expect("the post-process pass exists for a 3-D frame")
                    .render_with_view(
                        &self.context.device,
                        encoder,
                        aa_view,
                        aa_sampler,
                        &world_pass.hdr_texture,
                        target_view,
                        &self.camera_system.gpu.bind_group,
                    );
            }
        }

        // -- 9. Extra Passes ---------------------------------------------------
        for pass in &mut self.extra_passes {
            pass.prepare(&self.context.device, &self.context.queue, &packet);
            pass.execute(
                &self.context.device,
                &self.context.queue,
                encoder,
                target_view,
                None,
                None,
                &packet,
            );
        }

        self.merge_gpu_frame_stats();
        self.gpu_timings.end_frame(encoder);
        self.reclaim_frame_packet(packet);
    }

    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn register_texture_linear(
        &mut self,
        w: u32,
        h: u32,
        pixels: &[u8],
    ) -> crate::resources::TextureHandle {
        self.ensure_material_registry();
        let device = self.context.device.clone();
        let queue = self.context.queue.clone();
        let registry = self
            .material_registry
            .as_mut()
            .expect("the material registry was just created");
        let handle = registry.register_texture_rgba8(&device, &queue, w, h, pixels);
        if let Some(world_pass) = self.world_pass.as_mut() {
            world_pass.set_material_table(&registry.bind_group_table(), registry);
        }
        handle
    }

    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn register_texture(
        &mut self,
        w: u32,
        h: u32,
        pixels: &[u8],
    ) -> crate::resources::TextureHandle {
        self.ensure_material_registry();
        let device = self.context.device.clone();
        let queue = self.context.queue.clone();
        let registry = self
            .material_registry
            .as_mut()
            .expect("the material registry was just created");
        let handle = registry.register_texture_rgba8(&device, &queue, w, h, pixels);
        if let Some(world_pass) = self.world_pass.as_mut() {
            world_pass.set_material_table(&registry.bind_group_table(), registry);
        }
        handle
    }

    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn create_material(
        &mut self,
        desc: &ferrous_core::scene::MaterialDescriptor,
    ) -> ferrous_core::scene::MaterialHandle {
        self.ensure_material_registry();
        let device = self.context.device.clone();
        let queue = self.context.queue.clone();
        let registry = self
            .material_registry
            .as_mut()
            .expect("the material registry was just created");
        let handle = registry.create(&device, &queue, desc);
        if let Some(world_pass) = self.world_pass.as_mut() {
            world_pass.set_material_table(&registry.bind_group_table(), registry);
        }
        handle
    }

    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn update_material_params(
        &mut self,
        handle: ferrous_core::scene::MaterialHandle,
        desc: &ferrous_core::scene::MaterialDescriptor,
    ) {
        if let Some(registry) = self.material_registry.as_mut() {
            registry.update_params(&self.context.queue, handle, desc);
        }
        self.mark_dirty();
    }

    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn register_mesh(&mut self, key: &str, mesh: crate::geometry::Mesh) {
        // Unconditional " routes to procedural_mesh_cache (always available).
        crate::renderer_api::register_mesh(&mut self.world_builder, key, mesh);
        self.mark_dirty();
    }

    /// Returns the empty GUI batch reclaimed from the previous frame.
    ///
    /// The runner owns the batch and passes it back to
    /// [`Self::render_to_view`] every frame; [`FrameBuilder::reclaim`] clears
    /// it at the end of the frame, so the next frame starts with warm quad and
    /// text capacities instead of allocating a fresh `GuiBatch`.
    #[cfg(feature = "gui")]
    pub fn take_recycled_ui_batch(&mut self) -> Option<UiBatch> {
        self.frame_builder.take_ui_batch()
    }

    pub fn set_clear_color(&mut self, color: wgpu::Color) {
        self.clear_color = color;
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        if let Some(world_pass) = self.world_pass.as_mut() {
            world_pass.clear_color = color;
        }
        #[cfg(feature = "gui")]
        if self.mode == RendererMode::Flat2D {
            self.ui_pass.set_clear_color(Some(color));
        }
        self.mark_dirty();
    }

    /// Sets the space the Pure2D path blends and interpolates colour in.
    ///
    /// `Linear` keeps the historical behaviour. `Srgb` blends in display-
    /// referred sRGB, matching After Effects' default, Figma and browsers
    /// (D-0065).  The renderer needs an `Rgba16Float` root for `Srgb`; an
    /// adapter that cannot blend it falls back to `Linear` and logs once.
    ///
    /// The choice is per frame and free to change: it is a camera-uniform
    /// value, not a pipeline variant.
    pub fn set_blend_space_2d(&mut self, space: BlendSpace2d) {
        let space = if self.pure2d_rooted {
            space
        } else {
            BlendSpace2d::Linear
        };
        if space != self.blend_space_2d {
            self.blend_space_2d = space;
            self.renderer_2d_pure.set_blend_space(space);
            self.mark_dirty();
        }
    }

    /// The space the Pure2D path blends in (see [`Self::set_blend_space_2d`]).
    #[must_use]
    pub fn blend_space_2d(&self) -> BlendSpace2d {
        self.blend_space_2d
    }

    /// The format the Pure2D draw pipelines target: `Rgba16Float` when the
    /// root is available, the output format otherwise.
    #[must_use]
    pub fn pure2d_target_format(&self) -> wgpu::TextureFormat {
        self.pure2d_format
    }

    /// Declares whether the caller can hand a non-sRGB view of the target to
    /// the Pure2D pass.
    ///
    /// The cheaper sRGB path draws sRGB-encoded values straight into a
    /// non-sRGB view of the swapchain (or the headless target), exactly like
    /// the root path but without the 16 MB texture and the present pass.  The
    /// caller must create textures whose `view_formats` include
    /// `non_srgb(format)`; the harness and the engine runner do.  Default
    /// `false`, which keeps the root as the fallback.
    pub fn set_pure2d_encoded_view_supported(&mut self, supported: bool) {
        self.pure2d_encoded_view = supported;
        self.mark_dirty();
    }

    /// Whether the encoded-view path has been declared supported.
    #[must_use]
    pub fn pure2d_encoded_view_supported(&self) -> bool {
        self.pure2d_encoded_view
    }

    /// Whether an sRGB root is currently allocated (test/diagnostic hook).
    #[must_use]
    pub fn pure2d_root_allocated(&self) -> bool {
        self.two_d_root.is_some()
    }

    /// The format the current Pure2D frame draws into.
    #[must_use]
    pub fn pure2d_active_format(&self) -> wgpu::TextureFormat {
        self.pure2d_active_format
    }

    /// Configure global atmosphere settings (fog and exposure).
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn set_exposure(&mut self, exposure: f32) {
        crate::renderer_api::set_exposure(&mut self.camera_system, &self.context.queue, exposure);
        self.mark_dirty();
    }

    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn set_fog(&mut self, color: [f32; 3], density: f32) {
        crate::renderer_api::set_fog(&mut self.camera_system, &self.context.queue, color, density);
        self.mark_dirty();
    }

    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn set_ssao_params(&mut self, radius: f32, bias: f32, intensity: f32, power: f32) {
        self.ssao_params = [radius, bias, intensity, power];
        if let Some(ssao_resources) = self.ssao_resources.as_mut() {
            ssao_resources.radius = radius;
            ssao_resources.bias = bias;
            ssao_resources.intensity = intensity;
            ssao_resources.power = power;

            // Sync to GPU immediately so the next frame uses new params
            let proj = self.camera_system.proj_matrix();
            ssao_resources.update_params(
                &self.context.queue,
                self.width,
                self.height,
                proj,
                proj.inverse(),
            );
        }
        self.mark_dirty();
    }

    pub fn set_font_atlas(&mut self, view: &wgpu::TextureView, sampler: &wgpu::Sampler) {
        #[cfg(not(feature = "gui"))]
        let _ = (view, sampler);
        #[cfg(feature = "gui")]
        crate::renderer_api::set_font_atlas(&mut self.ui_pass, view, sampler);
        self.mark_dirty();
    }

    /// Supplies the scene colour view the GUI backdrop blur reads.
    ///
    /// `ferrous_ui_render` does not depend on this crate: pass a
    /// `SceneTarget2d::view()` (or any sampled colour view of the same size)
    /// that already holds the current scene. The GUI pass blurs it at quarter
    /// resolution for the quads marked with `BACKDROP_BLUR_BIT`.
    pub fn set_gui_backdrop_source(&mut self, view: &wgpu::TextureView, width: u32, height: u32) {
        #[cfg(not(feature = "gui"))]
        let _ = (view, width, height);
        #[cfg(feature = "gui")]
        self.ui_pass.set_backdrop_source(view, width, height);
        self.mark_dirty();
    }

    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    pub fn set_directional_light(&mut self, direction: [f32; 3], color: [f32; 3], intensity: f32) {
        if let Some(world_pass) = self.world_pass.as_mut() {
            crate::renderer_api::set_directional_light(
                world_pass,
                &self.context.queue,
                &mut self.current_dir_light,
                direction,
                color,
                intensity,
            );
        } else {
            // Keep the value for `ensure_three_d`, which uploads it to the
            // world pass when the pass is finally built.
            self.current_dir_light = crate::resources::DirectionalLightUniform {
                direction,
                color,
                intensity,
                ..Default::default()
            };
        }
        self.mark_dirty();
    }

    pub fn add_pass<P: crate::graph::RenderPass + 'static>(&mut self, pass: P) {
        self.extra_passes.push(Box::new(pass));
        self.mark_dirty();
    }

    pub fn camera_mut(&mut self) -> &mut Camera {
        self.mark_dirty();
        &mut self.camera_system.camera
    }

    /// Push a technical 2D shape for rendering this frame.
    ///
    /// The shape uses the current [`BlendMode2d`] (see
    /// [`Self::set_blend_mode_2d`]); the default is `Normal`.
    pub fn draw_2d_shape(&mut self, instance: ferrous_2d::render::types::ShapeInstance) {
        if self.frame_uses_layers {
            self.record_frame_cmd(FrameCmd2d::Shape {
                instance,
                blend: self.current_blend_2d,
            });
            return;
        }
        self.shape_batcher.push_shape(instance);
        self.shape_blend_2d.push(self.current_blend_2d);
    }

    /// Records one command in the innermost open layer, or in the root stream.
    fn record_frame_cmd(&mut self, cmd: FrameCmd2d) {
        match self.layer_stack_2d.last().copied() {
            Some(layer) => self.layers_2d[layer as usize].cmds.push(cmd),
            None => self.frame_cmds_2d.push(cmd),
        }
    }

    /// Select the blend mode applied to every subsequent 2D draw call in this
    /// frame, until changed.
    ///
    /// The state is reset to [`BlendMode2d::Normal`] by [`Self::clear_2d`], so
    /// callers that draw once per frame do not need to reset it themselves.
    /// Setting the mode between two draws of the same kind splits their
    /// coalesced run (one extra draw call) but never reorders them.
    pub fn set_blend_mode_2d(&mut self, mode: BlendMode2d) {
        self.current_blend_2d = mode;
    }

    /// The blend mode that applies to the next 2D draw call.
    pub fn blend_mode_2d(&self) -> BlendMode2d {
        self.current_blend_2d
    }

    /// Push a slice of technical 2D shapes for rendering this frame.
    ///
    /// Equivalent to calling [`Self::draw_2d_shape`] once per element, but
    /// appends with a single `extend_from_slice` instead of N method calls and
    /// N capacity checks. Order and therefore painter order are identical, and
    /// the Pure2D H3 coalescing pass sees the same flat `ShapeBatcher` it
    /// already consumes, so the resulting draw calls/pixels are unchanged.
    ///
    /// This is the fast path for consumers that approximate a filled polygon
    /// with many instances (e.g. a triangle fan or a scan-line fill).
    pub fn draw_2d_shapes(&mut self, shapes: &[ferrous_2d::render::types::ShapeInstance]) {
        if self.frame_uses_layers {
            for instance in shapes {
                self.record_frame_cmd(FrameCmd2d::Shape {
                    instance: *instance,
                    blend: self.current_blend_2d,
                });
            }
            return;
        }
        self.shape_batcher.instances.extend_from_slice(shapes);
        let end = self.shape_blend_2d.len() + shapes.len();
        self.shape_blend_2d.resize(end, self.current_blend_2d);
    }

    /// Push a technical 2D path for rendering this frame.
    /// Dibuja un sprite texturizdo en Pure2D mode.
    ///
    /// `texture_id` debe obtenerse de `register_sprite_texture()`.
    /// El sprite se dibujar centrado en la posicin del transform.
    ///
    /// # Ejemplo
    /// ```rust,ignore
    /// let tex_id = renderer.register_sprite_texture(64, 64, &rgba_data);
    /// renderer.draw_sprite_2d(tex_id, ferrous_2d::render::SpriteInstance { ... });
    /// ```
    pub fn draw_sprite_2d(
        &mut self,
        texture_id: u32,
        instance: ferrous_2d::render::SpriteInstance,
    ) {
        if self.frame_uses_layers {
            self.record_frame_cmd(FrameCmd2d::Sprite {
                texture_id,
                instance,
                blend: self.current_blend_2d,
            });
            return;
        }
        self.sprite_batcher_2d
            .push_sprite_blend(texture_id, instance, self.current_blend_2d);
    }

    /// Pushes a generic textured triangle mesh for this frame.
    ///
    /// `vertices` are in the mesh's local space and `transform` maps them to
    /// world space (`Mat4`; `.z` of the translation is the painter-order
    /// depth, exactly like a sprite's transform).  `indices` is a `u32` index
    /// list, used as a `TriangleList`.  The mesh samples `texture_id`, which
    /// must come from the same registry as sprites (`register_texture_2d`,
    /// `register_sprite_texture*`), and therefore supports in-place texture
    /// updates, mipmaps, premultiplied texels, layers, masks and blend modes.
    ///
    /// Several meshes that share a texture and blend mode and are adjacent in
    /// painter order are uploaded and drawn as one indexed draw call.  The
    /// vertex and index buffers are reused across frames and only grow.
    ///
    /// Returns `false` (drawing nothing) for an empty mesh, an index count
    /// that is not a multiple of three, or an out-of-range index.  Degenerate
    /// triangles are accepted and rasterise nothing; nothing panics.
    pub fn draw_textured_mesh_2d(
        &mut self,
        texture_id: u32,
        vertices: &[MeshVertex2d],
        indices: &[u32],
        transform: ferrous_core::glam::Mat4,
        blend: BlendMode2d,
    ) -> bool {
        let premultiplied = self.premultiplied_textures.contains(&texture_id);
        if !self.mesh_batcher_2d.push(
            texture_id,
            vertices,
            indices,
            transform,
            blend,
            premultiplied,
        ) {
            return false;
        }
        if self.frame_uses_layers {
            if let Some(draw) = self.mesh_batcher_2d.draws.pop() {
                self.record_frame_cmd(FrameCmd2d::Mesh {
                    texture_id: draw.texture_id,
                    depth: draw.depth,
                    blend: draw.blend,
                    first_vertex: draw.first_vertex,
                    vertex_count: draw.vertex_count,
                    first_index: draw.first_index,
                    index_count: draw.index_count,
                });
            }
        }
        true
    }

    /// Dibuja un path 2D (lineas, poligonos) para este frame.
    pub fn draw_2d_path(&mut self, path: &ferrous_2d::components::Path2d) {
        let mut cursor = ferrous_core::glam::Vec2::ZERO;

        for cmd in &path.commands {
            match cmd {
                ferrous_2d::components::PathCommand::MoveTo(pos) => {
                    cursor = *pos;
                }
                ferrous_2d::components::PathCommand::LineTo(target) => {
                    let start = cursor;
                    let end = *target;
                    let delta = end - start;
                    let length = delta.length();

                    if length > 0.0001 {
                        let center = (start + end) * 0.5;
                        let rotation = delta.y.atan2(delta.x);

                        // For a capsule/line with round caps to hit the exact start/end points,
                        // the total geometry length must be length + width.
                        let stroke_width = path.stroke_width;
                        let geom_length = length + stroke_width;

                        let model = ferrous_core::glam::Mat4::from_scale_rotation_translation(
                            ferrous_core::glam::Vec3::new(geom_length, stroke_width, 1.0),
                            ferrous_core::glam::Quat::from_rotation_z(rotation),
                            ferrous_core::glam::Vec3::new(center.x, center.y, path.z_index),
                        );

                        self.shape_batcher
                            .push_shape(ferrous_2d::render::types::ShapeInstance {
                                transform_c0: model.x_axis.into(),
                                transform_c1: model.y_axis.into(),
                                transform_c2: model.z_axis.into(),
                                transform_c3: model.w_axis.into(),
                                color: path.stroke_color,
                                params: [
                                    stroke_width,
                                    stroke_width * 0.5, // Perfect round caps center at start/end
                                    2.0,                // Slightly smoother AA
                                    1.0,
                                ],
                                ext0: [0.0; 4],
                                ext1: 0.0,
                                gradient: 0,
                            });
                    }
                    cursor = end;
                }
            }
        }
    }

    /// Push a fully-assembled SceneData to the renderer for this frame.
    pub fn set_scene(&mut self, scene: &SceneData) {
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        {
            if let Some(cam) = &scene.camera {
                self.camera_system.camera.eye = cam.eye;
                self.camera_system.camera.target = cam.target;
                self.camera_system
                    .camera
                    .set_fov_degrees(cam.fov_y.to_degrees());
                self.camera_system
                    .camera
                    .set_near_far(cam.z_near, cam.z_far);
            }

            if let Some(light) = &scene.directional_light {
                self.set_directional_light(
                    light.direction.to_array(),
                    light.color.to_array(),
                    light.intensity,
                );
            }

            if !scene.instances.is_empty() {
                self.world_builder.scene_dirty = true;
            }
        }
        // A Flat2D build has no 3-D scene to sync; the parameter is accepted so
        // the API stays identical across feature sets.
        #[cfg(all(not(feature = "render-3d"), feature = "flat2d"))]
        let _ = scene;
        self.mark_dirty();
    }

    /// Forces the next frame to completely rebuild from the ECS world.
    pub fn mark_dirty(&mut self) {
        #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
        {
            self.world_builder.scene_dirty = true;
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DebugLine {
    pub start: ferrous_core::glam::Vec3,
    pub end: ferrous_core::glam::Vec3,
    pub color: [f32; 3],
}

impl Renderer {
    pub fn draw_line(
        &mut self,
        start: ferrous_core::glam::Vec3,
        end: ferrous_core::glam::Vec3,
        color: Color,
    ) {
        let [r, g, b, _] = color.to_array();
        self.debug_lines.push(DebugLine {
            start,
            end,
            color: [r, g, b],
        });
        self.mark_dirty();
    }

    pub fn viewport_size(&self) -> ferrous_core::glam::Vec2 {
        ferrous_core::glam::Vec2::new(
            self.render_target.width as f32,
            self.render_target.height as f32,
        )
    }

    /// Builds the screen-space view-projection used by the 2D overlay pass in
    /// Full3D.  It mirrors the ortho configured by `Camera::set_mode_2d(true,
    /// Some(height))` + `set_aspect(width/height)` in Pure2D, including the
    /// OpenGL'WGPU depth correction, so the overlay renders with the exact same
    /// pixel mapping as Pure2D (origin centred, 1 world-unit = 1 pixel, y up).
    ///
    /// This is kept independent from `camera_system` on purpose: in Full3D the
    /// camera holds a perspective projection which the 2D shader cannot use to
    /// derive `world_pixel_size`.
    #[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
    fn overlay_2d_view_proj(&self) -> ferrous_core::glam::Mat4 {
        use ferrous_core::glam::{Mat4, Vec3};

        let hw = self.width as f32 * 0.5;
        let hh = self.height as f32 * 0.5;

        // Same eye/target/up as `set_mode_2d(true, ...)`.
        let view = Mat4::look_at_rh(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
        let proj = Mat4::orthographic_rh(-hw, hw, -hh, hh, -100.0, 100.0);
        let corrected = crate::resources::camera::OPENGL_TO_WGPU_MATRIX * proj;
        corrected * view
    }

    /// Activa el modo de exportacin headless o video instanciando el readback buffer.
    pub fn enable_export_mode(&mut self) {
        self.readback_manager = Some(crate::resources::readback::ReadbackFrameManager::new(
            &self.context.device,
            self.width,
            self.height,
        ));
    }

    /// Registra una textura RGBA8 para uso en sprites 2D (Pure2D mode).
    ///
    /// Devuelve un `texture_id` (u32) que debe asignarse a `Sprite::texture_id`.
    ///
    /// El sampler usa `FilterMode::Nearest` por defecto para pixel-art perfecto.
    /// Para texturas de alta resolucin con suavizado, usa `register_sprite_texture_linear`.
    pub fn register_sprite_texture(&mut self, width: u32, height: u32, data: &[u8]) -> u32 {
        self.register_sprite_texture_inner(width, height, data, wgpu::FilterMode::Nearest, false)
    }

    /// Igual que `register_sprite_texture` pero con filtro bilineal (para sprites HD).
    pub fn register_sprite_texture_linear(&mut self, width: u32, height: u32, data: &[u8]) -> u32 {
        self.register_sprite_texture_inner(width, height, data, wgpu::FilterMode::Linear, false)
    }

    /// Registers an RGBA8 sprite texture whose texels are **premultiplied**.
    ///
    /// The texture format and public upload API are unchanged: `data` is
    /// straight RGBA8 bytes in sRGB encoding space, but each texel's RGB is
    /// already multiplied by its alpha (and then sRGB-encoded, so wgpu's sRGB
    /// decode recovers the premultiplied linear value). The sprite shader skips
    /// the straight-alpha premultiply for this texture, which removes the dark
    /// fringes bilinear filtering produces when straight-alpha texels are
    /// interpolated. Uses nearest filtering; see
    /// [`Self::register_sprite_texture_linear`] for the straight-alpha bilinear
    /// variant.
    pub fn register_sprite_texture_premultiplied(
        &mut self,
        width: u32,
        height: u32,
        data: &[u8],
    ) -> u32 {
        self.register_sprite_texture_inner(width, height, data, wgpu::FilterMode::Nearest, true)
    }

    /// Registers a production image texture with an optional CPU mip chain.
    ///
    /// `rgba8_srgb_straight` is straight-alpha sRGB RGBA8.  The upload converts
    /// it to premultiplied linear light and re-encodes it to premultiplied
    /// **sRGB-encoded** texels once (the shader skips the second premultiply).
    /// When `options.mipmaps` is set it builds a deterministic box-filtered mip
    /// chain and samples trilinearly; otherwise it builds level 0 only and
    /// samples with the requested filter.  Odd sizes are resampled with exact
    /// area weights (see [`ferrous_2d::render::build_mip_chain`]).
    ///
    /// The returned id is consumed by `draw_sprite_2d` and released with
    /// [`Self::free_sprite_texture`].  Use [`Self::texture_bytes_2d`] to read
    /// the resident total.
    ///
    /// # Errors
    ///
    /// Returns [`TextureError::ZeroSize`], [`TextureError::SizeMismatch`] or
    /// [`TextureError::TooLarge`] (above the device's
    /// `max_texture_dimension_2d`); it never panics on those inputs.
    pub fn register_texture_2d(
        &mut self,
        width: u32,
        height: u32,
        rgba8_srgb_straight: &[u8],
        options: ferrous_2d::render::TextureOptions2d,
    ) -> Result<u32, ferrous_2d::render::TextureError> {
        use ferrous_2d::render::{TextureError, TextureFilter2d};

        if width == 0 || height == 0 {
            return Err(TextureError::ZeroSize);
        }
        let limit = self.context.device.limits().max_texture_dimension_2d;
        if width > limit || height > limit {
            return Err(TextureError::TooLarge {
                width,
                height,
                limit,
            });
        }
        // `mipmaps: false` builds and uploads level 0 only: a 4K image must
        // not pay for a full chain that is discarded before the upload.
        let chain = if options.mipmaps {
            ferrous_2d::render::build_mip_chain(width, height, rgba8_srgb_straight)?
        } else {
            ferrous_2d::render::build_level_zero(width, height, rgba8_srgb_straight)?
        };
        let level_count = chain.len();
        let texture = self
            .context
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Sprite2D Texture (mipmapped)"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: u32::try_from(level_count).unwrap_or(1),
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
        for (index, level) in chain.levels.iter().take(level_count).enumerate() {
            self.context.queue.write_texture(
                wgpu::ImageCopyTexture {
                    texture: &texture,
                    mip_level: u32::try_from(index).unwrap_or(0),
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &level.rgba8_srgb_premultiplied,
                wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(level.width * 4),
                    rows_per_image: Some(level.height),
                },
                wgpu::Extent3d {
                    width: level.width,
                    height: level.height,
                    depth_or_array_layers: 1,
                },
            );
        }
        let filter = match options.filter {
            TextureFilter2d::Nearest => wgpu::FilterMode::Nearest,
            TextureFilter2d::Linear => wgpu::FilterMode::Linear,
        };
        // Trilinear needs a linear minification filter too; magnification
        // keeps the requested filter so pixel art stays crisp.
        let (min_filter, mipmap_filter) = if options.mipmaps {
            (wgpu::FilterMode::Linear, wgpu::FilterMode::Linear)
        } else {
            (filter, wgpu::FilterMode::Nearest)
        };
        let sampler = self
            .context
            .device
            .create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Sprite2D Sampler (mipmapped)"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter,
                mipmap_filter,
                ..Default::default()
            });
        let bytes = if options.mipmaps {
            chain.bytes()
        } else {
            u64::from(width) * u64::from(height) * 4
        };
        let id = self.store_sprite_texture(texture, sampler, true, width, height, bytes);
        ferrous_core::memory::register_gpu(
            format!("2d:texture {id}"),
            bytes,
            ferrous_core::memory::Subsystem::Assets,
        );
        Ok(id)
    }

    /// Registers a four-curve table for [`Effect2d::Curves`].
    ///
    /// Each [`Curve2d`] is validated when it is built; the renderer samples it
    /// to 256 entries per channel and uploads one `Rgba16Float` texture
    /// (`r` = master, `g` = red, `b` = green, `a` = blue).  The returned id is
    /// stable for the renderer's lifetime.  [`CurveLutId2d::IDENTITY`] needs no
    /// registration.
    pub fn register_curve_lut_2d(
        &mut self,
        master: &Curve2d,
        red: &Curve2d,
        green: &Curve2d,
        blue: &Curve2d,
    ) -> CurveLutId2d {
        let samples = [
            master.sample_256(),
            red.sample_256(),
            green.sample_256(),
            blue.sample_256(),
        ];
        let device = self.context.device.clone();
        let queue = self.context.queue.clone();
        if self.finishing_gpu.is_none() {
            self.finishing_gpu = Some(FinishingGpu::new(&device, &queue));
        }
        if let Some(finishing) = self.finishing_gpu.as_mut() {
            finishing.register_curve(&device, &queue, &samples)
        } else {
            CurveLutId2d::IDENTITY
        }
    }

    /// Registers a validated 3-D LUT for [`Effect2d::Lut`].
    ///
    /// The data is uploaded verbatim as a `size`-cubed `Rgba16Float` 3-D
    /// texture in `.cube` order (red fastest); the shader uses tetrahedral
    /// interpolation.  [`LutId2d::IDENTITY`] needs no registration.
    ///
    /// For a `.cube` file, parse it with `ferrous_assets::Lut3d` (enabled by the
    /// `assets` feature) and convert its fields into a [`Lut3dData2d`].
    pub fn register_lut_3d_2d(&mut self, lut: &Lut3dData2d) -> LutId2d {
        let device = self.context.device.clone();
        let queue = self.context.queue.clone();
        if self.finishing_gpu.is_none() {
            self.finishing_gpu = Some(FinishingGpu::new(&device, &queue));
        }
        if let Some(finishing) = self.finishing_gpu.as_mut() {
            finishing.register_lut(&device, &queue, lut)
        } else {
            LutId2d::IDENTITY
        }
    }

    /// Registers a `.cube` LUT parsed by `ferrous_assets::Lut3d`.
    ///
    /// Available with the `assets` feature.  Re-validates the parts into a
    /// [`Lut3dData2d`] so the GPU path has one source of truth for the size and
    /// domain checks.
    ///
    /// # Errors
    ///
    /// Returns [`ferrous_2d::render::LutDataError`] if the parsed LUT is not
    /// uploadable (size, entry count, finite values or domain).
    #[cfg(feature = "assets")]
    pub fn register_lut_3d_cube_2d(
        &mut self,
        lut: &ferrous_assets::Lut3d,
    ) -> Result<LutId2d, ferrous_2d::render::LutDataError> {
        let data = Lut3dData2d::new(
            lut.size(),
            lut.data().to_vec(),
            lut.domain_min(),
            lut.domain_max(),
        )?;
        Ok(self.register_lut_3d_2d(&data))
    }

    /// Opens a temporal-accumulation sequence for the Pure2D path.
    ///
    /// The sequence renders several sub-frames into the normal output target,
    /// then [`Self::accumulate_frame_2d`] adds each one to an `Rgba16Float`
    /// linear accumulator.  [`Self::resolve_accumulation_2d`] writes the
    /// weighted average back into the output target, so a normal readback sees
    /// the result.
    ///
    /// # Errors
    ///
    /// [`ferrous_2d::render::AccumulationError::Unsupported`] outside
    /// [`RendererMode::Pure2D`] and
    /// [`ferrous_2d::render::AccumulationError::TooLarge`] when the target is
    /// above the device limit.
    pub fn begin_accumulation_2d(&mut self) -> Result<(), ferrous_2d::render::AccumulationError> {
        use ferrous_2d::render::{Accumulation2d, AccumulationError};
        if self.mode != RendererMode::Pure2D {
            return Err(AccumulationError::Unsupported {
                reason: "the accumulation API is part of the Pure2D path",
            });
        }
        let size = (self.width, self.height);
        let recreate = self
            .accumulation_2d
            .as_ref()
            .is_none_or(|accumulation| accumulation.size() != size);
        if recreate {
            self.accumulation_2d = Some(Accumulation2d::new(
                self.context.device.clone(),
                size.0,
                size.1,
            )?);
        }
        if let Some(accumulation) = self.accumulation_2d.as_mut() {
            accumulation.begin(&self.context.queue);
        }
        Ok(())
    }

    /// Adds the current output target as one weighted sub-frame.
    ///
    /// Call it after the sub-frame's draw (and after `render_to_texture_view`
    /// has been submitted, or from a harness that submits per frame).
    ///
    /// # Errors
    ///
    /// The same typed errors as [`ferrous_2d::render::Accumulation2d::accumulate`].
    pub fn accumulate_frame_2d(
        &mut self,
        weight: f32,
    ) -> Result<(), ferrous_2d::render::AccumulationError> {
        use ferrous_2d::render::AccumulationError;
        let Some(source) = self.render_target.color_view() else {
            return Err(AccumulationError::Unsupported {
                reason: "the internal render target is not allocated; render to it first",
            });
        };
        let Some(accumulation) = self.accumulation_2d.as_mut() else {
            return Err(AccumulationError::NotBegun);
        };
        let mut encoder =
            self.context
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("2D Accumulation Frame Encoder"),
                });
        accumulation.accumulate(&mut encoder, &self.context.queue, source, weight)?;
        self.context.queue.submit(Some(encoder.finish()));
        Ok(())
    }

    /// Adds an explicit sub-frame view (used by the headless harness).
    ///
    /// # Errors
    ///
    /// The same typed errors as [`ferrous_2d::render::Accumulation2d::accumulate`].
    pub(crate) fn accumulate_view_2d(
        &mut self,
        source: &wgpu::TextureView,
        weight: f32,
    ) -> Result<(), ferrous_2d::render::AccumulationError> {
        use ferrous_2d::render::AccumulationError;
        let Some(accumulation) = self.accumulation_2d.as_mut() else {
            return Err(AccumulationError::NotBegun);
        };
        let mut encoder =
            self.context
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("2D Accumulation Frame Encoder"),
                });
        accumulation.accumulate(&mut encoder, &self.context.queue, source, weight)?;
        self.context.queue.submit(Some(encoder.finish()));
        Ok(())
    }

    /// Resolves the accumulated weighted average into the normal output target.
    ///
    /// # Errors
    ///
    /// [`ferrous_2d::render::AccumulationError::NotBegun`] and
    /// [`ferrous_2d::render::AccumulationError::ZeroWeight`].
    pub fn resolve_accumulation_2d(&mut self) -> Result<(), ferrous_2d::render::AccumulationError> {
        use ferrous_2d::render::AccumulationError;
        let format = self.render_target.format();
        let Some(target) = self.render_target.color_view() else {
            return Err(AccumulationError::Unsupported {
                reason: "the internal render target is not allocated; render to it first",
            });
        };
        let Some(accumulation) = self.accumulation_2d.as_mut() else {
            return Err(AccumulationError::NotBegun);
        };
        let mut encoder =
            self.context
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("2D Accumulation Resolve Encoder"),
                });
        accumulation.resolve(&mut encoder, &self.context.queue, target, format)?;
        self.context.queue.submit(Some(encoder.finish()));
        Ok(())
    }

    /// Resolves into an explicit target view (used by the headless harness).
    ///
    /// # Errors
    ///
    /// [`ferrous_2d::render::AccumulationError::NotBegun`] and
    /// [`ferrous_2d::render::AccumulationError::ZeroWeight`].
    pub(crate) fn resolve_accumulation_to_2d(
        &mut self,
        target: &wgpu::TextureView,
        target_format: wgpu::TextureFormat,
    ) -> Result<(), ferrous_2d::render::AccumulationError> {
        use ferrous_2d::render::AccumulationError;
        let Some(accumulation) = self.accumulation_2d.as_mut() else {
            return Err(AccumulationError::NotBegun);
        };
        let mut encoder =
            self.context
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("2D Accumulation Resolve Encoder"),
                });
        accumulation.resolve(&mut encoder, &self.context.queue, target, target_format)?;
        self.context.queue.submit(Some(encoder.finish()));
        Ok(())
    }

    /// Whether an accumulation sequence is open.
    #[must_use]
    pub fn accumulation_active_2d(&self) -> bool {
        self.accumulation_2d
            .as_ref()
            .is_some_and(ferrous_2d::render::Accumulation2d::is_begun)
    }

    /// Total resident bytes of every registered 2D sprite texture.
    ///
    /// Mip levels are included.  Freeing a texture subtracts its bytes, so an
    /// application can show and enforce a memory budget.
    #[must_use]
    pub fn texture_bytes_2d(&self) -> u64 {
        self.sprite_texture_bytes.values().copied().sum()
    }

    fn register_sprite_texture_inner(
        &mut self,
        width: u32,
        height: u32,
        data: &[u8],
        filter: wgpu::FilterMode,
        premultiplied: bool,
    ) -> u32 {
        use wgpu::util::DeviceExt;

        let texture = self.context.device.create_texture_with_data(
            &self.context.queue,
            &wgpu::TextureDescriptor {
                label: Some("Sprite2D Texture"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            data,
        );

        let sampler = self
            .context
            .device
            .create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Sprite2D Sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                mipmap_filter: wgpu::FilterMode::Nearest,
                ..Default::default()
            });

        self.store_sprite_texture(
            texture,
            sampler,
            premultiplied,
            width,
            height,
            u64::from(width) * u64::from(height) * 4,
        )
    }

    /// Creates the bind group, allocates/recycles the id and records its bytes.
    fn store_sprite_texture(
        &mut self,
        texture: wgpu::Texture,
        sampler: wgpu::Sampler,
        premultiplied: bool,
        width: u32,
        height: u32,
        bytes: u64,
    ) -> u32 {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = std::sync::Arc::new(self.context.device.create_bind_group(
            &wgpu::BindGroupDescriptor {
                label: Some("Sprite2D Bind Group"),
                layout: self.renderer_2d_pure.sprite_texture_layout(),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            },
        ));
        let id = match self.freed_sprite_texture_ids.pop() {
            Some(recycled) => recycled,
            None => {
                let fresh = self.next_sprite_texture_id;
                self.next_sprite_texture_id += 1;
                fresh
            }
        };
        self.sprite_bind_groups.insert(id, bind_group);
        self.sprite_textures.insert(id, texture);
        self.sprite_texture_sizes.insert(id, (width, height));
        self.sprite_texture_bytes.insert(id, bytes);
        if premultiplied {
            self.premultiplied_textures.insert(id);
        } else {
            self.premultiplied_textures.remove(&id);
        }
        id
    }

    /// Libera una textura de sprite previamente registrada.
    ///
    /// Las entidades `Sprite` que referencien este `texture_id` dejarn de renderizarse.
    ///
    /// Adems de borrar el bind group, se elimina la entrada del
    /// `SpriteBatcher` (si la hubiera) y el id vuelve a una free-list que
    /// `register_sprite_texture*` reutiliza, evitando que ids y claves
    /// hurfanas crezcan indefinidamente al recargar planos.
    pub fn free_sprite_texture(&mut self, texture_id: u32) {
        let existed = self.sprite_bind_groups.remove(&texture_id).is_some();
        self.premultiplied_textures.remove(&texture_id);
        self.sprite_texture_bytes.remove(&texture_id);
        self.sprite_textures.remove(&texture_id);
        self.sprite_texture_sizes.remove(&texture_id);
        self.sprite_batcher_2d.remove_texture(texture_id);
        if existed {
            // The label is registered by `register_sprite_texture`; leaving it
            // behind made the inventory grow with every freed texture.
            ferrous_core::memory::unregister_gpu(
                &format!("2d:texture {texture_id}"),
                ferrous_core::memory::Subsystem::Assets,
            );
            if !self.freed_sprite_texture_ids.contains(&texture_id) {
                self.freed_sprite_texture_ids.push(texture_id);
            }
        }
    }

    /// Rewrites a registered sprite texture in place.
    ///
    /// `data` must use the same encoding as the registration call: straight
    /// RGBA8 sRGB for [`Self::register_sprite_texture`] and
    /// [`Self::register_sprite_texture_linear`], premultiplied bytes for
    /// [`Self::register_sprite_texture_premultiplied`]. The dimensions must
    /// equal the registered size; a resized frame is freed and registered
    /// again by the caller instead.
    ///
    /// This is the steady-state path for an offscreen preview that produces a
    /// new frame at the same size: no texture, sampler or bind group is
    /// recreated, so only the texel upload changes.
    ///
    /// # Errors
    ///
    /// [`TextureUpdateError::ZeroSize`] for a zero dimension,
    /// [`TextureUpdateError::SizeMismatch`] when `data` is not
    /// `width * height * 4` bytes, [`TextureUpdateError::UnknownTexture`] for
    /// a stale id and [`TextureUpdateError::DimensionsMismatch`] when the
    /// registered size differs.
    pub fn update_sprite_texture(
        &mut self,
        texture_id: u32,
        width: u32,
        height: u32,
        data: &[u8],
    ) -> Result<(), TextureUpdateError> {
        if width == 0 || height == 0 {
            return Err(TextureUpdateError::ZeroSize);
        }
        let expected =
            usize::try_from(u64::from(width) * u64::from(height) * 4).unwrap_or(usize::MAX);
        if data.len() != expected {
            return Err(TextureUpdateError::SizeMismatch {
                expected,
                actual: data.len(),
            });
        }
        let Some(&registered) = self.sprite_texture_sizes.get(&texture_id) else {
            return Err(TextureUpdateError::UnknownTexture { id: texture_id });
        };
        if registered != (width, height) {
            return Err(TextureUpdateError::DimensionsMismatch {
                expected: registered,
                actual: (width, height),
            });
        }
        let Some(texture) = self.sprite_textures.get(&texture_id) else {
            return Err(TextureUpdateError::UnknownTexture { id: texture_id });
        };
        self.context.queue.write_texture(
            wgpu::ImageCopyTexture {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        Ok(())
    }

    /// Bake a font MSDF atlas and register it for Pure2D text.
    ///
    /// The atlas is built once; every [`Self::draw_text_2d`] call with the
    /// returned [`FontId2d`] reuses it.  Free it with [`Self::free_font_2d`].
    /// An empty `charset` falls back to `ferrous_font::charset::latin_western`.
    ///
    /// Registering the same font bytes with the same character set twice returns
    /// the **same** id: the atlas is neither baked nor uploaded again.  When a
    /// cache is installed with [`Self::set_font_cache`] a miss is baked once per
    /// process lifetime of the cache file instead of once per run.
    pub fn register_font_2d<I>(&mut self, bytes: &[u8], charset: I) -> Result<FontId2d, FontError>
    where
        I: IntoIterator<Item = char>,
    {
        let mut char_list: Vec<char> = charset.into_iter().collect();
        if char_list.is_empty() {
            char_list = ferrous_font::charset::latin_western();
        }
        let key = ferrous_font::FontKey::of(bytes, &char_list);

        // Same bytes and characters already on the GPU: share that atlas.
        if let Some((handle, _)) = self.fonts_2d.iter().find(|(_, entry)| entry.key == key) {
            return Ok(FontId2d::from(handle));
        }

        let baked =
            ferrous_font::BakedAtlas::build_cached(self.font_cache.as_deref(), bytes, &char_list)?;
        self.register_baked_font_2d(baked)
    }

    /// Register an atlas the caller already baked.
    ///
    /// This is [`Self::register_font_2d`] without the bake: useful when a worker
    /// built the [`ferrous_font::BakedAtlas`] (through [`Self::font_cache`], for
    /// example) and the frame thread only uploads it. The atlas is keyed by
    /// [`ferrous_font::BakedAtlas::key`], so registering the same face again
    /// returns the existing id and does not upload a second texture.
    ///
    /// # Errors
    ///
    /// Returns [`FontError::Atlas`] when the atlas is unusable (no glyphs).
    pub fn register_baked_font_2d(
        &mut self,
        baked: ferrous_font::BakedAtlas,
    ) -> Result<FontId2d, FontError> {
        if let Some((handle, _)) = self
            .fonts_2d
            .iter()
            .find(|(_, entry)| entry.key == baked.key)
        {
            return Ok(FontId2d::from(handle));
        }
        let key = baked.key;
        // The pixels are consumed by the upload; only the GPU atlas is kept.
        let font = std::sync::Arc::new(ferrous_font::Font {
            atlas: baked.upload(&self.context.device, &self.context.queue),
            icons: None,
        });
        ferrous_core::memory::register_gpu(
            format!(
                "font:atlas {}px#{} texture",
                font.atlas.glyph_size,
                self.fonts_2d.len()
            ),
            font.atlas.gpu_bytes(),
            ferrous_core::memory::Subsystem::Fonts,
        );
        let handle = self.fonts_2d.insert(Font2dEntry {
            key,
            font,
            bind_group: std::sync::OnceLock::new(),
        });
        Ok(FontId2d::from(handle))
    }

    /// Installs the cache used by font registration.
    ///
    /// The engine passes the application's `AppConfig::font_cache`; registering
    /// the same font again then reads the stored atlas instead of baking it.
    pub fn set_font_cache(&mut self, cache: std::sync::Arc<ferrous_font::AtlasCache>) {
        self.font_cache = Some(cache);
    }

    /// The installed atlas cache, if any.
    #[must_use]
    pub fn font_cache(&self) -> Option<&ferrous_font::AtlasCache> {
        self.font_cache.as_deref()
    }

    /// The font behind a registered 2D font id.
    ///
    /// The returned handle shares the GPU atlas with the registration, so an
    /// application (or the engine itself) can bind it without another upload.
    #[must_use]
    pub fn font_2d(&self, font_id: FontId2d) -> Option<std::sync::Arc<ferrous_font::Font>> {
        self.fonts_2d
            .get(font_id.handle())
            .map(|entry| std::sync::Arc::clone(&entry.font))
    }

    /// Free a 2D font and recycle its handle.
    ///
    /// Pending glyphs of that font are dropped from the current frame's text
    /// batch; later draws with the stale handle are ignored with a warning.
    pub fn free_font_2d(&mut self, font_id: FontId2d) {
        if self.fonts_2d.remove(font_id.handle()).is_some() {
            self.text_batcher_2d.retain(|(f, _, _)| *f != font_id);
        }
    }

    /// Number of live 2D fonts.
    pub fn font_count_2d(&self) -> usize {
        self.fonts_2d.len()
    }

    /// Lay out and queue one line of Pure2D text for this frame.
    ///
    /// Each visible glyph becomes one [`TextInstance`] whose model matrix is
    /// `transform - quad placement`, so rotation, non-uniform scale and parent
    /// transforms compose exactly like shapes and sprites.  Depth is
    /// `transform`'s translation `z`, shared by every glyph of the call; glyphs
    /// keep submission order for equal `z`, so alternate fonts do not reorder.
    ///
    /// This is [`Self::draw_text_2d_styled`] with no tracking, natural line
    /// spacing and one line; an embedded `\n` is laid out as multiple lines by
    /// the styled entry point.
    ///
    /// Layout uses a reusable scratch buffer, so steady-state calls allocate
    /// nothing.
    pub fn draw_text_2d(
        &mut self,
        font_id: FontId2d,
        text: &str,
        transform: glam::Mat4,
        size_px: f32,
        align: TextAlign,
        color: [f32; 4],
    ) {
        self.draw_text_2d_styled(
            font_id,
            text,
            transform,
            TextStyle2d::new(size_px, align),
            color,
        );
    }

    /// Like [`Self::draw_text_2d`], but fills the glyphs with a gradient.
    ///
    /// `gradient` is a base slot returned by
    /// [`ferrous_2d::render::GradientTable2d::push`]; the ramp is evaluated in
    /// world space, so it stays glued to the scene while the text moves.
    /// `None` keeps the flat `color`.
    #[allow(clippy::too_many_arguments)] // mirrors `draw_text_2d` plus the paint
    pub fn draw_text_2d_with_gradient(
        &mut self,
        font_id: FontId2d,
        text: &str,
        transform: glam::Mat4,
        size_px: f32,
        align: TextAlign,
        color: [f32; 4],
        gradient: Option<u32>,
    ) {
        self.draw_text_2d_with_gradient_styled(
            font_id,
            text,
            transform,
            TextStyle2d::new(size_px, align),
            color,
            gradient,
        );
    }

    /// Lays out a whole text block with `style` and queues it with a flat colour.
    ///
    /// This is the general entry point: `style` carries tracking and line
    /// height, and `\n` starts a new line.  [`Self::draw_text_2d`] is the
    /// single-line wrapper.
    pub fn draw_text_2d_styled(
        &mut self,
        font_id: FontId2d,
        text: &str,
        transform: glam::Mat4,
        style: TextStyle2d,
        color: [f32; 4],
    ) {
        self.draw_text_2d_with_gradient_styled(font_id, text, transform, style, color, None);
    }

    /// [`Self::draw_text_2d_styled`] with a gradient fill.
    #[allow(clippy::too_many_arguments)] // the styled call plus the paint
    pub fn draw_text_2d_with_gradient_styled(
        &mut self,
        font_id: FontId2d,
        text: &str,
        transform: glam::Mat4,
        style: TextStyle2d,
        color: [f32; 4],
        gradient: Option<u32>,
    ) {
        let mut layout = std::mem::take(&mut self.text_layout_scratch);
        let px_range = {
            let Some(entry) = self.fonts_2d.get(font_id.handle()) else {
                log::warn!(
                    "draw_text_2d called with a stale FontId2d (index {}, generation {})",
                    font_id.index(),
                    font_id.generation()
                );
                return;
            };
            entry
                .font
                .atlas
                .layout_block_glyphs(text, style, &mut layout);
            entry.font.atlas.px_range
        };

        for glyph in &layout {
            self.push_glyph_instance(font_id, glyph, transform, color, gradient, px_range);
        }

        self.text_layout_scratch = layout;
    }

    /// Queues pre-laid-out glyphs, each with its own transform and paint.
    ///
    /// This is the per-character animation entry point: take a buffer filled by
    /// [`Self::layout_text_2d`], apply one transform and colour per glyph, and
    /// pass them here.  A glyph with `glyph.visible == false` is skipped.
    ///
    /// With an identity transform for every glyph the result is pixel-identical
    /// to [`Self::draw_text_2d_styled`] for the same text and style.
    pub fn draw_glyphs_2d(&mut self, font_id: FontId2d, glyphs: &[GlyphDraw2d]) {
        let px_range = {
            let Some(entry) = self.fonts_2d.get(font_id.handle()) else {
                log::warn!(
                    "draw_glyphs_2d called with a stale FontId2d (index {}, generation {})",
                    font_id.index(),
                    font_id.generation()
                );
                return;
            };
            entry.font.atlas.px_range
        };
        for draw in glyphs {
            self.push_glyph_instance(
                font_id,
                &draw.glyph,
                draw.transform,
                draw.color,
                draw.gradient,
                px_range,
            );
        }
    }

    /// Queues one glyph instance.  Shared by the text and per-glyph paths, so
    /// they cannot drift apart.
    fn push_glyph_instance(
        &mut self,
        font_id: FontId2d,
        glyph: &GlyphLayout,
        transform: glam::Mat4,
        color: [f32; 4],
        gradient: Option<u32>,
        px_range: f32,
    ) {
        if !glyph.visible {
            return;
        }
        let [left, bottom, right, top] = glyph.bounds();
        let width = (right - left).max(0.0);
        let height = (top - bottom).max(0.0);
        let placement = glam::Mat4::from_translation(glam::Vec3::new(left, bottom, 0.0))
            * glam::Mat4::from_scale(glam::Vec3::new(width, height, 1.0));
        let model = transform * placement;
        let mut instance = TextInstance::new(model, glyph.uv, color, px_range);
        if let Some(base) = gradient {
            instance = instance.with_gradient(base);
        }
        if self.frame_uses_layers {
            self.record_frame_cmd(FrameCmd2d::Text {
                font: font_id,
                instance,
                blend: self.current_blend_2d,
            });
        } else {
            self.text_batcher_2d
                .push((font_id, instance, self.current_blend_2d));
        }
    }

    /// Characters of `text` that have no glyph in `font_id`.
    ///
    /// Allocation-free and O(text length with one map probe per character); it
    /// exists so an app can show a missing-glyph badge without a full measure.
    /// Returns `0` for a stale `FontId2d` (the same visible result as a font
    /// that covers everything).
    #[must_use]
    pub fn missing_glyphs_2d(&self, font_id: FontId2d, text: &str) -> u32 {
        let Some(entry) = self.fonts_2d.get(font_id.handle()) else {
            log::warn!(
                "missing_glyphs_2d called with a stale FontId2d (index {}, generation {})",
                font_id.index(),
                font_id.generation()
            );
            return 0;
        };
        entry.font.atlas.count_missing(text)
    }

    /// Lays out a whole text block without drawing it.
    ///
    /// Fills `out` with one [`GlyphLayout`] per character (whitespace included)
    /// and returns the block metrics.  Returns `None` when `font_id` is stale.
    pub fn layout_text_2d(
        &self,
        font_id: FontId2d,
        text: &str,
        style: TextStyle2d,
        out: &mut Vec<GlyphLayout>,
    ) -> Option<TextMetrics> {
        let Some(entry) = self.fonts_2d.get(font_id.handle()) else {
            log::warn!(
                "layout_text_2d called with a stale FontId2d (index {}, generation {})",
                font_id.index(),
                font_id.generation()
            );
            return None;
        };
        Some(entry.font.atlas.layout_block(text, style, out))
    }

    /// Measures a whole text block without drawing or allocating glyph records.
    ///
    /// See [`ferrous_font::TextMetrics`] for the exact definitions of width,
    /// height, ink and per-line advance.  Returns `None` when `font_id` is
    /// stale.
    pub fn measure_text_block_2d(
        &self,
        font_id: FontId2d,
        text: &str,
        style: TextStyle2d,
    ) -> Option<TextMetrics> {
        let Some(entry) = self.fonts_2d.get(font_id.handle()) else {
            log::warn!(
                "measure_text_block_2d called with a stale FontId2d (index {}, generation {})",
                font_id.index(),
                font_id.generation()
            );
            return None;
        };
        Some(entry.font.atlas.measure_block(text, style))
    }

    /// Measures one line of Pure2D text without drawing it.
    ///
    /// Returns the line's total advance, vertical metrics and glyph count, or
    /// `None` when `font_id` is stale. Measurement allocates nothing: it runs
    /// the atlas layout loop through a counting sink and never builds a `Vec`.
    /// For multi-line text, tracking or line height see
    /// [`Self::measure_text_block_2d`].
    pub fn measure_text_2d(
        &self,
        font_id: FontId2d,
        text: &str,
        size_px: f32,
        align: TextAlign,
    ) -> Option<LineMetrics> {
        let Some(entry) = self.fonts_2d.get(font_id.handle()) else {
            log::warn!(
                "measure_text_2d called with a stale FontId2d (index {}, generation {})",
                font_id.index(),
                font_id.generation()
            );
            return None;
        };
        Some(entry.font.atlas.measure_line(text, size_px, align))
    }

    // -- Pure2D offscreen layers ---------------------------------------------

    /// Opens an offscreen compositing layer for the rest of the frame.
    ///
    /// Draws between this call and [`Self::pop_layer_2d`] are z-sorted among
    /// themselves and rendered into a transparent offscreen texture; the layer
    /// as a whole is then composited into its parent at [`Layer2d::depth`] with
    /// [`Layer2d::blend`] and group [`Layer2d::opacity`].  Group opacity is
    /// applied once to the finished layer, so overlapping opaque children show
    /// no internal overlap.
    ///
    /// Layers may be nested up to [`MAX_LAYER_DEPTH_2D`] (8) levels; deeper
    /// pushes return [`LayerError::TooDeep`] and change nothing.  A non-finite
    /// opacity returns [`LayerError::InvalidOpacity`]; a finite opacity is
    /// clamped to `0.0..=1.0`.
    ///
    /// The first push of a frame switches the Pure2D path from the coalesced
    /// batcher stream to the layered command log for the rest of the frame.
    /// Draws already batched before that first push are migrated to the root
    /// stream in kind order (shapes, then sprites, then text).
    pub fn push_layer_2d(&mut self, desc: Layer2d) -> Result<(), LayerError> {
        self.push_layer_2d_with_effects(desc, &[])
    }

    /// Like [`Self::push_layer_2d`], with an effect chain applied to the
    /// finished layer before it composites into its parent.
    ///
    /// Effects run in slice order over the layer texture (see
    /// [`Effect2d`](ferrous_2d::render::Effect2d)); the final image is then
    /// composited with [`Layer2d::opacity`] and [`Layer2d::blend`] exactly as
    /// an effect-free layer.  A layer may carry at most
    /// [`MAX_EFFECTS_PER_LAYER`](ferrous_2d::render::MAX_EFFECTS_PER_LAYER)
    /// effects; more returns [`LayerError::TooManyEffects`].  A non-finite or
    /// negative parameter returns [`LayerError::InvalidEffect`] and changes
    /// nothing.
    pub fn push_layer_2d_with_effects(
        &mut self,
        desc: Layer2d,
        effects: &[Effect2d],
    ) -> Result<(), LayerError> {
        self.push_layer_record(desc, effects, None, LayerRole::Content)
    }

    /// Pushes a layer whose finished image is multiplied by the coverage of a
    /// mask source (see [`Mask2d`]).
    ///
    /// The layer behaves like [`Self::push_layer_2d_with_effects`]: the content
    /// drawn until [`Self::pop_layer_2d`] is rendered offscreen and its effect
    /// chain runs.  Then the mask source, drawn between [`Self::begin_mask_2d`]
    /// and [`Self::end_mask_2d`], supplies a per-pixel coverage; the masked
    /// image composites with `desc.opacity` and `desc.blend` afterwards.
    ///
    /// A mask source may itself contain layers (including their effects), which
    /// is how a feathered mask is built: give the source a blur effect.
    ///
    /// # Errors
    ///
    /// Same as [`Self::push_layer_2d_with_effects`].
    pub fn push_layer_2d_masked(
        &mut self,
        desc: Layer2d,
        effects: &[Effect2d],
        mask: Mask2d,
    ) -> Result<(), LayerError> {
        self.push_layer_record(desc, effects, Some(mask), LayerRole::Content)
    }

    /// Starts the mask source of the innermost masked layer.
    ///
    /// Draw the mask between this call and [`Self::end_mask_2d`]; it renders
    /// into its own offscreen texture and is never composited on its own.  Only
    /// one mask source may be open at a time, and the innermost open layer must
    /// be a masked layer that has not drawn its source yet.
    ///
    /// # Errors
    ///
    /// Returns [`LayerError::MaskSourceNotAllowed`] when there is no masked
    /// layer waiting for a source, or when the innermost layer already has one;
    /// [`LayerError::TooDeep`] when the mask source would exceed the nesting
    /// limit.
    pub fn begin_mask_2d(&mut self) -> Result<(), LayerError> {
        let ready = self.layer_stack_2d.last().is_some_and(|parent| {
            let record = &self.layers_2d[*parent as usize];
            record.role == LayerRole::Content
                && record.mask.is_some()
                && record.mask_source.is_none()
        });
        if !ready {
            let err = LayerError::MaskSourceNotAllowed;
            self.layer_error_2d = Some(err);
            log::warn!("begin_mask_2d rejected: {err}");
            return Err(err);
        }
        self.push_layer_record(Layer2d::default(), &[], None, LayerRole::MaskSource)
    }

    /// Finishes the mask source and attaches it to the masked layer below it.
    ///
    /// # Errors
    ///
    /// Returns [`LayerError::MaskSourceMismatch`] when no mask source is open.
    pub fn end_mask_2d(&mut self) -> Result<(), LayerError> {
        let Some(index) = self.layer_stack_2d.last().copied() else {
            let err = LayerError::MaskSourceMismatch;
            self.layer_error_2d = Some(err);
            log::warn!("end_mask_2d rejected: {err}");
            return Err(err);
        };
        if self.layers_2d[index as usize].role != LayerRole::MaskSource {
            let err = LayerError::MaskSourceMismatch;
            self.layer_error_2d = Some(err);
            log::warn!("end_mask_2d rejected: {err}");
            return Err(err);
        }
        self.layer_stack_2d.pop();
        let Some(parent) = self.layer_stack_2d.last().copied() else {
            let err = LayerError::MaskSourceMismatch;
            self.layer_error_2d = Some(err);
            log::warn!("end_mask_2d rejected: {err}");
            return Err(err);
        };
        let record = &mut self.layers_2d[parent as usize];
        if record.role != LayerRole::Content || record.mask.is_none() {
            let err = LayerError::MaskSourceMismatch;
            self.layer_error_2d = Some(err);
            log::warn!("end_mask_2d rejected: {err}");
            return Err(err);
        }
        record.mask_source = Some(index);
        Ok(())
    }

    /// Shared implementation of the layer push variants.
    fn push_layer_record(
        &mut self,
        desc: Layer2d,
        effects: &[Effect2d],
        mask: Option<Mask2d>,
        role: LayerRole,
    ) -> Result<(), LayerError> {
        if effects.len() > MAX_EFFECTS_PER_LAYER {
            let err = LayerError::TooManyEffects {
                max: MAX_EFFECTS_PER_LAYER,
            };
            self.layer_error_2d = Some(err);
            log::warn!("push_layer_2d_with_effects rejected: {err}");
            return Err(err);
        }
        if let Some((index, effect)) = effects
            .iter()
            .enumerate()
            .find(|(_, effect)| !effect.is_valid())
        {
            let reason = effect
                .validation_error()
                .unwrap_or("effect parameters are invalid");
            let err = LayerError::InvalidEffect {
                index: index as u32,
                reason,
            };
            self.layer_error_2d = Some(err);
            log::warn!("push_layer_2d_with_effects rejected: {err}");
            return Err(err);
        }
        // Side-table ids and the displacement map layer are cross-frame state,
        // so validate them here where the typed error can reach the caller.
        for (index, effect) in effects.iter().enumerate() {
            let reason: Option<&'static str> = match *effect {
                Effect2d::Curves { curves } => {
                    let missing = curves.raw() != 0
                        && !self
                            .finishing_gpu
                            .as_ref()
                            .is_some_and(|f| f.curve_luts.contains_key(&curves.raw()));
                    missing.then_some("curve LUT id is not registered")
                }
                Effect2d::Lut { lut, .. } => {
                    let missing = lut.raw() != 0
                        && !self
                            .finishing_gpu
                            .as_ref()
                            .is_some_and(|f| f.lut3d.contains_key(&lut.raw()));
                    missing.then_some("3-D LUT id is not registered")
                }
                Effect2d::Displacement { map_layer, .. } => {
                    let unavailable = map_layer >= self.layer_next_index
                        || self.layer_stack_2d.contains(&map_layer);
                    unavailable.then_some("displacement map layer is not a live layer")
                }
                _ => None,
            };
            if let Some(reason) = reason {
                let err = LayerError::InvalidEffect {
                    index: index as u32,
                    reason,
                };
                self.layer_error_2d = Some(err);
                log::warn!("push_layer_2d_with_effects rejected: {err}");
                return Err(err);
            }
        }
        if !desc.opacity.is_finite() {
            let err = LayerError::InvalidOpacity {
                opacity: desc.opacity,
            };
            self.layer_error_2d = Some(err);
            log::warn!("push_layer_2d rejected: {err}");
            return Err(err);
        }
        let depth = self.layer_stack_2d.len() as u32;
        if depth >= MAX_LAYER_DEPTH_2D {
            let err = LayerError::TooDeep {
                max: MAX_LAYER_DEPTH_2D,
                requested: depth + 1,
            };
            self.layer_error_2d = Some(err);
            log::warn!("push_layer_2d rejected: {err}");
            return Err(err);
        }
        if !self.frame_uses_layers {
            self.migrate_batchers_to_frame_cmds();
            self.frame_uses_layers = true;
        }
        let mut desc = desc;
        desc.opacity = desc.opacity.clamp(0.0, 1.0);
        let index = self.layer_next_index;
        if index as usize == self.layers_2d.len() {
            self.layers_2d.push(LayerRecord {
                desc,
                cmds: Vec::new(),
                effects: effects.to_vec(),
                mask,
                mask_source: None,
                role,
            });
        } else {
            let record = &mut self.layers_2d[index as usize];
            record.desc = desc;
            record.cmds.clear();
            record.effects.clear();
            record.effects.extend_from_slice(effects);
            record.mask = mask;
            record.mask_source = None;
            record.role = role;
        }
        self.layer_next_index += 1;
        self.layer_stack_2d.push(index);
        Ok(())
    }

    /// Closes the innermost open layer and records it into its parent stream.
    ///
    /// Returns [`LayerError::Underflow`] when no layer is open (and changes
    /// nothing).
    pub fn pop_layer_2d(&mut self) -> Result<(), LayerError> {
        let Some(index) = self.layer_stack_2d.last().copied() else {
            let err = LayerError::Underflow;
            self.layer_error_2d = Some(err);
            log::warn!("pop_layer_2d called with no open layer");
            return Err(err);
        };
        if self.layers_2d[index as usize].role == LayerRole::MaskSource {
            let err = LayerError::MaskSourceNotClosed;
            self.layer_error_2d = Some(err);
            log::warn!("pop_layer_2d rejected: {err}");
            return Err(err);
        }
        self.layer_stack_2d.pop();
        self.record_frame_cmd(FrameCmd2d::Layer { index });
        let record = &self.layers_2d[index as usize];
        if record.mask.is_some() && record.mask_source.is_none() {
            let err = LayerError::MaskWithoutSource;
            self.layer_error_2d = Some(err);
            log::warn!("{err}; the layer composites unmasked");
            return Err(err);
        }
        Ok(())
    }

    /// Number of currently open layers.
    pub fn layer_depth_2d(&self) -> u32 {
        self.layer_stack_2d.len() as u32
    }

    /// The most recent layer error, if any (unbalanced frame, rejected push,
    /// underflow).  It is cleared by [`Self::clear_2d`] or by
    /// [`Self::take_layer_error_2d`].
    pub fn layer_error_2d(&self) -> Option<LayerError> {
        self.layer_error_2d
    }

    /// Takes the most recent layer error, leaving `None`.
    pub fn take_layer_error_2d(&mut self) -> Option<LayerError> {
        self.layer_error_2d.take()
    }

    /// The texture format the layered path used on the last layered frame
    /// (`Rgba16Float`, or the target format when the adapter cannot blend it).
    pub fn layer_texture_format_2d(&self) -> Option<wgpu::TextureFormat> {
        self.layer_res.as_ref().map(|res| res.format)
    }

    /// Total offscreen layer textures created since the pool was last
    /// invalidated (target resize or format change).  Constant across
    /// steady-state frames.
    pub fn layer_textures_allocated_2d(&self) -> u64 {
        self.layer_res
            .as_ref()
            .map(|res| res.textures_allocated)
            .unwrap_or(0)
    }

    /// Offscreen render passes encoded on the last layered frame (one per
    /// non-empty layer plus the final target pass).
    pub fn layer_passes_2d(&self) -> u32 {
        self.layer_passes_drawn
    }

    /// Moves anything already in the immediate batchers into the layer command
    /// log, preserving per-kind submission order.
    fn migrate_batchers_to_frame_cmds(&mut self) {
        let mut migrated: Vec<FrameCmd2d> = Vec::new();
        for (i, instance) in self.shape_batcher.instances.iter().enumerate() {
            migrated.push(FrameCmd2d::Shape {
                instance: *instance,
                blend: self
                    .shape_blend_2d
                    .get(i)
                    .copied()
                    .unwrap_or(BlendMode2d::Normal),
            });
        }
        for (&texture_id, entries) in &self.sprite_batcher_2d.batches {
            for entry in entries {
                migrated.push(FrameCmd2d::Sprite {
                    texture_id,
                    instance: entry.instance,
                    blend: entry.blend,
                });
            }
        }
        for draw in &self.mesh_batcher_2d.draws {
            migrated.push(FrameCmd2d::Mesh {
                texture_id: draw.texture_id,
                depth: draw.depth,
                blend: draw.blend,
                first_vertex: draw.first_vertex,
                vertex_count: draw.vertex_count,
                first_index: draw.first_index,
                index_count: draw.index_count,
            });
        }
        for (font, instance, blend) in &self.text_batcher_2d {
            migrated.push(FrameCmd2d::Text {
                font: *font,
                instance: *instance,
                blend: *blend,
            });
        }
        self.frame_cmds_2d.append(&mut migrated);
        self.shape_batcher.clear();
        self.shape_blend_2d.clear();
        self.sprite_batcher_2d.clear();
        self.mesh_batcher_2d.clear_draws();
        self.text_batcher_2d.clear();
    }

    /// Closes every still-open layer, reporting one [`LayerError::Unbalanced`].
    fn close_open_layers_2d(&mut self) {
        if self.layer_stack_2d.is_empty() {
            return;
        }
        let open = self.layer_stack_2d.len() as u32;
        log::warn!("Pure2D frame ended with {open} open layer(s); closing them automatically");
        while let Some(index) = self.layer_stack_2d.pop() {
            if self.layers_2d[index as usize].role == LayerRole::MaskSource {
                if let Some(parent) = self.layer_stack_2d.last().copied() {
                    self.layers_2d[parent as usize].mask_source = Some(index);
                }
                continue;
            }
            match self.layer_stack_2d.last().copied() {
                Some(parent) => self.layers_2d[parent as usize]
                    .cmds
                    .push(FrameCmd2d::Layer { index }),
                None => self.frame_cmds_2d.push(FrameCmd2d::Layer { index }),
            }
        }
        self.layer_error_2d = Some(LayerError::Unbalanced { open });
    }

    /// Builds (or rebuilds) the per-format layer pipelines and invalidates the
    /// texture pool when the target size changed.
    fn ensure_layer_resources(&mut self) {
        // The pool stores the *target* size; each layer applies its own scale
        // (adaptive leading-blur factor or the explicit P5 override) when its
        // texture is created.  The identity scale keeps today's pixels.
        let (layer_width, layer_height) = (self.width, self.height);
        let target_format = if self.mode == RendererMode::Pure2D {
            self.pure2d_active_format
        } else {
            self.format
        };
        let size_changed = match &self.layer_res {
            Some(res) => {
                res.width != layer_width
                    || res.height != layer_height
                    || res.target_format != target_format
            }
            None => true,
        };
        if !size_changed {
            return;
        }
        Self::unregister_layer_memory();
        let device = self.context.device.clone();
        let sample_count = self.sample_count.max(1);

        let features = self
            .context
            .adapter
            .get_texture_format_features(wgpu::TextureFormat::Rgba16Float);
        let wanted = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let blendable = features.allowed_usages.contains(wanted)
            && features
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::BLENDABLE);
        let format = if blendable {
            wgpu::TextureFormat::Rgba16Float
        } else {
            target_format
        };

        let layer_features = self.context.adapter.get_texture_format_features(format);
        let filterable = layer_features
            .flags
            .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE);
        let filter = if filterable {
            wgpu::FilterMode::Linear
        } else {
            wgpu::FilterMode::Nearest
        };
        log::info!(
            "Pure2D layers: offscreen format {format:?} (Rgba16Float blendable: {blendable}, filterable: {filterable})"
        );

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Pure2D Layer Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: filter,
            min_filter: filter,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let sprite = SpritePipeline::new(device.clone(), format, None, 1);
        let shape = ShapePipeline::new(device.clone(), format, None, 1);
        let text = Text2dPipeline::new(device.clone(), format, None, 1);
        let mesh = TexturedMeshPipeline::new(device.clone(), format, None, 1);
        let root_sprite = SpritePipeline::new(device.clone(), target_format, None, sample_count);
        let root_shape = ShapePipeline::new(device.clone(), target_format, None, sample_count);
        let root_text = Text2dPipeline::new(device.clone(), target_format, None, sample_count);
        let root_mesh =
            TexturedMeshPipeline::new(device.clone(), target_format, None, sample_count);
        let composite_layer = CompositePipeline::new(device.clone(), format, 1, None);
        let composite_target =
            CompositePipeline::new(device.clone(), target_format, sample_count, None);
        let backdrop_layer =
            ferrous_2d::render::BackdropCompositePipeline::new(device.clone(), format, 1, None);
        let backdrop_target = ferrous_2d::render::BackdropCompositePipeline::new(
            device.clone(),
            target_format,
            sample_count,
            None,
        );
        let blur_effect = BlurEffectPipeline::new(device.clone(), format, 1, None);
        let composite_effect = EffectCompositePipeline::new(device.clone(), format, 1, None);
        let mask = MaskPipeline::new(device.clone(), format, 1, None);
        let finishing_effect = FinishingEffectPipeline::new(device.clone(), format, 1, None);
        let displacement_effect = DisplacementEffectPipeline::new(device.clone(), format, 1, None);

        self.layer_res = Some(LayerResources {
            format,
            target_format,
            sprite,
            shape,
            text,
            mesh,
            root_sprite,
            root_shape,
            root_text,
            root_mesh,
            composite_layer,
            composite_target,
            backdrop_layer,
            backdrop_target,
            blur_effect,
            composite_effect,
            mask,
            finishing_effect,
            displacement_effect,
            root_backdrop: None,
            layer_backdrops: Vec::new(),
            effect_targets: Vec::new(),
            sampler,
            textures: Vec::new(),
            textures_allocated: 0,
            width: layer_width,
            height: layer_height,
        });
        if self.finishing_gpu.is_none() {
            let queue = self.context.queue.clone();
            self.finishing_gpu = Some(FinishingGpu::new(&device, &queue));
        }
    }

    /// Ensures the pooled offscreen texture for `index` exists.
    fn ensure_layer_texture(&mut self, index: u32) {
        let scale = self.layers_2d.get(index as usize).map_or(1.0, |record| {
            self.render_2d_config.effective_layer_scale(&record.effects)
        });
        let (width, height) = crate::render_config::scaled_extent(self.width, self.height, scale);
        let device = self.context.device.clone();
        let Some(res) = self.layer_res.as_mut() else {
            return;
        };
        while res.textures.len() <= index as usize {
            res.textures.push(None);
        }
        let reuse = res.textures[index as usize].as_mut().is_some_and(|layer| {
            let same = layer.width == width && layer.height == height;
            if same {
                // Rounding can map two nearby factors to the same extent; keep
                // the kernel/offset scaling aligned with the requested factor.
                layer.scale = scale;
            }
            same
        });
        if reuse {
            return;
        }
        // A size change invalidates the per-layer scratch and backdrop too.
        while res.effect_targets.len() <= index as usize {
            res.effect_targets.push(None);
        }
        res.effect_targets[index as usize] = None;
        while res.layer_backdrops.len() <= index as usize {
            res.layer_backdrops.push(None);
        }
        res.layer_backdrops[index as usize] = None;

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Pure2D Layer Texture"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: res.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group =
            std::sync::Arc::new(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Pure2D Layer Composite Bind Group"),
                layout: &res.composite_layer.texture_bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&res.sampler),
                    },
                ],
            }));
        res.textures[index as usize] = Some(LayerTexture {
            texture,
            view,
            bind_group,
            scale,
            width,
            height,
        });
        res.textures_allocated += 1;
        self.register_layer_memory();
    }

    /// Ensures the two effect scratch textures for `index` exist.
    fn ensure_effect_targets(&mut self, index: u32) {
        let device = self.context.device.clone();
        let Some(res) = self.layer_res.as_mut() else {
            return;
        };
        while res.effect_targets.len() <= index as usize {
            res.effect_targets.push(None);
        }
        if res.effect_targets[index as usize].is_some() {
            return;
        }
        let Some((width, height)) = res
            .textures
            .get(index as usize)
            .and_then(|entry| entry.as_ref())
            .map(|layer| (layer.width, layer.height))
        else {
            return;
        };
        res.effect_targets[index as usize] =
            Some(create_effect_targets(&device, res.format, width, height));
        self.register_layer_memory();
    }

    /// The clear value written into the Pure2D draw target.
    ///
    /// `wgpu::Color` clears are linear-light values.  In an sRGB-blended frame
    /// the `Rgba16Float` root stores display-referred values, so the clear is
    /// encoded first; in linear space (or the direct path) it is unchanged.
    fn pure2d_clear_color(&self) -> wgpu::Color {
        if self.pure2d_frame_space.is_srgb() {
            srgb_clear_color(self.clear_color)
        } else {
            self.clear_color
        }
    }

    /// Builds (or resizes) the `Rgba16Float` root the Pure2D pass draws into.
    ///
    /// The root exists only when the adapter can blend `Rgba16Float`; otherwise
    /// the Pure2D path draws straight into the output target in linear space.
    fn ensure_pure2d_root(&mut self) {
        if !self.pure2d_rooted {
            return;
        }
        let size = (self.width.max(1), self.height.max(1));
        let needs = self
            .two_d_root
            .as_ref()
            .is_none_or(|root| root.size() != size);
        if !needs {
            return;
        }
        if self.two_d_root.is_some() {
            ferrous_core::memory::unregister_gpu(
                "2d:root",
                ferrous_core::memory::Subsystem::Renderer2d,
            );
            self.two_d_root = None;
        }
        let present = self
            .two_d_present
            .get_or_insert_with(|| PresentPipeline::new(self.context.device.clone(), self.format));
        let root = present.create_target(size.0, size.1);
        ferrous_core::memory::register_gpu(
            "2d:root",
            root.bytes(),
            ferrous_core::memory::Subsystem::Renderer2d,
        );
        self.two_d_root = Some(root);
    }

    /// Applies the effect chain of layer `index` to its finished texture.
    ///
    /// Runs after the layer's own plan and before its parent composites it, so
    /// the parent sees the effected image.  Returns the number of passes
    /// encoded.
    #[allow(clippy::too_many_arguments)]
    fn apply_layer_effects(
        encoder: &mut wgpu::CommandEncoder,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        res: &LayerResources,
        layers_2d: &[LayerRecord],
        index: u32,
        space: BlendSpace2d,
        uniforms: &mut EffectUniformPool,
        finishing: &FinishingGpu,
    ) -> u32 {
        let effects = match layers_2d.get(index as usize) {
            Some(record) if !record.effects.is_empty() => record.effects.as_slice(),
            _ => return 0,
        };
        let scale = res
            .textures
            .get(index as usize)
            .and_then(|entry| entry.as_ref())
            .map_or(1.0, |layer| layer.scale);
        run_effect_chain(
            device, queue, encoder, res, index, effects, scale, space, uniforms, finishing,
        )
    }

    /// Renders the layered Pure2D frame: every non-empty layer in post-order
    /// into its pooled texture, then the root stream into `target_view`.
    fn render_layered_2d(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target_texture: Option<&wgpu::Texture>,
        target_view: &wgpu::TextureView,
    ) {
        self.close_open_layers_2d();
        self.ensure_layer_resources();

        let mut empty = std::mem::take(&mut self.layer_empty);
        empty.clear();
        empty.resize(self.layer_next_index as usize, false);
        for index in 0..self.layer_next_index {
            empty[index as usize] = layer_subtree_is_empty(&self.layers_2d, index);
        }

        let mut shapes = std::mem::take(&mut self.layer_shapes_scratch);
        let mut sprites = std::mem::take(&mut self.layer_sprites_scratch);
        let mut mesh_vertex_upload = std::mem::take(&mut self.layer_mesh_vertices_scratch);
        let mut mesh_index_upload = std::mem::take(&mut self.layer_mesh_indices_scratch);
        let mut texts = std::mem::take(&mut self.layer_texts_scratch);
        shapes.clear();
        sprites.clear();
        mesh_vertex_upload.clear();
        mesh_index_upload.clear();
        texts.clear();
        let mut plans = std::mem::take(&mut self.layer_plans);
        let mut plan_order = std::mem::take(&mut self.layer_plan_order);
        plan_order.clear();
        let mut root_plan = std::mem::take(&mut self.layer_root_plan);
        root_plan.clear();
        let mut composites = std::mem::take(&mut self.composite_instances);
        composites.clear();
        let mut sort_buffers = std::mem::take(&mut self.layer_sort_buffers);

        build_layer_plan(
            &self.frame_cmds_2d,
            &self.layers_2d,
            &empty,
            &mut shapes,
            &mut sprites,
            &self.mesh_batcher_2d.vertices,
            &self.mesh_batcher_2d.indices,
            &mut mesh_vertex_upload,
            &mut mesh_index_upload,
            &mut texts,
            &self.premultiplied_textures,
            &mut plans,
            &mut plan_order,
            &mut composites,
            &mut sort_buffers,
            0,
            &mut root_plan,
        );

        if !shapes.is_empty() {
            self.renderer_2d_pure
                .prepare_shape_gpu_slice(&self.context.queue, &shapes);
        }
        if !sprites.is_empty() {
            self.renderer_2d_pure
                .prepare_sprite_slice(&self.context.queue, &sprites);
        }
        if !mesh_index_upload.is_empty() {
            self.renderer_2d_pure.prepare_mesh_slice(
                &self.context.queue,
                &mesh_vertex_upload,
                &mesh_index_upload,
            );
        }
        if !texts.is_empty() {
            self.renderer_2d_pure
                .prepare_text_slice(&self.context.queue, &texts);
        }

        for layer_index in &plan_order {
            self.ensure_layer_texture(*layer_index);
            let recorded = &self.layers_2d[*layer_index as usize];
            if !recorded.effects.is_empty() || recorded.mask.is_some() {
                self.ensure_effect_targets(*layer_index);
            }
            if Self::plan_needs_backdrop(&plans[*layer_index as usize]) {
                self.ensure_layer_backdrop(*layer_index);
            }
        }
        let root_needs_backdrop = Self::plan_needs_backdrop(&root_plan);
        if root_needs_backdrop {
            self.ensure_root_backdrop();
        }

        if !composites.is_empty() {
            let needed = composites.len() as u32;
            if self.composite_capacity < needed {
                let capacity = needed.next_power_of_two().max(16);
                self.composite_buffer =
                    Some(self.context.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("Pure2D Composite Instance Buffer"),
                        size: capacity as u64 * std::mem::size_of::<CompositeInstance>() as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }));
                self.composite_capacity = capacity;
                self.register_layer_memory();
            }
            if let Some(buffer) = &self.composite_buffer {
                self.context.queue.write_buffer(
                    buffer,
                    0,
                    bytemuck::cast_slice(composites.as_slice()),
                );
            }
        }

        // `ensure_layer_resources` above always populates `layer_res`, but the
        // render path must never panic: if it is somehow absent, log and skip
        // the layered frame, returning the scratch buffers to the pool.
        let Some(res) = self.layer_res.take() else {
            log::error!("Pure2D layered frame skipped: layer resources are unavailable");
            self.composite_instances = composites;
            self.layer_shapes_scratch = shapes;
            self.layer_sprites_scratch = sprites;
            self.layer_mesh_vertices_scratch = mesh_vertex_upload;
            self.layer_mesh_indices_scratch = mesh_index_upload;
            self.layer_texts_scratch = texts;
            self.layer_plans = plans;
            self.layer_plan_order = plan_order;
            self.layer_root_plan = root_plan;
            self.layer_empty = empty;
            self.layer_sort_buffers = sort_buffers;
            self.layer_passes_drawn = 0;
            self.frame_cmds_2d.clear();
            self.layer_stack_2d.clear();
            self.layer_next_index = 0;
            self.frame_uses_layers = false;
            return;
        };
        let mut passes = 0u32;
        let root_backdrop_ok = root_needs_backdrop && target_texture.is_some();
        if root_needs_backdrop && target_texture.is_none() {
            log::warn!(
                "Pure2D backdrop blend at the root needs render_to_texture_view; falling back to normal"
            );
        }

        for layer_index in &plan_order {
            let plan = &plans[*layer_index as usize];
            let Some(texture) = res
                .textures
                .get(*layer_index as usize)
                .and_then(|entry| entry.as_ref())
            else {
                continue;
            };
            let backdrop = res
                .layer_backdrops
                .get(*layer_index as usize)
                .and_then(|entry| entry.as_ref());
            passes += self.execute_plan(
                encoder,
                &res,
                plan,
                &texture.view,
                Some(&texture.texture),
                backdrop,
                &res.backdrop_layer,
                &res.composite_layer,
                (&res.shape, &res.sprite, &res.text, &res.mesh),
                self.composite_buffer.as_ref(),
                Some(wgpu::Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }),
            );
            if let Some(finishing) = self.finishing_gpu.as_ref() {
                passes += Self::apply_layer_effects(
                    encoder,
                    &self.context.device,
                    &self.context.queue,
                    &res,
                    &self.layers_2d,
                    *layer_index,
                    self.renderer_2d_pure.blend_space(),
                    &mut self.effect_uniforms,
                    finishing,
                );
            }
            passes += run_layer_mask(
                &self.context.device,
                &self.context.queue,
                encoder,
                &res,
                *layer_index,
                &self.layers_2d,
                self.renderer_2d_pure.blend_space(),
                &mut self.effect_uniforms,
            );
        }

        if root_backdrop_ok {
            if let Some(target_texture) = target_texture {
                // The plan needs to read the destination, so the grid and the
                // static batches go into their own pass first and the plan runs
                // afterwards with `Load`.
                {
                    let timing = self.gpu_timings.pass("Pure2D Layered Prefix Pass");
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("Pure2D Layered Prefix Pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: target_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(self.pure2d_clear_color()),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: timing.as_ref().map(|t| t.writes()),
                        occlusion_query_set: None,
                    });
                    self.renderer_2d_pure.render_grid(&mut rpass);
                    self.emit_static_2d_batches(&mut rpass, None, false);
                }
                passes += 1;
                passes += self.execute_plan(
                    encoder,
                    &res,
                    &root_plan,
                    target_view,
                    Some(target_texture),
                    res.root_backdrop.as_ref(),
                    &res.backdrop_target,
                    &res.composite_target,
                    (
                        &res.root_shape,
                        &res.root_sprite,
                        &res.root_text,
                        &res.root_mesh,
                    ),
                    self.composite_buffer.as_ref(),
                    None,
                );
            }
        } else {
            self.renderer_2d_pure.record_pass();
            let timing = self.gpu_timings.pass("Pure2D Layered Main Pass");
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Pure2D Layered Main Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.pure2d_clear_color()),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: timing.as_ref().map(|t| t.writes()),
                occlusion_query_set: None,
            });
            self.renderer_2d_pure.render_grid(&mut rpass);
            self.emit_static_2d_batches(&mut rpass, None, false);
            self.draw_layer_plan(
                &mut rpass,
                &root_plan,
                &res,
                (
                    &res.root_shape,
                    &res.root_sprite,
                    &res.root_text,
                    &res.root_mesh,
                ),
                &res.composite_target,
                self.composite_buffer.as_ref(),
            );
            passes += 1;
        }

        self.layer_res = Some(res);
        self.composite_instances = composites;
        self.layer_shapes_scratch = shapes;
        self.layer_sprites_scratch = sprites;
        self.layer_mesh_vertices_scratch = mesh_vertex_upload;
        self.layer_mesh_indices_scratch = mesh_index_upload;
        self.layer_texts_scratch = texts;
        self.layer_plans = plans;
        self.layer_plan_order = plan_order;
        self.layer_root_plan = root_plan;
        self.layer_empty = empty;
        self.layer_sort_buffers = sort_buffers;
        self.layer_passes_drawn = passes;
        self.frame_cmds_2d.clear();
        self.layer_stack_2d.clear();
        self.layer_next_index = 0;
        self.frame_uses_layers = false;
    }

    /// `true` when `plan` contains a composite that needs the destination.
    fn plan_needs_backdrop(plan: &[PlanItem]) -> bool {
        plan.iter().any(|item| match item {
            PlanItem::Composite { blend, .. } => blend.needs_backdrop(),
            _ => false,
        })
    }

    /// Ensures the destination snapshot used by layer `index`'s plan.
    fn ensure_layer_backdrop(&mut self, index: u32) {
        let device = self.context.device.clone();
        let Some((format, width, height)) = self.layer_res.as_ref().map(|res| {
            let layer = res
                .textures
                .get(index as usize)
                .and_then(|entry| entry.as_ref());
            match layer {
                Some(layer) => (res.format, layer.width, layer.height),
                None => (res.format, res.width, res.height),
            }
        }) else {
            return;
        };
        let Some(res) = self.layer_res.as_mut() else {
            return;
        };
        while res.layer_backdrops.len() <= index as usize {
            res.layer_backdrops.push(None);
        }
        if res.layer_backdrops[index as usize].is_some() {
            return;
        }
        res.layer_backdrops[index as usize] = Some(create_backdrop_texture(
            &device,
            format,
            width,
            height,
            "Pure2D Layer Backdrop",
        ));
        self.register_layer_memory();
    }

    /// Ensures the destination snapshot used by the root plan.
    fn ensure_root_backdrop(&mut self) {
        let device = self.context.device.clone();
        let format = self
            .layer_res
            .as_ref()
            .map_or(self.format, |res| res.target_format);
        let (width, height) = (self.width, self.height);
        let Some(res) = self.layer_res.as_mut() else {
            return;
        };
        if res.root_backdrop.is_some() {
            return;
        }
        res.root_backdrop = Some(create_backdrop_texture(
            &device,
            format,
            width,
            height,
            "Pure2D Root Backdrop",
        ));
        self.register_layer_memory();
    }

    /// Executes `plan` into `dest_view`, splitting the pass around
    /// backdrop-aware composites.
    ///
    /// Every backdrop composite needs the destination contents as an input, and
    /// a render pass cannot sample its own attachment.  The plan is therefore
    /// split into segments: each segment is drawn normally, then the finished
    /// destination is copied into `backdrop`, and the composite runs in its own
    /// pass with that snapshot bound.  Plans without backdrop modes keep the
    /// single-pass fast path.
    #[allow(clippy::too_many_arguments)]
    fn execute_plan(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        res: &LayerResources,
        plan: &[PlanItem],
        dest_view: &wgpu::TextureView,
        dest_texture: Option<&wgpu::Texture>,
        backdrop: Option<&BackdropTexture>,
        backdrop_pipeline: &ferrous_2d::render::BackdropCompositePipeline,
        composite: &CompositePipeline,
        pipes: (
            &ShapePipeline,
            &SpritePipeline,
            &Text2dPipeline,
            &TexturedMeshPipeline,
        ),
        composite_buffer: Option<&wgpu::Buffer>,
        clear: Option<wgpu::Color>,
    ) -> u32 {
        let advanced_ok = dest_texture.is_some()
            && backdrop.is_some()
            && composite_buffer.is_some()
            && Self::plan_needs_backdrop(plan);
        let mut passes = 0u32;
        let mut cursor = 0usize;
        let mut load = clear;
        loop {
            let next = if advanced_ok {
                plan[cursor..].iter().position(|item| match item {
                    PlanItem::Composite { blend, .. } => blend.needs_backdrop(),
                    _ => false,
                })
            } else {
                None
            };
            let end = next.map_or(plan.len(), |offset| cursor + offset);
            if end > cursor || load.is_some() {
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Pure2D Plan Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: dest_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: match load {
                                Some(color) => wgpu::LoadOp::Clear(color),
                                None => wgpu::LoadOp::Load,
                            },
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                self.draw_layer_plan(
                    &mut rpass,
                    &plan[cursor..end],
                    res,
                    pipes,
                    composite,
                    composite_buffer,
                );
                passes += 1;
            }
            let Some(offset) = next else { break };
            let index = cursor + offset;
            let (Some(dest_texture), Some(backdrop), Some(buffer)) =
                (dest_texture, backdrop, composite_buffer)
            else {
                break;
            };
            encoder.copy_texture_to_texture(
                dest_texture.as_image_copy(),
                backdrop.texture.as_image_copy(),
                backdrop.texture.size(),
            );
            {
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Pure2D Backdrop Composite Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: dest_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                if let PlanItem::Composite {
                    layer, instance, ..
                } = plan[index]
                {
                    if let Some(texture) = res
                        .textures
                        .get(layer as usize)
                        .and_then(|entry| entry.as_ref())
                    {
                        let bind_group =
                            self.context
                                .device
                                .create_bind_group(&wgpu::BindGroupDescriptor {
                                    label: Some("Pure2D Backdrop Composite Bind Group"),
                                    layout: &backdrop_pipeline.bind_group_layout,
                                    entries: &[
                                        wgpu::BindGroupEntry {
                                            binding: 0,
                                            resource: wgpu::BindingResource::TextureView(
                                                &texture.view,
                                            ),
                                        },
                                        wgpu::BindGroupEntry {
                                            binding: 1,
                                            resource: wgpu::BindingResource::Sampler(&res.sampler),
                                        },
                                        wgpu::BindGroupEntry {
                                            binding: 2,
                                            resource: wgpu::BindingResource::TextureView(
                                                &backdrop.view,
                                            ),
                                        },
                                        wgpu::BindGroupEntry {
                                            binding: 3,
                                            resource: wgpu::BindingResource::Sampler(&res.sampler),
                                        },
                                    ],
                                });
                        rpass.set_pipeline(backdrop_pipeline.pipeline());
                        rpass.set_bind_group(0, &bind_group, &[]);
                        rpass.set_vertex_buffer(0, buffer.slice(..));
                        rpass.draw(0..3, instance..(instance + 1));
                    }
                }
            }
            passes += 1;
            cursor = index + 1;
            load = None;
        }
        passes
    }

    /// Draws one layer plan (or the root plan) into the current pass.
    fn draw_layer_plan<'a>(
        &'a self,
        rpass: &mut wgpu::RenderPass<'a>,
        plan: &[PlanItem],
        res: &'a LayerResources,
        pipes: (
            &'a ShapePipeline,
            &'a SpritePipeline,
            &'a Text2dPipeline,
            &'a TexturedMeshPipeline,
        ),
        composite: &'a CompositePipeline,
        composite_buffer: Option<&'a wgpu::Buffer>,
    ) {
        for item in plan {
            match *item {
                PlanItem::Shapes {
                    start,
                    count,
                    blend,
                } => self
                    .renderer_2d_pure
                    .render_shapes_range_blend_on(pipes.0, rpass, start, count, blend),
                PlanItem::Sprites {
                    texture_id,
                    start,
                    count,
                    blend,
                } => {
                    if let Some(bind_group) = self.sprite_bind_groups.get(&texture_id) {
                        self.renderer_2d_pure.render_sprites_range_blend_on(
                            pipes.1,
                            rpass,
                            bind_group.as_ref(),
                            start,
                            count,
                            blend,
                        );
                    }
                }
                PlanItem::Meshes {
                    texture_id,
                    start,
                    count,
                    blend,
                } => {
                    if let Some(bind_group) = self.sprite_bind_groups.get(&texture_id) {
                        self.renderer_2d_pure.render_meshes_range_blend_on(
                            pipes.3,
                            rpass,
                            bind_group.as_ref(),
                            start,
                            count,
                            blend,
                        );
                    }
                }
                PlanItem::Text {
                    font,
                    start,
                    count,
                    blend,
                } => {
                    if let Some(entry) = self.fonts_2d.get(font.handle()) {
                        self.renderer_2d_pure.render_text_range_blend_on(
                            pipes.2,
                            rpass,
                            entry
                                .bind_group(
                                    &self.context.device,
                                    self.renderer_2d_pure.text_texture_layout(),
                                )
                                .as_ref(),
                            start,
                            count,
                            blend,
                        );
                    }
                }
                PlanItem::Composite {
                    layer,
                    blend,
                    instance,
                } => {
                    // A backdrop mode reaching this path was not split, which
                    // means it is unsupported here (no destination texture);
                    // draw it as normal rather than dropping the layer.
                    let blend = blend.fixed().unwrap_or(BlendMode2d::Normal);
                    let Some(texture) = res
                        .textures
                        .get(layer as usize)
                        .and_then(|entry| entry.as_ref())
                    else {
                        continue;
                    };
                    let Some(buffer) = composite_buffer else {
                        continue;
                    };
                    rpass.set_pipeline(composite.pipeline(blend));
                    rpass.set_bind_group(0, texture.bind_group.as_ref(), &[]);
                    rpass.set_vertex_buffer(0, buffer.slice(..));
                    rpass.draw(0..3, instance..(instance + 1));
                }
            }
        }
    }

    /// Clears 2D batchers (shapes, sprites and text). Call this at the start of
    /// every frame to avoid "ghosting" (accumulation of geometry).
    pub fn clear_2d(&mut self) {
        self.shape_batcher.clear();
        self.shape_blend_2d.clear();
        self.sprite_batcher_2d.clear();
        self.mesh_batcher_2d.clear();
        self.text_batcher_2d.clear();
        self.views_2d.clear();
        self.view_2d_open = false;
        // Per-draw blend state does not leak across frames.
        self.current_blend_2d = BlendMode2d::Normal;
        // Layer state is per-frame; an unbalanced frame reports once and is
        // reset here rather than carried into the next frame.
        self.layer_next_index = 0;
        self.layer_stack_2d.clear();
        self.frame_cmds_2d.clear();
        self.frame_uses_layers = false;
        self.layer_error_2d = None;
        self.effect_uniforms.reset();
    }
}

/// Creates a destination snapshot for backdrop-aware compositing.
fn create_backdrop_texture(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    label: &str,
) -> BackdropTexture {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    BackdropTexture { texture, view }
}

/// Creates the two scratch textures an effect chain ping-pongs through.
fn create_effect_targets(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
) -> EffectTargets {
    let mut textures = Vec::with_capacity(2);
    let mut views = Vec::with_capacity(2);
    for label in ["Pure2D Effect Scratch A", "Pure2D Effect Scratch B"] {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        views.push(texture.create_view(&wgpu::TextureViewDescriptor::default()));
        textures.push(texture);
    }
    EffectTargets {
        textures: [textures.remove(0), textures.remove(0)],
        views: [views.remove(0), views.remove(0)],
    }
}

/// Multiplies layer `index` by its mask source's coverage.
///
/// The masked layer texture is the content; the source's texture is sampled
/// 1:1 (both are full-target).  The mask pass writes into the layer's first
/// effect scratch texture, because a pass cannot read and write the same
/// texture, and the result is copied back so the parent composites the masked
/// image.  Returns the number of passes encoded (zero when the layer is not
/// masked or its resources are missing).
#[allow(clippy::too_many_arguments)]
fn run_layer_mask(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    res: &LayerResources,
    index: u32,
    layers: &[LayerRecord],
    space: BlendSpace2d,
    uniforms: &mut EffectUniformPool,
) -> u32 {
    let Some(record) = layers.get(index as usize) else {
        return 0;
    };
    let (Some(mask), Some(source)) = (record.mask, record.mask_source) else {
        return 0;
    };
    let Some(content) = res.textures.get(index as usize).and_then(Option::as_ref) else {
        return 0;
    };
    let Some(mask_source) = res.textures.get(source as usize).and_then(Option::as_ref) else {
        return 0;
    };
    let Some(targets) = res
        .effect_targets
        .get(index as usize)
        .and_then(Option::as_ref)
    else {
        return 0;
    };

    let uniform = MaskUniform2d::new(mask).with_blend_space(space);
    let buffer = uniforms.next(device);
    queue.write_buffer(buffer, 0, uniform.as_bytes());
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Pure2D Mask Bind Group"),
        layout: &res.mask.bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&content.view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&res.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&mask_source.view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(&res.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: buffer.as_entire_binding(),
            },
        ],
    });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Pure2D Mask Pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &targets.views[0],
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    });
    pass.set_pipeline(res.mask.pipeline());
    pass.set_bind_group(0, &bind_group, &[]);
    pass.draw(0..3, 0..1);
    drop(pass);
    encoder.copy_texture_to_texture(
        targets.textures[0].as_image_copy(),
        content.texture.as_image_copy(),
        content.texture.size(),
    );
    1
}

/// Runs effects over layer index's texture, ping-ponging through the two
/// scratch textures and finishing with the result back in the layer texture.
#[allow(clippy::too_many_arguments)]
fn run_effect_chain(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    res: &LayerResources,
    index: u32,
    effects: &[Effect2d],
    scale: f32,
    space: BlendSpace2d,
    uniforms: &mut EffectUniformPool,
    finishing: &FinishingGpu,
) -> u32 {
    let Some(layer) = res.textures.get(index as usize).and_then(Option::as_ref) else {
        return 0;
    };
    let Some(targets) = res
        .effect_targets
        .get(index as usize)
        .and_then(Option::as_ref)
    else {
        return 0;
    };
    let views = [&layer.view, &targets.views[0], &targets.views[1]];
    let textures = [&layer.texture, &targets.textures[0], &targets.textures[1]];
    // The layer texture is scaled; the effect radii and offsets are in target
    // pixels, so convert them to texels of this texture to keep the on-screen
    // blur/shadow identical to the 1.0 path.
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };

    let mut current = 0usize;
    let mut passes = 0u32;
    for effect in effects {
        // With three textures, current + 1 and current + 2 are always free and
        // distinct, so every pass reads and writes different textures.
        match *effect {
            Effect2d::Blur { .. } => {
                let kernel = BlurKernel2d::new(effect.blur_radius() * scale);
                let horizontal = (current + 1) % 3;
                let vertical = (current + 2) % 3;
                passes += encode_blur_pass(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &kernel,
                    [1.0, 0.0],
                    views[current],
                    views[horizontal],
                );
                passes += encode_blur_pass(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &kernel,
                    [0.0, 1.0],
                    views[horizontal],
                    views[vertical],
                );
                current = vertical;
            }
            Effect2d::DropShadow {
                color,
                offset,
                blur: _,
                opacity,
            } => {
                let kernel = BlurKernel2d::new(effect.blur_radius() * scale);
                let horizontal = (current + 1) % 3;
                let vertical = (current + 2) % 3;
                passes += encode_blur_pass(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &kernel,
                    [1.0, 0.0],
                    views[current],
                    views[horizontal],
                );
                passes += encode_blur_pass(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &kernel,
                    [0.0, 1.0],
                    views[horizontal],
                    views[vertical],
                );
                let uniform = EffectUniform2d {
                    color,
                    offset: [offset[0] * scale, offset[1] * scale],
                    mode: 0.0,
                    strength: opacity,
                    space: if space.is_srgb() { 1.0 } else { 0.0 },
                    _pad: [0.0; 3],
                };
                passes += encode_effect_composite(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &uniform,
                    views[current],
                    views[vertical],
                    views[horizontal],
                );
                current = horizontal;
            }
            Effect2d::Glow {
                color,
                radius: _,
                intensity,
            } => {
                let kernel = BlurKernel2d::new(effect.blur_radius() * scale);
                let horizontal = (current + 1) % 3;
                let vertical = (current + 2) % 3;
                passes += encode_blur_pass(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &kernel,
                    [1.0, 0.0],
                    views[current],
                    views[horizontal],
                );
                passes += encode_blur_pass(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &kernel,
                    [0.0, 1.0],
                    views[horizontal],
                    views[vertical],
                );
                let uniform = EffectUniform2d {
                    color,
                    offset: [0.0, 0.0],
                    mode: 1.0,
                    strength: intensity,
                    space: if space.is_srgb() { 1.0 } else { 0.0 },
                    _pad: [0.0; 3],
                };
                passes += encode_effect_composite(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &uniform,
                    views[current],
                    views[vertical],
                    views[horizontal],
                );
                current = horizontal;
            }
            Effect2d::DirectionalBlur {
                angle_degrees,
                distance_px,
            } => {
                let kernel = BlurKernel2d::new(distance_px * scale);
                let radians = angle_degrees.to_radians();
                let direction = [radians.cos(), radians.sin()];
                let next = (current + 1) % 3;
                passes += encode_blur_pass(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &kernel,
                    direction,
                    views[current],
                    views[next],
                );
                current = next;
            }
            Effect2d::Displacement { map_layer, .. } => {
                let Some(map) = res
                    .textures
                    .get(map_layer as usize)
                    .and_then(Option::as_ref)
                else {
                    continue;
                };
                let Some(uniform) = ferrous_2d::render::displacement_uniform(effect, space, scale)
                else {
                    continue;
                };
                let next = (current + 1) % 3;
                passes += encode_displacement_pass(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &uniform,
                    views[current],
                    &map.view,
                    views[next],
                );
                current = next;
            }
            Effect2d::Lut { lut, amount } => {
                let record = finishing.lut(lut);
                let uniform = ferrous_2d::render::lut_uniform(
                    space,
                    record.size,
                    record.domain_min,
                    record.domain_max,
                    amount,
                );
                let next = (current + 1) % 3;
                passes += encode_finishing_pass(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &uniform,
                    views[current],
                    views[next],
                    &finishing.identity_curve.view,
                    &record.view,
                );
                current = next;
            }
            Effect2d::Curves { curves } => {
                let Some(uniform) = ferrous_2d::render::finishing_uniform(effect, space, scale)
                else {
                    continue;
                };
                let next = (current + 1) % 3;
                passes += encode_finishing_pass(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &uniform,
                    views[current],
                    views[next],
                    finishing.curve_view(curves),
                    &finishing.identity_lut.view,
                );
                current = next;
            }
            _ => {
                let Some(uniform) = ferrous_2d::render::finishing_uniform(effect, space, scale)
                else {
                    continue;
                };
                let next = (current + 1) % 3;
                passes += encode_finishing_pass(
                    device,
                    queue,
                    encoder,
                    res,
                    uniforms,
                    &uniform,
                    views[current],
                    views[next],
                    &finishing.identity_curve.view,
                    &finishing.identity_lut.view,
                );
                current = next;
            }
        }
    }
    if current != 0 {
        encoder.copy_texture_to_texture(
            textures[current].as_image_copy(),
            textures[0].as_image_copy(),
            textures[0].size(),
        );
    }
    passes
}

/// Encodes one per-pixel finishing pass into `target`.
#[allow(clippy::too_many_arguments)]
fn encode_finishing_pass(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    res: &LayerResources,
    uniforms: &mut EffectUniformPool,
    uniform: &FinishingUniform2d,
    source: &wgpu::TextureView,
    target: &wgpu::TextureView,
    curve: &wgpu::TextureView,
    lut: &wgpu::TextureView,
) -> u32 {
    let buffer = uniforms.next(device);
    queue.write_buffer(buffer, 0, uniform.as_bytes());
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Pure2D Finishing Effect Bind Group"),
        layout: &res.finishing_effect.bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(source),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&res.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(curve),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(lut),
            },
        ],
    });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Pure2D Finishing Effect Pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    });
    pass.set_pipeline(res.finishing_effect.pipeline());
    pass.set_bind_group(0, &bind_group, &[]);
    pass.draw(0..3, 0..1);
    1
}

/// Encodes one displacement pass into `target`.
#[allow(clippy::too_many_arguments)]
fn encode_displacement_pass(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    res: &LayerResources,
    uniforms: &mut EffectUniformPool,
    uniform: &FinishingUniform2d,
    source: &wgpu::TextureView,
    map: &wgpu::TextureView,
    target: &wgpu::TextureView,
) -> u32 {
    let buffer = uniforms.next(device);
    queue.write_buffer(buffer, 0, uniform.as_bytes());
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Pure2D Displacement Effect Bind Group"),
        layout: &res.displacement_effect.bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(source),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&res.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(map),
            },
        ],
    });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Pure2D Displacement Effect Pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    });
    pass.set_pipeline(res.displacement_effect.pipeline());
    pass.set_bind_group(0, &bind_group, &[]);
    pass.draw(0..3, 0..1);
    1
}

/// Encodes one direction of a separable Gaussian blur into `target`.
#[allow(clippy::too_many_arguments)]
fn encode_blur_pass(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    res: &LayerResources,
    uniforms: &mut EffectUniformPool,
    kernel: &BlurKernel2d,
    direction: [f32; 2],
    source: &wgpu::TextureView,
    target: &wgpu::TextureView,
) -> u32 {
    let uniform = BlurUniform2d::new(kernel, direction);
    let buffer = uniforms.next(device);
    queue.write_buffer(buffer, 0, uniform.as_bytes());
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Pure2D Blur Effect Bind Group"),
        layout: &res.blur_effect.bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(source),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&res.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: buffer.as_entire_binding(),
            },
        ],
    });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Pure2D Blur Effect Pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    });
    pass.set_pipeline(res.blur_effect.pipeline());
    pass.set_bind_group(0, &bind_group, &[]);
    pass.draw(0..3, 0..1);
    1
}

/// Encodes one drop-shadow or glow composite into `target`.
#[allow(clippy::too_many_arguments)]
fn encode_effect_composite(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    res: &LayerResources,
    uniforms: &mut EffectUniformPool,
    uniform: &EffectUniform2d,
    content: &wgpu::TextureView,
    blurred: &wgpu::TextureView,
    target: &wgpu::TextureView,
) -> u32 {
    let buffer = uniforms.next(device);
    queue.write_buffer(buffer, 0, uniform.as_bytes());
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Pure2D Effect Composite Bind Group"),
        layout: &res.composite_effect.bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(content),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&res.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(blurred),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(&res.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: buffer.as_entire_binding(),
            },
        ],
    });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Pure2D Effect Composite Pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    });
    pass.set_pipeline(res.composite_effect.pipeline());
    pass.set_bind_group(0, &bind_group, &[]);
    pass.draw(0..3, 0..1);
    1
}

/// GPU bytes held by `texture`, counting every mip level, array layer and
/// sample.
///
/// Uses the format's block size (4 bytes per texel for the render-target
/// formats here) so the inventory matches what wgpu allocates instead of
/// assuming RGBA8.  A format whose copy size is unknown (`Depth24Plus`) falls
/// back to 4 bytes; the engine does not create one.
/// The non-sRGB view format of an sRGB target (identity otherwise).
///
/// A non-sRGB view lets the sRGB blend space write display-referred bytes
/// straight to the swapchain/headless target, with the fixed-function blender
/// working in gamma space and no root or present pass.
fn non_srgb_format(format: wgpu::TextureFormat) -> wgpu::TextureFormat {
    match format {
        wgpu::TextureFormat::Bgra8UnormSrgb => wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8UnormSrgb => wgpu::TextureFormat::Rgba8Unorm,
        other => other,
    }
}

/// Exact piecewise sRGB encode of one linear channel, in `0..=1`.
fn srgb_encode_channel(value: f64) -> f64 {
    let c = value.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// The clear value written into the sRGB root.
///
/// `wgpu::Color` clears are linear-light values (the hardware encodes them on
/// an sRGB attachment).  The root is `Rgba16Float`, so when the frame blends in
/// sRGB the clear must already be display-referred; alpha is linear coverage in
/// both spaces.
fn srgb_clear_color(color: wgpu::Color) -> wgpu::Color {
    wgpu::Color {
        r: srgb_encode_channel(color.r),
        g: srgb_encode_channel(color.g),
        b: srgb_encode_channel(color.b),
        a: color.a,
    }
}

fn texture_bytes(texture: &wgpu::Texture) -> u64 {
    let size = texture.size();
    let format = texture.format();
    let (block_width, block_height) = format.block_dimensions();
    let block_bytes = u64::from(format.block_copy_size(None).unwrap_or(4));
    let mut width = size.width.max(1);
    let mut height = size.height.max(1);
    let mut bytes = 0u64;
    for _ in 0..texture.mip_level_count() {
        let blocks_x = u64::from(width.div_ceil(block_width));
        let blocks_y = u64::from(height.div_ceil(block_height));
        bytes = bytes.saturating_add(blocks_x * blocks_y * block_bytes);
        width = (width / 2).max(1);
        height = (height / 2).max(1);
    }
    bytes
        .saturating_mul(u64::from(texture.depth_or_array_layers()))
        .saturating_mul(u64::from(texture.sample_count()))
}

/// Bytes of a single-mip, single-layer 2-D texture with the given texel size
/// and sample count.
#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
fn sized_texture_bytes(width: u32, height: u32, block_bytes: u64, sample_count: u32) -> u64 {
    u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(block_bytes)
        .saturating_mul(u64::from(sample_count))
}
