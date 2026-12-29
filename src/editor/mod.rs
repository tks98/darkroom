//! Versioned desktop edit contract. All values are absolute. Clients own only
//! presentation, draft changes and the native file picker.
mod canvas;
mod export;
use export::Format;
pub use export::{export_final, FinalExport};
use crate::{config, experiment, pipeline, selective};
use std::{collections::HashMap, path::PathBuf};
pub const KEYS: &[&str] = &[
    "mid",
    "black",
    "hdr",
    "sat",
    "chroma",
    "green",
    "sharpen",
    "gamma",
    "yb",
    "sharpen_radius",
    "core_white",
];
use crate::{
    finals, finish,
    image_io::{self, RgbImage},
    models, paths,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use experiment::Controls;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const CROP: [&str; 4] = ["trimLeft", "trimTop", "trimRight", "trimBottom"];
const LOOKS: [&str; 5] = ["Natural", "Balanced", "Dramatic", "Soft glow", "Vivid"];

pub fn initial(s: &config::Settings, separated: bool) -> Controls {
    KEYS.iter()
        .filter(|&&k| separated || !matches!(k, "gamma" | "sharpen" | "yb" | "sharpen_radius"))
        .map(|&k| (k.to_owned(), s.get_f64("finish", k)))
        .collect()
}

pub fn looks(
    values: &Controls,
    s: &config::Settings,
) -> std::collections::BTreeMap<&'static str, Controls> {
    let galaxy = matches!(s.get_str("target", "name"), Some("M31" | "M 31"))
        && s.get_str("target", "look") == Some("galaxy")
        && values.contains_key("yb");
    LOOKS
        .into_iter()
        .map(|name| {
            let mut v = values.clone();
            if galaxy && name != "Natural" {
                for (k, x) in [
                    ("mid", 0.4),
                    ("black", 0.06),
                    ("sat", 2.),
                    ("yb", 2.1),
                    ("sharpen_radius", 25.),
                    ("core_white", 0.75),
                ] {
                    v.insert(k.into(), x);
                }
            }
            let bold = name == "Dramatic";
            if bold || (name == "Natural" && !galaxy) {
                v.insert(
                    "sat".into(),
                    (v["sat"] * if bold { 1.25 } else { 0.8 }).min(3.),
                );
                v.insert(
                    "mid".into(),
                    (v["mid"] + if bold { -0.04 } else { 0.03 }).clamp(0.05, 0.95),
                );
            } else if name == "Soft glow" {
                v.insert("hdr".into(), (v["hdr"] + 0.25).min(1.));
                v.insert("sat".into(), (v["sat"] * 0.92).min(3.));
                if let Some(x) = v.get_mut("sharpen") {
                    *x *= 0.5;
                }
            } else if name == "Vivid" {
                v.insert("sat".into(), (v["sat"] * 1.35).min(3.));
            }
            (name, v)
        })
        .collect()
}

#[derive(Serialize)]
struct Slider {
    key: String,
    label: String,
    section: &'static str,
    min: f64,
    max: f64,
    step: f64,
    initial: f64,
}
fn sliders(base: &Controls) -> Vec<Slider> {
    let mut out = vec![];
    for (key, label, min, max) in [
        ("mid", "Midtone level", 0.01, 0.99),
        ("hdr", "Highlight compression", 0., 1.),
        ("black", "Black point", 0., 0.99),
        ("sat", "Saturation", 0., 3.),
        ("chroma", "Colour noise reduction", 0., 1.),
        ("green", "Green removal", 0., 1.),
        ("sharpen", "Sharpening", 0., 2.),
        ("gamma", "Star gamma", 0.1, 3.),
        ("yb", "Yellow and blue", 0., 3.),
        ("sharpen_radius", "Sharpen radius", 1., 100.),
        ("core_white", "Core white", 0., 1.),
    ] {
        if let Some(&initial) = base.get(key) {
            out.push(Slider {
                key: key.into(),
                label: label.into(),
                section: "Light and colour",
                min: initial.min(min),
                max: initial.max(max),
                step: 0.01,
                initial,
            });
        }
    }
    for key in CROP {
        out.push(Slider {
            key: key.into(),
            label: format!("{} (%)", &key[4..]),
            section: "Crop",
            min: 0.,
            max: 99.,
            step: 0.1,
            initial: 0.,
        });
    }
    let controls = experiment::controls();
    for key in experiment::KEYS {
        let (section, label) = match key {
            "subjectDetail" => ("Subject", "Detail"),
            "subjectLight" => ("Subject", "Brightness"),
            "subjectColor" => ("Subject", "Colour"),
            "starsLight" => ("Stars", "Brightness"),
            "starsColor" => ("Stars", "Colour"),
            "skyLight" => ("Background", "Brightness"),
            "skyColor" => ("Background", "Colour"),
            "levelBlack" => ("Levels", "Black point"),
            "levelWhite" => ("Levels", "White point"),
            "maskMode" => ("Curve mask", "Outside −1 · All 0 · Inside 1"),
            "maskX" => ("Curve mask", "Horizontal position"),
            "maskY" => ("Curve mask", "Vertical position"),
            "maskRX" => ("Curve mask", "Horizontal radius"),
            "maskRY" => ("Curve mask", "Vertical radius"),
            "maskFeather" => ("Curve mask", "Feather"),
            _ => ("Curves", key),
        };
        let c = &controls[key];
        let label = if let Some(k) = label.strip_prefix("curve") {
            let (channel, point) = k.split_at(k.len() - 1);
            format!(
                "{} · {}",
                channel,
                match point {
                    "1" => "Shadows",
                    "2" => "Midtones",
                    _ => "Highlights",
                }
            )
        } else {
            label.into()
        };
        out.push(Slider {
            key: key.into(),
            section,
            label,
            min: c.minimum,
            max: c.maximum,
            step: if c.integer { 1. } else { 0.01 },
            initial: c.default,
        });
    }
    out
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    op: String,
    work: PathBuf,
    revision: Option<String>,
    name: Option<String>,
    destination: Option<PathBuf>,
    format: Option<Format>,
    #[serde(default)]
    edits: Controls,
    #[serde(default)]
    mask: u8,
    #[serde(default)]
    canvas: String,
    reference: Option<Controls>,
    #[serde(default)]
    download: bool,
    #[serde(default)]
    before: bool,
    #[serde(default)]
    history: History,
    #[serde(default)]
    step: i8,
    #[serde(default)]
    restore: bool,
}

// A desktop draft travels with preview requests. Only successful renders
// advance it. Paths, timestamps, masks and presentation state stay out.
#[derive(Default, Deserialize, Serialize)]
struct History {
    entries: Vec<Controls>,
    cursor: usize,
}

impl History {
    fn move_to(
        &mut self,
        step: i8,
        restore: bool,
        edits: &mut Controls,
        controls: &[Slider],
    ) -> Result<()> {
        const LIMIT: usize = 32;
        if self.entries.is_empty() {
            self.entries.push(
                controls
                    .iter()
                    .map(|c| (c.key.clone(), c.initial))
                    .collect(),
            );
        }
        if self.entries.len() > LIMIT
            || self.cursor >= self.entries.len()
            || !(-1..=1).contains(&step)
        {
            return Err("Invalid edit history.".into());
        }
        // A failed preview never advanced the cursor. Undo first discards
        // the rejected controls, including edits that failed during rendering.
        if step == -1 && (restore || check(controls, edits).is_err()) {
            *edits = self.entries[self.cursor].clone();
        } else if step != 0 {
            self.cursor = self
                .cursor
                .checked_add_signed(step as isize)
                .ok_or("Cannot undo this change.")?;
            *edits = self
                .entries
                .get(self.cursor)
                .ok_or("Cannot redo this change.")?
                .clone();
        } else if &self.entries[self.cursor] != edits {
            self.entries.truncate(self.cursor + 1);
            self.entries.push(edits.clone());
            if self.entries.len() > LIMIT {
                self.entries.remove(0);
            }
            self.cursor = self.entries.len() - 1;
        }
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
struct Version {
    name: String,
    edits: Controls,
}

fn check(sliders: &[Slider], edits: &Controls) -> Result<()> {
    for (key, x) in edits {
        if !sliders.iter().any(|c| {
            c.key == *key && (c.min..=c.max).contains(x) && (c.step != 1. || x.fract() == 0.)
        }) {
            return Err(format!("Invalid editor control: {key}").into());
        }
    }
    crop(edits, 10000, 10000)?;
    Ok(())
}

fn crop(edits: &Controls, w: usize, h: usize) -> Result<[usize; 4]> {
    let [l, t, r, b] = CROP.map(|key| edits.get(key).copied().unwrap_or_default());
    let pixels = |v: f64, n: usize| (v * n as f64 / 100.).round() as usize;
    let (x, y) = (pixels(l, w), pixels(t, h));
    let (right, bottom) = (pixels(r, w), pixels(b, h));
    if x + right >= w || y + bottom >= h {
        return Err("The crop must leave some of the photograph visible.".into());
    }
    Ok([x, y, w - x - right, h - y - bottom])
}

// The revision pass already hashes the source TIFFs. Bind their decoded
// pixels to that revision and share them only inside a single helper request.
struct Sources {
    hashes: [String; 2],
    loaded: Option<(RgbImage, Option<RgbImage>)>,
}

impl Sources {
    fn finish(&mut self, work: &Path, params: &finish::FinishParams) -> Result<RgbImage> {
        if self.loaded.is_none() {
            if params.stars == "keep" {
                self.hashes[1].clear();
            }
            if self.hashes[0].is_empty() || (params.stars != "keep" && self.hashes[1].is_empty()) {
                return Err("The project changed. Reopen the editor before continuing.".into());
            }
            finals::check_edit_sources(work, &self.hashes)?;
            let original = image_io::read_tiff_rgb(&work.join("stretched.tif"))?;
            let starless = (params.stars != "keep")
                .then(|| image_io::read_tiff_rgb(&work.join("starless.tif")))
                .transpose()?;
            self.loaded = Some((original, starless));
        }
        let (original, starless) = self.loaded.as_ref().unwrap();
        Ok(finish::render_loaded(original, starless.as_ref(), params, |_| {})?)
    }

    fn verify(&self, work: &Path) -> Result<()> {
        if self.loaded.is_some() {
            for (name, expected) in ["stretched.tif", "starless.tif"].into_iter().zip(&self.hashes) {
                if !expected.is_empty() && models::sha256_file(&work.join(name))? != *expected {
                    return Err("The project changed while rendering.".into());
                }
            }
        }
        Ok(())
    }
}

fn render(work: &Path, base: &Controls, edits: &Controls, mask: u8, sources: &mut Sources) -> Result<RgbImage> {
    let mut overrides = HashMap::new();
    let mut local = selective::Adjustments::default();
    for (key, &v) in edits {
        if CROP.contains(&key.as_str()) {
            continue;
        }
        if local.set(key, v)? {
            continue;
        }
        if base.get(key) != Some(&v) {
            overrides.insert(("finish".to_string(), key.clone()), config::Val::Float(v));
        }
    }
    local.set("showMask", mask as f64)?;
    let mut frame = if overrides.is_empty() {
        let mut image = image_io::read_tiff_rgb(&work.join("final.tif"))?;
        if local.active() {
            local.apply(&mut image)
        }
        image
    } else {
        let settings = config::resolve(work, None, &overrides, true)?;
        let params = pipeline::finish_params_from_settings(&settings)?;
        let mut image = sources.finish(work, &params)?;
        // Match both TIFF16 rounding boundaries of the Mac preview worker.
        experiment::quantize(&mut image);
        if local.active() {
            local.apply(&mut image);
            experiment::quantize(&mut image);
        }
        image
    };
    let [x, y, w, h] = crop(edits, frame.width, frame.height)?;
    if (w, h) != (frame.width, frame.height) {
        frame = finish::crop_rgb(&frame, x, y, w, h)?
    }
    Ok(frame)
}

fn preview(frame: &RgbImage, edge: usize) -> Result<String> {
    let small = experiment::overview(frame, edge);
    let pixels: Vec<_> = small
        .data
        .iter()
        .map(|v| (v.clamp(0., 1.) * 255. + 0.5) as u8)
        .collect();
    let mut bytes = Vec::new();
    jpeg_encoder::Encoder::new(&mut bytes, 93).encode(
        &pixels,
        small.width as u16,
        small.height as u16,
        jpeg_encoder::ColorType::Rgb,
    )?;
    Ok(STANDARD.encode(bytes))
}

// The destination is never opened for overwriting, even if a different app
// creates it while the encoder runs. Publish only a complete, flushed file.
fn publish(dest: &Path, write: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    if !dest.is_absolute() || !dest.parent().is_some_and(Path::is_dir) || dest.try_exists()? {
        return Err("Choose a new file in an existing folder.".into());
    }
    let staging = paths::temp_beside(dest);
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&staging)?;
    let tmp = staging.join("export");
    let result = (|| {
        write(&tmp)?;
        export::install_new(&tmp, dest).map_err(|e| {
            format!("Could not save a new file. Choose a new name on a local drive. {e}")
        })?;
        Ok(())
    })();
    let _ = fs::remove_file(&tmp);
    let _ = fs::remove_dir(&staging);
    result
}

fn revision(work: &Path, base: &Controls) -> Result<(String, Sources)> {
    let mut hashes = [String::new(), String::new()];
    let mut hash = Sha256::new();
    hash.update(work.as_os_str().as_encoded_bytes());
    hash.update(serde_json::to_vec(base)?);
    for name in [
        "final.tif",
        "stretched.tif",
        "darkroom.toml",
        "starless.tif",
    ] {
        let p = work.join(name);
        if p.try_exists()? {
            hash.update(name);
            let digest = models::sha256_file(&p)?;
            hash.update(&digest);
            match name {
                "stretched.tif" => hashes[0] = digest,
                "starless.tif" => hashes[1] = digest,
                _ => {}
            }
        }
    }
    Ok((hex::encode(hash.finalize()), Sources { hashes, loaded: None }))
}

fn versions(dir: &Path, controls: &[Slider]) -> Result<Vec<Version>> {
    if !dir.try_exists()? {
        return Ok(vec![]);
    }
    let mut entries = fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| std::cmp::Reverse(e.file_name()));
    let mut out = vec![];
    for e in entries {
        if e.path().extension().is_some_and(|v| v == "json")
            && e.file_type()?.is_file()
            && e.metadata()?.len() < 65536
        {
            if let Ok(v) = serde_json::from_slice::<Version>(&fs::read(e.path())?) {
                if check(controls, &v.edits).is_ok() {
                    out.push(v)
                }
            }
        }
    }
    Ok(out)
}

pub fn execute(q: Request) -> Result<Value> {
    let dir = dirs::data_local_dir()
        .ok_or("No user data directory")?
        .join("darkroom")
        .join("versions-v1");
    process(q, &dir)
}
fn process(mut q: Request, root: &Path) -> Result<Value> {
    if !matches!(
        q.op.as_str(),
        "open" | "save" | "preview" | "export" | "looks" | "guide"
    ) {
        return Err("Unknown editing operation.".into());
    }
    if !matches!(q.canvas.as_str(), "" | "crop" | "compare" | "sky") {
        return Err("Unknown canvas mode.".into());
    }
    if q.op != "preview"
        && (q.before || q.mask != 0 || !q.canvas.is_empty() || q.reference.is_some())
    {
        return Err("Original and mask views are only available in previews.".into());
    }
    let export = if q.op == "export" {
        let format = q.format.ok_or("Choose JPEG or 16-bit TIFF for export.")?;
        let dest = format.destination(q.destination.ok_or("Choose an export file.")?)?;
        Some((format, dest))
    } else {
        None
    };
    let work = q.work.canonicalize()?;
    if q.op != "preview" {
        finals::validate(&work)?;
    }
    let s = config::resolve(&work, None, &HashMap::new(), true)?;
    let separated = pipeline::finish_params_from_settings(&s)?.stars != "keep";
    let base = initial(&s, separated);
    // A copied pair of finals can still be cropped and selectively edited.
    let can_refinish =
        work.join("stretched.tif").is_file() && (!separated || work.join("starless.tif").is_file());
    let controls = if can_refinish {
        sliders(&base)
    } else {
        sliders(&Controls::new())
    };
    let (id, mut sources) = revision(&work, &base)?;
    let dir = root.join(&id);
    if q.op == "open" {
        return Ok(
            json!({"schema":1,"revision":id,"controls":controls,"presets":if can_refinish {looks(&base,&s)} else {Default::default()},
            "views":["Edited","Subject mask","Stars mask","Background mask","Curve mask"],
            "versions":versions(&dir,&controls)?}),
        );
    }
    if q.revision.as_deref() != Some(&id) {
        return Err("The project changed. Reopen the editor before continuing.".into());
    }
    if q.op == "preview" {
        q.history
            .move_to(q.step, q.restore, &mut q.edits, &controls)?;
    }
    check(&controls, &q.edits)?;
    if q.op == "guide" {
        let frame = render(&work, &base, &q.edits, 0, &mut sources)?;
        sources.verify(&work)?;
        drop(sources);
        let report = serde_json::to_value(crate::analysis::guide(&frame))?;
        let mut suggestions = vec![];
        let metric = |key: &str| report[key].as_f64().unwrap_or_default();
        let value = |key: &str| {
            q.edits
                .get(key)
                .or(base.get(key))
                .copied()
                .unwrap_or_default()
        };
        if can_refinish && metric("upper") > metric("median") + 0.05 {
            if (metric("bright") >= 0.002
                || (metric("bright") >= 0.001 && metric("clipped") >= 0.0001))
                && value("hdr") < 0.45
            {
                suggestions.push(json!({"label":"Soften highlights","edits":{"hdr":(value("hdr")+0.3).min(0.5)}}));
            }
            if let Some(scatter) = report["scatter"].as_f64() {
                if scatter >= 0.004 && value("chroma") < 0.6 {
                    suggestions.push(json!({"label":"Smooth colour noise","edits":{"chroma":(value("chroma")+if scatter>0.01 {0.55} else {0.35}).min(0.65)}}));
                }
                if scatter < 0.01
                    && metric("median") < 0.14
                    && metric("upper") < 0.7
                    && metric("clipped") < 0.0005
                    && metric("bright") < 0.002
                    && value("mid") > 0.39
                {
                    suggestions.push(
                        json!({"label":"Lift faint detail","edits":{"mid":value("mid")-0.025}}),
                    );
                }
            }
        }
        for (key, label) in [
            ("subjectLight", "Reveal faint structure"),
            ("skyColor", "Quiet the sky"),
            ("starsLight", "Soften bright stars"),
            ("subjectDetail", "Enhance structure"),
        ] {
            let Some(value) = report["treatments"][key].as_f64() else {
                continue;
            };
            if q.edits.get(key).copied().unwrap_or_default() != 0. {
                continue;
            }
            if key == "subjectDetail"
                && q.edits
                    .get("sharpen")
                    .or(base.get("sharpen"))
                    .is_some_and(|&x| x != 0.)
            {
                continue;
            }
            suggestions.push(json!({"label":label,"edits":{(key):value}}));
        }
        return Ok(json!({"suggestions":suggestions}));
    }
    if q.op == "looks" {
        if !can_refinish {
            return Err("Look previews require the intermediate images.".into());
        }
        // Render serially so generating five thumbnails never holds five full images.
        let mut thumbnails = serde_json::Map::new();
        for (name, preset) in looks(&base, &s) {
            let mut values = q.edits.clone();
            values.extend(preset);
            let frame = render(&work, &base, &values, 0, &mut sources)?;
            thumbnails.insert(name.into(), json!(preview(&frame, 240)?));
        }
        sources.verify(&work)?;
        return Ok(json!({"thumbnails":thumbnails}));
    }
    let draft = q.edits.clone();
    if q.canvas == "crop" {
        q.edits.retain(|k, _| !CROP.contains(&k.as_str()));
    }
    if q.before {
        q.edits.retain(|k, _| CROP.contains(&k.as_str()));
        q.mask = 0;
    }
    let frame = render(&work, &base, &q.edits, q.mask, &mut sources)?;
    if q.op != "preview" && revision(&work, &base)?.0 != id {
        return Err("The project changed while rendering.".into());
    }
    if let Some((format, dest)) = export {
        publish(&dest, |tmp| {
            match format {
                Format::Jpeg if frame.width <= 65535 && frame.height <= 65535 => {
                    image_io::write_jpeg_rgb(tmp, &frame, 95)?
                }
                Format::Jpeg => {
                    return Err("This photograph is too large for JPEG. Choose 16-bit TIFF.".into())
                }
                Format::Tiff => image_io::write_tiff_u16_rgb(tmp, &frame)?,
            }
            Ok(())
        })?;
        return Ok(json!({"saved":dest}));
    }
    match q.op.as_str() {
        "preview" => {
            let (w, h) = (frame.width, frame.height);
            let mut result = json!({"edits":draft,"history":q.history,"canUndo":q.history.cursor>0,"canRedo":q.history.cursor+1<q.history.entries.len(),"jpeg":preview(&frame,1440)?,"width":w,"height":h,"histogram":canvas::histogram(&frame,&draft)?});
            drop(frame);
            if q.canvas == "compare" {
                result["comparison"] = json!(canvas::compare(
                    &work,
                    &base,
                    &draft,
                    q.reference,
                    &controls,
                    (w, h),
                    &mut sources,
                )?);
            }
            sources.verify(&work)?;
            if q.canvas == "sky" {
                result["sky"] = canvas::sky(&work, &draft, q.download)?;
            }
            Ok(result)
        }
        "save" => {
            let name = q.name.as_deref().unwrap_or("").trim();
            if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
                return Err("Give the version a name of 1–80 characters.".into());
            }
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(&dir)?;
            let tick = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos();
            let path = dir.join(format!("{tick:032}-{:016x}.json", rand::random::<u64>()));
            let bytes = serde_json::to_vec(&Version {
                name: name.into(),
                edits: q.edits,
            })?;
            publish(&path, |tmp| {
                let mut f = fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(tmp)?;
                f.write_all(&bytes)?;
                f.sync_all()?;
                Ok(())
            })?;
            Ok(json!({"versions":versions(&dir,&controls)?}))
        }
        _ => Err("Unknown editing operation.".into()),
    }
}

#[cfg(test)]
mod tests;
