// Native Apple Silicon Metal compute shaders for darkroom stacking:
//   1. rcd_debayer_batch:      Fused shared-memory RCD debayering with native `half`
//                              threadgroup tiles (1,616 B total, 2x occupancy) and direct
//                              `half` CFA loads / `half4` RGB stores.
//   2. warp_rgb_batch:         Batched 3D clamped Catmull-Rom bicubic (or bilinear) homography
//                              warp + add+scale norm, 32x8 SIMDgroup-coalesced `half4` AoSoA writes.
//   3. winsorized_stack_strip: Zero-division shifted-sum Winsorized sigma-clipped stacking in
//                              full 32-bit float over L2-resident 32-pixel `half4` tiles.
//   4. drizzle_cfa_batch:      Batched 3D CFA Bayer Drizzle (no debayering).
//   5. drizzle_stack_strip:    Vectorized 3-channel zero-division Winsorized drizzle stacking.

#include <metal_stdlib>
using namespace metal;

struct DebayerParams {
    uint src_w;
    uint src_h;
    uint band_y0;
    uint band_h;
    uint bayer;           // 0=RGGB, 1=GRBG, 2=GBRG, 3=BGGR
    uint cfa_y0;
    uint cfa_h;
    uint cfa_half_offset; // starting half (u16) offset inside src_cfa_group
};

struct WarpParams {
    uint src_w;
    uint src_h;
    uint band_y0;
    uint band_h;
    uint out_w;
    uint strip_h;
    uint y0;
    uint interp; // 0=bilinear, 1=bicubic
    int ox;
    int oy;
    uint frame_idx;
    uint n_frames;
    float h00, h01, h02, _p1;
    float h10, h11, h12, _p2;
    float h20, h21, h22, _p3;
    float scale_r, scale_g, scale_b, _p4;
    float offset_r, offset_g, offset_b, feather_px;
};

struct BatchUniform {
    uint batch_start;
    uint batch_len;
    uint rgb_stride;
    uint _pad;
};

struct StackParams {
    uint n_frames;
    uint n_pixels;
    float sigma_low;
    float sigma_high;
    uint max_iters;
    uint _pad0;
    uint _pad1;
    uint _pad2;
};

struct DrizzleParams {
    uint src_w;
    uint src_h;
    uint cfa_y0;
    uint cfa_h;
    uint cfa_half_offset;
    uint bayer;
    uint out_w;
    uint strip_h;
    uint y0;
    uint frame_idx;
    uint n_frames;
    uint _pad0;
    int ox;
    int oy;
    float inv_scale;
    float pixfrac;
    float h00, h01, h02, _p1;
    float h10, h11, h12, _p2;
    float h20, h21, h22, _p3;
    float scale_r, scale_g, scale_b, _p4;
    float offset_r, offset_g, offset_b, _p5;
};

struct DrizzleSlot {
    half2 r;
    half2 g;
    half2 b;
    half2 _pad;
};

static inline uint cfa_color(int x, int y, uint bayer) {
    uint px = uint(x) & 1u;
    uint py = uint(y) & 1u;
    if (bayer == 0u) {
        if (py == 0u) return (px == 0u) ? 0u : 1u;
        return (px == 0u) ? 1u : 2u;
    }
    if (bayer == 1u) {
        if (py == 0u) return (px == 0u) ? 1u : 0u;
        return (px == 0u) ? 2u : 1u;
    }
    if (bayer == 2u) {
        if (py == 0u) return (px == 0u) ? 1u : 2u;
        return (px == 0u) ? 0u : 1u;
    }
    if (py == 0u) return (px == 0u) ? 2u : 1u;
    return (px == 0u) ? 1u : 0u;
}

// ---------- Kernel 1: Native half shared-memory RCD debayer (batched 3D) ----------

static inline half load_cfa_global(device const half* src_cfa_group, constant DebayerParams& dp, int x, int y) {
    int w = int(dp.src_w);
    int h = int(dp.src_h);
    int cx = clamp(x, 0, w - 1);
    int cy = clamp(y, 0, h - 1);
    int ly = clamp(cy - int(dp.cfa_y0), 0, int(dp.cfa_h) - 1);
    return src_cfa_group[dp.cfa_half_offset + uint(ly * w + cx)];
}

static inline half compute_green_tile(
    threadgroup const half* tile_cfa,
    uint bayer,
    int wg_x,
    int y_base,
    int gx,
    int gy
) {
    int x = wg_x + gx - 1;
    int y = y_base + gy - 1;
    int cx = gx + 2;
    int cy = gy + 2;
    half c_h = tile_cfa[cy * 22 + cx];
    if (cfa_color(x, y, bayer) == 1u) {
        return c_h;
    }

    float c  = float(c_h);
    float n1 = float(tile_cfa[(cy - 1) * 22 + cx]);
    float s1 = float(tile_cfa[(cy + 1) * 22 + cx]);
    float w1 = float(tile_cfa[cy * 22 + (cx - 1)]);
    float e1 = float(tile_cfa[cy * 22 + (cx + 1)]);
    float n2 = float(tile_cfa[(cy - 2) * 22 + cx]);
    float s2 = float(tile_cfa[(cy + 2) * 22 + cx]);
    float w2 = float(tile_cfa[cy * 22 + (cx - 2)]);
    float e2 = float(tile_cfa[cy * 22 + (cx + 2)]);
    float nw = float(tile_cfa[(cy - 1) * 22 + (cx - 1)]);
    float ne = float(tile_cfa[(cy - 1) * 22 + (cx + 1)]);
    float sw = float(tile_cfa[(cy + 1) * 22 + (cx - 1)]);
    float se = float(tile_cfa[(cy + 1) * 22 + (cx + 1)]);

    float v2 = 2.0f * c - n2 - s2;
    float h2 = 2.0f * c - w2 - e2;
    float dv = (n1 - s1) * (n1 - s1) + 0.5f * v2 * v2 + 0.5f * ((nw - sw) * (nw - sw) + (ne - se) * (ne - se));
    float dh = (w1 - e1) * (w1 - e1) + 0.5f * h2 * h2 + 0.5f * ((nw - ne) * (nw - ne) + (sw - se) * (sw - se));

    float g_v = 0.5f * (n1 + s1) + 0.25f * v2;
    float g_h = 0.5f * (w1 + e1) + 0.25f * h2;

    float wv = 1.0f / (dv + 1e-6f);
    float wh = 1.0f / (dh + 1e-6f);
    float g = (wv * g_v + wh * g_h) / (wv + wh);

    float g_min = min(min(n1, s1), min(w1, e1));
    float g_max = max(max(n1, s1), max(w1, e1));
    return half(clamp(g, g_min * 0.5f, max(g_max * 1.5f, g_max + 1e-5f)));
}

kernel void rcd_debayer_batch(
    device const half* src_cfa_group         [[buffer(0)]],
    device half4* rgb_batch_out              [[buffer(1)]],
    constant DebayerParams* debayer_params   [[buffer(2)]],
    constant BatchUniform& bu_d              [[buffer(3)]],
    uint3 gid                                [[thread_position_in_grid]],
    uint3 lid                                [[thread_position_in_threadgroup]],
    uint3 wg_id                              [[threadgroup_position_in_grid]]
) {
    uint batch_slot = wg_id.z;
    if (batch_slot >= bu_d.batch_len) return;

    constant DebayerParams& dp = debayer_params[bu_d.batch_start + batch_slot];
    int wg_x = int(wg_id.x) * 16;
    int wg_y = int(wg_id.y) * 16;
    int y_base = int(dp.band_y0) + wg_y;

    threadgroup half tile_cfa[484];   // 22x22 = 968 B
    threadgroup half tile_green[324]; // 18x18 = 648 B

    uint tid = lid.y * 16u + lid.x;
    for (uint idx = tid; idx < 484u; idx += 256u) {
        int cy = int(idx / 22u);
        int cx = int(idx % 22u);
        tile_cfa[idx] = load_cfa_global(src_cfa_group, dp, wg_x + cx - 3, y_base + cy - 3);
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);

    for (uint idx = tid; idx < 324u; idx += 256u) {
        int gy = int(idx / 18u);
        int gx = int(idx % 18u);
        tile_green[idx] = compute_green_tile(tile_cfa, dp.bayer, wg_x, y_base, gx, gy);
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);

    if (gid.x >= dp.src_w || gid.y >= dp.band_h) return;

    int x = int(gid.x);
    int y = int(dp.band_y0 + gid.y);
    int w = int(dp.src_w);
    int bh = int(dp.band_h);
    int tc_x = int(lid.x) + 3;
    int tc_y = int(lid.y) + 3;
    int tg_x = int(lid.x) + 1;
    int tg_y = int(lid.y) + 1;

    int dx_w = (x == 0) ? 0 : -1;
    int dx_e = (x + 1 >= w) ? 0 : 1;
    int dy_n = (int(gid.y) == 0) ? 0 : -1;
    int dy_s = (int(gid.y) + 1 >= bh) ? 0 : 1;

    float g = float(tile_green[tg_y * 18 + tg_x]);
    float c = float(tile_cfa[tc_y * 22 + tc_x]);
    uint col = cfa_color(x, y, dp.bayer);

    float r, b;
    if (col == 0u || col == 2u) {
        float d_nw = float(tile_cfa[(tc_y - 1) * 22 + (tc_x - 1)]) - float(tile_green[(tg_y + dy_n) * 18 + (tg_x + dx_w)]);
        float d_ne = float(tile_cfa[(tc_y - 1) * 22 + (tc_x + 1)]) - float(tile_green[(tg_y + dy_n) * 18 + (tg_x + dx_e)]);
        float d_sw = float(tile_cfa[(tc_y + 1) * 22 + (tc_x - 1)]) - float(tile_green[(tg_y + dy_s) * 18 + (tg_x + dx_w)]);
        float d_se = float(tile_cfa[(tc_y + 1) * 22 + (tc_x + 1)]) - float(tile_green[(tg_y + dy_s) * 18 + (tg_x + dx_e)]);

        float d_p = (d_nw - d_se) * (d_nw - d_se);
        float d_q = (d_ne - d_sw) * (d_ne - d_sw);
        float wp = 1.0f / (d_p + 1e-6f);
        float wq = 1.0f / (d_q + 1e-6f);
        float opp = max(0.0f, g + (wp * 0.5f * (d_nw + d_se) + wq * 0.5f * (d_ne + d_sw)) / (wp + wq));
        if (col == 0u) { r = c; b = opp; } else { r = opp; b = c; }
    } else {
        float d_w = float(tile_cfa[tc_y * 22 + (tc_x - 1)]) - float(tile_green[tg_y * 18 + (tg_x + dx_w)]);
        float d_e = float(tile_cfa[tc_y * 22 + (tc_x + 1)]) - float(tile_green[tg_y * 18 + (tg_x + dx_e)]);
        float d_n = float(tile_cfa[(tc_y - 1) * 22 + tc_x]) - float(tile_green[(tg_y + dy_n) * 18 + tg_x]);
        float d_s = float(tile_cfa[(tc_y + 1) * 22 + tc_x]) - float(tile_green[(tg_y + dy_s) * 18 + tg_x]);

        float h_val = max(0.0f, g + 0.5f * (d_w + d_e));
        float v_val = max(0.0f, g + 0.5f * (d_n + d_s));
        bool r_on_row = (cfa_color(x + 1, y, dp.bayer) == 0u);
        r = r_on_row ? h_val : v_val;
        b = r_on_row ? v_val : h_val;
    }

    uint out_idx = batch_slot * bu_d.rgb_stride + gid.y * dp.src_w + gid.x;
    rgb_batch_out[out_idx] = half4(half(r), half(g), half(b), 1.0h);
}

// ---------- Kernel 2: Batched 3D homography warp -> tiled half4 strip_all ----------

static inline float4 catmull_rom_weights(float t) {
    float t2 = t * t;
    float t3 = t2 * t;
    return float4(
        -0.5f * t3 +        t2 - 0.5f * t,
         1.5f * t3 - 2.5f * t2 + 1.0f,
        -1.5f * t3 + 2.0f * t2 + 0.5f * t,
         0.5f * t3 - 0.5f * t2
    );
}

static inline float3 sample_rgb_batch(device const half4* rgb_batch_in, uint slot_base, int x, int y, int w, int band_y0, int band_h) {
    int cx = clamp(x, 0, w - 1);
    int cy = clamp(y - band_y0, 0, band_h - 1);
    return float3(rgb_batch_in[slot_base + uint(cy * w + cx)].xyz);
}

kernel void warp_rgb_batch(
    device const half4* rgb_batch_in       [[buffer(0)]],
    device half4* strip_all_w              [[buffer(1)]],
    constant WarpParams* warp_params       [[buffer(2)]],
    constant BatchUniform& bu_w            [[buffer(3)]],
    uint3 gid                              [[thread_position_in_grid]]
) {
    uint batch_slot = gid.z;
    if (batch_slot >= bu_w.batch_len) return;

    constant WarpParams& wp = warp_params[bu_w.batch_start + batch_slot];
    if (gid.x >= wp.out_w || gid.y >= wp.strip_h) return;

    uint pix = gid.y * wp.out_w + gid.x;
    uint tile_id = pix >> 5u;
    uint lane = pix & 31u;
    uint out_idx = (tile_id * wp.n_frames + wp.frame_idx) * 32u + lane;

    float rx = float(int(gid.x) + wp.ox);
    float ry = float(int(wp.y0 + gid.y) + wp.oy);

    float denom = wp.h20 * rx + wp.h21 * ry + wp.h22;
    if (fabs(denom) < 1e-8f) {
        strip_all_w[out_idx] = half4(0.0h);
        return;
    }
    float sx = (wp.h00 * rx + wp.h01 * ry + wp.h02) / denom;
    float sy = (wp.h10 * rx + wp.h11 * ry + wp.h12) / denom;

    int w = int(wp.src_w);
    int h = int(wp.src_h);
    if (sx < 0.0f || sy < 0.0f || sx > float(w - 1) || sy > float(h - 1)) {
        strip_all_w[out_idx] = half4(0.0h);
        return;
    }

    int x0 = int(floor(sx));
    int y0 = int(floor(sy));
    float fx = sx - float(x0);
    float fy = sy - float(y0);
    int by0 = int(wp.band_y0);
    int bh = int(wp.band_h);
    uint slot_base = batch_slot * bu_w.rgb_stride;

    float3 rgb;
    if (wp.interp == 0u) {
        int x1 = min(x0 + 1, w - 1);
        int y1 = min(y0 + 1, h - 1);
        float3 c00 = sample_rgb_batch(rgb_batch_in, slot_base, x0, y0, w, by0, bh);
        float3 c10 = sample_rgb_batch(rgb_batch_in, slot_base, x1, y0, w, by0, bh);
        float3 c01 = sample_rgb_batch(rgb_batch_in, slot_base, x0, y1, w, by0, bh);
        float3 c11 = sample_rgb_batch(rgb_batch_in, slot_base, x1, y1, w, by0, bh);
        rgb = mix(mix(c00, c10, fx), mix(c01, c11, fx), fy);
    } else {
        float4 wx = catmull_rom_weights(fx);
        float4 wy = catmull_rom_weights(fy);
        float3 acc = float3(0.0f);
        float3 c_min = float3(1e30f);
        float3 c_max = float3(-1e30f);
        for (int j = 0; j < 4; ++j) {
            int sy_i = clamp(y0 + j - 1, 0, h - 1);
            float3 row_acc = float3(0.0f);
            for (int i = 0; i < 4; ++i) {
                int sx_i = clamp(x0 + i - 1, 0, w - 1);
                float3 s = sample_rgb_batch(rgb_batch_in, slot_base, sx_i, sy_i, w, by0, bh);
                if ((i == 1 || i == 2) && (j == 1 || j == 2)) {
                    c_min = min(c_min, s);
                    c_max = max(c_max, s);
                }
                row_acc += s * wx[i];
            }
            acc += row_acc * wy[j];
        }
        rgb = clamp(acc, c_min, max(c_max * 1.25f, c_max));
    }

    rgb = float3(
        rgb.x * wp.scale_r + wp.offset_r,
        rgb.y * wp.scale_g + wp.offset_g,
        rgb.z * wp.scale_b + wp.offset_b
    );
    float fw = 1.0f;
    if (wp.feather_px > 0.0f) {
        float edge_d = min(min(sx, float(w - 1) - sx), min(sy, float(h - 1) - sy));
        float t = clamp(edge_d / wp.feather_px, 0.0f, 1.0f);
        fw = max(1e-3f, t * t * (3.0f - 2.0f * t));
    }
    strip_all_w[out_idx] = half4(half(rgb.x), half(rgb.y), half(rgb.z), half(fw));
}

// ---------- Kernel 3: L2-resident zero-division Winsorized sigma-clipped stacking ----------

kernel void winsorized_stack_strip(
    device const half4* strip_all_s        [[buffer(0)]],
    device const float* weights_s          [[buffer(1)]],
    device float* out_r                    [[buffer(2)]],
    device float* out_g                    [[buffer(3)]],
    device float* out_b                    [[buffer(4)]],
    constant StackParams& sp               [[buffer(5)]],
    uint gid                               [[thread_position_in_grid]]
) {
    uint pix = gid;
    if (pix >= sp.n_pixels) return;

    uint tile_id = pix >> 5u;
    uint lane = pix & 31u;
    uint tile_base = tile_id * sp.n_frames * 32u + lane;

    uint count = 0u;
    float3 v0 = float3(0.0f);
    float3 sum_d = float3(0.0f);
    float3 sum_d2 = float3(0.0f);
    for (uint f = 0u; f < sp.n_frames; ++f) {
        half4 p = strip_all_s[tile_base + f * 32u];
        if (p.w > 0.0h) {
            float3 v = float3(p.xyz);
            if (count == 0u) v0 = v;
            float3 d = v - v0;
            sum_d += d;
            sum_d2 += d * d;
            count += 1u;
        }
    }
    if (count == 0u) {
        out_r[pix] = 0.0f;
        out_g[pix] = 0.0f;
        out_b[pix] = 0.0f;
        return;
    }
    if (count <= 2u) {
        float wsum = 0.0f;
        float3 vsum = float3(0.0f);
        for (uint f = 0u; f < sp.n_frames; ++f) {
            half4 p = strip_all_s[tile_base + f * 32u];
            if (p.w > 0.0h) {
                float w = weights_s[f] * float(p.w);
                vsum += float3(p.xyz) * w;
                wsum += w;
            }
        }
        float3 ov = (wsum > 0.0f) ? (vsum / wsum) : float3(0.0f);
        out_r[pix] = ov.x;
        out_g[pix] = ov.y;
        out_b[pix] = ov.z;
        return;
    }

    float inv_n = 1.0f / float(count);
    float3 mean_d = sum_d * inv_n;
    float3 center = v0 + mean_d;
    float3 sigma = sqrt(max((sum_d2 - sum_d * mean_d) * inv_n, float3(0.0f)));
    bool3 done = (sigma < float3(1e-7f));

    for (uint it = 0u; it < sp.max_iters; ++it) {
        if (all(done)) break;
        float3 lo = center - 1.5f * sigma;
        float3 hi = center + 1.5f * sigma;
        float3 w_sum = float3(0.0f);
        float3 w_sum2 = float3(0.0f);
        for (uint f = 0u; f < sp.n_frames; ++f) {
            half4 p = strip_all_s[tile_base + f * 32u];
            if (p.w > 0.0h) {
                float3 vc = clamp(float3(p.xyz), lo, hi);
                float3 d = vc - center;
                w_sum += d;
                w_sum2 += d * d;
            }
        }
        float3 w_mean = w_sum * inv_n;
        float3 new_center = center + w_mean;
        float3 new_sigma = 1.134f * sqrt(max((w_sum2 - w_sum * w_mean) * inv_n, float3(0.0f)));
        bool3 conv = fabs(new_sigma - sigma) <= 1e-5f * max(sigma, float3(1e-6f));
        center = select(new_center, center, done);
        sigma = select(new_sigma, sigma, done);
        done = done || conv || (sigma < float3(1e-7f));
    }

    float3 lo_cut = center - sp.sigma_low * sigma;
    float3 hi_cut = center + sp.sigma_high * sigma;
    bool3 flat = (sigma < float3(1e-7f));
    float3 wsum = float3(0.0f);
    float3 vsum = float3(0.0f);
    for (uint f = 0u; f < sp.n_frames; ++f) {
        half4 p = strip_all_s[tile_base + f * 32u];
        if (p.w > 0.0h) {
            float3 v = float3(p.xyz);
            bool3 keep = flat || ((v >= lo_cut) && (v <= hi_cut));
            float3 w = select(float3(0.0f), float3(weights_s[f] * float(p.w)), keep);
            vsum += v * w;
            wsum += w;
        }
    }
    float3 ov = select(center, vsum / max(wsum, float3(1e-30f)), wsum > float3(0.0f));
    out_r[pix] = ov.x;
    out_g[pix] = ov.y;
    out_b[pix] = ov.z;
}

// ---------- Kernel 4: Batched 3D CFA Bayer Drizzle ----------

static inline float load_cfa_drizzle(device const half* cfa_group, constant DrizzleParams& dp, int x, int y) {
    int w = int(dp.src_w);
    int ly = clamp(y - int(dp.cfa_y0), 0, int(dp.cfa_h) - 1);
    return float(cfa_group[dp.cfa_half_offset + uint(ly * w + x)]);
}

kernel void drizzle_cfa_batch(
    device const half* drizzle_cfa_group   [[buffer(0)]],
    device DrizzleSlot* strip_drizzle_w    [[buffer(1)]],
    constant DrizzleParams* drizzle_params [[buffer(2)]],
    constant BatchUniform& bu_dz           [[buffer(3)]],
    uint3 gid                              [[thread_position_in_grid]]
) {
    uint batch_slot = gid.z;
    if (batch_slot >= bu_dz.batch_len) return;

    constant DrizzleParams& dp = drizzle_params[bu_dz.batch_start + batch_slot];
    if (gid.x >= dp.out_w || gid.y >= dp.strip_h) return;

    uint pix = gid.y * dp.out_w + gid.x;
    uint tile_id = pix >> 5u;
    uint lane = pix & 31u;
    uint out_idx = (tile_id * dp.n_frames + dp.frame_idx) * 32u + lane;

    float rx = float(dp.ox) + (float(gid.x) + 0.5f) * dp.inv_scale - 0.5f;
    float ry = float(dp.oy) + (float(dp.y0 + gid.y) + 0.5f) * dp.inv_scale - 0.5f;

    float denom = dp.h20 * rx + dp.h21 * ry + dp.h22;
    if (fabs(denom) < 1e-8f) {
        strip_drizzle_w[out_idx] = DrizzleSlot{half2(0.0h), half2(0.0h), half2(0.0h), half2(0.0h)};
        return;
    }
    float sx = (dp.h00 * rx + dp.h01 * ry + dp.h02) / denom;
    float sy = (dp.h10 * rx + dp.h11 * ry + dp.h12) / denom;

    int w = int(dp.src_w);
    int h = int(dp.src_h);
    float h_out = 0.5f * dp.inv_scale;
    float h_drop = 0.5f * dp.pixfrac;
    float reach = h_out + h_drop;

    if (sx < -reach || sy < -reach || sx > float(w - 1) + reach || sy > float(h - 1) + reach) {
        strip_drizzle_w[out_idx] = DrizzleSlot{half2(0.0h), half2(0.0h), half2(0.0h), half2(0.0h)};
        return;
    }

    int ix_min = max(0, int(floor(sx - reach + 1.0f)));
    int ix_max = min(w - 1, int(floor(sx + reach)));
    int iy_min = max(0, int(floor(sy - reach + 1.0f)));
    int iy_max = min(h - 1, int(floor(sy + reach)));

    float3 sum_v = float3(0.0f);
    float3 sum_w = float3(0.0f);

    for (int iy = iy_min; iy <= iy_max; ++iy) {
        float oy = min(sy + h_out, float(iy) + h_drop) - max(sy - h_out, float(iy) - h_drop);
        if (oy <= 0.0f) continue;
        for (int ix = ix_min; ix <= ix_max; ++ix) {
            float ox = min(sx + h_out, float(ix) + h_drop) - max(sx - h_out, float(ix) - h_drop);
            if (ox <= 0.0f) continue;
            float area = ox * oy;
            float raw = load_cfa_drizzle(drizzle_cfa_group, dp, ix, iy);
            uint col = cfa_color(ix, iy, dp.bayer);
            if (col == 0u) {
                sum_v.x += (raw * dp.scale_r + dp.offset_r) * area;
                sum_w.x += area;
            } else if (col == 1u) {
                sum_v.y += (raw * dp.scale_g + dp.offset_g) * area;
                sum_w.y += area;
            } else {
                sum_v.z += (raw * dp.scale_b + dp.offset_b) * area;
                sum_w.z += area;
            }
        }
    }

    float vr = (sum_w.x > 0.0f) ? (sum_v.x / sum_w.x) : 0.0f;
    float vg = (sum_w.y > 0.0f) ? (sum_v.y / sum_w.y) : 0.0f;
    float vb = (sum_w.z > 0.0f) ? (sum_v.z / sum_w.z) : 0.0f;

    strip_drizzle_w[out_idx] = DrizzleSlot{
        half2(half(vr), half(sum_w.x)),
        half2(half(vg), half(sum_w.y)),
        half2(half(vb), half(sum_w.z)),
        half2(0.0h)
    };
}

// ---------- Kernel 5: Vectorized 3-channel Winsorized drizzle stacking ----------

kernel void drizzle_stack_strip(
    device const DrizzleSlot* strip_drizzle_s [[buffer(0)]],
    device const float* dz_weights_s          [[buffer(1)]],
    device float* dz_out_r                    [[buffer(2)]],
    device float* dz_out_g                    [[buffer(3)]],
    device float* dz_out_b                    [[buffer(4)]],
    constant StackParams& dz_sp               [[buffer(5)]],
    uint gid                                  [[thread_position_in_grid]]
) {
    uint pix = gid;
    if (pix >= dz_sp.n_pixels) return;

    uint tile_id = pix >> 5u;
    uint lane = pix & 31u;
    uint tile_base = tile_id * dz_sp.n_frames * 32u + lane;

    uint3 count = uint3(0u);
    float3 v0 = float3(0.0f);
    float3 sum_d = float3(0.0f);
    float3 sum_d2 = float3(0.0f);

    for (uint f = 0u; f < dz_sp.n_frames; ++f) {
        DrizzleSlot p = strip_drizzle_s[tile_base + f * 32u];
        float3 v = float3(float(p.r.x), float(p.g.x), float(p.b.x));
        bool3 valid = bool3(p.r.y > 0.0h, p.g.y > 0.0h, p.b.y > 0.0h);
        bool3 is_first = valid && (count == uint3(0u));
        v0 = select(v0, v, is_first);
        float3 d = select(float3(0.0f), v - v0, valid);
        sum_d += d;
        sum_d2 += d * d;
        count += select(uint3(0u), uint3(1u), valid);
    }

    if (all(count == uint3(0u))) {
        dz_out_r[pix] = 0.0f;
        dz_out_g[pix] = 0.0f;
        dz_out_b[pix] = 0.0f;
        return;
    }

    float3 inv_n = 1.0f / max(float3(count), float3(1.0f));
    float3 mean_d = sum_d * inv_n;
    float3 center = v0 + mean_d;
    float3 sigma = sqrt(max((sum_d2 - sum_d * mean_d) * inv_n, float3(0.0f)));
    bool3 done = (count <= uint3(2u)) || (sigma < float3(1e-7f));

    for (uint it = 0u; it < dz_sp.max_iters; ++it) {
        if (all(done)) break;
        float3 lo = center - 1.5f * sigma;
        float3 hi = center + 1.5f * sigma;
        float3 w_sum = float3(0.0f);
        float3 w_sum2 = float3(0.0f);
        for (uint f = 0u; f < dz_sp.n_frames; ++f) {
            DrizzleSlot p = strip_drizzle_s[tile_base + f * 32u];
            float3 v = float3(float(p.r.x), float(p.g.x), float(p.b.x));
            bool3 valid = bool3(p.r.y > 0.0h, p.g.y > 0.0h, p.b.y > 0.0h);
            float3 vc = clamp(v, lo, hi);
            float3 d = select(float3(0.0f), vc - center, valid);
            w_sum += d;
            w_sum2 += d * d;
        }
        float3 w_mean = w_sum * inv_n;
        float3 new_center = center + w_mean;
        float3 new_sigma = 1.134f * sqrt(max((w_sum2 - w_sum * w_mean) * inv_n, float3(0.0f)));
        bool3 conv = fabs(new_sigma - sigma) <= 1e-5f * max(sigma, float3(1e-6f));
        center = select(new_center, center, done);
        sigma = select(new_sigma, sigma, done);
        done = done || conv || (sigma < float3(1e-7f));
    }

    float3 lo_cut = center - dz_sp.sigma_low * sigma;
    float3 hi_cut = center + dz_sp.sigma_high * sigma;
    bool3 keep_all = (count <= uint3(2u)) || (sigma < float3(1e-7f));
    float3 wsum = float3(0.0f);
    float3 vsum = float3(0.0f);
    for (uint f = 0u; f < dz_sp.n_frames; ++f) {
        DrizzleSlot p = strip_drizzle_s[tile_base + f * 32u];
        float3 v = float3(float(p.r.x), float(p.g.x), float(p.b.x));
        float3 dw = float3(float(p.r.y), float(p.g.y), float(p.b.y));
        bool3 valid = dw > float3(0.0f);
        bool3 keep = valid && (keep_all || ((v >= lo_cut) && (v <= hi_cut)));
        float3 w = select(float3(0.0f), dw * dz_weights_s[f], keep);
        vsum += v * w;
        wsum += w;
    }
    float3 fallback = select(float3(0.0f), center, count > uint3(0u));
    float3 ov = select(fallback, vsum / max(wsum, float3(1e-30f)), wsum > float3(0.0f));
    dz_out_r[pix] = ov.x;
    dz_out_g[pix] = ov.y;
    dz_out_b[pix] = ov.z;
}
