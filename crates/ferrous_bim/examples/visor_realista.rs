//! Realistic look capture: a cut wall corner on its footing with bars sticking
//! out. Usage: visor_realista [dir] [frames]. Prints the time per frame.

use std::fs::File;
use std::io::BufWriter;
use std::time::Instant;

use ferrous_bim::headless::BimHarness;
use ferrous_bim::{
    BimCamera, BimMaterial, BimMesh, BimScene, ClipPlane, Finish, LocalOrigin, StudioLook,
};
use ferrous_core::sweep::TubeParams;
use glam::{Quat, Vec3};

fn surface(color: [f32; 3], metallic: f32, roughness: f32, finish: Finish) -> BimMaterial {
    BimMaterial {
        base_color: [color[0], color[1], color[2], 1.0],
        metallic,
        roughness,
        finish,
        ..Default::default()
    }
}

struct Bars<'a> {
    scene: &'a mut BimScene,
    material: u32,
    next: u64,
}

impl Bars<'_> {
    fn add(&mut self, points: &[Vec3], radius: f32) {
        let params = TubeParams {
            radius,
            bend_radius: radius * 6.0,
            radial_segments: 14,
            bend_segments: 6,
            caps: true,
        };
        let mesh = self.scene.add_mesh(BimMesh::tube(points, &params));
        self.scene
            .add_element(
                self.next,
                mesh,
                [0.0; 3],
                Vec3::ONE,
                Quat::IDENTITY,
                self.material,
            )
            .unwrap();
        self.scene.set_element_clipped(self.next, false);
        self.next += 1;
    }
}

fn scene() -> BimScene {
    let mut scene = BimScene::new(LocalOrigin::default());
    let concrete = scene.add_material(surface(
        [0.37, 0.36, 0.34],
        0.0,
        0.88,
        Finish {
            grain_m: 0.45,
            mottling: 0.5,
            relief: 0.7,
            rib_pitch_m: 0.0,
        },
    ));
    let steel = scene.add_material(surface(
        [0.36, 0.27, 0.21],
        0.55,
        0.5,
        Finish {
            grain_m: 0.12,
            mottling: 0.55,
            relief: 0.3,
            rib_pitch_m: 0.009,
        },
    ));
    scene
        .add_box_local(
            1,
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.2, 1.0, 0.1),
            concrete,
        )
        .unwrap();
    scene
        .add_box_local(
            2,
            Vec3::new(0.0, -0.2, 0.0),
            Vec3::new(1.4, 0.2, 0.4),
            concrete,
        )
        .unwrap();
    let mut bars = Bars {
        scene: &mut scene,
        material: steel,
        next: 10,
    };
    for z in [-0.065_f32, 0.065] {
        for i in 0..12 {
            let x = -1.1 + i as f32 * 0.2;
            bars.add(&[Vec3::new(x, -0.32, z), Vec3::new(x, 1.96, z)], 0.006);
        }
        for i in 0..9 {
            let y = 0.12 + i as f32 * 0.22;
            bars.add(
                &[
                    Vec3::new(-1.16, y, z * 0.82),
                    Vec3::new(1.16, y, z * 0.82),
                    Vec3::new(1.16, y, -z * 0.2),
                ],
                0.005,
            );
        }
    }
    scene
}

fn capture(
    path: &str,
    harness: &mut BimHarness,
    scene: &mut BimScene,
    camera: &BimCamera,
    frames: u32,
) {
    let core = camera.to_core_camera();
    let start = Instant::now();
    for _ in 0..frames {
        let mut encoder = harness
            .context
            .device
            .create_command_encoder(&Default::default());
        harness.renderer.render_studio(
            &mut encoder,
            &harness.target.view,
            scene,
            &core,
            harness.clear_color,
        );
        harness.context.queue.submit(Some(encoder.finish()));
        let _ = harness.context.device.poll(wgpu::Maintain::Wait);
    }
    println!(
        "{path}: {:.1} ms por cuadro",
        start.elapsed().as_secs_f64() * 1000.0 / f64::from(frames)
    );
    let mut pixels = Vec::new();
    harness.read_pixels_into(&mut pixels).unwrap();
    let mut png = png::Encoder::new(
        BufWriter::new(File::create(path).unwrap()),
        harness.width,
        harness.height,
    );
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().unwrap_or_else(|| "tmp/visor-realista".into());
    let frames: u32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(64);
    std::fs::create_dir_all(&dir).unwrap();
    let mut harness = BimHarness::new(1200, 750).unwrap();
    harness
        .renderer
        .set_studio(Some(StudioLook::default()), &harness.context.adapter)
        .unwrap();
    harness
        .renderer
        .set_clip_planes(&[ClipPlane::new(Vec3::X, Vec3::new(0.25, 0.0, 0.0))]);
    harness.set_clear_color(wgpu::Color {
        r: 0.86,
        g: 0.80,
        b: 0.68,
        a: 1.0,
    });
    let mut scene = scene();
    let (min, max) = scene.local_bounds().unwrap();
    let (low, high) = harness.renderer.studio_bounds((min, max));
    let mut camera = BimCamera::new(1200.0 / 750.0);
    camera.orbit(-0.12, 0.02);
    camera.frame_box(min, max);
    camera.zoom_at_pixel(
        glam::Vec2::new(600.0, 375.0),
        glam::Vec2::new(1200.0, 750.0),
        0.8,
    );
    camera.fit_depth(low, high);
    capture(
        &format!("{dir}/moviendo.png"),
        &mut harness,
        &mut scene,
        &camera,
        1,
    );
    capture(
        &format!("{dir}/quieta.png"),
        &mut harness,
        &mut scene,
        &camera,
        frames,
    );
    camera.set_target(Vec3::new(0.25, 0.7, 0.0));
    camera.set_distance(1.1);
    camera.fit_depth(low, high);
    capture(
        &format!("{dir}/cerca.png"),
        &mut harness,
        &mut scene,
        &camera,
        frames,
    );
}
