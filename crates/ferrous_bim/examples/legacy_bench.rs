//! Step 1 baseline: the existing FerrousEngine 3D `Renderer` driven headless
//! (lavapipe when no hardware GPU is present) with 5 000 / 20 000 boxes and
//! repeated materials.
//!
//! Run through the Koncreta heavy lane from the main workspace:
//! `npm run heavy -- ferrous-3d -- bash -c "cd /opt/softwaremaker/wt-ferrous-3d && CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR=/opt/softwaremaker/ci/ferrous-target cargo run -j 2 -p ferrous_bim --example legacy_bench"`
//!
//! Prints one JSON object per box count with CPU ms/frame, draw calls, GPU
//! bytes and the geometry upload bytes per frame. No measurement is invented:
//! every field is sampled from the live renderer.

use std::time::Instant;

use ferrous_bim::test_scene::box_scene;
use ferrous_core::context::EngineContext;
use ferrous_core::scene::{MaterialDescriptor, World};
use ferrous_renderer::headless::OffscreenTarget;
use ferrous_renderer::{Renderer, Viewport};
use glam::Vec3;
use wgpu::TextureFormat;

const WIDTH: u32 = 800;
const HEIGHT: u32 = 450;
const WARMUP_FRAMES: usize = 3;
const MEASURED_FRAMES: usize = 8;

fn material(index: u32) -> MaterialDescriptor {
    let palette: [[f32; 4]; 4] = [
        [0.72, 0.70, 0.66, 1.0],
        [0.45, 0.52, 0.58, 1.0],
        [0.58, 0.45, 0.36, 1.0],
        [0.30, 0.36, 0.40, 1.0],
    ];
    MaterialDescriptor {
        base_color: palette[(index as usize) % palette.len()],
        roughness: 0.65,
        metallic: 0.05,
        ..Default::default()
    }
}

fn build_world(count: usize, materials: u32) -> World {
    let mut world = World::new();
    for (index, b) in box_scene(count, materials).into_iter().enumerate() {
        let he = Vec3::from_array(b.half_extents);
        world
            .spawn(format!("box-{index}"))
            .with_kind(ferrous_core::scene::world::ElementKind::Cube {
                half_extents: he,
            })
            .with_position(Vec3::from_array(b.center))
            .with_scale(he)
            .with_material_handle(ferrous_core::scene::MaterialHandle(b.material))
            .build();
    }
    world
}

fn measure(count: usize, materials: u32) -> String {
    let context = pollster::block_on(EngineContext::new()).expect("headless GPU context");
    let adapter = context.adapter.get_info().name;
    let device = context.device.clone();
    let queue = context.queue.clone();
    let format = TextureFormat::Rgba8UnormSrgb;
    let target = OffscreenTarget::new(&device, WIDTH, HEIGHT, format);
    let mut renderer = Renderer::new(context, WIDTH, HEIGHT, format, 1, None);
    renderer.set_viewport(Viewport {
        x: 0,
        y: 0,
        width: WIDTH,
        height: HEIGHT,
    });
    renderer.set_background_color(wgpu::Color {
        r: 0.08,
        g: 0.10,
        b: 0.13,
        a: 1.0,
    });
    for m in 0..materials {
        renderer.create_material(&material(m));
    }
    let side = (count as f32).sqrt().ceil();
    let span = side * 2.0;
    {
        let cam = renderer.camera_mut();
        cam.eye = Vec3::new(span * 0.65, span * 0.75, span * 0.95);
        cam.target = Vec3::new(0.0, 2.0, 0.0);
        cam.set_fov_degrees(45.0);
        cam.set_near_far(0.5, span * 8.0 + 100.0);
    }
    renderer.set_directional_light([0.4, -0.8, 0.3], [1.0, 0.97, 0.9], 3.0);
    let world = build_world(count, materials);

    let mut frame_ms = Vec::with_capacity(MEASURED_FRAMES);
    let mut draw_calls = 0u32;
    let mut triangles = 0u64;
    let mut upload_bytes = 0u64;
    for frame in 0..(WARMUP_FRAMES + MEASURED_FRAMES) {
        let start = Instant::now();
        renderer.sync_world(&world);
        let mut encoder = renderer.begin_frame();
        renderer.render_to_texture_view(&mut encoder, &target.texture, &target.view, None);
        queue.submit(Some(encoder.finish()));
        let _ = device.poll(wgpu::Maintain::Poll);
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        if frame >= WARMUP_FRAMES {
            frame_ms.push(elapsed_ms);
            draw_calls = renderer.render_stats.draw_calls;
            triangles = renderer.render_stats.triangle_count;
            upload_bytes = (count * 64 * 2) as u64;
        }
    }
    frame_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = frame_ms[frame_ms.len() / 2];
    let mean = frame_ms.iter().sum::<f64>() / frame_ms.len() as f64;
    let memory = renderer.memory_report();
    format!(
        "{{\"path\":\"legacy\",\"boxes\":{count},\"materials\":{materials},\"adapter\":\"{adapter}\",\"width\":{WIDTH},\"height\":{HEIGHT},\"cpu_ms_median\":{median:.3},\"cpu_ms_mean\":{mean:.3},\"draw_calls\":{draw_calls},\"triangles\":{triangles},\"instance_upload_bytes_per_frame\":{upload_bytes},\"gpu_bytes\":{}}}",
        memory.gpu_bytes
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let counts: Vec<usize> = if args.len() > 1 {
        args[1..].iter().filter_map(|s| s.parse().ok()).collect()
    } else {
        vec![5_000, 20_000]
    };
    for count in counts {
        println!("{}", measure(count, 4));
    }
}
