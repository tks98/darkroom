//! Desktop adapters for a single user-selected snapshot. Tool arguments never carry paths.
mod jobs;
mod library;
mod protocol;
mod processing;
use crate::{
    analysis,
    error::{Result, StageError},
    experiment::{Controls, Experiment, Mask, KEYS},
    finish::crop_rgb,
    image_io::RgbImage,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Cursor, Read, Write},
    path::{Path, PathBuf},
};
use tiff::decoder::{Decoder, DecodingResult};

#[derive(clap::Args)]
pub(crate) struct Options {
    /// Private directory containing session.json and base.tif
    #[arg(long, required_unless_present_any = ["library","source"], conflicts_with_all = ["library","source"])]
    session: Option<PathBuf>,
    /// Approve one input image or light folder for processing over MCP
    #[arg(long, requires = "output", conflicts_with_all = ["library","session","proposal"])]
    source: Option<PathBuf>,
    /// Fresh project directory for processed files and exports
    #[arg(long, requires = "source")]
    output: Option<PathBuf>,
    /// Optional approved calibration library
    #[arg(long, requires = "source")]
    darks: Option<PathBuf>,
    /// Folder of approved snapshots managed by the Mac app
    #[arg(long, conflicts_with = "proposal")]
    library: Option<PathBuf>,
    /// Allow a pending candidate in each shared project's Versions menu
    #[arg(long, requires = "library")]
    allow_proposals: bool,
    /// Suppress all image responses
    #[arg(long)]
    metrics_only: bool,
    /// Allow one version proposal at this exact new file, never overwrite
    #[arg(long)]
    proposal: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    sha256: String,
    settings: Controls,
    crop: [usize; 4],
    // Opaque fingerprint of the source project and its current edit.
    parent: String,
}

struct Session {
    edit: Experiment,
    revision: String,
    metrics_only: bool,
    proposal: Option<PathBuf>,
}

fn invalid(message: &str) -> StageError {
    StageError::new(message)
}
fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > limit {
        return Err(invalid("Expected a bounded, regular snapshot file"));
    }
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid("Snapshot too large"));
    }
    Ok(bytes)
}

impl Session {
    fn open(directory: &Path, metrics_only: bool, proposal: Option<PathBuf>) -> Result<Self> {
        let manifest = read(&directory.join("session.json"), 16384)?;
        let mut info: Snapshot =
            serde_json::from_slice(&manifest).map_err(|_| invalid("Invalid session.json"))?;
        // Alpha 9–11 snapshots predate the optional detail control.
        info.settings.entry("subjectDetail".into()).or_insert(0.);
        for key in crate::tone::KEYS {
            info.settings.entry(key.into()).or_insert(0.);
        }
        if info.settings.len() != KEYS.len()
            || info.version != 1
            || info.parent.len() != 64
            || !info.parent.bytes().all(|x| x.is_ascii_hexdigit())
        {
            return Err(invalid("Invalid snapshot version or parent"));
        }
        let bytes = read(&directory.join("base.tif"), 128 << 20)?;
        if hex::encode(Sha256::digest(&bytes)) != info.sha256 {
            return Err(invalid("Snapshot checksum mismatch"));
        }
        let err = |_| invalid("Invalid RGB16 snapshot");
        let mut decoder = Decoder::new(Cursor::new(bytes)).map_err(err)?;
        let (w, h) = decoder.dimensions().map_err(err)?;
        if w == 0
            || h == 0
            || u64::from(w) * u64::from(h) > 16_777_216
            || decoder.colortype().map_err(err)? != tiff::ColorType::RGB(16)
        {
            return Err(invalid("Expected an RGB16 snapshot up to 16 megapixels"));
        }
        let DecodingResult::U16(samples) = decoder.read_image().map_err(err)? else {
            return Err(invalid("Expected 16-bit RGB"));
        };
        drop(decoder);
        let base = RgbImage {
            width: w as usize,
            height: h as usize,
            data: samples.into_iter().map(|v| v as f32 / 65535.).collect(),
        };
        Ok(Self {
            edit: Experiment::new(base, info.settings, info.crop)?,
            revision: hex::encode(Sha256::digest(manifest)),
            metrics_only,
            proposal,
        })
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct View {
    settings: Controls,
    mask: Option<Mask>,
    crop: Option<[usize; 4]>,
    size: Option<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    #[serde(default)]
    inspect: bool,
    variants: Vec<Controls>,
    crop: Option<[usize; 4]>,
    size: Option<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    revision: String,
    name: String,
    settings: Controls,
}

fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).map_err(|_| invalid("Invalid arguments. Check the tool schema."))
}

fn preview(image: &RgbImage, crop: Option<[usize; 4]>, size: usize) -> Result<Value> {
    let view = if let Some([x, y, cw, ch]) = crop {
        if cw > size || ch > size {
            return Err(invalid("Native crop must fit within size"));
        }
        crop_rgb(image, x, y, cw, ch).map_err(|_| invalid("Crop outside visible image"))?
    } else {
        crate::experiment::overview(image, size)
    };
    let rgb: Vec<u8> = view.data.iter().map(|v| (v * 255. + 0.5) as u8).collect();
    let mut bytes = Vec::new();
    jpeg_encoder::Encoder::new(&mut bytes, 95)
        .encode(
            &rgb,
            view.width as u16,
            view.height as u16,
            jpeg_encoder::ColorType::Rgb,
        )
        .map_err(|_| invalid("Preview failed"))?;
    Ok(json!({"type":"image","mimeType":"image/jpeg","data":STANDARD.encode(bytes)}))
}

impl Session {
    fn run(&mut self, name: &str, args: Value, progress: Option<&jobs::Progress>) -> Result<Value> {
        let mut images = Vec::new();
        let mut result = json!({"revision":self.revision,"dimensions":self.edit.dimensions()});
        match name {
            "darkroom_project" if args == json!({}) => {
                result["settings"] = json!(self.edit.current());
                result["metricsOnly"] = json!(self.metrics_only);
                result["controls"] = json!(KEYS);
                result["canPropose"] = json!(self.proposal.is_some());
            }
            "darkroom_preview" | "darkroom_analyze" | "darkroom_experiment" => {
                let batch = name == "darkroom_experiment";
                let (variants, crop, size, mask, inspect) = if batch {
                    let mut b: Batch = decode(args)?;
                    if b.inspect && (b.crop.is_some() || b.size.is_some() || self.metrics_only) {
                        return Err(invalid(
                            "Inspection requires image access and uses fixed framing",
                        ));
                    }
                    if !(1..=3).contains(&b.variants.len()) {
                        return Err(invalid("Supply one to three variants"));
                    }
                    b.variants.insert(0, Controls::new());
                    (b.variants, b.crop, b.size.unwrap_or(640), None, b.inspect)
                } else {
                    let v: View = decode(args)?;
                    if name == "darkroom_analyze"
                        && (v.mask.is_some() || v.crop.is_some() || v.size.is_some())
                    {
                        return Err(invalid("Analysis accepts only settings"));
                    }
                    (
                        vec![v.settings],
                        v.crop,
                        v.size.unwrap_or(1024),
                        v.mask,
                        false,
                    )
                };
                if !(64..=if batch { 768 } else { 1536 }).contains(&size) {
                    return Err(invalid("Invalid preview size"));
                }
                if self.metrics_only
                    && (mask.is_some() || crop.is_some() || name == "darkroom_preview")
                {
                    return Err(invalid("Image access disabled"));
                }
                let mut rows = Vec::new();
                let mut layout = None;
                for patch in variants {
                    if let Some(p) = progress {
                        p.checkpoint(rows.len())?
                    }
                    let frame = self.edit.render(&patch, mask)?;
                    let mut row = json!({"settings":self.edit.settings(&patch)?});
                    if name == "darkroom_analyze" {
                        let mut report = analysis::guide(&frame);
                        report.treatments.retain(|key, _| row["settings"][*key].as_f64() == Some(0.));
                        row["treatments"] = json!(report.treatments);
                        row["regions"] = json!(report.regions);
                        row["metrics"] = json!(report.metrics);
                    } else if mask.is_none() {
                        row["metrics"] = json!(analysis::measure(&frame))
                    }
                    if name != "darkroom_analyze" && !self.metrics_only {
                        if inspect {
                            let grid = layout.get_or_insert_with(|| {
                                crate::inspection::Inspection::locate(&frame)
                            });
                            result["regions"] = json!({"bright":grid.regions[0],"contrast":grid.regions[1],"quiet":grid.regions[2]});
                            images.push(preview(&grid.sheet(&frame)?, None, 1024)?)
                        } else {
                            images.push(preview(&frame, crop, size)?)
                        }
                    }
                    rows.push(row);
                }
                if let Some(p) = progress {
                    p.checkpoint(rows.len())?
                }
                result["renders"] = json!(rows);
            }
            "darkroom_propose" => {
                let path = self
                    .proposal
                    .as_ref()
                    .ok_or_else(|| invalid("Proposal output disabled"))?;
                let p: Proposal = decode(args)?;
                if p.revision != self.revision {
                    return Err(invalid("Stale revision"));
                }
                let name = p.name.trim();
                if name.is_empty()
                    || name.chars().count() > 80
                    || name.chars().any(char::is_control)
                {
                    return Err(invalid("Invalid version name"));
                }
                let settings = self.edit.settings(&p.settings)?;
                if &settings == self.edit.current() {
                    return Err(invalid("No settings changed"));
                }
                let proposal =
                    json!({"version":1,"revision":self.revision,"name":name,"settings":settings});
                let mut file = File::create_new(path)
                    .map_err(|_| invalid("Choose a new writable proposal file"))?;
                file.write_all(proposal.to_string().as_bytes())
                    .and_then(|_| file.sync_all())
                    .map_err(|_| invalid("Could not finish proposal file"))?;
                self.proposal = None;
                result["proposal"] = proposal;
            }
            _ => return Err(invalid("Unknown tool or invalid arguments")),
        }
        let mut content = vec![json!({"type":"text","text":result.to_string()})];
        content.extend(images);
        Ok(json!({"content":content,"structuredContent":result}))
    }
}

pub(crate) fn run(options: Options, mcp: bool) -> Result<()> {
    let session = library::Router::new(options, mcp)?;
    protocol::serve(session, io::stdin().lock(), io::stdout().lock(), mcp)
}
