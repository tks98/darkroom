//! Apple Silicon Metal GPU backend for fused debayer+warp and Winsorized sigma stacking.

#[cfg(target_os = "macos")]
pub mod backend {
    use std::mem;

    use metal::{
        Buffer, CompileOptions, ComputePipelineState, Device, MTLResourceOptions, MTLSize,
    };
    use objc::rc::autoreleasepool;

    use crate::calib::BayerPattern;
    use crate::register::{Canvas, Homography};

    const SHADER_SRC: &str = include_str!("../shaders/stack.metal");

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WarpParams {
        src_w: u32,
        src_h: u32,
        out_w: u32,
        strip_h: u32,
        y0: u32,
        ox: i32,
        oy: i32,
        bayer: u32,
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
        warp_pipe: ComputePipelineState,
        stack_pipe: ComputePipelineState,
        pub device_name: String,
    }

    fn make_warp_params(
        src_w: usize,
        src_h: usize,
        bayer: BayerPattern,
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
            out_w: canvas.width as u32,
            strip_h: strip_h as u32,
            y0: y0 as u32,
            ox: canvas.ox,
            oy: canvas.oy,
            bayer: bayer.as_u32(),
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
                let warp_fn = lib
                    .get_function("debayer_warp_frame", None)
                    .map_err(|e| format!("missing debayer_warp_frame: {e}"))?;
                let stack_fn = lib
                    .get_function("winsorized_stack_strip", None)
                    .map_err(|e| format!("missing winsorized_stack_strip: {e}"))?;
                let warp_pipe = device
                    .new_compute_pipeline_state_with_function(&warp_fn)
                    .map_err(|e| format!("warp pipeline: {e}"))?;
                let stack_pipe = device
                    .new_compute_pipeline_state_with_function(&stack_fn)
                    .map_err(|e| format!("stack pipeline: {e}"))?;
                let queue = device.new_command_queue();
                Ok(Self {
                    device,
                    queue,
                    warp_pipe,
                    stack_pipe,
                    device_name,
                })
            })
        }

        /// Fast cached path: moves each kept CFA frame once into Unified Memory Metal buffers
        /// (freeing the source Vec as it goes so peak RAM stays 1x), allocates strip scratch
        /// buffers once, and runs all frame warps + Winsorized stack for each strip in a single
        /// Metal command buffer.
        #[allow(clippy::too_many_arguments)]
        pub fn stack_all_cached(
            &self,
            frames_cfa: Vec<Vec<f32>>,
            src_w: usize,
            src_h: usize,
            bayer: BayerPattern,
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

            autoreleasepool(|| {
                // Move each frame into a Metal buffer once, freeing the Rust Vec immediately
                let frame_bytes = (src_w * src_h * mem::size_of::<f32>()) as u64;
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

                // Allocate strip scratch + output buffers once for max_strip_h
                let max_pixels = max_strip_h * canvas.width;
                let strip_buf = self.device.new_buffer(
                    (n_frames * max_pixels * 4 * mem::size_of::<f32>()) as u64,
                    opts,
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
                    let grid2d = MTLSize::new(canvas.width as u64, sh as u64, 1);
                    let grid1d = MTLSize::new(n_pixels as u64, 1, 1);

                    // Encode all frame warps + Winsorized stack into ONE command buffer per strip
                    autoreleasepool(|| {
                        let cmd = self.queue.new_command_buffer();
                        let enc = cmd.new_compute_command_encoder();
                        enc.set_compute_pipeline_state(&self.warp_pipe);
                        for f in 0..n_frames {
                            let wp = make_warp_params(
                                src_w,
                                src_h,
                                bayer,
                                canvas,
                                y0,
                                sh,
                                &homographies[f],
                                scales[f],
                                offsets[f],
                            );
                            let frame_offset = (f * n_pixels * 4 * mem::size_of::<f32>()) as u64;
                            enc.set_buffer(0, Some(&frame_bufs[f]), 0);
                            enc.set_buffer(1, Some(&strip_buf), frame_offset);
                            enc.set_bytes(
                                2,
                                mem::size_of::<WarpParams>() as u64,
                                &wp as *const _ as *const _,
                            );
                            enc.dispatch_threads(grid2d, tg2d);
                        }

                        // Metal serial compute encoder guarantees prior warp writes complete before stack reads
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

        /// Streaming path for huge datasets that exceed `--ram-gb`: holds only ONE staging
        /// source CFA buffer in RAM/GPU at a time, reading & calibrating each frame via
        /// `load_frame(f)` into `strip_buf` before running Winsorized stacking on the GPU.
        #[allow(clippy::too_many_arguments)]
        pub fn stack_all_streaming<F>(
            &self,
            n_frames: usize,
            mut load_frame: F,
            src_w: usize,
            src_h: usize,
            bayer: BayerPattern,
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
            F: FnMut(usize) -> Result<Vec<f32>, String>,
        {
            let opts = MTLResourceOptions::StorageModeShared;

            autoreleasepool(|| {
                let max_pixels = max_strip_h * canvas.width;
                let strip_buf = self.device.new_buffer(
                    (n_frames * max_pixels * 4 * mem::size_of::<f32>()) as u64,
                    opts,
                );
                let src_buf = self
                    .device
                    .new_buffer((src_w * src_h * mem::size_of::<f32>()) as u64, opts);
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
                    let grid2d = MTLSize::new(canvas.width as u64, sh as u64, 1);
                    let grid1d = MTLSize::new(n_pixels as u64, 1, 1);

                    for f in 0..n_frames {
                        let cfa = load_frame(f)?;
                        unsafe {
                            std::ptr::copy_nonoverlapping(
                                cfa.as_ptr(),
                                src_buf.contents() as *mut f32,
                                src_w * src_h,
                            );
                        }
                        let wp = make_warp_params(
                            src_w,
                            src_h,
                            bayer,
                            canvas,
                            y0,
                            sh,
                            &homographies[f],
                            scales[f],
                            offsets[f],
                        );
                        autoreleasepool(|| {
                            let cmd = self.queue.new_command_buffer();
                            let enc = cmd.new_compute_command_encoder();
                            enc.set_compute_pipeline_state(&self.warp_pipe);
                            enc.set_buffer(0, Some(&src_buf), 0);
                            let frame_offset = (f * n_pixels * 4 * mem::size_of::<f32>()) as u64;
                            enc.set_buffer(1, Some(&strip_buf), frame_offset);
                            enc.set_bytes(
                                2,
                                mem::size_of::<WarpParams>() as u64,
                                &wp as *const _ as *const _,
                            );
                            enc.dispatch_threads(grid2d, tg2d);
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
