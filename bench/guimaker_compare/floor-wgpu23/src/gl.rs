mod common;

fn main() {
    common::run(wgpu::Backends::GL, "floor-wgpu23-gl", "gl");
}
