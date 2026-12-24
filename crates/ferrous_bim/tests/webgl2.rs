//! WebGL2 compatibility checks: every BIM shader must translate to GLSL ES
//! 3.00 and all pipelines must build with WebGL2-level device limits.

use std::sync::Arc;

use naga::back::glsl;
use naga::valid::{Capabilities, ValidationFlags, Validator};

#[test]
fn shaders_translate_to_glsl_es_300() {
    for (name, code) in ferrous_bim::shaders::shader_sources() {
        let module = naga::front::wgsl::parse_str(code)
            .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(code)));
        let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(
            !module.entry_points.is_empty(),
            "{name} has no entry points"
        );
        for entry in &module.entry_points {
            let options = glsl::Options {
                version: glsl::Version::Embedded {
                    version: 300,
                    is_webgl: true,
                },
                ..Default::default()
            };
            let pipeline = glsl::PipelineOptions {
                shader_stage: entry.stage,
                entry_point: entry.name.clone(),
                multiview: None,
            };
            let mut out = String::new();
            glsl::Writer::new(
                &mut out,
                &module,
                &info,
                &options,
                &pipeline,
                Default::default(),
            )
            .and_then(|mut writer| writer.write())
            .unwrap_or_else(|e| panic!("{name}/{}: {e}", entry.name));
            assert!(out.contains("void main()"), "{name}/{}", entry.name);
        }
    }
}

#[test]
fn pipelines_build_with_downlevel_webgl2_limits() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        ..Default::default()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))
    .or_else(|| {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: true,
        }))
    });
    let Some(adapter) = adapter else {
        return;
    };
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("BIM WebGL2 limits test device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_webgl2_defaults(),
            memory_hints: wgpu::MemoryHints::default(),
        },
        None,
    ))
    .expect("adapter must accept downlevel WebGL2 limits");
    let device = Arc::new(device);
    let queue = Arc::new(queue);
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let _renderer = ferrous_bim::BimRenderer::new(
        device.clone(),
        queue.clone(),
        wgpu::TextureFormat::Rgba8UnormSrgb,
        128,
        128,
    );
    let error = pollster::block_on(device.pop_error_scope());
    assert!(
        error.is_none(),
        "BIM pipelines failed WebGL2 limits: {error:?}"
    );
}
