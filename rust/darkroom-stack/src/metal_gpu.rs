//! Apple Silicon Metal GPU backend for 2-pass RCD debayering, clamped Catmull-Rom bicubic
//! homography warping, and Winsorized sigma stacking.

#[cfg(target_os = "macos")]
pub mod backend {
    use std::mem;

    use metal::{
        Buffer, CompileOptions, ComputePipelineState, Device, MTLResourceOptions, MTLSize,
    };
    use objc::rc::autoreleasepool;

    use crate::calib::BayerPattern;
    use crate::register::{Canvas, Homography};
    use crate::stack::{source_band_for_strip, Interp};

    const SHADER_SRC: &str = include_str!("../shaders/stack.metal");

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct DebayerParams {
        src_w: u32,
        src_h: u32,
        band_y0: u32,
        band_h: u32,
        bayer: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WarpParams {
        src_w: u32,
        src_h: u32,
        band_y0: u32,
        band_h: u32,
        out_w: u32,
        strip_h: u32,
        y0: u32,
        ox: i32,
        oy: i32,
        interp: u32,
        h00: f32, h01: f32, h02: f32,
        h10: f32, h11: f32, h12: f32,
        h20: f32, h21: f32, h22: f32,
        scale_r: f32, scale_g: f32, scale_b: f32,
        offset_r: f32, offset_g: f32, offset_b: f32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct StackParams {
        n_frames: u32,
        n_pixels: u32,
        sigma_low: f32,
        sigma_high: f32,
        max_iters: u32,
    }

    pub struct MetalStacker {
        device: Device,
        queue: metal::CommandQueue,
        rcd_green_pipe: ComputePipelineState,
        rcd_chroma_pipe: ComputePipelineState,
        warp_pipe: ComputePipelineState,
        stack_pipe: ComputePipelineState,
        pub device_name: String,
    }

    #[allow(clippy::too_many_arguments)]
    fn make_warp_params(
        src_w: usize,
        src_h: usize,
        band_y0: usize,
        band_h: usize,
        interp: Interp,
        canvas: Canvas,
        y0: usize,
        strip_h: usize,
        h: &Homography,
        scale: [f32; 3],
        offset: [f32; 3],
    ) -> WarpParams {
        let m = &h.m;
        WarpParams {
            src_w: src_w as u32,
            src_h: src_h as u32,
            band_y0: band_y0 as u32,
            band_h: band_h as u32,
            out_w: canvas.width as u32,
            strip_h: strip_h as u32,
            y0: y0 as u32,
            ox: canvas.ox,
            oy: canvas.oy,
            interp: interp as u32,
            h00: m[0] as f32, h01: m[1] as f32, h02: m[2] as f32,
            h10: m[3] as f32, h11: m[4] as f32, h12: m[5] as f32,
            h20: m[6] as f32, h21: m[7] as f32, h22: m[8] as f32,
            scale_r: scale[0], scale_g: scale[1], scale_b: scale[2],
            offset_r: offset[0], offset_g: offset[1], offset_b: offset[2],
        }
    }

    impl MetalStacker {
        pub fn new() -> Result<Self, String> {
            autoreleasepool(|| {
                let device = Device::system_default()
                    .ok_or_else(|| "no Metal GPU device available".to_string())?;
                let device_name = device.name().to_string();
                let opts = CompileOptions::new();
                let lib = device
                    .new_library_with_source(SHADER_SRC, &opts)
                    .map_err(|e| format!("Metal shader compile failed: {e}"))?;
                let pipe = |name: &str| -> Result<ComputePipelineState, String> {
                    let f = lib
                        .get_function(name, None)
                        .map_err(|e| format!("missing {name}: {e}"))?;
                    device
                        .new_compute_pipeline_state_with_function(&f)
                        .map_err(|e| format!("{name} pipeline: {e}"))
                };
                let rcd_green_pipe = pipe("rcd_green_band")?;
                let rcd_chroma_pipe = pipe("rcd_chroma_band")?;
                let warp_pipe = pipe("warp_rgb_frame")?;
                let stack_pipe = pipe("winsorized_stack_strip")?;
                let queue = device.new_command_queue();
                Ok(Self {
                    device,
                    queue,
                    rcd_green_pipe,
                    rcd_chroma_pipe,
                    warp_pipe,
                    stack_pipe,
                    device_name,
                })
            })
        }

        /// Fast cached path: moves each kept `f16` CFA frame once into Unified Memory Metal
        /// `half` buffers (freeing the Rust Vec as it goes), reuses one GPU scratch pair
        /// (`green_band` + `rgb_band`) across all frames, and encodes RCD debayer + warp for
        /// every frame plus Winsorized stacking in one Metal command buffer per strip.
        #[allow(clippy::too_many_arguments)]
        pub fn stack_all_cached(
            &self,
            frames_cfa: Vec<Vec<u16>>,
            src_w: usize,
            src_h: usize,
            bayer: BayerPattern,
            interp: Interp,
            canvas: Canvas,
            max_strip_h: usize,
            homographies: &[Homography],
            scales: &[[f32; 3]],
            offsets: &[[f32; 3]],
            weights: &[f32],
            sigma_low: f32,
            sigma_high: f32,
            out_r: &mut [f32],
            out_g: &mut [f32],
            out_b: &mut [f32],
        ) -> Result<(), String> {
            let n_frames = frames_cfa.len();
            let opts = MTLResourceOptions::StorageModeShared;
            let priv_opts = MTLResourceOptions::StorageModePrivate;

            autoreleasepool(|| {
                let frame_bytes = (src_w * src_h * mem::size_of::<u16>()) as u64;
                let mut frame_bufs: Vec<Buffer> = Vec::with_capacity(n_frames);
                for cfa in frames_cfa {
                    let buf = self.device.new_buffer_with_data(
                        cfa.as_ptr() as *const _,
                        frame_bytes,
                        opts,
                    );
                    frame_bufs.push(buf);
                    drop(cfa);
                }

                // Compute max source band height needed across all strips/frames for scratch sizing
                let mut max_band_h = 1usize;
                let mut y0 = 0usize;
                while y0 < canvas.height {
                    let sh = max_strip_h.min(canvas.height - y0);
                    for h in homographies {
                        let (_, bh) = source_band_for_strip(src_h, canvas, y0, sh, h);
                        max_band_h = max_band_h.max(bh);
                    }
                    y0 += sh;
                }
                let green_band_buf = self
                    .device
                    .new_buffer((src_w * max_band_h * mem::size_of::<f32>()) as u64, priv_opts);
                let rgb_band_buf = self
                    .device
                    .new_buffer((src_w * max_band_h * 4 * mem::size_of::<f32>()) as u64, priv_opts);

                let max_pixels = max_strip_h * canvas.width;
                let strip_buf = self.device.new_buffer(
                    (n_frames * max_pixels * 4 * mem::size_of::<f32>()) as u64,
                    priv_opts,
                );
                let plane_bytes = (max_pixels * mem::size_of::<f32>()) as u64;
                let r_buf = self.device.new_buffer(plane_bytes, opts);
                let g_buf = self.device.new_buffer(plane_bytes, opts);
                let b_buf = self.device.new_buffer(plane_bytes, opts);
                let w_buf = self.device.new_buffer_with_data(
                    weights.as_ptr() as *const _,
                    (n_frames * mem::size_of::<f32>()) as u64,
                    opts,
                );

                let tg2d = MTLSize::new(16, 16, 1);
                let tg1d = MTLSize::new(256, 1, 1);

                let mut y0 = 0usize;
                while y0 < canvas.height {
                    let sh = max_strip_h.min(canvas.height - y0);
                    let n_pixels = sh * canvas.width;
                    let grid2d_warp = MTLSize::new(canvas.width as u64, sh as u64, 1);
                    let grid1d = MTLSize::new(n_pixels as u64, 1, 1);

                    autoreleasepool(|| {
                        let cmd = self.queue.new_command_buffer();
                        let enc = cmd.new_compute_command_encoder();
                        for f in 0..n_frames {
                            let (by0, bh) = source_band_for_strip(
                                src_h,
                                canvas,
                                y0,
                                sh,
                                &homographies[f],
                            );
                            let dp = DebayerParams {
                                src_w: src_w as u32,
                                src_h: src_h as u32,
                                band_y0: by0 as u32,
                                band_h: bh as u32,
                                bayer: bayer.as_u32(),
                            };
                            let grid2d_band = MTLSize::new(src_w as u64, bh as u64, 1);

                            // Pass 1a: RCD green on source band
                            enc.set_compute_pipeline_state(&self.rcd_green_pipe);
                            enc.set_buffer(0, Some(&frame_bufs[f]), 0);
                            enc.set_buffer(1, Some(&green_band_buf), 0);
                            enc.set_bytes(
                                2,
                                mem::size_of::<DebayerParams>() as u64,
                                &dp as *const _ as *const _,
                            );
                            enc.dispatch_threads(grid2d_band, tg2d);

                            // Pass 1b: RCD chroma on source band
                            enc.set_compute_pipeline_state(&self.rcd_chroma_pipe);
                            enc.set_buffer(0, Some(&frame_bufs[f]), 0);
                            enc.set_buffer(1, Some(&green_band_buf), 0);
                            enc.set_buffer(2, Some(&rgb_band_buf), 0);
                            enc.set_bytes(
                                3,
                                mem::size_of::<DebayerParams>() as u64,
                                &dp as *const _ as *const _,
                            );
                            enc.dispatch_threads(grid2d_band, tg2d);

                            // Pass 2: bicubic/bilinear homography warp into strip_buf[f]
                            let wp = make_warp_params(
                                src_w,
                                src_h,
                                by0,
                                bh,
                                interp,
                                canvas,
                                y0,
                                sh,
                                &homographies[f],
                                scales[f],
                                offsets[f],
                            );
                            let frame_offset = (f * n_pixels * 4 * mem::size_of::<f32>()) as u64;
                            enc.set_compute_pipeline_state(&self.warp_pipe);
                            enc.set_buffer(0, Some(&rgb_band_buf), 0);
                            enc.set_buffer(1, Some(&strip_buf), frame_offset);
                            enc.set_bytes(
                                2,
                                mem::size_of::<WarpParams>() as u64,
                                &wp as *const _ as *const _,
                            );
                            enc.dispatch_threads(grid2d_warp, tg2d);
                        }

                        // Pass 3: Winsorized sigma-clipped stack across all frames in strip
                        let sp = StackParams {
                            n_frames: n_frames as u32,
                            n_pixels: n_pixels as u32,
                            sigma_low,
                            sigma_high,
                            max_iters: 5,
                        };
                        enc.set_compute_pipeline_state(&self.stack_pipe);
                        enc.set_buffer(0, Some(&strip_buf), 0);
                        enc.set_buffer(1, Some(&w_buf), 0);
                        enc.set_buffer(2, Some(&r_buf), 0);
                        enc.set_buffer(3, Some(&g_buf), 0);
                        enc.set_buffer(4, Some(&b_buf), 0);
                        enc.set_bytes(
                            5,
                            mem::size_of::<StackParams>() as u64,
                            &sp as *const _ as *const _,
                        );
                        enc.dispatch_threads(grid1d, tg1d);
                        enc.end_encoding();
                        cmd.commit();
                        cmd.wait_until_completed();
                    });

                    let start = y0 * canvas.width;
                    let end = start + n_pixels;
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            r_buf.contents() as *const f32,
                            out_r[start..end].as_mut_ptr(),
                            n_pixels,
                        );
                        std::ptr::copy_nonoverlapping(
                            g_buf.contents() as *const f32,
                            out_g[start..end].as_mut_ptr(),
                            n_pixels,
                        );
                        std::ptr::copy_nonoverlapping(
                            b_buf.contents() as *const f32,
                            out_b[start..end].as_mut_ptr(),
                            n_pixels,
                        );
                    }
                    y0 += sh;
                }
                Ok(())
            })
        }

        /// Streaming path for huge datasets exceeding `--ram-gb`: holds only ONE staging
        /// `half` CFA buffer at a time.
        #[allow(clippy::too_many_arguments)]
        pub fn stack_all_streaming<F>(
            &self,
            n_frames: usize,
            mut load_frame: F,
            src_w: usize,
            src_h: usize,
            bayer: BayerPattern,
            interp: Interp,
            canvas: Canvas,
            max_strip_h: usize,
            homographies: &[Homography],
            scales: &[[f32; 3]],
            offsets: &[[f32; 3]],
            weights: &[f32],
            sigma_low: f32,
            sigma_high: f32,
            out_r: &mut [f32],
            out_g: &mut [f32],
            out_b: &mut [f32],
        ) -> Result<(), String>
        where
            F: FnMut(usize) -> Result<Vec<u16>, String>,
        {
            let opts = MTLResourceOptions::StorageModeShared;
            let priv_opts = MTLResourceOptions::StorageModePrivate;

            autoreleasepool(|| {
                let mut max_band_h = 1usize;
                let mut y0 = 0usize;
                while y0 < canvas.height {
                    let sh = max_strip_h.min(canvas.height - y0);
                    for h in homographies {
                        let (_, bh) = source_band_for_strip(src_h, canvas, y0, sh, h);
                        max_band_h = max_band_h.max(bh);
                    }
                    y0 += sh;
                }
                let green_band_buf = self
                    .device
                    .new_buffer((src_w * max_band_h * mem::size_of::<f32>()) as u64, priv_opts);
                let rgb_band_buf = self
                    .device
                    .new_buffer((src_w * max_band_h * 4 * mem::size_of::<f32>()) as u64, priv_opts);

                let max_pixels = max_strip_h * canvas.width;
                let strip_buf = self.device.new_buffer(
                    (n_frames * max_pixels * 4 * mem::size_of::<f32>()) as u64,
                    priv_opts,
                );
                let src_buf = self
                    .device
                    .new_buffer((src_w * src_h * mem::size_of::<u16>()) as u64, opts);
                let plane_bytes = (max_pixels * mem::size_of::<f32>()) as u64;
                let r_buf = self.device.new_buffer(plane_bytes, opts);
                let g_buf = self.device.new_buffer(plane_bytes, opts);
                let b_buf = self.device.new_buffer(plane_bytes, opts);
                let w_buf = self.device.new_buffer_with_data(
                    weights.as_ptr() as *const _,
                    (n_frames * mem::size_of::<f32>()) as u64,
                    opts,
                );

                let tg2d = MTLSize::new(16, 16, 1);
                let tg1d = MTLSize::new(256, 1, 1);

                let mut y0 = 0usize;
                while y0 < canvas.height {
                    let sh = max_strip_h.min(canvas.height - y0);
                    let n_pixels = sh * canvas.width;
                    let grid2d_warp = MTLSize::new(canvas.width as u64, sh as u64, 1);
                    let grid1d = MTLSize::new(n_pixels as u64, 1, 1);

                    for f in 0..n_frames {
                        let cfa = load_frame(f)?;
                        unsafe {
                            std::ptr::copy_nonoverlapping(
                                cfa.as_ptr(),
                                src_buf.contents() as *mut u16,
                                src_w * src_h,
                            );
                        }
                        let (by0, bh) =
                            source_band_for_strip(src_h, canvas, y0, sh, &homographies[f]);
                        let dp = DebayerParams {
                            src_w: src_w as u32,
                            src_h: src_h as u32,
                            band_y0: by0 as u32,
                            band_h: bh as u32,
                            bayer: bayer.as_u32(),
                        };
                        let wp = make_warp_params(
                            src_w,
                            src_h,
                            by0,
                            bh,
                            interp,
                            canvas,
                            y0,
                            sh,
                            &homographies[f],
                            scales[f],
                            offsets[f],
                        );
                        let grid2d_band = MTLSize::new(src_w as u64, bh as u64, 1);
                        autoreleasepool(|| {
                            let cmd = self.queue.new_command_buffer();
                            let enc = cmd.new_compute_command_encoder();
                            enc.set_compute_pipeline_state(&self.rcd_green_pipe);
                            enc.set_buffer(0, Some(&src_buf), 0);
                            enc.set_buffer(1, Some(&green_band_buf), 0);
                            enc.set_bytes(
                                2,
                                mem::size_of::<DebayerParams>() as u64,
                                &dp as *const _ as *const _,
                            );
                            enc.dispatch_threads(grid2d_band, tg2d);

                            enc.set_compute_pipeline_state(&self.rcd_chroma_pipe);
                            enc.set_buffer(0, Some(&src_buf), 0);
                            enc.set_buffer(1, Some(&green_band_buf), 0);
                            enc.set_buffer(2, Some(&rgb_band_buf), 0);
                            enc.set_bytes(
                                3,
                                mem::size_of::<DebayerParams>() as u64,
                                &dp as *const _ as *const _,
                            );
                            enc.dispatch_threads(grid2d_band, tg2d);

                            let frame_offset = (f * n_pixels * 4 * mem::size_of::<f32>()) as u64;
                            enc.set_compute_pipeline_state(&self.warp_pipe);
                            enc.set_buffer(0, Some(&rgb_band_buf), 0);
                            enc.set_buffer(1, Some(&strip_buf), frame_offset);
                            enc.set_bytes(
                                2,
                                mem::size_of::<WarpParams>() as u64,
                                &wp as *const _ as *const _,
                            );
                            enc.dispatch_threads(grid2d_warp, tg2d);
                            enc.end_encoding();
                            cmd.commit();
                            cmd.wait_until_completed();
                        });
                    }

                    let sp = StackParams {
                        n_frames: n_frames as u32,
                        n_pixels: n_pixels as u32,
                        sigma_low,
                        sigma_high,
                        max_iters: 5,
                    };
                    autoreleasepool(|| {
                        let cmd = self.queue.new_command_buffer();
                        let enc = cmd.new_compute_command_encoder();
                        enc.set_compute_pipeline_state(&self.stack_pipe);
                        enc.set_buffer(0, Some(&strip_buf), 0);
                        enc.set_buffer(1, Some(&w_buf), 0);
                        enc.set_buffer(2, Some(&r_buf), 0);
                        enc.set_buffer(3, Some(&g_buf), 0);
                        enc.set_buffer(4, Some(&b_buf), 0);
                        enc.set_bytes(
                            5,
                            mem::size_of::<StackParams>() as u64,
                            &sp as *const _ as *const _,
                        );
                        enc.dispatch_threads(grid1d, tg1d);
                        enc.end_encoding();
                        cmd.commit();
                        cmd.wait_until_completed();
                    });

                    let start = y0 * canvas.width;
                    let end = start + n_pixels;
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            r_buf.contents() as *const f32,
                            out_r[start..end].as_mut_ptr(),
                            n_pixels,
                        );
                        std::ptr::copy_nonoverlapping(
                            g_buf.contents() as *const f32,
                            out_g[start..end].as_mut_ptr(),
                            n_pixels,
                        );
                        std::ptr::copy_nonoverlapping(
                            b_buf.contents() as *const f32,
                            out_b[start..end].as_mut_ptr(),
                            n_pixels,
                        );
                    }
                    y0 += sh;
                }
                Ok(())
            })
        }
    }
}
