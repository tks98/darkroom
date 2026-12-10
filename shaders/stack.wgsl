// Cross-platform WebGPU (WGSL) compute shaders for darkroom stacking:
//   1. rcd_green_band:        2-pass RCD directional green reconstruction on a source band
//   2. rcd_chroma_band:       2-pass RCD directional color-difference (R-G, B-G) interpolation
//   3. warp_rgb_frame:        Clamped Catmull-Rom bicubic (or bilinear) homography warp + add+scale norm
//   4. winsorized_stack_strip: Weighted Winsorized sigma-clipped stacking in full 32-bit float
//
// Input CFA frames are stored as IEEE 754 f16 packed 2-per-u32 (2 B/px) and unpacked via
// standard WGSL `unpack2x16float`, requiring zero optional GPU shader extensions across
// Metal (macOS), DirectX 12 (Windows), and Vulkan (Windows/Linux).

struct DebayerParams {
    src_w: u32,
    src_h: u32,
    band_y0: u32,
    band_h: u32,
    bayer: u32, // 0=RGGB, 1=GRBG, 2=GBRG, 3=BGGR
    cfa_y0: u32, // first frame row held in the bound CFA buffer (the band plus a margin)
    cfa_h: u32,  // rows held
    _pad2: u32,
};

struct WarpParams {
    src_w: u32,
    src_h: u32,
    band_y0: u32,
    band_h: u32,
    out_w: u32,
    strip_h: u32,
    y0: u32,
    interp: u32, // 0=bilinear, 1=bicubic
    ox: i32,
    oy: i32,
    frame_offset: u32, // f * (strip_h * out_w) inside strip_all
    _pad0: u32,
    // Inverse homography H: reference (rx, ry) -> source (sx, sy)
    h00: f32, h01: f32, h02: f32, _p1: f32,
    h10: f32, h11: f32, h12: f32, _p2: f32,
    h20: f32, h21: f32, h22: f32, _p3: f32,
    // Per-channel add+scale normalization: out_c = raw_c * scale_c + offset_c
    scale_r: f32, scale_g: f32, scale_b: f32, _p4: f32,
    offset_r: f32, offset_g: f32, offset_b: f32, _p5: f32,
};

struct StackParams {
    n_frames: u32,
    n_pixels: u32, // strip_h * out_w
    sigma_low: f32,
    sigma_high: f32,
    max_iters: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

fn cfa_color(x: i32, y: i32, bayer: u32) -> u32 {
    let px = u32(x) & 1u;
    let py = u32(y) & 1u;
    if (bayer == 0u) {
        if (py == 0u) { return select(1u, 0u, px == 0u); }
        return select(2u, 1u, px == 0u);
    }
    if (bayer == 1u) {
        if (py == 0u) { return select(0u, 1u, px == 0u); }
        return select(1u, 2u, px == 0u);
    }
    if (bayer == 2u) {
        if (py == 0u) { return select(2u, 1u, px == 0u); }
        return select(1u, 0u, px == 0u);
    }
    if (py == 0u) { return select(1u, 2u, px == 0u); }
    return select(0u, 1u, px == 0u);
}

// ---------- Kernel 1a: RCD Pass 1 (green band) ----------

@group(0) @binding(0) var<storage, read> src_cfa_p1: array<u32>;
@group(0) @binding(1) var<storage, read_write> green_band_p1: array<f32>;
@group(0) @binding(2) var<uniform> dp1: DebayerParams;

fn sample_cfa_p1(x: i32, y: i32, w: i32, h: i32) -> f32 {
    let cx = clamp(x, 0, w - 1);
    let cy = clamp(y, 0, h - 1);
    let ly = clamp(cy - i32(dp1.cfa_y0), 0, i32(dp1.cfa_h) - 1);
    let idx = u32(ly * w + cx);
    let pair = unpack2x16float(src_cfa_p1[idx >> 1u]);
    return select(pair.y, pair.x, (idx & 1u) == 0u);
}

@compute @workgroup_size(16, 16, 1)
fn rcd_green_band(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= dp1.src_w || gid.y >= dp1.band_h) {
        return;
    }
    let x = i32(gid.x);
    let y = i32(dp1.band_y0 + gid.y);
    let w = i32(dp1.src_w);
    let h = i32(dp1.src_h);
    let out_idx = gid.y * dp1.src_w + gid.x;

    let c = sample_cfa_p1(x, y, w, h);
    if (cfa_color(x, y, dp1.bayer) == 1u) {
        green_band_p1[out_idx] = c;
        return;
    }

    let n1 = sample_cfa_p1(x, y - 1, w, h);
    let s1 = sample_cfa_p1(x, y + 1, w, h);
    let w1 = sample_cfa_p1(x - 1, y, w, h);
    let e1 = sample_cfa_p1(x + 1, y, w, h);
    let n2 = sample_cfa_p1(x, y - 2, w, h);
    let s2 = sample_cfa_p1(x, y + 2, w, h);
    let w2 = sample_cfa_p1(x - 2, y, w, h);
    let e2 = sample_cfa_p1(x + 2, y, w, h);
    let nw = sample_cfa_p1(x - 1, y - 1, w, h);
    let ne = sample_cfa_p1(x + 1, y - 1, w, h);
    let sw = sample_cfa_p1(x - 1, y + 1, w, h);
    let se = sample_cfa_p1(x + 1, y + 1, w, h);

    let dv = (n1 - s1) * (n1 - s1)
           + (2.0 * c - n2 - s2) * (2.0 * c - n2 - s2) * 0.5
           + 0.5 * ((nw - sw) * (nw - sw) + (ne - se) * (ne - se));
    let dh = (w1 - e1) * (w1 - e1)
           + (2.0 * c - w2 - e2) * (2.0 * c - w2 - e2) * 0.5
           + 0.5 * ((nw - ne) * (nw - ne) + (sw - se) * (sw - se));

    let g_v = 0.5 * (n1 + s1) + 0.25 * (2.0 * c - n2 - s2);
    let g_h = 0.5 * (w1 + e1) + 0.25 * (2.0 * c - w2 - e2);

    let eps = 1e-6;
    let wv = 1.0 / (dv + eps);
    let wh = 1.0 / (dh + eps);
    let g = (wv * g_v + wh * g_h) / (wv + wh);

    let g_min = min(min(n1, s1), min(w1, e1));
    let g_max = max(max(n1, s1), max(w1, e1));
    green_band_p1[out_idx] = clamp(g, g_min * 0.5, max(g_max * 1.5, g_max + 1e-5));
}

// ---------- Kernel 1b: RCD Pass 2 (chroma band) ----------

@group(0) @binding(0) var<storage, read> src_cfa_p2: array<u32>;
@group(0) @binding(1) var<storage, read> green_band_p2: array<f32>;
@group(0) @binding(2) var<storage, read_write> rgb_band_p2: array<vec4<f32>>;
@group(0) @binding(3) var<uniform> dp2: DebayerParams;

fn sample_cfa_p2(x: i32, y: i32, w: i32, h: i32) -> f32 {
    let cx = clamp(x, 0, w - 1);
    let cy = clamp(y, 0, h - 1);
    let ly = clamp(cy - i32(dp2.cfa_y0), 0, i32(dp2.cfa_h) - 1);
    let idx = u32(ly * w + cx);
    let pair = unpack2x16float(src_cfa_p2[idx >> 1u]);
    return select(pair.y, pair.x, (idx & 1u) == 0u);
}

fn sample_green_p2(x: i32, y: i32, w: i32, band_y0: i32, band_h: i32) -> f32 {
    let cx = clamp(x, 0, w - 1);
    let cy = clamp(y - band_y0, 0, band_h - 1);
    return green_band_p2[u32(cy * w + cx)];
}

@compute @workgroup_size(16, 16, 1)
fn rcd_chroma_band(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= dp2.src_w || gid.y >= dp2.band_h) {
        return;
    }
    let x = i32(gid.x);
    let y = i32(dp2.band_y0 + gid.y);
    let w = i32(dp2.src_w);
    let h = i32(dp2.src_h);
    let by0 = i32(dp2.band_y0);
    let bh = i32(dp2.band_h);
    let out_idx = gid.y * dp2.src_w + gid.x;

    let g = green_band_p2[out_idx];
    let c = sample_cfa_p2(x, y, w, h);
    let col = cfa_color(x, y, dp2.bayer);

    var r: f32;
    var b: f32;
    if (col == 0u || col == 2u) {
        let d_nw = sample_cfa_p2(x - 1, y - 1, w, h) - sample_green_p2(x - 1, y - 1, w, by0, bh);
        let d_ne = sample_cfa_p2(x + 1, y - 1, w, h) - sample_green_p2(x + 1, y - 1, w, by0, bh);
        let d_sw = sample_cfa_p2(x - 1, y + 1, w, h) - sample_green_p2(x - 1, y + 1, w, by0, bh);
        let d_se = sample_cfa_p2(x + 1, y + 1, w, h) - sample_green_p2(x + 1, y + 1, w, by0, bh);

        let dp = (d_nw - d_se) * (d_nw - d_se);
        let dq = (d_ne - d_sw) * (d_ne - d_sw);
        let eps = 1e-6;
        let wp = 1.0 / (dp + eps);
        let wq = 1.0 / (dq + eps);
        let opp_diff = (wp * 0.5 * (d_nw + d_se) + wq * 0.5 * (d_ne + d_sw)) / (wp + wq);
        let opp = max(0.0, g + opp_diff);

        if (col == 0u) {
            r = c;
            b = opp;
        } else {
            r = opp;
            b = c;
        }
    } else {
        let d_w = sample_cfa_p2(x - 1, y, w, h) - sample_green_p2(x - 1, y, w, by0, bh);
        let d_e = sample_cfa_p2(x + 1, y, w, h) - sample_green_p2(x + 1, y, w, by0, bh);
        let d_n = sample_cfa_p2(x, y - 1, w, h) - sample_green_p2(x, y - 1, w, by0, bh);
        let d_s = sample_cfa_p2(x, y + 1, w, h) - sample_green_p2(x, y + 1, w, by0, bh);

        let h_val = max(0.0, g + 0.5 * (d_w + d_e));
        let v_val = max(0.0, g + 0.5 * (d_n + d_s));
        let r_on_row = (cfa_color(x + 1, y, dp2.bayer) == 0u);
        r = select(v_val, h_val, r_on_row);
        b = select(h_val, v_val, r_on_row);
    }

    rgb_band_p2[out_idx] = vec4<f32>(r, g, b, 1.0);
}

// ---------- Kernel 2: Homography warp + normalization ----------

@group(0) @binding(0) var<storage, read> rgb_band_w: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> strip_all_w: array<vec4<f32>>;
@group(0) @binding(2) var<uniform> wp: WarpParams;

fn catmull_rom_weights(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4<f32>(
        -0.5 * t3 +       t2 - 0.5 * t,
         1.5 * t3 - 2.5 * t2 + 1.0,
        -1.5 * t3 + 2.0 * t2 + 0.5 * t,
         0.5 * t3 - 0.5 * t2
    );
}

fn sample_rgb_band(x: i32, y: i32, w: i32, band_y0: i32, band_h: i32) -> vec3<f32> {
    let cx = clamp(x, 0, w - 1);
    let cy = clamp(y - band_y0, 0, band_h - 1);
    return rgb_band_w[u32(cy * w + cx)].xyz;
}

@compute @workgroup_size(16, 16, 1)
fn warp_rgb_frame(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= wp.out_w || gid.y >= wp.strip_h) {
        return;
    }
    let out_idx = wp.frame_offset + gid.y * wp.out_w + gid.x;

    let rx = f32(i32(gid.x) + wp.ox);
    let ry = f32(i32(wp.y0 + gid.y) + wp.oy);

    let denom = wp.h20 * rx + wp.h21 * ry + wp.h22;
    if (abs(denom) < 1e-8) {
        strip_all_w[out_idx] = vec4<f32>(0.0);
        return;
    }
    let sx = (wp.h00 * rx + wp.h01 * ry + wp.h02) / denom;
    let sy = (wp.h10 * rx + wp.h11 * ry + wp.h12) / denom;

    let w = i32(wp.src_w);
    let h = i32(wp.src_h);
    if (sx < 0.0 || sy < 0.0 || sx > f32(w - 1) || sy > f32(h - 1)) {
        strip_all_w[out_idx] = vec4<f32>(0.0);
        return;
    }

    let x0 = i32(floor(sx));
    let y0 = i32(floor(sy));
    let fx = sx - f32(x0);
    let fy = sy - f32(y0);
    let by0 = i32(wp.band_y0);
    let bh = i32(wp.band_h);

    var rgb: vec3<f32>;
    if (wp.interp == 0u) {
        let x1 = min(x0 + 1, w - 1);
        let y1 = min(y0 + 1, h - 1);
        let c00 = sample_rgb_band(x0, y0, w, by0, bh);
        let c10 = sample_rgb_band(x1, y0, w, by0, bh);
        let c01 = sample_rgb_band(x0, y1, w, by0, bh);
        let c11 = sample_rgb_band(x1, y1, w, by0, bh);
        rgb = mix(mix(c00, c10, fx), mix(c01, c11, fx), fy);
    } else {
        let wx = catmull_rom_weights(fx);
        let wy = catmull_rom_weights(fy);
        var acc = vec3<f32>(0.0);
        var c_min = vec3<f32>(1e30);
        var c_max = vec3<f32>(-1e30);
        for (var j: i32 = 0; j < 4; j = j + 1) {
            let sy_i = clamp(y0 + j - 1, 0, h - 1);
            var row_acc = vec3<f32>(0.0);
            for (var i: i32 = 0; i < 4; i = i + 1) {
                let sx_i = clamp(x0 + i - 1, 0, w - 1);
                let s = sample_rgb_band(sx_i, sy_i, w, by0, bh);
                if ((i == 1 || i == 2) && (j == 1 || j == 2)) {
                    c_min = min(c_min, s);
                    c_max = max(c_max, s);
                }
                row_acc = row_acc + s * wx[i];
            }
            acc = acc + row_acc * wy[j];
        }
        rgb = clamp(acc, c_min, max(c_max * 1.25, c_max));
    }

    rgb = vec3<f32>(
        rgb.x * wp.scale_r + wp.offset_r,
        rgb.y * wp.scale_g + wp.offset_g,
        rgb.z * wp.scale_b + wp.offset_b,
    );
    strip_all_w[out_idx] = vec4<f32>(rgb, 1.0);
}

// ---------- Kernel 3: Weighted Winsorized sigma-clipped stacking ----------

@group(0) @binding(0) var<storage, read> strip_all_s: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> weights_s: array<f32>;
@group(0) @binding(2) var<storage, read_write> out_r: array<f32>;
@group(0) @binding(3) var<storage, read_write> out_g: array<f32>;
@group(0) @binding(4) var<storage, read_write> out_b: array<f32>;
@group(0) @binding(5) var<uniform> sp: StackParams;

@compute @workgroup_size(256, 1, 1)
fn winsorized_stack_strip(@builtin(global_invocation_id) gid: vec3<u32>) {
    let pix = gid.x;
    if (pix >= sp.n_pixels) {
        return;
    }

    var count: u32 = 0u;
    var center = vec3<f32>(0.0);
    var m2 = vec3<f32>(0.0);
    for (var f: u32 = 0u; f < sp.n_frames; f = f + 1u) {
        let s = strip_all_s[f * sp.n_pixels + pix];
        if (s.w > 0.5) {
            let v = s.xyz;
            count = count + 1u;
            let delta = v - center;
            center = center + delta / f32(count);
            m2 = m2 + delta * (v - center);
        }
    }
    if (count == 0u) {
        out_r[pix] = 0.0;
        out_g[pix] = 0.0;
        out_b[pix] = 0.0;
        return;
    }
    if (count <= 2u) {
        var wsum: f32 = 0.0;
        var vsum = vec3<f32>(0.0);
        for (var f: u32 = 0u; f < sp.n_frames; f = f + 1u) {
            let s = strip_all_s[f * sp.n_pixels + pix];
            if (s.w > 0.5) {
                let w = weights_s[f];
                vsum = vsum + s.xyz * w;
                wsum = wsum + w;
            }
        }
        let out_val = select(vec3<f32>(0.0), vsum / wsum, wsum > 0.0);
        out_r[pix] = out_val.x;
        out_g[pix] = out_val.y;
        out_b[pix] = out_val.z;
        return;
    }

    let inv_n = 1.0 / f32(count);
    var sigma = sqrt(max(m2 * inv_n, vec3<f32>(0.0)));
    var done = (sigma < vec3<f32>(1e-7));

    for (var it: u32 = 0u; it < sp.max_iters; it = it + 1u) {
        if (all(done)) {
            break;
        }
        let lo = center - 1.5 * sigma;
        let hi = center + 1.5 * sigma;
        var k: u32 = 0u;
        var new_center = vec3<f32>(0.0);
        var new_m2 = vec3<f32>(0.0);
        for (var f: u32 = 0u; f < sp.n_frames; f = f + 1u) {
            let s = strip_all_s[f * sp.n_pixels + pix];
            if (s.w > 0.5) {
                let vc = clamp(s.xyz, lo, hi);
                k = k + 1u;
                let d = vc - new_center;
                new_center = new_center + d / f32(k);
                new_m2 = new_m2 + d * (vc - new_center);
            }
        }
        let new_sigma = 1.134 * sqrt(max(new_m2 * inv_n, vec3<f32>(0.0)));
        let conv = abs(new_sigma - sigma) <= 1e-5 * max(sigma, vec3<f32>(1e-6));
        center = select(new_center, center, done);
        sigma = select(new_sigma, sigma, done);
        done = done | conv | (sigma < vec3<f32>(1e-7));
    }

    let lo_cut = center - sp.sigma_low * sigma;
    let hi_cut = center + sp.sigma_high * sigma;
    let flat = (sigma < vec3<f32>(1e-7));
    var wsum = vec3<f32>(0.0);
    var vsum = vec3<f32>(0.0);
    for (var f: u32 = 0u; f < sp.n_frames; f = f + 1u) {
        let s = strip_all_s[f * sp.n_pixels + pix];
        if (s.w > 0.5) {
            let v = s.xyz;
            let keep = flat | ((v >= lo_cut) & (v <= hi_cut));
            let w = select(vec3<f32>(0.0), vec3<f32>(weights_s[f]), keep);
            vsum = vsum + v * w;
            wsum = wsum + w;
        }
    }
    let out_val = select(center, vsum / max(wsum, vec3<f32>(1e-30)), wsum > vec3<f32>(0.0));
    out_r[pix] = out_val.x;
    out_g[pix] = out_val.y;
    out_b[pix] = out_val.z;
}
