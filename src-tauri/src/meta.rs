//! Nettoyage des titres YouTube et écriture des tags (titre, artiste, album, pochette).

use std::path::Path;
use std::sync::OnceLock;

use anyhow::{Context, Result};
use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{Accessor, ItemKey, Tag, TagExt};
use regex::Regex;
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_no: Option<u32>,
    pub track_total: Option<u32>,
    pub year: Option<u32>,
    pub comment: String,
}

/// Réglages d'album communs à toute la playlist.
#[derive(Debug, Clone, Default)]
pub struct AlbumInfo {
    /// Langue de l'interface, pour « Artiste inconnu », « Artistes variés »…
    pub lang: String,
    /// Nom de la playlist (None pour une vidéo seule).
    pub playlist: Option<String>,
    /// Artiste d'album quand l'album est la playlist.
    pub album_artist: Option<String>,
    /// true : l'album est toujours le nom de la playlist. false : vrai album si YouTube le connaît.
    pub force_playlist: bool,
    pub index: u32,
    pub total: u32,
}

/// Mots écrits dans les tags quand l'info manque, dans la langue de l'appli.
pub fn word(lang: &str, key: &str) -> &'static str {
    let row: [&str; 3] = match lang {
        "en" => ["Untitled", "Unknown artist", "Various artists"],
        "es" => ["Sin título", "Artista desconocido", "Varios artistas"],
        "pt" => ["Sem título", "Artista desconhecido", "Vários artistas"],
        "ru" => ["Без названия", "Неизвестный исполнитель", "Разные исполнители"],
        "zh" => ["无标题", "未知艺人", "群星"],
        "hi" => ["बिना शीर्षक", "अज्ञात कलाकार", "विभिन्न कलाकार"],
        "bn" => ["শিরোনামহীন", "অজানা শিল্পী", "বিভিন্ন শিল্পী"],
        "ar" => ["بلا عنوان", "فنان غير معروف", "فنانون متعددون"],
        "ur" => ["بغیر عنوان", "نامعلوم فنکار", "مختلف فنکار"],
        _ => ["Sans titre", "Artiste inconnu", "Artistes variés"],
    };
    match key {
        "untitled" => row[0],
        "unknownArtist" => row[1],
        _ => row[2],
    }
}

fn junk_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(official|officiel+e?|clip|vid[eé]o|audio|lyrics?|paroles|visuali[sz]er|hd|hq|4k|mv|m/v|color coded)\b",
        )
        .unwrap()
    })
}

fn brackets_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s*(\([^()]*\)|\[[^\[\]]*\]|【[^【】]*】|\{[^{}]*\})").unwrap())
}

fn spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Retire « (Official Video) », « [Clip officiel] », « | Lyrics »… mais garde « (Remix) », « (Live) ».
pub fn clean_title(raw: &str) -> String {
    let mut s = brackets_re()
        .replace_all(raw, |c: &regex::Captures| {
            if junk_re().is_match(&c[1]) {
                String::new()
            } else {
                c[0].to_string()
            }
        })
        .to_string();
    // « Titre | Official Video » ou « Titre // Clip »
    for sep in [" | ", " // ", " ｜ "] {
        if let Some(i) = s.find(sep) {
            if junk_re().is_match(&s[i..]) {
                s.truncate(i);
            }
        }
    }
    let s = spaces(&s);
    let s = s.trim_matches(|c: char| c == '-' || c == '–' || c == '|' || c.is_whitespace());
    if s.is_empty() {
        spaces(raw)
    } else {
        s.to_string()
    }
}

/// « AdeleVEVO » → « Adele », « Daft Punk - Topic » → « Daft Punk ».
pub fn clean_channel(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for suf in [" - Topic", " - Thème", "VEVO", " Official", " Officiel", " - Official"] {
        if s.len() > suf.len() && s.to_lowercase().ends_with(&suf.to_lowercase()) {
            s.truncate(s.len() - suf.len());
            s = s.trim().to_string();
        }
    }
    s
}

/// Coupe « Artiste - Titre » au premier séparateur.
fn split_artist(title: &str) -> Option<(String, String)> {
    for sep in [" - ", " – ", " — ", " -- ", " ~ "] {
        if let Some(i) = title.find(sep) {
            let (a, t) = (title[..i].trim(), title[i + sep.len()..].trim());
            if !a.is_empty() && !t.is_empty() {
                return Some((a.to_string(), t.to_string()));
            }
        }
    }
    None
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(str::trim).filter(|x| !x.is_empty()).map(String::from)
}

fn n(v: &Value, k: &str) -> Option<u32> {
    v.get(k).and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok()))).map(|x| x as u32)
}

/// Calcule les tags à partir des infos yt-dlp (.info.json).
pub fn from_info(info: &Value, album: &AlbumInfo) -> Track {
    let raw_title = s(info, "title").unwrap_or_else(|| word(&album.lang, "untitled").into());
    let channel = s(info, "artist")
        .or_else(|| s(info, "channel"))
        .or_else(|| s(info, "uploader"))
        .unwrap_or_default();

    // YouTube Music fournit souvent le vrai titre et les vrais artistes.
    let yt_artists: Option<String> = info
        .get("artists")
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
        .filter(|x| !x.is_empty())
        .or_else(|| s(info, "artist"));
    let (title, artist) = match (s(info, "track"), yt_artists) {
        (Some(t), Some(a)) => (t, a),
        _ => {
            let cleaned = clean_title(&raw_title);
            match split_artist(&cleaned) {
                Some((a, t)) => (t, a),
                None => (cleaned, clean_channel(&channel)),
            }
        }
    };
    let artist = if artist.is_empty() { word(&album.lang, "unknownArtist").to_string() } else { artist };

    let real_album = s(info, "album");
    let (album_name, album_artist, track_no, track_total) = match (&album.playlist, album.force_playlist, &real_album) {
        (Some(p), true, _) | (Some(p), false, None) => (
            Some(p.clone()),
            album.album_artist.clone(),
            Some(album.index).filter(|i| *i > 0),
            Some(album.total).filter(|t| *t > 0),
        ),
        (_, _, Some(a)) => (Some(a.clone()), s(info, "album_artist"), n(info, "track_number"), None),
        (None, _, None) => (None, None, None, None),
    };

    let year = n(info, "release_year")
        .or_else(|| s(info, "release_date").and_then(|d| d.get(..4)?.parse().ok()))
        .or_else(|| s(info, "upload_date").and_then(|d| d.get(..4)?.parse().ok()));

    let url = s(info, "webpage_url")
        .or_else(|| s(info, "id").map(|id| format!("https://www.youtube.com/watch?v={id}")))
        .unwrap_or_default();

    Track {
        title,
        artist,
        album: album_name,
        album_artist,
        track_no,
        track_total,
        year,
        comment: url,
    }
}

/// Recadre la miniature en carré (centre) et la réencode en JPEG.
pub fn square_cover(path: &Path) -> Result<Vec<u8>> {
    let img = image::open(path).context("miniature illisible")?;
    let (w, h) = (img.width(), img.height());
    let side = w.min(h);
    let mut sq = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    if side > 1000 {
        sq = sq.resize_exact(1000, 1000, image::imageops::FilterType::Lanczos3);
    }
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
    sq.to_rgb8().write_with_encoder(enc)?;
    Ok(out)
}

/// Remplace les tags du fichier par les nôtres.
pub fn write_tags(path: &Path, t: &Track, cover: Option<Vec<u8>>) -> Result<()> {
    let tf = lofty::read_from_path(path).context("fichier audio illisible")?;
    let mut tag = Tag::new(tf.primary_tag_type());
    tag.set_title(t.title.clone());
    tag.set_artist(t.artist.clone());
    if let Some(a) = &t.album {
        tag.set_album(a.clone());
    }
    if let Some(a) = &t.album_artist {
        tag.insert_text(ItemKey::AlbumArtist, a.clone());
    }
    if let Some(v) = t.track_no {
        tag.set_track(v);
    }
    if let Some(v) = t.track_total {
        tag.set_track_total(v);
    }
    if let Some(y) = t.year {
        tag.insert_text(ItemKey::Year, y.to_string());
        tag.insert_text(ItemKey::RecordingDate, y.to_string());
    }
    if !t.comment.is_empty() {
        tag.set_comment(t.comment.clone());
    }
    if let Some(data) = cover {
        tag.push_picture(Picture::new_unchecked(PictureType::CoverFront, Some(MimeType::Jpeg), None, data));
    }
    tag.save_to_path(path, WriteOptions::default())
        .context("écriture des tags")?;
    Ok(())
}

/// Nom de fichier valide sous Windows.
pub fn safe_name(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    out = spaces(&out);
    let mut out: String = out.chars().take(120).collect();
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    let upper = out.to_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "LPT1", "LPT2"];
    if out.is_empty() || reserved.contains(&upper.as_str()) {
        out = format!("_{out}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn titles() {
        assert_eq!(clean_title("Daft Punk - One More Time (Official Video)"), "Daft Punk - One More Time");
        assert_eq!(clean_title("Stromae - Alors On Danse [Clip Officiel]"), "Stromae - Alors On Danse");
        assert_eq!(clean_title("Artist - Song (Remix) [Official Audio]"), "Artist - Song (Remix)");
        assert_eq!(clean_title("Song (Live at Wembley) | Official Video"), "Song (Live at Wembley)");
        assert_eq!(clean_title("Aya Nakamura - Djadja (Paroles/Lyrics)"), "Aya Nakamura - Djadja");
        assert_eq!(clean_title("PNL - Au DD 【Clip Officiel】"), "PNL - Au DD");
        assert_eq!(clean_title("(Official Video)"), "(Official Video)");
        assert_eq!(clean_channel("AdeleVEVO"), "Adele");
        assert_eq!(clean_channel("Daft Punk - Topic"), "Daft Punk");
        assert_eq!(safe_name("AC/DC: Back in Black?"), "AC_DC_ Back in Black_");
        assert_eq!(safe_name("con"), "_con");
    }

    #[test]
    fn info_parsing() {
        let pl = AlbumInfo { lang: "fr".into(), playlist: Some("Ma Playlist".into()), album_artist: Some("Artistes variés".into()), force_playlist: false, index: 3, total: 10 };
        let v = json!({"id":"abc","title":"Stromae - Papaoutai (Clip Officiel)","channel":"StromaeVEVO","upload_date":"20130606"});
        let t = from_info(&v, &pl);
        assert_eq!((t.title.as_str(), t.artist.as_str()), ("Papaoutai", "Stromae"));
        assert_eq!(t.album.as_deref(), Some("Ma Playlist"));
        assert_eq!((t.track_no, t.track_total, t.year), (Some(3), Some(10), Some(2013)));

        let v = json!({"id":"x","title":"One More Time","channel":"Daft Punk - Topic","track":"One More Time","artists":["Daft Punk"],"album":"Discovery","release_year":2001,"track_number":1});
        let t = from_info(&v, &pl);
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_deref(), t.year), ("One More Time", "Daft Punk", Some("Discovery"), Some(2001)));
        let forced = AlbumInfo { force_playlist: true, ..pl.clone() };
        assert_eq!(from_info(&v, &forced).album.as_deref(), Some("Ma Playlist"));

        let v = json!({"id":"y","title":"Bohemian Rhapsody","channel":"Queen Official"});
        let single = AlbumInfo::default();
        let t = from_info(&v, &single);
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.clone()), ("Bohemian Rhapsody", "Queen", None));
    }
}
