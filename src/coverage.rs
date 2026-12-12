//! Geometric coverage before pixel rejection. Only the canvas changes. Every
//! selected exposure still reaches the warp and contributes wherever it overlaps.
use crate::error::{Result, StageError};
use crate::register::{common_rectangle, Canvas, Registration};

pub(crate) struct CoveragePlan {
    pub strict: Option<Canvas>,
    /// The indices below refer to partial footprints in the selected list.
    pub wider: Option<(Canvas, Vec<usize>)>,
}

impl CoveragePlan {
    pub fn new(w: usize, h: usize, regs: &[&Registration]) -> Self {
        if regs.is_empty() {
            return Self { strict: None, wider: None };
        }
        let strict = verified_rectangle(w, h, regs);
        Self { strict, wider: wider(w, h, regs, strict) }
    }

    pub fn canvas(&self) -> Result<Canvas> {
        self.wider.as_ref().map(|(c, _)| *c).or(self.strict).ok_or_else(|| {
            StageError::new("no rectangle meets the coverage requirement, use cog or max framing")
        })
    }
}

// Forward projection and the inverse warp can disagree by a few ulps
// at an integer sensor boundary. Never round an out-of-bounds sample in.
// If needed, try trimming one pixel from each affected edge and keep the
// largest rectangle whose corners pass the original, exact inverse test.
fn verified_rectangle(w: usize, h: usize, regs: &[&Registration]) -> Option<Canvas> {
    let c = common_rectangle(w, h, regs)?;
    let valid = |c| regs.iter().all(|r| covers(r, c, w, h));
    if valid(c) { return Some(c); }
    let mut best = None;
    for mask in 1usize..16 {
        let (left, right, top, bottom) = (mask & 1, (mask >> 1) & 1, (mask >> 2) & 1, mask >> 3);
        if left + right >= c.width || top + bottom >= c.height { continue; }
        let inner = Canvas {
            ox: c.ox + left as i32,
            oy: c.oy + top as i32,
            width: c.width - left - right,
            height: c.height - top - bottom,
        };
        if best.is_none_or(|prev| area(inner) > area(prev)) && valid(inner) {
            best = Some(inner);
        }
    }
    best
}

pub(crate) fn area(c: Canvas) -> u64 {
    c.width as u64 * c.height as u64
}

pub(crate) fn covers(reg: &Registration, c: Canvas, w: usize, h: usize) -> bool {
    let x = c.ox as f64;
    let y = c.oy as f64;
    let right = x + (c.width - 1) as f64;
    let bottom = y + (c.height - 1) as f64;
    let map = reg.ref_to_src;
    // A pole through the rectangle invalidates a corner-only coverage check.
    let denom = |u, v| map.m[6] * u + map.m[7] * v + map.m[8];
    let positive = denom(x, y) > 0.0;
    [(x, y), (right, y), (x, bottom), (right, bottom)].into_iter().all(|(u, v)| {
        (denom(u, v) > 0.0) == positive && map.apply(u, v).is_some_and(|(sx, sy)| {
            (0.0..=(w - 1) as f64).contains(&sx) && (0.0..=(h - 1) as f64).contains(&sy)
        })
    })
}

// Inward distances from the four sensor edges, using the same conservative
// corner rule as Framing::Min. Rotations that swap corners need the scanline path.
fn margins(reg: &Registration, w: usize, h: usize) -> Option<[usize; 4]> {
    let (x, y) = ((w - 1) as f64, (h - 1) as f64);
    let m = reg.src_to_ref;
    let a = m.apply(0., 0.)?;
    let b = m.apply(x, 0.)?;
    let c = m.apply(0., y)?;
    let d = m.apply(x, y)?;
    let edges = [a.0.max(c.0), x - b.0.min(d.0), a.1.max(b.1), y - c.1.min(d.1)];
    edges.iter().all(|v| v.is_finite()).then(|| edges.map(|v| v.ceil() as usize))
}

#[derive(Default)]
struct Candidate {
    area: u64,
    omitted: Vec<usize>,
}

// Only a frame setting a boundary can improve that boundary. Follow at most
// 4 + 16 + 64 branches, including ties and steps with no immediate improvement.
fn search(
    edges: &[[usize; 4]], w: usize, h: usize, budget: usize,
    removed: &mut Vec<usize>, best: &mut Candidate,
) {
    let mut limits = [0; 4];
    let mut owners = [None; 4];
    for (i, edge) in edges.iter().enumerate() {
        if removed.contains(&i) { continue; }
        for j in 0..4 {
            if edge[j] > limits[j] {
                limits[j] = edge[j];
                owners[j] = Some(i);
            }
        }
    }
    let width = w.saturating_sub(limits[0]).saturating_sub(limits[1]);
    let height = h.saturating_sub(limits[2]).saturating_sub(limits[3]);
    let score = width as u64 * height as u64;
    if score > best.area || (score == best.area && removed.len() < best.omitted.len()) {
        best.area = score;
        best.omitted.clone_from(removed);
    }
    if removed.len() == budget { return; }
    for (j, owner) in owners.iter().enumerate() {
        if let Some(i) = owner {
            if owners[..j].contains(owner) { continue; }
            removed.push(*i);
            search(edges, w, h, budget, removed, best);
            removed.pop();
        }
    }
}

fn wider(
    w: usize, h: usize, regs: &[&Registration], strict: Option<Canvas>,
) -> Option<(Canvas, Vec<usize>)> {
    let budget = (regs.len() / 20).min(3);
    if budget == 0 { return None; }
    let edges = regs.iter().map(|r| margins(r, w, h)).collect::<Option<Vec<_>>>()?;
    let mut best = Candidate::default();
    search(&edges, w, h, budget, &mut Vec::new(), &mut best);
    if best.omitted.is_empty() { return None; }
    let remaining: Vec<_> = regs.iter().enumerate()
        .filter_map(|(i, &r)| (!best.omitted.contains(&i)).then_some(r)).collect();
    let c = verified_rectangle(w, h, &remaining)?;
    if strict.is_some_and(|s| area(c) <= area(s)) { return None; }
    // A frame that constrained the conservative crop may still cover the refined one.
    let omitted: Vec<_> = regs.iter().enumerate()
        .filter_map(|(i, r)| (!covers(r, c, w, h)).then_some(i)).collect();
    if omitted.is_empty() || omitted.iter().any(|i| !best.omitted.contains(i)) {
        return None;
    }
    Some((c, omitted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::register::Homography;

    #[test]
    fn inverse_roundoff_at_one_edge_preserves_the_rest_of_the_crop() {
        let mut r = Registration {
            src_to_ref: Homography::identity(), ref_to_src: Homography::identity(),
            inliers: 30, rms_px: 0.0,
        };
        // Simulate forward projection landing on x=0 but inverse mapping just outside.
        r.ref_to_src.m[2] = -1e-14;
        let c = CoveragePlan::new(320, 240, &[&r]).canvas().unwrap();
        assert_eq!((c.ox, c.oy, c.width, c.height), (1, 0, 319, 240));
        assert!(covers(&r, c, 320, 240));
        r.ref_to_src.m[2] = -2.;
        assert!(CoveragePlan::new(320, 240, &[&r]).canvas().is_err());
    }
}
