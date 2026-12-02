/// Extremely Perfect 2D Sprite Pipeline
/// Instanced Rendering with internal Vertex Generation.

struct CameraUniform {
    view_proj: mat4x4<f32>,  // 64 bytes
    resolution: vec2<f32>,   //  8 bytes
    padding: vec2<f32>,
    // Physical-pixel viewport origin (0,0 for the single main camera).
    viewport_origin: vec2<f32>,
    // x = blend-space code (0 linear, 1 sRGB); y reserved.
    settings: vec2<f32>,
};

@group(0) @binding(0) var<uniform> camera: CameraUniform;
@group(1) @binding(0) var sprite_texture: texture_2d<f32>;
@group(1) @binding(1) var sprite_sampler: sampler;

// Exact piecewise sRGB encode of one linear channel, clamped to 0..1.
fn p2d_linear_to_srgb(channel: f32) -> f32 {
    let c = clamp(channel, 0.0, 1.0);
    if (c <= 0.0031308) {
        return c * 12.92;
    }
    return 1.055 * pow(c, 1.0 / 2.4) - 0.055;
}

fn p2d_encode_rgb(rgb: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        p2d_linear_to_srgb(rgb.r),
        p2d_linear_to_srgb(rgb.g),
        p2d_linear_to_srgb(rgb.b),
    );
}

struct InstanceInput {
    @location(0) transform_c0: vec4<f32>,
    @location(1) transform_c1: vec4<f32>,
    @location(2) transform_c2: vec4<f32>,
    @location(3) transform_c3: vec4<f32>,
    @location(4) color: vec4<f32>,
    @location(5) uv_rect: vec4<f32>,     // x, y, w, h
    @location(6) properties: vec4<f32>,  // x=flip_x, y=flip_y, z=is_lit, w=premultiplied data flag
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    // Instance properties.w: 1 = the sampled texels are premultiplied.
    @location(2) @interpolate(flat) premultiplied: f32,
};

// Generates simple quad in XY range [0.0 ... 1.0] with UVs
var<private> QUAD_POS: array<vec2<f32>, 4> = array<vec2<f32>, 4>(
    vec2<f32>(0.0, 1.0),
    vec2<f32>(1.0, 1.0),
    vec2<f32>(0.0, 0.0),
    vec2<f32>(1.0, 0.0)
);

@vertex
fn vs_main(
    @builtin(vertex_index) v_idx: u32,
    instance: InstanceInput,
) -> VertexOutput {
    var out: VertexOutput;

    // Build model matrix from instance locations
    let model = mat4x4<f32>(
        instance.transform_c0,
        instance.transform_c1,
        instance.transform_c2,
        instance.transform_c3
    );

    // Quad mapping by Triangle Strip 
    let base_pos = QUAD_POS[v_idx];
    
    // UV logic including flip
    var final_uv = base_pos;
    if instance.properties.x > 0.0 { final_uv.x = 1.0 - final_uv.x; } // flip_x
    if instance.properties.y > 0.0 { final_uv.y = 1.0 - final_uv.y; } // flip_y
    
    // UV Rect mapping (Sprite sheet logic)
    out.uv = instance.uv_rect.xy + (final_uv * instance.uv_rect.zw);
    out.color = instance.color;
    out.premultiplied = instance.properties.w;

    // Shift to origin [-0.5, -0.5] if anchor is center
    let local_pos = vec4<f32>(base_pos.x - 0.5, base_pos.y - 0.5, 0.0, 1.0);
    let world_pos = model * local_pos;

    out.clip_position = camera.view_proj * world_pos;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let tex_color = textureSample(sprite_texture, sprite_sampler, in.uv);
    let tint = in.color;
    let alpha = tex_color.a * tint.a;
    // Output premultiplied colour in the frame's blend space. Straight-alpha
    // texels (the default) are tinted in linear, encoded to sRGB when the frame
    // blends there, then premultiplied by the final coverage. Premultiplied
    // texels keep the historical "tint alpha only" behaviour.
    var straight_lin = tex_color.rgb * tint.rgb;
    if (in.premultiplied > 0.5) {
        straight_lin = tex_color.rgb / max(tex_color.a, 1e-6);
    }
    var straight = straight_lin;
    if (camera.settings.x > 0.5) {
        straight = p2d_encode_rgb(straight_lin);
    }
    var rgb = straight * alpha;

    // Discard transparent pixels to preserve Z-buffer ordering properly!
    // Threshold ~1/255: avoids hard "jagged" edges on soft-fade sprites,
    // while still skipping nearly-invisible fragments for fill-rate.
    if alpha < 0.004 {
        discard;
    }

    return vec4<f32>(rgb, alpha);
}
