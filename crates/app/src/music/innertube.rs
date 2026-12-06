//! Reads a YouTube song straight from YouTube's own API (InnerTube), in
//! Rust, without yt-dlp: the same code the Cyborg Music app plays with.
//!
//! Two calls:
//! 1. `POST /youtubei/v1/player`, presented as YouTube's iPhone app with
//!    `params` "2AMB" (the value yt-dlp uses too). That app gets the
//!    direct link of the audio without a PO Token or a JavaScript
//!    challenge: Opus 160 kb/s (itag 251, WebM), or AAC 128 kb/s (itag 140,
//!    M4A) for the rare video without Opus.
//! 2. `POST /youtubei/v1/search` (WEB app, "videos only"), for the songs
//!    picked in the search ([`find_video`]): the video that best matches
//!    the catalog's artist, title and length.
//!
//! YouTube lets the first megabyte of any link through and answers 403
//! past it when the app it was asked as no longer works, so every link is
//! tried in the middle of the file before it is kept, and the next app in
//! [`CLIENTS`] is asked when it fails. When none works, extractor.rs
//! falls back to yt-dlp, as before.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::extractor::{Extracted, Service};

const HOST: &str = "https://www.youtube.com";

/// The WEB app, for the search.
const WEB_NAME: &str = "WEB";
const WEB_VERSION: &str = "2.20250101.00.00";

/// How one of YouTube's apps is presented to `/player`.
struct Client {
    name: &'static str,
    version: &'static str,
    user_agent: &'static str,
    params: &'static str,
    device: fn() -> Value,
}

/// The apps tried, in order (starting from the one that worked last).
/// On 5 Dec 2026 only the iPhone app with "2AMB" served whole files; the
/// Quest one is kept as a third try.
const CLIENTS: &[Client] = &[
    Client {
        name: "IOS",
        version: "20.03.02",
        user_agent: "com.google.ios.youtube/20.03.02 (iPhone16,2; U; CPU iOS 18_2_1 like Mac OS X)",
        params: "2AMB",
        device: || json!({ "deviceMake": "Apple", "deviceModel": "iPhone16,2", "osName": "iPhone", "osVersion": "18.2.1.22C161" }),
    },
    Client {
        name: "IOS",
        version: "20.10.4",
        user_agent: "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X)",
        params: "2AMB",
        device: || json!({ "deviceMake": "Apple", "deviceModel": "iPhone16,2", "osName": "iPhone", "osVersion": "18.3.2.22D82" }),
    },
    Client {
        name: "ANDROID_VR",
        version: "1.65.10",
        user_agent: "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
        params: "2AMB",
        device: || json!({ "deviceMake": "Oculus", "deviceModel": "Quest 3", "androidSdkVersion": 32, "osName": "Android", "osVersion": "12L" }),
    },
];

/// Which app worked last time (it is asked first).
static LAST_CLIENT: AtomicUsize = AtomicUsize::new(0);

fn http() -> &'static reqwest::Client {
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
    HTTP.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default()
    })
}

/// The video id in a YouTube link: `watch?v=`, `youtu.be/`, `shorts/`,
/// `live/`, `embed/`, on any of the hosts extractor.rs accepts.
pub fn video_id(link: &str) -> Option<String> {
    let url = reqwest::Url::parse(link.trim()).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let id = if host == "youtu.be" {
        url.path_segments()?.next()?.to_owned()
    } else if let Some((_, v)) = url.query_pairs().find(|(k, _)| k == "v") {
        v.into_owned()
    } else {
        let mut seg = url.path_segments()?;
        match seg.next()? {
            "shorts" | "live" | "embed" | "v" => seg.next()?.to_owned(),
            _ => return None,
        }
    };
    let ok = id.len() == 11
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then_some(id)
}

/// Reads the audio of a YouTube link the way Cyborg Music does. An error
/// means the caller should try yt-dlp.
pub async fn extract(link: &str) -> Result<Extracted, String> {
    let id = video_id(link).ok_or_else(|| "link sem o código do vídeo".to_owned())?;
    let n = CLIENTS.len();
    let first = LAST_CLIENT.load(Ordering::Relaxed) % n;
    let mut errors = Vec::new();
    for k in 0..n {
        let i = (first + k) % n;
        let c = &CLIENTS[i];
        let label = format!("{} {}", c.name, c.version);
        let player = match player(&id, c).await {
            Ok(p) => p,
            Err(e) => {
                errors.push(format!("{label}: {e}"));
                continue;
            }
        };
        if player
            .pointer("/videoDetails/isLiveContent")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && player
                .pointer("/videoDetails/isLive")
                .and_then(Value::as_bool)
                == Some(true)
        {
            // A live stream only comes as HLS: yt-dlp's way handles it.
            return Err("transmissão ao vivo".to_owned());
        }
        let Some(found) = best_audio(&player, true).or_else(|| best_audio(&player, false)) else {
            errors.push(format!("{label}: sem áudio 251/140"));
            continue;
        };
        if let Err(e) = whole_link(&found).await {
            errors.push(format!("{label}: o link para no meio ({e})"));
            continue;
        }
        LAST_CLIENT.store(i, Ordering::Relaxed);
        let details = &player["videoDetails"];
        let title = details["title"]
            .as_str()
            .unwrap_or("desconhecido")
            .trim()
            .to_owned();
        let uploader = details["author"]
            .as_str()
            .map(|s| s.trim().trim_end_matches(" - Topic").to_owned())
            .filter(|s| !s.is_empty());
        let duration = details["lengthSeconds"]
            .as_str()
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|d| *d > 0);
        return Ok(Extracted {
            service: Service::YouTube,
            title,
            uploader,
            duration,
            stream_url: found.url,
            ext: found.ext.to_owned(),
            hls: false,
            available_at: None,
            fast: true,
        });
    }
    Err(format!(
        "nenhum app do YouTube entregou o áudio ({})",
        errors.join("; ")
    ))
}

/// One audio format out of `/player`.
struct Audio {
    url: String,
    ext: &'static str,
    bitrate: u64,
    length: Option<u64>,
}

/// The best Opus/WebM (`opus` true) or AAC/MP4 format with a direct link.
fn best_audio(player: &Value, opus: bool) -> Option<Audio> {
    let formats = player
        .pointer("/streamingData/adaptiveFormats")?
        .as_array()?;
    let mut best: Option<Audio> = None;
    for f in formats {
        let mime = f["mimeType"].as_str().unwrap_or("");
        let fits = if opus {
            mime.starts_with("audio/webm") && mime.contains("opus")
        } else {
            mime.starts_with("audio/mp4") && mime.contains("mp4a")
        };
        // A format that only comes as `signatureCipher` needs the
        // JavaScript challenge: not for this way.
        let (true, Some(url)) = (fits, f["url"].as_str()) else {
            continue;
        };
        let candidate = Audio {
            url: url.to_owned(),
            ext: if opus { "webm" } else { "m4a" },
            bitrate: f["bitrate"].as_u64().unwrap_or(0),
            length: f["contentLength"].as_str().and_then(|s| s.parse().ok()),
        };
        if best.as_ref().is_none_or(|b| candidate.bitrate > b.bitrate) {
            best = Some(candidate);
        }
    }
    best
}

/// Asks for one byte in the middle of the file: YouTube serves the start
/// of any link, and refuses the rest when the app is no longer accepted.
async fn whole_link(a: &Audio) -> Result<(), String> {
    let Some(total) = a.length.filter(|t| *t > 2) else {
        return Ok(());
    };
    let middle = total / 2;
    let r = http()
        .get(&a.url)
        .header("Range", format!("bytes={middle}-{middle}"))
        .send()
        .await
        .map_err(|e| format!("rede: {e}"))?;
    if r.status().is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {}", r.status().as_u16()))
    }
}

async fn player(id: &str, c: &Client) -> Result<Value, String> {
    let mut client = (c.device)();
    client["clientName"] = json!(c.name);
    client["clientVersion"] = json!(c.version);
    client["hl"] = json!("en");
    client["gl"] = json!("US");
    let body = json!({
        "context": { "client": client },
        "videoId": id,
        "params": c.params,
        "contentCheckOk": true,
        "racyCheckOk": true,
    });
    let v: Value = http()
        .post(format!("{HOST}/youtubei/v1/player?prettyPrint=false"))
        .header("User-Agent", c.user_agent)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("rede: {e}"))?
        .error_for_status()
        .map_err(|e| format!("YouTube: {e}"))?
        .json()
        .await
        .map_err(|e| format!("resposta do YouTube: {e}"))?;
    let status = v
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        .unwrap_or("?");
    if status != "OK" {
        let reason = v
            .pointer("/playabilityStatus/reason")
            .and_then(Value::as_str)
            .unwrap_or("");
        return Err(format!("{status} {reason}").trim().to_owned());
    }
    Ok(v)
}

// ---- Finding the video of a catalog song ----------------------------------

/// A video in YouTube's search results.
#[derive(Clone, Debug)]
struct Candidate {
    id: String,
    title: String,
    channel: String,
    length: Option<u32>,
}

/// The YouTube link of the song `artist` - `title` (`length` in seconds,
/// 0 when unknown): YouTube's search, re-ranked by how well each video's
/// title names the song, the artist's channel and the length.
pub async fn find_video(artist: &str, title: &str, length: u32) -> Result<String, String> {
    let query = format!("{artist} {title}");
    let mut candidates = search(&query).await?;
    // No video names the song where it should: once more with the bare
    // name, without "(Ao Vivo no …)".
    let plain = format!("{artist} {}", without_brackets(title));
    if !candidates
        .iter()
        .any(|c| names_the_song(&c.title, artist, title))
        && plain.trim() != query.trim()
        && let Ok(more) = search(&plain).await
    {
        for c in more {
            if !candidates.iter().any(|x| x.id == c.id) {
                candidates.push(c);
            }
        }
    }
    let best = candidates
        .iter()
        .map(|c| (score(c, artist, title, length), c))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .ok_or_else(|| format!("nenhum vídeo para \"{query}\""))?;
    crate::logln!(
        "música: \"{query}\" → \"{}\" [{}] (nota {:.0})",
        best.1.title,
        best.1.channel,
        best.0
    );
    Ok(format!("https://www.youtube.com/watch?v={}", best.1.id))
}

async fn search(query: &str) -> Result<Vec<Candidate>, String> {
    let body = json!({
        "context": { "client": { "clientName": WEB_NAME, "clientVersion": WEB_VERSION, "hl": "pt", "gl": "BR" } },
        "query": query,
        // "Type = video": no channels or playlists.
        "params": "EgIQAQ%3D%3D",
    });
    let v: Value = http()
        .post(format!("{HOST}/youtubei/v1/search?prettyPrint=false"))
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("rede: {e}"))?
        .error_for_status()
        .map_err(|e| format!("YouTube: {e}"))?
        .json()
        .await
        .map_err(|e| format!("resposta do YouTube: {e}"))?;
    let mut out = Vec::new();
    collect(&v, &mut out);
    Ok(out)
}

/// Every `videoRenderer` in a search response (its place in the JSON moves
/// between versions, so the whole tree is walked).
fn collect(v: &Value, out: &mut Vec<Candidate>) {
    fn text(v: &Value) -> Option<String> {
        if let Some(s) = v["simpleText"].as_str() {
            return Some(s.to_owned());
        }
        Some(
            v["runs"]
                .as_array()?
                .iter()
                .filter_map(|r| r["text"].as_str())
                .collect(),
        )
    }
    fn length(s: &str) -> Option<u32> {
        let p: Vec<u32> = s.split(':').filter_map(|x| x.trim().parse().ok()).collect();
        match p.as_slice() {
            [s] => Some(*s),
            [m, s] => Some(m * 60 + s),
            [h, m, s] => Some(h * 3600 + m * 60 + s),
            _ => None,
        }
    }
    match v {
        Value::Object(map) => {
            if let Some(r) = map.get("videoRenderer") {
                if let Some(id) = r["videoId"].as_str() {
                    out.push(Candidate {
                        id: id.to_owned(),
                        title: text(&r["title"]).unwrap_or_default(),
                        channel: text(&r["ownerText"])
                            .or_else(|| text(&r["longBylineText"]))
                            .or_else(|| text(&r["shortBylineText"]))
                            .unwrap_or_default(),
                        length: text(&r["lengthText"]).as_deref().and_then(length),
                    });
                }
                return;
            }
            map.values().for_each(|c| collect(c, out));
        }
        Value::Array(a) => a.iter().for_each(|c| collect(c, out)),
        _ => {}
    }
}

/// Lowercase, no accents nor punctuation: "Pós (Ao Vivo)" → "pos ao vivo".
fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            _ => c,
        };
        if ('\u{300}'..='\u{36f}').contains(&c) || c == '\'' || c == '’' {
            // a loose accent (decomposed text) or "Mc's" → "mcs"
        } else if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Words that do not tell which song it is ("ao vivo", "official video"…).
fn filler(w: &str) -> bool {
    matches!(
        w,
        "ao" | "vivo"
            | "live"
            | "clipe"
            | "videoclipe"
            | "oficial"
            | "official"
            | "video"
            | "audio"
            | "lyric"
            | "lyrics"
            | "letra"
            | "dvd"
            | "cd"
            | "hd"
            | "4k"
            | "hq"
            | "visualizer"
            | "versao"
            | "version"
            | "acustico"
            | "acoustic"
            | "novo"
            | "remastered"
            | "remasterizado"
            | "remaster"
            | "music"
            | "musica"
            | "mv"
            | "em"
            | "no"
            | "na"
            | "e"
            | "and"
            | "the"
            | "a"
            | "o"
            | "de"
            | "da"
            | "do"
    ) || (w.len() == 4
        && (w.starts_with("19") || w.starts_with("20"))
        && w.chars().all(|c| c.is_ascii_digit()))
}

fn words(s: &str) -> Vec<String> {
    normalize(s)
        .split_whitespace()
        .filter(|w| !filler(w))
        .map(str::to_owned)
        .collect()
}

fn without_brackets(title: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for c in title.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The bare name of the catalog song: "Fora da Lei (Ao Vivo)" → ["fora", "lei"].
fn song_core(title: &str) -> Vec<String> {
    let outside = without_brackets(title);
    let base = outside.split(" - ").next().unwrap_or(&outside).to_owned();
    let base = match normalize(&base).find(" feat ") {
        Some(_) => base.split(" feat").next().unwrap_or(&base).to_owned(),
        None => base,
    };
    let w = words(&base);
    if w.is_empty() { words(title) } else { w }
}

/// The part of a video's title that says which song it is: cut at " - ",
/// "|", brackets, quotes and "#", without what is in brackets (the album,
/// "Ao Vivo em SP"…) and without the artist's part. (first part, all parts)
fn song_part(video_title: &str, artist: &str) -> (Vec<String>, Vec<String>) {
    let t = video_title.split('#').next().unwrap_or(video_title);
    let mut parts: Vec<String> = Vec::new();
    let mut now = String::new();
    let mut depth = 0i32;
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '(' | '[' | '【' | '{' => {
                if depth == 0 {
                    parts.push(std::mem::take(&mut now));
                }
                depth += 1;
            }
            ')' | ']' | '】' | '}' => depth = (depth - 1).max(0),
            _ if depth > 0 => {}
            '|' | '"' | '“' | '”' | '–' | '—' | '•' => {
                parts.push(std::mem::take(&mut now))
            }
            '/' if chars.peek() == Some(&'/') => {
                chars.next();
                parts.push(std::mem::take(&mut now));
            }
            '-' if now.ends_with(' ') && chars.peek() == Some(&' ') => {
                parts.push(std::mem::take(&mut now));
            }
            _ => now.push(c),
        }
    }
    parts.push(now);
    parts.retain(|s| !normalize(s).is_empty());

    let not_and = |w: &&str| !matches!(*w, "e" | "and" | "x");
    let art: Vec<String> = normalize(artist)
        .split_whitespace()
        .filter(not_and)
        .map(str::to_owned)
        .collect();
    let mut segs: Vec<Vec<String>> = Vec::new();
    for (i, s) in parts.iter().enumerate() {
        let n = normalize(s);
        let mut w: Vec<String> = n
            .split_whitespace()
            .filter(not_and)
            .map(str::to_owned)
            .collect();
        if w.is_empty() {
            continue;
        }
        if !art.is_empty() && w.len() >= art.len() && w[..art.len()] == art[..] {
            // The artist's part ("Péricles, Ferrugem - …"): dropped when
            // another part follows; when it is the only one, just the name.
            if w.len() == art.len() || (segs.is_empty() && i + 1 < parts.len()) {
                continue;
            }
            w.drain(..art.len());
        }
        if matches!(
            w.first().map(String::as_str),
            Some("feat" | "ft" | "part" | "participacao")
        ) {
            w.clear();
        }
        let w: Vec<String> = w.into_iter().filter(|x| !filler(x)).collect();
        if !w.is_empty() {
            segs.push(w);
        }
    }
    (segs.first().cloned().unwrap_or_default(), segs.concat())
}

/// (coverage, precision): how much of the song's name is in the part, and
/// how much of the part is the song's name.
fn likeness(target: &[String], part: &[String]) -> (f64, f64) {
    if target.is_empty() || part.is_empty() {
        return (0.0, 0.0);
    }
    if target.concat() == part.concat() {
        return (1.0, 1.0);
    }
    let cov = target.iter().filter(|w| part.contains(w)).count() as f64 / target.len() as f64;
    let pre = part.iter().filter(|w| target.contains(w)).count() as f64 / part.len() as f64;
    (cov, pre)
}

/// The title's grade (0 to 120) and the coverage it came from.
fn title_grade(video_title: &str, artist: &str, title: &str) -> (f64, f64) {
    let target = song_core(title);
    let (first, all) = song_part(video_title, artist);
    let (c1, p1) = likeness(&target, &first);
    let (ca, pa) = likeness(&target, &all);
    let g1 = 70.0 * c1 + 50.0 * p1;
    let ga = 70.0 * ca + 50.0 * pa - 25.0;
    if g1 >= ga { (g1, c1) } else { (ga, ca) }
}

fn names_the_song(video_title: &str, artist: &str, title: &str) -> bool {
    likeness(&song_core(title), &song_part(video_title, artist).0).0 >= 0.99
}

/// How well a video fits the catalog song. The song's name decides; the
/// "Artist - Topic" channel, the artist and the length only break ties.
fn score(c: &Candidate, artist: &str, title: &str, length: u32) -> f64 {
    let n_title = normalize(&c.title);
    let n_channel = normalize(&c.channel);
    let n_artist = normalize(artist);
    let n_target = normalize(title);

    let (mut s, coverage) = title_grade(&c.title, artist, title);
    if coverage < 0.5 {
        s -= 100.0;
    } else if coverage < 0.99 {
        s -= 30.0;
    }
    let right_name = coverage >= 0.99;
    if right_name && n_channel.ends_with(" topic") && n_channel.contains(&n_artist) {
        s += 40.0;
    }
    if !n_artist.is_empty() && n_channel.contains(&n_artist) {
        s += 15.0;
    }
    if !n_artist.is_empty() && n_title.contains(&n_artist) {
        s += 8.0;
    }
    if let (Some(d), true) = (c.length, length > 0) {
        s += match (d as i64 - length as i64).abs() {
            0..=2 => 30.0,
            3..=5 => 22.0,
            6..=10 => 10.0,
            11..=20 => 0.0,
            21..=45 => -15.0,
            _ => -35.0,
        };
    }
    for (pat, penalty) in [
        ("cover", 40.0),
        ("karaoke", 60.0),
        ("instrumental", 30.0),
        ("reaction", 80.0),
        ("reacao", 80.0),
        ("reagindo", 80.0),
        ("tutorial", 50.0),
        ("aula", 40.0),
        ("remix", 20.0),
        ("mashup", 25.0),
        ("8d audio", 30.0),
        ("slowed", 20.0),
        ("sped up", 20.0),
        ("playback", 40.0),
    ] {
        if n_title.contains(pat) && !n_target.contains(pat) {
            s -= penalty;
        }
    }
    let target_live = n_target.contains("ao vivo") || n_target.contains("live");
    let live = n_title.contains("ao vivo") || n_title.contains(" live");
    if live && !target_live {
        s -= 25.0;
    } else if live {
        s += 10.0;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_video_id_of_every_kind_of_link() {
        let id = Some("dQw4w9WgXcQ".to_owned());
        assert_eq!(
            video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=3"),
            id
        );
        assert_eq!(video_id("https://youtu.be/dQw4w9WgXcQ?si=x"), id);
        assert_eq!(
            video_id("https://music.youtube.com/watch?v=dQw4w9WgXcQ"),
            id
        );
        assert_eq!(video_id("https://www.youtube.com/shorts/dQw4w9WgXcQ"), id);
        assert_eq!(
            video_id("https://www.youtube.com/playlist?list=PL123"),
            None
        );
        assert_eq!(video_id("https://www.youtube.com/watch?v=curto"), None);
    }

    #[test]
    fn the_album_in_brackets_does_not_name_the_song() {
        assert!(!names_the_song(
            "Nosso Sentimento - Namoro Escondido ( Grupo Nosso Sentimento Álbum Fora Da Lei Ao Vivo )",
            "Nosso Sentimento",
            "Fora da Lei (Ao Vivo)"
        ));
        assert!(names_the_song(
            "Fora da Lei (Ao Vivo)",
            "Nosso Sentimento",
            "Fora da Lei (Ao Vivo)"
        ));
        assert!(names_the_song(
            "Péricles, Ferrugem - Eu Não Sou De Me Entregar | As Vozes (Vídeo Oficial)",
            "Péricles",
            "Eu Não Sou De Me Entregar (Ao Vivo)"
        ));
        assert!(names_the_song(
            "Racionais Mc's - A Vi\u{301}tima (Letra)",
            "Racionais MC's",
            "A Vítima"
        ));
    }

    #[test]
    fn the_topic_channel_wins_over_a_cover() {
        let topic = Candidate {
            id: "a".into(),
            title: "Human Nature".into(),
            channel: "Michael Jackson - Topic".into(),
            length: Some(246),
        };
        let cover = Candidate {
            id: "b".into(),
            title: "Human Nature - Michael Jackson (cover)".into(),
            channel: "Fulano".into(),
            length: Some(250),
        };
        assert!(
            score(&topic, "Michael Jackson", "Human Nature", 246)
                > score(&cover, "Michael Jackson", "Human Nature", 246)
        );
    }

    /// The whole way, over the internet: a name looked up on Deezer, its
    /// video found, its audio read in Rust and three seconds of it decoded.
    /// `cargo test -p babutela -- --ignored the_whole_way`
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn the_whole_way_from_a_name_to_sound() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;
        let _ = rustls::crypto::ring::default_provider().install_default();
        let found = super::super::catalog::search("Michael Jackson Human Nature")
            .await
            .unwrap();
        let song = &found.tracks[0];
        assert!(song.cover_url.is_some(), "the cover came");
        let link = find_video(&song.artist, &song.title, song.duration)
            .await
            .unwrap();
        let started = std::time::Instant::now();
        let audio = extract(&link).await.unwrap();
        println!(
            "{} → {} ({}, {:?} s) em {:?}",
            song.title,
            link,
            audio.ext,
            audio.duration,
            started.elapsed()
        );
        let (tx, mut rx) = tokio::sync::mpsc::channel(1000);
        let stop = Arc::new(AtomicBool::new(false));
        let play = tokio::spawn(super::super::stream::play(audio, tx, stop.clone(), 0.0));
        let mut samples = 0usize;
        let mut loud = 0f32;
        while samples < 48_000 * 2 * 3 {
            let Some(pcm) = rx.recv().await else { break };
            loud = pcm.samples.iter().fold(loud, |m, s| m.max(s.abs()));
            samples += pcm.samples.len();
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        drop(rx);
        let _ = play.await;
        println!("{samples} amostras, pico {loud:.3}");
        assert!(samples >= 48_000 * 2 * 3, "3 s of sound");
        assert!(loud > 0.05, "not silence");
    }
}
