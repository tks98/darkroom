//! Cross-platform GPU compute backend via `wgpu` (Metal on macOS, DX12 on Windows, Vulkan on Windows/Linux).

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::calib::BayerPattern;
use crate::error::{Result, StageError};
use crate::register::{Canvas, Homography};
use crate::stack::{source_band_for_strip, Interp};
use rayon::prelude::*;

/// Rows above and below each source band also uploaded, so debayer reads near the band edge
/// see real rows (the band itself is already padded by 6 rows for the warp).
const CFA_MARGIN: usize = 8;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DebayerParams {
    src_w: u32,
    src_h: u32,
    band_y0: u32,
    band_h: u32,
    bayer: u32,
    cfa_y0: u32,
    cfa_h: u32,
    _pad2: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WarpParams {
    src_w: u32,
    src_h: u32,
    band_y0: u32,
    band_h: u32,
    out_w: u32,
    strip_h: u32,
    y0: u32,
    interp: u32,
    ox: i32,
    oy: i32,
    frame_offset: u32,
    _pad0: u32,
    h00: f32, h01: f32, h02: f32, _p1: f32,
    h10: f32, h11: f32, h12: f32, _p2: f32,
    h20: f32, h21: f32, h22: f32, _p3: f32,
    scale_r: f32, scale_g: f32, scale_b: f32, _p4: f32,
    offset_r: f32, offset_g: f32, offset_b: f32, _p5: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct StackParams {
    n_frames: u32,
    n_pixels: u32,
    sigma_low: f32,
    sigma_high: f32,
    max_iters: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

pub struct GpuStacker {
    pub adapter_name: String,
    pub backend_name: String,
    pub max_storage_binding: u64,
    offset_align: u64,
    max_buffer: u64,
    device: wgpu::Device,
    queue: wgpu::Queue,
    p1_pipeline: wgpu::ComputePipeline,
    p2_pipeline: wgpu::ComputePipeline,
    warp_pipeline: wgpu::ComputePipeline,
    stack_pipeline: wgpu::ComputePipeline,
}

/// Probe whether a hardware GPU adapter is available (used by `darkroom doctor`).
pub fn probe_gpu() -> Option<(String, String)> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))?;
    let info = adapter.get_info();
    Some((info.name, format!("{:?}", info.backend)))
}

impl GpuStacker {
    pub fn try_new() -> Result<Self> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| StageError::new("no hardware GPU adapter found via wgpu"))?;

        let info = adapter.get_info();
        let adapter_limits = adapter.limits();
        let req_limits = wgpu::Limits {
            max_storage_buffer_binding_size: adapter_limits.max_storage_buffer_binding_size,
            max_buffer_size: adapter_limits.max_buffer_size,
            ..wgpu::Limits::default()
        };

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("darkroom-wgpu"),
                required_features: wgpu::Features::empty(),
                required_limits: req_limits,
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .map_err(|e| StageError::new(format!("wgpu request_device failed: {e}")))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("stack.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/stack.wgsl").into()),
        });

        let p1_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("rcd_green_band"),
            layout: None,
            module: &shader,
            entry_point: Some("rcd_green_band"),
            compilation_options: Default::default(),
            cache: None,
        });
        let p2_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("rcd_chroma_band"),
            layout: None,
            module: &shader,
            entry_point: Some("rcd_chroma_band"),
            compilation_options: Default::default(),
            cache: None,
        });
        let warp_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("warp_rgb_frame"),
            layout: None,
            module: &shader,
            entry_point: Some("warp_rgb_frame"),
            compilation_options: Default::default(),
            cache: None,
        });
        let stack_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("winsorized_stack_strip"),
            layout: None,
            module: &shader,
            entry_point: Some("winsorized_stack_strip"),
            compilation_options: Default::default(),
            cache: None,
        });

        Ok(Self {
            adapter_name: info.name,
            backend_name: format!("{:?}", info.backend),
            max_storage_binding: adapter_limits.max_storage_buffer_binding_size as u64,
            offset_align: device.limits().min_storage_buffer_offset_alignment as u64,
            max_buffer: adapter_limits.max_buffer_size,
            device,
            queue,
            p1_pipeline,
            p2_pipeline,
            warp_pipeline,
            stack_pipeline,
        })
    }

    pub fn label(&self) -> String {
        format!("wgpu {} ({})", self.backend_name, self.adapter_name)
    }

    /// Stack the kept frames in horizontal output strips on the GPU. For each strip only the
    /// source rows each frame maps onto it (plus a margin) are uploaded, in groups that fit
    /// one buffer, so GPU memory use does not grow with the number of frames.
    #[allow(clippy::too_many_arguments)]
    pub fn stack_all_strips(
        &self,
        frames: &crate::framestore::FrameStore,
        src_w: usize,
        src_h: usize,
        bayer: BayerPattern,
        interp: Interp,
        canvas: Canvas,
        homographies: &[Homography],
        scales: &[[f32; 3]],
        offsets: &[[f32; 3]],
        weights: &[f32],
        sigma_low: f32,
        sigma_high: f32,
    ) -> Result<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        // Any allocation or validation failure must stop the stack: on Apple silicon an
        // allocation that does not fit fails without a panic and leaves buffers reading zeros.
        self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let result = self.stack_strips_inner(
            frames, src_w, src_h, bayer, interp, canvas, homographies, scales, offsets, weights,
            sigma_low, sigma_high,
        );
        let validation = pollster::block_on(self.device.pop_error_scope());
        let oom = pollster::block_on(self.device.pop_error_scope());
        if let Some(e) = oom {
            return Err(StageError::new(format!("GPU out of memory while stacking: {e}")));
        }
        if let Some(e) = validation {
            return Err(StageError::new(format!("GPU error while stacking: {e}")));
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn stack_strips_inner(
        &self,
        frames: &crate::framestore::FrameStore,
        src_w: usize,
        src_h: usize,
        bayer: BayerPattern,
        interp: Interp,
        canvas: Canvas,
        homographies: &[Homography],
        scales: &[[f32; 3]],
        offsets: &[[f32; 3]],
        weights: &[f32],
        sigma_low: f32,
        sigma_high: f32,
    ) -> Result<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let n_frames = frames.len();
        let out_w = canvas.width;
        let out_h = canvas.height;
        let npix_total = out_w * out_h;

        // Size strips so strip_all_buf stays within 1 GB, half of max_storage_binding and
        // max_buffer. Each strip debayers a source window of every frame that is tens of rows
        // taller than the strip, so short strips repeat most of that work: with 1,178 frames a
        // 256 MB cap gave 7-row strips and debayered every row about five times.
        let max_strip_bytes =
            (1usize << 30).min(self.max_storage_binding as usize / 2).min(self.max_buffer as usize);
        let bytes_per_row = (n_frames * out_w * 16).max(1);
        let strip_h_max = (max_strip_bytes / bytes_per_row).clamp(1, 256).min(out_h);

        let max_strip_pix = strip_h_max * out_w;
        let strip_all_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("strip_all"),
            size: (n_frames * max_strip_pix * 16) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });

        // Reusable per-frame band buffers (sized up to full src_h if needed, usually small)
        let mut band_cap_rows = (strip_h_max + 32).min(src_h);
        let mut green_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("green_band"),
            size: (src_w * band_cap_rows * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let mut rgb_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rgb_band"),
            size: (src_w * band_cap_rows * 16) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });

        // Row windows of the CFA frames, uploaded per strip in groups of at most this size
        let cfa_cap: u64 = (512u64 << 20).min(self.max_buffer).min(self.max_storage_binding);
        let mut cfa_buf_size: u64 = 0;
        let mut cfa_buf: Option<wgpu::Buffer> = None;

        let weights_buf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("weights"),
                contents: bytemuck::cast_slice(weights),
                usage: wgpu::BufferUsages::STORAGE,
            });

        let out_r_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("out_r"),
            size: (max_strip_pix * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let out_g_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("out_g"),
            size: (max_strip_pix * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let out_b_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("out_b"),
            size: (max_strip_pix * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });

        let stage_r = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("stage_r"),
            size: (max_strip_pix * 4) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let stage_g = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("stage_g"),
            size: (max_strip_pix * 4) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let stage_b = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("stage_b"),
            size: (max_strip_pix * 4) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let p1_bgl = self.p1_pipeline.get_bind_group_layout(0);
        let p2_bgl = self.p2_pipeline.get_bind_group_layout(0);
        let warp_bgl = self.warp_pipeline.get_bind_group_layout(0);
        let stack_bgl = self.stack_pipeline.get_bind_group_layout(0);

        let mut out_r = vec![0.0f32; npix_total];
        let mut out_g = vec![0.0f32; npix_total];
        let mut out_b = vec![0.0f32; npix_total];

        let mut y0 = 0usize;
        while y0 < out_h {
            let strip_h = strip_h_max.min(out_h - y0);
            let n_pixels = strip_h * out_w;

            // Check max band height needed across frames for this strip
            let mut max_bh = 0usize;
            let bands: Vec<(usize, usize)> = homographies
                .iter()
                .map(|h| {
                    let b = source_band_for_strip(src_h, canvas, y0, strip_h, h);
                    if b.1 > max_bh {
                        max_bh = b.1;
                    }
                    b
                })
                .collect();
            if max_bh > band_cap_rows {
                band_cap_rows = max_bh.min(src_h);
                green_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("green_band"),
                    size: (src_w * band_cap_rows * 4) as u64,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                });
                rgb_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("rgb_band"),
                    size: (src_w * band_cap_rows * 16) as u64,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                });
            }

            // Source rows held for each frame: the band plus a margin, so every CFA read of
            // the debayer lands on a real row exactly as it would in the full frame.
            let windows: Vec<(usize, usize)> = bands
                .iter()
                .map(|&(by0, bh)| {
                    let lo = by0.saturating_sub(CFA_MARGIN);
                    let hi = (by0 + bh + CFA_MARGIN).min(src_h);
                    (lo, hi - lo)
                })
                .collect();
            let align = self.offset_align.max(4);
            let mut f0 = 0usize;
            while f0 < n_frames {
                // One group: consecutive frames whose windows fit the CFA buffer
                let mut group: Vec<(usize, u64, u64)> = Vec::new(); // (frame, offset, bytes)
                let mut used: u64 = 0;
                let mut f = f0;
                while f < n_frames {
                    let nb = ((src_w * windows[f].1 * 2) as u64).div_ceil(4) * 4;
                    let start = used.div_ceil(align) * align;
                    if !group.is_empty() && start + nb > cfa_cap {
                        break;
                    }
                    group.push((f, start, nb));
                    used = start + nb;
                    f += 1;
                }
                if used > cfa_buf_size || cfa_buf.is_none() {
                    cfa_buf_size = used.max(cfa_buf_size);
                    cfa_buf = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("cfa_windows"),
                        size: cfa_buf_size,
                        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }));
                }
                let cfa = cfa_buf.as_ref().expect("cfa buffer");
                let rows: Vec<Result<Vec<u16>>> = group
                    .par_iter()
                    .map(|&(fi, _, _)| frames.read_rows(fi, windows[fi].0, windows[fi].1))
                    .collect();
                let mut staging = vec![0u8; used as usize];
                for (&(_, start, _), r) in group.iter().zip(rows) {
                    let r = r?;
                    let bytes: &[u8] = bytemuck::cast_slice(&r);
                    staging[start as usize..start as usize + bytes.len()].copy_from_slice(bytes);
                }
                self.queue.write_buffer(cfa, 0, &staging);
                drop(staging);

                let mut frame_bgs = Vec::with_capacity(group.len());
                for &(f, start, nb) in &group {
                    let (band_y0, band_h) = bands[f];
                    let dp = DebayerParams {
                        src_w: src_w as u32,
                        src_h: src_h as u32,
                        band_y0: band_y0 as u32,
                        band_h: band_h as u32,
                        bayer: bayer.as_u32(),
                        cfa_y0: windows[f].0 as u32,
                        cfa_h: windows[f].1 as u32,
                        _pad2: 0,
                    };
                    let dp_buf = self
                        .device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("dp"),
                            contents: bytemuck::bytes_of(&dp),
                            usage: wgpu::BufferUsages::UNIFORM,
                        });

                    let h = &homographies[f].m;
                    let wp = WarpParams {
                        src_w: src_w as u32,
                        src_h: src_h as u32,
                        band_y0: band_y0 as u32,
                        band_h: band_h as u32,
                        out_w: out_w as u32,
                        strip_h: strip_h as u32,
                        y0: y0 as u32,
                        interp: interp as u32,
                        ox: canvas.ox,
                        oy: canvas.oy,
                        frame_offset: (f * n_pixels) as u32,
                        _pad0: 0,
                        h00: h[0] as f32, h01: h[1] as f32, h02: h[2] as f32, _p1: 0.0,
                        h10: h[3] as f32, h11: h[4] as f32, h12: h[5] as f32, _p2: 0.0,
                        h20: h[6] as f32, h21: h[7] as f32, h22: h[8] as f32, _p3: 0.0,
                        scale_r: scales[f][0], scale_g: scales[f][1], scale_b: scales[f][2], _p4: 0.0,
                        offset_r: offsets[f][0], offset_g: offsets[f][1], offset_b: offsets[f][2], _p5: 0.0,
                    };
                    let wp_buf = self
                        .device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("wp"),
                            contents: bytemuck::bytes_of(&wp),
                            usage: wgpu::BufferUsages::UNIFORM,
                        });
                    let cfa_slice = wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: cfa,
                        offset: start,
                        size: std::num::NonZeroU64::new(nb),
                    });
                    let p1_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("p1_bg"),
                        layout: &p1_bgl,
                        entries: &[
                            wgpu::BindGroupEntry { binding: 0, resource: cfa_slice.clone() },
                            wgpu::BindGroupEntry { binding: 1, resource: green_buf.as_entire_binding() },
                            wgpu::BindGroupEntry { binding: 2, resource: dp_buf.as_entire_binding() },
                        ],
                    });
                    let p2_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("p2_bg"),
                        layout: &p2_bgl,
                        entries: &[
                            wgpu::BindGroupEntry { binding: 0, resource: cfa_slice },
                            wgpu::BindGroupEntry { binding: 1, resource: green_buf.as_entire_binding() },
                            wgpu::BindGroupEntry { binding: 2, resource: rgb_buf.as_entire_binding() },
                            wgpu::BindGroupEntry { binding: 3, resource: dp_buf.as_entire_binding() },
                        ],
                    });
                    let warp_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("warp_bg"),
                        layout: &warp_bgl,
                        entries: &[
                            wgpu::BindGroupEntry { binding: 0, resource: rgb_buf.as_entire_binding() },
                            wgpu::BindGroupEntry { binding: 1, resource: strip_all_buf.as_entire_binding() },
                            wgpu::BindGroupEntry { binding: 2, resource: wp_buf.as_entire_binding() },
                        ],
                    });
                    frame_bgs.push((band_h, p1_bg, p2_bg, warp_bg));
                }

                let mut encoder = self
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("strip_frames") });
                {
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("strip_frames_pass"),
                        timestamp_writes: None,
                    });
                    for &(band_h, ref p1_bg, ref p2_bg, ref warp_bg) in &frame_bgs {
                        pass.set_pipeline(&self.p1_pipeline);
                        pass.set_bind_group(0, p1_bg, &[]);
                        pass.dispatch_workgroups((src_w as u32).div_ceil(16), (band_h as u32).div_ceil(16), 1);
                        pass.set_pipeline(&self.p2_pipeline);
                        pass.set_bind_group(0, p2_bg, &[]);
                        pass.dispatch_workgroups((src_w as u32).div_ceil(16), (band_h as u32).div_ceil(16), 1);
                        pass.set_pipeline(&self.warp_pipeline);
                        pass.set_bind_group(0, warp_bg, &[]);
                        pass.dispatch_workgroups((out_w as u32).div_ceil(16), (strip_h as u32).div_ceil(16), 1);
                    }
                }
                self.queue.submit(Some(encoder.finish()));
                f0 = f;
            }

            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("strip_stack") });
            let sp = StackParams {
                n_frames: n_frames as u32,
                n_pixels: n_pixels as u32,
                sigma_low,
                sigma_high,
                max_iters: 10,
                _pad0: 0,
                _pad1: 0,
                _pad2: 0,
            };
            let sp_buf = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("sp"),
                    contents: bytemuck::bytes_of(&sp),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let stack_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("stack_bg"),
                layout: &stack_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: strip_all_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: weights_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: out_r_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: out_g_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: out_b_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: sp_buf.as_entire_binding() },
                ],
            });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("winsorized_pass"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.stack_pipeline);
                pass.set_bind_group(0, &stack_bg, &[]);
                pass.dispatch_workgroups((n_pixels as u32).div_ceil(256), 1, 1);
            }

            let copy_bytes = (n_pixels * 4) as u64;
            encoder.copy_buffer_to_buffer(&out_r_buf, 0, &stage_r, 0, copy_bytes);
            encoder.copy_buffer_to_buffer(&out_g_buf, 0, &stage_g, 0, copy_bytes);
            encoder.copy_buffer_to_buffer(&out_b_buf, 0, &stage_b, 0, copy_bytes);

            self.queue.submit(Some(encoder.finish()));

            // Map staging buffers and read back
            let read_back = |stage: &wgpu::Buffer, dst: &mut [f32]| -> Result<()> {
                let slice = stage.slice(0..copy_bytes);
                let (tx, rx) = std::sync::mpsc::channel();
                slice.map_async(wgpu::MapMode::Read, move |res| {
                    let _ = tx.send(res);
                });
                self.device.poll(wgpu::Maintain::Wait);
                rx.recv()
                    .map_err(|e| StageError::new(format!("wgpu map recv failed: {e}")))?
                    .map_err(|e| StageError::new(format!("wgpu map failed: {e:?}")))?;
                {
                    let view = slice.get_mapped_range();
                    dst.copy_from_slice(bytemuck::cast_slice(&view));
                }
                stage.unmap();
                Ok(())
            };

            let off = y0 * out_w;
            read_back(&stage_r, &mut out_r[off..off + n_pixels])?;
            read_back(&stage_g, &mut out_g[off..off + n_pixels])?;
            read_back(&stage_b, &mut out_b[off..off + n_pixels])?;

            y0 += strip_h;
        }

        Ok((out_r, out_g, out_b))
    }
}
