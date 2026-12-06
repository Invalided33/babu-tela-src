//! The taste of the user's YouTube account, for the music window's "Para
//! você": the songs liked on YouTube (Music) and the mixes YouTube makes
//! for that account from them.
//!
//! It goes through yt-dlp with `--cookies-from-browser`: yt-dlp reads the
//! session of a browser where the user is signed in to YouTube, and only
//! yt-dlp sees it; the app gets back the lists (titles, channels, lengths,
//! video ids) and keeps them in `musica.json`, on this PC only. Nothing of
//! it goes to the Babu Tela server or to anyone in a call.

use std::time::Duration;

use serde_json::Value;
use tokio::process::Command;

use super::catalog::Found;
use super::ytdlp;

/// The browsers tried, in this order, when none was chosen. Chrome and Edge
/// come last: they keep their cookies locked while open (and encrypted for
/// themselves alone since 2024), so yt-dlp often cannot read them.
pub const BROWSERS: &[&str] = &["brave", "firefox", "chrome", "edge", "opera", "vivaldi"];

/// How many liked songs are read, and how long a mix is.
const LIKED_MAX: usize = 300;
const MIX_LEN: usize = 40;

/// One yt-dlp list may take this long.
const TIMEOUT: Duration = Duration::from_secs(90);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The songs liked on YouTube, through `browser`'s session (or the first
/// browser in [`BROWSERS`] whose session works). Returns the browser that
/// worked and the songs, the latest first.
pub async fn liked(browser: Option<&str>) -> Result<(String, Vec<Found>), String> {
    let tools = ytdlp::ensure().await?;
    let url = "https://www.youtube.com/playlist?list=LM";
    let tried: Vec<&str> = match browser {
        Some(b) => vec![b],
        None => BROWSERS.to_vec(),
    };
    let mut last = String::new();
    for b in tried {
        match list(&tools, b, url, LIKED_MAX).await {
            Ok(songs) => return Ok((b.to_owned(), songs)),
            Err(e) => {
                crate::logln!("música: YouTube pelo {b}: {e}");
                last = format!("{}: {e}", pretty(b));
            }
        }
    }
    Err(last)
}

/// The mix YouTube makes for this account from the video `seed_id` (its
/// "Mix" playlist, `RD` + the id), without the seed itself.
pub async fn mix(browser: &str, seed_id: &str) -> Result<Vec<Found>, String> {
    let tools = ytdlp::ensure().await?;
    let url = format!("https://www.youtube.com/watch?v={seed_id}&list=RD{seed_id}");
    let songs = list(&tools, browser, &url, MIX_LEN + 1).await?;
    Ok(songs
        .into_iter()
        .filter(|s| video_id(s).as_deref() != Some(seed_id))
        .take(MIX_LEN)
        .collect())
}

/// The id of a song from YouTube (from its link).
pub fn video_id(song: &Found) -> Option<String> {
    let link = song.link.as_deref()?;
    let at = link.find("v=")? + 2;
    let id: String = link[at..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    (id.len() == 11).then_some(id)
}

/// The browser's name as people write it.
pub fn pretty(browser: &str) -> &'static str {
    match browser {
        "brave" => "Brave",
        "firefox" => "Firefox",
        "chrome" => "Chrome",
        "edge" => "Edge",
        "opera" => "Opera",
        "vivaldi" => "Vivaldi",
        _ => "navegador",
    }
}

/// A playlist read flat (no video opened) through the browser's session.
async fn list(
    tools: &ytdlp::Tools,
    browser: &str,
    url: &str,
    max: usize,
) -> Result<Vec<Found>, String> {
    let mut cmd = Command::new(&tools.yt_dlp);
    cmd.args([
        "--ignore-config",
        "--no-warnings",
        "--flat-playlist",
        "--yes-playlist",
        "--dump-single-json",
        "--socket-timeout",
        "15",
        "--playlist-end",
        &max.to_string(),
        "--cookies-from-browser",
        browser,
        url,
    ]);
    cmd.kill_on_drop(true);
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let child = cmd.spawn().map_err(|e| format!("yt-dlp: {e}"))?;
    let out = tokio::time::timeout(TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| "o YouTube demorou demais".to_owned())?
        .map_err(|e| format!("yt-dlp: {e}"))?;
    if !out.status.success() {
        return Err(explain(&String::from_utf8_lossy(&out.stderr), browser));
    }
    let v: Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("resposta do yt-dlp: {e}"))?;
    let songs = parse_list(&v);
    if songs.is_empty() {
        return Err(
            "a lista veio vazia (a sessão do YouTube neste navegador está aberta?)".to_owned(),
        );
    }
    Ok(songs)
}

/// What a yt-dlp failure means for the user.
fn explain(stderr: &str, browser: &str) -> String {
    let line = stderr
        .lines()
        .find_map(|l| l.trim().strip_prefix("ERROR:"))
        .unwrap_or_else(|| stderr.lines().next().unwrap_or("falhou sem explicar"))
        .trim()
        .to_owned();
    let low = line.to_lowercase();
    if low.contains("could not copy")
        || low.contains("database is locked")
        || low.contains("decrypt")
    {
        format!(
            "não deu para ler a sessão do {} (feche o navegador e tente de novo)",
            pretty(browser)
        )
    } else if low.contains("could not find") {
        format!("o {} não está instalado ou não tem perfil", pretty(browser))
    } else if low.contains("sign in") || low.contains("private") || low.contains("does not exist") {
        format!(
            "o {} não está com o YouTube aberto numa conta",
            pretty(browser)
        )
    } else {
        line
    }
}

/// The songs of a flat playlist from yt-dlp.
fn parse_list(v: &Value) -> Vec<Found> {
    let Some(entries) = v["entries"].as_array() else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|e| {
            let id = e["id"].as_str().filter(|id| id.len() == 11)?;
            let raw_title = e["title"].as_str().unwrap_or_default();
            if raw_title.is_empty()
                || raw_title == "[Private video]"
                || raw_title == "[Deleted video]"
            {
                return None;
            }
            let channel = e["channel"]
                .as_str()
                .or(e["uploader"].as_str())
                .unwrap_or_default();
            let creator = e["creators"][0].as_str();
            let (artist, title) = names(raw_title, channel, creator);
            Some(Found {
                title,
                artist,
                duration: e["duration"]
                    .as_f64()
                    .map(|d| d.round() as u32)
                    .unwrap_or(0),
                cover_url: Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")),
                link: Some(format!("https://www.youtube.com/watch?v={id}")),
                ..Found::default()
            })
        })
        .collect()
}

/// The artist and the song's name from a video: "Artist - Topic" channels
/// (YouTube Music's) say the artist, and "Artist - Song (Official Video)"
/// titles say both.
fn names(title: &str, channel: &str, creator: Option<&str>) -> (String, String) {
    let channel_artist = channel
        .strip_suffix(" - Topic")
        .or_else(|| channel.strip_suffix("VEVO"))
        .or_else(|| channel.strip_suffix(" Official"))
        .unwrap_or(channel)
        .trim()
        .to_owned();
    let topic = channel.ends_with(" - Topic");
    if !topic && let Some((a, t)) = title.split_once(" - ").or_else(|| title.split_once(" – ")) {
        return (a.trim().to_owned(), clean(t));
    }
    let artist = creator.map(str::to_owned).unwrap_or(channel_artist);
    (artist, clean(title))
}

/// A song's name without what videos add: "(Official Video)", "[4K]",
/// "| Lyrics" and the like.
fn clean(title: &str) -> String {
    const NOISE: &[&str] = &[
        "official",
        "oficial",
        "video",
        "vídeo",
        "clipe",
        "lyric",
        "letra",
        "audio",
        "áudio",
        "visualizer",
        "hd",
        "4k",
        "remaster",
        "mv",
        "ao vivo",
    ];
    let mut t = title.split(" | ").next().unwrap_or(title).to_owned();
    loop {
        let trimmed = t.trim_end();
        let close = match trimmed.chars().last() {
            Some(')') => '(',
            Some(']') => '[',
            _ => break,
        };
        let Some(open) = trimmed.rfind(close) else {
            break;
        };
        let inside = trimmed[open..].to_lowercase();
        if !NOISE.iter().any(|n| inside.contains(n)) || open == 0 {
            break;
        }
        t = trimmed[..open].to_owned();
    }
    t.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_topic_channels_and_from_titles() {
        assert_eq!(
            names("Human Nature", "Michael Jackson - Topic", None),
            ("Michael Jackson".into(), "Human Nature".into())
        );
        assert_eq!(
            names(
                "Queen – Bohemian Rhapsody (Official Video Remastered)",
                "Queen Official",
                None
            ),
            ("Queen".into(), "Bohemian Rhapsody".into())
        );
        assert_eq!(
            names(
                "Pós (Ao Vivo) [Clipe Oficial]",
                "FelipeeRodrigo",
                Some("Felipe e Rodrigo")
            ),
            ("Felipe e Rodrigo".into(), "Pós".into())
        );
        assert_eq!(clean("Stay (feat. X)"), "Stay (feat. X)");
    }

    #[test]
    fn a_flat_list_becomes_songs_and_the_seed_id_is_found() {
        let v = serde_json::json!({"entries": [
            {"id": "abcdefghijk", "title": "Song", "channel": "Band - Topic", "duration": 201.0},
            {"id": "short", "title": "x"},
            {"id": "zzzzzzzzzzz", "title": "[Private video]"}
        ]});
        let songs = parse_list(&v);
        assert_eq!(songs.len(), 1);
        assert_eq!(songs[0].artist, "Band");
        assert_eq!(songs[0].duration, 201);
        assert_eq!(video_id(&songs[0]).as_deref(), Some("abcdefghijk"));
    }
}
