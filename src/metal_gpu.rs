//! Native macOS Apple Silicon Metal compute backend (`#[cfg(target_os = "macos")]`).
//!
//! Uses `MTLResourceStorageModeShared` unified memory buffers directly with zero
//! staging-belt allocations, zero host->GPU blits, zero readback staging copies,
//! and native MSL `half` / `half4` threadgroup tiles and loads.

use std::ffi::c_void;

use bytemuck::{Pod, Zeroable};
use metal::{
    CommandBuffer, CommandQueue, ComputePipelineState, Device, MTLResourceOptions, MTLSize,
};
use rayon::prelude::*;

use crate::calib::BayerPattern;
use crate::error::{Result, StageError};
use crate::register::{Canvas, Homography};
use crate::stack::{source_band_for_strip, source_band_for_strip_scaled, Interp};

const CFA_MARGIN: usize = 8;
const BATCH_FRAMES: usize = 8;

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
    cfa_half_offset: u32,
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
    frame_idx: u32,
    n_frames: u32,
    h00: f32, h01: f32, h02: f32, _p1: f32,
    h10: f32, h11: f32, h12: f32, _p2: f32,
    h20: f32, h21: f32, h22: f32, _p3: f32,
    scale_r: f32, scale_g: f32, scale_b: f32, _p4: f32,
    offset_r: f32, offset_g: f32, offset_b: f32, feather_px: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BatchUniform {
    batch_start: u32,
    batch_len: u32,
    rgb_stride: u32,
    _pad: u32,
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

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DrizzleParams {
    src_w: u32,
    src_h: u32,
    cfa_y0: u32,
    cfa_h: u32,
    cfa_half_offset: u32,
    bayer: u32,
    out_w: u32,
    strip_h: u32,
    y0: u32,
    frame_idx: u32,
    n_frames: u32,
    _pad0: u32,
    ox: i32,
    oy: i32,
    inv_scale: f32,
    pixfrac: f32,
    h00: f32, h01: f32, h02: f32, _p1: f32,
    h10: f32, h11: f32, h12: f32, _p2: f32,
    h20: f32, h21: f32, h22: f32, _p3: f32,
    scale_r: f32, scale_g: f32, scale_b: f32, _p4: f32,
    offset_r: f32, offset_g: f32, offset_b: f32, _p5: f32,
}

pub struct MetalStacker {
    device: Device,
    queue: CommandQueue,
    device_name: String,
    max_buffer: u64,
    debayer_pso: ComputePipelineState,
    warp_pso: ComputePipelineState,
    stack_pso: ComputePipelineState,
    drizzle_pso: ComputePipelineState,
    drizzle_stack_pso: ComputePipelineState,
}

impl MetalStacker {
    pub fn try_new() -> Result<Self> {
        let device = Device::system_default()
            .ok_or_else(|| StageError::new("no Metal GPU device available"))?;
        let device_name = device.name().to_string();
        let max_buffer = device.max_buffer_length();
        let queue = device.new_command_queue();

        let opts = metal::CompileOptions::new();
        let lib = device
            .new_library_with_source(include_str!("../shaders/stack.metal"), &opts)
            .map_err(|e| StageError::new(format!("Metal shader compile failed: {e}")))?;

        let make_pso = |name: &str| -> Result<ComputePipelineState> {
            let func = lib
                .get_function(name, None)
                .map_err(|e| StageError::new(format!("Metal function {name} missing: {e}")))?;
            device
                .new_compute_pipeline_state_with_function(&func)
                .map_err(|e| StageError::new(format!("Metal PSO {name} failed: {e}")))
        };

        Ok(Self {
            debayer_pso: make_pso("rcd_debayer_batch")?,
            warp_pso: make_pso("warp_rgb_batch")?,
            stack_pso: make_pso("winsorized_stack_strip")?,
            drizzle_pso: make_pso("drizzle_cfa_batch")?,
            drizzle_stack_pso: make_pso("drizzle_stack_strip")?,
            device,
            queue,
            device_name,
            max_buffer,
        })
    }

    pub fn label(&self) -> String {
        format!("Metal UMA ({})", self.device_name)
    }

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
        feather_px: f32,
    ) -> Result<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let n_frames = frames.len();
        let out_w = canvas.width;
        let out_h = canvas.height;
        let npix_total = out_w * out_h;

        let max_strip_bytes = (1usize << 30).min((self.max_buffer as usize) / 2);
        let bytes_per_row = (n_frames * out_w * 8).max(1);
        let strip_h_max = (max_strip_bytes / bytes_per_row).clamp(1, 256).min(out_h);

        let max_strip_pix = strip_h_max * out_w;
        let max_tiles = max_strip_pix.div_ceil(32);
        let strip_all_bytes = (max_tiles * 32 * n_frames * 8) as u64;
        let strip_all_buf = self
            .device
            .new_buffer(strip_all_bytes, MTLResourceOptions::StorageModePrivate);

        let weights_buf = self.device.new_buffer_with_data(
            weights.as_ptr() as *const c_void,
            std::mem::size_of_val(weights) as u64,
            MTLResourceOptions::StorageModeShared,
        );

        let out_bytes = (max_strip_pix * 4) as u64;
        let out_r_bufs = [
            self.device.new_buffer(out_bytes, MTLResourceOptions::StorageModeShared),
            self.device.new_buffer(out_bytes, MTLResourceOptions::StorageModeShared),
        ];
        let out_g_bufs = [
            self.device.new_buffer(out_bytes, MTLResourceOptions::StorageModeShared),
            self.device.new_buffer(out_bytes, MTLResourceOptions::StorageModeShared),
        ];
        let out_b_bufs = [
            self.device.new_buffer(out_bytes, MTLResourceOptions::StorageModeShared),
            self.device.new_buffer(out_bytes, MTLResourceOptions::StorageModeShared),
        ];

        struct StripGroup {
            frames: Vec<(usize, u64, u64)>, // (frame, byte_offset, byte_len)
            used: u64,
        }
        struct StripPlan {
            y0: usize,
            strip_h: usize,
            bands: Vec<(usize, usize)>,
            windows: Vec<(usize, usize)>,
            groups: Vec<StripGroup>,
        }

        let cfa_cap: u64 = (768u64 << 20).min(self.max_buffer / 2);
        let mut plans: Vec<StripPlan> = Vec::new();
        let mut max_bh_all = 0usize;
        let mut y0 = 0usize;
        while y0 < out_h {
            let strip_h = strip_h_max.min(out_h - y0);
            let bands: Vec<(usize, usize)> = homographies
                .iter()
                .map(|h| {
                    let b = source_band_for_strip(src_h, canvas, y0, strip_h, h);
                    if b.1 > max_bh_all {
                        max_bh_all = b.1;
                    }
                    b
                })
                .collect();
            let windows: Vec<(usize, usize)> = bands
                .iter()
                .map(|&(by0, bh)| {
                    let lo = by0.saturating_sub(CFA_MARGIN);
                    let hi = (by0 + bh + CFA_MARGIN).min(src_h);
                    (lo, hi - lo)
                })
                .collect();

            let mut groups = Vec::new();
            let mut f0 = 0usize;
            while f0 < n_frames {
                let mut gframes = Vec::new();
                let mut used: u64 = 0;
                let mut f = f0;
                while f < n_frames {
                    let nb = ((src_w * windows[f].1 * 2) as u64).div_ceil(4) * 4;
                    if !gframes.is_empty() && used + nb > cfa_cap {
                        break;
                    }
                    gframes.push((f, used, nb));
                    used += nb;
                    f += 1;
                }
                groups.push(StripGroup {
                    frames: gframes,
                    used,
                });
                f0 = f;
            }

            plans.push(StripPlan {
                y0,
                strip_h,
                bands,
                windows,
                groups,
            });
            y0 += strip_h;
        }

        let max_cfa_used = plans
            .iter()
            .flat_map(|p| p.groups.iter())
            .map(|g| g.used)
            .max()
            .unwrap_or(4)
            .max(4);
        // Two reusable unified-memory buffers: Rayon writes straight into contents(), GPU reads directly (0 blits).
        let cfa_bufs = [
            self.device.new_buffer(max_cfa_used, MTLResourceOptions::StorageModeShared),
            self.device.new_buffer(max_cfa_used, MTLResourceOptions::StorageModeShared),
        ];

        let band_cap_rows = max_bh_all.max(1).min(src_h);
        let rgb_stride = src_w * band_cap_rows;
        let rgb_batch_buf = self.device.new_buffer(
            (BATCH_FRAMES * rgb_stride * 8) as u64,
            MTLResourceOptions::StorageModePrivate,
        );

        let dp_bytes = (n_frames * std::mem::size_of::<DebayerParams>()) as u64;
        let wp_bytes = (n_frames * std::mem::size_of::<WarpParams>()) as u64;
        let dp_bufs = [
            self.device.new_buffer(dp_bytes, MTLResourceOptions::StorageModeShared),
            self.device.new_buffer(dp_bytes, MTLResourceOptions::StorageModeShared),
        ];
        let wp_bufs = [
            self.device.new_buffer(wp_bytes, MTLResourceOptions::StorageModeShared),
            self.device.new_buffer(wp_bytes, MTLResourceOptions::StorageModeShared),
        ];

        let fill_shared_cfa = |group: &StripGroup,
                               windows: &[(usize, usize)],
                               buf: &metal::Buffer|
         -> Result<()> {
            let need = group.used as usize;
            if need == 0 {
                return Ok(());
            }
            // SAFETY: buf is StorageModeShared with length >= need, and no in-flight GPU
            // command buffer reads this ping-pong slot while we fill it.
            let raw = unsafe { std::slice::from_raw_parts_mut(buf.contents() as *mut u8, need) };
            let mut slices: Vec<(usize, usize, usize, &mut [u8])> =
                Vec::with_capacity(group.frames.len());
            let mut rest = raw;
            let mut cursor = 0usize;
            for &(fi, start, nb) in &group.frames {
                let s = start as usize;
                let len = nb as usize;
                let skip = s - cursor;
                let (_, after_pad) = rest.split_at_mut(skip);
                let (dst, tail) = after_pad.split_at_mut(len);
                slices.push((fi, windows[fi].0, windows[fi].1, dst));
                rest = tail;
                cursor = s + len;
            }
            slices
                .into_par_iter()
                .try_for_each(|(fi, wy0, wrows, dst)| -> Result<()> {
                    let byte_len = src_w * wrows * 2;
                    let u16_dst: &mut [u16] = bytemuck::cast_slice_mut(&mut dst[..byte_len]);
                    frames.read_rows_into(fi, wy0, wrows, u16_dst)
                })
        };

        let mut out_r = vec![0.0f32; npix_total];
        let mut out_g = vec![0.0f32; npix_total];
        let mut out_b = vec![0.0f32; npix_total];

        let mut dp_cpu: Vec<DebayerParams> = Vec::with_capacity(n_frames);
        let mut wp_cpu: Vec<WarpParams> = Vec::with_capacity(n_frames);

        if let Some(first_plan) = plans.first() {
            if let Some(first_group) = first_plan.groups.first() {
                fill_shared_cfa(first_group, &first_plan.windows, &cfa_bufs[0])?;
            }
        }

        let mut prev_cmd: Option<(CommandBuffer, usize, usize, usize)> = None;

        for s_idx in 0..plans.len() {
            let plan = &plans[s_idx];
            let strip_y0 = plan.y0;
            let strip_h = plan.strip_h;
            let n_pixels = strip_h * out_w;
            let slot = s_idx & 1;

            // If a strip has >1 group, we must wait for any previous strip using `slot`
            // (already ensured because prev_cmd used `slot ^ 1`).
            let cmd = self.queue.new_command_buffer().to_owned();
            let single_group = plan.groups.len() == 1;

            for (g_idx, group) in plan.groups.iter().enumerate() {
                let g_cmd = if single_group {
                    cmd.clone()
                } else {
                    if g_idx > 0 {
                        fill_shared_cfa(group, &plan.windows, &cfa_bufs[slot])?;
                    }
                    self.queue.new_command_buffer().to_owned()
                };

                dp_cpu.clear();
                wp_cpu.clear();
                for &(f, start, _nb) in &group.frames {
                    let (band_y0, band_h) = plan.bands[f];
                    dp_cpu.push(DebayerParams {
                        src_w: src_w as u32,
                        src_h: src_h as u32,
                        band_y0: band_y0 as u32,
                        band_h: band_h as u32,
                        bayer: bayer.as_u32(),
                        cfa_y0: plan.windows[f].0 as u32,
                        cfa_h: plan.windows[f].1 as u32,
                        cfa_half_offset: (start / 2) as u32,
                    });
                    let h = &homographies[f].m;
                    wp_cpu.push(WarpParams {
                        src_w: src_w as u32,
                        src_h: src_h as u32,
                        band_y0: band_y0 as u32,
                        band_h: band_h as u32,
                        out_w: out_w as u32,
                        strip_h: strip_h as u32,
                        y0: strip_y0 as u32,
                        interp: interp as u32,
                        ox: canvas.ox,
                        oy: canvas.oy,
                        frame_idx: f as u32,
                        n_frames: n_frames as u32,
                        h00: h[0] as f32, h01: h[1] as f32, h02: h[2] as f32, _p1: 0.0,
                        h10: h[3] as f32, h11: h[4] as f32, h12: h[5] as f32, _p2: 0.0,
                        h20: h[6] as f32, h21: h[7] as f32, h22: h[8] as f32, _p3: 0.0,
                        scale_r: scales[f][0], scale_g: scales[f][1], scale_b: scales[f][2], _p4: 0.0,
                        offset_r: offsets[f][0], offset_g: offsets[f][1], offset_b: offsets[f][2], feather_px,
                    });
                }
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        dp_cpu.as_ptr(),
                        dp_bufs[slot].contents() as *mut DebayerParams,
                        dp_cpu.len(),
                    );
                    std::ptr::copy_nonoverlapping(
                        wp_cpu.as_ptr(),
                        wp_bufs[slot].contents() as *mut WarpParams,
                        wp_cpu.len(),
                    );
                }

                let enc = g_cmd.new_compute_command_encoder();
                let g_len = group.frames.len();
                let n_batches = g_len.div_ceil(BATCH_FRAMES);
                for b_idx in 0..n_batches {
                    let b_start = b_idx * BATCH_FRAMES;
                    let b_len = (g_len - b_start).min(BATCH_FRAMES);
                    let max_bh = dp_cpu[b_start..b_start + b_len]
                        .iter()
                        .map(|d| d.band_h)
                        .max()
                        .unwrap_or(1);
                    let bu = BatchUniform {
                        batch_start: b_start as u32,
                        batch_len: b_len as u32,
                        rgb_stride: rgb_stride as u32,
                        _pad: 0,
                    };

                    enc.set_compute_pipeline_state(&self.debayer_pso);
                    enc.set_buffer(0, Some(&cfa_bufs[slot]), 0);
                    enc.set_buffer(1, Some(&rgb_batch_buf), 0);
                    enc.set_buffer(2, Some(&dp_bufs[slot]), 0);
                    enc.set_bytes(
                        3,
                        std::mem::size_of::<BatchUniform>() as u64,
                        &bu as *const BatchUniform as *const c_void,
                    );
                    enc.dispatch_thread_groups(
                        MTLSize::new(
                            (src_w as u64).div_ceil(16),
                            (max_bh as u64).div_ceil(16),
                            b_len as u64,
                        ),
                        MTLSize::new(16, 16, 1),
                    );

                    enc.set_compute_pipeline_state(&self.warp_pso);
                    enc.set_buffer(0, Some(&rgb_batch_buf), 0);
                    enc.set_buffer(1, Some(&strip_all_buf), 0);
                    enc.set_buffer(2, Some(&wp_bufs[slot]), 0);
                    enc.set_bytes(
                        3,
                        std::mem::size_of::<BatchUniform>() as u64,
                        &bu as *const BatchUniform as *const c_void,
                    );
                    enc.dispatch_thread_groups(
                        MTLSize::new(
                            (out_w as u64).div_ceil(32),
                            (strip_h as u64).div_ceil(8),
                            b_len as u64,
                        ),
                        MTLSize::new(32, 8, 1),
                    );
                }

                if single_group {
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
                    enc.set_compute_pipeline_state(&self.stack_pso);
                    enc.set_buffer(0, Some(&strip_all_buf), 0);
                    enc.set_buffer(1, Some(&weights_buf), 0);
                    enc.set_buffer(2, Some(&out_r_bufs[slot]), 0);
                    enc.set_buffer(3, Some(&out_g_bufs[slot]), 0);
                    enc.set_buffer(4, Some(&out_b_bufs[slot]), 0);
                    enc.set_bytes(
                        5,
                        std::mem::size_of::<StackParams>() as u64,
                        &sp as *const StackParams as *const c_void,
                    );
                    enc.dispatch_thread_groups(
                        MTLSize::new((n_pixels as u64).div_ceil(256), 1, 1),
                        MTLSize::new(256, 1, 1),
                    );
                    enc.end_encoding();
                    g_cmd.commit();
                } else {
                    enc.end_encoding();
                    g_cmd.commit();
                    // Wait before overwriting cfa_bufs[slot] with the next group
                    g_cmd.wait_until_completed();
                }
            }

            if !single_group {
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
                let enc = cmd.new_compute_command_encoder();
                enc.set_compute_pipeline_state(&self.stack_pso);
                enc.set_buffer(0, Some(&strip_all_buf), 0);
                enc.set_buffer(1, Some(&weights_buf), 0);
                enc.set_buffer(2, Some(&out_r_bufs[slot]), 0);
                enc.set_buffer(3, Some(&out_g_bufs[slot]), 0);
                enc.set_buffer(4, Some(&out_b_bufs[slot]), 0);
                enc.set_bytes(
                    5,
                    std::mem::size_of::<StackParams>() as u64,
                    &sp as *const StackParams as *const c_void,
                );
                enc.dispatch_thread_groups(
                    MTLSize::new((n_pixels as u64).div_ceil(256), 1, 1),
                    MTLSize::new(256, 1, 1),
                );
                enc.end_encoding();
                cmd.commit();
            }

            // Wait for previous strip (`slot ^ 1`) so its buffers are free for `s_idx + 1`,
            // then immediately copy its results out and fill `cfa_bufs[slot ^ 1]` for `s_idx + 1`
            // while strip `s_idx` runs on the GPU!
            if let Some((pcmd, pslot, py0, pnpix)) = prev_cmd.take() {
                pcmd.wait_until_completed();
                let off = py0 * out_w;
                unsafe {
                    let sr = std::slice::from_raw_parts(out_r_bufs[pslot].contents() as *const f32, pnpix);
                    let sg = std::slice::from_raw_parts(out_g_bufs[pslot].contents() as *const f32, pnpix);
                    let sb = std::slice::from_raw_parts(out_b_bufs[pslot].contents() as *const f32, pnpix);
                    out_r[off..off + pnpix].copy_from_slice(sr);
                    out_g[off..off + pnpix].copy_from_slice(sg);
                    out_b[off..off + pnpix].copy_from_slice(sb);
                }
            }

            if let Some(next_plan) = plans.get(s_idx + 1) {
                if let Some(next_group) = next_plan.groups.first() {
                    fill_shared_cfa(next_group, &next_plan.windows, &cfa_bufs[slot ^ 1])?;
                }
            }

            prev_cmd = Some((cmd, slot, strip_y0, n_pixels));
        }

        if let Some((pcmd, pslot, py0, pnpix)) = prev_cmd.take() {
            pcmd.wait_until_completed();
            let off = py0 * out_w;
            unsafe {
                let sr = std::slice::from_raw_parts(out_r_bufs[pslot].contents() as *const f32, pnpix);
                let sg = std::slice::from_raw_parts(out_g_bufs[pslot].contents() as *const f32, pnpix);
                let sb = std::slice::from_raw_parts(out_b_bufs[pslot].contents() as *const f32, pnpix);
                out_r[off..off + pnpix].copy_from_slice(sr);
                out_g[off..off + pnpix].copy_from_slice(sg);
                out_b[off..off + pnpix].copy_from_slice(sb);
            }
        }

        Ok((out_r, out_g, out_b))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stack_all_strips_drizzle(
        &self,
        frames: &crate::framestore::FrameStore,
        src_w: usize,
        src_h: usize,
        bayer: BayerPattern,
        scale: usize,
        pixfrac: f32,
        canvas: Canvas,
        homographies: &[Homography],
        scales: &[[f32; 3]],
        offsets: &[[f32; 3]],
        weights: &[f32],
        sigma_low: f32,
        sigma_high: f32,
    ) -> Result<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let n_frames = frames.len();
        let out_w = canvas.width * scale;
        let out_h = canvas.height * scale;
        let npix_total = out_w * out_h;
        let inv_scale = 1.0_f32 / (scale as f32);

        let max_strip_bytes = (1usize << 30).min((self.max_buffer as usize) / 2);
        let bytes_per_row = (n_frames * out_w * 16).max(1);
        let strip_h_max = (max_strip_bytes / bytes_per_row).clamp(1, 256).min(out_h);

        let max_strip_pix = strip_h_max * out_w;
        let max_tiles = max_strip_pix.div_ceil(32);
        let strip_drizzle_buf = self.device.new_buffer(
            (max_tiles * 32 * n_frames * 16) as u64,
            MTLResourceOptions::StorageModePrivate,
        );

        let weights_buf = self.device.new_buffer_with_data(
            weights.as_ptr() as *const c_void,
            std::mem::size_of_val(weights) as u64,
            MTLResourceOptions::StorageModeShared,
        );

        let out_bytes = (max_strip_pix * 4) as u64;
        let out_r_bufs = [
            self.device.new_buffer(out_bytes, MTLResourceOptions::StorageModeShared),
            self.device.new_buffer(out_bytes, MTLResourceOptions::StorageModeShared),
        ];
        let out_g_bufs = [
            self.device.new_buffer(out_bytes, MTLResourceOptions::StorageModeShared),
            self.device.new_buffer(out_bytes, MTLResourceOptions::StorageModeShared),
        ];
        let out_b_bufs = [
            self.device.new_buffer(out_bytes, MTLResourceOptions::StorageModeShared),
            self.device.new_buffer(out_bytes, MTLResourceOptions::StorageModeShared),
        ];

        struct StripGroup {
            frames: Vec<(usize, u64, u64)>,
            used: u64,
        }
        struct StripPlan {
            y0: usize,
            strip_h: usize,
            windows: Vec<(usize, usize)>,
            groups: Vec<StripGroup>,
        }

        let cfa_cap: u64 = (768u64 << 20).min(self.max_buffer / 2);
        let mut plans: Vec<StripPlan> = Vec::new();
        let mut y0 = 0usize;
        while y0 < out_h {
            let strip_h = strip_h_max.min(out_h - y0);
            let windows: Vec<(usize, usize)> = homographies
                .iter()
                .map(|h| source_band_for_strip_scaled(src_h, canvas, scale, y0, strip_h, h))
                .collect();

            let mut groups = Vec::new();
            let mut f0 = 0usize;
            while f0 < n_frames {
                let mut gframes = Vec::new();
                let mut used: u64 = 0;
                let mut f = f0;
                while f < n_frames {
                    let nb = ((src_w * windows[f].1 * 2) as u64).div_ceil(4) * 4;
                    if !gframes.is_empty() && used + nb > cfa_cap {
                        break;
                    }
                    gframes.push((f, used, nb));
                    used += nb;
                    f += 1;
                }
                groups.push(StripGroup {
                    frames: gframes,
                    used,
                });
                f0 = f;
            }
            plans.push(StripPlan {
                y0,
                strip_h,
                windows,
                groups,
            });
            y0 += strip_h;
        }

        let max_cfa_used = plans
            .iter()
            .flat_map(|p| p.groups.iter())
            .map(|g| g.used)
            .max()
            .unwrap_or(4)
            .max(4);
        let cfa_bufs = [
            self.device.new_buffer(max_cfa_used, MTLResourceOptions::StorageModeShared),
            self.device.new_buffer(max_cfa_used, MTLResourceOptions::StorageModeShared),
        ];

        let dzp_bytes = (n_frames * std::mem::size_of::<DrizzleParams>()) as u64;
        let dzp_bufs = [
            self.device.new_buffer(dzp_bytes, MTLResourceOptions::StorageModeShared),
            self.device.new_buffer(dzp_bytes, MTLResourceOptions::StorageModeShared),
        ];

        let fill_shared_cfa = |group: &StripGroup,
                               windows: &[(usize, usize)],
                               buf: &metal::Buffer|
         -> Result<()> {
            let need = group.used as usize;
            if need == 0 {
                return Ok(());
            }
            let raw = unsafe { std::slice::from_raw_parts_mut(buf.contents() as *mut u8, need) };
            let mut slices: Vec<(usize, usize, usize, &mut [u8])> =
                Vec::with_capacity(group.frames.len());
            let mut rest = raw;
            let mut cursor = 0usize;
            for &(fi, start, nb) in &group.frames {
                let s = start as usize;
                let len = nb as usize;
                let skip = s - cursor;
                let (_, after_pad) = rest.split_at_mut(skip);
                let (dst, tail) = after_pad.split_at_mut(len);
                slices.push((fi, windows[fi].0, windows[fi].1, dst));
                rest = tail;
                cursor = s + len;
            }
            slices
                .into_par_iter()
                .try_for_each(|(fi, wy0, wrows, dst)| -> Result<()> {
                    let byte_len = src_w * wrows * 2;
                    let u16_dst: &mut [u16] = bytemuck::cast_slice_mut(&mut dst[..byte_len]);
                    frames.read_rows_into(fi, wy0, wrows, u16_dst)
                })
        };

        let mut out_r = vec![0.0f32; npix_total];
        let mut out_g = vec![0.0f32; npix_total];
        let mut out_b = vec![0.0f32; npix_total];
        let mut dzp_cpu: Vec<DrizzleParams> = Vec::with_capacity(n_frames);

        if let Some(first_plan) = plans.first() {
            if let Some(first_group) = first_plan.groups.first() {
                fill_shared_cfa(first_group, &first_plan.windows, &cfa_bufs[0])?;
            }
        }

        let mut prev_cmd: Option<(CommandBuffer, usize, usize, usize)> = None;

        for s_idx in 0..plans.len() {
            let plan = &plans[s_idx];
            let strip_y0 = plan.y0;
            let strip_h = plan.strip_h;
            let n_pixels = strip_h * out_w;
            let slot = s_idx & 1;

            let cmd = self.queue.new_command_buffer().to_owned();
            let single_group = plan.groups.len() == 1;

            for (g_idx, group) in plan.groups.iter().enumerate() {
                let g_cmd = if single_group {
                    cmd.clone()
                } else {
                    if g_idx > 0 {
                        fill_shared_cfa(group, &plan.windows, &cfa_bufs[slot])?;
                    }
                    self.queue.new_command_buffer().to_owned()
                };

                dzp_cpu.clear();
                for &(f, start, _nb) in &group.frames {
                    let h = &homographies[f].m;
                    dzp_cpu.push(DrizzleParams {
                        src_w: src_w as u32,
                        src_h: src_h as u32,
                        cfa_y0: plan.windows[f].0 as u32,
                        cfa_h: plan.windows[f].1 as u32,
                        cfa_half_offset: (start / 2) as u32,
                        bayer: bayer.as_u32(),
                        out_w: out_w as u32,
                        strip_h: strip_h as u32,
                        y0: strip_y0 as u32,
                        frame_idx: f as u32,
                        n_frames: n_frames as u32,
                        _pad0: 0,
                        ox: canvas.ox,
                        oy: canvas.oy,
                        inv_scale,
                        pixfrac,
                        h00: h[0] as f32, h01: h[1] as f32, h02: h[2] as f32, _p1: 0.0,
                        h10: h[3] as f32, h11: h[4] as f32, h12: h[5] as f32, _p2: 0.0,
                        h20: h[6] as f32, h21: h[7] as f32, h22: h[8] as f32, _p3: 0.0,
                        scale_r: scales[f][0], scale_g: scales[f][1], scale_b: scales[f][2], _p4: 0.0,
                        offset_r: offsets[f][0], offset_g: offsets[f][1], offset_b: offsets[f][2], _p5: 0.0,
                    });
                }
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        dzp_cpu.as_ptr(),
                        dzp_bufs[slot].contents() as *mut DrizzleParams,
                        dzp_cpu.len(),
                    );
                }

                let enc = g_cmd.new_compute_command_encoder();
                let g_len = group.frames.len();
                let n_batches = g_len.div_ceil(BATCH_FRAMES);
                enc.set_compute_pipeline_state(&self.drizzle_pso);
                enc.set_buffer(0, Some(&cfa_bufs[slot]), 0);
                enc.set_buffer(1, Some(&strip_drizzle_buf), 0);
                enc.set_buffer(2, Some(&dzp_bufs[slot]), 0);
                for b_idx in 0..n_batches {
                    let b_start = b_idx * BATCH_FRAMES;
                    let b_len = (g_len - b_start).min(BATCH_FRAMES);
                    let bu = BatchUniform {
                        batch_start: b_start as u32,
                        batch_len: b_len as u32,
                        rgb_stride: 0,
                        _pad: 0,
                    };
                    enc.set_bytes(
                        3,
                        std::mem::size_of::<BatchUniform>() as u64,
                        &bu as *const BatchUniform as *const c_void,
                    );
                    enc.dispatch_thread_groups(
                        MTLSize::new(
                            (out_w as u64).div_ceil(32),
                            (strip_h as u64).div_ceil(8),
                            b_len as u64,
                        ),
                        MTLSize::new(32, 8, 1),
                    );
                }

                if single_group {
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
                    enc.set_compute_pipeline_state(&self.drizzle_stack_pso);
                    enc.set_buffer(0, Some(&strip_drizzle_buf), 0);
                    enc.set_buffer(1, Some(&weights_buf), 0);
                    enc.set_buffer(2, Some(&out_r_bufs[slot]), 0);
                    enc.set_buffer(3, Some(&out_g_bufs[slot]), 0);
                    enc.set_buffer(4, Some(&out_b_bufs[slot]), 0);
                    enc.set_bytes(
                        5,
                        std::mem::size_of::<StackParams>() as u64,
                        &sp as *const StackParams as *const c_void,
                    );
                    enc.dispatch_thread_groups(
                        MTLSize::new((n_pixels as u64).div_ceil(256), 1, 1),
                        MTLSize::new(256, 1, 1),
                    );
                    enc.end_encoding();
                    g_cmd.commit();
                } else {
                    enc.end_encoding();
                    g_cmd.commit();
                    g_cmd.wait_until_completed();
                }
            }

            if !single_group {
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
                let enc = cmd.new_compute_command_encoder();
                enc.set_compute_pipeline_state(&self.drizzle_stack_pso);
                enc.set_buffer(0, Some(&strip_drizzle_buf), 0);
                enc.set_buffer(1, Some(&weights_buf), 0);
                enc.set_buffer(2, Some(&out_r_bufs[slot]), 0);
                enc.set_buffer(3, Some(&out_g_bufs[slot]), 0);
                enc.set_buffer(4, Some(&out_b_bufs[slot]), 0);
                enc.set_bytes(
                    5,
                    std::mem::size_of::<StackParams>() as u64,
                    &sp as *const StackParams as *const c_void,
                );
                enc.dispatch_thread_groups(
                    MTLSize::new((n_pixels as u64).div_ceil(256), 1, 1),
                    MTLSize::new(256, 1, 1),
                );
                enc.end_encoding();
                cmd.commit();
            }

            if let Some((pcmd, pslot, py0, pnpix)) = prev_cmd.take() {
                pcmd.wait_until_completed();
                let off = py0 * out_w;
                unsafe {
                    let sr = std::slice::from_raw_parts(out_r_bufs[pslot].contents() as *const f32, pnpix);
                    let sg = std::slice::from_raw_parts(out_g_bufs[pslot].contents() as *const f32, pnpix);
                    let sb = std::slice::from_raw_parts(out_b_bufs[pslot].contents() as *const f32, pnpix);
                    out_r[off..off + pnpix].copy_from_slice(sr);
                    out_g[off..off + pnpix].copy_from_slice(sg);
                    out_b[off..off + pnpix].copy_from_slice(sb);
                }
            }

            if let Some(next_plan) = plans.get(s_idx + 1) {
                if let Some(next_group) = next_plan.groups.first() {
                    fill_shared_cfa(next_group, &next_plan.windows, &cfa_bufs[slot ^ 1])?;
                }
            }

            prev_cmd = Some((cmd, slot, strip_y0, n_pixels));
        }

        if let Some((pcmd, pslot, py0, pnpix)) = prev_cmd.take() {
            pcmd.wait_until_completed();
            let off = py0 * out_w;
            unsafe {
                let sr = std::slice::from_raw_parts(out_r_bufs[pslot].contents() as *const f32, pnpix);
                let sg = std::slice::from_raw_parts(out_g_bufs[pslot].contents() as *const f32, pnpix);
                let sb = std::slice::from_raw_parts(out_b_bufs[pslot].contents() as *const f32, pnpix);
                out_r[off..off + pnpix].copy_from_slice(sr);
                out_g[off..off + pnpix].copy_from_slice(sg);
                out_b[off..off + pnpix].copy_from_slice(sb);
            }
        }

        Ok((out_r, out_g, out_b))
    }
}
