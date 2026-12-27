//! Direct HTTPS model & SPCC database fetching with exact byte-size and SHA-256 verification.
//! Eliminates GraXpert CLI and Siril installation requirements while never bundling third-party
//! CC BY-NC-SA 4.0 model weights in the repository.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use tar::Archive;

use crate::error::{Result, StageError};
use crate::paths::{bge_model_path, deconv_model_path, denoise_model_path, spcc_db_dir, temp_beside};

pub const BGE_VERSION: &str = "1.0.1";
pub const BGE_BYTES: u64 = 217_663_463;
pub const BGE_SHA256: &str = "4ed3ef68c9f44e821ea4e47572770bb9d4d5df447feae3e758d4c0480fca1f03";

pub const DENOISE_VERSION: &str = "3.0.2";
pub const DENOISE_BYTES: u64 = 477_703_971;
pub const DENOISE_SHA256: &str = "e61c880e7fb955917e91141660e66801c9de5c4f3d9946dc449e5a7dd7346563";

#[cfg(any(all(target_os = "macos", not(feature = "cuda")), test))]
pub(crate) const DERIVED_SHA256: &str =
    "1df0c9804dca8b358d41691a95e59648075fe77d953d3d0d5f5ee2963f512e9b";
pub const DECONV_VERSION: &str = "1.0.1";
pub const DECONV_BYTES: u64 = 279_252_211;
pub const DECONV_SHA256: &str = "36b88b422cf98521a27187bc230a5b9bb3565100f66c967911f7f5602bbe7198";

const HF_BASE: &str = "https://huggingface.co/jromanghf/graxpert-models/resolve/main";
/// Siril's SPCC database, pinned to one commit. The archive bytes are not guaranteed stable,
/// so what is checked is a digest of its JSON entries (see [`spcc_entries_digest`]).
pub const SPCC_DB_COMMIT: &str = "304efb29396e0aaf7a38adb10ef01fc8b236e70d";
pub const SPCC_DB_TARBALL_URL: &str = "https://gitlab.com/free-astro/siril-spcc-database/-/archive/304efb29396e0aaf7a38adb10ef01fc8b236e70d/siril-spcc-database-304efb29396e0aaf7a38adb10ef01fc8b236e70d.tar.gz";
pub const SPCC_DB_DIGEST: &str = "4e35c575c001160bec5a28ce9358ba94fee354c7841186e7b6160a8a1221084e";

/// SHA-256 over `lowercase(relative path) NUL sha256(content) LF` of every `.json` entry, sorted
/// by lowercase path. Paths that differ only by case are left out: upstream has one such pair,
/// and on a case-insensitive disk one file of it overwrites the other.
pub fn spcc_entries_digest(entries: &[(String, String)]) -> String {
    let mut count: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (rel, _) in entries {
        *count.entry(rel.to_lowercase()).or_default() += 1;
    }
    let mut keep: Vec<(String, &str)> = entries
        .iter()
        .filter(|(rel, _)| count[&rel.to_lowercase()] == 1)
        .map(|(rel, h)| (rel.to_lowercase(), h.as_str()))
        .collect();
    keep.sort();
    let mut h = Sha256::new();
    for (rel, d) in keep {
        h.update(format!("{rel}\0{d}\n").as_bytes());
    }
    hex::encode(h.finalize())
}

#[derive(Debug, Clone, Copy)]
pub struct ModelSpec {
    pub name: &'static str,
    pub version: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    pub hf_file: &'static str,
    pub license_file: &'static str,
    pub env_var: &'static str,
}

pub const SPEC_BGE: ModelSpec = ModelSpec {
    name: "background-extraction",
    version: BGE_VERSION,
    bytes: BGE_BYTES,
    sha256: BGE_SHA256,
    hf_file: "graxpert-background-1.0.1.onnx",
    license_file: "licenses/BGE-Model-LICENSE.html",
    env_var: "DARKROOM_BGE_MODEL",
};

pub const SPEC_DENOISE: ModelSpec = ModelSpec {
    name: "denoise",
    version: DENOISE_VERSION,
    bytes: DENOISE_BYTES,
    sha256: DENOISE_SHA256,
    hf_file: "graxpert-denoise-3.0.2.onnx",
    license_file: "licenses/Denoise-Model-LICENSE.html",
    env_var: "DARKROOM_GRAXPERT_MODEL",
};

pub const SPEC_DECONV: ModelSpec = ModelSpec {
    name: "deconvolution",
    version: DECONV_VERSION,
    bytes: DECONV_BYTES,
    sha256: DECONV_SHA256,
    hf_file: "graxpert-deconv-object-1.0.1.onnx",
    license_file: "licenses/Deconvolution-Model-LICENSE.html",
    env_var: "DARKROOM_DECONV_MODEL",
};

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

pub fn model_problem(path: &Path, spec: &ModelSpec, check_hash: bool) -> Option<String> {
    if !path.is_file() {
        return Some(format!("not found: {}", path.display()));
    }
    let size = match fs::metadata(path) {
        Ok(m) => m.len(),
        Err(e) => return Some(format!("cannot stat {}: {e}", path.display())),
    };
    if size != spec.bytes {
        return Some(format!(
            "{} is {size} bytes, not the {} of {} model {}",
            path.display(),
            spec.bytes,
            spec.name,
            spec.version
        ));
    }
    if check_hash {
        match sha256_file(path) {
            Ok(d) if d == spec.sha256 => {}
            Ok(d) => {
                return Some(format!(
                    "{} has the right size but SHA-256 {d} != expected {}",
                    path.display(),
                    spec.sha256
                ));
            }
            Err(e) => return Some(format!("cannot hash {}: {e}", path.display())),
        }
    }
    None
}

pub fn verify_model(path: &Path, spec: &ModelSpec) -> Result<PathBuf> {
    if let Some(prob) = model_problem(path, spec, true) {
        return Err(StageError::new(format!(
            "{} model: {prob}. Delete the file and run `darkroom fetch-models`, or set {}",
            spec.name, spec.env_var
        )));
    }
    Ok(path.to_path_buf())
}

pub(crate) fn http_agent(timeout: Duration) -> ureq::Agent {
    let builder = ureq::AgentBuilder::new();
    // Schannel can obtain missing trusted intermediates on a fresh Windows
    // installation. Keep certificate validation and the pinned file checks.
    #[cfg(windows)]
    let builder = match ureq::native_tls::TlsConnector::new() {
        Ok(tls) => builder.tls_connector(std::sync::Arc::new(tls)),
        Err(_) => builder,
    };
    builder
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(timeout)
        .user_agent("darkroom")
        .build()
}

pub(crate) fn download_verified<F: FnMut(&str)>(
    url: &str,
    dst: &Path,
    expected_bytes: u64,
    expected_sha256: &str,
    progress: impl FnMut(u64),
    mut log: F,
) -> Result<()> {
    let reader = download_reader(url, dst, expected_bytes, &mut log)?;
    install_download(reader, dst, expected_bytes, expected_sha256, progress, log)
}

fn download_reader(
    url: &str,
    dst: &Path,
    expected_bytes: u64,
    mut log: impl FnMut(&str),
) -> Result<impl Read + Send + 'static> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let agent = http_agent(Duration::from_secs(120));
    log(&format!(
        "downloading {url} ({:.1} MB)...",
        expected_bytes as f64 / 1e6
    ));
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| StageError::new(format!("download failed for {url}: {e}")))?;
    Ok(resp.into_reader())
}

// Only the network reader can block on a stalled connection. The installer owns
// its exact temp file and can unwind normally even while that read is pending.
// The setup helper handles one file, so exit also releases any blocked socket.
struct SetupReader<'a> {
    chunks: mpsc::Receiver<std::io::Result<Vec<u8>>>,
    current: std::io::Cursor<Vec<u8>>,
    stop: &'a AtomicBool,
}

impl<'a> SetupReader<'a> {
    fn new(mut input: impl Read + Send + 'static, stop: &'a AtomicBool) -> Self {
        let (tx, chunks) = mpsc::sync_channel(1);
        std::thread::spawn(move || loop {
            let mut bytes = vec![0; 65536];
            let result = input.read(&mut bytes).map(|n| {
                bytes.truncate(n);
                bytes
            });
            let done = !matches!(&result, Ok(v) if !v.is_empty());
            if tx.send(result).is_err() || done {
                break;
            }
        });
        Self {
            chunks,
            current: Default::default(),
            stop,
        }
    }
}

impl Read for SetupReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.stop.load(Ordering::Acquire) {
                return Err(std::io::Error::other("Setup cancelled."));
            }
            let n = self.current.read(buf)?;
            if n != 0 || buf.is_empty() {
                return Ok(n);
            }
            match self.chunks.recv_timeout(Duration::from_millis(100)) {
                Ok(Ok(bytes)) if bytes.is_empty() => return Ok(0),
                Ok(result) => self.current = std::io::Cursor::new(result?),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return Err(std::io::Error::other("Download interrupted.")),
            }
        }
    }
}

fn install_download(
    mut reader: impl Read,
    dst: &Path,
    expected_bytes: u64,
    expected_sha256: &str,
    mut progress: impl FnMut(u64),
    mut log: impl FnMut(&str),
) -> Result<()> {
    let tmp = temp_beside(dst);
    // Never truncate or clean up a pre-existing entry, even on a nonce collision.
    let out = File::create_new(&tmp)?;
    let res = (|| -> Result<String> {
        let mut out = out;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut total = 0u64;
        let mut last_pct = 0u64;
        let t0 = Instant::now();
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > expected_bytes {
                return Err(StageError::new(format!(
                    "download exceeded expected {expected_bytes} bytes; aborted"
                )));
            }
            out.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            let pct = (total * 100) / expected_bytes.max(1);
            if pct >= last_pct + 10 {
                last_pct = pct;
                progress(pct);
                log(&format!(
                    "  {:.1}/{:.1} MB ({pct}%)  {:.0}s",
                    total as f64 / 1e6,
                    expected_bytes as f64 / 1e6,
                    t0.elapsed().as_secs_f64()
                ));
            }
        }
        out.flush()?;
        if total != expected_bytes {
            return Err(StageError::new(format!(
                "download incomplete: got {total} of {expected_bytes} bytes"
            )));
        }
        Ok(hex::encode(hasher.finalize()))
    })();

    let digest = match res {
        Ok(d) => d,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if digest != expected_sha256 {
        let _ = fs::remove_file(&tmp);
        return Err(StageError::new(format!(
            "SHA-256 mismatch for {}: got {digest}, expected {expected_sha256}",
            dst.display()
        )));
    }
    if let Err(error) = fs::rename(&tmp, dst) {
        let _ = fs::remove_file(&tmp);
        return Err(error.into());
    }
    Ok(())
}

pub fn ensure_model<F: FnMut(&str)>(path: &Path, spec: &ModelSpec, log: F) -> Result<PathBuf> {
    ensure_model_with_progress(path, spec, log, |_| {})
}

pub fn ensure_model_with_progress(
    path: &Path, spec: &ModelSpec, log: impl FnMut(&str), progress: impl FnMut(u64),
) -> Result<PathBuf> {
    ensure_model_cancellable(path, spec, log, progress, None)
}

pub fn ensure_model_cancellable(
    path: &Path,
    spec: &ModelSpec,
    mut log: impl FnMut(&str),
    progress: impl FnMut(u64),
    stop: Option<&AtomicBool>,
) -> Result<PathBuf> {
    if path.is_file() {
        verify_model(path, spec)?;
        log(&format!(
            "{} model {} already present: {}",
            spec.name,
            spec.version,
            path.display()
        ));
        return Ok(path.to_path_buf());
    }
    let url = format!("{HF_BASE}/{}", spec.hf_file);
    if let Some(stop) = stop {
        let reader = download_reader(&url, path, spec.bytes, &mut log)?;
        install_download(
            SetupReader::new(reader, stop),
            path,
            spec.bytes,
            spec.sha256,
            progress,
            &mut log,
        )?;
    } else {
        download_verified(&url, path, spec.bytes, spec.sha256, progress, &mut log)?;
    }
    // Also fetch the CC BY-NC-SA 4.0 license file alongside model.onnx (best-effort)
    if let Some(parent) = path.parent() {
        let lic_url = format!("{HF_BASE}/{}", spec.license_file);
        if let Ok(resp) = http_agent(Duration::from_secs(120)).get(&lic_url).call() {
            let mut bytes = Vec::new();
            if resp.into_reader().take(1_000_000).read_to_end(&mut bytes).is_ok() {
                let _ = crate::paths::write_bytes_atomic(&parent.join("LICENSE.html"), &bytes);
            }
        }
    }
    log(&format!(
        "verified {} model {} (SHA-256 ok): {}",
        spec.name,
        spec.version,
        path.display()
    ));
    Ok(path.to_path_buf())
}

pub fn fetch_bge_model<F: FnMut(&str)>(log: F) -> Result<PathBuf> {
    ensure_model(&bge_model_path(), &SPEC_BGE, log)
}

pub fn fetch_denoise_model<F: FnMut(&str)>(log: F) -> Result<PathBuf> {
    ensure_model(&denoise_model_path(), &SPEC_DENOISE, log)
}

pub fn fetch_deconv_model<F: FnMut(&str)>(log: F) -> Result<PathBuf> {
    ensure_model(&deconv_model_path(), &SPEC_DECONV, log)
}

/// The input comes from `fetch_deconv_model`. Pin the derived bytes as well so a
/// corrupted or substituted cache entry cannot reach ONNX Runtime.
#[cfg(all(target_os = "macos", not(feature = "cuda")))]
pub(crate) fn cache_deconv_upsampling(upstream: &Path) -> Result<(PathBuf, bool)> {
    let dir = crate::paths::models_dir()
        .join("deconvolution-object-ai-models")
        .join(DECONV_VERSION);
    let path = dir.join(format!("upsampling-{DERIVED_SHA256}.onnx"));
    if sha256_file(&path).is_ok_and(|hash| hash == DERIVED_SHA256) {
        return Ok((path, false));
    }

    fs::create_dir_all(&dir)?;
    let tmp = temp_beside(&path);
    let result = (|| -> Result<()> {
        let input = fs::read(upstream)?;
        if hex::encode(Sha256::digest(&input)) != DECONV_SHA256 {
            return Err(StageError::new("the upstream deconvolution model changed while deriving its cache"));
        }
        let mut writer = std::io::BufWriter::new(File::create(&tmp)?);
        crate::deconv_model::rewrite(&input, &mut writer)?;
        writer.flush()?;
        drop(writer);

        if sha256_file(&tmp)? != DERIVED_SHA256 {
            return Err(StageError::new("derived deconvolution model SHA-256 mismatch"));
        }
        fs::rename(&tmp, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    Ok((path, true))
}

/// Ensure Siril's open SPCC JSON database (`osc_sensors.json`, `osc_filters.json`, `wb_refs.json`)
/// is available locally, downloading the tarball from GitLab if needed.
pub fn ensure_spcc_db<F: FnMut(&str)>(log: F) -> Result<PathBuf> {
    ensure_spcc_db_cancellable(log, None)
}

pub fn ensure_spcc_db_cancellable(
    mut log: impl FnMut(&str),
    stop: Option<&AtomicBool>,
) -> Result<PathBuf> {
    let dir = spcc_db_dir();
    if dir.join("osc_sensors").is_dir() && dir.join("wb_refs").is_dir() {
        return Ok(dir);
    }
    log(&format!(
        "downloading SPCC sensor/filter database from {SPCC_DB_TARBALL_URL}..."
    ));
    let resp = http_agent(Duration::from_secs(120))
        .get(SPCC_DB_TARBALL_URL)
        .call()
        .map_err(|e| StageError::new(format!("cannot download SPCC database: {e}")))?;
    let mut gz_bytes = Vec::new();
    let mut reader = resp.into_reader().take(50_000_000);
    if let Some(stop) = stop {
        SetupReader::new(reader, stop).read_to_end(&mut gz_bytes)?;
    } else {
        reader.read_to_end(&mut gz_bytes)?;
    }

    let parent = dir.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let tmp_dir = temp_beside(&dir);
    fs::create_dir(&tmp_dir)?;

    let mut json_entries: Vec<(String, String)> = Vec::new();
    let unpack_res = (|| -> Result<()> {
        let dec = GzDecoder::new(&gz_bytes[..]);
        let mut archive = Archive::new(dec);
        for entry in archive.entries()? {
            if stop.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                return Err(StageError::new("Setup cancelled."));
            }
            let mut entry = entry?;
            let path = entry.path()?.into_owned();
            // Strip leading `siril-spcc-database-main/` component
            let rel: PathBuf = path.components().skip(1).collect();
            if rel.as_os_str().is_empty() {
                continue;
            }
            // Only extract safe relative paths (no `..`)
            if rel
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::RootDir))
            {
                continue;
            }
            let out_path = tmp_dir.join(&rel);
            if entry.header().entry_type().is_dir() {
                fs::create_dir_all(&out_path)?;
            } else if entry.header().entry_type().is_file() {
                if let Some(p) = out_path.parent() {
                    fs::create_dir_all(p)?;
                }
                let mut buf = Vec::new();
                entry.read_to_end(&mut buf)?;
                if rel.extension().and_then(|e| e.to_str()) == Some("json") {
                    let rel_s = rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
                    json_entries.push((rel_s, hex::encode(Sha256::digest(&buf))));
                }
                fs::write(&out_path, &buf)?;
            }
        }
        Ok(())
    })();

    if let Err(e) = unpack_res {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(e);
    }
    let digest = spcc_entries_digest(&json_entries);
    if digest != SPCC_DB_DIGEST {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(StageError::new(format!(
            "the SPCC database download does not match the pinned revision {} (digest {digest}); nothing was installed",
            &SPCC_DB_COMMIT[..8]
        )));
    }
    fs::write(tmp_dir.join(".darkroom-pin"), format!("{SPCC_DB_COMMIT}\n"))?;
    if !tmp_dir.join("osc_sensors").is_dir() || !tmp_dir.join("wb_refs").is_dir() {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(StageError::new(
            "downloaded SPCC database archive did not contain osc_sensors/ and wb_refs/",
        ));
    }
    // Never remove a user-selected or partially populated database to install a download.
    if let Err(e) = fs::rename(&tmp_dir, &dir) {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(StageError::new(format!("cannot install SPCC database in {}: {e}", dir.display())));
    }
    log(&format!("SPCC database installed in {}", dir.display()));
    Ok(dir)
}

#[test]
fn interrupted_model_download_cleans_up_and_retries_offline() {
    let dir = std::env::temp_dir().join(format!("darkroom-model-{}", rand::random::<u64>()));
    fs::create_dir(&dir).unwrap();
    let dst = dir.join("model.onnx");
    let data = b"verified model";
    let hash = hex::encode(Sha256::digest(data));
    let install = |bytes: &[u8]| {
        install_download(bytes, &dst, data.len() as u64, &hash, |_| {}, |_| {})
    };
    assert!(install(&data[..5]).unwrap_err().to_string().contains("incomplete"));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::create_dir(&dst).unwrap();
    assert!(install(data).is_err());
    assert!(dst.is_dir());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_dir(&dst).unwrap();
    install(data).unwrap();
    assert_eq!(fs::read(&dst).unwrap(), data);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cancelling_stalled_second_model_preserves_other_jobs_and_can_retry() {
    use std::net::{TcpListener, TcpStream};

    let root = std::env::temp_dir().join(format!("darkroom-setup-{}", rand::random::<u64>()));
    let dir = root.join("denoise");
    fs::create_dir_all(&dir).unwrap();
    let first = root.join("bge/model.onnx");
    let second = dir.join("model.onnx");
    let data = [42; 16384];
    let hash = hex::encode(Sha256::digest(data));
    let install = |dst: &Path, reader: &mut dyn Read| {
        install_download(reader, dst, data.len() as u64, &hash, |_| {}, |_| {})
    };
    fs::create_dir(root.join("bge")).unwrap();
    install(&first, &mut &data[..]).unwrap();
    let previous = dir.join(format!(".model.onnx.{}.0123abcd.tmp", std::process::id()));
    let other = dir.join(".model.onnx.123.12345678.tmp");
    let library = root.join("library/project.json");
    let version = root.join("versions/edit.json");
    for path in [&previous, &other, &library, &version] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"keep").unwrap();
    }
    let directory = dir.join(".model.onnx.123.deadbeef.tmp");
    fs::create_dir(&directory).unwrap();
    #[cfg(unix)]
    let link = dir.join(".model.onnx.123.abcdef12.tmp");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&first, &link).unwrap();
    let existing = fs::read_dir(&dir).unwrap().count();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (mut server, _) = listener.accept().unwrap();
    // Leave the stream open with no further data until cleanup has completed.
    let stop = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|scope| {
        let cancel = &stop;
        let dst = &second;
        let hash = &hash;
        scope.spawn(move || {
            let reader = SetupReader::new(client, cancel);
            let result = install_download(
                reader, dst, data.len() as u64, hash,
                |pct| tx.send(Some(pct)).unwrap(),
                |_| {},
            );
            assert!(result.unwrap_err().to_string().contains("cancelled"));
            tx.send(None).unwrap();
        });
        for block in data[..8192].chunks(4096) {
            server.write_all(block).unwrap();
            assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().is_some());
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), existing + 1);
        stop.store(true, Ordering::Release);
        while rx.recv_timeout(Duration::from_secs(2)).unwrap().is_some() {}
        drop(server);
    });
    assert!(!second.exists());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), existing);
    let retry = AtomicBool::new(false);
    install(&second, &mut SetupReader::new(std::io::Cursor::new(data), &retry)).unwrap();
    assert!(directory.is_dir());
    #[cfg(unix)]
    assert_eq!(fs::read_link(link).unwrap(), first);
    for path in [&first, &second] {
        assert_eq!(fs::read(path).unwrap(), data);
    }
    for path in [&previous, &other, &library, &version] {
        assert_eq!(fs::read(path).unwrap(), b"keep");
    }
    fs::remove_dir_all(root).unwrap();
}
