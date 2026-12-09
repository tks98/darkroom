//! Local copy of the Gaia DR3 XP sampled spectra (Siril's 48 HEALPix level-1 chunks,
//! indexed at NESTED level 8, 701-byte binary records with IEEE 754 f16 flux[343]).
//!
//! Fetches only the level-8 pixels a field needs via HTTP Range requests from Siril's public
//! mirrors (Zenodo, OVH, HuggingFace) and stores them in `<cache>/gaia-xpsampled/`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{Result, StageError};
use crate::fits::read_header;
use crate::paths::{cache_dir, temp_beside, write_bytes_atomic};

pub const LEVEL: usize = 8;
pub const CHUNK_LEVEL: usize = 1;
pub const NSIDE: usize = 1 << LEVEL; // 256
pub const NPIX: usize = 12 * NSIDE * NSIDE; // 786432
pub const PIX_PER_CHUNK: usize = 1 << (2 * (LEVEL - CHUNK_LEVEL)); // 16384
pub const N_CHUNKS: usize = 12 * (1 << (2 * CHUNK_LEVEL)); // 48
pub const HEADER_SIZE: usize = 128;
pub const INDEX_SIZE: usize = PIX_PER_CHUNK * 4;
pub const RECORD_SIZE: usize = 701;
pub const CAT_TYPE_XP_SAMPLED: u8 = 2;
pub const COORD_SCALE: f64 = 360.0 / 2_147_483_647.0;
pub const PIXEL_DEG: f64 = 0.229_061_004_7; // degrees(sqrt(4*pi / NPIX))
pub const MERGE_GAP: u64 = 512 * 1024;
pub const DIR_NAME: &str = "gaia-xpsampled";
pub const COVERAGE_FILE: &str = "coverage.json";

pub const DEFAULT_MIRRORS: &[&str] = &[
    "https://zenodo.org/records/17988559/files",
    "https://huggingface.co/datasets/siril-spcc/gaia/resolve/main",
    "http://siril-spcc-public-lz-hel.s3-website.eu-north-lz-hel-a.cloud.ovh.net",
    "http://siril-spcc-public-lz-man.s3-website.eu-west-lz-mnc-a.cloud.ovh.net",
    "http://siril-spcc-public-az-sydney.s3-website.ap-southeast-syd.io.cloud.ovh.net",
    "http://siril-spcc-public-az-mumbai.s3-website.ap-south-mum.io.cloud.ovh.net",
    "http://siril-spcc-public-lz-santiago.s3-website.sa-west-lz-scl-a.cloud.ovh.net",
    "http://gaia.wheep.co.uk",
];

pub fn chunk_name(chunk: usize) -> String {
    format!("siril_cat{CHUNK_LEVEL}_healpix{LEVEL}_xpsamp_{chunk}.dat")
}

pub fn catalogue_dir() -> PathBuf {
    cache_dir().join(DIR_NAME)
}

// ---------------------------------------------------------------- HEALPix NESTED

#[inline]
fn spread_bits(v: u64) -> u64 {
    let mut v = v & 0xFFFF;
    v = (v | (v << 8)) & 0x00FF_00FF;
    v = (v | (v << 4)) & 0x0F0F_0F0F;
    v = (v | (v << 2)) & 0x3333_3333;
    v = (v | (v << 1)) & 0x5555_5555;
    v
}

pub fn ang2pix(ra_deg: f64, dec_deg: f64) -> usize {
    let nside = NSIDE as i64;
    let z = dec_deg.to_radians().sin();
    let za = z.abs();
    let mut tt = ra_deg.to_radians().rem_euclid(std::f64::consts::TAU) / std::f64::consts::FRAC_PI_2;
    if tt >= 4.0 {
        tt = 0.0;
    }
    let (face, ix, iy): (i64, i64, i64) = if za <= 2.0 / 3.0 {
        let t1 = (nside as f64) * (0.5 + tt);
        let t2 = (nside as f64) * z * 0.75;
        let jp = (t1 - t2) as i64;
        let jm = (t1 + t2) as i64;
        let ifp = jp / nside;
        let ifm = jm / nside;
        let face = if ifp == ifm {
            ifp | 4
        } else if ifp < ifm {
            ifp
        } else {
            ifm + 8
        };
        let ix = jm & (nside - 1);
        let iy = nside - (jp & (nside - 1)) - 1;
        (face, ix, iy)
    } else {
        let ntt = (tt as i64).min(3);
        let tp = tt - ntt as f64;
        let tmp = (nside as f64) * (3.0 * (1.0 - za)).max(0.0).sqrt();
        let jp = ((tp * tmp) as i64).min(nside - 1);
        let jm = (((1.0 - tp) * tmp) as i64).min(nside - 1);
        if z >= 0.0 {
            (ntt, nside - jm - 1, nside - jp - 1)
        } else {
            (ntt + 8, jp, jm)
        }
    };
    let pix = (face as u64) * (NSIDE as u64) * (NSIDE as u64)
        + spread_bits(ix as u64)
        + (spread_bits(iy as u64) << 1);
    pix as usize
}

#[inline]
pub fn chunk_of(pixel: usize) -> usize {
    pixel >> (2 * (LEVEL - CHUNK_LEVEL))
}

pub fn disc_pixels(ra_deg: f64, dec_deg: f64, radius_deg: f64) -> Result<Vec<usize>> {
    if !ra_deg.is_finite() || !dec_deg.is_finite() || !(-90.0..=90.0).contains(&dec_deg) {
        return Err(StageError::new(format!(
            "field centre ({ra_deg}, {dec_deg}) is out of range"
        )));
    }
    if !radius_deg.is_finite() || !(radius_deg > 0.0 && radius_deg <= 30.0) {
        return Err(StageError::new(format!(
            "field radius {radius_deg} deg is out of range (0..30)"
        )));
    }
    let step = (PIXEL_DEG / 8.0).to_radians();
    let outer = (radius_deg + PIXEL_DEG).to_radians();
    let half = outer.tan();
    let n = (half / step).ceil() as isize;
    let ra0 = ra_deg.to_radians();
    let dec0 = dec_deg.to_radians();
    let (sin_d0, cos_d0) = dec0.sin_cos();

    let mut set = BTreeSet::new();
    for iy in -n..=n {
        let y = iy as f64 * step;
        for ix in -n..=n {
            let x = ix as f64 * step;
            let rho = x.hypot(y);
            let c = rho.atan();
            if c > outer {
                continue;
            }
            let (sin_c, cos_c) = c.sin_cos();
            let sin_dec = if rho > 0.0 {
                cos_c * sin_d0 + y * sin_c * cos_d0 / rho
            } else {
                sin_d0
            };
            let d = sin_dec.clamp(-1.0, 1.0).asin();
            let a = ra0 + (x * sin_c).atan2(rho * cos_d0 * cos_c - y * sin_d0 * sin_c);
            set.insert(ang2pix(a.to_degrees(), d.to_degrees()));
        }
    }
    Ok(set.into_iter().collect())
}

// ---------------------------------------------------------------- Star record

#[derive(Debug, Clone)]
pub struct GaiaXpStar {
    pub ra: f64,
    pub dec: f64,
    pub mag: f32,
    pub flux: [f32; 343],
}

fn parse_record(rec: &[u8]) -> GaiaXpStar {
    let ra_i = i32::from_le_bytes([rec[0], rec[1], rec[2], rec[3]]);
    let dec_i = i32::from_le_bytes([rec[4], rec[5], rec[6], rec[7]]);
    let mag_i = i16::from_le_bytes([rec[12], rec[13]]);
    let fexpo = rec[14];
    let scale = 10.0f64.powi(-(fexpo as i32)) as f32;
    let mut flux = [0.0f32; 343];
    for i in 0..343 {
        let bits = u16::from_le_bytes([rec[15 + i * 2], rec[16 + i * 2]]);
        let v = half::f16::from_bits(bits).to_f32();
        flux[i] = if v.is_finite() { v * scale } else { 0.0 };
    }
    GaiaXpStar {
        ra: (ra_i as f64) * COORD_SCALE,
        dec: (dec_i as f64) * COORD_SCALE,
        mag: (mag_i as f32) / 1000.0,
        flux,
    }
}

fn validate_header(raw: &[u8], expected_chunk: usize) -> Result<()> {
    if raw.len() != HEADER_SIZE {
        return Err(StageError::new(format!("Gaia XP header size {}", raw.len())));
    }
    let level = raw[49] as usize;
    let ctype = raw[50];
    let chunked = raw[51];
    let clevel = raw[52] as usize;
    let c = u32::from_le_bytes([raw[53], raw[54], raw[55], raw[56]]) as usize;
    if (level, ctype, chunked, clevel) != (LEVEL, CAT_TYPE_XP_SAMPLED, 1, CHUNK_LEVEL) || c != expected_chunk {
        return Err(StageError::new(format!(
            "invalid Gaia XP header for chunk {expected_chunk} (got chunk {c}, level {level}, type {ctype})"
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------- Store

pub struct Store {
    pub root: PathBuf,
}

impl Store {
    pub fn new(root: Option<PathBuf>) -> Self {
        Self {
            root: root.unwrap_or_else(catalogue_dir),
        }
    }

    pub fn chunk_path(&self, chunk: usize) -> PathBuf {
        self.root.join(chunk_name(chunk))
    }

    pub fn coverage_path(&self) -> PathBuf {
        self.root.join(COVERAGE_FILE)
    }

    pub fn covered_pixels(&self) -> BTreeSet<usize> {
        let Ok(text) = fs::read_to_string(self.coverage_path()) else {
            return BTreeSet::new();
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            return BTreeSet::new();
        };
        let mut out = BTreeSet::new();
        if let Some(arr) = v.get("pixels").or_else(|| v.get("runs")).and_then(|x| x.as_array()) {
            for r in arr {
                if let Some(pair) = r.as_array() {
                    if pair.len() == 2 {
                        if let (Some(a), Some(b)) = (pair[0].as_u64(), pair[1].as_u64()) {
                            for p in a..=b {
                                out.insert(p as usize);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    fn save_coverage(&self, pixels: &BTreeSet<usize>) -> Result<()> {
        let mut runs: Vec<[usize; 2]> = Vec::new();
        for &p in pixels {
            if let Some(last) = runs.last_mut() {
                if p == last[1] + 1 {
                    last[1] = p;
                    continue;
                }
            }
            runs.push([p, p]);
        }
        let doc = serde_json::json!({
            "level": LEVEL,
            "chunk_level": CHUNK_LEVEL,
            "pixels": runs,
        });
        write_bytes_atomic(
            &self.coverage_path(),
            (serde_json::to_string_pretty(&doc).unwrap() + "\n").as_bytes(),
        )
    }

    pub fn covers(&self, ra_deg: f64, dec_deg: f64, radius_deg: f64) -> Result<bool> {
        let need = disc_pixels(ra_deg, dec_deg, radius_deg)?;
        let have = self.covered_pixels();
        Ok(need.iter().all(|p| have.contains(p)))
    }

    /// Ensure all level-8 HEALPix pixels covering `(ra, dec, radius_deg)` are downloaded locally.
    pub fn ensure<F: FnMut(&str)>(
        &self,
        ra_deg: f64,
        dec_deg: f64,
        radius_deg: f64,
        mut log: F,
    ) -> Result<PathBuf> {
        let need = disc_pixels(ra_deg, dec_deg, radius_deg)?;
        let mut have = self.covered_pixels();
        let missing: Vec<usize> = need.into_iter().filter(|p| !have.contains(p)).collect();
        if missing.is_empty() {
            return Ok(self.root.clone());
        }
        fs::create_dir_all(&self.root)?;

        // Group missing pixels by level-1 chunk
        let mut by_chunk: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for p in missing {
            by_chunk.entry(chunk_of(p)).or_default().push(p);
        }

        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(30))
            .timeout_read(Duration::from_secs(60))
            .user_agent("darkroom")
            .build();

        for (chunk, pix_list) in by_chunk {
            log(&format!(
                "gaia_xp: fetching {} level-8 pixel(s) from chunk {chunk}",
                pix_list.len()
            ));
            self.fetch_chunk_pixels(&agent, chunk, &pix_list, &mut log)?;
            for p in pix_list {
                have.insert(p);
            }
            self.save_coverage(&have)?;
        }
        Ok(self.root.clone())
    }

    fn http_range_get(
        agent: &ureq::Agent,
        fname: &str,
        start: u64,
        end_incl: u64,
    ) -> Result<Vec<u8>> {
        let want = (end_incl - start + 1) as usize;
        let range_hdr = format!("bytes={start}-{end_incl}");
        let mut last_err = String::new();
        for &mirror in DEFAULT_MIRRORS {
            let url = format!("{}/{fname}", mirror.trim_end_matches('/'));
            for attempt in 0..3 {
                match agent.get(&url).set("Range", &range_hdr).call() {
                    Ok(resp) => {
                        let status = resp.status();
                        if status == 206 || status == 200 {
                            let mut buf = Vec::with_capacity(want);
                            if resp.into_reader().take(want as u64 + 1).read_to_end(&mut buf).is_ok()
                                && buf.len() == want
                            {
                                return Ok(buf);
                            }
                        }
                        last_err = format!("{url}: HTTP {status}");
                    }
                    Err(e) => {
                        last_err = format!("{url}: {e}");
                    }
                }
                if attempt < 2 {
                    std::thread::sleep(Duration::from_secs(1 << attempt));
                }
            }
        }
        Err(StageError::new(format!(
            "could not fetch Gaia XP range {range_hdr} of {fname} from any mirror ({last_err})"
        )))
    }

    fn fetch_chunk_pixels<F: FnMut(&str)>(
        &self,
        agent: &ureq::Agent,
        chunk: usize,
        pixels: &[usize],
        log: &mut F,
    ) -> Result<()> {
        let fname = chunk_name(chunk);
        // 1. Fetch remote header + index
        let hdr_idx = Self::http_range_get(agent, &fname, 0, (HEADER_SIZE + INDEX_SIZE - 1) as u64)?;
        let header_bytes = &hdr_idx[..HEADER_SIZE];
        validate_header(header_bytes, chunk)?;
        let mut remote_idx = vec![0u32; PIX_PER_CHUNK];
        for i in 0..PIX_PER_CHUNK {
            let o = HEADER_SIZE + i * 4;
            remote_idx[i] = u32::from_le_bytes([hdr_idx[o], hdr_idx[o + 1], hdr_idx[o + 2], hdr_idx[o + 3]]);
        }

        // 2. Load any existing local chunk records into a per-local-pixel map
        let base_pix = chunk * PIX_PER_CHUNK;
        let mut local_recs: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
        let chunk_file = self.chunk_path(chunk);
        if chunk_file.is_file() {
            if let Ok(mut f) = File::open(&chunk_file) {
                let mut lhdr = vec![0u8; HEADER_SIZE + INDEX_SIZE];
                if f.read_exact(&mut lhdr).is_ok() {
                    let mut lidx = vec![0u32; PIX_PER_CHUNK];
                    for i in 0..PIX_PER_CHUNK {
                        let o = HEADER_SIZE + i * 4;
                        lidx[i] = u32::from_le_bytes([lhdr[o], lhdr[o + 1], lhdr[o + 2], lhdr[o + 3]]);
                    }
                    let mut all_data = Vec::new();
                    if f.read_to_end(&mut all_data).is_ok() {
                        let mut prev = 0usize;
                        for local in 0..PIX_PER_CHUNK {
                            let end = lidx[local] as usize;
                            if end > prev && end * RECORD_SIZE <= all_data.len() {
                                local_recs.insert(
                                    local,
                                    all_data[prev * RECORD_SIZE..end * RECORD_SIZE].to_vec(),
                                );
                            }
                            prev = end;
                        }
                    }
                }
            }
        }

        // 3. Determine byte spans to fetch for requested pixels, merging gaps <= MERGE_GAP
        let data_base = (HEADER_SIZE + INDEX_SIZE) as u64;
        let mut needed_locals: Vec<(usize, u64, u64)> = Vec::new();
        for &pix in pixels {
            let local = pix - base_pix;
            let start_rec = if local == 0 { 0 } else { remote_idx[local - 1] as u64 };
            let end_rec = remote_idx[local] as u64;
            if end_rec > start_rec {
                let b0 = data_base + start_rec * RECORD_SIZE as u64;
                let b1 = data_base + end_rec * RECORD_SIZE as u64 - 1;
                needed_locals.push((local, b0, b1));
            }
        }
        needed_locals.sort_by_key(|x| x.1);

        let mut groups: Vec<(u64, u64, Vec<(usize, u64, u64)>)> = Vec::new();
        for item in needed_locals {
            if let Some(last) = groups.last_mut() {
                if item.1 <= last.1 + MERGE_GAP {
                    last.1 = last.1.max(item.2);
                    last.2.push(item);
                    continue;
                }
            }
            groups.push((item.1, item.2, vec![item]));
        }

        let mut total_bytes = 0usize;
        for (g0, g1, items) in groups {
            let blob = Self::http_range_get(agent, &fname, g0, g1)?;
            total_bytes += blob.len();
            for (local, b0, b1) in items {
                let off0 = (b0 - g0) as usize;
                let off1 = (b1 - g0 + 1) as usize;
                local_recs.insert(local, blob[off0..off1].to_vec());
            }
        }
        log(&format!(
            "  chunk {chunk}: downloaded {:.2} MB",
            total_bytes as f64 / 1e6
        ));

        // 4. Write updated chunk file atomically
        let mut new_idx = vec![0u32; PIX_PER_CHUNK];
        let mut cum = 0u32;
        for local in 0..PIX_PER_CHUNK {
            if let Some(bytes) = local_recs.get(&local) {
                cum += (bytes.len() / RECORD_SIZE) as u32;
            }
            new_idx[local] = cum;
        }
        let tmp = temp_beside(&chunk_file);
        let write_res = (|| -> Result<()> {
            let mut out = File::create(&tmp)?;
            out.write_all(header_bytes)?;
            for &v in &new_idx {
                out.write_all(&v.to_le_bytes())?;
            }
            for local in 0..PIX_PER_CHUNK {
                if let Some(bytes) = local_recs.get(&local) {
                    out.write_all(bytes)?;
                }
            }
            out.flush()?;
            Ok(())
        })();
        if let Err(e) = write_res {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        fs::rename(&tmp, &chunk_file)?;
        Ok(())
    }

    /// Query all stars within `radius_deg` of `(ra_deg, dec_deg)` (sorted brightest first).
    pub fn query_disc(&self, ra_deg: f64, dec_deg: f64, radius_deg: f64) -> Result<Vec<GaiaXpStar>> {
        let pixels = disc_pixels(ra_deg, dec_deg, radius_deg)?;
        let mut by_chunk: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for p in pixels {
            by_chunk.entry(chunk_of(p)).or_default().push(p);
        }

        let mut stars = Vec::new();
        for (chunk, pix_list) in by_chunk {
            let path = self.chunk_path(chunk);
            if !path.is_file() {
                continue;
            }
            let mut f = File::open(&path)?;
            let mut hdr_idx = vec![0u8; HEADER_SIZE + INDEX_SIZE];
            f.read_exact(&mut hdr_idx)?;
            let mut idx = vec![0u32; PIX_PER_CHUNK];
            for i in 0..PIX_PER_CHUNK {
                let o = HEADER_SIZE + i * 4;
                idx[i] = u32::from_le_bytes([hdr_idx[o], hdr_idx[o + 1], hdr_idx[o + 2], hdr_idx[o + 3]]);
            }
            let base_pix = chunk * PIX_PER_CHUNK;
            let data_base = (HEADER_SIZE + INDEX_SIZE) as u64;
            for p in pix_list {
                let local = p - base_pix;
                let s0 = if local == 0 { 0 } else { idx[local - 1] as usize };
                let s1 = idx[local] as usize;
                if s1 <= s0 {
                    continue;
                }
                let n = s1 - s0;
                f.seek(SeekFrom::Start(data_base + (s0 * RECORD_SIZE) as u64))?;
                let mut raw = vec![0u8; n * RECORD_SIZE];
                f.read_exact(&mut raw)?;
                for rec in raw.chunks_exact(RECORD_SIZE) {
                    let st = parse_record(rec);
                    if crate::mosaic::separation_deg(st.ra, st.dec, ra_deg, dec_deg) <= radius_deg {
                        stars.push(st);
                    }
                }
            }
        }
        stars.sort_by(|a, b| a.mag.total_cmp(&b.mag));
        Ok(stars)
    }

    pub fn status(&self) -> (usize, usize, u64) {
        let covered = self.covered_pixels().len();
        let mut files = 0usize;
        let mut bytes = 0u64;
        if let Ok(rd) = fs::read_dir(&self.root) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("dat") {
                    files += 1;
                    bytes += fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                }
            }
        }
        (covered, files, bytes)
    }

    pub fn clear(&self) -> Result<()> {
        if self.root.is_dir() {
            fs::remove_dir_all(&self.root)?;
        }
        Ok(())
    }
}

/// Extract `(ra, dec, search_radius_deg)` from a FITS image header + optics.
pub fn field_of_fits(path: &Path, focal_mm: f64, pixel_um: f64) -> Option<(f64, f64, f64)> {
    let h = read_header(path).ok()?;
    let ra = h.get_f64("CRVAL1").or_else(|| h.get_f64("RA"))?;
    let dec = h.get_f64("CRVAL2").or_else(|| h.get_f64("DEC"))?;
    if !(-90.0..=90.0).contains(&dec) || h.width == 0 || h.height == 0 {
        return None;
    }
    let scale_deg = crate::mosaic::scale_arcsec(focal_mm, pixel_um) / 3600.0;
    let diag_deg = (h.width as f64).hypot(h.height as f64) * scale_deg;
    let radius = (diag_deg * 0.75 + 0.5).clamp(0.5, 15.0);
    Some((ra, dec, radius))
}
