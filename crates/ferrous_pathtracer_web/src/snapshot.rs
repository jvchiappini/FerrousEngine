//! Reads the finished picture back from the GPU, for the PDF.
//!
//! The canvas is not a reliable source: some browsers empty it after showing it.

use ferrous_pathtracer::PathTracer;

/// Picture as RGBA bytes, first row on top.
pub async fn read(device: &wgpu::Device, queue: &wgpu::Queue, tracer: &PathTracer, format: wgpu::TextureFormat, (w, h): (u32, u32)) -> Result<Vec<u8>, String> {
    let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("snapshot"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let usage = wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("snapshot"), size: u64::from(row) * u64::from(h), usage, mapped_at_creation: false });
    let mut encoder = device.create_command_encoder(&Default::default());
    tracer.resolve(device, &mut encoder, &texture.create_view(&Default::default()));
    let layout = wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) };
    encoder.copy_texture_to_buffer(texture.as_image_copy(), wgpu::ImageCopyBuffer { buffer: &buffer, layout }, size);
    queue.submit([encoder.finish()]);

    let (send, receive) = futures_channel::oneshot::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = send.send(r);
    });
    device.poll(wgpu::Maintain::Wait);
    receive.await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let data = buffer.slice(..).get_mapped_range();
    Ok(rgba(&data, (w * 4) as usize, row as usize, format))
}

fn rgba(data: &[u8], used: usize, row: usize, format: wgpu::TextureFormat) -> Vec<u8> {
    let swapped = matches!(format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
    let mut out: Vec<u8> = data.chunks(row).flat_map(|line| line[..used].iter().copied()).collect();
    if swapped {
        out.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::rgba;

    #[test]
    fn drops_the_padding_and_puts_red_first() {
        let data = [3, 2, 1, 255, 0, 0, 6, 5, 4, 255, 0, 0];
        assert_eq!(rgba(&data, 4, 6, wgpu::TextureFormat::Bgra8Unorm), [1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(rgba(&data, 4, 6, wgpu::TextureFormat::Rgba8Unorm), [3, 2, 1, 255, 6, 5, 4, 255]);
    }
}
