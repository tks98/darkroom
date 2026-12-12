//! Opt-in diagnostics. All candidate crops use the original registration and reference.
use crate::register::{common_rectangle, Canvas, Registration};
use crate::stack::{frame_weight, StackConfig};
use crate::stars::{FrameMetrics, QUALITY_STAR_LIMIT, REGISTRATION_STAR_LIMIT};

#[derive(Clone, Copy)]
pub(crate) struct Report {
    pub only: bool,
    pub frames: bool,
}

fn area(c: Canvas) -> u64 {
    c.width as u64 * c.height as u64
}

fn covers(reg: &Registration, c: Canvas, w: usize, h: usize) -> bool {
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
    let c = common_rectangle(w, h, &remaining)?;
    if strict.is_some_and(|s| area(c) <= area(s)) { return None; }
    // A frame that constrained the conservative crop may still cover the refined one.
    let omitted: Vec<_> = regs.iter().enumerate()
        .filter_map(|(i, r)| (!covers(r, c, w, h)).then_some(i)).collect();
    if omitted.is_empty() || omitted.iter().any(|i| !best.omitted.contains(i)) {
        return None;
    }
    Some((c, omitted))
}

// A frame limits an edge if adding just one row or column would leave
// its footprint. Summarise ties without dumping a page of frame numbers.
fn edge_limits(c: Canvas, w: usize, h: usize, regs: &[&Registration], kept: &[usize]) -> String {
    let edges = [
        ("left", Canvas { ox: c.ox - 1, width: c.width + 1, ..c }),
        ("right", Canvas { width: c.width + 1, ..c }),
        ("top", Canvas { oy: c.oy - 1, height: c.height + 1, ..c }),
        ("bottom", Canvas { height: c.height + 1, ..c }),
    ];
    edges.map(|(name, larger)| {
        let mut ids = regs.iter().zip(kept).filter(|(r, _)| !covers(r, larger, w, h));
        match ids.next() {
            None => format!("{name} reference boundary"),
            Some((_, first)) => match ids.count() {
                0 => format!("{name} #{first}"),
                n => format!("{name} #{first} and {n} more"),
            },
        }
    }).join(", ")
}

fn seconds(indices: &[usize], exposures: &[Option<f64>]) -> String {
    let total: Option<f64> = indices.iter().map(|&i| exposures[i]).sum();
    total.filter(|v| v.is_finite()).map_or_else(|| "unknown".into(), |s| format!("{s:.2} s"))
}

fn describe(c: Canvas, current: Option<Canvas>) -> String {
    let change = current.map(|base| format!(" ({:+.2}% area)", 100. * (area(c) as f64 / area(base) as f64 - 1.))).unwrap_or_default();
    format!("{}x{} at ({}, {}){change}", c.width, c.height, c.ox, c.oy)
}

pub(crate) fn show(
    options: Report, cfg: &StackConfig, w: usize, h: usize, metrics: &[FrameMetrics],
    regs: &[Option<Registration>], kept: &[usize], cuts: &[[bool; 4]], exposures: &[Option<f64>],
    current: Option<Canvas>, log: &mut impl FnMut(&str),
) {
    let names = ["FWHM", "roundness", "background", "stars"];
    let counts = [0, 1, 2, 3].map(|j| cuts.iter().filter(|c| c[j]).count());
    let failed = regs.iter().filter(|r| r.is_none()).count();
    log(&format!("Selection: {} of {} kept, {} integration. {} unregistered, {} rejected by quality.",
        kept.len(), metrics.len(), seconds(kept, exposures), failed, metrics.len() - kept.len() - failed));
    log(&format!("Failed cuts (can overlap): FWHM {}, roundness {}, background {}, stars {}.",
        counts[0], counts[1], counts[2], counts[3]));
    log(&format!("Star counts at limit: {} at {REGISTRATION_STAR_LIMIT} for registration, {} at {QUALITY_STAR_LIMIT} for quality.",
        metrics.iter().filter(|m| m.nbstars == REGISTRATION_STAR_LIMIT).count(),
        metrics.iter().filter(|m| m.quality_star_count == QUALITY_STAR_LIMIT).count()));
    if options.frames {
        log("Frame  reg/quality stars  wFWHM  roundness  sky  RMS(px)  weight  selection  file");
        for (i, m) in metrics.iter().enumerate() {
            let (status, rms, weight) = match &regs[i] {
                None => ("unregistered".into(), "-".into(), 0.0),
                Some(r) => {
                    let reasons = names.iter().zip(cuts[i]).filter_map(|(&n, fail)| fail.then_some(n)).collect::<Vec<_>>();
                    let (status, weight) = if reasons.is_empty() {
                        ("kept".into(), frame_weight(m))
                    } else {
                        (reasons.join("+"), 0.0)
                    };
                    (status, format!("{:.3}", r.rms_px), weight)
                }
            };
            log(&format!("#{i} {}/{} {:.3} {:.3} {:.5} {rms} {weight:.6} {status} {:?}",
                m.nbstars, m.quality_star_count, m.wfwhm, m.roundness, m.bkg, cfg.subs[i].file_name().unwrap_or_default()));
        }
    }
    let selected: Vec<_> = kept.iter().map(|&i| regs[i].as_ref().unwrap()).collect();
    log("Framing preview (fixed registration, before pixel rejection):");
    match current {
        Some(c) => log(&format!("  Current {:?}: {}", cfg.framing, describe(c, None))),
        None => log("  Current framing has no usable canvas. Try cog or max."),
    }
    let strict = common_rectangle(w, h, &selected)
        .filter(|&c| selected.iter().all(|r| covers(r, c, w, h)));
    if let Some(c) = strict {
        log(&format!("  Full coverage ({} frames): {}", kept.len(), describe(c, current)));
        log(&format!("  Full coverage limits: {}", edge_limits(c, w, h, &selected, kept)));
    } else {
        log("  No verified rectangle common to all selected frames.");
    }
    if let Some((c, omitted)) = wider(w, h, &selected, strict) {
        let ids: Vec<_> = omitted.iter().map(|&i| kept[i]).collect();
        let covered = kept.len() - ids.len();
        log(&format!("  Wider candidate ({covered} of {} frames, {:.2}% coverage): {}",
            kept.len(), 100. * covered as f64 / kept.len() as f64, describe(c, current)));
        log(&format!("  Excluding the following would cost {}. Selection unchanged.",
            seconds(&ids, exposures)));
        for i in ids {
            log(&format!("    #{i} {:?} ({})", cfg.subs[i].file_name().unwrap_or_default(), seconds(&[i], exposures)));
        }
    } else if kept.len() < 20 {
        log("  Wider search needs at least 20 selected frames to keep 95% coverage.");
    } else {
        log("  No wider candidate found within the exclusion budget (up to 3 frames and 5%).");
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::register::Homography;

    fn registration(m: [f64; 9]) -> Registration {
        let src_to_ref = Homography { m };
        Registration {
            ref_to_src: src_to_ref.invert().unwrap(),
            src_to_ref,
            inliers: 10,
            rms_px: 0.0,
        }
    }

    fn shift(x: f64) -> Registration {
        registration([1., 0., x, 0., 1., 0., 0., 0., 1.])
    }

    #[test]
    fn three_tied_boundaries_beat_one_immediate_gain() {
        let (base, left, right) = (shift(0.), shift(12.), shift(-1.));
        let mut regs = vec![&base; 60];
        regs[1] = &right;
        for i in [3, 7, 9] { regs[i] = &left; }
        let strict = common_rectangle(100, 80, &regs).unwrap();
        assert_eq!(strict.width, 87);
        let ids: Vec<_> = (100..160).collect();
        let limits = edge_limits(strict, 100, 80, &regs, &ids);
        assert!(limits.contains("left #103 and 2 more, right #101"), "{limits}");
        let (c, excluded) = wider(100, 80, &regs, Some(strict)).unwrap();
        assert_eq!(excluded, [3, 7, 9]);
        assert_eq!((c.ox, c.oy, c.width, c.height), (0, 0, 99, 80));
        assert!(!covers(&left, c, 100, 80));
        assert!(covers(&right, c, 100, 80));
    }

    #[test]
    fn ties_prefer_fewer_exclusions_and_small_sets_keep_all() {
        let (base, a, b) = (shift(0.), shift(2.), shift(-2.));
        let mut regs = vec![&base; 40];
        regs[0] = &a;
        regs[1] = &b;
        regs[2] = &b;
        let (_, ids) = wider(100, 80, &regs, common_rectangle(100, 80, &regs)).unwrap();
        assert_eq!(ids, [0]);
        assert!(wider(100, 80, &regs[..19], None).is_none());
        assert_eq!(seconds(&[0, 1], &[Some(30.), None]), "unknown");
        assert_eq!(seconds(&[0, 1], &[Some(30.), Some(10.5)]), "40.50 s");
    }

    #[test]
    fn rotation_and_disjoint_footprints_are_checked_in_source_pixels() {
        let base = shift(0.);
        let turn = registration([0., -1., 79., 1., 0., 0., 0., 0., 1.]);
        let full = common_rectangle(100, 80, &[&base, &turn]).unwrap();
        assert_eq!((full.width, full.height), (80, 80));
        assert!(covers(&turn, full, 100, 80));
        let far = shift(150.);
        let mut regs = vec![&base; 20];
        regs[5] = &far;
        assert!(common_rectangle(100, 80, &regs).is_none());
        let (recovered, ids) = wider(100, 80, &regs, None).unwrap();
        assert_eq!(ids, [5]);
        assert_eq!((recovered.width, recovered.height), (100, 80));
        assert!(!covers(&far, recovered, 100, 80));
    }
}
