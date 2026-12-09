//! 2-pass star registration: scale/rotation-invariant triangle hashing + RANSAC similarity
//! seeding + iterative nearest-neighbor 3x3 homography refinement, frame quality filtering,
//! canvas framing (min / cog / max), and per-channel add+scale normalization.

use std::collections::HashMap;

use crate::stars::{FrameMetrics, Star};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    Min,
    Cog,
    Max,
}

impl Framing {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "min" => Some(Self::Min),
            "cog" => Some(Self::Cog),
            "max" => Some(Self::Max),
            _ => None,
        }
    }
}

/// 3x3 homography matrix stored row-major: maps reference `(rx, ry)` -> source `(sx, sy)`.
#[derive(Debug, Clone, Copy)]
pub struct Homography {
    pub m: [f64; 9],
}

impl Homography {
    pub fn identity() -> Self {
        Self {
            m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        }
    }

    #[inline]
    pub fn apply(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let m = &self.m;
        let w = m[6] * x + m[7] * y + m[8];
        if w.abs() < 1e-12 {
            return None;
        }
        Some(((m[0] * x + m[1] * y + m[2]) / w, (m[3] * x + m[4] * y + m[5]) / w))
    }

    pub fn invert(&self) -> Option<Self> {
        let a = &self.m;
        let c00 = a[4] * a[8] - a[5] * a[7];
        let c01 = -(a[3] * a[8] - a[5] * a[6]);
        let c02 = a[3] * a[7] - a[4] * a[6];
        let c10 = -(a[1] * a[8] - a[2] * a[7]);
        let c11 = a[0] * a[8] - a[2] * a[6];
        let c12 = -(a[0] * a[7] - a[1] * a[6]);
        let c20 = a[1] * a[5] - a[2] * a[4];
        let c21 = -(a[0] * a[5] - a[2] * a[3]);
        let c22 = a[0] * a[4] - a[1] * a[3];
        let det = a[0] * c00 + a[1] * c01 + a[2] * c02;
        if det.abs() < 1e-15 {
            return None;
        }
        let inv = 1.0 / det;
        let mut out = [
            c00 * inv, c10 * inv, c20 * inv,
            c01 * inv, c11 * inv, c21 * inv,
            c02 * inv, c12 * inv, c22 * inv,
        ];
        if out[8].abs() > 1e-12 {
            let s = 1.0 / out[8];
            for v in &mut out {
                *v *= s;
            }
        }
        Some(Self { m: out })
    }
}

#[derive(Debug, Clone)]
pub struct Registration {
    pub ref_to_src: Homography,
    pub src_to_ref: Homography,
    #[allow(dead_code)]
    pub inliers: usize,
    pub rms_px: f64,
}

#[derive(Debug, Clone, Copy)]
struct Triangle {
    /// Vertex indices ordered opposite sides a >= b >= c (so v[0] is opposite longest side a).
    verts: [usize; 3],
    ba: f64, // b / a
    ca: f64, // c / a
    a: f64,  // longest side length
    ccw: bool,
}

fn build_triangles(stars: &[Star], limit: usize) -> Vec<Triangle> {
    let n = stars.len().min(limit);
    let mut tris = Vec::new();
    for i in 0..n {
        for j in (i + 1)..n {
            let d_ij = (stars[i].x - stars[j].x).hypot(stars[i].y - stars[j].y);
            if d_ij < 12.0 {
                continue;
            }
            for k in (j + 1)..n {
                let d_jk = (stars[j].x - stars[k].x).hypot(stars[j].y - stars[k].y);
                let d_ki = (stars[k].x - stars[i].x).hypot(stars[k].y - stars[i].y);
                if d_jk < 12.0 || d_ki < 12.0 {
                    continue;
                }
                // Pair each vertex with its opposite side length
                let mut pairs = [(d_jk, i), (d_ki, j), (d_ij, k)];
                pairs.sort_by(|x, y| y.0.total_cmp(&x.0));
                let (a, v0) = pairs[0];
                let (b, v1) = pairs[1];
                let (c, v2) = pairs[2];
                let ba = b / a;
                let ca = c / a;
                // Skip degenerate/near-collinear or nearly-isosceles triangles (ambiguous vertex ordering)
                if ca < 0.15 || (1.0 - ba) < 0.03 || (ba - ca) < 0.03 {
                    continue;
                }
                // Cross product sign for chirality (excludes mirrored false matches)
                let ux = stars[v1].x - stars[v0].x;
                let uy = stars[v1].y - stars[v0].y;
                let vx = stars[v2].x - stars[v0].x;
                let vy = stars[v2].y - stars[v0].y;
                let area2 = ux * vy - uy * vx;
                if area2.abs() < 0.05 * a * a {
                    continue;
                }
                tris.push(Triangle {
                    verts: [v0, v1, v2],
                    ba,
                    ca,
                    a,
                    ccw: area2 > 0.0,
                });
            }
        }
    }
    tris
}

pub struct RefIndex {
    stars: Vec<Star>,
    tris: Vec<Triangle>,
    grid: HashMap<(i32, i32), Vec<usize>>,
    cell: f64,
}

impl RefIndex {
    pub fn new(ref_stars: &[Star]) -> Self {
        let cell = 0.015;
        let tris = build_triangles(ref_stars, 42);
        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (idx, t) in tris.iter().enumerate() {
            let gx = (t.ba / cell).floor() as i32;
            let gy = (t.ca / cell).floor() as i32;
            grid.entry((gx, gy)).or_default().push(idx);
        }
        Self {
            stars: ref_stars.to_vec(),
            tris,
            grid,
            cell,
        }
    }
}

/// Fit similarity transform `(x, y) -> (a*x - b*y + tx, b*x + a*y + ty)` from >= 2 point pairs.
fn fit_similarity(pairs: &[(f64, f64, f64, f64)]) -> Option<Homography> {
    let n = pairs.len() as f64;
    if pairs.len() < 2 {
        return None;
    }
    let (mut mx, mut my, mut mu, mut mv) = (0.0, 0.0, 0.0, 0.0);
    for &(x, y, u, v) in pairs {
        mx += x;
        my += y;
        mu += u;
        mv += v;
    }
    mx /= n;
    my /= n;
    mu /= n;
    mv /= n;

    let (mut num_a, mut num_b, mut den) = (0.0, 0.0, 0.0);
    for &(x, y, u, v) in pairs {
        let dx = x - mx;
        let dy = y - my;
        let du = u - mu;
        let dv = v - mv;
        num_a += dx * du + dy * dv;
        num_b += dx * dv - dy * du;
        den += dx * dx + dy * dy;
    }
    if den < 1e-12 {
        return None;
    }
    let a = num_a / den;
    let b = num_b / den;
    let scale = a.hypot(b);
    if !(0.92..=1.08).contains(&scale) {
        return None;
    }
    let tx = mu - (a * mx - b * my);
    let ty = mv - (b * mx + a * my);
    Some(Homography {
        m: [a, -b, tx, b, a, ty, 0.0, 0.0, 1.0],
    })
}

/// Solve `A x = b` for small dense `N x N` linear system via Gaussian elimination with partial pivoting.
fn solve_linear<const N: usize>(mut a: [[f64; N]; N], mut b: [f64; N]) -> Option<[f64; N]> {
    for col in 0..N {
        let mut piv = col;
        let mut best = a[col][col].abs();
        for row in (col + 1)..N {
            let v = a[row][col].abs();
            if v > best {
                best = v;
                piv = row;
            }
        }
        if best < 1e-14 {
            return None;
        }
        if piv != col {
            a.swap(col, piv);
            b.swap(col, piv);
        }
        let diag = a[col][col];
        for row in (col + 1)..N {
            let factor = a[row][col] / diag;
            a[row][col] = 0.0;
            for c in (col + 1)..N {
                a[row][c] -= factor * a[col][c];
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = [0.0; N];
    for row in (0..N).rev() {
        let mut s = b[row];
        for c in (row + 1)..N {
            s -= a[row][c] * x[c];
        }
        x[row] = s / a[row][row];
    }
    Some(x)
}

/// Fit 6-DOF affine transform `(x, y) -> (a*x + b*y + c, d*x + e*y + f)` via normal equations.
fn fit_affine(pairs: &[(f64, f64, f64, f64)]) -> Option<Homography> {
    if pairs.len() < 4 {
        return None;
    }
    let mut ata = [[0.0; 3]; 3];
    let mut atu = [0.0; 3];
    let mut atv = [0.0; 3];
    for &(x, y, u, v) in pairs {
        let row = [x, y, 1.0];
        for i in 0..3 {
            for j in 0..3 {
                ata[i][j] += row[i] * row[j];
            }
            atu[i] += row[i] * u;
            atv[i] += row[i] * v;
        }
    }
    let p = solve_linear::<3>(ata, atu)?;
    let q = solve_linear::<3>(ata, atv)?;
    Some(Homography {
        m: [p[0], p[1], p[2], q[0], q[1], q[2], 0.0, 0.0, 1.0],
    })
}

/// Fit normalized 8-DOF projective homography via least-squares DLT (h22 = 1 in normalized coordinates).
fn fit_homography(pairs: &[(f64, f64, f64, f64)]) -> Option<Homography> {
    if pairs.len() < 8 {
        return fit_affine(pairs);
    }
    // Hartley normalization for numerical conditioning
    let norm = |pts: &[(f64, f64)]| -> (f64, f64, f64) {
        let n = pts.len() as f64;
        let mx = pts.iter().map(|p| p.0).sum::<f64>() / n;
        let my = pts.iter().map(|p| p.1).sum::<f64>() / n;
        let mean_d = pts.iter().map(|p| (p.0 - mx).hypot(p.1 - my)).sum::<f64>() / n;
        let s = if mean_d > 1e-9 { std::f64::consts::SQRT_2 / mean_d } else { 1.0 };
        (mx, my, s)
    };
    let src_pts: Vec<(f64, f64)> = pairs.iter().map(|p| (p.0, p.1)).collect();
    let dst_pts: Vec<(f64, f64)> = pairs.iter().map(|p| (p.2, p.3)).collect();
    let (mx, my, sx) = norm(&src_pts);
    let (mu, mv, su) = norm(&dst_pts);

    let mut ata = [[0.0; 8]; 8];
    let mut atb = [0.0; 8];
    for &(x0, y0, u0, v0) in pairs {
        let x = (x0 - mx) * sx;
        let y = (y0 - my) * sx;
        let u = (u0 - mu) * su;
        let v = (v0 - mv) * su;
        let r1 = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y];
        let r2 = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y];
        for i in 0..8 {
            for j in 0..8 {
                ata[i][j] += r1[i] * r1[j] + r2[i] * r2[j];
            }
            atb[i] += r1[i] * u + r2[i] * v;
        }
    }
    let h = solve_linear::<8>(ata, atb)?;
    // Unnormalize: H = T_dst^-1 * H_norm * T_src
    let hn = [h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7], 1.0];
    let ts = [sx, 0.0, -sx * mx, 0.0, sx, -sx * my, 0.0, 0.0, 1.0];
    let td_inv = [1.0 / su, 0.0, mu, 0.0, 1.0 / su, mv, 0.0, 0.0, 1.0];
    let mul = |a: &[f64; 9], b: &[f64; 9]| -> [f64; 9] {
        let mut c = [0.0; 9];
        for i in 0..3 {
            for j in 0..3 {
                c[i * 3 + j] = a[i * 3] * b[j] + a[i * 3 + 1] * b[3 + j] + a[i * 3 + 2] * b[6 + j];
            }
        }
        c
    };
    let mut m = mul(&td_inv, &mul(&hn, &ts));
    if m[8].abs() < 1e-12 {
        return fit_affine(pairs);
    }
    let s = 1.0 / m[8];
    for v in &mut m {
        *v *= s;
    }
    Some(Homography { m })
}

fn match_inliers(h: &Homography, ref_stars: &[Star], src_stars: &[Star], tol: f64) -> Vec<(f64, f64, f64, f64)> {
    let tol2 = tol * tol;
    let mut matches = Vec::new();
    for rs in ref_stars {
        let Some((px, py)) = h.apply(rs.x, rs.y) else {
            continue;
        };
        let mut best_d2 = tol2;
        let mut best = None;
        for ss in src_stars {
            let dx = ss.x - px;
            let dy = ss.y - py;
            let d2 = dx * dx + dy * dy;
            if d2 < best_d2 {
                best_d2 = d2;
                best = Some((ss.x, ss.y));
            }
        }
        if let Some((sx, sy)) = best {
            matches.push((rs.x, rs.y, sx, sy));
        }
    }
    matches
}

/// Register one frame against the indexed reference stars.
pub fn register_frame(ref_idx: &RefIndex, src_stars: &[Star]) -> Option<Registration> {
    if ref_idx.stars.len() < 6 || src_stars.len() < 6 {
        return None;
    }
    let src_tris = build_triangles(src_stars, 42);
    let mut best_h: Option<Homography> = None;
    let mut best_count = 0usize;

    // Vote on candidate triangle correspondences (tolerant to 1.5% ratio error & 5% scale error)
    let mut votes: HashMap<(usize, usize), u32> = HashMap::new();
    for st in &src_tris {
        let gx = (st.ba / ref_idx.cell).floor() as i32;
        let gy = (st.ca / ref_idx.cell).floor() as i32;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let Some(bucket) = ref_idx.grid.get(&(gx + dx, gy + dy)) else {
                    continue;
                };
                for &ri in bucket {
                    let rt = &ref_idx.tris[ri];
                    if rt.ccw != st.ccw {
                        continue;
                    }
                    if (rt.ba - st.ba).abs() > 0.012 || (rt.ca - st.ca).abs() > 0.012 {
                        continue;
                    }
                    let scale = st.a / rt.a;
                    if !(0.95..=1.05).contains(&scale) {
                        continue;
                    }
                    for v in 0..3 {
                        *votes.entry((rt.verts[v], st.verts[v])).or_insert(0) += 1;
                    }
                }
            }
        }
    }

    // Collect top voted star pairs and test similarity seeds
    let mut ranked: Vec<((usize, usize), u32)> = votes.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1));
    ranked.truncate(30);

    let ref_top = &ref_idx.stars[..ref_idx.stars.len().min(80)];
    let src_top = &src_stars[..src_stars.len().min(80)];

    // Try pairs of top-voted correspondences to seed a similarity transform (RANSAC-style)
    let seed_n = ranked.len().min(18);
    for i in 0..seed_n {
        let (r0, s0) = ranked[i].0;
        let p0 = (ref_idx.stars[r0].x, ref_idx.stars[r0].y, src_stars[s0].x, src_stars[s0].y);
        for j in (i + 1)..seed_n {
            let (r1, s1) = ranked[j].0;
            if r0 == r1 || s0 == s1 {
                continue;
            }
            let p1 = (ref_idx.stars[r1].x, ref_idx.stars[r1].y, src_stars[s1].x, src_stars[s1].y);
            let Some(h) = fit_similarity(&[p0, p1]) else {
                continue;
            };
            let inl = match_inliers(&h, ref_top, src_top, 3.0);
            if inl.len() > best_count {
                best_count = inl.len();
                best_h = Some(h);
            }
        }
    }

    // Also try identity seed (handles slight drift with few triangles)
    let id_inl = match_inliers(&Homography::identity(), ref_top, src_top, 5.0);
    if id_inl.len() > best_count {
        best_count = id_inl.len();
        best_h = Some(Homography::identity());
    }

    let mut h = best_h?;
    if best_count < 6 {
        return None;
    }

    // Iterative refinement across all detected stars: similarity -> affine -> full homography
    for &(tol, use_homog) in &[(3.5, false), (2.2, true), (1.5, true)] {
        let pairs = match_inliers(&h, &ref_idx.stars, src_stars, tol);
        if pairs.len() < 6 {
            return None;
        }
        let refined = if use_homog {
            fit_homography(&pairs)
        } else {
            fit_affine(&pairs).or_else(|| fit_similarity(&pairs))
        };
        if let Some(next_h) = refined {
            h = next_h;
        }
    }

    let final_pairs = match_inliers(&h, &ref_idx.stars, src_stars, 1.8);
    if final_pairs.len() < 6 {
        return None;
    }
    let mut sum_sq = 0.0;
    for &(rx, ry, sx, sy) in &final_pairs {
        let (px, py) = h.apply(rx, ry)?;
        let dx = px - sx;
        let dy = py - sy;
        sum_sq += dx * dx + dy * dy;
    }
    let rms = (sum_sq / final_pairs.len() as f64).sqrt();
    if rms > 2.0 {
        return None;
    }
    let src_to_ref = h.invert()?;
    Some(Registration {
        ref_to_src: h,
        src_to_ref,
        inliers: final_pairs.len(),
        rms_px: rms,
    })
}

/// Compute Siril-style weighted FWHM (penalizes frames with fewer stars than the best frame).
pub fn compute_wfwhm(metrics: &mut [FrameMetrics]) {
    let max_stars = metrics.iter().map(|m| m.nbstars).max().unwrap_or(1).max(1) as f64;
    for m in metrics.iter_mut() {
        let frac = (m.nbstars as f64 / max_stars).clamp(0.05, 1.0);
        // Siril weights wFWHM higher when star count drops relative to the best frame
        m.wfwhm = m.fwhm * (2.0 - frac);
    }
}

/// Pick the best reference frame (minimum wFWHM among frames with >= 50% of max stars).
pub fn choose_reference(metrics: &[FrameMetrics]) -> usize {
    let max_stars = metrics.iter().map(|m| m.nbstars).max().unwrap_or(0);
    let min_ok = (max_stars / 2).max(6);
    metrics
        .iter()
        .enumerate()
        .filter(|(_, m)| m.nbstars >= min_ok)
        .min_by(|(_, a), (_, b)| a.wfwhm.total_cmp(&b.wfwhm))
        .map(|(i, _)| i)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy)]
pub struct Canvas {
    pub ox: i32,
    pub oy: i32,
    pub width: usize,
    pub height: usize,
}

/// Compute output canvas bounds in reference coordinates for framing min / cog / max.
pub fn compute_canvas(w: usize, h: usize, regs: &[&Registration], framing: Framing) -> Canvas {
    let wf = (w - 1) as f64;
    let hf = (h - 1) as f64;
    match framing {
        Framing::Cog => Canvas { ox: 0, oy: 0, width: w, height: h },
        Framing::Min => {
            let mut min_x = 0.0_f64;
            let mut min_y = 0.0_f64;
            let mut max_x = wf;
            let mut max_y = hf;
            for reg in regs {
                // Project each frame's 4 corners into reference frame to find the inscribed overlap
                let corners = [(0.0, 0.0), (wf, 0.0), (0.0, hf), (wf, hf)];
                let mapped: Vec<(f64, f64)> = corners
                    .iter()
                    .filter_map(|&(x, y)| reg.src_to_ref.apply(x, y))
                    .collect();
                if mapped.len() == 4 {
                    // Conservative axis-aligned inner rectangle of this rotated frame
                    let left = mapped[0].0.max(mapped[2].0);
                    let right = mapped[1].0.min(mapped[3].0);
                    let top = mapped[0].1.max(mapped[1].1);
                    let bottom = mapped[2].1.min(mapped[3].1);
                    min_x = min_x.max(left);
                    max_x = max_x.min(right);
                    min_y = min_y.max(top);
                    max_y = max_y.min(bottom);
                }
            }
            let x0 = min_x.ceil().max(0.0) as i32;
            let y0 = min_y.ceil().max(0.0) as i32;
            let x1 = max_x.floor().min(wf) as i32;
            let y1 = max_y.floor().min(hf) as i32;
            if x1 > x0 + 8 && y1 > y0 + 8 {
                Canvas {
                    ox: x0,
                    oy: y0,
                    width: (x1 - x0 + 1) as usize,
                    height: (y1 - y0 + 1) as usize,
                }
            } else {
                Canvas { ox: 0, oy: 0, width: w, height: h }
            }
        }
        Framing::Max => {
            let mut min_x = 0.0_f64;
            let mut min_y = 0.0_f64;
            let mut max_x = wf;
            let mut max_y = hf;
            for reg in regs {
                for &(x, y) in &[(0.0, 0.0), (wf, 0.0), (0.0, hf), (wf, hf)] {
                    if let Some((rx, ry)) = reg.src_to_ref.apply(x, y) {
                        min_x = min_x.min(rx);
                        max_x = max_x.max(rx);
                        min_y = min_y.min(ry);
                        max_y = max_y.max(ry);
                    }
                }
            }
            let x0 = min_x.floor() as i32;
            let y0 = min_y.floor() as i32;
            let x1 = max_x.ceil() as i32;
            let y1 = max_y.ceil() as i32;
            Canvas {
                ox: x0,
                oy: y0,
                width: (x1 - x0 + 1).max(1) as usize,
                height: (y1 - y0 + 1).max(1) as usize,
            }
        }
    }
}

/// Filter registered frames by Siril-style percentile thresholds (`keep_fwhm`, `keep_round`, `keep_bkg`, `keep_stars`).
pub fn filter_frames(
    indices: &[usize],
    metrics: &[FrameMetrics],
    keep_fwhm: f64,
    keep_round: f64,
    keep_bkg: f64,
    keep_stars: f64,
) -> Vec<usize> {
    if indices.is_empty() {
        return Vec::new();
    }
    let threshold = |vals: &mut Vec<f64>, pct: f64, high_is_good: bool| -> f64 {
        vals.sort_by(|a, b| a.total_cmp(b));
        if high_is_good {
            vals.reverse();
        }
        let k = ((vals.len() as f64) * (pct / 100.0)).ceil() as usize;
        let idx = k.clamp(1, vals.len()) - 1;
        vals[idx]
    };

    let fwhm_cut = if keep_fwhm < 100.0 {
        let mut v: Vec<f64> = indices.iter().map(|&i| metrics[i].wfwhm).collect();
        Some(threshold(&mut v, keep_fwhm, false))
    } else {
        None
    };
    let round_cut = if keep_round < 100.0 {
        let mut v: Vec<f64> = indices.iter().map(|&i| metrics[i].roundness).collect();
        Some(threshold(&mut v, keep_round, true))
    } else {
        None
    };
    let bkg_cut = if keep_bkg < 100.0 {
        let mut v: Vec<f64> = indices.iter().map(|&i| metrics[i].bkg).collect();
        Some(threshold(&mut v, keep_bkg, false))
    } else {
        None
    };
    let stars_cut = if keep_stars < 100.0 {
        let mut v: Vec<f64> = indices.iter().map(|&i| metrics[i].nbstars as f64).collect();
        Some(threshold(&mut v, keep_stars, true))
    } else {
        None
    };

    indices
        .iter()
        .copied()
        .filter(|&i| {
            let m = &metrics[i];
            fwhm_cut.map_or(true, |c| m.wfwhm <= c)
                && round_cut.map_or(true, |c| m.roundness >= c)
                && bkg_cut.map_or(true, |c| m.bkg <= c)
                && stars_cut.map_or(true, |c| (m.nbstars as f64) >= c)
        })
        .collect()
}
