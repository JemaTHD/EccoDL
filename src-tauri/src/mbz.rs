//! Correction des tags avec MusicBrainz (la base qu'utilise Lidarr) et Cover Art Archive.
//! Services publics : aucune clé ni compte. Même algorithme que les scripts du 27/11 :
//! inventaire CSV → recherche texte (1 requête/s) → CSV de propositions → application validée.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{Accessor, ItemKey, Tag, TagExt};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

pub const TOOLS_DIR: &str = "_tags_outils";
const UA: &str = "EccoDL/1.0 ( personal music library tagger )";
const AUDIO: &[&str] = &["mp3", "flac", "ogg", "oga", "m4a", "mp4", "aac", "aiff", "aif", "wav"];

pub static CANCEL: AtomicBool = AtomicBool::new(false);

// ------------------------------------------------------------------ texte

fn re(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pat).unwrap())
}
macro_rules! rx {
    ($pat:expr) => {{
        static C: OnceLock<Regex> = OnceLock::new();
        re(&C, $pat)
    }};
}

pub fn norm(s: &str) -> String {
    let a: String = s.nfkd().filter(|c| c.is_ascii()).collect::<String>().to_lowercase();
    let a = a.replace('&', " and ");
    rx!(r"[^a-z0-9]+").replace_all(&a, " ").trim().to_string()
}

/// Ratcliff/Obershelp, comme difflib.SequenceMatcher.ratio().
fn ratio(a: &[char], b: &[char]) -> f64 {
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }
    let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
    for (j, c) in b.iter().enumerate() {
        b2j.entry(*c).or_default().push(j);
    }
    let longest = |alo: usize, ahi: usize, blo: usize, bhi: usize| -> (usize, usize, usize) {
        let (mut bi, mut bj, mut bs) = (alo, blo, 0usize);
        let mut j2len: HashMap<usize, usize> = HashMap::new();
        for i in alo..ahi {
            let mut new: HashMap<usize, usize> = HashMap::new();
            if let Some(js) = b2j.get(&a[i]) {
                for &j in js {
                    if j < blo {
                        continue;
                    }
                    if j >= bhi {
                        break;
                    }
                    let k = if j > 0 { j2len.get(&(j - 1)).copied().unwrap_or(0) } else { 0 } + 1;
                    new.insert(j, k);
                    if k > bs {
                        bi = i + 1 - k;
                        bj = j + 1 - k;
                        bs = k;
                    }
                }
            }
            j2len = new;
        }
        (bi, bj, bs)
    };
    let mut matches = 0;
    let mut queue = vec![(0, a.len(), 0, b.len())];
    while let Some((alo, ahi, blo, bhi)) = queue.pop() {
        let (i, j, k) = longest(alo, ahi, blo, bhi);
        if k > 0 {
            matches += k;
            if alo < i && blo < j {
                queue.push((alo, i, blo, j));
            }
            if i + k < ahi && j + k < bhi {
                queue.push((i + k, ahi, j + k, bhi));
            }
        }
    }
    2.0 * matches as f64 / total as f64
}

pub fn sim(a: &str, b: &str) -> f64 {
    let (a, b) = (norm(a), norm(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let mut r = ratio(&ac, &bc);
    if a.contains(&b) || b.contains(&a) {
        r = r.max(0.85);
    }
    r
}

fn junk() -> &'static Regex {
    rx!(r"\s*[\(\[][^\)\]]*[\)\]]")
}

fn py_strip<'a>(s: &'a str, chars: &str) -> &'a str {
    s.trim_matches(|c| chars.contains(c))
}

pub fn clean_title(t: &str) -> String {
    let t = t.replace(['\u{202a}', '\u{202c}'], "");
    let t = junk().replace_all(&t, "");
    let t = rx!(r"(?i)\s+(feat\.?|ft\.?|featuring)\s+.*$").replace_all(&t, "");
    let t = rx!(r"(?i)\s*[-|]\s*(clip officiel|official.*|audio|lyrics.*|visualizer)$").replace_all(&t, "");
    py_strip(&t, " '\"-_.").to_string()
}

pub fn split_artists(a: &str) -> Vec<String> {
    let a = junk().replace_all(a, "");
    let a = rx!(r"^\d{1,2}\s?-\s*").replace(&a, "");
    let a = rx!(r",\s*(The|the)\b").replace_all(&a, "\u{1} The");
    rx!(r"\s*(?:/|,| & | x | X |\bfeat\.?\b|\bft\.?\b| et )\s*")
        .split(&a)
        .map(|p| py_strip(&p.replace('\u{1}', ","), " -").to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

fn lucene(s: &str) -> String {
    rx!(r#"[+\-&|!(){}\[\]^"~*?:\\/]"#).replace_all(s, " ").trim().to_string()
}

// ------------------------------------------------------------------ inventaire

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct InvRow {
    pub chemin: String,
    pub titre: String,
    pub artiste: String,
    pub album: String,
    pub artiste_album: String,
    pub piste: String,
    pub annee: String,
    pub duree_s: String,
    pub pochette: String,
}

fn guess(row: &InvRow) -> (String, Vec<String>) {
    let stem = Path::new(&row.chemin.replace('\\', "/"))
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let (mut title, mut artist) = (row.titre.clone(), row.artiste.clone());
    if title.is_empty() || artist.is_empty() {
        let stem2 = rx!(r"^\d{1,2}\s?-\s*").replace(&stem, "").to_string();
        if let Some((a, t)) = stem2.split_once(" - ") {
            if artist.is_empty() {
                artist = a.to_string();
            }
            if title.is_empty() {
                title = t.to_string();
            }
        } else if title.is_empty() {
            title = stem2;
        }
    }
    (clean_title(&title), split_artists(&artist))
}

pub fn scan(root: &Path) -> Vec<InvRow> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().and_then(|n| n.to_str()) != Some(TOOLS_DIR) {
                    stack.push(p);
                }
            } else if p
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| AUDIO.contains(&x.to_ascii_lowercase().as_str()))
            {
                files.push(p);
            }
        }
    }
    files.sort();
    files
        .iter()
        .map(|p| {
            let rel = p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('/', "\\");
            let mut r = InvRow { chemin: rel, pochette: "non".into(), ..Default::default() };
            if let Ok(tf) = lofty::read_from_path(p) {
                r.duree_s = format!("{:.1}", tf.properties().duration().as_secs_f64());
                if let Some(t) = tf.primary_tag().or_else(|| tf.first_tag()) {
                    r.titre = t.title().map(|s| s.to_string()).unwrap_or_default();
                    r.artiste = t.artist().map(|s| s.to_string()).unwrap_or_default();
                    r.album = t.album().map(|s| s.to_string()).unwrap_or_default();
                    r.artiste_album = t.get_string(&ItemKey::AlbumArtist).unwrap_or("").to_string();
                    r.piste = match (t.track(), t.track_total()) {
                        (Some(n), Some(tot)) => format!("{n}/{tot}"),
                        (Some(n), None) => n.to_string(),
                        _ => String::new(),
                    };
                    r.annee = t.year().map(|y| y.to_string()).unwrap_or_default();
                    if !t.pictures().is_empty() {
                        r.pochette = "oui".into();
                    }
                }
            }
            r
        })
        .collect()
}

// ------------------------------------------------------------------ MusicBrainz

pub struct Mb {
    cache: HashMap<String, Value>,
    cache_path: PathBuf,
    last: Option<Instant>,
    pub offline: bool,
}

impl Mb {
    pub fn open(cache_path: PathBuf) -> Self {
        let cache = std::fs::read_to_string(&cache_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Mb { cache, cache_path, last: None, offline: false }
    }

    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string(&self.cache) {
            let _ = std::fs::write(&self.cache_path, s);
        }
    }

    pub fn search(&mut self, query: &str) -> Vec<Value> {
        if let Some(v) = self.cache.get(query) {
            return v.as_array().cloned().unwrap_or_default();
        }
        if self.offline {
            return vec![];
        }
        for attempt in 0..5u64 {
            if CANCEL.load(Ordering::SeqCst) {
                return vec![];
            }
            if let Some(l) = self.last {
                let e = l.elapsed();
                if e < Duration::from_millis(1100) {
                    std::thread::sleep(Duration::from_millis(1100) - e);
                }
            }
            self.last = Some(Instant::now());
            let r = ureq::get("https://musicbrainz.org/ws/2/recording")
                .query("query", query)
                .query("limit", "15")
                .query("fmt", "json")
                .set("User-Agent", UA)
                .set("Accept", "application/json")
                .timeout(Duration::from_secs(30))
                .call();
            if let Ok(resp) = r {
                if let Ok(v) = resp.into_json::<Value>() {
                    let recs = v.get("recordings").cloned().unwrap_or(Value::Array(vec![]));
                    self.cache.insert(query.to_string(), recs.clone());
                    return recs.as_array().cloned().unwrap_or_default();
                }
            }
            std::thread::sleep(Duration::from_secs(3 * (attempt + 1)));
        }
        vec![]
    }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

fn secondary(rg: &Value) -> Vec<String> {
    rg.get("secondary-types")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

const BAD_SEC: &[&str] = &["Compilation", "Live", "DJ-mix", "Soundtrack"];

fn best_release(rec: &Value) -> Option<&Value> {
    let rank = |t: &str| match t {
        "Album" => 0,
        "EP" => 1,
        "Single" => 2,
        _ => 3,
    };
    rec.get("releases")?.as_array()?.iter().min_by_key(|r| {
        let rg = r.get("release-group").cloned().unwrap_or(Value::Null);
        let date = s(r, "date");
        (
            (s(r, "status") != "Official") as u8,
            secondary(&rg).iter().any(|x| BAD_SEC.contains(&x.as_str())) as u8,
            rank(s(&rg, "primary-type")),
            if date.is_empty() { "9999".to_string() } else { date.to_string() },
        )
    })
}

fn credit(v: &Value) -> String {
    v.get("artist-credit")
        .and_then(|a| a.as_array())
        .map(|a| a.iter().map(|c| format!("{}{}", s(c, "name"), s(c, "joinphrase"))).collect())
        .unwrap_or_default()
}

fn score(rec: &Value, title: &str, artists: &[String], dur: f64) -> f64 {
    let ts = sim(title, s(rec, "title"));
    let names: Vec<&str> = rec
        .get("artist-credit")
        .and_then(|a| a.as_array())
        .map(|a| a.iter().map(|c| s(c, "name")).collect())
        .unwrap_or_default();
    let a_s = match artists.first() {
        Some(a) => names.iter().map(|n| sim(a, n)).fold(0.0, f64::max),
        None => 0.5,
    };
    let ds = match rec.get("length").and_then(|l| l.as_f64()) {
        Some(len) if dur > 0.0 && len > 0.0 => {
            let d = (dur - len / 1000.0).abs();
            if d <= 3.0 { 1.0 } else if d <= 8.0 { 0.8 } else if d <= 20.0 { 0.4 } else { 0.0 }
        }
        _ => 0.5,
    };
    let hay = norm(&format!("{} {}", s(rec, "title"), s(rec, "disambiguation")));
    let nt = norm(title);
    let mut bad = 0.0;
    for w in ["live", "remix", "instrumental", "acoustic", "karaoke", "edit", "version", "remaster"] {
        if hay.contains(w) && !nt.contains(w) {
            bad += 0.1;
        }
    }
    let rel_bonus = match best_release(rec) {
        None => -0.10,
        Some(r) => {
            let sec = secondary(r.get("release-group").unwrap_or(&Value::Null));
            if sec.iter().any(|x| ["Compilation", "Soundtrack", "Live", "DJ-mix"].contains(&x.as_str())) {
                -0.06
            } else if s(r, "status") == "Official" {
                0.03
            } else {
                0.0
            }
        }
    };
    (0.45 * ts + 0.30 * a_s + 0.25 * ds - bad + rel_bonus).max(0.0)
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Proposal {
    pub appliquer: String,
    pub statut: String,
    pub confiance: String,
    pub remarque: String,
    pub chemin: String,
    pub ancien_titre: String,
    pub nouveau_titre: String,
    pub ancien_artiste: String,
    pub nouveau_artiste: String,
    pub ancien_album: String,
    pub nouvel_album: String,
    pub nouvel_artiste_album: String,
    pub ancienne_piste: String,
    pub nouvelle_piste: String,
    pub ancienne_annee: String,
    pub nouvelle_annee: String,
    pub duree_fichier_s: String,
    pub duree_mb_s: String,
    pub type_sortie: String,
    pub mbid_recording: String,
    pub mbid_release: String,
    pub mbid_release_group: String,
    pub url_pochette: String,
    pub recherche: String,
}

pub fn propose(mb: &mut Mb, row: &InvRow) -> Proposal {
    let (title, artists) = guess(row);
    let dur: f64 = row.duree_s.parse().unwrap_or(0.0);
    let mut queries = Vec::new();
    if let Some(a) = artists.first() {
        queries.push(format!("recording:({}) AND artist:({})", lucene(&title), lucene(a)));
    }
    queries.push(format!(
        "recording:({}){}",
        lucene(&title),
        artists.first().map(|a| format!(" {}", lucene(a))).unwrap_or_default()
    ));
    let mut best: Option<Value> = None;
    let mut bs = -1.0;
    for q in &queries {
        for rec in mb.search(q) {
            let sc = score(&rec, &title, &artists, dur);
            if sc > bs {
                bs = sc;
                best = Some(rec);
            }
        }
        if bs >= 0.85 {
            break;
        }
    }
    // Passe 2 : on est tombé sur une compilation, une BO ou un live → chercher la sortie d'origine.
    if let (Some(b), Some(a)) = (&best, artists.first()) {
        let rel = best_release(b);
        let sec = rel.map(|r| secondary(r.get("release-group").unwrap_or(&Value::Null))).unwrap_or_default();
        if rel.is_none() || s(rel.unwrap(), "status") != "Official" || sec.iter().any(|x| BAD_SEC.contains(&x.as_str())) {
            let q = format!(
                "recording:({}) AND artist:({}) AND status:official AND primarytype:(album OR single OR ep) AND NOT secondarytype:(compilation OR live OR soundtrack OR \"dj-mix\")",
                lucene(&title),
                lucene(a)
            );
            for rec in mb.search(&q) {
                let sc = score(&rec, &title, &artists, dur);
                if sc > bs {
                    bs = sc;
                    best = Some(rec);
                }
            }
        }
    }
    let conf = if best.is_some() { ((bs * 100.0).round_ties_even() as i64).min(100) } else { 0 };
    let tsim = best.as_ref().map(|b| sim(&title, s(b, "title"))).unwrap_or(0.0);
    let statut = if conf >= 85 && tsim >= 0.8 {
        "sur"
    } else if conf >= 65 && tsim >= 0.6 {
        "a_verifier"
    } else {
        "non_trouve"
    };
    let mut o = Proposal {
        appliquer: if statut == "sur" { "oui".into() } else { "non".into() },
        statut: statut.into(),
        confiance: conf.to_string(),
        chemin: row.chemin.clone(),
        ancien_titre: row.titre.clone(),
        ancien_artiste: row.artiste.clone(),
        ancien_album: row.album.clone(),
        ancienne_piste: row.piste.clone(),
        ancienne_annee: row.annee.clone(),
        duree_fichier_s: row.duree_s.clone(),
        recherche: format!("{} — {}", artists.join(", "), title),
        ..Default::default()
    };
    if let Some(b) = &best {
        let null = Value::Null;
        let rel = best_release(b).unwrap_or(&null);
        let rg = rel.get("release-group").unwrap_or(&null);
        let med = rel.get("media").and_then(|m| m.get(0)).unwrap_or(&null);
        let trk = med.get("track").and_then(|t| t.get(0)).unwrap_or(&null);
        o.nouveau_titre = s(b, "title").into();
        o.nouveau_artiste = credit(b);
        o.nouvel_album = s(rel, "title").into();
        let ra = credit(rel);
        o.nouvel_artiste_album = if ra.is_empty() { credit(b) } else { ra };
        let num = s(trk, "number");
        if !num.is_empty() {
            let count = med.get("track-count").map(|c| c.to_string()).unwrap_or_default();
            o.nouvelle_piste = format!("{num}/{count}");
        }
        o.nouvelle_annee = s(rel, "date").chars().take(4).collect();
        if let Some(l) = b.get("length").and_then(|l| l.as_f64()) {
            o.duree_mb_s = format!("{:.1}", l / 1000.0);
        }
        let mut types = vec![s(rg, "primary-type").to_string()];
        types.extend(secondary(rg));
        o.type_sortie = types.join(" + ").trim_matches(|c| c == ' ' || c == '+').to_string();
        o.mbid_recording = s(b, "id").into();
        o.mbid_release = s(rel, "id").into();
        o.mbid_release_group = s(rg, "id").into();
        if !o.mbid_release_group.is_empty() {
            o.url_pochette = format!("https://coverartarchive.org/release-group/{}/front-500", o.mbid_release_group);
        }
    }
    o
}

// ------------------------------------------------------------------ CSV

pub fn write_csv<T: Serialize>(path: &Path, rows: &[T]) -> Result<()> {
    let mut f = std::fs::File::create(path).with_context(|| format!("@csvLocked|{}", path.display()))?;
    f.write_all(b"\xEF\xBB\xBF")?;
    let mut w = csv::WriterBuilder::new().delimiter(b';').from_writer(f);
    for r in rows {
        w.serialize(r)?;
    }
    w.flush()?;
    Ok(())
}

pub fn read_proposals(path: &Path) -> Result<Vec<Proposal>> {
    let mut data = std::fs::read(path).context("@noCsv")?;
    if data.starts_with(b"\xEF\xBB\xBF") {
        data.drain(..3);
    }
    // Excel peut réenregistrer en « ; » ou en « , »
    let first = data.split(|b| *b == b'\n').next().unwrap_or(&[]);
    let delim = if first.contains(&b';') { b';' } else { b',' };
    let mut r = csv::ReaderBuilder::new().delimiter(delim).flexible(true).from_reader(&data[..]);
    let mut out = Vec::new();
    for rec in r.deserialize::<Proposal>() {
        out.push(rec?);
    }
    Ok(out)
}

// ------------------------------------------------------------------ application

fn backup_raw_id3(p: &Path, dir: &Path, id: &str) -> Result<()> {
    let mut f = std::fs::File::open(p)?;
    let mut head = [0u8; 10];
    let n = f.read(&mut head)?;
    let mut v2 = Vec::new();
    if n == 10 && &head[..3] == b"ID3" {
        let mut size = ((head[6] as usize & 0x7f) << 21)
            | ((head[7] as usize & 0x7f) << 14)
            | ((head[8] as usize & 0x7f) << 7)
            | (head[9] as usize & 0x7f);
        size += if head[5] & 0x10 != 0 { 20 } else { 10 };
        f.seek(SeekFrom::Start(0))?;
        v2.resize(size, 0);
        f.read_exact(&mut v2)?;
    }
    let len = f.metadata()?.len();
    let mut v1 = Vec::new();
    if len >= 128 {
        f.seek(SeekFrom::End(-128))?;
        let mut tail = vec![0u8; 128];
        f.read_exact(&mut tail)?;
        if &tail[..3] == b"TAG" {
            v1 = tail;
        }
    }
    std::fs::write(dir.join(format!("{id}.id3v2")), &v2)?;
    if !v1.is_empty() {
        std::fs::write(dir.join(format!("{id}.id3v1")), &v1)?;
    }
    Ok(())
}

/// Sauvegarde : MP3 = blocs ID3 bruts (restauration exacte), autres formats = copie complète.
fn backup(p: &Path, dir: &Path, id: &str) -> Result<String> {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "mp3" {
        backup_raw_id3(p, dir, id)?;
        Ok("id3".into())
    } else {
        std::fs::copy(p, dir.join(format!("{id}.{ext}")))?;
        Ok("copie".into())
    }
}

#[derive(Serialize, Deserialize)]
struct BackupEntry {
    chemin: String,
    id: String,
    mode: String,
}

pub fn fetch_cover(url: &str, cache: &mut HashMap<String, Option<Vec<u8>>>) -> Option<Vec<u8>> {
    if url.is_empty() {
        return None;
    }
    if let Some(c) = cache.get(url) {
        return c.clone();
    }
    let mut data = None;
    for _ in 0..3 {
        match ureq::get(url).set("User-Agent", UA).timeout(Duration::from_secs(30)).call() {
            Ok(r) => {
                let mut v = Vec::new();
                if r.into_reader().take(20_000_000).read_to_end(&mut v).is_ok() && !v.is_empty() {
                    data = Some(v);
                }
                break;
            }
            Err(ureq::Error::Status(404, _)) => break,
            Err(_) => std::thread::sleep(Duration::from_secs(2)),
        }
    }
    cache.insert(url.to_string(), data.clone());
    data
}

pub fn write_proposal(p: &Path, r: &Proposal, cover: Option<Vec<u8>>) -> Result<()> {
    let mut tf = lofty::read_from_path(p)?;
    let tt = tf.primary_tag_type();
    if tf.tag(tt).is_none() {
        tf.insert_tag(Tag::new(tt));
    }
    let tag = tf.tag_mut(tt).unwrap();
    tag.set_title(r.nouveau_titre.clone());
    tag.set_artist(r.nouveau_artiste.clone());
    if !r.nouvel_album.is_empty() {
        tag.set_album(r.nouvel_album.clone());
        tag.insert_text(ItemKey::AlbumArtist, r.nouvel_artiste_album.clone());
    }
    tag.remove_track();
    tag.remove_track_total();
    if let Some((n, t)) = r.nouvelle_piste.split_once('/') {
        if let Ok(n) = n.trim().parse() {
            tag.set_track(n);
        }
        if let Ok(t) = t.trim().parse() {
            tag.set_track_total(t);
        }
    } else if let Ok(n) = r.nouvelle_piste.trim().parse() {
        tag.set_track(n);
    }
    tag.remove_key(&ItemKey::Year);
    tag.remove_key(&ItemKey::RecordingDate);
    if !r.nouvelle_annee.is_empty() {
        tag.insert_text(ItemKey::RecordingDate, r.nouvelle_annee.clone());
    }
    for (k, v) in [
        (ItemKey::MusicBrainzRecordingId, &r.mbid_recording),
        (ItemKey::MusicBrainzReleaseId, &r.mbid_release),
        (ItemKey::MusicBrainzReleaseGroupId, &r.mbid_release_group),
    ] {
        tag.remove_key(&k);
        if !v.is_empty() {
            tag.insert_text(k, v.clone());
        }
    }
    if let Some(data) = cover {
        while !tag.pictures().is_empty() {
            tag.remove_picture(0);
        }
        let mime = if data.starts_with(&[0x89, b'P', b'N', b'G']) { MimeType::Png } else { MimeType::Jpeg };
        tag.push_picture(Picture::new_unchecked(PictureType::CoverFront, Some(mime), None, data));
    }
    tag.save_to_path(p, WriteOptions::default())?;
    Ok(())
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ApplyResult {
    pub changed: u32,
    pub covers: u32,
    pub failed: Vec<String>,
    pub backup: String,
}

pub fn apply(root: &Path, rows: &[Proposal], mut progress: impl FnMut(usize, usize, &str)) -> Result<ApplyResult> {
    let todo: Vec<&Proposal> = rows
        .iter()
        .filter(|r| r.appliquer.trim().eq_ignore_ascii_case("oui") && !r.mbid_recording.is_empty())
        .collect();
    if todo.is_empty() {
        bail!("@noYes");
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let bdir = root.join(TOOLS_DIR).join(format!("sauvegarde_ecco_dl_{stamp}"));
    std::fs::create_dir_all(&bdir)?;
    let mut index = Vec::new();
    let mut covers_cache = HashMap::new();
    let (mut changed, mut covers) = (0, 0);
    let mut failed = Vec::new();
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join(TOOLS_DIR).join("journal_application.txt"))?;
    for (i, r) in todo.iter().enumerate() {
        if CANCEL.load(Ordering::SeqCst) {
            break;
        }
        progress(i, todo.len(), &r.chemin);
        let p = root.join(r.chemin.replace('\\', std::path::MAIN_SEPARATOR_STR));
        let id = format!("{i:05}");
        let res = (|| -> Result<bool> {
            let mode = backup(&p, &bdir, &id)?;
            index.push(BackupEntry { chemin: r.chemin.clone(), id: id.clone(), mode });
            let img = fetch_cover(&r.url_pochette, &mut covers_cache);
            let had = img.is_some();
            write_proposal(&p, r, img)?;
            Ok(had)
        })();
        match res {
            Ok(had) => {
                changed += 1;
                covers += had as u32;
                let _ = writeln!(log, "{stamp}\t{}\t{}\tpochette={}", r.chemin, r.mbid_recording, if had { "oui" } else { "gardee" });
            }
            Err(e) => failed.push(format!("{} : {e:#}", r.chemin)),
        }
        std::fs::write(bdir.join("index.json"), serde_json::to_string_pretty(&index)?)?;
    }
    progress(todo.len(), todo.len(), "");
    Ok(ApplyResult { changed, covers, failed, backup: bdir.to_string_lossy().to_string() })
}

/// Remet les fichiers comme avant la dernière application faite par Ecco DL.
pub fn restore_last(root: &Path) -> Result<u32> {
    let tools = root.join(TOOLS_DIR);
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&tools)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("sauvegarde_ecco_dl_")))
        .collect();
    dirs.sort();
    let Some(dir) = dirs.pop() else { bail!("@noBackup") };
    let index: Vec<BackupEntry> = serde_json::from_str(&std::fs::read_to_string(dir.join("index.json"))?)?;
    let mut n = 0;
    for e in &index {
        let p = root.join(e.chemin.replace('\\', std::path::MAIN_SEPARATOR_STR));
        if e.mode == "id3" {
            let data = std::fs::read(&p)?;
            let mut start = 0;
            if data.len() >= 10 && &data[..3] == b"ID3" {
                let size = ((data[6] as usize & 0x7f) << 21)
                    | ((data[7] as usize & 0x7f) << 14)
                    | ((data[8] as usize & 0x7f) << 7)
                    | (data[9] as usize & 0x7f);
                start = (size + if data[5] & 0x10 != 0 { 20 } else { 10 }).min(data.len());
            }
            let mut end = data.len();
            if end >= start + 128 && &data[end - 128..end - 125] == b"TAG" {
                end -= 128;
            }
            let mut out = std::fs::read(dir.join(format!("{}.id3v2", e.id))).unwrap_or_default();
            out.extend_from_slice(&data[start..end]);
            if let Ok(v1) = std::fs::read(dir.join(format!("{}.id3v1", e.id))) {
                out.extend_from_slice(&v1);
            }
            std::fs::write(&p, out)?;
        } else {
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
            std::fs::copy(dir.join(format!("{}.{ext}", e.id)), &p)?;
        }
        n += 1;
    }
    std::fs::rename(&dir, dir.with_file_name(format!("{}_restauree", dir.file_name().unwrap().to_string_lossy())))?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_helpers() {
        assert_eq!(norm("Hé Oh & Co"), "he oh and co");
        assert!((sim("abcd", "bcde") - 0.75).abs() < 1e-9);
        assert_eq!(clean_title("RR FT. FLACKO CRAM (VISUALIZER)"), "RR");
        assert_eq!(split_artists("Tyler, The Creator"), vec!["Tyler, The Creator"]);
        assert_eq!(split_artists("14- LA FÈVE"), vec!["LA FÈVE"]);
        assert_eq!(split_artists("Kaaris & Kalash Criminel"), vec!["Kaaris", "Kalash Criminel"]);
        assert_eq!(lucene("RNS/NDOLE"), "RNS NDOLE");
    }

    /// Rejoue la recherche d'hier sur le cache réel et compare aux propositions d'hier.
    #[test]
    #[ignore]
    fn same_as_yesterday() {
        let dir = PathBuf::from(std::env::var("TAGS").unwrap());
        let mut mb = Mb::open(dir.join("cache_musicbrainz.json"));
        mb.offline = true;
        let mut data = std::fs::read(dir.join("inventaire_morceaux.csv")).unwrap();
        data.drain(..3);
        let mut rd = csv::ReaderBuilder::new().delimiter(b';').from_reader(&data[..]);
        let inv: Vec<InvRow> = rd.deserialize().map(|r| r.unwrap()).collect();
        let old = read_proposals(&dir.join("propositions_musicbrainz.csv")).unwrap();
        let old: HashMap<_, _> = old.into_iter().map(|p| (p.chemin.clone(), p)).collect();
        let (mut same, mut total) = (0, 0);
        let mut stats: HashMap<String, u32> = HashMap::new();
        for row in &inv {
            let p = propose(&mut mb, row);
            *stats.entry(p.statut.clone()).or_default() += 1;
            total += 1;
            let o = &old[&row.chemin];
            if o.mbid_recording == p.mbid_recording {
                same += 1;
            } else if total < 400 {
                println!("DIFF {} | hier {} - {} ({}) | ici {} - {} ({})", row.chemin, o.nouveau_artiste, o.nouveau_titre, o.confiance, p.nouveau_artiste, p.nouveau_titre, p.confiance);
            }
        }
        println!("{same}/{total} identiques, {stats:?}");
        assert!(same as f64 / total as f64 > 0.95);
    }

    #[test]
    fn apply_and_restore() {
        let root = std::env::temp_dir().join("ecco-dl-mbz");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sous")).unwrap();
        let f = root.join("sous").join("01 - X - Y.mp3");
        let ok = std::process::Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "sine=d=2", "-metadata", "title=Vieux", "-metadata", "artist=Ancien", "-c:a", "libmp3lame"])
            .arg(&f).status().map(|s| s.success()).unwrap_or(false);
        if !ok { return; }
        let before = std::fs::read(&f).unwrap();
        let inv = scan(&root);
        assert_eq!(inv.len(), 1);
        assert_eq!(inv[0].titre, "Vieux");
        assert_eq!(inv[0].chemin, "sous\\01 - X - Y.mp3");
        let prop = Proposal { appliquer: "oui".into(), chemin: inv[0].chemin.clone(), nouveau_titre: "Neuf".into(), nouveau_artiste: "Artiste".into(), nouvel_album: "Album".into(), nouvel_artiste_album: "Artiste".into(), nouvelle_piste: "2/23".into(), nouvelle_annee: "2026".into(), mbid_recording: "abc".into(), ..Default::default() };
        std::fs::create_dir_all(root.join(TOOLS_DIR)).unwrap();
        write_csv(&root.join(TOOLS_DIR).join("p.csv"), &[prop.clone()]).unwrap();
        let back = read_proposals(&root.join(TOOLS_DIR).join("p.csv")).unwrap();
        let r = apply(&root, &back, |_, _, _| {}).unwrap();
        assert_eq!(r.changed, 1, "{:?}", r.failed);
        let inv2 = scan(&root);
        assert_eq!((inv2[0].titre.as_str(), inv2[0].artiste.as_str(), inv2[0].album.as_str(), inv2[0].piste.as_str(), inv2[0].annee.as_str()), ("Neuf", "Artiste", "Album", "2/23", "2026"));
        assert_eq!(restore_last(&root).unwrap(), 1);
        assert_eq!(std::fs::read(&f).unwrap(), before);
    }
}
