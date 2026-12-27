//! Entry points for integrated RGB data and display-referred photographs.
use super::*;
use crate::image_io::{write_tiff_u16_rgb, RgbImage};
use fits::FitsHeader;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

struct Picture {
    pixels: RgbImage,
    header: FitsHeader,
    format: &'static str,
    display_only: bool,
}
fn size(w: usize, h: usize) -> Result<()> {
    if w == 0 || h == 0 || w.max(h) > 65535 || w.checked_mul(h).is_none_or(|n| n > 32 * 1024 * 1024)
    {
        return Err("Choose an RGB image up to 32 megapixels and 65535 pixels per side.".into());
    }
    Ok(())
}

fn decode(path: &Path) -> Result<Picture> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "fit" | "fits" | "fts") {
        let header = fits::read_header(path)?;
        size(header.width, header.height)?;
        if header.channels != 3 || header.naxis != 3 {
            return Err("Choose a three-plane RGB FITS stack. For Bayer lights, import their folder. Mono data is unsupported.".into());
        }
        let img = fits::read_fits(path)?;
        // read_fits already normalizes integer samples and preserves float data.
        let data = img.to_hwc()?;
        return Ok(Picture {
            pixels: RgbImage::new(header.width, header.height, data),
            header,
            format: "FITS",
            display_only: false,
        });
    }
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let format = match reader.format() {
        Some(ImageFormat::Jpeg) => "JPEG",
        Some(ImageFormat::Png) => "PNG",
        Some(ImageFormat::Tiff) => "TIFF",
        _ => return Err("Choose FITS, TIFF, JPEG or PNG.".into()),
    };
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    size(w as usize, h as usize)?;
    if format == "TIFF" && decoder.color_type().channel_count() < 3 {
        return Err("Choose a colour TIFF. Monochrome stacks are unsupported.".into());
    }
    let rotation = decoder.orientation()?;
    let mut img = DynamicImage::from_decoder(decoder)?;
    if img.color().has_alpha() && img.to_rgba32f().pixels().any(|p| p.0[3] != 1.) {
        return Err("Flatten transparency onto a background before importing.".into());
    }
    img.apply_orientation(rotation);
    let pixels = RgbImage::new(
        img.width() as usize,
        img.height() as usize,
        img.into_rgb32f().into_raw(),
    );
    let mut header = FitsHeader::default();
    header.set_str("ROWORDER", "TOP-DOWN");
    Ok(Picture {
        pixels,
        header,
        format,
        display_only: format != "TIFF",
    })
}

fn profile(h: &FitsHeader) -> Option<(&'static str, String)> {
    let creator = h.get_str("CREATOR")?.trim();
    let filter = h.get_str("FILTER")?.trim();
    h.get_f64("RA").filter(|x| x.is_finite())?;
    h.get_f64("DEC").filter(|x| x.is_finite())?;
    for name in crate::config::seestar_preset_names() {
        let meta = config::load_camera(name, None).ok()?.1;
        if meta.match_text.as_deref() == Some(creator) {
            return Some((name, meta.filters.get(filter)?.to_string()));
        }
    }
    None
}

pub(super) fn import(q: Request, source: &Path) -> Result<()> {
    let digest = crate::models::sha256_file(source)?;
    let Picture {
        mut pixels,
        header,
        format,
        display_only,
    } = decode(source)?;
    // Check the decoded scale at both scan and processing time. A few bright
    // stars or negative sky residuals don't establish the units of the field.
    let mut outside = 0;
    for &sample in &pixels.data {
        if !sample.is_finite() {
            return Err("Image contains non-finite samples.".into());
        }
        if sample.abs() > 1.0 {
            outside += 1;
        }
    }
    if outside > pixels.data.len() / 2 {
        return Err("Most samples are outside the expected scale. Normalize the image to 0–1 using the source's detector range before importing.".into());
    }
    let target = header
        .get_str("OBJECT")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| source.file_stem()?.to_str())
        .unwrap_or("Photograph");
    let profile = profile(&header);
    let (w, h) = (pixels.width, pixels.height);
    let Some(dir) = q.work else {
        let mut modes = vec![json!({"id":"display","label":"Already stretched · edit only"})];
        if !display_only {
            modes.push(json!({"id":"stretch","label":"Linear · stretch only"}));
            if w.min(h) >= 256 {
                modes.push(json!({"id":"linear","label":"Linear · full processing"}));
            }
        }
        println!(
            "@scan {}",
            json!({"target":target,"camera":format,"filter":"RGB","count":1,"exposure":0.0,
            "flagged":0,"duplicates":0,"digest":digest,"starNet":false,"look":"galaxy","reason":"Imported RGB image",
            "modes":modes,"imageFormat":format,"width":w,"height":h,"displayOnly":display_only,"calibrate":profile.is_some()})
        );
        return Ok(());
    };
    if q.digest.as_deref() != Some(digest.as_str()) || crate::models::sha256_file(source)? != digest
    {
        return Err("The photograph changed. Import it again.".into());
    }
    let mode = q
        .image_mode
        .as_deref()
        .or(display_only.then_some("display"))
        .ok_or("Choose linear or already stretched.")?;
    if !matches!(mode, "display" | "linear" | "stretch") || (display_only && mode != "display") {
        return Err("Invalid processing mode for this image.".into());
    }
    if mode == "linear" && w.min(h) < 256 {
        return Err(
            "Full linear processing needs at least 256 pixels per side. Choose stretch only."
                .into(),
        );
    }
    if mode == "display" && pixels.data.iter().any(|v| !(0.0..=1.).contains(v)) {
        return Err("Display data must be in range. Normalize floating-point values to 0–1.".into());
    }
    let identity = json!({"image":true,"id":q.recovery_id,"digest":digest,"mode":mode});
    let resume = q.resume.unwrap_or(false);
    if resume && q.recovery_id.as_deref().unwrap_or_default().is_empty() {
        return Err("Missing recovery identifier.".into());
    }
    let work = if resume {
        dir.canonicalize()?
    } else {
        fresh_work(&dir, source, None)?
    };
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    let _lock = lock_project(&work)?;
    if !resume {
        let mut config = format!("[target]\nname = {}\n", toml::Value::String(target.into()));
        if mode == "linear" {
            if let Some((name, filter)) = &profile {
                config += &format!(
                    "camera = \"{name}\"\n[color]\nfilter = {}\n",
                    toml::Value::String(filter.clone())
                );
            }
        }
        let broadband_galaxy = mode == "linear" && profile.is_some()
            && header.get_str("FILTER").is_some_and(|s| s.trim() == "IRCUT")
            && header.get_str("OBJECT").is_some_and(known_galaxy);
        if broadband_galaxy {
            config += "[bge]\nresidual_chroma = true\n[denoise]\nsky_strength = 0.9\n";
        }
        config += "[finish]\nstars = \"keep\"\n";
        if broadband_galaxy { config += "chroma = 0.6\n"; }
        if mode == "display" {
            config+="neutral = false\nmid = 0.5\nblack = 0.0\nsat = 1.0\nhdr = 0.0\ngreen = 0.0\nchroma = 0.0\ncore_white = 0.0\n"
        }
        fs::write(work.join("darkroom.toml"), config)?;
    }
    checkpoint(&work, &identity, resume)?;
    let settings = config::resolve(&work, None, &HashMap::new(), true)?;
    pipeline::set_progress_observer(|unit, done, total| {
        println!("@progress {unit} {done} {total}")
    });
    if mode == "display" {
        if !header.is_top_down() {
            pixels = pixels.flip_vertical()
        }
        write_tiff_u16_rgb(&work.join("stretched.tif"), &pixels)?;
    } else {
        let dst = if mode == "linear" {
            pipeline::STACK_FILE
        } else {
            pipeline::DENOISED_FILE
        };
        fits::write_hwc_f32_fits(&work.join(dst), w, h, &pixels.data, Some(&header), &[])?;
        drop(pixels);
        if mode == "linear" {
            println!("@stage bge");
            pipeline::run_stage_bge(&work, &settings)?;
            if profile.is_some() {
                println!("@stage color");
                pipeline::run_stage_color(&work, &settings)?;
            } else {
                fs::copy(
                    work.join(pipeline::BGE_FILE),
                    work.join(pipeline::SPCC_FILE),
                )?;
            }
            println!("@stage denoise");
            pipeline::run_stage_denoise(&work, &settings, false)?;
        }
        println!("@stage stretch");
        pipeline::run_stage_stretch(&work, &settings)?;
    }
    // Use the same incomplete marker and committed pair as exposure projects.
    // A standalone restart always rebuilds, even with unchanged parameters.
    pipeline::run_pipeline_observed(&work, &settings, "finish", "finish", true, false,
        |stage| println!("@stage {stage}"))?;
    recovery::verify_finish(&work)?;
    checkpoint(&work, &identity, true)?;
    Ok(())
}

#[test]
fn s50_linear_import_requires_a_known_filter_and_pointing() {
    let mut h = FitsHeader::default();
    h.set_str("CREATOR", "ZWO Seestar S50");
    h.set_str("FILTER", "LP");
    assert!(profile(&h).is_none());
    h.set_f64("RA", 1.0);
    h.set_f64("DEC", 1.0);
    assert_eq!(profile(&h), Some(("seestar-s50", "ZWO Seestar LP".into())));
    h.set_str("FILTER", "IRCUT");
    assert_eq!(profile(&h), Some(("seestar-s50", "UV/IR Block".into())));
    h.set_str("FILTER", "unknown");
    assert!(profile(&h).is_none());
}

#[cfg(test)]
mod input_tests {
    use super::*;

    fn request(src: &Path, work: Option<&Path>, mode: Option<&str>) -> Request {
        serde_json::from_value(json!({
            "subs":src, "work":work, "image_mode":mode,
            "digest":crate::models::sha256_file(src).unwrap()
        })).unwrap()
    }

    #[test]
    fn detector_counts_fail_scan_and_both_linear_modes_before_project_setup() {
        let dir = paths::temp_beside(&std::env::temp_dir().join("units"));
        fs::create_dir(&dir).unwrap();
        let src = dir.join("ramp.fit");
        let mut plane: Vec<_> = (0..256 * 256).map(|i| (1200 + i % 256) as f32).collect();
        fits::write_rgb_f32_fits(&src, 256, 256, &plane, &plane, &plane, None, None, &[]).unwrap();
        for mode in [None, Some("stretch"), Some("linear")] {
            // An existing destination also prevents starting a model download if validation regresses.
            let req = request(&src, mode.map(|_| dir.as_path()), mode);
            let error = import(req, &src).unwrap_err().to_string();
            assert!(error.contains("0–1"), "{mode:?}: {error}");
        }
        for v in &mut plane { *v /= 65535.; }
        plane[0] = -0.02;
        plane[1] = 8.;
        fits::write_rgb_f32_fits(&src, 256, 256, &plane, &plane, &plane, None, None, &[]).unwrap();
        import(request(&src, None, None), &src).unwrap();
        let work = dir.join("stretch");
        import(request(&src, Some(&work), Some("stretch")), &src).unwrap();
        assert_eq!(fits::read_fits(&work.join(pipeline::DENOISED_FILE)).unwrap().data[..plane.len()], plane);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn scaled_float_ramp_retains_contrast_through_stretch_import() {
        let dir = paths::temp_beside(&std::env::temp_dir().join("scaled"));
        fs::create_dir(&dir).unwrap();
        let src = dir.join("ramp.fit");
        let plane: Vec<_> = (0..256 * 256).map(|i| (100 + i % 256) as f32).collect();
        fits::write_rgb_f32_fits(&src, 256, 256, &plane, &plane, &plane, None, None, &[]).unwrap();
        let mut bytes = fs::read(&src).unwrap();
        let outputs = ["1.0E-4", "1.0D-4"].map(|scale| {
            let card = bytes[..fits::BLOCK].chunks_exact_mut(80)
                .find(|c| c.starts_with(b"BSCALE  ")).unwrap();
            card[10..30].copy_from_slice(format!("{scale:>20}").as_bytes());
            fs::write(&src, &bytes).unwrap();
            import(request(&src, None, None), &src).unwrap();
            let work = dir.join(scale);
            import(request(&src, Some(&work), Some("stretch")), &src).unwrap();
            let image = crate::image_io::read_tiff_rgb(&work.join(pipeline::STRETCHED_TIF)).unwrap();
            image.data[..256 * 3].chunks_exact(3).map(|p| p[0]).collect::<Vec<_>>()
        });
        fs::remove_dir_all(dir).unwrap();
        assert!(outputs[0].windows(2).all(|w| w[0] < w[1]));
        assert_eq!(outputs[0], outputs[1]);
    }
}
