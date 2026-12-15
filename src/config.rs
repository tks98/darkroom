//! Per-target settings: `<work>/darkroom.toml`, embedded camera/look presets, and built-in defaults.
//!
//! Precedence (highest first):
//!   command-line flag > darkroom.toml > look preset > camera preset > built-in default

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

use crate::error::{Result, StageError};
use crate::paths::{expand_str, resolve_path};

pub const CONFIG_NAME: &str = "darkroom.toml";
pub const FRAMINGS: &[&str] = &["min", "coverage", "cog", "max"];
pub const MOSAIC_CROPS: &[&str] = &["auto", "rotate", "rect", "none"];
pub const STRETCH_METHODS: &[&str] = &["asinh", "ghs"];
pub const BALANCE_RANGE: (f64, f64) = (0.5, 2.0);

pub const SHIPPED_CAMERAS: &[(&str, &str)] = &[
    (
        "seestar-s30-pro",
        include_str!("../presets/cameras/seestar-s30-pro.toml"),
    ),
    (
        "seestar-s30",
        include_str!("../presets/cameras/seestar-s30.toml"),
    ),
    (
        "seestar-s50",
        include_str!("../presets/cameras/seestar-s50.toml"),
    ),
    (
        "zwo-asi294mc-pro",
        include_str!("../presets/cameras/zwo-asi294mc-pro.toml"),
    ),
];

pub const SHIPPED_LOOKS: &[(&str, &str)] = &[
    ("cluster", include_str!("../presets/looks/cluster.toml")),
    ("galaxy", include_str!("../presets/looks/galaxy.toml")),
    ("nebula", include_str!("../presets/looks/nebula.toml")),
];

#[derive(Debug, Clone, PartialEq)]
pub enum AutoNum {
    Auto,
    Num(f64),
}

impl AutoNum {
    pub fn as_num(&self) -> Option<f64> {
        match self {
            AutoNum::Auto => None,
            AutoNum::Num(v) => Some(*v),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CropSpec {
    None,
    Box(usize, usize, usize, usize), // x, y, w, h
    Aspect(usize, usize),            // W:H
}

pub fn parse_crop_box(s: &str) -> Result<(usize, usize, usize, usize)> {
    let parts: Vec<&str> = s.split(',').map(|x| x.trim()).collect();
    if parts.len() != 4 {
        return Err(StageError::new(format!(
            "--crop wants x,y,w,h, got {s:?}"
        )));
    }
    let vals: std::result::Result<Vec<i64>, _> = parts.iter().map(|p| p.parse::<i64>()).collect();
    let vals = vals.map_err(|_| {
        StageError::new(format!(
            "crop wants \"none\", \"x,y,w,h\" or an aspect ratio like \"2:3\", got {s:?}"
        ))
    })?;
    if vals[0] < 0 || vals[1] < 0 || vals[2] <= 0 || vals[3] <= 0 {
        return Err(StageError::new(format!(
            "crop box needs x,y >= 0 and w,h > 0, got {s:?}"
        )));
    }
    Ok((
        vals[0] as usize,
        vals[1] as usize,
        vals[2] as usize,
        vals[3] as usize,
    ))
}

pub fn parse_aspect(s: &str) -> Result<(usize, usize)> {
    let parts: Vec<&str> = s.split(':').map(|x| x.trim()).collect();
    if parts.len() != 2 {
        return Err(StageError::new(format!(
            "aspect ratio wants W:H with whole numbers, got {s:?}"
        )));
    }
    let w: i64 = parts[0].parse().map_err(|_| {
        StageError::new(format!(
            "aspect ratio wants W:H with whole numbers, got {s:?}"
        ))
    })?;
    let h: i64 = parts[1].parse().map_err(|_| {
        StageError::new(format!(
            "aspect ratio wants W:H with whole numbers, got {s:?}"
        ))
    })?;
    if w <= 0 || h <= 0 {
        return Err(StageError::new(format!(
            "aspect ratio wants positive numbers, got {s:?}"
        )));
    }
    Ok((w as usize, h as usize))
}

pub fn parse_crop_spec(s: Option<&str>) -> Result<CropSpec> {
    let t = s.unwrap_or("none").trim();
    if t.eq_ignore_ascii_case("none") || t.is_empty() {
        return Ok(CropSpec::None);
    }
    if t.contains(':') {
        let (w, h) = parse_aspect(t)?;
        return Ok(CropSpec::Aspect(w, h));
    }
    let (x, y, w, h) = parse_crop_box(t)?;
    Ok(CropSpec::Box(x, y, w, h))
}

pub fn parse_center(s: &str) -> Result<(usize, usize)> {
    let parts: Vec<&str> = s.split(',').map(|x| x.trim()).collect();
    if parts.len() != 2 {
        return Err(StageError::new(format!(
            "crop centre wants \"x,y\" in pixels, got {s:?}"
        )));
    }
    let x: i64 = parts[0].parse().map_err(|_| {
        StageError::new(format!(
            "crop centre wants \"x,y\" in pixels, got {s:?}"
        ))
    })?;
    let y: i64 = parts[1].parse().map_err(|_| {
        StageError::new(format!(
            "crop centre wants \"x,y\" in pixels, got {s:?}"
        ))
    })?;
    if x < 0 || y < 0 {
        return Err(StageError::new(format!(
            "crop centre wants non-negative \"x,y\" in pixels, got {s:?}"
        )));
    }
    Ok((x as usize, y as usize))
}

pub fn parse_balance(value: &str) -> Result<[f64; 3]> {
    let (lo, hi) = BALANCE_RANGE;
    let bad = || {
        StageError::new(format!(
            "balance should be three numbers \"R,G,B\", each from {lo} to {hi} (1,1,1 = unchanged), like \"0.92,0.90,1.18\"; got {value:?}"
        ))
    };
    let parts: Vec<&str> = value.split(',').map(|s| s.trim()).collect();
    if parts.len() != 3 {
        return Err(bad());
    }
    let mut out = [0.0; 3];
    for (i, p) in parts.iter().enumerate() {
        let v: f64 = p.parse().map_err(|_| bad())?;
        if !v.is_finite() || v < lo || v > hi {
            return Err(bad());
        }
        out[i] = v;
    }
    Ok(out)
}

pub fn parse_narrowband(value: &str) -> Result<Option<[(f64, f64); 3]>> {
    let t = value.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let bad = || {
        StageError::new(format!(
            "narrowband should be \"none\" or three \"wavelength/bandwidth\" pairs in nm for R, G and B, like \"656.28/12,500.7/12,500.7/12\"; got {value:?}"
        ))
    };
    let parts: Vec<&str> = t.split(',').map(|s| s.trim()).collect();
    if parts.len() != 3 {
        return Err(bad());
    }
    let mut out = [(0.0, 0.0); 3];
    for (i, p) in parts.iter().enumerate() {
        let pair: Vec<&str> = p.split('/').collect();
        if pair.len() != 2 {
            return Err(bad());
        }
        let wl: f64 = pair[0].trim().parse().map_err(|_| bad())?;
        let bw: f64 = pair[1].trim().parse().map_err(|_| bad())?;
        if !(300.0..=1100.0).contains(&wl) || !(bw > 0.0 && bw <= 200.0) {
            return Err(StageError::new(format!(
                "narrowband: {p:?} should be a wavelength of 300 to 1100 nm and a bandwidth of 0 to 200 nm"
            )));
        }
        out[i] = (wl, bw);
    }
    Ok(Some(out))
}

#[derive(Debug, Clone)]
pub struct CameraMeta {
    pub name: Option<String>,
    pub match_keyword: Option<String>,
    pub match_text: Option<String>,
    pub bayer: Option<String>,
    pub sub_glob: String,
    pub filters: BTreeMap<String, String>,
    pub darks_glob: String,
    pub darks_filename: String,
}

impl Default for CameraMeta {
    fn default() -> Self {
        Self {
            name: None,
            match_keyword: None,
            match_text: None,
            bayer: None,
            sub_glob: "*.fit".to_string(),
            filters: BTreeMap::new(),
            darks_glob: "MasterDark_*.fit".to_string(),
            darks_filename: r"MasterDark_(?P<nframes>\d+)_(?P<exposure>\d+(?:\.\d+)?)s_(?P<temp>-?\d+(?:\.\d+)?)C_(?P<date>\d{8}-\d{6})\.fit".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    None,
    Str(String),
    Float(f64),
    Int(i64),
    Bool(bool),
    AutoNum(AutoNum),
}

impl Val {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Val::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> f64 {
        match self {
            Val::Float(v) => *v,
            Val::Int(v) => *v as f64,
            _ => panic!("expected float, got {self:?}"),
        }
    }
    pub fn as_i64(&self) -> i64 {
        match self {
            Val::Int(v) => *v,
            Val::Float(v) => *v as i64,
            _ => panic!("expected int, got {self:?}"),
        }
    }
    pub fn as_bool(&self) -> bool {
        match self {
            Val::Bool(b) => *b,
            _ => panic!("expected bool, got {self:?}"),
        }
    }
    pub fn as_auto_num(&self) -> AutoNum {
        match self {
            Val::AutoNum(a) => a.clone(),
            Val::Float(v) => AutoNum::Num(*v),
            Val::Int(v) => AutoNum::Num(*v as f64),
            _ => AutoNum::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyType {
    Str,
    Path,
    Float,
    Int,
    Bool,
    AutoNum,
}

#[derive(Debug, Clone)]
pub struct SchemaEntry {
    pub section: &'static str,
    pub key: &'static str,
    pub typ: KeyType,
    pub default: Val,
    pub doc: &'static str,
}

pub const SECTIONS: &[&str] = &[
    "target", "stack", "bge", "color", "denoise", "deconv", "stretch", "starnet", "finish",
];

pub fn schema() -> Vec<SchemaEntry> {
    use KeyType::*;
    vec![
        // [target]
        SchemaEntry { section: "target", key: "name", typ: Str, default: Val::None, doc: "object name (informational)" },
        SchemaEntry { section: "target", key: "subs", typ: Path, default: Val::None, doc: "folder with the light subs" },
        SchemaEntry { section: "target", key: "dark", typ: Str, default: Val::None, doc: "\"auto\" (pick from dark_library), \"none\", a master dark, or a folder of raw darks" },
        SchemaEntry { section: "target", key: "dark_library", typ: Path, default: Val::None, doc: "master-dark library, used when dark = \"auto\"" },
        SchemaEntry { section: "target", key: "bias", typ: Str, default: Val::Str("none".into()), doc: "\"none\", a master bias, or a folder of raw bias frames" },
        SchemaEntry { section: "target", key: "flats", typ: Str, default: Val::Str("none".into()), doc: "\"none\", a master flat, or a folder of raw flats" },
        SchemaEntry { section: "target", key: "camera", typ: Str, default: Val::None, doc: "camera preset name, or the path of a camera .toml" },
        SchemaEntry { section: "target", key: "look", typ: Str, default: Val::None, doc: "look preset name, or the path of a look .toml" },
        // [stack]
        SchemaEntry { section: "stack", key: "framing", typ: Str, default: Val::Str("min".into()), doc: "min (area common to all frames) | coverage (at least 95%, single field at 1x) | cog (centre of gravity) | max (bounding box)" },
        SchemaEntry { section: "stack", key: "crop_coverage", typ: Int, default: Val::Int(0), doc: "upright crop from the full canvas at a percentage of peak RGB coverage (1 to 100, 0 off)" },
        SchemaEntry { section: "stack", key: "keep_fwhm", typ: Float, default: Val::Float(90.0), doc: "percent of frames kept by weighted FWHM" },
        SchemaEntry { section: "stack", key: "keep_round", typ: Float, default: Val::Float(90.0), doc: "percent of frames kept by roundness" },
        SchemaEntry { section: "stack", key: "keep_bkg", typ: Float, default: Val::Float(100.0), doc: "percent of frames kept by background level, darkest first (100 = no filter; lower it to drop cloud)" },
        SchemaEntry { section: "stack", key: "keep_stars", typ: Float, default: Val::Float(100.0), doc: "percent of frames kept by number of stars, most first (100 = no filter)" },
        SchemaEntry { section: "stack", key: "clean", typ: Bool, default: Val::Bool(false), doc: "delete any temporary scratch folder after a successful stack" },
        SchemaEntry { section: "stack", key: "mosaic", typ: Bool, default: Val::Bool(false), doc: "mosaic (many pointings): plate-solve each frame, stack onto one canvas (framing max), crop to the data" },
        SchemaEntry { section: "stack", key: "mosaic_crop", typ: Str, default: Val::Str("auto".into()), doc: "auto (trim shallow edges) | rotate (widest filled rectangle) | rect (upright) | none" },
        SchemaEntry { section: "stack", key: "drizzle", typ: Int, default: Val::Int(1), doc: "1 (normal RCD debayer + bicubic stack) | 2 (2x CFA Bayer Drizzle: skips debayering, drops raw sensels onto a 2x grid)" },
        SchemaEntry { section: "stack", key: "pixfrac", typ: Float, default: Val::Float(0.8), doc: "drop shrink factor for Bayer Drizzle (0.1 to 1.0; smaller = sharper but needs more dithered subs)" },
        SchemaEntry { section: "stack", key: "cpu", typ: Bool, default: Val::Bool(false), doc: "run stacking on the CPU instead of the GPU (Metal / DX12 / Vulkan via wgpu)" },
        // [bge]
        SchemaEntry { section: "bge", key: "residual_chroma", typ: Bool, default: Val::Bool(false), doc: "reduce a broad single-channel cast in broadband galaxy fields" },
        SchemaEntry { section: "bge", key: "smoothing", typ: Float, default: Val::Float(0.1), doc: "GraXpert background smoothing" },
        SchemaEntry { section: "bge", key: "cpu", typ: Bool, default: Val::Bool(false), doc: "run on the CPU instead of the GPU" },
        // [color]
        SchemaEntry { section: "color", key: "sensor", typ: Str, default: Val::Str("Sony IMX585".into()), doc: "SPCC one-shot-colour sensor name" },
        SchemaEntry { section: "color", key: "filter", typ: Str, default: Val::Str("UV/IR Block".into()), doc: "SPCC filter name" },
        SchemaEntry { section: "color", key: "focal", typ: Float, default: Val::Float(160.0), doc: "focal length in mm (plate solve)" },
        SchemaEntry { section: "color", key: "pixel", typ: Float, default: Val::Float(2.9), doc: "pixel size in um (plate solve)" },
        SchemaEntry { section: "color", key: "catalog", typ: Str, default: Val::Str("gaia".into()), doc: "plate-solve catalogue" },
        SchemaEntry { section: "color", key: "whiteref", typ: Str, default: Val::Str("Average Spiral Galaxy".into()), doc: "SPCC white reference" },
        SchemaEntry { section: "color", key: "narrowband", typ: Str, default: Val::Str("none".into()), doc: "\"none\", or SPCC narrowband mode for a dual-band filter: \"R_nm/bw,G_nm/bw,B_nm/bw\" (e.g. \"656.28/12,500.7/12,500.7/12\")" },
        // [denoise]
        SchemaEntry { section: "denoise", key: "model", typ: Str, default: Val::Str("graxpert".into()), doc: "graxpert or darkroom-v3 (experimental, requires the verified model)" },
        SchemaEntry { section: "denoise", key: "strength", typ: Float, default: Val::Float(0.6), doc: "denoise strength 0..1" },
        SchemaEntry { section: "denoise", key: "sky_strength", typ: Float, default: Val::Float(0.0), doc: "denoise strength 0..1 for the sky, blended in after the stretch (strength then sets the target); 0 = off" },
        SchemaEntry { section: "denoise", key: "stride", typ: Int, default: Val::Int(192), doc: "step between denoise tiles in pixels, 64 to 224; 128 keeps the centre of each tile as GraXpert does, other values blend overlapping tiles (192: about half the time of 128)" },
        SchemaEntry { section: "denoise", key: "cpu", typ: Bool, default: Val::Bool(false), doc: "run on the CPU instead of the GPU (CoreML / DirectML / CUDA)" },
        // [deconv]
        SchemaEntry { section: "deconv", key: "strength", typ: Float, default: Val::Float(0.0), doc: "GraXpert object deconvolution strength 0..1; 0 = off (the stage is skipped)" },
        SchemaEntry { section: "deconv", key: "psf", typ: AutoNum, default: Val::AutoNum(crate::config::AutoNum::Auto), doc: "star FWHM in pixels, or \"auto\" to measure it from the denoised image" },
        SchemaEntry { section: "deconv", key: "cpu", typ: Bool, default: Val::Bool(false), doc: "run on the CPU instead of the GPU (CoreML / DirectML / CUDA)" },
        // [stretch]
        SchemaEntry { section: "stretch", key: "asinh", typ: Float, default: Val::Float(25.0), doc: "asinh -human stretch factor" },
        SchemaEntry { section: "stretch", key: "shadows", typ: Float, default: Val::Float(-2.5), doc: "autostretch shadows clipping (sigma)" },
        SchemaEntry { section: "stretch", key: "target_bg", typ: Float, default: Val::Float(0.10), doc: "autostretch target background" },
        SchemaEntry { section: "stretch", key: "sat", typ: Float, default: Val::Float(0.35), doc: "HSL saturation amount" },
        SchemaEntry { section: "stretch", key: "method", typ: Str, default: Val::Str("asinh".into()), doc: "\"asinh\" (asinh -human) | \"ghs\" (generalised hyperbolic stretch)" },
        SchemaEntry { section: "stretch", key: "ghs_d", typ: Float, default: Val::Float(4.0), doc: "ghs stretch strength D (0..10)" },
        SchemaEntry { section: "stretch", key: "ghs_b", typ: Float, default: Val::Float(12.0), doc: "ghs local intensity b (-5..15; higher concentrates the stretch near SP)" },
        SchemaEntry { section: "stretch", key: "highlights", typ: Float, default: Val::Float(0.0), doc: "Reserve highlight headroom using linear brightness (0 to 1)" },
        SchemaEntry { section: "stretch", key: "ghs_hp", typ: Float, default: Val::Float(0.9), doc: "ghs highlight protection HP (0..1; above it the stretch is linear)" },
        SchemaEntry { section: "stretch", key: "ghs_sp", typ: AutoNum, default: Val::AutoNum(crate::config::AutoNum::Auto), doc: "ghs symmetry point SP (0..1), or \"auto\" for the sky level of the input" },
        SchemaEntry { section: "stretch", key: "balance", typ: Str, default: Val::Str("1,1,1".into()), doc: "\"R,G,B\" multipliers on the linear image before the stretch (cosmetic white balance; each 0.5..2)" },
        // [starnet]
        SchemaEntry { section: "starnet", key: "dir", typ: Path, default: Val::None, doc: "folder containing starnet2 or starnet++ (else $DARKROOM_STARNET_DIR, then `darkroom get-starnet`'s install)" },
        // [finish]
        SchemaEntry { section: "finish", key: "gamma", typ: Float, default: Val::Float(1.6), doc: ">1 dims star halos more than cores (smaller stars)" },
        SchemaEntry { section: "finish", key: "star_strength", typ: Float, default: Val::Float(0.95), doc: "star layer multiplier" },
        SchemaEntry { section: "finish", key: "mid", typ: Float, default: Val::Float(0.45), doc: "midtone on the starless layer (<0.5 brightens)" },
        SchemaEntry { section: "finish", key: "sat", typ: Float, default: Val::Float(1.2), doc: "saturation on the starless layer" },
        SchemaEntry { section: "finish", key: "yb", typ: Float, default: Val::Float(1.8), doc: ">1 stretches yellow/blue differences inside the galaxy (cosmetic)" },
        SchemaEntry { section: "finish", key: "core", typ: Float, default: Val::Float(0.3), doc: "compress the brightest part of the target, keeping its detail (0 = off)" },
        SchemaEntry { section: "finish", key: "sharpen", typ: Float, default: Val::Float(0.8), doc: "unsharp-mask amount on the galaxy luminance" },
        SchemaEntry { section: "finish", key: "sharpen_radius", typ: Float, default: Val::Float(2.0), doc: "unsharp-mask Gaussian sigma (px)" },
        SchemaEntry { section: "finish", key: "black", typ: Float, default: Val::Float(0.02), doc: "black point lift on the starless layer" },
        SchemaEntry { section: "finish", key: "hdr", typ: Float, default: Val::Float(0.0), doc: "compress the brightness of bright regions on the starless layer and bring out their inner structure (0 = off)" },
        SchemaEntry { section: "finish", key: "green", typ: Float, default: Val::Float(0.0), doc: "take a green cast out of the image (SCNR, average neutral), 0 (off) to 1" },
        SchemaEntry { section: "finish", key: "chroma", typ: Float, default: Val::Float(0.0), doc: "Smooth colour noise while retaining brightness detail (0 to 1)" },
        SchemaEntry { section: "finish", key: "black_knee", typ: Float, default: Val::Float(0.0), doc: "width of a soft knee at the black point: shadows are compressed instead of clipped (0 = hard clip)" },
        SchemaEntry { section: "finish", key: "erode", typ: Int, default: Val::Int(0), doc: "3x3 erosion passes on the star layer" },
        SchemaEntry { section: "finish", key: "neutral", typ: Bool, default: Val::Bool(true), doc: "neutralise the sky colour" },
        SchemaEntry { section: "finish", key: "crop", typ: Str, default: Val::Str("none".into()), doc: "\"none\", pixels \"x,y,w,h\", or an aspect ratio like \"2:3\" around the target" },
        SchemaEntry { section: "finish", key: "crop_center", typ: Str, default: Val::None, doc: "centre \"x,y\" for an aspect-ratio crop (default: brightest part of the starless image)" },
        SchemaEntry { section: "finish", key: "crop_scale", typ: Float, default: Val::Float(1.0), doc: "aspect-ratio crop: fraction of the largest box that fits (1 = largest; lower for a small target)" },
        SchemaEntry { section: "finish", key: "blue_shift", typ: Float, default: Val::Float(0.0), doc: "turn purple hues toward blue, 0 (off) to 1 (cosmetic)" },
        SchemaEntry { section: "finish", key: "core_white", typ: Float, default: Val::Float(0.0), doc: "take colour out of the brightest part of the image, 0 (off) to 1 (cosmetic)" },
        SchemaEntry { section: "finish", key: "palette", typ: Str, default: Val::Str("rgb".into()), doc: "\"rgb\" (natural) | \"hoo\" (Ha->R, OIII->G/B) | \"foraxx\" (dynamic golden-teal Ha/OIII palette, applied to the nebula layer)" },
        SchemaEntry { section: "finish", key: "stars", typ: Str, default: Val::Str("reduce".into()), doc: "\"reduce\" (remove stars with StarNet, enhance, add them back smaller) | \"keep\" (no star removal: for clusters)" },
    ]
}

fn is_legacy_ignored(section: &str, key: &str) -> bool {
    matches!(
        (section, key),
        ("stack", "backend")
            | ("bge", "backend")
            | ("color", "backend")
            | ("color", "spcc_mode")
            | ("color", "catalog_fallback")
            | ("color", "spcc_local")
            | ("denoise", "batch")
            | ("denoise", "threads")
            | ("stretch", "backend")
    )
}

fn is_calibration_key(section: &str, key: &str) -> bool {
    section == "target" && matches!(key, "dark" | "bias" | "flats")
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub values: HashMap<(String, String), Val>,
    pub sources: HashMap<(String, String), String>,
    pub camera_meta: CameraMeta,
    pub config_path: Option<PathBuf>,
}

impl Settings {
    pub fn get(&self, section: &str, key: &str) -> &Val {
        &self.values[&(section.to_string(), key.to_string())]
    }
    pub fn get_str(&self, section: &str, key: &str) -> Option<&str> {
        self.get(section, key).as_str()
    }
    pub fn get_f64(&self, section: &str, key: &str) -> f64 {
        self.get(section, key).as_f64()
    }
    pub fn get_i64(&self, section: &str, key: &str) -> i64 {
        self.get(section, key).as_i64()
    }
    pub fn get_bool(&self, section: &str, key: &str) -> bool {
        self.get(section, key).as_bool()
    }
    pub fn get_auto_num(&self, section: &str, key: &str) -> AutoNum {
        self.get(section, key).as_auto_num()
    }
    pub fn source(&self, section: &str, key: &str) -> &str {
        self.sources
            .get(&(section.to_string(), key.to_string()))
            .map(|s| s.as_str())
            .unwrap_or("built-in")
    }
}

pub fn is_preset_path(name: &str) -> bool {
    name.ends_with(".toml") || name.contains('/') || name.contains('\\')
}

pub fn camera_preset_names() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = SHIPPED_CAMERAS.iter().map(|(k, _)| *k).collect();
    v.sort_unstable();
    v
}

pub(crate) fn seestar_preset_names() -> impl Iterator<Item = &'static str> {
    camera_preset_names().into_iter().filter(|s| s.starts_with("seestar-"))
}

pub fn look_preset_names() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = SHIPPED_LOOKS.iter().map(|(k, _)| *k).collect();
    v.sort_unstable();
    v
}

fn read_toml_file(path: &Path, what: &str) -> Result<toml::Table> {
    let text = fs::read_to_string(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            StageError::new(format!("{what} not found: {}", path.display()))
        } else {
            StageError::new(format!("cannot read {what} {}: {e}", path.display()))
        }
    })?;
    text.parse::<toml::Table>()
        .map_err(|e| StageError::new(format!("{what} {} is not valid TOML: {e}", path.display())))
}

fn load_preset_table(
    kind: &str,
    name: &str,
    base: Option<&Path>,
) -> Result<(toml::Table, String, Option<PathBuf>)> {
    if is_preset_path(name) {
        let mut p = expand_str(name);
        if !p.is_absolute() {
            if let Some(b) = base {
                p = b.join(p);
            }
        }
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.to_string());
        let tbl = read_toml_file(&p, &format!("{} preset", &kind[..kind.len() - 1]))?;
        let parent = p.parent().map(|d| d.to_path_buf());
        return Ok((tbl, stem, parent));
    }
    let list = if kind == "cameras" {
        SHIPPED_CAMERAS
    } else {
        SHIPPED_LOOKS
    };
    if let Some((_, text)) = list.iter().find(|(k, _)| *k == name) {
        let tbl = text
            .parse::<toml::Table>()
            .map_err(|e| StageError::new(format!("built-in preset {name} invalid TOML: {e}")))?;
        return Ok((tbl, name.to_string(), None));
    }
    let avail: Vec<&str> = list.iter().map(|(k, _)| *k).collect();
    Err(StageError::new(format!(
        "unknown {} preset {name:?}; available: {}",
        &kind[..kind.len() - 1],
        avail.join(", ")
    )))
}

pub fn load_camera(
    name: &str,
    base: Option<&Path>,
) -> Result<(toml::Table, CameraMeta, String, Option<PathBuf>)> {
    let (mut data, stem, parent) = load_preset_table("cameras", name, base)?;
    let mut meta = CameraMeta::default();

    if let Some(v) = data.remove("camera") {
        let tbl = v
            .as_table()
            .ok_or_else(|| StageError::new(format!("camera preset {name}: [camera] should be a table")))?;
        for (k, val) in tbl {
            let s = val.as_str().ok_or_else(|| {
                StageError::new(format!("camera preset {name}: [camera] {k} should be a string"))
            })?;
            match k.as_str() {
                "name" => meta.name = Some(s.to_string()),
                "match_keyword" => meta.match_keyword = Some(s.to_string()),
                "match" => meta.match_text = Some(s.to_string()),
                "bayer" => meta.bayer = Some(s.to_string()),
                "sub_glob" => meta.sub_glob = s.to_string(),
                _ => {
                    return Err(StageError::new(format!(
                        "camera preset {name}: unknown key [camera] {k}"
                    )));
                }
            }
        }
    }
    if let Some(v) = data.remove("filters") {
        let tbl = v
            .as_table()
            .ok_or_else(|| StageError::new(format!("camera preset {name}: [filters] should be a table")))?;
        for (k, val) in tbl {
            let s = val.as_str().ok_or_else(|| {
                StageError::new(format!("camera preset {name}: [filters] {k} should be a string"))
            })?;
            meta.filters.insert(k.clone(), s.to_string());
        }
    }
    if let Some(v) = data.remove("darks") {
        let tbl = v
            .as_table()
            .ok_or_else(|| StageError::new(format!("camera preset {name}: [darks] should be a table")))?;
        for (k, val) in tbl {
            let s = val.as_str().ok_or_else(|| {
                StageError::new(format!("camera preset {name}: [darks] {k} should be a string"))
            })?;
            match k.as_str() {
                "glob" => meta.darks_glob = s.to_string(),
                "filename" => meta.darks_filename = s.to_string(),
                _ => {
                    return Err(StageError::new(format!(
                        "camera preset {name}: unknown key [darks] {k}"
                    )));
                }
            }
        }
    }
    Regex::new(&meta.darks_filename).map_err(|e| {
        StageError::new(format!(
            "camera preset {name}: [darks] filename is not a valid regular expression ({e}): {:?}",
            meta.darks_filename
        ))
    })?;
    Ok((data, meta, stem, parent))
}

fn coerce_toml(
    section: &str,
    key: &str,
    typ: KeyType,
    v: &toml::Value,
    where_str: &str,
    base: Option<&Path>,
) -> Result<Val> {
    let want = match typ {
        KeyType::Float | KeyType::Int => "a number",
        KeyType::AutoNum => "a number or \"auto\"",
        KeyType::Bool => "bool",
        KeyType::Str => "str",
        KeyType::Path => "path",
    };
    let bad = || {
        StageError::new(format!(
            "{where_str}: [{section}] {key} should be {want}, got {v}"
        ))
    };
    match typ {
        KeyType::AutoNum => match v {
            toml::Value::String(s) => {
                if s.trim().eq_ignore_ascii_case("auto") {
                    Ok(Val::AutoNum(AutoNum::Auto))
                } else {
                    let n: f64 = s.trim().parse().map_err(|_| bad())?;
                    if !n.is_finite() {
                        return Err(bad());
                    }
                    Ok(Val::AutoNum(AutoNum::Num(n)))
                }
            }
            toml::Value::Float(f) => {
                if !f.is_finite() {
                    return Err(bad());
                }
                Ok(Val::AutoNum(AutoNum::Num(*f)))
            }
            toml::Value::Integer(i) => Ok(Val::AutoNum(AutoNum::Num(*i as f64))),
            _ => Err(bad()),
        },
        KeyType::Bool => match v {
            toml::Value::Boolean(b) => Ok(Val::Bool(*b)),
            _ => Err(bad()),
        },
        KeyType::Float => match v {
            toml::Value::Float(f) => {
                if !f.is_finite() {
                    return Err(bad());
                }
                Ok(Val::Float(*f))
            }
            toml::Value::Integer(i) => Ok(Val::Float(*i as f64)),
            _ => Err(bad()),
        },
        KeyType::Int => match v {
            toml::Value::Integer(i) => Ok(Val::Int(*i)),
            toml::Value::Float(f) if f.is_finite() && f.fract() == 0.0 => Ok(Val::Int(*f as i64)),
            _ => Err(bad()),
        },
        KeyType::Str | KeyType::Path => match v {
            toml::Value::String(s) => {
                let is_cal_path = is_calibration_key(section, key)
                    && !s.trim().eq_ignore_ascii_case("auto")
                    && !s.trim().eq_ignore_ascii_case("none");
                if typ == KeyType::Path || is_cal_path {
                    let mut p = expand_str(s);
                    if !p.is_absolute() {
                        if let Some(b) = base {
                            p = b.join(p);
                        }
                    }
                    Ok(Val::Str(p.to_string_lossy().into_owned()))
                } else {
                    Ok(Val::Str(s.clone()))
                }
            }
            _ => Err(bad()),
        },
    }
}

fn layer_table(
    values: &mut HashMap<(String, String), Val>,
    sources: &mut HashMap<(String, String), String>,
    schema_map: &HashMap<(&'static str, &'static str), KeyType>,
    data: &toml::Table,
    label: &str,
    where_str: &str,
    base: Option<&Path>,
    allowed_sections: &[&str],
) -> Result<()> {
    for (section, body) in data {
        if !allowed_sections.contains(&section.as_str()) {
            if SECTIONS.contains(&section.as_str())
                || matches!(section.as_str(), "camera" | "filters" | "darks")
            {
                return Err(StageError::new(format!(
                    "{where_str}: section [{section}] is not allowed here"
                )));
            }
            return Err(StageError::new(format!(
                "{where_str}: unknown section [{section}]; known: {}",
                allowed_sections.join(", ")
            )));
        }
        let tbl = body
            .as_table()
            .ok_or_else(|| StageError::new(format!("{where_str}: [{section}] should be a table")))?;
        for (key, value) in tbl {
            if is_legacy_ignored(section, key) {
                continue;
            }
            let Some(&typ) = schema_map.get(&(section.as_str(), key.as_str())) else {
                return Err(StageError::new(format!(
                    "{where_str}: unknown key [{section}] {key}"
                )));
            };
            let coerced = coerce_toml(section, key, typ, value, where_str, base)?;
            values.insert((section.clone(), key.clone()), coerced);
            sources.insert((section.clone(), key.clone()), label.to_string());
        }
    }
    Ok(())
}

pub fn config_file(work: &Path, config: Option<&Path>) -> Result<Option<PathBuf>> {
    if let Some(c) = config {
        let p = resolve_path(c);
        if !p.is_file() {
            return Err(StageError::new(format!(
                "config file not found: {}",
                p.display()
            )));
        }
        return Ok(Some(p));
    }
    let p = resolve_path(work).join(CONFIG_NAME);
    Ok(if p.is_file() { Some(p) } else { None })
}

fn check_values(values: &mut HashMap<(String, String), Val>) -> Result<()> {
    let get = |values: &HashMap<(String, String), Val>, s: &str, k: &str| {
        values[&(s.to_string(), k.to_string())].clone()
    };

    let framing = get(values, "stack", "framing").as_str().unwrap().to_string();
    if !FRAMINGS.contains(&framing.as_str()) {
        return Err(StageError::new(format!(
            "[stack] framing should be one of {}, got {framing:?}",
            FRAMINGS.join(", ")
        )));
    }
    let coverage = get(values, "stack", "crop_coverage").as_i64();
    if !(0..=100).contains(&coverage) {
        return Err(StageError::new("[stack] crop_coverage must be 0 (off) or 1 to 100 percent"));
    }
    let mcrop = get(values, "stack", "mosaic_crop").as_str().unwrap().to_string();
    if !MOSAIC_CROPS.contains(&mcrop.as_str()) {
        return Err(StageError::new(format!(
            "[stack] mosaic_crop should be one of {}, got {mcrop:?}",
            MOSAIC_CROPS.join(", ")
        )));
    }
    for k in ["keep_fwhm", "keep_round", "keep_bkg", "keep_stars"] {
        let v = get(values, "stack", k).as_f64();
        if !(v > 0.0 && v <= 100.0) {
            return Err(StageError::new(format!(
                "[stack] {k} is a percentage (0 < value <= 100), got {v}"
            )));
        }
    }
    let drizzle = get(values, "stack", "drizzle").as_i64();
    if coverage == 0 && framing == "coverage" && (drizzle != 1 || get(values, "stack", "mosaic").as_bool()) {
        return Err(StageError::new("coverage framing requires a single field at 1x (no mosaic or drizzle)"));
    }
    if drizzle != 1 && drizzle != 2 {
        return Err(StageError::new(format!(
            "[stack] drizzle should be 1 (off) or 2 (2x Bayer Drizzle), got {drizzle}"
        )));
    }
    let pixfrac = get(values, "stack", "pixfrac").as_f64();
    if !(pixfrac >= 0.1 && pixfrac <= 1.0) {
        return Err(StageError::new(format!(
            "[stack] pixfrac should be between 0.1 and 1.0, got {pixfrac}"
        )));
    }

    let crop_str = get(values, "finish", "crop").as_str().unwrap().to_string();
    parse_crop_spec(Some(&crop_str)).map_err(|e| StageError::new(format!("[finish] {e}")))?;
    if let Some(cc) = get(values, "finish", "crop_center").as_str() {
        parse_center(cc).map_err(|e| StageError::new(format!("[finish] {e}")))?;
    }
    let stars = get(values, "finish", "stars").as_str().unwrap().to_string();
    if stars != "reduce" && stars != "keep" {
        return Err(StageError::new(format!(
            "[finish] stars should be \"reduce\" or \"keep\", got {stars:?}"
        )));
    }
    if !matches!(get(values, "denoise", "model").as_str(), Some("graxpert" | "darkroom-v3")) {
        return Err(StageError::new("[denoise] model must be graxpert or darkroom-v3"));
    }
    let palette = get(values, "finish", "palette").as_str().unwrap().to_string();
    if !matches!(palette.as_str(), "rgb" | "hoo" | "foraxx") {
        return Err(StageError::new(format!(
            "[finish] palette should be \"rgb\", \"hoo\", or \"foraxx\", got {palette:?}"
        )));
    }
    let cscale = get(values, "finish", "crop_scale").as_f64();
    if !(cscale > 0.0 && cscale <= 1.0) {
        return Err(StageError::new(format!(
            "[finish] crop_scale is a fraction (0 < value <= 1), got {cscale}"
        )));
    }

    let ranges: &[(&str, &str, fn(f64) -> bool, &str)] = &[
        ("bge", "smoothing", |v| (0.0..=1.0).contains(&v), "0 to 1"),
        ("color", "focal", |v| v > 0.0, "a focal length in mm (> 0)"),
        ("color", "pixel", |v| v > 0.0, "a pixel size in um (> 0)"),
        ("denoise", "strength", |v| (0.0..=1.0).contains(&v), "0 to 1"),
        ("denoise", "sky_strength", |v| (0.0..=1.0).contains(&v), "0 (off) to 1"),
        ("denoise", "stride", |v| (64.0..=224.0).contains(&v), "a tile stride in pixels, 64 to 224"),
        ("deconv", "strength", |v| (0.0..=1.0).contains(&v), "0 (off) to 1"),
        ("stretch", "asinh", |v| v > 0.0, "a stretch factor > 0"),
        ("stretch", "shadows", |v| (-10.0..=0.0).contains(&v), "a clipping point in sigma, -10 to 0"),
        ("stretch", "target_bg", |v| v > 0.0 && v < 1.0, "a background level between 0 and 1"),
        ("stretch", "sat", |v| v >= -1.0, "a saturation amount >= -1"),
        ("stretch", "ghs_d", |v| (0.0..=10.0).contains(&v), "a stretch strength from 0 to 10"),
        ("stretch", "ghs_b", |v| (-5.0..=15.0).contains(&v), "a local intensity from -5 to 15"),
        ("stretch", "highlights", |v| (0.0..=1.0).contains(&v), "0 to 1"),
        ("stretch", "ghs_hp", |v| (0.0..=1.0).contains(&v), "a highlight protection point from 0 to 1"),
        ("finish", "gamma", |v| v > 0.0, "> 0 (1 = unchanged)"),
        ("finish", "star_strength", |v| (0.0..=1.0).contains(&v), "0 to 1"),
        ("finish", "mid", |v| v > 0.0 && v < 1.0, "between 0 and 1 (0.5 = unchanged)"),
        ("finish", "sat", |v| v >= 0.0, ">= 0 (1 = unchanged)"),
        ("finish", "yb", |v| v >= 0.0, ">= 0 (1 = off)"),
        ("finish", "core", |v| (0.0..=1.0).contains(&v), "0 (off) to 1"),
        ("finish", "sharpen", |v| v >= 0.0, ">= 0 (0 = off)"),
        ("finish", "sharpen_radius", |v| v > 0.0, "a radius in pixels (> 0)"),
        ("finish", "black", |v| (0.0..1.0).contains(&v), "0 or more and below 1"),
        ("finish", "chroma", |v| (0.0..=1.0).contains(&v), "0 to 1"),
        ("finish", "black_knee", |v| (0.0..=0.5).contains(&v), "0 (hard clip) to 0.5"),
        ("finish", "hdr", |v| (0.0..=1.0).contains(&v), "0 (off) to 1"),
        ("finish", "green", |v| (0.0..=1.0).contains(&v), "0 (off) to 1"),
        ("finish", "erode", |v| v >= 0.0, "a whole number of passes, 0 or more"),
        ("finish", "blue_shift", |v| (0.0..=1.0).contains(&v), "0 (off) to 1"),
        ("finish", "core_white", |v| (0.0..=1.0).contains(&v), "0 (off) to 1"),
    ];
    for &(sec, key, ok, want) in ranges {
        let v = get(values, sec, key).as_f64();
        if !ok(v) {
            return Err(StageError::new(format!(
                "[{sec}] {key} should be {want}, got {v}"
            )));
        }
    }

    if let AutoNum::Num(psf) = get(values, "deconv", "psf").as_auto_num() {
        if !(psf > 0.0 && psf <= 50.0) {
            return Err(StageError::new(format!(
                "[deconv] psf is the star FWHM in pixels (0 < value <= 50) or \"auto\", got {psf}"
            )));
        }
    }

    let method = get(values, "stretch", "method")
        .as_str()
        .unwrap()
        .trim()
        .to_lowercase();
    if !STRETCH_METHODS.contains(&method.as_str()) {
        return Err(StageError::new(format!(
            "[stretch] method should be \"asinh\" or \"ghs\", got {method:?}"
        )));
    }
    values.insert(("stretch".into(), "method".into()), Val::Str(method));

    let ghs_hp = get(values, "stretch", "ghs_hp").as_f64();
    if let AutoNum::Num(sp) = get(values, "stretch", "ghs_sp").as_auto_num() {
        if !(0.0..=ghs_hp).contains(&sp) {
            return Err(StageError::new(format!(
                "[stretch] ghs_sp should be \"auto\" or a symmetry point from 0 to ghs_hp ({ghs_hp}), got {sp}"
            )));
        }
    }

    let bal = get(values, "stretch", "balance").as_str().unwrap().to_string();
    parse_balance(&bal).map_err(|e| StageError::new(format!("[stretch] {e}")))?;

    for key in ["dark", "bias", "flats"] {
        if let Some(s) = get(values, "target", key).as_str() {
            let low = s.trim().to_lowercase();
            if low == "auto" || low == "none" {
                values.insert(("target".into(), key.into()), Val::Str(low));
            }
        }
    }
    for key in ["bias", "flats"] {
        if get(values, "target", key).as_str() == Some("auto") {
            return Err(StageError::new(format!(
                "[target] {key} should be \"none\", a master file or a folder of raw frames; \"auto\" is only for dark"
            )));
        }
    }

    let nb = get(values, "color", "narrowband").as_str().unwrap().to_string();
    parse_narrowband(&nb).map_err(|e| StageError::new(format!("[color] {e}")))?;
    if nb.trim().eq_ignore_ascii_case("none") {
        values.insert(("color".into(), "narrowband".into()), Val::Str("none".into()));
    }

    Ok(())
}

pub fn resolve(
    work: &Path,
    config: Option<&Path>,
    overrides: &HashMap<(String, String), Val>,
    use_file: bool,
) -> Result<Settings> {
    let entries = schema();
    let mut values: HashMap<(String, String), Val> = HashMap::new();
    let mut sources: HashMap<(String, String), String> = HashMap::new();
    let mut schema_map: HashMap<(&'static str, &'static str), KeyType> = HashMap::new();
    for e in &entries {
        values.insert((e.section.into(), e.key.into()), e.default.clone());
        sources.insert((e.section.into(), e.key.into()), "built-in".into());
        schema_map.insert((e.section, e.key), e.typ);
    }

    let path = if use_file {
        config_file(work, config)?
    } else {
        None
    };
    let cfg = if let Some(ref p) = path {
        read_toml_file(p, "config file")?
    } else {
        toml::Table::new()
    };
    let base = path.as_ref().and_then(|p| p.parent());

    let target_tbl = cfg.get("target").and_then(|v| v.as_table());
    let cam_override = overrides.get(&("target".into(), "camera".into()));
    let look_override = overrides.get(&("target".into(), "look".into()));
    let camera = cam_override
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .or_else(|| {
            target_tbl
                .and_then(|t| t.get("camera"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        });
    let look = look_override
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .or_else(|| {
            target_tbl
                .and_then(|t| t.get("look"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        });

    let preset_sections: Vec<&str> = SECTIONS.iter().copied().filter(|&s| s != "target").collect();
    let cwd = std::env::current_dir().ok();
    let mut camera_meta = CameraMeta::default();

    if let Some(ref cam_name) = camera {
        let cam_base = if cam_override.is_some() {
            cwd.as_deref()
        } else {
            base
        };
        let (cam_settings, meta, stem, parent) = load_camera(cam_name, cam_base)?;
        camera_meta = meta;
        layer_table(
            &mut values,
            &mut sources,
            &schema_map,
            &cam_settings,
            &format!("camera preset {stem}"),
            cam_name,
            parent.as_deref(),
            &preset_sections,
        )?;
    }

    if let Some(ref look_name) = look {
        let look_base = if look_override.is_some() {
            cwd.as_deref()
        } else {
            base
        };
        let (look_settings, stem, parent) = load_preset_table("looks", look_name, look_base)?;
        layer_table(
            &mut values,
            &mut sources,
            &schema_map,
            &look_settings,
            &format!("look preset {stem}"),
            look_name,
            parent.as_deref(),
            &preset_sections,
        )?;
    }

    if !cfg.is_empty() {
        let fname = path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| CONFIG_NAME.into());
        let where_str = path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| CONFIG_NAME.into());
        layer_table(
            &mut values,
            &mut sources,
            &schema_map,
            &cfg,
            &fname,
            &where_str,
            base,
            SECTIONS,
        )?;
    }

    for ((sec, key), val) in overrides {
        if let Some(&typ) = schema_map.get(&(sec.as_str(), key.as_str())) {
            let final_val = match (typ, val) {
                (KeyType::Path, Val::Str(s)) => {
                    let mut p = expand_str(s);
                    if !p.is_absolute() {
                        if let Some(ref d) = cwd {
                            p = d.join(p);
                        }
                    }
                    Val::Str(p.to_string_lossy().into_owned())
                }
                (KeyType::Str, Val::Str(s))
                    if is_calibration_key(sec, key)
                        && !s.trim().eq_ignore_ascii_case("auto")
                        && !s.trim().eq_ignore_ascii_case("none") =>
                {
                    let mut p = expand_str(s);
                    if !p.is_absolute() {
                        if let Some(ref d) = cwd {
                            p = d.join(p);
                        }
                    }
                    Val::Str(p.to_string_lossy().into_owned())
                }
                _ => val.clone(),
            };
            values.insert((sec.clone(), key.clone()), final_val);
            sources.insert((sec.clone(), key.clone()), "flag".into());
        }
    }

    check_values(&mut values)?;
    Ok(Settings {
        values,
        sources,
        camera_meta,
        config_path: path,
    })
}

pub fn toml_val_str(v: &Val) -> String {
    match v {
        Val::Bool(b) => if *b { "true" } else { "false" }.into(),
        Val::Int(i) => i.to_string(),
        Val::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                format!("{f}")
            }
        }
        Val::AutoNum(AutoNum::Auto) => "\"auto\"".into(),
        Val::AutoNum(AutoNum::Num(f)) => toml_val_str(&Val::Float(*f)),
        Val::Str(s) => quote_toml_str(s),
        Val::None => "\"...\"".into(),
    }
}

fn quote_toml_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (c as u32) == 0x7F => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn render_config(
    explicit: &HashMap<(String, String), Val>,
    effective: &Settings,
    header_lines: &[String],
) -> String {
    let mut lines: Vec<String> = header_lines
        .iter()
        .map(|l| format!("# {}", l).trim_end().to_string())
        .collect();
    lines.push("#".into());
    lines.push(
        "# Precedence: command-line flag > this file > look preset > camera preset > built-in default.".into(),
    );
    lines.push(
        "# Keys that are commented out show the value in effect; remove the '#' to change one.".into(),
    );
    lines.push("# Relative paths are relative to this file.".into());

    let entries = schema();
    for &section in SECTIONS {
        lines.push(String::new());
        lines.push(format!("[{section}]"));
        for e in entries.iter().filter(|e| e.section == section) {
            let k = (section.to_string(), e.key.to_string());
            if let Some(val) = explicit.get(&k) {
                let left = format!("{} = {}", e.key, toml_val_str(val));
                lines.push(format!("{left:<34} # {}", e.doc));
                continue;
            }
            let val = effective.get(section, e.key);
            let src = effective.source(section, e.key);
            if *val == Val::None {
                let example = if e.key == "crop_center" {
                    "x,y"
                } else if e.typ == KeyType::Path {
                    "/path/to/..."
                } else {
                    "..."
                };
                let left = format!("# {} = {}", e.key, quote_toml_str(example));
                lines.push(format!("{left:<34} # {}", e.doc));
            } else {
                let left = format!("# {} = {}", e.key, toml_val_str(val));
                lines.push(format!("{left:<34} # {} [{src}]", e.doc));
            }
        }
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_shipped_seestar_s30_pro_and_galaxy() {
        let base = resolve(Path::new("."), None, &HashMap::new(), false).unwrap();
        let mut ov = HashMap::new();
        ov.insert(
            ("target".into(), "camera".into()),
            Val::Str("seestar-s30-pro".into()),
        );
        ov.insert(("target".into(), "look".into()), Val::Str("galaxy".into()));
        let with_presets = resolve(Path::new("."), None, &ov, false).unwrap();
        for e in schema() {
            if e.section == "target" {
                continue;
            }
            assert_eq!(
                base.get(e.section, e.key),
                with_presets.get(e.section, e.key),
                "mismatch on [{}] {}",
                e.section,
                e.key
            );
        }
    }

    #[test]
    fn all_shipped_presets_load_cleanly() {
        for &cam in &camera_preset_names() {
            let mut ov = HashMap::new();
            ov.insert(("target".into(), "camera".into()), Val::Str(cam.into()));
            resolve(Path::new("."), None, &ov, false).unwrap();
        }
        for &look in &look_preset_names() {
            let mut ov = HashMap::new();
            ov.insert(("target".into(), "look".into()), Val::Str(look.into()));
            resolve(Path::new("."), None, &ov, false).unwrap();
        }
    }

    #[test]
    fn parse_helpers_work() {
        assert_eq!(parse_crop_spec(Some("none")).unwrap(), CropSpec::None);
        assert_eq!(
            parse_crop_spec(Some("10,20,300,400")).unwrap(),
            CropSpec::Box(10, 20, 300, 400)
        );
        assert_eq!(
            parse_crop_spec(Some("2:3")).unwrap(),
            CropSpec::Aspect(2, 3)
        );
        assert_eq!(parse_balance("0.92,0.90,1.18").unwrap(), [0.92, 0.90, 1.18]);
        let nb = parse_narrowband("656.28/12,500.7/12,500.7/12").unwrap().unwrap();
        assert_eq!(nb[0], (656.28, 12.0));
        assert_eq!(nb[1], (500.7, 12.0));
    }
}
