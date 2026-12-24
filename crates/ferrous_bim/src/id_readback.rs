//! Non-blocking GPU id-buffer readback.
//!
//! One-pixel copies go through a small ring of persistent `MAP_READ` staging
//! buffers. `request` submits the copy and queues `map_async`; `poll` calls
//! `device.poll(Maintain::Poll)` and reads the result once the callback fires.
//! There is no `Maintain::Wait`/blocking read anywhere, so the same path works
//! in a WebGPU browser event loop.

use std::sync::mpsc::{Receiver, TryRecvError};

/// Maximum one-pixel staging slots in flight at once.
pub const DEFAULT_PICK_SLOTS: usize = 3;

/// Errors from requesting or completing a pick readback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickError {
    /// Pixel coordinates outside the id texture.
    OutOfBounds {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    /// Every readback slot is still in flight.
    Busy,
    /// `map_async` failed.
    MapFailed(String),
    /// The map callback channel closed (device lost?).
    ChannelClosed,
}

impl std::fmt::Display for PickError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OutOfBounds {
                x,
                y,
                width,
                height,
            } => {
                write!(
                    f,
                    "pick ({x}, {y}) is outside the {width}x{height} id buffer"
                )
            }
            Self::Busy => write!(f, "all pick readback slots are in flight"),
            Self::MapFailed(m) => write!(f, "pick readback map failed: {m}"),
            Self::ChannelClosed => write!(f, "pick readback channel closed"),
        }
    }
}

impl std::error::Error for PickError {}

struct Slot {
    buffer: wgpu::Buffer,
    in_flight: bool,
}

struct Pending {
    slot: usize,
    x: u32,
    y: u32,
    rx: Receiver<Result<(), wgpu::BufferAsyncError>>,
}

/// Ring of persistent staging buffers for asynchronous one-pixel reads.
pub struct IdReadback {
    slots: Vec<Slot>,
    pending: Vec<Pending>,
    next_slot: usize,
}

impl IdReadback {
    pub fn new(device: &wgpu::Device, slot_count: usize) -> Self {
        let count = slot_count.max(2);
        let mut slots = Vec::with_capacity(count);
        for index in 0..count {
            let label = format!("BIM pick staging {index}");
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(&label),
                size: wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            slots.push(Slot {
                buffer,
                in_flight: false,
            });
        }
        Self {
            slots,
            pending: Vec::new(),
            next_slot: 0,
        }
    }

    /// Number of requests waiting for their GPU map callback.
    pub fn in_flight(&self) -> usize {
        self.pending.len()
    }

    /// Submits a 1×1 copy from `id_texture` and queues its async map.
    pub fn request(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id_texture: &wgpu::Texture,
        pixel: [u32; 2],
        size: [u32; 2],
    ) -> Result<(), PickError> {
        let [x, y] = pixel;
        let [width, height] = size;
        if x >= width || y >= height {
            return Err(PickError::OutOfBounds {
                x,
                y,
                width,
                height,
            });
        }
        let count = self.slots.len();
        let mut chosen = None;
        for offset in 0..count {
            let index = (self.next_slot + offset) % count;
            if !self.slots[index].in_flight {
                chosen = Some(index);
                break;
            }
        }
        let Some(slot) = chosen else {
            return Err(PickError::Busy);
        };
        self.next_slot = (slot + 1) % count;
        self.slots[slot].in_flight = true;
        let buffer = &self.slots[slot].buffer;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("BIM pick copy"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: id_texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyBuffer {
                buffer,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.pending.push(Pending { slot, x, y, rx });
        Ok(())
    }

    /// Polls without blocking. Returns `None` while the oldest pick is still
    /// pending, or `Some(Ok(pick))` / `Some(Err(_))` once it completes.
    pub fn poll(&mut self, device: &wgpu::Device) -> Option<Result<u32, PickError>> {
        let _ = device.poll(wgpu::Maintain::Poll);
        let front = self.pending.first()?;
        match front.rx.try_recv() {
            Ok(Ok(())) => {
                let pending = self.pending.remove(0);
                let buffer = &self.slots[pending.slot].buffer;
                let slice = buffer.slice(..);
                let value = {
                    let mapped = slice.get_mapped_range();
                    let bytes = &mapped[0..4];
                    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
                };
                buffer.unmap();
                self.slots[pending.slot].in_flight = false;
                Some(Ok(value))
            }
            Ok(Err(err)) => {
                let pending = self.pending.remove(0);
                self.slots[pending.slot].buffer.unmap();
                self.slots[pending.slot].in_flight = false;
                Some(Err(PickError::MapFailed(err.to_string())))
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                let pending = self.pending.remove(0);
                self.slots[pending.slot].in_flight = false;
                Some(Err(PickError::ChannelClosed))
            }
        }
    }

    pub fn pending_coords(&self) -> Option<(u32, u32)> {
        self.pending.first().map(|p| (p.x, p.y))
    }
}
