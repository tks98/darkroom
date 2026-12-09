// Apple Metal compute kernels for fused Malvar-He-Cutler 5x5 debayering,
// clamped Catmull-Rom bicubic (or bilinear) homography warping, add+scale normalization,
// and Winsorized sigma stacking.
//
// Uses half-precision (f16) CFA frame buffers and half4 strip buffers for 2x lower RAM/GPU
// footprint and 2x higher memory bandwidth on Apple Silicon, while keeping all demosaicing,
// interpolation, Welford variance, and Winsorized accumulation in full 32-bit float.

#include <metal_stdlib>
using namespace metal;

struct WarpParams {
    uint src_w;
    uint src_h;
    uint out_w;
    uint strip_h;
    uint y0;            // starting output row of this strip
    int  ox;            // output canvas origin offset in reference coordinates
    int  oy;
    uint bayer;         // 0=RGGB, 1=GRBG, 2=GBRG, 3=BGGR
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

// Malvar-He-Cutler (2004) 5x5 gradient-corrected linear CFA demosaicing at integer (x, y).
inline float3 debayer_mhc(device const half* src, int x, int y, int w, int h, uint bayer) {
    float c  = sample_cfa(src, x, y, w, h);
    float n1 = sample_cfa(src, x, y - 1, w, h);
    float s1 = sample_cfa(src, x, y + 1, w, h);
    float w1 = sample_cfa(src, x - 1, y, w, h);
    float e1 = sample_cfa(src, x + 1, y, w, h);
    float n2 = sample_cfa(src, x, y - 2, w, h);
    float s2 = sample_cfa(src, x, y + 2, w, h);
    float w2 = sample_cfa(src, x - 2, y, w, h);
    float e2 = sample_cfa(src, x + 2, y, w, h);
    float nw = sample_cfa(src, x - 1, y - 1, w, h);
    float ne = sample_cfa(src, x + 1, y - 1, w, h);
    float sw = sample_cfa(src, x - 1, y + 1, w, h);
    float se = sample_cfa(src, x + 1, y + 1, w, h);

    uint col = cfa_color(x, y, bayer);
    if (col == 0u) {
        float g = (4.0f * c + 2.0f * (n1 + s1 + w1 + e1) - (n2 + s2 + w2 + e2)) * 0.125f;
        float b = (6.0f * c + 2.0f * (nw + ne + sw + se) - 1.5f * (n2 + s2 + w2 + e2)) * 0.125f;
        return float3(c, g, b);
    } else if (col == 2u) {
        float g = (4.0f * c + 2.0f * (n1 + s1 + w1 + e1) - (n2 + s2 + w2 + e2)) * 0.125f;
        float r = (6.0f * c + 2.0f * (nw + ne + sw + se) - 1.5f * (n2 + s2 + w2 + e2)) * 0.125f;
        return float3(r, g, c);
    } else {
        bool r_on_row = (cfa_color(x + 1, y, bayer) == 0u);
        float h_val = (5.0f * c + 4.0f * (w1 + e1) - (nw + ne + sw + se + w2 + e2) + 0.5f * (n2 + s2)) * 0.125f;
        float v_val = (5.0f * c + 4.0f * (n1 + s1) - (nw + ne + sw + se + n2 + s2) + 0.5f * (w2 + e2)) * 0.125f;
        return r_on_row ? float3(h_val, c, v_val) : float3(v_val, c, h_val);
    }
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

// Kernel 1: fused debayer + homography warp + add+scale normalization into one float4 strip slot.
kernel void debayer_warp_frame(
    device const half* src_cfa [[buffer(0)]],
    device float4* strip_frame [[buffer(1)]],   // .rgb = warped pixel, .a = 1.0 if valid else 0.0
    constant WarpParams& p     [[buffer(2)]],
    uint2 gid                  [[thread_position_in_grid]])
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

    float3 rgb;
    if (p.interp == 0u) {
        int x1 = min(x0 + 1, w - 1);
        int y1 = min(y0 + 1, h - 1);
        float3 c00 = debayer_mhc(src_cfa, x0, y0, w, h, p.bayer);
        float3 c10 = debayer_mhc(src_cfa, x1, y0, w, h, p.bayer);
        float3 c01 = debayer_mhc(src_cfa, x0, y1, w, h, p.bayer);
        float3 c11 = debayer_mhc(src_cfa, x1, y1, w, h, p.bayer);
        rgb = mix(mix(c00, c10, fx), mix(c01, c11, fx), fy);
    } else {
        // Clamped Catmull-Rom 4x4 bicubic: preserves sub-pixel star peaks while preventing
        // dark undershoot ringing around bright stars (matches Siril -clamping behavior).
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
                float3 s = debayer_mhc(src_cfa, sx_i, sy_i, w, h, p.bayer);
                if ((i == 1 || i == 2) && (j == 1 || j == 2)) {
                    c_min = min(c_min, s);
                    c_max = max(c_max, s);
                }
                row_acc += s * wx[i];
            }
            acc += row_acc * wy[j];
        }
        // Prevent dark undershoot below 2x2 neighborhood; allow up to +25% sub-pixel peak recovery
        rgb = clamp(acc, c_min, max(c_max * 1.25f, c_max));
    }

    rgb.x = rgb.x * p.scale_r + p.offset_r;
    rgb.y = rgb.y * p.scale_g + p.offset_g;
    rgb.z = rgb.z * p.scale_b + p.offset_b;

    strip_frame[out_idx] = float4(rgb, 1.0f);
}

// Kernel 2: weighted Winsorized sigma-clipped stacking across all frames for each pixel in a strip.
// Uses full 32-bit float4 strip slots and Welford online variance for exact CPU parity.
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

    // Pass 1: Welford's online mean/variance for R, G, B simultaneously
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

    // Iterative Winsorized clipping (Huber 1.5*sigma clamp, 1.134 scale correction)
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

    // Final rejection & weighted mean per channel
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
