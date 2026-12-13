//! Project an optional all-sky catalogue onto a finished, solved image.
//! FITS WCS uses one-based pixel centres. Output uses top-left image edges.
use crate::{
    color::TanWcs,
    error::{Result, StageError},
    fits::{read_header, FitsHeader},
    image_io::RgbImage,
    models, paths,
};
use serde_json::{json, Value};
use std::{fs, path::Path};

const REV: &str = "7e720a3de062059d4c5400a379146a601d9010e0";
const FILES: &[(&str, u64, &str)] = &[
    (
        "messier",
        21568,
        "b576a9ef2ff1e3e81af49779c76ceecdf1e2f88b7bd7d21736fa9d590c9cb2b4",
    ),
    (
        "dsos.14",
        3037103,
        "112bdce7c81591a589d406bba5f196a4df5ccb1a670f735c096f5153c64678db",
    ),
    (
        "stars.8",
        5385740,
        "e3ec6cde89bae0dde064d91c1edb9ec53c3c40d5c12fdf5d30f9a4de5dbc2143",
    ),
    (
        "starnames",
        680627,
        "19c84bc885f8a97c3b8e1f6a380084c575a9758dedfe35256e911a823ec3a695",
    ),
    (
        "constellations",
        50581,
        "ab4ae692027cbc042c0d6791a84456a65eb7c55656107fd00c58ff6e55d4d8b2",
    ),
    (
        "constellations.lines",
        27136,
        "294f66bef5d5cf50b1e17f16d2efa1d97a15131612c68dd935adef6e7373e13c",
    ),
    (
        "constellations.bounds",
        40714,
        "f2e2687af6b20b24567879f838c21874d412efcc93ecc1966be07e78431cc196",
    ),
];

fn load(key: &str, download: bool) -> Result<Value> {
    let &(_, size, hash) = FILES.iter().find(|v| v.0 == key).unwrap();
    let file = paths::cache_dir()
        .join("sky")
        .join(REV)
        .join(format!("{key}.json"));
    if !fs::metadata(&file).is_ok_and(|v| v.len() == size)
        || !models::sha256_file(&file).is_ok_and(|s| s == hash)
    {
        if !download {
            return Err(StageError::new(
                "Sky catalogue required. Use --download to install the verified files.",
            ));
        }
        let url =
            format!("https://raw.githubusercontent.com/ofrohn/d3-celestial/{REV}/data/{key}.json");
        models::download_verified(&url, &file, size, hash, |_| {}, |_| {})?;
    }
    serde_json::from_slice(&fs::read(file)?).map_err(|_| StageError::new("Invalid sky catalogue"))
}

fn solution(h: &FitsHeader) -> Option<TanWcs> {
    if h.get_str("CTYPE1")?.trim() != "RA---TAN"
        || h.get_str("CTYPE2")?.trim() != "DEC--TAN"
        || h.get_f64("EQUINOX").is_some_and(|e| e != 2000.)
        || ["CUNIT1", "CUNIT2"].iter().any(|key| {
            h.get_str(key)
                .is_some_and(|unit| !unit.trim().eq_ignore_ascii_case("deg"))
        })
    {
        return None;
    }
    let wcs = TanWcs {
        crval1: h.get_f64("CRVAL1")?,
        crval2: h.get_f64("CRVAL2")?,
        crpix1: h.get_f64("CRPIX1")?,
        crpix2: h.get_f64("CRPIX2")?,
        cd: [
            [h.get_f64("CD1_1")?, h.get_f64("CD1_2")?],
            [h.get_f64("CD2_1")?, h.get_f64("CD2_2")?],
        ],
    };
    (wcs.crval2.abs() <= 90. && (0.01..=120.).contains(&wcs.pixel_scale_arcsec())).then_some(wcs)
}

struct Field {
    wcs: TanWcs,
    height: usize,
    down: bool,
    crop: [usize; 4],
}
impl Field {
    fn project(&self, ra: f64, dec: f64) -> Option<[f64; 2]> {
        let (x, y) = self.wcs.sky_to_pixel(ra, dec)?;
        let y = if self.down {
            y
        } else {
            self.height as f64 - 1. - y
        };
        let p = [x + 0.5 - self.crop[0] as f64, y + 0.5 - self.crop[1] as f64];
        p.iter().all(|v| v.is_finite()).then_some(p)
    }
    fn point(&self, c: &Value) -> Option<[f64; 2]> {
        self.project(c[0].as_f64()?, c[1].as_f64()?)
    }
    fn visible(&self, p: [f64; 2]) -> bool {
        (0..2).all(|i| p[i] >= 0. && p[i] < self.crop[2 + i] as f64)
    }
    fn center(&self) -> (f64, f64) {
        let [x, y, w, h] = self.crop;
        let cy = y as f64 + (h as f64 - 1.) / 2.;
        self.wcs.pixel_to_sky(
            x as f64 + (w as f64 - 1.) / 2.,
            if self.down {
                cy
            } else {
                self.height as f64 - 1. - cy
            },
        )
    }
    // Clip long constellation segments even when both endpoints lie off screen.
    fn clip(&self, a: [f64; 2], b: [f64; 2]) -> Option<[[f64; 2]; 2]> {
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        for i in 0..2 {
            let d = b[i] - a[i];
            let bound = self.crop[2 + i] as f64;
            if d == 0. {
                if a[i] < 0. || a[i] > bound {
                    return None;
                }
                continue;
            }
            let (t, u) = (-a[i] / d, (bound - a[i]) / d);
            lo = lo.max(t.min(u));
            hi = hi.min(t.max(u));
        }
        (lo < hi).then(|| [lo, hi].map(|t| [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]))
    }
}

fn features(data: &Value) -> &[Value] {
    data["features"].as_array().map_or(&[], Vec::as_slice)
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("").trim()
}
fn coord(v: &Value) -> &Value {
    &v["geometry"]["coordinates"]
}

fn constellation(field: &Field, download: bool) -> Result<(String, Vec<Value>)> {
    let (ra, dec) = field.center();
    let names = load("constellations", download)?;
    let mut name = String::new();
    let mut segments = Vec::new();
    for (key, kind) in [
        ("constellations.bounds", "boundary"),
        ("constellations.lines", "figure"),
    ] {
        for f in features(&load(key, download)?) {
            let mut inside = false;
            for path in coord(f).as_array().into_iter().flatten() {
                for pair in path.as_array().unwrap().windows(2) {
                    let (a, b) = (&pair[0], &pair[1]);
                    if kind == "boundary" {
                        // Count crossings of the meridian towards the north
                        // pole. Unwrap each edge across the RA seam.
                        let x = (a[0].as_f64().unwrap() - ra + 180.).rem_euclid(360.) - 180.;
                        let y = (b[0].as_f64().unwrap() - ra + 180.).rem_euclid(360.) - 180.;
                        let (u, v) = (a[1].as_f64().unwrap(), b[1].as_f64().unwrap());
                        if (x > 0.) != (y > 0.)
                            && (x - y).abs() < 180.
                            && u + (v - u) * x / (x - y) > dec
                        {
                            inside = !inside
                        }
                    }
                    if let (Some(p), Some(q)) = (field.point(a), field.point(b)) {
                        if let Some(line) = field.clip(p, q) {
                            segments.push(json!({"kind":kind,"points":line,"id":f["id"]}))
                        }
                    }
                }
            }
            if kind == "boundary" && inside != (text(&f["id"]) == "UMi") {
                if let Some(n) = features(&names).iter().find(|n| n["id"] == f["id"]) {
                    name = text(&n["properties"]["name"]).to_owned();
                }
            }
        }
    }
    Ok((name, segments))
}

fn peak(image: &RgbImage, p: [f64; 2]) -> bool {
    let (x, y) = (p[0].floor() as usize, p[1].floor() as usize);
    if x < 9 || y < 9 || x + 9 >= image.width || y + 9 >= image.height {
        return false;
    }
    let lum = |i, j| {
        let k: usize = 3 * (j * image.width + i);
        let c = &image.data[k..];
        0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    };
    let mut high = 0.0_f32;
    for j in y - 3..=y + 3 {
        for i in x - 3..=x + 3 {
            high = high.max(lum(i, j))
        }
    }
    let bg = (lum(x - 9, y) + lum(x + 9, y) + lum(x, y - 9) + lum(x, y + 9)) * 0.25;
    high > bg + 0.085
}

// A weak stored fit can satisfy a triangle search by chance. Retry against
// cached Gaia stars only, with the original pointing and a tighter central
// search. This solution is for display only. Never rewrite the colour stage.
fn recover(work: &Path, width: usize, height: usize) -> Option<(TanWcs, usize, f64)> {
    let path = ["stack.fit", "denoised.fits"]
        .map(|s| work.join(s))
        .into_iter()
        .find(|p| p.is_file())?;
    let h = read_header(&path).ok()?;
    if (h.width, h.height, h.channels) != (width, height, 3) {
        return None;
    }
    let (f, p) = (h.get_f64("FOCALLEN")?, h.get_f64("XPIXSZ")?);
    let scale = crate::mosaic::scale_arcsec(f, p) / 3600.;
    let (ra, dec, radius) = crate::gaia_xp::field_of_fits(&path, f, p)?;
    if !scale.is_finite() || scale <= 0. || radius > 6. {
        return None;
    }
    let store = crate::gaia_xp::Store::new(None);
    let mut cat = store.query_disc(ra, dec, radius).ok()?;
    if cat.len() < 15 {
        return None;
    }
    let image = crate::fits::read_fits(&path).ok()?;
    let n = width * height;
    let (xy, _) = crate::color::detect_stars_lum(&image.data[n..2 * n], width, height, 220);
    drop(image);
    for pass in 0..2 {
        if pass == 1 {
            let limit = width.min(height) as f64 * scale * 0.51;
            cat.retain(|s| crate::mosaic::separation_deg(ra, dec, s.ra, s.dec) <= limit);
        }
        if let Ok((solution, count, rms)) =
            crate::color::plate_solve(&xy, &cat, ra, dec, width, height, f, p)
        {
            if count >= 15 && rms <= 1.5 {
                return Some((solution, count, rms));
            }
        }
    }
    None
}

pub fn map(work: &Path, mut crop: [usize; 4], download: bool) -> Result<Value> {
    let missing = || {
        StageError::new("No supported sky solution. Open a project processed with Gaia colour calibration or a solved TAN FITS stack.")
    };
    let h = read_header(&work.join("stretched.fit")).map_err(|_| missing())?;
    let stored = solution(&h);
    let (w, height) = (h.width, h.height);
    if w.checked_mul(height).is_none_or(|n| n > 32 * 1024 * 1024) {
        return Err(missing());
    }
    if crop == [0; 4] {
        crop = [0, 0, w, height]
    }
    if (0..2).any(|i| {
        crop[i + 2] == 0
            || crop[i]
                .checked_add(crop[i + 2])
                .is_none_or(|v| v > [w, height][i])
    }) {
        return Err(StageError::new("Crop is outside the solved frame"));
    }
    let image = crate::image_io::read_tiff_rgb(&work.join("final.tif"))?;
    if (image.width, image.height) != (w, height) {
        return Err(StageError::new("The project finish changed the frame. Open the uncropped original and crop in the editor."));
    }
    let mut recovery = None;
    if stored.is_none() {
        recovery = Some(recover(work, w, height).ok_or_else(missing)?);
    }
    let names = load("starnames", download)?;
    let catalogue = load("stars.8", download)?;
    let (full, mut stars, checked, matched) = loop {
        let wcs = recovery.map(|r| r.0).or(stored).ok_or_else(missing)?;
        let full = Field {
            wcs,
            height,
            down: h.is_top_down(),
            crop: [0, 0, w, height],
        };
        let mut stars = Vec::new();
        let mut checked = 0;
        let mut matched = 0;

        for f in features(&catalogue) {
            let Some(p) = full.point(coord(f)).filter(|&p| full.visible(p)) else {
                continue;
            };
            checked += 1;
            if !peak(&image, p) {
                continue;
            }
            matched += 1;
            let id = f["id"].to_string();
            let n = &names[&id];
            let label = if !text(&n["name"]).is_empty() {
                text(&n["name"]).to_owned()
            } else {
                format!("HIP {id}")
            };
            stars.push(json!({"name":label,"kind":"Star","id":format!("HIP {id}"),"x":p[0]-crop[0] as f64,"y":p[1]-crop[1] as f64,"mag":f["properties"]["mag"]}));
        }
        if (matched >= 3 && matched * 3 >= checked) || (checked < 3 && recovery.is_some()) {
            break (full, stars, checked, matched);
        }
        let failure = || {
            StageError::new("Too few catalogue stars align. Open a solved project with its original Gaia cache.")
        };
        if recovery.is_some() {
            return Err(failure());
        }
        recovery = Some(recover(work, w, height).ok_or_else(failure)?);
    };
    let field = Field { crop, ..full };
    let (name, lines) = constellation(&field, download)?;
    let mut objects = Vec::new();
    let mut known = std::collections::HashSet::new();
    for key in ["messier", "dsos.14"] {
        for f in features(&load(key, download)?) {
            let props = &f["properties"];
            let id = text(&f["id"]);
            let other = text(&props["desig"]);
            if key == "messier" {
                known.insert(other.to_owned());
            } else if known.contains(id) || id.starts_with("M ") || other.starts_with("M ") {
                continue;
            }
            let Some([x, y]) = field.point(coord(f)).filter(|&p| field.visible(p)) else {
                continue;
            };
            let kind = match text(&props["type"]) {
                "g" | "s" | "e" | "s0" | "sd" | "i" => "Galaxy",
                "gc" => "Globular cluster",
                "oc" => "Open cluster",
                "pn" => "Planetary nebula",
                "snr" => "Supernova remnant",
                "sfr" => "Star-forming region",
                "dn" | "rn" | "bn" | "en" => "Nebula",
                "gg" => "Galaxy group",
                _ => "Deep sky",
            };
            let mag = props["mag"]
                .as_f64()
                .or_else(|| text(&props["mag"]).parse::<f64>().ok())
                .filter(|m| *m < 30.);
            let alt = text(&props["alt"]);
            objects.push(json!({"id":id,"name":if alt.is_empty(){id}else{alt},"kind":kind,"mag":mag,"x":x,"y":y}));
        }
    }
    stars.retain(|v| field.visible([v["x"].as_f64().unwrap(), v["y"].as_f64().unwrap()]));
    stars.sort_by(|a, b| {
        a["mag"]
            .as_f64()
            .unwrap_or(99.)
            .total_cmp(&b["mag"].as_f64().unwrap_or(99.))
    });
    objects.extend(stars.into_iter().take(60));
    let scale = field.wcs.pixel_scale_arcsec();
    Ok(
        json!({"width":crop[2],"height":crop[3],"constellation":name,"lines":lines,"objects":objects,
        "recovered":recovery.map(|r|r.1),"scale":scale,"checked":checked,"matched":matched}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotated_crop_and_row_order_use_pixel_centres() {
        let wcs = TanWcs {
            crval1: 0.,
            crval2: 0.,
            crpix1: 31.,
            crpix2: 41.,
            cd: [[0., -0.001], [0.001, 0.]],
        };
        let mut field = Field {
            wcs,
            height: 100,
            down: true,
            crop: [10, 20, 40, 50],
        };
        assert_eq!(field.project(0., 0.), Some([20.5, 20.5]));
        field.down = false;
        assert_eq!(field.project(0., 0.), Some([20.5, 39.5]));
        let (ra, dec) = field.center();
        let [x, y] = field.project(ra, dec).unwrap();
        assert!((x - 20.).abs() < 1e-7 && (y - 25.).abs() < 1e-7);
        assert_eq!(
            field.clip([-20., 10.], [60., 10.]),
            Some([[0., 10.], [40., 10.]])
        );
        assert_eq!(field.clip([-20., -1.], [60., -1.]), None);
        assert!(!field.visible([40., 20.]));
    }
    #[test]
    fn invalid_or_singular_solution_is_rejected() {
        let mut h = FitsHeader::default();
        assert!(solution(&h).is_none());
        h.set_str("CTYPE1", "RA---TAN");
        h.set_str("CTYPE2", "DEC--TAN");
        for key in [
            "CRVAL1", "CRVAL2", "CRPIX1", "CRPIX2", "CD1_1", "CD1_2", "CD2_1", "CD2_2",
        ] {
            h.set_f64(key, 0.)
        }
        assert!(solution(&h).is_none());
        h.set_f64("CD1_1", -0.001);
        h.set_f64("CD2_2", 0.001);
        assert!(solution(&h).is_some());
        h.set_str("CTYPE1", "RA---TAN-SIP");
        assert!(solution(&h).is_none());
    }
}
