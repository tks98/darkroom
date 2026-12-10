//! `darkroom get-starnet`: download StarNet2 from starnetastro.com, verify SHA-256,
//! display LICENSE.txt in full and require explicit acceptance, safely unpack, and
//! mark as quarantined on macOS (never removing quarantine flags).

use std::fs::{self, File};
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;
use std::time::{Duration, Instant};

use chrono::Utc;
use regex::Regex;
use sha2::{Digest, Sha256};
use zip::ZipArchive;

use crate::archive;
use crate::error::{Result, StageError};
use crate::models::sha256_file;
use crate::paths::{expand_str, resolve_path};
use crate::starnet::{
    installed, installs_root, read_accepted, version_tuple, ACCEPTED_FILE,
    STARNET2_EXE,
};
#[cfg(target_os = "macos")]
use crate::starnet::QUARANTINE_ATTR;

pub const CLI_PAGE: &str = "https://starnetastro.com/cli-tools/starnet/";
pub const DOWNLOAD_HOST: &str = "download.starnetastro.com";
pub const DOWNLOAD_BASE: &str = "https://download.starnetastro.com/";
const MAX_UNPINNED: u64 = 1u64 << 30;
const LICENSE_LIMIT: usize = 1_000_000;

#[derive(Debug, Clone)]
pub struct Package {
    pub platform: String,
    pub version: String,
    pub build: String,
    pub backend: String,
    pub sha256: Option<String>,
    pub size: Option<u64>,
    pub published_sha256: Option<String>,
}

impl Package {
    pub fn filename(&self) -> String {
        format!(
            "starnet2_{}_{}-{}_{}_cli.zip",
            self.platform, self.version, self.build, self.backend
        )
    }

    pub fn stem(&self) -> String {
        let f = self.filename();
        f.strip_suffix(".zip").unwrap_or(&f).to_string()
    }

    pub fn url(&self) -> String {
        format!("{DOWNLOAD_BASE}{}", self.filename())
    }

    pub fn describe(&self) -> String {
        let pname = match self.platform.as_str() {
            "macos-arm64" => "macOS on Apple Silicon",
            "macos-x64" => "macOS on Intel",
            "linux" => "Linux x86_64",
            "win" => "Windows",
            other => other,
        };
        format!(
            "StarNet2 {} (build {}), command-line version for {pname} ({})",
            self.version,
            self.build,
            self.backend.replace('_', ", ")
        )
    }
}

fn pinned_for(plat: &str) -> Option<Package> {
    match plat {
        "macos-arm64" => Some(Package {
            platform: "macos-arm64".into(),
            version: "2.6.2".into(),
            build: "0242".into(),
            backend: "COREML_arm64".into(),
            sha256: Some("dfeb471e983a9de1233b439a8c56d3e373ed26e37c85aababe737187d164d20f".into()),
            size: Some(127_977_753),
            published_sha256: None,
        }),
        "macos-x64" => Some(Package {
            platform: "macos-x64".into(),
            version: "2.6.2".into(),
            build: "0242".into(),
            backend: "ORT_x64".into(),
            sha256: Some("e0af667ae9d1a0e6d869d5fdef1738aa2c9077dc62bcbada706a88d9cc6a524a".into()),
            size: Some(151_943_354),
            published_sha256: None,
        }),
        "linux" => Some(Package {
            platform: "linux".into(),
            version: "2.6.2".into(),
            build: "0242".into(),
            backend: "ORT_x64".into(),
            sha256: Some("066a7683f0321ae8400d3bc1023a48747ac228e1d14e76b5d39c4e48cbce4920".into()),
            size: Some(151_481_786),
            published_sha256: None,
        }),
        _ => None,
    }
}

fn platform_key() -> Result<String> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    match (os, arch) {
        ("macos", "aarch64") => Ok("macos-arm64".into()),
        ("macos", "x86_64") => Ok("macos-x64".into()),
        ("linux", "x86_64") => Ok("linux".into()),
        ("windows", "x86_64") => Ok("win".into()),
        _ => Err(StageError::new(format!(
            "no StarNet2 command-line build is known for {os} {arch}; download StarNet from starnetastro.com and pass --starnet-dir"
        ))),
    }
}

fn backend_prefix(plat: &str) -> &'static str {
    match plat {
        "macos-arm64" => "COREML",
        "macos-x64" | "linux" | "win" => "ORT",
        _ => "?",
    }
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(60))
        .user_agent("darkroom")
        .build()
}

fn parse_page(html: &str, plat: &str) -> Option<Package> {
    let link_re = Regex::new(
        r#"href\s*=\s*["'](https://download\.starnetastro\.com/starnet2_(?P<platform>[a-z0-9-]+?)_(?P<version>\d+(?:\.\d+)+)-(?P<build>\d+)_(?P<backend>[A-Za-z0-9_]+?)_cli\.zip)["']"#,
    )
    .ok()?;
    let hash_re = Regex::new(r"<code>\s*([0-9a-fA-F]{64})\s*</code>").ok()?;
    let file_re = Regex::new(
        r"starnet2_[a-z0-9-]+?_\d+(?:\.\d+)+-\d+_[A-Za-z0-9_]+?_cli\.zip",
    )
    .ok()?;

    let mut published: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let hashes: Vec<_> = hash_re.captures_iter(html).collect();
    for (idx, cap) in hashes.iter().enumerate() {
        let m0 = cap.get(0).unwrap();
        let end = if idx + 1 < hashes.len() {
            hashes[idx + 1].get(0).unwrap().start()
        } else {
            html.len()
        };
        let window = &html[m0.end()..end.min(m0.end() + 4000)];
        if let Some(fm) = file_re.find(window) {
            published
                .entry(fm.as_str().to_string())
                .or_insert_with(|| cap[1].to_ascii_lowercase());
        }
    }

    let pref = backend_prefix(plat);
    let mut best: Option<((Vec<i64>, Vec<i64>), Package)> = None;
    for cap in link_re.captures_iter(html) {
        if &cap["platform"] != plat || !cap["backend"].starts_with(pref) {
            continue;
        }
        let mut pkg = Package {
            platform: plat.to_string(),
            version: cap["version"].to_string(),
            build: cap["build"].to_string(),
            backend: cap["backend"].to_string(),
            sha256: None,
            size: None,
            published_sha256: None,
        };
        if let Some(pin) = pinned_for(plat) {
            if pin.filename() == pkg.filename() {
                pkg.sha256 = pin.sha256;
                pkg.size = pin.size;
            }
        }
        pkg.published_sha256 = published.get(&pkg.filename()).cloned();
        let key = (version_tuple(Some(&pkg.version)), version_tuple(Some(&pkg.build)));
        if best.as_ref().map(|(k, _)| key > *k).unwrap_or(true) {
            best = Some((key, pkg));
        }
    }
    best.map(|(_, p)| p)
}

fn resolve_pkg(plat: &str) -> Result<(Package, Option<String>)> {
    let pinned = pinned_for(plat);
    let agent = http_agent();
    match agent.get(CLI_PAGE).call() {
        Ok(resp) => {
            let mut html = String::new();
            let _ = resp.into_reader().take(4_000_000).read_to_string(&mut html);
            if let Some(pkg) = parse_page(&html, plat) {
                return Ok((pkg, None));
            }
            if let Some(p) = pinned {
                let note = format!(
                    "found no {plat} download link on {CLI_PAGE}; using the pinned {} link",
                    p.version
                );
                return Ok((p, Some(note)));
            }
            Err(StageError::new(format!(
                "{CLI_PAGE} has no StarNet2 command-line link for {plat}"
            )))
        }
        Err(e) => {
            if let Some(p) = pinned {
                let note = format!(
                    "could not read {CLI_PAGE} ({e}); using the pinned {} link",
                    p.version
                );
                return Ok((p, Some(note)));
            }
            Err(StageError::new(format!(
                "could not read {CLI_PAGE} ({e}) and no build is pinned for {plat}"
            )))
        }
    }
}

fn download_zip(pkg: &Package, dest: &Path) -> Result<String> {
    let url = pkg.url();
    let agent = http_agent();
    let resp = agent
        .get(&url)
        .call()
        .map_err(|e| StageError::new(format!("download of {url} failed: {e}")))?;
    if !resp.get_url().starts_with(DOWNLOAD_BASE) {
        return Err(StageError::new(format!(
            "refusing redirect outside {DOWNLOAD_BASE}: {}",
            resp.get_url()
        )));
    }
    let expected = resp
        .header("Content-Length")
        .and_then(|v| v.trim().parse::<u64>().ok());
    if let (Some(pin_sz), Some(exp)) = (pkg.size, expected) {
        if exp != pin_sz {
            return Err(StageError::new(format!(
                "server says {} is {exp} bytes; pinned size is {pin_sz}; aborting",
                pkg.filename()
            )));
        }
    }
    let cap = pkg.size.or(expected).unwrap_or(MAX_UNPINNED).min(MAX_UNPINNED);
    let size = expected.or(pkg.size);
    println!(
        "downloading {url}{}",
        size.map(|s| format!(" ({:.0} MB)", s as f64 / 1e6)).unwrap_or_default()
    );

    let mut reader = resp.into_reader();
    let mut out = File::create(dest)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    let mut last = 0u64;
    let t0 = Instant::now();
    loop {
        let k = reader.read(&mut buf)?;
        if k == 0 {
            break;
        }
        n += k as u64;
        if n > cap {
            return Err(StageError::new(format!(
                "{} exceeded {cap} bytes; stopped",
                pkg.filename()
            )));
        }
        out.write_all(&buf[..k])?;
        hasher.update(&buf[..k]);
        if let Some(sz) = size {
            if n - last >= sz / 10 {
                last = n;
                println!(
                    "  {:.0}/{:.0} MB  {:.0}s",
                    n as f64 / 1e6,
                    sz as f64 / 1e6,
                    t0.elapsed().as_secs_f64()
                );
            }
        }
    }
    out.flush()?;
    if let Some(pin_sz) = pkg.size {
        if n != pin_sz {
            return Err(StageError::new(format!(
                "download is {n} bytes; pinned size is {pin_sz}"
            )));
        }
    }
    let digest = hex::encode(hasher.finalize());
    if let Some(ref pin_h) = pkg.sha256 {
        if &digest != pin_h {
            return Err(StageError::new(format!(
                "SHA-256 mismatch for {}: got {digest}, expected {pin_h}",
                pkg.filename()
            )));
        }
    }
    if let Some(ref pub_h) = pkg.published_sha256 {
        if &digest != pub_h {
            return Err(StageError::new(format!(
                "SHA-256 mismatch for {}: got {digest}, published {pub_h}",
                pkg.filename()
            )));
        }
    }
    Ok(digest)
}

fn find_prefix_and_license(zip_path: &Path) -> Result<(String, String, Vec<u8>)> {
    let f = File::open(zip_path)?;
    let mut z = ZipArchive::new(f)
        .map_err(|e| StageError::new(format!("{} is not a readable zip: {e}", zip_path.display())))?;
    let mut names = Vec::new();
    for i in 0..z.len() {
        let entry = z
            .by_index(i)
            .map_err(|e| StageError::new(format!("corrupt zip entry: {e}")))?;
        if !entry.name().starts_with("__MACOSX/") {
            names.push(entry.name().to_string());
        }
    }
    let tops: std::collections::BTreeSet<String> = names
        .iter()
        .filter_map(|n| archive::split_parts(n).first().map(|s| s.to_string()))
        .collect();
    let prefix = if tops.len() == 1 && names.iter().any(|n| archive::split_parts(n).len() > 1) {
        format!("{}/", tops.into_iter().next().unwrap())
    } else {
        String::new()
    };

    let exe_member = format!("{prefix}{STARNET2_EXE}");
    if !names.iter().any(|n| n == &exe_member) {
        return Err(StageError::new(format!(
            "{} has no {STARNET2_EXE} executable; is it a StarNet2 CLI package?",
            zip_path.display()
        )));
    }
    let lic_candidates = ["LICENSE.txt", "LICENSE", "License.txt", "license.txt"];
    let mut lic_name = None;
    for cand in lic_candidates {
        let full = format!("{prefix}{cand}");
        if names.iter().any(|n| n == &full) {
            lic_name = Some(cand.to_string());
            break;
        }
    }
    let lic_name = lic_name.ok_or_else(|| {
        StageError::new("the package has no LICENSE.txt, so its terms cannot be shown; nothing was installed")
    })?;
    drop(z);
    let lic_bytes = archive::read_member(zip_path, &format!("{prefix}{lic_name}"), LICENSE_LIMIT)?;
    Ok((prefix, lic_name, lic_bytes))
}

fn prompt_line(prompt: &str) -> Option<String> {
    print!("{prompt}");
    let _ = io::stdout().flush();
    let mut s = String::new();
    if io::stdin().read_line(&mut s).ok()? == 0 {
        return None;
    }
    Some(s.trim().to_string())
}

pub struct GetStarnetArgs {
    pub accept_license: bool,
    pub allow_unpinned: bool,
    pub zip: Option<PathBuf>,
    pub force: bool,
    pub list: bool,
    pub dry_run: bool,
}

pub fn run_get_starnet(a: &GetStarnetArgs) -> Result<()> {
    let root = installs_root();
    if a.list {
        let found = installed(Some(&root));
        if found.is_empty() {
            println!("no StarNet2 installed by darkroom in {}", root.display());
            return Ok(());
        }
        for (k, b) in found.iter().enumerate() {
            let acc = read_accepted(&b.dir);
            let plat = acc.as_ref().and_then(|v| v.get("platform")).and_then(|v| v.as_str()).unwrap_or("?");
            let be = acc.as_ref().and_then(|v| v.get("backend")).and_then(|v| v.as_str()).unwrap_or("");
            let at = acc.as_ref().and_then(|v| v.get("accepted_at")).and_then(|v| v.as_str()).unwrap_or("?");
            println!(
                "{}  {plat} {be}  licence accepted {at}  {}{}",
                b.label(),
                b.dir.display(),
                if k == 0 { "  [default]" } else { "" }
            );
        }
        return Ok(());
    }

    let plat = platform_key()?;
    let (pkg, note, zip_arg) = if let Some(ref zp) = a.zip {
        let p = resolve_path(&expand_str(&zp.to_string_lossy()));
        if !p.is_file() {
            return Err(StageError::new(format!("zip not found: {}", p.display())));
        }
        let fname = p.file_name().unwrap_or_default().to_string_lossy();
        let re = Regex::new(
            r"^starnet2_(?P<platform>[a-z0-9-]+?)_(?P<version>\d+(?:\.\d+)+)-(?P<build>\d+)_(?P<backend>[A-Za-z0-9_]+?)_cli\.zip$",
        )
        .unwrap();
        let caps = re.captures(&fname).ok_or_else(|| {
            StageError::new(format!(
                "{fname} is not named like an official StarNet2 CLI zip"
            ))
        })?;
        let mut pkg = Package {
            platform: caps["platform"].to_string(),
            version: caps["version"].to_string(),
            build: caps["build"].to_string(),
            backend: caps["backend"].to_string(),
            sha256: None,
            size: None,
            published_sha256: None,
        };
        if let Some(pin) = pinned_for(&pkg.platform) {
            if pin.filename() == pkg.filename() {
                pkg.sha256 = pin.sha256;
                pkg.size = pin.size;
            }
        }
        if pkg.platform != plat {
            return Err(StageError::new(format!(
                "{fname} is for {}, but this machine needs {plat}",
                pkg.platform
            )));
        }
        (pkg, None, Some(p))
    } else {
        let (pkg, note) = resolve_pkg(&plat)?;
        (pkg, note, None)
    };

    if let Some(n) = note {
        println!("note: {n}");
    }
    let dest = root.join(pkg.stem());
    if a.dry_run {
        println!("platform:   {plat}");
        println!("package:    {}", pkg.describe());
        println!(
            "source:     {}",
            zip_arg
                .as_ref()
                .map(|p| format!("{} (local zip)", p.display()))
                .unwrap_or_else(|| pkg.url())
        );
        println!("install to: {}", dest.display());
        println!("dry run: nothing was downloaded or installed");
        return Ok(());
    }
    if dest.exists() && !a.force {
        println!(
            "{} is already installed in {}; pass --force to reinstall",
            pkg.describe(),
            dest.display()
        );
        return Ok(());
    }

    fs::create_dir_all(&root)?;
    let tmp = root.join(format!(".incoming-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp)?;

    let res = (|| -> Result<()> {
        let (zip_path, digest, size, source) = if let Some(ref zp) = zip_arg {
            let sz = fs::metadata(zp)?.len();
            let d = sha256_file(zp)?;
            if let Some(ref pin_h) = pkg.sha256 {
                if &d != pin_h {
                    return Err(StageError::new(format!(
                        "SHA-256 mismatch for {}: got {d}, expected {pin_h}",
                        zp.display()
                    )));
                }
            }
            (zp.clone(), d, sz, format!("local zip {}", zp.display()))
        } else {
            let zp = tmp.join(pkg.filename());
            let d = download_zip(&pkg, &zp)?;
            let sz = fs::metadata(&zp)?.len();
            (zp, d, sz, pkg.url())
        };

        let interactive = io::stdin().is_terminal();
        if pkg.sha256.is_some() {
            println!("sha256 {digest} (matches the pinned hash)");
        } else {
            println!("WARNING: darkroom has no pinned SHA-256 for this StarNet2 build.");
            println!("  file:    {}", pkg.filename());
            println!("  size:    {size} bytes");
            println!("  SHA-256: {digest}");
            if a.allow_unpinned {
                println!("Continuing with --allow-unpinned.");
            } else if !interactive {
                return Err(StageError::new(
                    "not installed: unpinned build requires interactive confirmation or --allow-unpinned",
                ));
            } else {
                let ans = prompt_line("Type \"yes\" to continue with this unverified file: ");
                if !ans.map(|s| s.eq_ignore_ascii_case("yes")).unwrap_or(false) {
                    return Err(StageError::new("not installed: unpinned build was not confirmed"));
                }
            }
        }

        let (prefix, lic_name, lic_bytes) = find_prefix_and_license(&zip_path)?;
        let lic_text = String::from_utf8_lossy(&lic_bytes);
        let bar = "=".repeat(78);
        println!("{bar}\n{}\nLicence terms ({source}):\n{bar}\n{}\n{bar}", pkg.describe(), lic_text.trim_end());
        println!("StarNet2 is not part of darkroom. It is used under the licence above.");
        let accepted_with = if a.accept_license {
            println!("Licence accepted with --accept-license.");
            "--accept-license"
        } else if !interactive {
            return Err(StageError::new(
                "licence not accepted: not an interactive terminal (run in a terminal or pass --accept-license)",
            ));
        } else {
            let ans = prompt_line("To accept these terms and install StarNet2, type \"accept\": ");
            if ans.as_deref() != Some("accept") {
                return Err(StageError::new("licence not accepted: nothing was installed"));
            }
            "prompt"
        };

        let unpacked = tmp.join("unpacked");
        archive::extract(&zip_path, &unpacked)?;
        let pkg_root = if prefix.is_empty() {
            unpacked
        } else {
            unpacked.join(prefix.trim_end_matches('/'))
        };

        #[cfg(target_os = "macos")]
        {
            // Mark downloaded package as quarantined, as a browser would (never clears quarantine!)
            let stamp = format!("0081;{:08x};darkroom;", Utc::now().timestamp());
            let st = Command::new("xattr")
                .args(["-w", "-r", "-s", QUARANTINE_ATTR, &stamp])
                .arg(&pkg_root)
                .status()
                .map_err(|e| StageError::new(format!("could not run xattr to mark StarNet as downloaded: {e}")))?;
            if !st.success() {
                return Err(StageError::new(format!(
                    "xattr could not mark the StarNet download as quarantined (exit {}); nothing was installed",
                    st.code().unwrap_or(-1)
                )));
            }
            // Read it back: an unmarked install would skip Gatekeeper's check entirely
            let exe = ["starnet2", "starnet++"]
                .iter()
                .map(|n| pkg_root.join(n))
                .find(|p| p.is_file())
                .unwrap_or_else(|| pkg_root.clone());
            let back = Command::new("xattr").args(["-p", QUARANTINE_ATTR]).arg(&exe).output();
            if !matches!(&back, Ok(o) if o.status.success()) {
                return Err(StageError::new(format!(
                    "the quarantine mark did not stick on {}; nothing was installed",
                    exe.display()
                )));
            }
        }

        let record = serde_json::json!({
            "product": "StarNet2",
            "version": pkg.version,
            "build": pkg.build,
            "platform": pkg.platform,
            "backend": pkg.backend,
            "license_file": lic_name,
            "accepted_at": Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            "accepted_with": accepted_with,
            "url": pkg.url(),
            "zip_sha256": digest,
            "zip_size": size,
            "installed_by": format!("darkroom {}", env!("CARGO_PKG_VERSION")),
            "quarantine": cfg!(target_os = "macos"),
        });
        fs::write(
            pkg_root.join(ACCEPTED_FILE),
            serde_json::to_string_pretty(&record).unwrap() + "\n",
        )?;

        if dest.exists() {
            let _ = fs::remove_dir_all(&dest);
        }
        fs::rename(&pkg_root, &dest)?;
        println!("installed {} in {}", pkg.describe(), dest.display());
        Ok(())
    })();

    let _ = fs::remove_dir_all(&tmp);
    res
}
