//! Music in the call: anyone pastes a YouTube or SoundCloud link, the
//! person who added it DJs (their app pulls the audio off the web with
//! yt-dlp and sends it to everyone through the same track screen share
//! sound rides on), the queue is kept in sync over the "controle" data
//! channel. The DJ hands off automatically when they leave the call.
//!
//! No server is involved: the song itself goes peer to peer, encrypted end
//! to end along with the voice.
//!
//! Two volumes: the queue's, for everyone (the DJ turns the song down
//! before it goes out, `m-volume`), and each one's own, on this PC only
//! (the speaker turns down the DJ's sound, voice/audio.rs `music_volume`).

pub mod catalog;
pub mod extractor;
pub mod innertube;
pub mod library;
pub mod queue;
pub mod stream;
pub mod youtube;
pub mod ytdlp;

use std::sync::Arc;
use std::sync::atomic::{
    AtomicBool, AtomicI64, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering,
};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use std::collections::{HashMap, VecDeque};

use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;

pub use self::queue::{DjAction, Item, Queue, State, View, handles};
pub use self::stream::Pcm;

/// A control-channel message about music, with its destination: `to` is
/// `None` for everyone in the call and `Some(uid)` for one person (an
/// `m-state` to a late joiner).
#[derive(Clone, Debug)]
pub struct Outgoing {
    pub to: Option<i64>,
    pub msg: Value,
}

/// The music feature's shared state. Owned by `Core`; `Voice` wires it to
/// the call when one joins and clears it on leave. Methods are safe to call
/// outside a call: they do nothing until a call activates it.
pub struct Music {
    queue: Arc<Queue>,
    rt: tokio::runtime::Handle,
    toast: Arc<dyn Fn(String) + Send + Sync>,

    /// Who this PC is in the call, so the Queue can tell whether this one
    /// should play.
    me: AtomicI64,

    /// How the Control channel broadcasts an `Outgoing` to everyone (or to
    /// one person). Set when a call starts; cleared when it ends.
    outgoing: Mutex<Option<UnboundedSender<Outgoing>>>,

    /// The screen audio pipeline the music encoder writes Opus packets
    /// into (same track screen share sound uses: on the receive side the
    /// listeners cannot tell music from a game's sound). Set when a call
    /// starts; cleared when it ends.
    screen_packets: Mutex<Option<Arc<crate::voice::audio::ScreenSound>>>,

    /// How to tell the call to add the screen audio track to each peer
    /// (`Cmd::ScreenAudio(true)` when music starts).
    cmds: Mutex<Option<UnboundedSender<crate::voice::rtc::Cmd>>>,

    /// The call's shared audio state. The music player pushes the decoded
    /// PCM into `screen_peer(me)` so the DJ hears the song too (there is
    /// no Windows playback in the middle, and the remote peers get it
    /// through `screen_packets`, not through this). The speaker learns
    /// from it whose sound is the music (`music_from`).
    audio: Mutex<Option<Arc<crate::voice::audio::AudioShared>>>,

    /// A background task that watches the queue and starts or stops the
    /// local player when the DJ changes.
    dj: Mutex<Option<DjState>>,

    /// What the first `extract()` found for each song added by this app,
    /// kept so the DJ task does not run yt-dlp a second time to get the
    /// same thing. Cleared on deactivate and whenever the song it refers
    /// to is skipped or ends.
    cached: Mutex<HashMap<String, extractor::Extracted>>,

    /// Bumped whenever anything the UI shows may have changed.
    generation: AtomicU64,

    /// Bumped as each call starts and ends: a song still being read when
    /// its call ended goes nowhere.
    call: AtomicU64,

    /// Links being read now (several can be, each its own yt-dlp).
    extracting: AtomicUsize,

    /// Links pasted go into the queue in the order they were pasted, even
    /// when a later one is read first: each takes a number, and waits for
    /// `order` to reach it.
    tickets: AtomicU64,
    order: tokio::sync::watch::Sender<u64>,

    /// How long the last song added here took (for the tests' report).
    timing: Mutex<Timing>,

    /// The catalog's pages the music window showed (Home, a search, an
    /// artist, an album, a playlist), kept while the app is open.
    pages: Mutex<HashMap<Page, PageState>>,
    /// The liked songs, the playlists made here and the history.
    library: Mutex<library::Library>,
    /// Its changes so far, and the last one written down.
    library_edits: AtomicU64,
    library_saved: Arc<Mutex<u64>>,
    /// `Repeat` as a number: what happens when a song ends.
    repeat: AtomicU8,
    /// The next song is picked at random from what comes next.
    shuffle: AtomicBool,
    /// The songs that played before this one, for "Anterior".
    back: Mutex<Vec<catalog::Found>>,
    /// Where the next start of a song begins (a seek): its id and second.
    seek_from: Mutex<Option<(String, f64)>>,
    /// The next skip of the song playing now does not go to `back` (it is
    /// "Anterior" taking its place).
    quiet_skip: AtomicBool,
    /// Reading the YouTube account (liked songs, mixes) now.
    youtube_busy: AtomicBool,
    /// Why the last reading of the YouTube account failed.
    youtube_error: Mutex<Option<String>>,
    /// The mixes were checked for age once since the app opened.
    mixes_checked: AtomicBool,
    /// The covers shown lately, by address (MAX_COVERS at most).
    covers: Mutex<Covers>,
    /// The artists suggested for what is typed in the music window's field.
    suggest: Mutex<Suggest>,
    /// Where the music plays out of a call (the cues' output, sounds.rs).
    sounds: Option<Arc<crate::sounds::Sounds>>,
    /// "Só para mim", 0 to 2, as f32 bits: how loud music plays here.
    personal: AtomicU32,
    /// When the queue is about to run out, a song like the last one goes
    /// in (Deezer's radio of its artist), as in a playlist.
    autoplay: AtomicBool,
    radio_busy: AtomicBool,
    /// "artist - title" of the songs played lately, so the radio does not
    /// bring them again.
    played: Mutex<VecDeque<String>>,
    ctx: egui::Context,
}

/// Who adds the songs out of a call: this PC alone, for its own ears.
const SOLO: i64 = -1;

/// The most covers kept at once. Each is a texture of 220 px (some 190
/// KB): more than a page of the music window shows, and browsing for an
/// afternoon no longer piles up hundreds of megabytes of them.
const MAX_COVERS: usize = 240;

/// A cover shown in the music window: its texture (None while it comes,
/// or when it did not), and when it was last asked for.
struct Cover {
    texture: Option<egui::TextureHandle>,
    shown: u64,
}

#[derive(Default)]
struct Covers {
    by_url: HashMap<String, Cover>,
    /// Asks so far: the clock `Cover::shown` counts on.
    asks: u64,
}

impl Covers {
    /// Past MAX_COVERS, the ones not asked for the longest go, down to
    /// three quarters (so this runs once in a while, not on every ask).
    fn trim(&mut self) {
        if self.by_url.len() <= MAX_COVERS {
            return;
        }
        let mut ages: Vec<(u64, String)> = self
            .by_url
            .iter()
            .map(|(url, c)| (c.shown, url.clone()))
            .collect();
        ages.sort_unstable();
        let extra = self.by_url.len() - MAX_COVERS * 3 / 4;
        for (_, url) in ages.into_iter().take(extra) {
            self.by_url.remove(&url);
        }
    }
}

/// The artists suggested while typing, for the music window's field.
#[derive(Clone, Default)]
pub struct Suggest {
    /// What they were asked for.
    pub query: String,
    pub artists: Vec<catalog::Artist>,
    pub tracks: Vec<catalog::Found>,
    pub albums: Vec<catalog::Album>,
    turn: u64,
}

/// A page of the catalog the music window shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Home,
    Search(String),
    Artist(u64),
    Album(u64),
    Playlist(u64),
    /// The suggestions from the profile (the number tells the profile's
    /// artists apart: another profile, another page).
    ForYou(u64),
    /// Every style of music.
    Genres,
    Genre(u64),
    /// The new albums of the artists followed (the number tells the
    /// followed apart, as in `ForYou`).
    Releases(u64),
    /// A song's words: artist, title, album, seconds.
    Lyrics(String, String, String, u32),
}

/// What a page brought.
#[derive(Clone)]
pub enum Loaded {
    Home(Arc<catalog::Home>),
    Search(Arc<catalog::Results>),
    Artist(Arc<catalog::ArtistPage>),
    Album(Arc<catalog::AlbumPage>),
    Playlist(Arc<catalog::PlaylistPage>),
    ForYou(Arc<catalog::ForYou>),
    Genres(Arc<Vec<catalog::Genre>>),
    Genre(Arc<catalog::GenrePage>),
    Releases(Arc<Vec<catalog::Album>>),
    Lyrics(Arc<Option<catalog::Lyrics>>),
}

impl Page {
    /// The page of a song's words.
    pub fn lyrics_of(song: &catalog::Found) -> Page {
        Page::Lyrics(
            song.artist.clone(),
            song.title.clone(),
            song.album.clone(),
            song.duration,
        )
    }
}

/// A page as the window draws it: coming, failed, or here.
#[derive(Clone, Default)]
pub struct PageState {
    pub busy: bool,
    pub error: Option<String>,
    pub data: Option<Loaded>,
}

/// What happens when a song ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    /// The next one plays (or the radio's).
    Off,
    /// It goes to the end of the queue again.
    All,
    /// It plays again.
    One,
}

/// Where a song added goes in the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// At the end.
    End,
    /// Right after the song playing now.
    Next,
    /// In place of the song playing now.
    Now,
}

/// A song from the catalog in the queue: its address says what to look up
/// on YouTube when it is about to play (`Music::extracted_for`).
const CATALOG: &str = "babutela-busca:";

/// Where a song added on this PC comes from.
enum Source {
    /// A pasted link.
    Link(String),
    /// A song picked in the search: its YouTube video is looked up first,
    /// and the queue shows the catalog's title and artist.
    Found(catalog::Found),
}

/// How long the last song added on this PC took, in milliseconds from the
/// link pasted: until everyone had it in their queue, and until it played.
#[derive(Clone, Copy, Debug, Default)]
struct Timing {
    pasted: Option<Instant>,
    queued_ms: Option<f64>,
    playing_ms: Option<f64>,
    fast: Option<bool>,
}

/// What the local player holds while the DJ is this PC.
struct DjState {
    /// Out of a call: where the song is heard (None in a call, where it
    /// goes out as the screen's sound).
    feed: Option<Arc<crate::media::output::Feed>>,
    item_id: String,
    stop: Arc<AtomicBool>,
    /// Set to true while the song is paused: the player task sleeps on it
    /// (no `yt-dlp` is run again, nothing is lost), and clearing it picks
    /// playback up where it stopped.
    paused: Arc<AtomicBool>,
    handle: tokio::task::JoinHandle<()>,
}

impl Music {
    pub fn new(
        rt: tokio::runtime::Handle,
        toast: Arc<dyn Fn(String) + Send + Sync>,
        ctx: egui::Context,
        sounds: Option<Arc<crate::sounds::Sounds>>,
    ) -> Arc<Music> {
        Arc::new(Music {
            queue: Queue::new(),
            rt,
            toast,
            me: AtomicI64::new(0),
            outgoing: Mutex::new(None),
            screen_packets: Mutex::new(None),
            cmds: Mutex::new(None),
            audio: Mutex::new(None),
            dj: Mutex::new(None),
            cached: Mutex::new(HashMap::new()),
            generation: AtomicU64::new(0),
            call: AtomicU64::new(0),
            extracting: AtomicUsize::new(0),
            tickets: AtomicU64::new(0),
            order: tokio::sync::watch::Sender::new(0),
            timing: Mutex::new(Timing::default()),
            pages: Mutex::new(HashMap::new()),
            library: Mutex::new(library::Library::default()),
            library_edits: AtomicU64::new(0),
            library_saved: Arc::new(Mutex::new(0)),
            repeat: AtomicU8::new(0),
            shuffle: AtomicBool::new(false),
            back: Mutex::new(Vec::new()),
            seek_from: Mutex::new(None),
            quiet_skip: AtomicBool::new(false),
            youtube_busy: AtomicBool::new(false),
            youtube_error: Mutex::new(None),
            mixes_checked: AtomicBool::new(false),
            covers: Mutex::new(Covers::default()),
            suggest: Mutex::new(Suggest::default()),
            sounds,
            personal: AtomicU32::new(1.0f32.to_bits()),
            autoplay: AtomicBool::new(true),
            radio_busy: AtomicBool::new(false),
            played: Mutex::new(VecDeque::new()),
            ctx,
        })
    }

    /// Who this PC is for the queue: its uid in a call, `SOLO` out of one.
    fn who(&self) -> i64 {
        match self.me.load(Ordering::Relaxed) {
            0 => SOLO,
            me => me,
        }
    }

    /// Whether the music plays only here (out of a call).
    pub fn solo(&self) -> bool {
        self.me.load(Ordering::Relaxed) == 0
    }

    fn personal(&self) -> f32 {
        f32::from_bits(self.personal.load(Ordering::Relaxed))
    }

    /// "Só para mim": how loud music plays on this PC, 0 to 2. Out of a
    /// call it is the only volume; the player follows at once.
    pub fn set_personal_volume(&self, volume: f32) {
        let volume = volume.clamp(0.0, 2.0);
        self.personal.store(volume.to_bits(), Ordering::Relaxed);
        if let Some(state) = &*self.dj.lock().unwrap_or_else(PoisonError::into_inner)
            && let Some(feed) = &state.feed
        {
            feed.set_volume(volume / 2.0);
        }
    }

    pub fn autoplay(&self) -> bool {
        self.autoplay.load(Ordering::Relaxed)
    }

    pub fn set_autoplay(self: &Arc<Music>, on: bool) {
        self.autoplay.store(on, Ordering::Relaxed);
        // Turned on with one song left: the next one comes now.
        if on && let Some(item) = self.queue.now_playing() {
            self.radio_next(&item);
        }
        self.ctx.request_repaint();
    }

    /// Artists for what is typed in the field, after a short pause in the
    /// typing (one ask per pause, not per key).
    pub fn suggest(self: &Arc<Music>, text: &str) {
        let query = text.trim().to_owned();
        let turn = {
            let mut s = self.suggest.lock().unwrap_or_else(PoisonError::into_inner);
            if s.query == query {
                return;
            }
            s.query = query.clone();
            s.turn += 1;
            if query.chars().count() < 2 || extractor::classify(&query).is_some() {
                s.artists.clear();
                s.tracks.clear();
                s.albums.clear();
                return;
            }
            s.turn
        };
        let this = self.clone();
        self.rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if this
                .suggest
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .turn
                != turn
            {
                return; // more was typed meanwhile
            }
            let found = catalog::suggestions(&query).await;
            let mut s = this.suggest.lock().unwrap_or_else(PoisonError::into_inner);
            if s.turn != turn {
                return;
            }
            match found {
                Ok(f) => {
                    s.artists = f.artists;
                    s.tracks = f.tracks;
                    s.albums = f.albums;
                }
                Err(e) => {
                    crate::logln!("música: sugestões: {e}");
                    s.artists.clear();
                    s.tracks.clear();
                    s.albums.clear();
                }
            }
            drop(s);
            this.ctx.request_repaint();
        });
    }

    pub fn suggest_view(&self) -> Suggest {
        self.suggest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// How many links are being read now, so the UI can say "Buscando…".
    pub fn extracting(&self) -> usize {
        self.extracting.load(Ordering::Relaxed)
    }

    pub fn now_playing(&self) -> Option<Item> {
        self.queue.now_playing()
    }

    pub fn view(&self) -> View {
        self.queue.view()
    }

    /// The music window opened: the programs that read the links get ready
    /// meanwhile (downloaded the first time), so the first link pasted does
    /// not wait for them.
    pub fn prepare(&self) {
        ytdlp::prewarm(&self.rt);
    }

    /// Called by Voice when the local user joins a call. The music module
    /// uses `outgoing` to post control messages to peers, encodes the
    /// decoded music to Opus through `screen_packets` (the screen's one
    /// sound, mixed with the PC's while a screen is shared), asks
    /// the call to turn on the screen audio track with `cmds`, and
    /// pushes the same PCM into `audio.screen_peer(me)` so the DJ hears
    /// what everyone else hears.
    pub fn activate(
        self: &Arc<Music>,
        me: i64,
        outgoing: UnboundedSender<Outgoing>,
        screen_packets: Arc<crate::voice::audio::ScreenSound>,
        cmds: UnboundedSender<crate::voice::rtc::Cmd>,
        audio: Arc<crate::voice::audio::AudioShared>,
    ) {
        // What played here alone stops: the call has a queue of its own.
        self.stop_dj();
        self.cached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.queue.clear();
        self.call.fetch_add(1, Ordering::SeqCst);
        self.me.store(me, Ordering::Relaxed);
        *self.outgoing.lock().unwrap_or_else(PoisonError::into_inner) = Some(outgoing);
        *self
            .screen_packets
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(screen_packets);
        *self.cmds.lock().unwrap_or_else(PoisonError::into_inner) = Some(cmds);
        audio.music_from.store(0, Ordering::Relaxed);
        *self.audio.lock().unwrap_or_else(PoisonError::into_inner) = Some(audio);
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.ctx.request_repaint();
    }

    /// Called by Voice when the user leaves the call: the queue is cleared,
    /// the DJ task (if any) is cancelled, and nothing new is posted.
    pub fn deactivate(self: &Arc<Music>) {
        self.call.fetch_add(1, Ordering::SeqCst);
        self.me.store(0, Ordering::Relaxed);
        *self.outgoing.lock().unwrap_or_else(PoisonError::into_inner) = None;
        *self
            .screen_packets
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        *self.cmds.lock().unwrap_or_else(PoisonError::into_inner) = None;
        if let Some(audio) = self
            .audio
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            audio.music_from.store(0, Ordering::Relaxed);
        }
        self.stop_dj();
        self.cached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.queue.clear();
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.ctx.request_repaint();
    }

    /// The members list from a call sync changed: hand the DJ over if the
    /// current one left, and send a snapshot to anyone new (handled by the
    /// caller through `snapshot_for`).
    pub fn set_members(self: &Arc<Music>, members: &[i64]) {
        let changed = self.queue.set_members(members);
        if changed {
            self.sync_dj();
        }
    }

    /// `m-state` for someone who just joined (sent to one person), when
    /// there is anything to tell: songs, or a volume turned down.
    pub fn snapshot(&self) -> Option<Value> {
        self.queue
            .worth_telling()
            .then(|| self.queue.snapshot_message())
    }

    /// A music message arrived from someone else: apply it, and update the
    /// DJ player if the queue head changed.
    pub fn arrived(self: &Arc<Music>, _uid: i64, msg: &Value) {
        let head_before = self.queue.now_playing().map(|i| i.id);
        if self.queue.apply(msg) {
            match msg["t"].as_str() {
                // Someone moved the song along: its DJ starts it there.
                Some("m-seek") => {
                    if let (Some(now), Some(at)) = (self.queue.now_playing(), msg["at"].as_f64())
                        && now.by == self.who()
                    {
                        // Where the queue put it, a time it takes.
                        self.restart_at(&now.id, queue::song_time(at).as_secs_f64());
                    }
                }
                Some("m-start") => {
                    if let Some(now) = self.queue.now_playing()
                        && msg["at"].as_f64().unwrap_or(0.0) == 0.0
                    {
                        self.remember(&now);
                    }
                }
                _ => {}
            }
            if let Some(gone) = head_before
                && self.queue.now_playing().map(|i| i.id).as_ref() != Some(&gone)
            {
                self.cached
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&gone);
            }
            self.sync_dj();
            self.ctx.request_repaint();
        }
    }

    /// Pastes a link in: validates it, runs yt-dlp, and posts the song to
    /// everyone (and adds it locally). Several links can be read at once;
    /// they go into the queue in the order they were pasted.
    pub fn add_url(self: &Arc<Music>, url: String, by_name: String) {
        if extractor::classify(&url).is_none() {
            (self.toast)(crate::t!("music.only_links").into());
            return;
        }
        self.add(Source::Link(url), by_name);
    }

    /// Puts songs from the catalog (or the library) in the queue at once,
    /// in their order: at the end, next, or in place of the one playing.
    /// Their videos are looked up when each is about to play.
    pub fn play_many(self: &Arc<Music>, songs: Vec<catalog::Found>, place: Place, by_name: String) {
        if songs.is_empty() {
            return;
        }
        let items: Vec<Item> = songs.iter().map(|f| self.item_of(f, &by_name)).collect();
        let head = self.queue.now_playing();
        match (place, head) {
            (Place::End, _) | (_, None) => {
                for item in items {
                    self.post(item, None, Place::End);
                }
            }
            (Place::Next | Place::Now, Some(head)) => {
                // Each goes right after the one playing: the last first.
                for item in items.into_iter().rev() {
                    self.post(item, None, Place::Next);
                }
                if place == Place::Now {
                    self.skip(&head.id);
                }
            }
        }
    }

    /// The song as the queue keeps it, its video looked up later.
    fn item_of(&self, f: &catalog::Found, by_name: &str) -> Item {
        let me = self.who();
        Item {
            id: format!("{}-{:016x}", me, rand_id()),
            url: match &f.link {
                Some(link) => link.clone(),
                None => format!("{CATALOG}{}", serde_json::to_string(f).unwrap_or_default()),
            },
            title: f.title.clone(),
            uploader: Some(f.artist.clone()).filter(|a| !a.is_empty()),
            duration: (f.duration > 0).then_some(f.duration),
            service: "YouTube".to_owned(),
            by: me,
            by_name: by_name.to_owned(),
            cover: f.cover_url.clone(),
        }
    }

    /// The song of a queue item, as the catalog and the library know it.
    pub fn found_of(item: &Item) -> catalog::Found {
        if let Some(json) = item.url.strip_prefix(CATALOG)
            && let Ok(f) = serde_json::from_str::<catalog::Found>(json)
        {
            return f;
        }
        catalog::Found {
            title: item.title.clone(),
            artist: artist_of(item),
            duration: item.duration.unwrap_or(0),
            cover_url: item.cover.clone(),
            link: Some(item.url.clone()),
            ..catalog::Found::default()
        }
    }

    fn add(self: &Arc<Music>, source: Source, by_name: String) {
        let me = self.who();
        // A song from the catalog goes in at once; its video is looked up
        // when it is about to play.
        let source = match source {
            Source::Found(f) => {
                let item = self.item_of(&f, &by_name);
                self.post(item, None, Place::End);
                return;
            }
            link => link,
        };
        let call = self.call.load(Ordering::SeqCst);
        let ticket = self.tickets.fetch_add(1, Ordering::SeqCst);
        let pasted = Instant::now();
        self.extracting.fetch_add(1, Ordering::Relaxed);
        self.ctx.request_repaint();
        let this = self.clone();
        self.rt.spawn(async move {
            let read = match source {
                Source::Link(url) => this.read_song(url, by_name, me).await,
                Source::Found(_) => Err(String::new()),
            };
            // The ones pasted before go in first.
            let mut turn = this.order.subscribe();
            let _ = turn.wait_for(|next| *next >= ticket).await;
            this.extracting.fetch_sub(1, Ordering::Relaxed);
            match read {
                // The call this was pasted in is over: it goes nowhere.
                Ok(_) if this.call.load(Ordering::SeqCst) != call => {}
                Ok((item, extracted)) => {
                    {
                        let mut t = this.timing.lock().unwrap_or_else(PoisonError::into_inner);
                        *t = Timing {
                            pasted: Some(pasted),
                            queued_ms: Some(pasted.elapsed().as_secs_f64() * 1000.0),
                            playing_ms: None,
                            fast: Some(extracted.fast),
                        };
                    }
                    this.post(item, Some(extracted), Place::End);
                }
                Err(e) => (this.toast)(crate::tf!("music.read_failed", e = e)),
            }
            this.order
                .send_modify(|next| *next = (*next).max(ticket + 1));
            this.ctx.request_repaint();
        });
    }

    /// Runs yt-dlp on `url`: the song as the queue shows it, and what to
    /// play it from.
    async fn read_song(
        self: &Arc<Music>,
        url: String,
        by_name: String,
        me: i64,
    ) -> Result<(Item, extractor::Extracted), String> {
        let extracted = extractor::extract(&url).await?;
        // A YouTube video's picture, until a cover takes its place.
        let cover = match extracted.service {
            extractor::Service::YouTube => innertube::video_id(&url)
                .map(|id| format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")),
            _ => None,
        };
        let item = Item {
            id: format!("{}-{:016x}", me, rand_id()),
            url,
            title: extracted.title.clone(),
            uploader: extracted.uploader.clone(),
            duration: extracted.duration,
            service: extracted.service.pretty().to_owned(),
            by: me,
            by_name,
            cover,
        };
        Ok((item, extracted))
    }

    /// The page of suggestions for the profile as it is now.
    pub fn for_you_page(&self) -> Page {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.with_library(|l| l.seeds(10)).hash(&mut h);
        Page::ForYou(h.finish())
    }

    /// Adds an artist to the profile (picked here).
    pub fn add_to_profile(&self, artist: &catalog::Artist) {
        let added = self.edit_library(|l| {
            l.profile.add_artist(library::ProfileArtist {
                id: artist.id,
                name: artist.name.clone(),
                picture_url: artist.picture_url.clone(),
                from_youtube: false,
            })
        });
        if added {
            (self.toast)(crate::tf!("music.profile_added", name = artist.name));
        }
    }

    pub fn remove_from_profile(&self, id: u64, name: &str) {
        self.edit_library(|l| l.profile.remove_artist(id, name));
    }

    pub fn youtube_busy(&self) -> bool {
        self.youtube_busy.load(Ordering::SeqCst)
    }

    pub fn youtube_error(&self) -> Option<String> {
        self.youtube_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// "Conectar YouTube" / "Atualizar": reads the songs liked on YouTube
    /// through the browser's session (yt-dlp's), the artists most liked
    /// there go in the profile, and YouTube's mixes for the account are
    /// read from the latest of them.
    pub fn connect_youtube(self: &Arc<Music>, browser: Option<String>, quiet: bool) {
        if self.youtube_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        *self
            .youtube_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        self.ctx.request_repaint();
        let this = self.clone();
        self.rt.spawn(async move {
            let read = this.read_youtube(browser).await;
            this.youtube_busy.store(false, Ordering::SeqCst);
            match read {
                Ok((songs, artists, browser)) => {
                    if !quiet {
                        (this.toast)(crate::tf!(
                            "music.youtube_connected",
                            n = songs,
                            a = artists,
                            b = youtube::pretty(&browser)
                        ));
                    }
                }
                Err(e) => {
                    crate::logln!("música: YouTube: {e}");
                    if !quiet {
                        (this.toast)(crate::tf!("music.youtube_failed", e = e));
                    }
                    *this
                        .youtube_error
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = Some(e);
                }
            }
            this.ctx.request_repaint();
        });
    }

    /// Once a session, mixes older than a day are read again.
    pub fn refresh_youtube_if_old(self: &Arc<Music>) {
        if self.mixes_checked.swap(true, Ordering::SeqCst) {
            return;
        }
        let old = self.with_library(|l| {
            l.profile
                .youtube
                .as_ref()
                .filter(|y| now_secs().saturating_sub(y.updated) > 20 * 3600)
                .map(|y| y.browser.clone())
        });
        if let Some(browser) = old {
            self.connect_youtube(Some(browser), true);
        }
    }

    pub fn disconnect_youtube(&self) {
        self.edit_library(|l| l.profile.disconnect_youtube());
        *self
            .youtube_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }

    async fn read_youtube(
        self: &Arc<Music>,
        browser: Option<String>,
    ) -> Result<(usize, usize, String), String> {
        let (browser, liked) = youtube::liked(browser.as_deref()).await?;
        // The artists most liked there, as Deezer knows them.
        let mut counts: Vec<(String, usize)> = Vec::new();
        for s in &liked {
            if s.artist.is_empty() {
                continue;
            }
            match counts
                .iter_mut()
                .find(|c| c.0.eq_ignore_ascii_case(&s.artist))
            {
                Some(c) => c.1 += 1,
                None => counts.push((s.artist.clone(), 1)),
            }
        }
        counts.sort_by_key(|c| std::cmp::Reverse(c.1));
        let lookups: Vec<_> = counts
            .into_iter()
            .take(15)
            .map(|(name, _)| {
                tokio::spawn(async move {
                    let found = catalog::artists(&name).await.ok()?;
                    found
                        .into_iter()
                        .find(|a| a.name.eq_ignore_ascii_case(name.trim()))
                })
            })
            .collect();
        let mut artists = Vec::new();
        for l in lookups {
            if let Ok(Some(a)) = l.await {
                artists.push(library::ProfileArtist {
                    id: a.id,
                    name: a.name,
                    picture_url: a.picture_url,
                    from_youtube: true,
                });
            }
        }
        // YouTube's mixes, from the latest liked songs of different artists.
        let mut seeds: Vec<catalog::Found> = Vec::new();
        for s in &liked {
            if seeds.len() >= 6 {
                break;
            }
            if youtube::video_id(s).is_some()
                && !seeds
                    .iter()
                    .any(|x| x.artist.eq_ignore_ascii_case(&s.artist))
            {
                seeds.push(s.clone());
            }
        }
        let jobs: Vec<_> = seeds
            .into_iter()
            .map(|seed| {
                let browser = browser.clone();
                tokio::spawn(async move {
                    let id = youtube::video_id(&seed)?;
                    match youtube::mix(&browser, &id).await {
                        Ok(tracks) if !tracks.is_empty() => Some(library::Mix { seed, tracks }),
                        Ok(_) => None,
                        Err(e) => {
                            crate::logln!("música: mix do YouTube: {e}");
                            None
                        }
                    }
                })
            })
            .collect();
        let mut mixes = Vec::new();
        for j in jobs {
            if let Ok(Some(m)) = j.await {
                mixes.push(m);
            }
        }
        let (songs, found) = (liked.len(), artists.len());
        let b = browser.clone();
        self.edit_library(move |l| {
            l.profile.artists.retain(|a| !a.from_youtube);
            for a in artists {
                l.profile.add_artist(a);
            }
            l.profile.youtube = Some(library::YouTube {
                browser: b,
                liked,
                mixes,
                updated: now_secs(),
            });
        });
        Ok((songs, found, browser))
    }

    /// "Iniciar rádio": the song (if any) and then songs like it or like the
    /// artist play now, and the radio stays on to keep it going.
    pub fn start_radio(
        self: &Arc<Music>,
        song: Option<catalog::Found>,
        artist_id: u64,
        artist: String,
        by_name: String,
    ) {
        let this = self.clone();
        self.rt.spawn(async move {
            match catalog::radio(artist_id, &artist).await {
                Ok(found) => {
                    let first = song.as_ref().map(|s| s.key());
                    let mut songs: Vec<catalog::Found> = song.into_iter().collect();
                    songs.extend(
                        found
                            .into_iter()
                            .filter(|f| Some(f.key()) != first)
                            .take(30),
                    );
                    if songs.is_empty() {
                        (this.toast)(crate::t!("music.radio_empty").to_owned());
                        return;
                    }
                    this.set_autoplay(true);
                    this.play_many(songs, Place::Now, by_name);
                }
                Err(e) => (this.toast)(crate::tf!("music.page_failed", e = e)),
            }
        });
    }

    /// The page of the new albums of the artists followed now.
    pub fn releases_page(&self) -> Page {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.with_library(|l| l.followed()).hash(&mut h);
        Page::Releases(h.finish())
    }

    /// The Flow of a mood (`catalog::MOODS`): its radios mixed, without
    /// what played lately, play now in place of what was coming.
    pub fn start_flow(self: &Arc<Music>, mood: &'static catalog::Mood, by_name: String) {
        let this = self.clone();
        let skip = self.with_library(|l| {
            l.history
                .iter()
                .take(40)
                .map(|s| s.key())
                .collect::<Vec<_>>()
        });
        self.rt.spawn(async move {
            match catalog::radios_mix(mood.radios, skip).await {
                Ok(songs) if !songs.is_empty() => {
                    // Songs like the last one would leave the mood: the
                    // radio waits until the Flow runs out.
                    this.set_autoplay(false);
                    if this.solo() {
                        this.clear_next();
                    }
                    this.play_many(songs, Place::Now, by_name);
                }
                Ok(_) => (this.toast)(crate::t!("music.radio_empty").to_owned()),
                Err(e) => (this.toast)(crate::tf!("music.page_failed", e = e)),
            }
        });
    }

    /// A page of the catalog: here, coming (asked the first time), or why
    /// it did not come.
    pub fn page(self: &Arc<Music>, page: &Page) -> PageState {
        {
            let mut pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(state) = pages.get(page) {
                return state.clone();
            }
            // Searches pile up: they go when there are many.
            if pages.len() > 80 {
                pages.retain(|p, _| {
                    !matches!(
                        p,
                        Page::Search(_) | Page::ForYou(_) | Page::Releases(_) | Page::Lyrics(..)
                    )
                });
            }
            pages.insert(
                page.clone(),
                PageState {
                    busy: true,
                    ..PageState::default()
                },
            );
        }
        let (this, key) = (self.clone(), page.clone());
        self.rt.spawn(async move {
            let loaded = match &key {
                Page::Home => catalog::home().await.map(|h| Loaded::Home(Arc::new(h))),
                Page::Search(q) => catalog::search(q)
                    .await
                    .map(|r| Loaded::Search(Arc::new(r))),
                Page::Artist(id) => catalog::artist_page(*id)
                    .await
                    .map(|a| Loaded::Artist(Arc::new(a))),
                Page::Album(id) => catalog::album_page(*id)
                    .await
                    .map(|a| Loaded::Album(Arc::new(a))),
                Page::ForYou(_) => {
                    let (seeds, skip) = this.with_library(|l| {
                        (
                            l.seeds(10),
                            l.history
                                .iter()
                                .take(30)
                                .map(|s| s.key())
                                .collect::<Vec<_>>(),
                        )
                    });
                    catalog::for_you(seeds, skip)
                        .await
                        .map(|f| Loaded::ForYou(Arc::new(f)))
                }
                Page::Playlist(id) => catalog::playlist_page(*id)
                    .await
                    .map(|p| Loaded::Playlist(Arc::new(p))),
                Page::Genres => catalog::genres().await.map(|g| Loaded::Genres(Arc::new(g))),
                Page::Genre(id) => catalog::genre_page(*id)
                    .await
                    .map(|g| Loaded::Genre(Arc::new(g))),
                Page::Releases(_) => {
                    let followed = this.with_library(|l| l.followed());
                    catalog::new_releases(followed)
                        .await
                        .map(|a| Loaded::Releases(Arc::new(a)))
                }
                Page::Lyrics(artist, title, album, duration) => {
                    let song = catalog::Found {
                        title: title.clone(),
                        artist: artist.clone(),
                        album: album.clone(),
                        duration: *duration,
                        ..catalog::Found::default()
                    };
                    catalog::lyrics(&song)
                        .await
                        .map(|l| Loaded::Lyrics(Arc::new(l)))
                }
            };
            let state = match loaded {
                Ok(data) => PageState {
                    busy: false,
                    error: None,
                    data: Some(data),
                },
                Err(e) => {
                    crate::logln!("música: página {key:?}: {e}");
                    PageState {
                        busy: false,
                        error: Some(crate::tf!("music.page_failed", e = e)),
                        data: None,
                    }
                }
            };
            this.pages
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, state);
            this.ctx.request_repaint();
        });
        PageState {
            busy: true,
            ..PageState::default()
        }
    }

    /// Asks a page again (after it failed).
    pub fn reload(self: &Arc<Music>, page: &Page) {
        self.pages
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(page);
        self.page(page);
    }

    /// Reads the library kept in `path` (once, as the app starts).
    pub fn load_library(&self, path: &std::path::Path) {
        *self.library.lock().unwrap_or_else(PoisonError::into_inner) = library::Library::load(path);
    }

    /// A look at the library.
    pub fn with_library<R>(&self, f: impl FnOnce(&library::Library) -> R) -> R {
        f(&self.library.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Changes the library and writes it down (off the window's thread).
    pub fn edit_library<R>(&self, f: impl FnOnce(&mut library::Library) -> R) -> R {
        let (r, copy, edit) = {
            let mut lib = self.library.lock().unwrap_or_else(PoisonError::into_inner);
            let r = f(&mut lib);
            let edit = self.library_edits.fetch_add(1, Ordering::SeqCst) + 1;
            (r, lib.clone(), edit)
        };
        // One write at a time, and never an older copy over a newer one:
        // two changes close together (a like as a song begins) went down
        // through the same temporary file, from two threads at once.
        let saved = self.library_saved.clone();
        self.rt.spawn_blocking(move || {
            let mut last = saved.lock().unwrap_or_else(PoisonError::into_inner);
            if edit > *last {
                copy.save();
                *last = edit;
            }
        });
        self.ctx.request_repaint();
        r
    }

    pub fn is_liked(&self, song: &catalog::Found) -> bool {
        self.with_library(|l| l.is_liked(song))
    }

    pub fn toggle_like(&self, song: &catalog::Found) {
        let liked = self.edit_library(|l| l.toggle_like(song));
        (self.toast)(
            if liked {
                crate::t!("music.liked")
            } else {
                crate::t!("music.unliked")
            }
            .to_owned(),
        );
    }

    /// A song began here: in the history, and kept for the radio.
    fn remember(&self, item: &Item) {
        let song = Music::found_of(item);
        {
            let mut played = self.played.lock().unwrap_or_else(PoisonError::into_inner);
            played.push_back(played_key(&song.artist, &song.title));
            while played.len() > 100 {
                played.pop_front();
            }
        }
        self.edit_library(|l| l.played(&song));
    }

    pub fn repeat(&self) -> Repeat {
        match self.repeat.load(Ordering::Relaxed) {
            1 => Repeat::All,
            2 => Repeat::One,
            _ => Repeat::Off,
        }
    }

    /// Off, then all, then one, then off, as in the music apps.
    pub fn cycle_repeat(&self) {
        let next = match self.repeat() {
            Repeat::Off => 1,
            Repeat::All => 2,
            Repeat::One => 0,
        };
        self.repeat.store(next, Ordering::Relaxed);
        self.ctx.request_repaint();
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle.load(Ordering::Relaxed)
    }

    pub fn set_shuffle(&self, on: bool) {
        self.shuffle.store(on, Ordering::Relaxed);
        self.ctx.request_repaint();
    }

    /// "Próxima": the next song (a random one of what comes next with
    /// shuffle on).
    pub fn next(self: &Arc<Music>) {
        let Some(head) = self.queue.now_playing() else {
            return;
        };
        self.pick_random_next();
        self.skip(&head.id);
    }

    /// With shuffle on, a random one of what comes next goes first.
    fn pick_random_next(&self) {
        if !self.shuffle() {
            return;
        }
        let mut ids = self.queue.next_ids();
        if ids.len() < 2 {
            return;
        }
        let pick = (rand_id() % ids.len() as u64) as usize;
        let first = ids.remove(pick);
        ids.insert(0, first);
        if self.queue.set_order(&ids) {
            self.broadcast(queue::order_message(&ids));
        }
    }

    /// "Anterior": a song well begun starts over; one just begun gives way
    /// to the one that played before it (and comes right after it again).
    pub fn previous(self: &Arc<Music>) {
        let view = self.queue.view();
        let Some(head) = view.items.front().cloned() else {
            return;
        };
        let before = if view.elapsed < 3.0 {
            self.back
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop()
        } else {
            None
        };
        let Some(before) = before else {
            self.seek(0.0);
            return;
        };
        let by_name = head.by_name.clone();
        let again = self.item_of(&Music::found_of(&head), &by_name);
        self.post(again, None, Place::Next);
        let before = self.item_of(&before, &by_name);
        self.post(before, None, Place::Next);
        self.quiet_skip.store(true, Ordering::SeqCst);
        self.skip(&head.id);
        self.quiet_skip.store(false, Ordering::SeqCst);
    }

    /// Moves the song playing now to `at` seconds, here and for everyone;
    /// its DJ starts it there.
    pub fn seek(self: &Arc<Music>, at: f64) {
        let Some(head) = self.queue.now_playing() else {
            return;
        };
        let at = at.max(0.0);
        if self.queue.seek(&head.id, at) {
            self.broadcast(queue::seek_message(&head.id, at));
            if head.by == self.who() {
                self.restart_at(&head.id, at);
            }
            self.ctx.request_repaint();
        }
    }

    fn restart_at(self: &Arc<Music>, id: &str, at: f64) {
        *self
            .seek_from
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((id.to_owned(), at));
        self.stop_dj();
        self.sync_dj();
    }

    /// Where a song starting now begins: 0, or where a seek put it.
    fn take_seek(&self, id: &str) -> f64 {
        let mut s = self
            .seek_from
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match s.take() {
            Some((sid, at)) if sid == id => at,
            other => {
                *s = other;
                0.0
            }
        }
    }

    /// Moves a song of what comes next to place `to` (0: the very next),
    /// for everyone: what a drag in the queue does.
    pub fn move_in_queue_to(self: &Arc<Music>, id: &str, to: usize) {
        let mut ids = self.queue.next_ids();
        let Some(i) = ids.iter().position(|x| x == id) else {
            return;
        };
        let moved = ids.remove(i);
        ids.insert(to.min(ids.len()), moved);
        if self.queue.set_order(&ids) {
            self.broadcast(queue::order_message(&ids));
            self.ctx.request_repaint();
        }
    }

    /// Plays a song of what comes next now (the rest stays in the queue, in
    /// its order, after it).
    pub fn jump_to(self: &Arc<Music>, id: &str) {
        let Some(head) = self.queue.now_playing() else {
            return;
        };
        if !self.queue.next_ids().iter().any(|x| x == id) {
            return;
        }
        self.move_in_queue_to(id, 0);
        self.skip(&head.id);
    }

    /// Takes out everything that comes next (the song playing goes on).
    pub fn clear_next(self: &Arc<Music>) {
        for id in self.queue.next_ids() {
            self.skip(&id);
        }
    }

    /// The cover at `url` as a texture, once it is here. The first ask
    /// fetches it (only from Deezer or YouTube); until it comes, and if it
    /// does not, `None`. Each ask counts as the cover being shown: the ones
    /// not shown the longest go first once there are too many.
    pub fn cover(self: &Arc<Music>, url: &str) -> Option<egui::TextureHandle> {
        {
            let mut covers = self.covers.lock().unwrap_or_else(PoisonError::into_inner);
            covers.asks += 1;
            let now = covers.asks;
            if let Some(kept) = covers.by_url.get_mut(url) {
                kept.shown = now;
                return kept.texture.clone();
            }
            covers.by_url.insert(
                url.to_owned(),
                Cover {
                    texture: None,
                    shown: now,
                },
            );
            covers.trim();
        }
        let (this, url) = (self.clone(), url.to_owned());
        self.rt.spawn(async move {
            let Some(img) = catalog::cover(&url).await else {
                return;
            };
            let texture = this.ctx.load_texture(
                format!("music-cover-{url}"),
                img,
                egui::TextureOptions::LINEAR,
            );
            // Gone meanwhile (too many came after it): not kept.
            if let Some(kept) = this
                .covers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .by_url
                .get_mut(&url)
            {
                kept.texture = Some(texture);
            }
            this.ctx.request_repaint();
        });
        None
    }

    /// How many covers are kept now, and how many of them came (for the
    /// tests' report).
    fn covers_kept(&self) -> (usize, usize) {
        let covers = self.covers.lock().unwrap_or_else(PoisonError::into_inner);
        let here = covers
            .by_url
            .values()
            .filter(|c| c.texture.is_some())
            .count();
        (covers.by_url.len(), here)
    }

    /// Puts a song added here in the queue, here and for everyone.
    fn post(self: &Arc<Music>, item: Item, extracted: Option<extractor::Extracted>, place: Place) {
        // Keep what reading the link found around for `start_dj`, so it
        // does not have to be read a second time for the same song.
        if let Some(extracted) = extracted {
            self.cached
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(item.id.clone(), extracted);
        }
        // Add locally first (so a slow send to a peer does not block it),
        // then post to all.
        let head = self.queue.now_playing();
        let (added, msg) = match (place, &head) {
            (Place::End, _) | (_, None) => {
                (self.queue.add(item.clone()), queue::add_message(&item))
            }
            _ => (
                self.queue.add_next(item.clone()),
                queue::add_next_message(&item),
            ),
        };
        if added {
            self.broadcast(msg);
            if place == Place::Now
                && let Some(head) = head
            {
                self.skip(&head.id);
            }
            self.sync_dj();
        }
        self.ctx.request_repaint();
    }

    /// Removes the song whose id matches, locally and over the network.
    pub fn skip(self: &Arc<Music>, id: &str) {
        let head = self.queue.now_playing().filter(|h| h.id == id);
        if self.queue.skip(id) {
            self.cached
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(id);
            if let Some(head) = head
                && !self.quiet_skip.load(Ordering::SeqCst)
            {
                let mut back = self.back.lock().unwrap_or_else(PoisonError::into_inner);
                back.push(Music::found_of(&head));
                if back.len() > 50 {
                    back.remove(0);
                }
            }
            self.sync_dj();
            self.broadcast(queue::skip_message(id));
            self.ctx.request_repaint();
        }
    }

    pub fn pause(self: &Arc<Music>) {
        if self.queue.set_paused(true) {
            self.sync_dj();
            self.broadcast(queue::pause_message());
            self.ctx.request_repaint();
        }
    }

    pub fn resume(self: &Arc<Music>) {
        if self.queue.set_paused(false) {
            self.sync_dj();
            self.broadcast(queue::play_message());
            self.ctx.request_repaint();
        }
    }

    /// How loud the music goes out to everyone, 0 to 1 ("para todos"). The
    /// DJ's player follows within 10 ms.
    pub fn set_volume(self: &Arc<Music>, volume: f32) {
        if self.queue.set_volume(volume) {
            self.broadcast(queue::volume_message(self.queue.volume()));
            self.ctx.request_repaint();
        }
    }

    /// The music as the tests' report shows it.
    pub fn report(&self) -> Value {
        let view = self.queue.view();
        let t = *self.timing.lock().unwrap_or_else(PoisonError::into_inner);
        json!({
            "queue": view.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>(),
            "dj": view.dj,
            "playing": view.elapsed > 0.0,
            "elapsed": view.elapsed,
            "volume": view.volume,
            "extracting": self.extracting(),
            "lastQueuedMs": t.queued_ms,
            "lastPlayingMs": t.playing_ms,
            "lastFast": t.fast,
            "solo": self.solo(),
            "covers": self.covers_kept().0,
            "coversHere": self.covers_kept().1,
            "autoplay": self.autoplay(),
            "profile": self.with_library(|l| json!({
                "artists": l.profile.artists.iter().map(|a| a.name.clone()).collect::<Vec<_>>(),
                "youtube": l.profile.youtube.as_ref().map(|y| json!({
                    "browser": y.browser,
                    "liked": y.liked.len(),
                    "mixes": y.mixes.iter().map(|m| m.tracks.len()).collect::<Vec<_>>(),
                })),
            })),
            "youtubeError": self.youtube_error(),
        })
    }

    /// A snapshot to a specific uid (used when a new person joins).
    fn broadcast(&self, msg: Value) {
        let Some(out) = self
            .outgoing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .cloned()
        else {
            return;
        };
        let _ = out.send(Outgoing { to: None, msg });
    }

    /// Tells the speaker whose sound is the music now: the DJ's, that of
    /// whoever added the song at the head of the queue.
    fn publish_dj(&self) {
        if let Some(audio) = self
            .audio
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            let dj = self.queue.now_playing().map_or(0, |item| item.by);
            audio.music_from.store(dj, Ordering::Relaxed);
        }
    }

    /// Looks at the queue and either starts, pauses or stops the local
    /// player. A pause only flips a flag on the player task: the yt-dlp
    /// extraction and the download stay in memory, so resuming picks up
    /// where it stopped.
    fn sync_dj(self: &Arc<Music>) {
        self.publish_dj();
        match self.queue.action_for(self.who()) {
            DjAction::Idle | DjAction::Stop => self.stop_dj(),
            DjAction::Pause => self.set_dj_paused(true),
            DjAction::Play(item) => {
                let current = {
                    let dj = self.dj.lock().unwrap_or_else(PoisonError::into_inner);
                    dj.as_ref().map(|s| s.item_id.clone())
                };
                // Already playing the song whose head came up: an
                // unpause does the resume. For anything else, start
                // fresh.
                if current.as_deref() == Some(&item.id) {
                    self.set_dj_paused(false);
                } else {
                    self.start_dj(item);
                }
            }
        }
    }

    fn set_dj_paused(&self, paused: bool) {
        let dj = self.dj.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(state) = &*dj {
            state.paused.store(paused, Ordering::Relaxed);
            if let Some(feed) = &state.feed {
                feed.set_paused(paused);
            }
        }
    }

    fn start_dj(self: &Arc<Music>, item: Item) {
        {
            let dj = self.dj.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(state) = &*dj
                && state.item_id == item.id
            {
                return;
            }
        }
        self.stop_dj();
        let Some(screen_packets) = self
            .screen_packets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .cloned()
        else {
            // No call: the song plays here only.
            self.start_solo(item);
            return;
        };
        let Some(cmds) = self
            .cmds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .cloned()
        else {
            return;
        };
        let Some(audio) = self
            .audio
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .cloned()
        else {
            return;
        };
        let me = self.me.load(Ordering::Relaxed);
        // The buffer the local mixer pulls my own screen-audio from. The
        // music player pushes into it so the DJ hears the song too.
        let local = audio.screen_peer(me);

        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let stop_for_task = stop.clone();
        let paused_for_task = paused.clone();
        let this = self.clone();
        let item_id = item.id.clone();
        // Turn the screen audio track on (if it was off); the song's
        // Opus packets ride on it.
        let _ = cmds.send(crate::voice::rtc::Cmd::ScreenAudio(true));
        let from = self.take_seek(&item.id);
        let handle = self.rt.spawn(async move {
            let Some(extracted) = this.extracted_for(&item).await else {
                return;
            };
            // The decoder fills a bounded channel (5 s of PCM); the
            // encoder paces at real time. A pause blocks the encoder
            // without losing anything: the decoder stops a few seconds
            // ahead and resumes right where it stopped.
            let (pcm_tx, mut pcm_rx) = tokio::sync::mpsc::channel::<Pcm>(500);
            let encoder_stop = stop_for_task.clone();
            let encoder_paused = paused_for_task.clone();
            let this_for_encoder = this.clone();
            let id_for_encoder = item.id.clone();
            let encoder_task = tokio::task::spawn_blocking(move || {
                paced_encoder(
                    screen_packets,
                    &mut pcm_rx,
                    &encoder_stop,
                    &encoder_paused,
                    &local,
                    this_for_encoder,
                    id_for_encoder,
                    from,
                );
            });
            this.decode(&item, extracted, pcm_tx, &stop_for_task, from)
                .await;
            // Wait for the encoder to drain so a quick-ending song is
            // heard whole before the queue moves on.
            let _ = encoder_task.await;
            if !stop_for_task.load(Ordering::Relaxed) {
                // Song ended of its own: advance the queue.
                this.finished(&item.id);
            }
        });
        *self.dj.lock().unwrap_or_else(PoisonError::into_inner) = Some(DjState {
            item_id,
            stop,
            paused,
            handle,
            feed: None,
        });
    }

    /// What to play `item` from: what reading it found when it was added,
    /// or read again. None when it cannot be read (it leaves the queue).
    async fn extracted_for(self: &Arc<Music>, item: &Item) -> Option<extractor::Extracted> {
        // Reuse the extraction `add_url` already paid for: no second
        // yt-dlp run for the same song.
        let cached = self
            .cached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&item.id)
            .cloned();
        if let Some(e) = cached {
            return Some(e);
        }
        match Music::resolve(item).await {
            Ok(e) => {
                self.cached
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(item.id.clone(), e.clone());
                Some(e)
            }
            Err(e) => {
                (self.toast)(crate::tf!("music.stopped", e = e));
                self.skip(&item.id);
                None
            }
        }
    }

    /// Reads a queue item: its link, or (a song from the catalog) the
    /// YouTube video found for it.
    async fn resolve(item: &Item) -> Result<extractor::Extracted, String> {
        match item.url.strip_prefix(CATALOG) {
            Some(json) => {
                let f: catalog::Found =
                    serde_json::from_str(json).map_err(|e| format!("música da fila: {e}"))?;
                let url = match &f.link {
                    Some(link) => link.clone(),
                    None => innertube::find_video(&f.artist, &f.title, f.duration).await?,
                };
                extractor::extract(&url).await
            }
            None => extractor::extract(&item.url).await,
        }
    }

    /// The song after this one is read ahead, so it starts at once.
    fn prefetch_next(self: &Arc<Music>) {
        let next = self.queue.view().items.get(1).cloned();
        let Some(next) = next.filter(|n| n.by == self.who()) else {
            return;
        };
        if self
            .cached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(&next.id)
        {
            return;
        }
        let this = self.clone();
        self.rt.spawn(async move {
            match Music::resolve(&next).await {
                Ok(e) => {
                    this.cached
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(next.id.clone(), e);
                }
                Err(e) => crate::logln!("música: lendo a próxima antes: {e}"),
            }
        });
    }

    /// Decodes the song into `pcm_tx` until it ends or `stop` is set.
    async fn decode(
        self: &Arc<Music>,
        item: &Item,
        extracted: extractor::Extracted,
        pcm_tx: tokio::sync::mpsc::Sender<Pcm>,
        stop: &Arc<AtomicBool>,
        from: f64,
    ) {
        let mut played = stream::play(extracted, pcm_tx.clone(), stop.clone(), from).await;
        // Not a sound came: the fast way's audio was refused, or the
        // link waited in the queue long enough for its address to run
        // out. yt-dlp's own way, once more, from the start.
        if let Err(e) = &played
            && !stop.load(Ordering::Relaxed)
        {
            crate::logln!("música: {e}; lendo o link de novo");
            played = match extractor::extract_slow(&item.url).await {
                Ok(again) => stream::play(again, pcm_tx.clone(), stop.clone(), from).await,
                Err(e) => Err(e),
            };
        }
        drop(pcm_tx);
        if let Err(e) = &played
            && !stop.load(Ordering::Relaxed)
        {
            crate::logln!("música: {e}");
            (self.toast)(crate::tf!("music.stopped", e = e));
        }
    }

    /// Plays `item` on this PC alone (no call): through the output the
    /// app's cues use.
    fn start_solo(self: &Arc<Music>, item: Item) {
        let Some(sounds) = self.sounds.clone() else {
            return;
        };
        let feed = crate::media::output::Feed::new(
            stream::RATE,
            2,
            Arc::new(crate::media::Wake::default()),
        );
        feed.set_volume(self.personal() / 2.0);
        feed.set_paused(false);
        if !sounds.add_source(feed.source()) {
            (self.toast)(crate::t!("music.no_output").into());
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let (stop_for_task, paused_for_task, feed_for_task) =
            (stop.clone(), paused.clone(), feed.clone());
        let this = self.clone();
        let item_id = item.id.clone();
        let from = self.take_seek(&item.id);
        let handle = self.rt.spawn(async move {
            let Some(extracted) = this.extracted_for(&item).await else {
                return;
            };
            let (pcm_tx, mut pcm_rx) = tokio::sync::mpsc::channel::<Pcm>(500);
            let (stop_f, paused_f, this_f, id_f) = (
                stop_for_task.clone(),
                paused_for_task.clone(),
                this.clone(),
                item.id.clone(),
            );
            let feeder = tokio::task::spawn_blocking(move || {
                solo_feeder(
                    &mut pcm_rx,
                    &feed_for_task,
                    &stop_f,
                    &paused_f,
                    &this_f,
                    &id_f,
                    from,
                );
            });
            this.decode(&item, extracted, pcm_tx, &stop_for_task, from)
                .await;
            let _ = feeder.await;
            if !stop_for_task.load(Ordering::Relaxed) {
                this.finished(&item.id);
            }
        });
        *self.dj.lock().unwrap_or_else(PoisonError::into_inner) = Some(DjState {
            item_id,
            stop,
            paused,
            handle,
            feed: Some(feed),
        });
    }

    /// The radio: with only the song now playing left in the queue, one
    /// like it goes in after it (Deezer's radio of its artist, none of the
    /// songs played lately). Only the song's DJ does it, so a call gets one.
    fn radio_next(self: &Arc<Music>, now: &Item) {
        if !self.autoplay() || now.by != self.who() || self.queue.view().items.len() != 1 {
            return;
        }
        let song = Music::found_of(now);
        let (artist, artist_id) = (song.artist.clone(), song.artist_id);
        if (artist.is_empty() && artist_id == 0) || self.radio_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let this = self.clone();
        let by_name = now.by_name.clone();
        let call = self.call.load(Ordering::SeqCst);
        self.rt.spawn(async move {
            let found = catalog::radio(artist_id, &artist).await;
            this.radio_busy.store(false, Ordering::SeqCst);
            let list = match found {
                Ok(list) => list,
                Err(e) => {
                    crate::logln!("música: rádio de \"{artist}\": {e}");
                    return;
                }
            };
            let played = this
                .played
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let fresh: Vec<catalog::Found> = list
                .into_iter()
                .filter(|f| !played.contains(&played_key(&f.artist, &f.title)))
                .collect();
            if fresh.is_empty()
                || this.call.load(Ordering::SeqCst) != call
                || this.queue.view().items.len() != 1
            {
                return;
            }
            let pick = fresh[(rand_id() % fresh.len() as u64) as usize].clone();
            this.add(Source::Found(pick), by_name);
        });
    }

    fn stop_dj(&self) {
        let Some(state) = self
            .dj
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        else {
            return;
        };
        state.stop.store(true, Ordering::Relaxed);
        if let Some(feed) = &state.feed {
            feed.finish();
        }
        state.handle.abort();
    }

    /// The current song's player ran out of audio: skip it (locally and
    /// over the network).
    fn finished(self: &Arc<Music>, id: &str) {
        if let Some(head) = self.queue.now_playing().filter(|h| h.id == id) {
            let again = self.item_of(&Music::found_of(&head), &head.by_name);
            // Read once, played again: no second reading.
            let read = self
                .cached
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(id)
                .cloned();
            if let Some(e) = read {
                self.cached
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(again.id.clone(), e);
            }
            match self.repeat() {
                Repeat::One => self.post(again, None, Place::Next),
                Repeat::All => self.post(again, None, Place::End),
                Repeat::Off => {}
            }
            if self.repeat() != Repeat::One {
                self.pick_random_next();
            }
        }
        self.cached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
        if self.queue.finished(id) {
            self.sync_dj();
            self.broadcast(queue::skip_message(id));
            self.ctx.request_repaint();
        }
    }

    /// The DJ's player just sent its first PCM chunk out: the elapsed
    /// clock starts now, locally and for everyone else.
    fn start_playing_locally(self: &Arc<Music>, id: &str, from: f64) {
        {
            let mut t = self.timing.lock().unwrap_or_else(PoisonError::into_inner);
            if t.playing_ms.is_none()
                && let Some(pasted) = t.pasted
            {
                t.playing_ms = Some(pasted.elapsed().as_secs_f64() * 1000.0);
            }
        }
        if self.queue.start_playing_at(id, from) {
            self.broadcast(queue::start_message_at(id, from));
            self.ctx.request_repaint();
        }
        if let Some(now) = self.queue.now_playing().filter(|n| n.id == id) {
            if from == 0.0 {
                self.remember(&now);
            }
            self.radio_next(&now);
            self.prefetch_next();
        }
    }
}

/// Turns 10 ms of interleaved stereo from volume `from` to `to`, gliding
/// over it so a change makes no click.
fn turn(samples: &mut [f32], from: f32, to: f32) {
    if from == 1.0 && to == 1.0 {
        return;
    }
    let frames = (samples.len() / 2).max(1) as f32;
    for (i, frame) in samples.chunks_mut(2).enumerate() {
        let g = from + (to - from) * (i as f32 + 1.0) / frames;
        for s in frame {
            *s *= g;
        }
    }
}

/// The encoder's own loop: paces the output at real time (with the lead
/// burst), gates on pause (keeps the song in memory while paused), starts
/// the elapsed clock on the first chunk that goes out, and turns the song
/// to the volume everyone set (the queue's).
#[allow(clippy::too_many_arguments)]
fn paced_encoder(
    sound: Arc<crate::voice::audio::ScreenSound>,
    pcm_rx: &mut tokio::sync::mpsc::Receiver<Pcm>,
    stop: &AtomicBool,
    paused: &AtomicBool,
    local: &Arc<crate::voice::audio::PeerAudio>,
    music: Arc<Music>,
    item_id: String,
    from: f64,
) {
    const LEAD: Duration = Duration::from_millis(stream::LEAD_CHUNKS * stream::CHUNK_MS);
    const CHUNK: Duration = Duration::from_millis(stream::CHUNK_MS);
    let mut started = false;
    let mut volume = music.queue.volume();
    // `send_at` is when the next chunk should leave. The first `LEAD`
    // chunks go immediately (negative deadline), priming the mixer.
    let mut send_at = Instant::now()
        .checked_sub(LEAD)
        .unwrap_or_else(Instant::now);
    let mut was_paused = false;
    while let Some(mut chunk) = pcm_rx.blocking_recv() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        while paused.load(Ordering::Relaxed) {
            was_paused = true;
            std::thread::sleep(Duration::from_millis(50));
            if stop.load(Ordering::Relaxed) {
                return;
            }
        }
        if was_paused {
            // Reset the pacing clock so the song does not burst out all
            // the chunks that piled up during the pause.
            send_at = Instant::now()
                .checked_sub(LEAD)
                .unwrap_or_else(Instant::now);
            was_paused = false;
        }
        let now = Instant::now();
        if send_at > now {
            std::thread::sleep(send_at - now);
        }
        send_at += CHUNK;
        if !started {
            started = true;
            music.start_playing_locally(&item_id, from);
        }
        let wanted = music.queue.volume();
        turn(&mut chunk.samples, volume, wanted);
        volume = wanted;
        local.push(&chunk.samples);
        sound.music(&chunk.samples, Instant::now());
    }
}

/// Out of a call: hands the decoded song to the output half a second ahead
/// of what is heard, so a pause or a skip is heard at once.
fn solo_feeder(
    pcm_rx: &mut tokio::sync::mpsc::Receiver<Pcm>,
    feed: &crate::media::output::Feed,
    stop: &AtomicBool,
    paused: &AtomicBool,
    music: &Arc<Music>,
    item_id: &str,
    from: f64,
) {
    const AHEAD: usize = stream::RATE as usize; // half a second of stereo
    let mut started = false;
    while let Some(chunk) = pcm_rx.blocking_recv() {
        while feed.queued() > AHEAD || paused.load(Ordering::Relaxed) {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if !started {
            started = true;
            music.start_playing_locally(item_id, from);
        }
        // Up to 200 %: twice the sound, at the feed's volume (0 to 1) of
        // half the one chosen.
        feed.push(chunk.samples.iter().map(|s| s * 2.0));
    }
    // All of it decoded: what is still queued plays out before the next.
    while feed.queued() > 0 && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The artist of a song in the queue: the catalog's, or the YouTube
/// channel's name without "- Topic" or "VEVO".
fn artist_of(item: &Item) -> String {
    let name = item.uploader.as_deref().unwrap_or("").trim();
    let name = name.strip_suffix(" - Topic").unwrap_or(name);
    let name = name.strip_suffix("VEVO").unwrap_or(name);
    name.trim().to_owned()
}

fn played_key(artist: &str, title: &str) -> String {
    format!("{} - {}", artist.trim(), title.trim()).to_lowercase()
}

/// For the queue item ids: a 64-bit random, hex-encoded.
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn rand_id() -> u64 {
    use std::time::SystemTime;
    // Mix the system clock with the thread id, enough entropy for a per-
    // call id and nothing cryptographic.
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_nanos() as u64;
    let tid = thread_id_hash();
    now.rotate_left(13) ^ tid
}

fn thread_id_hash() -> u64 {
    use std::hash::BuildHasher;
    std::collections::hash_map::RandomState::new().hash_one(std::thread::current().id())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::audio::{AudioShared, Packet, PeerAudio};
    use std::sync::atomic::AtomicBool;
    use tokio::sync::mpsc::unbounded_channel;

    /// A non-silent 10 ms stereo chunk (alternating, so the Opus encoder
    /// never treats it as DTX silence and drops it).
    fn loud_chunk() -> Pcm {
        let samples = (0..stream::CHUNK * 2)
            .map(|i| if i % 2 == 0 { 0.3 } else { -0.3 })
            .collect();
        Pcm { samples }
    }

    fn a_music() -> (Arc<Music>, Arc<AudioShared>, tokio::runtime::Runtime) {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let music = Music::new(
            rt.handle().clone(),
            Arc::new(|_: String| {}),
            egui::Context::default(),
            None,
        );
        let audio = Arc::new(AudioShared::default());
        let (out_tx, _out_rx) = unbounded_channel();
        let (act_sp, _act_sp_rx) = unbounded_channel();
        let (cmd_tx, _cmd_rx) = unbounded_channel();
        // Leak the receivers so the senders stay open for the test.
        std::mem::forget(_out_rx);
        std::mem::forget(_act_sp_rx);
        std::mem::forget(_cmd_rx);
        music.activate(
            5,
            out_tx,
            Arc::new(crate::voice::audio::ScreenSound::new(act_sp)),
            cmd_tx,
            audio.clone(),
        );
        (music, audio, rt)
    }

    #[test]
    fn the_dj_hears_its_own_music_and_peers_get_opus() {
        let (music, audio, _rt) = a_music();
        let local: Arc<PeerAudio> = audio.screen_peer(5);
        let (pcm_tx, mut pcm_rx) = tokio::sync::mpsc::channel::<Pcm>(500);
        let (sp_tx, mut sp_rx) = unbounded_channel::<Packet>();
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));

        // 30 chunks (300 ms) then close the channel.
        let feeder = std::thread::spawn(move || {
            for _ in 0..30 {
                if pcm_tx.blocking_send(loud_chunk()).is_err() {
                    break;
                }
            }
        });
        paced_encoder(
            Arc::new(crate::voice::audio::ScreenSound::new(sp_tx)),
            &mut pcm_rx,
            &stop,
            &paused,
            &local,
            music,
            "song".into(),
            0.0,
        );
        feeder.join().unwrap();

        // The DJ's own mixer buffer got the music (this is what was
        // silent before: the PCM only went to the encoder, never here).
        assert!(local.queued() > 0, "DJ heard nothing");
        // The peers' track got Opus packets.
        assert!(sp_rx.try_recv().is_ok(), "no Opus for the peers");
    }

    #[test]
    fn a_pause_holds_the_music_without_losing_it() {
        let (music, audio, _rt) = a_music();
        let local = audio.screen_peer(9);
        let (pcm_tx, mut pcm_rx) = tokio::sync::mpsc::channel::<Pcm>(500);
        let (sp_tx, mut sp_rx) = unbounded_channel::<Packet>();
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(true)); // start paused
        let stop_t = stop.clone();
        let paused_t = paused.clone();

        let feeder = std::thread::spawn(move || {
            for _ in 0..30 {
                if pcm_tx.blocking_send(loud_chunk()).is_err() {
                    break;
                }
            }
            // Keep the channel open so the encoder parks on the pause,
            // not on an empty closed channel.
            std::thread::sleep(std::time::Duration::from_millis(400));
        });
        let local_t = local.clone();
        let player = std::thread::spawn(move || {
            paced_encoder(
                Arc::new(crate::voice::audio::ScreenSound::new(sp_tx)),
                &mut pcm_rx,
                &stop_t,
                &paused_t,
                &local_t,
                music,
                "s".into(),
                0.0,
            );
        });

        // While paused, nothing should have been emitted.
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert!(sp_rx.try_recv().is_err(), "played while paused");
        assert_eq!(local.queued(), 0, "buffered while paused");

        // Resume: now it plays.
        paused.store(false, Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert!(sp_rx.try_recv().is_ok(), "did not resume");

        stop.store(true, Ordering::Relaxed);
        let _ = player.join();
        let _ = feeder.join();
    }

    #[test]
    fn a_volume_change_glides_over_the_chunk() {
        let mut same = vec![0.5f32; 8];
        turn(&mut same, 1.0, 1.0);
        assert!(same.iter().all(|&s| s == 0.5), "left as it comes");
        let mut half = vec![0.5f32; 8];
        turn(&mut half, 0.5, 0.5);
        assert!(half.iter().all(|&s| (s - 0.25).abs() < 1e-6));
        // Down from 1 to 0 over 4 stereo frames: both sides of a frame
        // alike, each frame quieter, the last at 0.
        let mut down = vec![1.0f32; 8];
        turn(&mut down, 1.0, 0.0);
        assert_eq!(down, [0.75, 0.75, 0.5, 0.5, 0.25, 0.25, 0.0, 0.0]);
    }

    #[test]
    fn the_dj_sends_the_music_as_loud_as_everyone_set_it() {
        let (music, audio, _rt) = a_music();
        music.set_volume(0.5);
        let local = audio.screen_peer(5);
        let (pcm_tx, mut pcm_rx) = tokio::sync::mpsc::channel::<Pcm>(500);
        let (sp_tx, _sp_rx) = unbounded_channel::<Packet>();
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let feeder = std::thread::spawn(move || {
            for _ in 0..12 {
                if pcm_tx.blocking_send(loud_chunk()).is_err() {
                    break;
                }
            }
        });
        paced_encoder(
            Arc::new(crate::voice::audio::ScreenSound::new(sp_tx)),
            &mut pcm_rx,
            &stop,
            &paused,
            &local,
            music.clone(),
            "song".into(),
            0.0,
        );
        feeder.join().unwrap();
        // What the DJ hears is what went out: 0.3 at half.
        let heard = local.queued_samples();
        assert!(!heard.is_empty());
        assert!(
            heard.iter().all(|s| (s.abs() - 0.15).abs() < 1e-6),
            "{:?}",
            &heard[..4]
        );
        // Everyone learns it, and the speaker knows whose sound is the
        // song.
        assert_eq!(music.view().volume, 0.5);
        music.post(
            Item {
                id: "5-a".into(),
                url: "https://youtu.be/a".into(),
                title: "a".into(),
                uploader: None,
                duration: None,
                service: "YouTube".into(),
                by: 7,
                by_name: "x".into(),
                cover: None,
            },
            Some(extractor::Extracted {
                service: extractor::Service::YouTube,
                title: "a".into(),
                uploader: None,
                duration: None,
                stream_url: String::new(),
                ext: String::new(),
                hls: false,
                available_at: None,
                fast: true,
            }),
            Place::End,
        );
        assert_eq!(audio.music_from.load(Ordering::Relaxed), 7);
        music.deactivate();
        assert_eq!(audio.music_from.load(Ordering::Relaxed), 0);
        assert_eq!(music.view().volume, 1.0, "the next call starts as it comes");
    }

    #[test]
    fn links_go_in_in_the_order_they_were_pasted() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let order = tokio::sync::watch::Sender::new(0u64);
        let done = Arc::new(Mutex::new(Vec::new()));
        // The second one is read first; the first one still goes first.
        let mut tasks = Vec::new();
        for (ticket, ms) in [(0u64, 120u64), (1, 10), (2, 60)] {
            let (order, done) = (order.clone(), done.clone());
            tasks.push(rt.spawn(async move {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                let mut turn = order.subscribe();
                let _ = turn.wait_for(|next| *next >= ticket).await;
                done.lock().unwrap().push(ticket);
                order.send_modify(|next| *next = (*next).max(ticket + 1));
            }));
        }
        rt.block_on(async {
            for t in tasks {
                t.await.unwrap();
            }
        });
        assert_eq!(*done.lock().unwrap(), [0, 1, 2]);
    }
}
