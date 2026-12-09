// Apple Metal compute kernels for:
//   1. 2-pass RCD (Ratio-Corrected / directional color-difference) CFA demosaicing on a source band
//   2. Clamped Catmull-Rom bicubic (or bilinear) homography warping + add+scale normalization
//   3. Weighted Winsorized sigma-clipped stacking in full 32-bit float3
//
// Input CFA frames are stored as IEEE 754 half (f16, 2 B/px) for 2x denser RAM/GPU footprint,
// while demosaicing, warping, and Winsorized stacking run in full 32-bit float.

#include <metal_stdlib>
using namespace metal;

struct DebayerParams {
    uint src_w;
    uint src_h;
    uint band_y0;       // first source row in this band
    uint band_h;        // number of source rows in this band
    uint bayer;         // 0=RGGB, 1=GRBG, 2=GBRG, 3=BGGR
};

struct WarpParams {
    uint src_w;
    uint src_h;
    uint band_y0;       // first source row present in rgb_band
    uint band_h;        // height of rgb_band
    uint out_w;
    uint strip_h;
    uint y0;            // starting output row of this strip
    int  ox;            // output canvas origin offset in reference coordinates
    int  oy;
    uint interp;        // 0=bilinear, 1=bicubic (clamped Catmull-Rom)
    // Inverse homography H: reference (rx, ry) -> source (sx, sy)
    float h00, h01, h02;
    float h10, h11, h12;
    float h20, h21, h22;
    // Per-channel add+scale normalization: out_c = raw_c * scale_c + offset_c
    float scale_r, scale_g, scale_b;
    float offset_r, offset_g, offset_b;
};

struct StackParams {
    uint n_frames;
    uint n_pixels;      // strip_h * out_w
    float sigma_low;
    float sigma_high;
    uint max_iters;
};

// Return CFA color at (x, y): 0=R, 1=G, 2=B
inline uint cfa_color(int x, int y, uint bayer) {
    uint px = uint(x) & 1u;
    uint py = uint(y) & 1u;
    if (bayer == 0u) return (py == 0u) ? (px == 0u ? 0u : 1u) : (px == 0u ? 1u : 2u);
    if (bayer == 1u) return (py == 0u) ? (px == 0u ? 1u : 0u) : (px == 0u ? 2u : 1u);
    if (bayer == 2u) return (py == 0u) ? (px == 0u ? 1u : 2u) : (px == 0u ? 0u : 1u);
    return (py == 0u) ? (px == 0u ? 2u : 1u) : (px == 0u ? 1u : 0u);
}

inline float sample_cfa(device const half* src, int x, int y, int w, int h) {
    int cx = clamp(x, 0, w - 1);
    int cy = clamp(y, 0, h - 1);
    return float(src[cy * w + cx]);
}

inline float sample_green(device const float* green_band, int x, int y, int w, int band_y0, int band_h) {
    int cx = clamp(x, 0, w - 1);
    int cy = clamp(y - band_y0, 0, band_h - 1);
    return green_band[cy * w + cx];
}

// Kernel 1a: RCD Pass 1 — directional gradient-weighted green channel reconstruction.
kernel void rcd_green_band(
    device const half* src_cfa [[buffer(0)]],
    device float* green_band   [[buffer(1)]],
    constant DebayerParams& p  [[buffer(2)]],
    uint2 gid                  [[thread_position_in_grid]])
{
    if (gid.x >= p.src_w || gid.y >= p.band_h) return;
    int x = int(gid.x);
    int y = int(p.band_y0 + gid.y);
    int w = int(p.src_w);
    int h = int(p.src_h);
    uint out_idx = gid.y * p.src_w + gid.x;

    float c = sample_cfa(src_cfa, x, y, w, h);
    if (cfa_color(x, y, p.bayer) == 1u) {
        green_band[out_idx] = c;
        return;
    }

    float n1 = sample_cfa(src_cfa, x, y - 1, w, h);
    float s1 = sample_cfa(src_cfa, x, y + 1, w, h);
    float w1 = sample_cfa(src_cfa, x - 1, y, w, h);
    float e1 = sample_cfa(src_cfa, x + 1, y, w, h);
    float n2 = sample_cfa(src_cfa, x, y - 2, w, h);
    float s2 = sample_cfa(src_cfa, x, y + 2, w, h);
    float w2 = sample_cfa(src_cfa, x - 2, y, w, h);
    float e2 = sample_cfa(src_cfa, x + 2, y, w, h);
    float nw = sample_cfa(src_cfa, x - 1, y - 1, w, h);
    float ne = sample_cfa(src_cfa, x + 1, y - 1, w, h);
    float sw = sample_cfa(src_cfa, x - 1, y + 1, w, h);
    float se = sample_cfa(src_cfa, x + 1, y + 1, w, h);

    // Second-order vertical & horizontal directional energy (RCD-style)
    float dv = (n1 - s1) * (n1 - s1)
             + (2.0f * c - n2 - s2) * (2.0f * c - n2 - s2) * 0.5f
             + 0.5f * ((nw - sw) * (nw - sw) + (ne - se) * (ne - se));
    float dh = (w1 - e1) * (w1 - e1)
             + (2.0f * c - w2 - e2) * (2.0f * c - w2 - e2) * 0.5f
             + 0.5f * ((nw - ne) * (nw - ne) + (sw - se) * (sw - se));

    // Directional green estimates with mild chroma-Laplacian detail injection (clamped against ringing)
    float g_v = 0.5f * (n1 + s1) + 0.25f * (2.0f * c - n2 - s2);
    float g_h = 0.5f * (w1 + e1) + 0.25f * (2.0f * c - w2 - e2);

    float eps = 1e-6f;
    float wv = 1.0f / (dv + eps);
    float wh = 1.0f / (dh + eps);
    float g = (wv * g_v + wh * g_h) / (wv + wh);

    // Guard against negative undershoot around bright undersampled stars
    float g_min = min(min(n1, s1), min(w1, e1));
    float g_max = max(max(n1, s1), max(w1, e1));
    green_band[out_idx] = clamp(g, g_min * 0.5f, max(g_max * 1.5f, g_max + 1e-5f));
}

// Kernel 1b: RCD Pass 2 — directional color-difference (R-G, B-G) interpolation using reconstructed G.
kernel void rcd_chroma_band(
    device const half* src_cfa    [[buffer(0)]],
    device const float* green_band[[buffer(1)]],
    device float4* rgb_band       [[buffer(2)]],
    constant DebayerParams& p     [[buffer(3)]],
    uint2 gid                     [[thread_position_in_grid]])
{
    if (gid.x >= p.src_w || gid.y >= p.band_h) return;
    int x = int(gid.x);
    int y = int(p.band_y0 + gid.y);
    int w = int(p.src_w);
    int h = int(p.src_h);
    int by0 = int(p.band_y0);
    int bh = int(p.band_h);
    uint out_idx = gid.y * p.src_w + gid.x;

    float g = green_band[out_idx];
    float c = sample_cfa(src_cfa, x, y, w, h);
    uint col = cfa_color(x, y, p.bayer);

    float r, b;
    if (col == 0u || col == 2u) {
        // Opposite chroma from 4 diagonal neighbors via P/Q directional color-difference weighting
        float d_nw = sample_cfa(src_cfa, x - 1, y - 1, w, h) - sample_green(green_band, x - 1, y - 1, w, by0, bh);
        float d_ne = sample_cfa(src_cfa, x + 1, y - 1, w, h) - sample_green(green_band, x + 1, y - 1, w, by0, bh);
        float d_sw = sample_cfa(src_cfa, x - 1, y + 1, w, h) - sample_green(green_band, x - 1, y + 1, w, by0, bh);
        float d_se = sample_cfa(src_cfa, x + 1, y + 1, w, h) - sample_green(green_band, x + 1, y + 1, w, by0, bh);

        float dp = (d_nw - d_se) * (d_nw - d_se);
        float dq = (d_ne - d_sw) * (d_ne - d_sw);
        float eps = 1e-6f;
        float wp = 1.0f / (dp + eps);
        float wq = 1.0f / (dq + eps);
        float opp_diff = (wp * 0.5f * (d_nw + d_se) + wq * 0.5f * (d_ne + d_sw)) / (wp + wq);
        float opp = max(0.0f, g + opp_diff);

        if (col == 0u) {
            r = c;
            b = opp;
        } else {
            r = opp;
            b = c;
        }
    } else {
        // G site: interpolate H and V color differences directly from adjacent R/B sites
        float d_w = sample_cfa(src_cfa, x - 1, y, w, h) - sample_green(green_band, x - 1, y, w, by0, bh);
        float d_e = sample_cfa(src_cfa, x + 1, y, w, h) - sample_green(green_band, x + 1, y, w, by0, bh);
        float d_n = sample_cfa(src_cfa, x, y - 1, w, h) - sample_green(green_band, x, y - 1, w, by0, bh);
        float d_s = sample_cfa(src_cfa, x, y + 1, w, h) - sample_green(green_band, x, y + 1, w, by0, bh);

        float h_val = max(0.0f, g + 0.5f * (d_w + d_e));
        float v_val = max(0.0f, g + 0.5f * (d_n + d_s));
        bool r_on_row = (cfa_color(x + 1, y, p.bayer) == 0u);
        r = r_on_row ? h_val : v_val;
        b = r_on_row ? v_val : h_val;
    }

    rgb_band[out_idx] = float4(r, g, b, 1.0f);
}

// Catmull-Rom cubic spline weights for fractional offset t in [0, 1]
inline float4 catmull_rom_weights(float t) {
    float t2 = t * t;
    float t3 = t2 * t;
    return float4(
        -0.5f * t3 +        t2 - 0.5f * t,
         1.5f * t3 - 2.5f * t2 + 1.0f,
        -1.5f * t3 + 2.0f * t2 + 0.5f * t,
         0.5f * t3 - 0.5f * t2
    );
}

inline float3 sample_rgb_band(device const float4* rgb_band, int x, int y, int w, int band_y0, int band_h) {
    int cx = clamp(x, 0, w - 1);
    int cy = clamp(y - band_y0, 0, band_h - 1);
    return rgb_band[cy * w + cx].xyz;
}

// Kernel 2: homography warp (clamped bicubic or bilinear) from debayered rgb_band + add+scale norm.
kernel void warp_rgb_frame(
    device const float4* rgb_band [[buffer(0)]],
    device float4* strip_frame    [[buffer(1)]],   // .rgb = warped pixel, .a = 1.0 if valid else 0.0
    constant WarpParams& p        [[buffer(2)]],
    uint2 gid                     [[thread_position_in_grid]])
{
    if (gid.x >= p.out_w || gid.y >= p.strip_h) return;
    uint out_idx = gid.y * p.out_w + gid.x;

    float rx = float(int(gid.x) + p.ox);
    float ry = float(int(p.y0 + gid.y) + p.oy);

    float denom = p.h20 * rx + p.h21 * ry + p.h22;
    if (fabs(denom) < 1e-8f) {
        strip_frame[out_idx] = float4(0.0f);
        return;
    }
    float sx = (p.h00 * rx + p.h01 * ry + p.h02) / denom;
    float sy = (p.h10 * rx + p.h11 * ry + p.h12) / denom;

    int w = int(p.src_w);
    int h = int(p.src_h);
    if (sx < 0.0f || sy < 0.0f || sx > float(w - 1) || sy > float(h - 1)) {
        strip_frame[out_idx] = float4(0.0f);
        return;
    }

    int x0 = int(floor(sx));
    int y0 = int(floor(sy));
    float fx = sx - float(x0);
    float fy = sy - float(y0);
    int by0 = int(p.band_y0);
    int bh = int(p.band_h);

    float3 rgb;
    if (p.interp == 0u) {
        int x1 = min(x0 + 1, w - 1);
        int y1 = min(y0 + 1, h - 1);
        float3 c00 = sample_rgb_band(rgb_band, x0, y0, w, by0, bh);
        float3 c10 = sample_rgb_band(rgb_band, x1, y0, w, by0, bh);
        float3 c01 = sample_rgb_band(rgb_band, x0, y1, w, by0, bh);
        float3 c11 = sample_rgb_band(rgb_band, x1, y1, w, by0, bh);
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
                float3 s = sample_rgb_band(rgb_band, sx_i, sy_i, w, by0, bh);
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

    rgb.x = rgb.x * p.scale_r + p.offset_r;
    rgb.y = rgb.y * p.scale_g + p.offset_g;
    rgb.z = rgb.z * p.scale_b + p.offset_b;

    strip_frame[out_idx] = float4(rgb, 1.0f);
}

// Kernel 3: weighted Winsorized sigma-clipped stacking across all frames for each pixel in a strip.
kernel void winsorized_stack_strip(
    device const float4* strip_all [[buffer(0)]],  // [frame * n_pixels + pix]
    device const float* weights    [[buffer(1)]],  // [n_frames]
    device float* out_r            [[buffer(2)]],  // [n_pixels]
    device float* out_g            [[buffer(3)]],  // [n_pixels]
    device float* out_b            [[buffer(4)]],  // [n_pixels]
    constant StackParams& p        [[buffer(5)]],
    uint pix                       [[thread_position_in_grid]])
{
    if (pix >= p.n_pixels) return;

    uint count = 0u;
    float3 center = float3(0.0f);
    float3 m2 = float3(0.0f);
    for (uint f = 0u; f < p.n_frames; ++f) {
        float4 s = strip_all[f * p.n_pixels + pix];
        if (s.w > 0.5f) {
            float3 v = s.xyz;
            count += 1u;
            float3 delta = v - center;
            center += delta / float(count);
            m2 += delta * (v - center);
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
        for (uint f = 0u; f < p.n_frames; ++f) {
            float4 s = strip_all[f * p.n_pixels + pix];
            if (s.w > 0.5f) {
                float w = weights[f];
                vsum += s.xyz * w;
                wsum += w;
            }
        }
        float3 out_val = (wsum > 0.0f) ? (vsum / wsum) : float3(0.0f);
        out_r[pix] = out_val.x;
        out_g[pix] = out_val.y;
        out_b[pix] = out_val.z;
        return;
    }

    float inv_n = 1.0f / float(count);
    float3 sigma = sqrt(max(m2 * inv_n, float3(0.0f)));
    bool3 done = (sigma < float3(1e-7f));

    for (uint it = 0u; it < p.max_iters; ++it) {
        if (all(done)) break;
        float3 lo = center - 1.5f * sigma;
        float3 hi = center + 1.5f * sigma;
        uint k = 0u;
        float3 new_center = float3(0.0f);
        float3 new_m2 = float3(0.0f);
        for (uint f = 0u; f < p.n_frames; ++f) {
            float4 s = strip_all[f * p.n_pixels + pix];
            if (s.w > 0.5f) {
                float3 vc = clamp(s.xyz, lo, hi);
                k += 1u;
                float3 d = vc - new_center;
                new_center += d / float(k);
                new_m2 += d * (vc - new_center);
            }
        }
        float3 new_sigma = 1.134f * sqrt(max(new_m2 * inv_n, float3(0.0f)));
        bool3 conv = fabs(new_sigma - sigma) <= 1e-5f * max(sigma, float3(1e-6f));
        center = select(new_center, center, done);
        sigma = select(new_sigma, sigma, done);
        done = done | conv | (sigma < float3(1e-7f));
    }

    float3 lo_cut = center - p.sigma_low * sigma;
    float3 hi_cut = center + p.sigma_high * sigma;
    bool3 flat = (sigma < float3(1e-7f));
    float3 wsum = float3(0.0f);
    float3 vsum = float3(0.0f);
    for (uint f = 0u; f < p.n_frames; ++f) {
        float4 s = strip_all[f * p.n_pixels + pix];
        if (s.w > 0.5f) {
            float3 v = s.xyz;
            bool3 keep = flat | ((v >= lo_cut) & (v <= hi_cut));
            float3 w = select(float3(0.0f), float3(weights[f]), keep);
            vsum += v * w;
            wsum += w;
        }
    }
    float3 out_val = select(center, vsum / max(wsum, float3(1e-30f)), wsum > float3(0.0f));
    out_r[pix] = out_val.x;
    out_g[pix] = out_val.y;
    out_b[pix] = out_val.z;
}
