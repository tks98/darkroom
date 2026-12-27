use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Catalog {
    pub groups: BTreeMap<String, Vec<PathBuf>>,
    pub skipped: usize,
    pub stacks: usize,
}

pub(super) fn group_key(
    h: &fits::FitsHeader,
    presets: &BTreeMap<String, config::CameraMeta>,
) -> Option<String> {
    let get = |key| h.get_str(key).unwrap_or("").trim().to_string();
    let object = object_key(&get("OBJECT"));
    let filter = get("FILTER");
    let camera = get("CREATOR");
    let exposure = darks::exposure_of(h).unwrap_or_default();
    let bayer = get("BAYERPAT");
    if !presets.values().any(|m| {
        m.match_text.as_ref() == Some(&camera)
            && m.bayer.as_ref() == Some(&bayer)
            && m.filters.contains_key(&filter)
    }) || !exposure.is_finite()
        || exposure <= 0.
        || h.channels != 1
        || object.is_empty()
    {
        return None;
    }
    let key = json!({"target":object,"filter":filter,"camera":camera,"seconds":exposure,
                "gain":h.get_f64("GAIN"),"width":h.width,"height":h.height,"bayer":bayer})
    .to_string();
    Some(key)
}

impl Catalog {
    pub fn walk(
        &mut self,
        dir: &Path,
        presets: &BTreeMap<String, config::CameraMeta>,
    ) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_dir() {
                if !matches!(
                    name.to_ascii_lowercase().as_str(),
                    "darklibrary" | "masters" | "darks" | "dark" | "flats" | "flat" | "bias"
                ) {
                    self.walk(&path, presets)?;
                }
                continue;
            }
            if !darks::is_fits_name(name) {
                continue;
            }
            if name.to_ascii_lowercase().starts_with("stack") {
                self.stacks += 1;
                continue;
            }
            if !darks::matches_glob(name, "Light_*.fit") {
                continue;
            }
            if !kind.is_file() && !path.is_file() {
                self.skipped += 1;
                continue;
            }
            let Ok(h) = fits::read_header(&path) else {
                self.skipped += 1;
                continue;
            };
            let Some(key) = group_key(&h, presets) else {
                self.skipped += 1;
                continue;
            };
            self.groups.entry(key).or_default().push(path);
        }
        Ok(())
    }
}

// Compress a monochrome, locally calibrated overview. Peak 2x2 means
// preserve stars without allowing a single hot sensel to dominate the tile.
pub(super) fn thumbnail(lum: &[f32], w: usize, h: usize) -> String {
    if w < 2 || h < 2 {
        return String::new();
    }
    let step = w.max(h).div_ceil(320) * 2;
    let (nx, ny) = (w.div_ceil(step), h.div_ceil(step));
    let mut bins = vec![0f32; nx * ny];
    let span = step / 2;
    for (y, row) in lum.chunks_exact(w / 2).enumerate() {
        let dst = &mut bins[(y / span) * nx..][..nx];
        for (bin, chunk) in dst.iter_mut().zip(row.chunks(span)) {
            *bin = chunk.iter().copied().fold(*bin, f32::max);
        }
    }
    encode_thumbnail(&bins, nx, ny)
}

fn encode_thumbnail(bins: &[f32], nx: usize, ny: usize) -> String {
    let mut sorted = bins.to_vec();
    let n = sorted.len();
    let low = *sorted.select_nth_unstable_by(n / 10, f32::total_cmp).1;
    let high = *sorted.select_nth_unstable_by(n * 99 / 100, f32::total_cmp).1;
    let range = (high - low).max(1e-9);
    let pixels: Vec<u8> = bins
        .iter()
        .map(|v| (255. * (8. * (v - low) / range).asinh() / 8f32.asinh()) as u8)
        .collect();
    let mut jpeg = Vec::new();
    if jpeg_encoder::Encoder::new(&mut jpeg, 80)
        .encode(&pixels, nx as u16, ny as u16, jpeg_encoder::ColorType::Luma)
        .is_err()
    {
        return String::new();
    }
    STANDARD.encode(jpeg)
}

pub(super) fn selected(files: &[PathBuf], excluded: &[usize]) -> Result<Vec<PathBuf>> {
    let skip: BTreeSet<_> = excluded.iter().copied().collect();
    if skip.len() != excluded.len()
        || skip.last().is_some_and(|&i| i >= files.len())
        || skip.len() == files.len()
    {
        return Err("Check the exposure selection and try again.".into());
    }
    Ok(files
        .iter()
        .enumerate()
        .filter(|(i, _)| !skip.contains(i))
        .map(|(_, p)| p.clone())
        .collect())
}

// Use an immutable, ordered set of links so init, stack, CLI reruns and
// skip records all see the same subset without duplicating the raw data.
pub(super) fn links(work: &Path, files: &[PathBuf], resume: bool) -> Result<PathBuf> {
    let dir = work.join("Exposures");
    if resume {
        if fs::symlink_metadata(&dir)?.file_type().is_symlink()
            || fs::read_dir(&dir)?.count() != files.len()
        {
            return Err("The project's exposure links changed. Import again.".into());
        }
    } else {
        fs::create_dir(&dir)?;
    }
    for (i, src) in files.iter().enumerate() {
        let path = dir.join(format!("Light_{i:08}.fit"));
        if resume {
            if fs::read_link(path)? != *src {
                return Err("An exposure link changed. Import again.".into());
            }
        } else {
            #[cfg(unix)]
            std::os::unix::fs::symlink(src, path)?;
            #[cfg(windows)]
            return Err("New Windows imports require an exposure list.".into());
        }
    }
    Ok(dir)
}

#[test]
fn selection_and_preview() {
    let input = [PathBuf::from("a"), PathBuf::from("b")];
    assert_eq!(selected(&input, &[0]).unwrap(), input[1..]);
    for bad in [&[0, 1][..], &[2], &[1, 1]] {
        assert!(selected(&input, bad).is_err());
    }
    assert!(thumbnail(&[0.1; 12], 7, 9).starts_with("/9j/"));
}

#[test]
fn binned_preview_matches_original_pixel_grid() {
    // Include an incomplete bin and an unpaired last row and column.
    let (w, h) = (643usize, 325usize);
    let step = w.max(h).div_ceil(320) * 2;
    let (nx, ny) = (w.div_ceil(step), h.div_ceil(step));
    let mut bins = vec![0.0f32; nx * ny];
    let mut lum = Vec::new();
    for y in (0..h - 1).step_by(2) {
        for x in (0..w - 1).step_by(2) {
            let sample = ((x * 157 + y * 31) % 1009) as f32 / 1009.0;
            let bin = &mut bins[y / step * nx + x / step];
            *bin = bin.max(sample);
            lum.push(sample);
        }
    }
    assert_eq!(thumbnail(&lum, w, h), encode_thumbnail(&bins, nx, ny));
}

#[test]
fn nested_groups_and_selection_recovery() {
    let root = std::env::temp_dir().join(format!("exposure-groups-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let raw = root.join("raw");
    let night = raw.join("field/night");
    fs::create_dir_all(&night).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&raw, night.join("loop")).unwrap();
    let presets = BTreeMap::from([(
        "seestar-s30-pro".into(),
        config::load_camera("seestar-s30-pro", None).unwrap().1,
    )]);
    let make = |object: &str, seconds: u32, gain: u32| {
        let mut header = String::new();
        for (k, v) in [
            ("SIMPLE", "T"),
            ("BITPIX", "16"),
            ("NAXIS", "2"),
            ("NAXIS1", "16"),
            ("NAXIS2", "16"),
            ("CREATOR", "'ZWO Seestar S30 Pro'"),
            ("BAYERPAT", "'GRBG'"),
            ("FILTER", "'IRCUT'"),
            ("OBJECT", object),
            ("EXPTIME", &seconds.to_string()),
            ("GAIN", &gain.to_string()),
        ] {
            header.push_str(&format!("{k:<8}= {v:<70}"));
        }
        format!("{header}END").into_bytes()
    };
    let mut paths = vec![];
    for (i, (target, duration)) in [
        ("'M 31'", 30),
        ("'NGC224'", 30),
        ("'M 31'", 10),
        ("'M 42'", 30),
        ("'M 31'", 30),
    ]
    .iter()
    .enumerate()
    {
        let file = night.join(format!("Light_{i}.fit"));
        let mut header = make(target, *duration, if i == 4 { 100 } else { 80 });
        header.resize(2880, b' ');
        fs::write(&file, header).unwrap();
        paths.push(file);
    }
    fs::write(raw.join("Stacked_M31.fit"), []).unwrap();
    fs::write(raw.join("Light_bad.fit"), []).unwrap();
    let mut catalog = Catalog::default();
    catalog.walk(&raw, &presets).unwrap();
    assert_eq!(
        (catalog.groups.len(), catalog.skipped, catalog.stacks),
        (4, 1, 1)
    );
    let mut chosen = catalog
        .groups
        .into_values()
        .find(|group| group.len() == 2)
        .unwrap();
    chosen.sort();
    assert_eq!(chosen, paths[..2]);
    chosen.reverse();
    let work = root.join("work");
    fs::create_dir(&work).unwrap();
    let roots = [raw.clone()];
    let list = exposures::prepare(&work, &roots, &chosen, false).unwrap();
    let resume = |files: &[PathBuf]| exposures::prepare(&work, &roots, files, true);
    fs::write(work.join("Exposures/desktop.ini"), b"metadata").unwrap();
    assert_eq!(resume(&chosen).unwrap(), list);
    assert!(resume(&paths[..2]).unwrap_err().to_string().contains("exposure list or original lights changed"));
    assert_eq!(pipeline::select_subs(&list, "Light_*.fit").unwrap().0, chosen);
    assert!(exposures::read(&list, Some(&night)).is_err());

    pipeline::run_init(&pipeline::InitArgs {
        work: work.clone(),
        subs: list.clone(),
        no_dark: true,
        dark: None,
        dark_library: None,
        bias: None,
        flats: None,
        camera: Some("seestar-s30-pro".into()),
        look: "galaxy".into(),
        name: None,
        force: false,
    })
    .unwrap();
    let settings = config::resolve(&work, None, &HashMap::new(), true).unwrap();
    let table = pipeline::build_stack_table(&settings, Some(&work), false).unwrap();
    let params = pipeline::stage_params("stack", &settings, Some(&table));
    assert_eq!(params["subs_count"], 2);
    assert_eq!(params["subs_digest"], pipeline::selection_digest(&chosen));
    // An unselected gain can change independently of the chosen group.
    fs::write(&paths[4], []).unwrap();
    resume(&chosen).unwrap();
    let copied = root.join(list.file_name().unwrap());
    fs::copy(&list, &copied).unwrap();
    assert!(exposures::read(&copied, None).is_err());
    let saved = fs::read(&list).unwrap();
    fs::write(&list, b"[]").unwrap();
    assert!(resume(&chosen).is_err());
    assert!(pipeline::build_stack_table(&settings, Some(&work), false).is_err());
    fs::write(&list, saved).unwrap();
    fs::write(&chosen[0], []).unwrap();
    assert!(resume(&chosen).is_err());
    assert!(pipeline::build_stack_table(&settings, Some(&work), false).is_err());
    #[cfg(unix)]
    {
        let dir = links(&root, &paths, false).unwrap();
        links(&root, &paths, true).unwrap();
        paths.reverse();
        assert!(links(&root, &paths, true).is_err());
        assert!(fs::read_link(dir.join("Light_00000000.fit")).is_ok());
    }
    fs::remove_dir_all(root).unwrap();
}
