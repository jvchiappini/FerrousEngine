mod common;

fn main() {
    common::run(wgpu::Backends::DX12, "floor-wgpu22-dx12", "dx12");
}
