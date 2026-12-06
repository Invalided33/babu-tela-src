//! What is the user's own in the music: the songs liked, the playlists
//! made, and what played lately. Kept on this PC only (`musica.json` in
//! the app's folder), never sent anywhere.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::catalog::Found;

/// How many songs the history keeps.
const HISTORY: usize = 100;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MyPlaylist {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub tracks: Vec<Found>,
}

/// An artist of the profile: picked here, or found in what was liked on
/// YouTube.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ProfileArtist {
    /// Deezer's id (0 when Deezer did not know the name).
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub picture_url: Option<String>,
    #[serde(default)]
    pub from_youtube: bool,
}

/// A mix YouTube made for this account, from one of the songs liked there.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Mix {
    /// The song it began from (its artist names the mix).
    pub seed: Found,
    pub tracks: Vec<Found>,
}

/// What came from the YouTube account (read through the browser's session
/// by yt-dlp, which never hands the session to the app).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct YouTube {
    /// The browser whose session works (yt-dlp's name: "brave", ...).
    pub browser: String,
    /// The songs liked on YouTube (Music), the latest first.
    #[serde(default)]
    pub liked: Vec<Found>,
    #[serde(default)]
    pub mixes: Vec<Mix>,
    /// When it was last read (seconds since 1970).
    #[serde(default)]
    pub updated: u64,
}

/// The taste the suggestions start from.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub artists: Vec<ProfileArtist>,
    #[serde(default)]
    pub youtube: Option<YouTube>,
}

impl Profile {
    pub fn has(&self, id: u64) -> bool {
        id > 0 && self.artists.iter().any(|a| a.id == id)
    }

    /// Adds an artist (once). Returns whether it went in.
    pub fn add_artist(&mut self, artist: ProfileArtist) -> bool {
        let same = |a: &ProfileArtist| {
            (artist.id > 0 && a.id == artist.id) || a.name.eq_ignore_ascii_case(&artist.name)
        };
        if let Some(old) = self.artists.iter_mut().find(|a| same(a)) {
            // Picked by hand now: no longer only YouTube's.
            old.from_youtube &= artist.from_youtube;
            return false;
        }
        self.artists.push(artist);
        true
    }

    pub fn remove_artist(&mut self, id: u64, name: &str) {
        self.artists
            .retain(|a| !((id > 0 && a.id == id) || a.name.eq_ignore_ascii_case(name)));
    }

    /// The YouTube account goes, and the artists that came only from it.
    pub fn disconnect_youtube(&mut self) {
        self.youtube = None;
        self.artists.retain(|a| !a.from_youtube);
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Library {
    /// Liked songs, the latest first.
    #[serde(default)]
    pub liked: Vec<Found>,
    #[serde(default)]
    pub playlists: Vec<MyPlaylist>,
    /// What played, the latest first.
    #[serde(default)]
    pub history: VecDeque<Found>,
    #[serde(default)]
    pub profile: Profile,
    /// What was searched lately, the latest first.
    #[serde(default)]
    pub searches: VecDeque<String>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

/// How many searches the list of recent ones keeps.
const SEARCHES: usize = 12;

impl Library {
    /// A search was made: first in the recent ones (once, whatever the
    /// case of its letters).
    pub fn searched(&mut self, query: &str) {
        let q = query.trim();
        if q.is_empty() {
            return;
        }
        self.searches.retain(|s| !s.eq_ignore_ascii_case(q));
        self.searches.push_front(q.to_owned());
        self.searches.truncate(SEARCHES);
    }

    pub fn forget_search(&mut self, query: &str) {
        self.searches.retain(|s| s != query);
    }

    /// The artists followed (those of the profile known to Deezer): id and
    /// name.
    pub fn followed(&self) -> Vec<(u64, String)> {
        self.profile
            .artists
            .iter()
            .filter(|a| a.id > 0)
            .map(|a| (a.id, a.name.clone()))
            .collect()
    }

    /// The library in `path`, or an empty one (a file that does not read
    /// is kept aside as `.ruim`, not lost).
    pub fn load(path: &Path) -> Library {
        let mut lib = match std::fs::read(path) {
            Ok(bytes) => match serde_json::from_slice::<Library>(&bytes) {
                Ok(lib) => lib,
                Err(e) => {
                    crate::logln!("música: biblioteca ilegível ({e}); guardada como .ruim");
                    let _ = std::fs::rename(path, path.with_extension("json.ruim"));
                    Library::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Library::default(),
            Err(e) => {
                crate::logln!("música: biblioteca: {e}");
                Library::default()
            }
        };
        lib.path = Some(path.to_owned());
        lib
    }

    /// Writes it down (a new file, then put in place of the old one).
    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        let tmp = path.with_extension("json.novo");
        let written = serde_json::to_vec_pretty(self)
            .map_err(|e| e.to_string())
            .and_then(|bytes| std::fs::write(&tmp, bytes).map_err(|e| e.to_string()))
            .and_then(|()| std::fs::rename(&tmp, path).map_err(|e| e.to_string()));
        if let Err(e) = written {
            crate::logln!("música: não deu para salvar a biblioteca: {e}");
        }
    }

    pub fn is_liked(&self, song: &Found) -> bool {
        let key = song.key();
        self.liked.iter().any(|s| s.key() == key)
    }

    /// Likes the song, or takes the like back. Returns whether it is liked
    /// now.
    pub fn toggle_like(&mut self, song: &Found) -> bool {
        let key = song.key();
        if let Some(i) = self.liked.iter().position(|s| s.key() == key) {
            self.liked.remove(i);
            false
        } else {
            self.liked.insert(0, song.clone());
            true
        }
    }

    /// A song began: first in the history (once).
    pub fn played(&mut self, song: &Found) {
        let key = song.key();
        self.history.retain(|s| s.key() != key);
        self.history.push_front(song.clone());
        self.history.truncate(HISTORY);
    }

    /// The artists the suggestions start from, the most telling first:
    /// those picked, those of YouTube, then the most liked and played here.
    /// Deezer ids and names, without repeats.
    pub fn seeds(&self, max: usize) -> Vec<(u64, String)> {
        let mut out: Vec<(u64, String)> = Vec::new();
        let push = |id: u64, name: &str, out: &mut Vec<(u64, String)>| {
            if name.is_empty()
                || out
                    .iter()
                    .any(|(i, n)| (id > 0 && *i == id) || n.eq_ignore_ascii_case(name))
            {
                return;
            }
            out.push((id, name.to_owned()));
        };
        for a in self.profile.artists.iter().filter(|a| !a.from_youtube) {
            push(a.id, &a.name, &mut out);
        }
        for a in self.profile.artists.iter().filter(|a| a.from_youtube) {
            push(a.id, &a.name, &mut out);
        }
        let mut counts: Vec<(u64, String, usize)> = Vec::new();
        for s in self
            .liked
            .iter()
            .chain(self.liked.iter())
            .chain(self.history.iter())
        {
            if s.artist.is_empty() {
                continue;
            }
            match counts
                .iter_mut()
                .find(|c| c.1.eq_ignore_ascii_case(&s.artist))
            {
                Some(c) => {
                    c.2 += 1;
                    if c.0 == 0 {
                        c.0 = s.artist_id;
                    }
                }
                None => counts.push((s.artist_id, s.artist.clone(), 1)),
            }
        }
        counts.sort_by_key(|c| std::cmp::Reverse(c.2));
        for (id, name, _) in counts {
            push(id, &name, &mut out);
        }
        out.truncate(max);
        out
    }

    /// A new playlist, empty. Returns its id.
    pub fn new_playlist(&mut self, name: &str) -> u64 {
        let id = self.playlists.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        let name = name.trim();
        let name = if name.is_empty() {
            format!("Playlist {id}")
        } else {
            name.to_owned()
        };
        self.playlists.push(MyPlaylist {
            id,
            name,
            tracks: Vec::new(),
        });
        id
    }

    pub fn playlist(&self, id: u64) -> Option<&MyPlaylist> {
        self.playlists.iter().find(|p| p.id == id)
    }

    pub fn rename_playlist(&mut self, id: u64, name: &str) {
        if let Some(p) = self.playlists.iter_mut().find(|p| p.id == id)
            && !name.trim().is_empty()
        {
            p.name = name.trim().to_owned();
        }
    }

    pub fn delete_playlist(&mut self, id: u64) {
        self.playlists.retain(|p| p.id != id);
    }

    /// Adds songs to a playlist (those already in it are not doubled).
    /// Returns how many went in.
    pub fn add_to_playlist(&mut self, id: u64, songs: &[Found]) -> usize {
        let Some(p) = self.playlists.iter_mut().find(|p| p.id == id) else {
            return 0;
        };
        let mut added = 0;
        for song in songs {
            let key = song.key();
            if !p.tracks.iter().any(|s| s.key() == key) {
                p.tracks.push(song.clone());
                added += 1;
            }
        }
        added
    }

    pub fn remove_from_playlist(&mut self, id: u64, index: usize) {
        if let Some(p) = self.playlists.iter_mut().find(|p| p.id == id)
            && index < p.tracks.len()
        {
            p.tracks.remove(index);
        }
    }

    /// Moves a playlist's song one place up (`up`) or down.
    pub fn move_in_playlist(&mut self, id: u64, index: usize, up: bool) {
        if let Some(p) = self.playlists.iter_mut().find(|p| p.id == id) {
            let to = if up {
                index.checked_sub(1)
            } else {
                Some(index + 1)
            };
            if let Some(to) = to
                && to < p.tracks.len()
                && index < p.tracks.len()
            {
                p.tracks.swap(index, to);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: u64) -> Found {
        Found {
            title: format!("s{id}"),
            artist: "a".into(),
            id,
            ..Found::default()
        }
    }

    #[test]
    fn recent_searches_keep_the_latest_once() {
        let mut l = Library::default();
        for q in ["anitta", " Matuê ", "", "ANITTA"] {
            l.searched(q);
        }
        assert_eq!(l.searches, ["ANITTA", "Matuê"]);
        for i in 0..20 {
            l.searched(&format!("q{i}"));
        }
        assert_eq!(l.searches.len(), SEARCHES);
        assert_eq!(l.searches[0], "q19");
        l.forget_search("q19");
        assert_eq!(l.searches[0], "q18");
        // An old file, with no searches in it, still reads.
        let old: Library = serde_json::from_str(r#"{"liked":[]}"#).unwrap();
        assert!(old.searches.is_empty());
    }

    #[test]
    fn likes_playlists_and_history_go_and_come_back() {
        let dir = std::env::temp_dir().join(format!("babutela-lib-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("musica.json");
        let mut lib = Library::load(&path);
        assert!(lib.toggle_like(&song(1)));
        assert!(lib.is_liked(&song(1)));
        let id = lib.new_playlist("  Festa ");
        assert_eq!(lib.add_to_playlist(id, &[song(1), song(2), song(1)]), 2);
        lib.move_in_playlist(id, 1, true);
        assert_eq!(lib.playlist(id).unwrap().tracks[0].id, 2);
        for i in 0..150 {
            lib.played(&song(i));
        }
        lib.played(&song(3));
        assert_eq!(lib.history.len(), HISTORY);
        assert_eq!(lib.history[0].id, 3);
        lib.save();

        let back = Library::load(&path);
        assert!(back.is_liked(&song(1)));
        assert_eq!(back.playlist(id).unwrap().name, "Festa");
        assert_eq!(back.playlist(id).unwrap().tracks.len(), 2);
        assert_eq!(back.history.len(), HISTORY);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_profile_picks_come_first_and_youtube_ones_go_with_it() {
        let mut lib = Library::default();
        lib.played(&song(1));
        let artist = |id: u64, name: &str, yt: bool| ProfileArtist {
            id,
            name: name.into(),
            picture_url: None,
            from_youtube: yt,
        };
        assert!(lib.profile.add_artist(artist(9, "Yt", true)));
        assert!(lib.profile.add_artist(artist(7, "Mine", false)));
        assert!(!lib.profile.add_artist(artist(7, "mine", false)));
        let seeds: Vec<String> = lib.seeds(10).into_iter().map(|s| s.1).collect();
        assert_eq!(seeds, ["Mine", "Yt", "a"]);
        lib.profile.youtube = Some(YouTube::default());
        lib.profile.disconnect_youtube();
        assert!(lib.profile.youtube.is_none());
        assert_eq!(lib.profile.artists.len(), 1);
    }
}
