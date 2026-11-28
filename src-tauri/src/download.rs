//! Analyse d'un lien YouTube et téléchargement des morceaux (3 en parallèle).

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};

use crate::meta::{self, AlbumInfo};
use crate::tools::Tools;

const WORKERS: usize = 3;
const ARCHIVE: &str = ".ecco-dl.txt";

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub duration: Option<f64>,
    pub available: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Analysis {
    pub is_playlist: bool,
    pub title: String,
    pub channel: String,
    pub entries: Vec<Entry>,
}

fn last_error(stderr: &str) -> String {
    let line = stderr
        .lines()
        .rev()
        .find(|l| l.starts_with("ERROR:"))
        .or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty()))
        .unwrap_or("@unknownError")
        .trim();
    friendly(line)
}

/// Traduit les erreurs courantes de yt-dlp.
pub fn friendly(line: &str) -> String {
    let l = line.to_lowercase();
    let msg = if l.contains("private video") {
        "@private"
    } else if l.contains("confirm your age") || l.contains("age-restricted") || l.contains("inappropriate") {
        "@age"
    } else if l.contains("not a bot") || l.contains("http error 429") {
        "@bot"
    } else if l.contains("not available in your country") || l.contains("blocked it in your country") {
        "@country"
    } else if l.contains("video unavailable") || l.contains("has been removed") || l.contains("is not available") {
        "@unavailable"
    } else if l.contains("members-only") || l.contains("join this channel") {
        "@members"
    } else if l.contains("premiere") || l.contains("live event") {
        "@premiere"
    } else if l.contains("unable to download api page") || l.contains("getaddrinfo") || l.contains("timed out") || l.contains("connection") {
        "@network"
    } else if l.contains("unsupported url") || l.contains("is not a valid url") {
        "@badUrl"
    } else if l.contains("playlist does not exist") || l.contains("the playlist does not exist") {
        "@noPlaylist"
    } else {
        ""
    };
    if !msg.is_empty() {
        return msg.to_string();
    }
    // « ERROR: [youtube] abc: message » → « message »
    let s = line.trim_start_matches("ERROR:").trim();
    let s = if s.starts_with('[') {
        s.splitn(2, ": ").nth(1).unwrap_or(s)
    } else {
        s
    };
    s.chars().take(200).collect()
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
}

fn entry_of(v: &Value) -> Option<Entry> {
    let id = str_of(v, "id");
    if id.is_empty() {
        return None;
    }
    let title = str_of(v, "title");
    let channel = {
        let c = str_of(v, "channel");
        if c.is_empty() { str_of(v, "uploader") } else { c }
    };
    let unavailable = title.is_empty()
        || matches!(title.as_str(), "[Private video]" | "[Deleted video]" | "[Unavailable video]")
        || v.get("availability").and_then(|a| a.as_str()) == Some("needs_auth");
    Some(Entry {
        id,
        title: if title.is_empty() { "@unavailable".into() } else { title },
        channel,
        duration: v.get("duration").and_then(|d| d.as_f64()),
        available: !unavailable,
    })
}

pub fn parse_analysis(v: &Value) -> Result<Analysis> {
    if v.get("_type").and_then(|t| t.as_str()) == Some("playlist") {
        let entries: Vec<Entry> = v
            .get("entries")
            .and_then(|e| e.as_array())
            .map(|a| a.iter().filter_map(entry_of).collect())
            .unwrap_or_default();
        if entries.is_empty() {
            bail!("@emptyPlaylist");
        }
        let mut title = str_of(v, "title");
        if title.is_empty() {
            title = "Playlist".into();
        }
        let channel = {
            let c = str_of(v, "channel");
            if c.is_empty() { str_of(v, "uploader") } else { c }
        };
        Ok(Analysis { is_playlist: true, title, channel, entries })
    } else {
        let e = entry_of(v).ok_or_else(|| anyhow!("@videoNotFound"))?;
        Ok(Analysis { is_playlist: false, title: e.title.clone(), channel: e.channel.clone(), entries: vec![e] })
    }
}

pub fn analyze(tools: &Tools, url: &str) -> Result<Analysis> {
    let out = tools
        .ytdlp()
        .args(["--flat-playlist", "-J", "--no-warnings", "--ignore-errors", "--"])
        .arg(url)
        .stdin(Stdio::null())
        .output()
        .context("@cantRun")?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let v: Value = match serde_json::from_str(stdout.trim()) {
        Ok(v) => v,
        Err(_) => bail!("{}", last_error(&String::from_utf8_lossy(&out.stderr))),
    };
    parse_analysis(&v)
}

// ---------------------------------------------------------------- téléchargement

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct JobTrack {
    pub id: String,
    pub index: u32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub tracks: Vec<JobTrack>,
    /// "mp3" ou "m4a"
    pub format: String,
    pub dest: String,
    pub subfolder: bool,
    pub is_playlist: bool,
    pub playlist_title: String,
    /// Nombre total de morceaux dans la playlist (pour « 3 sur 40 »).
    pub total: u32,
    /// true : album = nom de la playlist pour tous les morceaux.
    pub force_playlist_album: bool,
    /// Chaînes des morceaux, pour deviner l'artiste d'album.
    pub channels: Vec<String>,
    /// Langue de l'interface (fr par défaut).
    #[serde(default = "default_lang")]
    pub lang: String,
}

fn default_lang() -> String {
    "fr".into()
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TrackEvent {
    pub id: String,
    /// queued | downloading | converting | done | skipped | error | cancelled
    pub state: String,
    pub percent: f32,
    pub message: Option<String>,
    pub file: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Finished {
    pub done: u32,
    pub skipped: u32,
    pub failed: u32,
    pub cancelled: bool,
    pub folder: String,
}

#[derive(Default)]
pub struct DlState {
    pub running: AtomicBool,
    pub cancel: AtomicBool,
    pids: Mutex<HashMap<String, u32>>,
}

impl DlState {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        let pids: Vec<u32> = self.pids.lock().unwrap().values().copied().collect();
        for pid in pids {
            kill_tree(pid);
        }
    }
}

fn kill_tree(pid: u32) {
    #[cfg(windows)]
    let _ = crate::tools::command(Path::new("taskkill"))
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .output();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).output();
}

fn emit(app: &AppHandle, id: &str, state: &str, percent: f32, message: Option<String>, file: Option<String>) {
    let _ = app.emit(
        "dl://track",
        TrackEvent { id: id.to_string(), state: state.to_string(), percent, message, file },
    );
}

pub fn album_artist_of(channels: &[String], lang: &str) -> String {
    let set: HashSet<String> = channels
        .iter()
        .map(|c| meta::clean_channel(c))
        .filter(|c| !c.is_empty())
        .collect();
    if set.len() == 1 {
        set.into_iter().next().unwrap()
    } else {
        meta::word(lang, "various").to_string()
    }
}

pub fn target_folder(job: &Job) -> PathBuf {
    let base = PathBuf::from(&job.dest);
    if job.subfolder && job.is_playlist {
        base.join(meta::safe_name(&job.playlist_title))
    } else {
        base
    }
}

fn read_archive(folder: &Path) -> HashSet<String> {
    std::fs::read_to_string(folder.join(ARCHIVE))
        .map(|s| s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default()
}

fn append_archive(folder: &Path, id: &str) {
    use std::io::Write;
    let p = folder.join(ARCHIVE);
    let new = !p.exists();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(f, "{id}");
    }
    #[cfg(windows)]
    if new {
        let _ = crate::tools::command(Path::new("attrib")).arg("+h").arg(&p).output();
    }
    let _ = new;
}

/// Lance le travail en arrière-plan. Renvoie le dossier de destination.
pub fn start(app: AppHandle, tools: Tools, state: Arc<DlState>, job: Job) -> Result<String> {
    if state.running.swap(true, Ordering::SeqCst) {
        bail!("@busy");
    }
    state.cancel.store(false, Ordering::SeqCst);
    let folder = target_folder(&job);
    if let Err(e) = std::fs::create_dir_all(&folder) {
        state.running.store(false, Ordering::SeqCst);
        bail!("@mkdir|{e}");
    }
    let work = app
        .path()
        .app_cache_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("ecco-dl"))
        .join("work");
    let album = AlbumInfo {
        playlist: job.is_playlist.then(|| job.playlist_title.clone()),
        album_artist: Some(album_artist_of(&job.channels, &job.lang)),
        lang: job.lang.clone(),
        force_playlist: job.force_playlist_album,
        index: 0,
        total: job.total,
    };
    let archive = read_archive(&folder);
    let queue: VecDeque<JobTrack> = job.tracks.iter().cloned().collect();
    for t in &queue {
        emit(&app, &t.id, "queued", 0.0, None, None);
    }
    let queue = Arc::new(Mutex::new(queue));
    let counts = Arc::new(Mutex::new((0u32, 0u32, 0u32)));
    let folder_s = folder.to_string_lossy().to_string();

    let shared = Arc::new((folder, work, album, archive, job.format.clone()));
    let mut handles = Vec::new();
    for _ in 0..WORKERS.min(job.tracks.len().max(1)) {
        let (app, tools, state, queue, counts, shared) =
            (app.clone(), tools.clone(), state.clone(), queue.clone(), counts.clone(), shared.clone());
        handles.push(std::thread::spawn(move || loop {
            let next = queue.lock().unwrap().pop_front();
            let Some(t) = next else { break };
            let (folder, work, album, archive, format) = &*shared;
            if state.cancel.load(Ordering::SeqCst) {
                emit(&app, &t.id, "cancelled", 0.0, None, None);
                continue;
            }
            if archive.contains(&t.id) {
                emit(&app, &t.id, "skipped", 100.0, Some("@alreadyDownloaded".into()), None);
                counts.lock().unwrap().1 += 1;
                continue;
            }
            let mut album = album.clone();
            album.index = t.index;
            match one(&app, &tools, &state, &t.id, format, folder, work, &album) {
                Ok(Outcome::Done(file)) => {
                    append_archive(folder, &t.id);
                    emit(&app, &t.id, "done", 100.0, None, Some(file));
                    counts.lock().unwrap().0 += 1;
                }
                Ok(Outcome::Exists(file)) => {
                    append_archive(folder, &t.id);
                    emit(&app, &t.id, "skipped", 100.0, Some("@alreadyInFolder".into()), Some(file));
                    counts.lock().unwrap().1 += 1;
                }
                Err(_) if state.cancel.load(Ordering::SeqCst) => {
                    emit(&app, &t.id, "cancelled", 0.0, None, None);
                }
                Err(e) => {
                    emit(&app, &t.id, "error", 0.0, Some(format!("{e:#}")), None);
                    counts.lock().unwrap().2 += 1;
                }
            }
        }));
    }
    let fs = folder_s.clone();
    std::thread::spawn(move || {
        for h in handles {
            let _ = h.join();
        }
        let (done, skipped, failed) = *counts.lock().unwrap();
        let cancelled = state.cancel.load(Ordering::SeqCst);
        state.running.store(false, Ordering::SeqCst);
        let _ = app.emit("dl://finished", Finished { done, skipped, failed, cancelled, folder: fs });
    });
    Ok(folder_s)
}

enum Outcome {
    Done(String),
    Exists(String),
}

fn parse_percent(line: &str) -> Option<f32> {
    let rest = line.strip_prefix("ECCO ")?.trim().trim_end_matches('%').trim();
    rest.parse().ok()
}

#[allow(clippy::too_many_arguments)]
fn one(
    app: &AppHandle,
    tools: &Tools,
    state: &DlState,
    id: &str,
    format: &str,
    folder: &Path,
    work: &Path,
    album: &AlbumInfo,
) -> Result<Outcome> {
    let dir = work.join(id);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let result = run_one(app, tools, state, id, format, folder, &dir, album);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

#[allow(clippy::too_many_arguments)]
fn run_one(
    app: &AppHandle,
    tools: &Tools,
    state: &DlState,
    id: &str,
    format: &str,
    folder: &Path,
    dir: &Path,
    album: &AlbumInfo,
) -> Result<Outcome> {
    emit(app, id, "downloading", 0.0, None, None);
    let url = format!("https://www.youtube.com/watch?v={id}");
    let mut c = tools.ytdlp();
    c.args(["--no-playlist", "--newline", "--no-warnings", "--no-mtime"]);
    c.args(["--progress-template", "download:ECCO %(progress._percent_str)s"]);
    c.args(["--write-info-json", "--write-thumbnail", "--convert-thumbnails", "jpg"]);
    if format == "m4a" {
        c.args(["-f", "bestaudio[ext=m4a]/bestaudio/best", "-x", "--audio-format", "m4a"]);
    } else {
        c.args(["-f", "bestaudio/best", "-x", "--audio-format", "mp3", "--audio-quality", "320K"]);
    }
    c.arg("-P").arg(dir);
    c.args(["-o", "audio.%(ext)s", "-o", "thumbnail:cover.%(ext)s", "-o", "infojson:info"]);
    c.arg("--").arg(&url);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().context("@cantRun")?;
    state.pids.lock().unwrap().insert(id.to_string(), child.id());

    let mut stderr = child.stderr.take().unwrap();
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let stdout = child.stdout.take().unwrap();
    let mut converting = false;
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if let Some(p) = parse_percent(&line) {
            if !converting {
                emit(app, id, "downloading", p.clamp(0.0, 100.0), None, None);
            }
        } else if line.starts_with("[ExtractAudio]") || line.starts_with("[Fixup") {
            converting = true;
            emit(app, id, "converting", 100.0, None, None);
        }
    }
    let status = child.wait()?;
    state.pids.lock().unwrap().remove(id);
    let err = err_thread.join().unwrap_or_default();
    if state.cancel.load(Ordering::SeqCst) {
        bail!("annulé");
    }
    if !status.success() {
        bail!("{}", last_error(&err));
    }

    emit(app, id, "converting", 100.0, None, None);
    finish(dir, folder, format, album)
}

/// Tag le fichier et le range dans le dossier final.
fn finish(dir: &Path, folder: &Path, format: &str, album: &AlbumInfo) -> Result<Outcome> {
    let audio = dir.join(format!("audio.{format}"));
    if !audio.is_file() {
        bail!("@noAudio");
    }
    let info: Value = std::fs::read_to_string(dir.join("info.info.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let track = meta::from_info(&info, album);
    let cover = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| {
            p.file_stem().and_then(|s| s.to_str()) == Some("cover")
                && matches!(
                    p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
                    Some("jpg" | "jpeg" | "png" | "webp")
                )
        })
        .and_then(|p| meta::square_cover(&p).ok());
    meta::write_tags(&audio, &track, cover)?;

    let name = meta::safe_name(&format!("{} - {}", track.artist, track.title));
    let dest = folder.join(format!("{name}.{format}"));
    if dest.exists() {
        return Ok(Outcome::Exists(dest.to_string_lossy().to_string()));
    }
    if std::fs::rename(&audio, &dest).is_err() {
        std::fs::copy(&audio, &dest).context("copie vers le dossier")?;
    }
    Ok(Outcome::Done(dest.to_string_lossy().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn percent_and_errors() {
        assert_eq!(parse_percent("ECCO  42.5%"), Some(42.5));
        assert_eq!(parse_percent("[download] 1%"), None);
        assert_eq!(friendly("ERROR: [youtube] abc: Private video. Sign in if you've been granted access"), "@private");
        assert_eq!(friendly("ERROR: [youtube] abc: Something odd"), "Something odd");
    }

    #[test]
    fn analysis() {
        let v = json!({"_type":"playlist","title":"Chill","channel":"Moi","entries":[
            {"id":"a","title":"A - B","channel":"X","duration":200.0},
            {"id":"b","title":"[Private video]","channel":null,"duration":null}
        ]});
        let a = parse_analysis(&v).unwrap();
        assert!(a.is_playlist);
        assert_eq!(a.entries.len(), 2);
        assert!(a.entries[0].available && !a.entries[1].available);
        let v = json!({"id":"z","title":"Solo","channel":"Y","duration":10});
        assert!(!parse_analysis(&v).unwrap().is_playlist);
    }

    /// Chaîne complète sur un vrai fichier : tags + pochette + rangement.
    #[test]
    fn finish_tags_file() {
        let root = std::env::temp_dir().join("ecco-dl-test");
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("work");
        let out = root.join("out");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        for fmt in ["mp3", "m4a"] {
            let codec = if fmt == "mp3" { "libmp3lame" } else { "aac" };
            let ok = std::process::Command::new("ffmpeg")
                .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "sine=f=440:d=3", "-metadata", "title=VIEUX", "-c:a", codec])
                .arg(dir.join(format!("audio.{fmt}")))
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                eprintln!("ffmpeg absent, test sauté");
                return;
            }
            let img = image::RgbImage::from_fn(1280, 720, |x, _| image::Rgb([(x % 255) as u8, 80, 160]));
            img.save(dir.join("cover.jpg")).unwrap();
            std::fs::write(
                dir.join("info.info.json"),
                json!({"id":"abc","title":"Stromae - Papaoutai (Clip Officiel)","channel":"StromaeVEVO","upload_date":"20130606","webpage_url":"https://www.youtube.com/watch?v=abc"}).to_string(),
            )
            .unwrap();
            let album = AlbumInfo { lang: "fr".into(), playlist: Some("Ma Playlist".into()), album_artist: Some("Artistes variés".into()), force_playlist: false, index: 4, total: 12 };
            let Outcome::Done(f) = finish(&dir, &out, fmt, &album).unwrap() else { panic!() };
            assert!(f.ends_with(&format!("Stromae - Papaoutai.{fmt}")));

            use lofty::file::TaggedFileExt;
            use lofty::tag::{Accessor, ItemKey};
            let tf = lofty::read_from_path(&f).unwrap();
            let tag = tf.primary_tag().unwrap();
            assert_eq!(tag.title().as_deref(), Some("Papaoutai"));
            assert_eq!(tag.artist().as_deref(), Some("Stromae"));
            assert_eq!(tag.album().as_deref(), Some("Ma Playlist"));
            assert_eq!(tag.get_string(&ItemKey::AlbumArtist), Some("Artistes variés"));
            assert_eq!(tag.track(), Some(4));
            assert_eq!(tag.year(), Some(2013));
            let pic = &tag.pictures()[0];
            let im = image::load_from_memory(pic.data()).unwrap();
            assert_eq!((im.width(), im.height()), (720, 720));
            println!("{fmt} ok → {f}");
        }
    }
}
