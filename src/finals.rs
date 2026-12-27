//! A preview alone says nothing about whether the other export is intact.
use crate::error::{Result, StageError};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};
use tiff::decoder::{ChunkType, Decoder, DecodingResult};

fn damaged(name: &str) -> StageError {
    StageError::new(format!(
        "Cannot verify {name}. Restore the original file or rerun the finish stage before exporting."
    ))
}

fn length(work: &Path, name: &str) -> Result<u64> {
    fs::symlink_metadata(work.join(name))
        .ok()
        .filter(|m| m.is_file() && m.len() > 0)
        .map(|m| m.len())
        .ok_or_else(|| damaged(name))
}

// Called only after the stage has flushed and installed all its outputs.
pub(crate) fn fingerprints(work: &Path, names: &[&str]) -> Result<Value> {
    let mut files = json!({});
    for &name in names {
        let len = length(work, name)?;
        let hash = crate::models::sha256_file(&work.join(name))?;
        files[name] = json!({"bytes":len,"sha256":hash});
    }
    Ok(files)
}

pub(crate) fn matches_file(work: &Path, name: &str, entry: &Value) -> Result<bool> {
    Ok(entry["bytes"] == length(work, name)?
        && entry["sha256"] == crate::models::sha256_file(&work.join(name))?)
}

fn completed(record: &Value) -> Result<()> {
    if record["incomplete"] == true {
        return Err(StageError::new("The finish stage did not complete. Resume processing or rerun finish before exporting."));
    }
    Ok(())
}

/// Mac sessions can open a legacy TIFF without a JPEG. Let the caller compare
/// the recorded digest to the in-memory bytes it actually presents.
pub fn recorded_tiff_digest(work: &Path) -> Result<Option<String>> {
    let record = read_record(work)?;
    completed(&record)?;
    record.get("finals").map(|files| {
        let entry = &files["final.tif"];
        if entry["bytes"] != length(work, "final.tif")? {
            return Err(damaged("final.tif"));
        }
        entry["sha256"].as_str().map(str::to_owned).ok_or_else(|| damaged("final.tif"))
    }).transpose()
}

// Reuse the preview cache key instead of rereading both TIFFs on every edit.
// Older finish records have no binding, including manually assembled projects.
pub(crate) fn check_edit_sources(work: &Path, digests: &[String; 2]) -> Result<()> {
    let record = read_record(work)?;
    completed(&record)?;
    if let Some(sources) = record.get("edit_sources") {
        for (name, digest) in [crate::pipeline::STRETCHED_TIF, crate::pipeline::STARLESS_FILE]
            .into_iter().zip(digests)
        {
            if !digest.is_empty() && sources[name]["sha256"].as_str() != Some(digest) {
                return Err(damaged(name));
            }
        }
    }
    Ok(())
}

pub(crate) fn check(work: &Path, record: &Value) -> Result<()> {
    completed(record)?;
    if let Some(files) = record.get("finals") {
        for name in ["final.jpg", "final.tif"] {
            if !matches_file(work, name, &files[name])? {
                return Err(damaged(name));
            }
        }
        return Ok(());
    }

    // Legacy and copied projects have no fingerprints. Decode both images,
    // reading TIFF strips separately to avoid expanding a mosaic to float RGB.
    for name in ["final.jpg", "final.tif"] {
        length(work, name)?;
    }
    let size = jpeg_size(&work.join("final.jpg")).ok_or_else(|| damaged("final.jpg"))?;
    if tiff_size(&work.join("final.tif")) != Some(size) {
        return Err(damaged("final.tif or its dimensions"));
    }
    Ok(())
}

fn jpeg_size(path: &Path) -> Option<(u32, u32)> {
    let mut file = File::open(path).ok()?;
    // Some JPEG decoders silently pad missing scanlines at EOF.
    file.seek(SeekFrom::End(-2)).ok()?;
    let mut end = [0; 2];
    file.read_exact(&mut end).ok()?;
    if end != [0xff, 0xd9] {
        return None;
    }
    file.rewind().ok()?;
    let reader = image::ImageReader::with_format(BufReader::new(file), image::ImageFormat::Jpeg);
    let rgb = reader.decode().ok()?;
    Some((rgb.width(), rgb.height()))
}

fn tiff_size(path: &Path) -> Option<(u32, u32)> {
    let mut decoder = Decoder::new(BufReader::new(File::open(path).ok()?)).ok()?;
    let (width, height) = decoder.dimensions().ok()?;
    if decoder.colortype().ok()? != tiff::ColorType::RGB(16) || width == 0 || height == 0 {
        return None;
    }
    let chunks = match decoder.get_chunk_type() {
        ChunkType::Strip => decoder.strip_count().ok()?,
        ChunkType::Tile => decoder.tile_count().ok()?,
    };
    let expected = u64::from(width)
        .checked_mul(height.into())?
        .checked_mul(3)?;
    let mut samples = 0u64;
    for i in 0..chunks {
        let DecodingResult::U16(data) = decoder.read_chunk(i).ok()? else {
            return None;
        };
        samples = samples.checked_add(data.len() as u64)?;
    }
    (samples == expected).then_some((width, height))
}

fn read_record(work: &Path) -> Result<Value> {
    Ok(match fs::read(work.join("logs/finish.params.json")) {
        Ok(data) => serde_json::from_slice(&data).map_err(|_| damaged("the finish record"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Null,
        Err(_) => return Err(damaged("the finish record")),
    })
}

/// Read-only desktop preflight. A copied image pair need not have a logs folder.
pub fn validate(work: &Path) -> Result<()> {
    let record = read_record(work)?;
    check(work, &record)?;
    if read_record(work)? != record {
        return Err(StageError::new(
            "The photograph changed during verification. Reopen the project.",
        ));
    }
    Ok(())
}
