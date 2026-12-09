//! Pure-Rust FITS primary-HDU reader (2D CFA and 3D RGB) and atomic 32-bit float RGB writer.
//! Never propagates privacy-sensitive keywords (SITELAT, SITELONG, TELESCOP, etc.).

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

const BLOCK: usize = 2880;
const CARD: usize = 80;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct FitsHeader {
    pub bitpix: i32,
    pub naxis: usize,
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub bzero: f64,
    pub bscale: f64,
    pub cards: HashMap<String, String>,
}

impl FitsHeader {
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.cards.get(key).map(|s| s.as_str())
    }

    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.cards.get(key).and_then(|s| s.trim().parse::<f64>().ok())
    }
}

#[derive(Debug, Clone)]
pub struct FitsImage {
    pub header: FitsHeader,
    /// Normalized to [0, 1] float32 (for 16-bit integer FITS, divided by 65535.0; for float32, kept as-is).
    /// Layout: channels * height * width (planar, matching Siril / astropy).
    pub data: Vec<f32>,
}

fn parse_card_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('\'') {
        // Quoted FITS string: ends at single quote not followed by another quote
        let mut out = String::new();
        let mut chars = rest.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    out.push('\'');
                } else {
                    break;
                }
            } else {
                out.push(c);
            }
        }
        return out.trim_end().to_string();
    }
    // Unquoted value: strip optional '/ comment'
    let val = match trimmed.find('/') {
        Some(pos) => &trimmed[..pos],
        None => trimmed,
    };
    val.trim().to_string()
}

pub fn read_fits(path: &Path) -> Result<FitsImage, String> {
    let f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut reader = BufReader::with_capacity(1 << 20, f);
    let mut cards = HashMap::new();
    let mut block = [0u8; BLOCK];
    let mut found_end = false;

    while !found_end {
        reader
            .read_exact(&mut block)
            .map_err(|e| format!("read header {}: {e}", path.display()))?;
        for chunk in block.chunks_exact(CARD) {
            let line = std::str::from_utf8(chunk).unwrap_or("");
            let key = line[..8].trim();
            if key == "END" {
                found_end = true;
                break;
            }
            if &chunk[8..10] == b"= " {
                let val = parse_card_value(&line[10..]);
                cards.insert(key.to_string(), val);
            }
        }
    }

    let bitpix = cards
        .get("BITPIX")
        .and_then(|s| s.parse::<i32>().ok())
        .ok_or_else(|| format!("{}: missing BITPIX", path.display()))?;
    let naxis = cards
        .get("NAXIS")
        .and_then(|s| s.parse::<usize>().ok())
        .ok_or_else(|| format!("{}: missing NAXIS", path.display()))?;
    if naxis < 2 || naxis > 3 {
        return Err(format!("{}: expected NAXIS 2 or 3, got {naxis}", path.display()));
    }
    let width = cards
        .get("NAXIS1")
        .and_then(|s| s.parse::<usize>().ok())
        .ok_or_else(|| format!("{}: missing NAXIS1", path.display()))?;
    let height = cards
        .get("NAXIS2")
        .and_then(|s| s.parse::<usize>().ok())
        .ok_or_else(|| format!("{}: missing NAXIS2", path.display()))?;
    let channels = if naxis == 3 {
        cards
            .get("NAXIS3")
            .and_then(|s| s.parse::<usize>().ok())
            .ok_or_else(|| format!("{}: missing NAXIS3", path.display()))?
    } else {
        1
    };
    let bzero = cards
        .get("BZERO")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);
    let bscale = cards
        .get("BSCALE")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(1.0);

    let npix = width
        .checked_mul(height)
        .and_then(|v| v.checked_mul(channels))
        .ok_or_else(|| format!("{}: image dimensions overflow", path.display()))?;

    let elem_bytes = (bitpix.unsigned_abs() / 8) as usize;
    let total_bytes = npix
        .checked_mul(elem_bytes)
        .ok_or_else(|| format!("{}: byte count overflow", path.display()))?;
    let mut raw = vec![0u8; total_bytes];
    reader
        .read_exact(&mut raw)
        .map_err(|e| format!("read pixels {}: {e}", path.display()))?;

    let mut data = Vec::with_capacity(npix);
    match bitpix {
        16 => {
            let inv = 1.0_f64 / 65535.0;
            for b in raw.chunks_exact(2) {
                let v = i16::from_be_bytes([b[0], b[1]]) as f64;
                let phys = v * bscale + bzero;
                data.push((phys * inv) as f32);
            }
        }
        8 => {
            let inv = 1.0_f64 / 255.0;
            for &b in &raw {
                let phys = (b as f64) * bscale + bzero;
                data.push((phys * inv) as f32);
            }
        }
        -32 => {
            for b in raw.chunks_exact(4) {
                let v = f32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64;
                let phys = v * bscale + bzero;
                data.push(phys as f32);
            }
        }
        -64 => {
            for b in raw.chunks_exact(8) {
                let v = f64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
                let phys = v * bscale + bzero;
                data.push(phys as f32);
            }
        }
        _ => return Err(format!("{}: unsupported BITPIX {bitpix}", path.display())),
    }

    Ok(FitsImage {
        header: FitsHeader {
            bitpix,
            naxis,
            width,
            height,
            channels,
            bzero,
            bscale,
            cards,
        },
        data,
    })
}

fn push_card(buf: &mut Vec<u8>, card: &str) {
    let mut bytes = [b' '; CARD];
    let src = card.as_bytes();
    let n = src.len().min(CARD);
    bytes[..n].copy_from_slice(&src[..n]);
    buf.extend_from_slice(&bytes);
}

fn fmt_str_card(key: &str, val: &str) -> String {
    let escaped = val.replace('\'', "''");
    let padded = if escaped.len() < 8 {
        format!("{escaped:<8}")
    } else {
        escaped
    };
    format!("{key:<8}= '{padded}'")
}

fn fmt_int_card(key: &str, val: usize) -> String {
    format!("{key:<8}= {val:>20}")
}

fn fmt_f64_card(key: &str, val: f64) -> String {
    format!("{key:<8}= {val:>20.10}")
}

/// Write a 32-bit float planar RGB FITS (`(3, height, width)`) atomically via a sibling temp file.
pub fn write_rgb_f32_fits(
    path: &Path,
    width: usize,
    height: usize,
    r: &[f32],
    g: &[f32],
    b: &[f32],
    ref_header: Option<&FitsHeader>,
    stack_count: usize,
    history: &[String],
) -> Result<(), String> {
    let npix = width * height;
    if r.len() != npix || g.len() != npix || b.len() != npix {
        return Err("channel buffer length mismatch when writing FITS".to_string());
    }

    let mut hdr = Vec::with_capacity(BLOCK);
    push_card(&mut hdr, "SIMPLE  =                    T / file does conform to FITS standard");
    push_card(&mut hdr, "BITPIX  =                  -32 / IEEE single precision floating point");
    push_card(&mut hdr, "NAXIS   =                    3 / number of data axes");
    push_card(&mut hdr, &fmt_int_card("NAXIS1", width));
    push_card(&mut hdr, &fmt_int_card("NAXIS2", height));
    push_card(&mut hdr, &fmt_int_card("NAXIS3", 3));
    push_card(&mut hdr, "EXTEND  =                    T / FITS dataset may contain extensions");
    push_card(&mut hdr, "BZERO   =                  0.0 / offset data range");
    push_card(&mut hdr, "BSCALE  =                  1.0 / default scaling factor");
    push_card(&mut hdr, &fmt_int_card("STACKCNT", stack_count));
    push_card(&mut hdr, &fmt_str_card("ROWORDER", "BOTTOM-UP"));

    // Privacy-safe allowlist of observational keywords copied from reference frame
    if let Some(rh) = ref_header {
        for key in ["OBJECT", "FILTER", "DATE-OBS"] {
            if let Some(v) = rh.get_str(key) {
                push_card(&mut hdr, &fmt_str_card(key, v));
            }
        }
        let exp = rh.get_f64("EXPTIME").or_else(|| rh.get_f64("EXPOSURE"));
        if let Some(e) = exp {
            push_card(&mut hdr, &fmt_f64_card("EXPTIME", e));
            push_card(&mut hdr, &fmt_f64_card("LIVETIME", e * (stack_count as f64)));
        }
        for key in ["FOCALLEN", "XPIXSZ", "YPIXSZ", "RA", "DEC", "GAIN"] {
            if let Some(v) = rh.get_f64(key) {
                if v.is_finite() {
                    push_card(&mut hdr, &fmt_f64_card(key, v));
                }
            }
        }
    }
    for line in history {
        push_card(&mut hdr, &format!("HISTORY {line}"));
    }
    push_card(&mut hdr, "END");
    while hdr.len() % BLOCK != 0 {
        hdr.push(b' ');
    }

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
    }
    let tmp = path.with_extension(format!("fit.{}.tmp", std::process::id()));
    let write_res = (|| -> Result<(), String> {
        let f = File::create(&tmp).map_err(|e| format!("create {}: {e}", tmp.display()))?;
        let mut w = BufWriter::with_capacity(1 << 20, f);
        w.write_all(&hdr).map_err(|e| format!("write header: {e}"))?;
        let mut row_bytes = vec![0u8; width * 4];
        for plane in [r, g, b] {
            for y in 0..height {
                let row = &plane[y * width..(y + 1) * width];
                for (i, &v) in row.iter().enumerate() {
                    let clean = if v.is_finite() { v } else { 0.0 };
                    row_bytes[i * 4..(i + 1) * 4].copy_from_slice(&clean.to_be_bytes());
                }
                w.write_all(&row_bytes).map_err(|e| format!("write pixels: {e}"))?;
            }
        }
        let data_bytes = 3 * npix * 4;
        let pad = (BLOCK - (data_bytes % BLOCK)) % BLOCK;
        if pad > 0 {
            w.write_all(&vec![0u8; pad]).map_err(|e| format!("write pad: {e}"))?;
        }
        w.flush().map_err(|e| format!("flush: {e}"))?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("rename {} -> {}: {e}", tmp.display(), path.display())
    })
}
