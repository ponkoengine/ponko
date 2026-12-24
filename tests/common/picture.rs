//! What a game draws, pixel by pixel, on a GPU without a window (feature
//! `embed`).
#![allow(dead_code)] // Not every test file uses all of it.

use ponko::embed::{self, Embedded, Gpu, wgpu};
use ponko::prelude::*;

/// The host's device; `None`, after saying so, on a machine without a GPU
/// (a failure where `PONKO_REQUIRE_GPU` is set).
pub fn gpu() -> Option<(wgpu::Device, wgpu::Queue, Gpu)> {
    let gpu = open();
    if gpu.is_none() {
        let required = std::env::var("PONKO_REQUIRE_GPU").is_ok_and(|v| !v.is_empty() && v != "0");
        assert!(!required, "no GPU, and PONKO_REQUIRE_GPU is set");
        eprintln!("render test SKIPPED [embed]: no GPU");
    }
    gpu
}

fn open() -> Option<(wgpu::Device, wgpu::Queue, Gpu)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&embed::device_descriptor(&adapter))).ok()?;
    Some((device.clone(), queue.clone(), Gpu::new(adapter, device, queue)))
}

/// The last frame, row by row from the top.
pub struct Picture {
    pub size: UVec2,
    pub pixels: Vec<[u8; 4]>,
}

impl Picture {
    pub fn at(&self, x: u32, y: u32) -> [u8; 4] {
        self.pixels[(y * self.size.x + x) as usize]
    }

    pub fn middle(&self) -> [u8; 4] {
        self.at(self.size.x / 2, self.size.y / 2)
    }
}

pub fn picture(game: &Embedded, device: &wgpu::Device, queue: &wgpu::Queue) -> Picture {
    read(game.texture().expect("a frame was drawn"), device, queue)
}

pub fn read(texture: &wgpu::Texture, device: &wgpu::Device, queue: &wgpu::Queue) -> Picture {
    let size = uvec2(texture.width(), texture.height());
    let row = (size.x * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * size.y),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let to = wgpu::TexelCopyBufferInfo {
        buffer: &buffer,
        layout: wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(row),
            rows_per_image: None,
        },
    };
    encoder.copy_texture_to_buffer(texture.as_image_copy(), to, texture.size());
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap();
    let pixels = bytes
        .chunks_exact(row as usize)
        .flat_map(|r| r[..size.x as usize * 4].chunks_exact(4))
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect();
    Picture { size, pixels }
}
