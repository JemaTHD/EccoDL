//! Outils externes : yt-dlp (téléchargé au premier lancement puis tenu à jour),
//! ffmpeg et deno (livrés avec l'installeur).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use anyhow::{bail, Context, Result};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

#[cfg(windows)]
const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
#[cfg(not(windows))]
const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux";

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

#[derive(Clone, Debug)]
pub struct Tools {
    pub ytdlp: PathBuf,
    pub ffmpeg: Option<PathBuf>,
    pub deno: Option<PathBuf>,
}

pub fn bin_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .app_local_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("ecco-dl"))
        .join("bin")
}

fn bundled(app: &AppHandle, name: &str, env: &str) -> Option<PathBuf> {
    if let Ok(p) = std::env::var(env) {
        return Some(PathBuf::from(p));
    }
    let p = app.path().resource_dir().ok()?.join("bin").join(exe(name));
    p.is_file().then_some(p)
}

/// Outil déjà déballé dans le dossier de l'appli, sinon livré à côté de l'exe.
fn tool(app: &AppHandle, name: &str, env: &str) -> Option<PathBuf> {
    let p = bin_dir(app).join(exe(name));
    if p.is_file() && std::env::var(env).is_err() {
        return Some(p);
    }
    bundled(app, name, env)
}

pub fn locate(app: &AppHandle) -> Tools {
    let ytdlp = std::env::var("ECCO_DL_YTDLP")
        .map(PathBuf::from)
        .unwrap_or_else(|_| bin_dir(app).join(exe("yt-dlp")));
    Tools {
        ytdlp,
        ffmpeg: tool(app, "ffmpeg", "ECCO_DL_FFMPEG"),
        deno: tool(app, "deno", "ECCO_DL_DENO"),
    }
}

/// Dossier « moteur » posé à côté de l'exe (version portable).
fn moteur_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("moteur"))
}

/// Les morceaux compressés d'un outil : « ffmpeg.exe.xz.001 », « .002 »…
fn parts(dir: &Path, name: &str) -> Vec<PathBuf> {
    let prefix = format!("{}.xz", exe(name));
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&prefix)))
        .collect();
    v.sort();
    v
}

/// Recolle et décompresse un outil livré en morceaux .xz.
pub fn unpack_parts(dir: &Path, name: &str, dest: &Path) -> Result<bool> {
    let files = parts(dir, name);
    if files.is_empty() {
        return Ok(false);
    }
    let mut reader: Box<dyn Read> = Box::new(std::io::empty());
    for f in files {
        reader = Box::new(reader.chain(std::fs::File::open(f)?));
    }
    let tmp = dest.with_extension("tmp");
    {
        let mut out = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        let mut input = std::io::BufReader::with_capacity(1 << 20, reader);
        lzma_rs::xz_decompress(&mut input, &mut out).map_err(|e| anyhow::anyhow!("@corrupt|{name} ({e:?})"))?;
        out.flush()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&tmp, dest)?;
    Ok(true)
}

/// Prépare ffmpeg et deno à partir du dossier « moteur » si besoin.
pub fn unpack_bundled(app: &AppHandle) -> Result<()> {
    let Some(dir) = moteur_dir() else { return Ok(()) };
    let bin = bin_dir(app);
    std::fs::create_dir_all(&bin)?;
    for (name, label) in [("ffmpeg", "@stepFfmpeg"), ("deno", "@stepDeno")] {
        let dest = bin.join(exe(name));
        if dest.is_file() || bundled(app, name, "_").is_some() {
            continue;
        }
        let _ = app.emit("engine://step", label);
        if !unpack_parts(&dir, name, &dest)? {
            bail!("@noMoteur|{name}");
        }
    }
    Ok(())
}

impl Tools {
    pub fn complete(&self) -> bool {
        self.ffmpeg.is_some() && self.deno.is_some()
    }
}

/// Commande sans fenêtre de console, sortie en UTF-8.
pub fn command(program: &Path) -> Command {
    let mut c = Command::new(program);
    c.env("PYTHONIOENCODING", "utf-8").env("PYTHONUTF8", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

impl Tools {
    /// Commande yt-dlp avec ffmpeg et deno déjà branchés.
    pub fn ytdlp(&self) -> Command {
        let mut c = command(&self.ytdlp);
        c.arg("--no-colors").arg("--ignore-config").arg("--no-cache-dir");
        if let Some(f) = &self.ffmpeg {
            c.arg("--ffmpeg-location").arg(f);
        }
        if let Some(d) = &self.deno {
            c.arg("--js-runtimes").arg(format!("deno:{}", d.display()));
        }
        c
    }

    pub fn version(&self) -> Option<String> {
        if !self.ytdlp.is_file() {
            return None;
        }
        let out = command(&self.ytdlp).arg("--version").output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
    }
}

#[derive(Serialize, Clone)]
pub struct EngineProgress {
    pub received: u64,
    pub total: u64,
}

/// Télécharge yt-dlp depuis sa page officielle.
pub fn install(app: &AppHandle, tools: &Tools) -> Result<()> {
    unpack_bundled(app)?;
    if tools.version().is_some() {
        return Ok(());
    }
    let _ = app.emit("engine://step", "@stepYtdlp");
    let dir = tools.ytdlp.parent().context("dossier")?;
    std::fs::create_dir_all(dir)?;
    let resp = ureq::get(YTDLP_URL)
        .timeout(Duration::from_secs(600))
        .call()
        .context("@github")?;
    let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let part = tools.ytdlp.with_extension("part");
    let mut out = std::fs::File::create(&part)?;
    let mut reader = resp.into_reader();
    let mut buf = vec![0u8; 64 * 1024];
    let mut received = 0u64;
    let mut last = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        received += n as u64;
        if received - last > 256 * 1024 {
            last = received;
            let _ = app.emit("engine://progress", EngineProgress { received, total });
        }
    }
    out.flush()?;
    drop(out);
    if received < 1_000_000 {
        let _ = std::fs::remove_file(&part);
        bail!("@incomplete");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&part, &tools.ytdlp)?;
    let _ = app.emit("engine://progress", EngineProgress { received, total: received });
    Ok(())
}

/// Met yt-dlp à jour (au plus une fois toutes les 12 h) : YouTube change souvent.
pub fn update_if_due(tools: &Tools) -> bool {
    let marker = tools.ytdlp.with_file_name("last-update.txt");
    let fresh = std::fs::metadata(&marker)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .map(|d| d < Duration::from_secs(12 * 3600))
        .unwrap_or(false);
    if fresh || !tools.ytdlp.is_file() {
        return false;
    }
    let ok = command(&tools.ytdlp)
        .arg("-U")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if ok {
        let _ = std::fs::write(&marker, b"ok");
    }
    ok
}

#[cfg(test)]
mod tests {
    #[test]
    fn unpack_split_xz() {
        let root = std::env::temp_dir().join("ecco-dl-xz");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut xz = Vec::new();
        lzma_rs::xz_compress(&mut &data[..], &mut xz).unwrap();
        let half = xz.len() / 2;
        let name = super::exe("outil");
        std::fs::write(root.join(format!("{name}.xz.001")), &xz[..half]).unwrap();
        std::fs::write(root.join(format!("{name}.xz.002")), &xz[half..]).unwrap();
        let dest = root.join("out.bin");
        assert!(super::unpack_parts(&root, "outil", &dest).unwrap());
        assert_eq!(std::fs::read(&dest).unwrap(), data);
    }
}

#[cfg(test)]
mod real {
    #[test]
    #[ignore]
    fn unpack_real() {
        let dir = std::path::PathBuf::from(std::env::var("MOTEUR").unwrap());
        for n in ["ffmpeg", "deno"] {
            let t = std::time::Instant::now();
            let dest = std::env::temp_dir().join(format!("{n}.out"));
            let prefix = format!("{n}.exe.xz");
            let mut v: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with(&prefix)).collect();
            v.sort();
            let mut r: Box<dyn std::io::Read> = Box::new(std::io::empty());
            for f in v { r = Box::new(std::io::Read::chain(r, std::fs::File::open(f).unwrap())); }
            let mut out = std::io::BufWriter::new(std::fs::File::create(&dest).unwrap());
            lzma_rs::xz_decompress(&mut std::io::BufReader::with_capacity(1 << 20, r), &mut out).unwrap();
            println!("{n}: {:?}", t.elapsed());
        }
    }
}
