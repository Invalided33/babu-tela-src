//! `"Babu Tela.exe" --smoke-report=FILE` runs the app for real, waits for it
//! to connect, plays a few scripted steps, saves a picture of the window
//! next to FILE (FILE.png), writes what it saw to FILE and quits.
//!
//! PROSA_SMOKE_TOKEN signs in with a given session (without saving it);
//! PROSA_SMOKE_ACTIONS is a list of steps separated by `|`, for example
//! `go:first-server|open:settings`. See `Smoke::act` for the steps.
//! PROSA_SMOKE_ACTIVATE clicks a notification (see the `activate` step) as
//! the app starts, before it is connected.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::core::{
    Core, ErrTo, FormId, FriendTab, Gate, Modal, Phase, Pop, PopKind, ShareTab, StickerTab, Then,
    View,
};
use crate::net::Req;

/// Where things were drawn on the last frame, by name, for the steps that
/// point, click and type as a person would (`hover:`, `click:`). Only
/// filled in this test mode.
static TARGETS: LazyLock<Mutex<HashMap<String, egui::Rect>>> = LazyLock::new(Default::default);

/// Notes where `name` was drawn this frame, for `click:<name>` (in this
/// test mode only; `name` is not even made otherwise). The names: every
/// button by its text (`botao:Criar`), the server menu's items
/// (`menu:Criar canal`), and in the side list the server's name at the top
/// (`cabecalho`), a channel's row (`canal:geral`), its gear
/// (`engrenagem:geral`, there while the pointer is on the row) and a
/// category's "+" (`mais:Canais de voz`).
pub fn target(name: impl FnOnce() -> String, rect: egui::Rect) {
    if active() {
        TARGETS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name(), rect);
    }
}

/// Where target `name` was drawn on the last frame.
fn target_rect(name: &str) -> Option<egui::Rect> {
    TARGETS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(name)
        .copied()
}

/// The page that `who` (a user name) shares and I see now: their screen,
/// or the slide of their presentation on screen (the one they are on).
fn ink_page(core: &Core, who: &str) -> Option<crate::ink::Page> {
    let uid = core
        .users
        .values()
        .find(|u| u.username == who)
        .map(|u| u.id)
        .or_else(|| core.me.as_ref().filter(|m| m.username == who).map(|m| m.id))?;
    let ink = core.voice.ink();
    if let Some(surface) = ink.screen_of(uid) {
        return Some(crate::ink::Page { surface, n: 0 });
    }
    let slides = core.voice.slides();
    let view = if uid == core.me_id() {
        slides.mine()
    } else {
        slides
            .theirs()
            .into_iter()
            .find(|v| v.owner == crate::slides::Owner::Them(uid))
    }?;
    let surface = ink.slides_of(uid, view.id)?;
    Some(crate::ink::Page {
        surface,
        n: view.at as u32,
    })
}

/// A point for `hover:`/`click:`: `<x>:<y>` in points, or the middle of a
/// target drawn on the last frame.
fn point(arg: &str) -> Option<egui::Pos2> {
    if let Some((x, y)) = arg.split_once(':')
        && let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>())
    {
        return Some(egui::pos2(x, y));
    }
    TARGETS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(arg)
        .map(|r| r.center())
}

enum Stage {
    WaitReady,
    Settle(Instant),
    Act(usize, Instant),
    /// Since when the picture is awaited, and when it was last asked for.
    Shoot(Instant, Instant),
}

pub struct Smoke {
    report: PathBuf,
    actions: Vec<String>,
    started: Instant,
    stage: Stage,
    done: Vec<String>,
    shot: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
    /// PROSA_SMOKE_ACTIVATE: a click on a notification made as the app
    /// starts, before it is connected, the way Windows hands one over
    /// when it starts the app for it.
    early_click: Option<String>,
    /// How the last click on a notification went ("ok" or why not).
    clicked: Arc<Mutex<Option<String>>>,
    /// What Windows kept of a test notification (its launch), or why not.
    toast_history: Arc<Mutex<Option<serde_json::Value>>>,
    /// What the notification center held of this app at the last
    /// `central` step, or why it could not be read.
    center: Arc<Mutex<Option<serde_json::Value>>>,
    /// The call as it was at the `note` steps, by label.
    notes: serde_json::Map<String, serde_json::Value>,
    /// Since when a step that waits (`holds`) has been holding the run.
    holding: Option<Instant>,
    /// When the `mark` steps happened (milliseconds since 1970), so the
    /// measurements of `cargo xtask medir` can cut the run into phases.
    marks: serde_json::Map<String, serde_json::Value>,
    /// The messages a `burst` step still has to send.
    burst: Option<Burst>,
    /// Input of the `hover`, `click`, `keys` and `enter` steps still to
    /// give the window, one batch a frame (a press and its release in the
    /// same frame would not be a click).
    input: VecDeque<Vec<egui::Event>>,
    /// The targets the steps asked for that were not on the screen.
    misses: Vec<String>,
    /// The invite link `guardar-convite` kept, for "{convite}" in a message.
    invite: Option<String>,
}

/// Messages sent one after another, each saying when it left.
struct Burst {
    left: usize,
    every: Duration,
    next: Instant,
    sent: usize,
}

/// Time between steps, for the server to answer and the screen to settle.
const STEP: Duration = Duration::from_millis(1500);

/// Whether the app runs in this test mode (some test-only doors open only
/// then, like playing a file from the disk).
pub fn active() -> bool {
    static ACTIVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ACTIVE.get_or_init(|| {
        std::env::args()
            .skip(1)
            .any(|a| a.starts_with("--smoke-report="))
    })
}

impl Smoke {
    pub fn from_args() -> Option<Smoke> {
        let report = std::env::args()
            .skip(1)
            .find_map(|a| a.strip_prefix("--smoke-report=").map(PathBuf::from))?;
        let actions = std::env::var("PROSA_SMOKE_ACTIONS")
            .unwrap_or_default()
            .split('|')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        Some(Smoke {
            report,
            actions,
            started: Instant::now(),
            stage: Stage::WaitReady,
            done: Vec::new(),
            shot: Arc::new(Mutex::new(None)),
            early_click: std::env::var("PROSA_SMOKE_ACTIVATE")
                .ok()
                .filter(|s| !s.is_empty()),
            clicked: Arc::new(Mutex::new(None)),
            toast_history: Arc::new(Mutex::new(None)),
            center: Arc::new(Mutex::new(None)),
            notes: serde_json::Map::new(),
            holding: None,
            marks: serde_json::Map::new(),
            burst: None,
            input: VecDeque::new(),
            misses: Vec::new(),
            invite: None,
        })
    }

    pub fn frame(&mut self, ctx: &egui::Context, core: &mut Core) {
        self.step(ctx, core);
        // Drawn again from here on: what is not drawn this frame is gone.
        TARGETS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        ctx.request_repaint_after(self.next_wake());
    }

    /// Gives the window the next batch of the steps' input (from
    /// `raw_input_hook`, before the frame).
    pub fn feed(&mut self, raw: &mut egui::RawInput) {
        if let Some(batch) = self.input.pop_front() {
            raw.events.extend(batch);
        }
    }

    /// When the run needs a frame again. Measuring, only when a step is
    /// due, so an idle app is measured idle; otherwise ten times a second.
    fn next_wake(&self) -> Duration {
        let often = Duration::from_millis(100);
        if !self.input.is_empty() {
            return Duration::from_millis(1);
        }
        if !crate::probe::on() {
            return often;
        }
        let now = Instant::now();
        let until = match &self.stage {
            Stage::Act(i, _) => self
                .actions
                .get(*i)
                .and_then(|s| s.strip_prefix("until:"))
                .and_then(|ms| ms.parse::<f64>().ok()),
            _ => None,
        };
        match (&self.stage, &self.burst, until) {
            (_, Some(b), _) => b.next.saturating_duration_since(now),
            (Stage::Act(_, at), None, Some(ms)) => {
                let wall =
                    Duration::from_secs_f64((ms - crate::probe::wall_ms()).max(0.0) / 1000.0);
                wall.max((*at + STEP).saturating_duration_since(now))
            }
            (Stage::Act(..), None, None) if self.holding.is_some() => often,
            (Stage::Act(_, at), None, None) => (*at + STEP).saturating_duration_since(now),
            _ => often,
        }
        .max(Duration::from_millis(1))
    }

    fn step(&mut self, ctx: &egui::Context, core: &mut Core) {
        // PROSA_SMOKE_SECONDS gives a long run (a big upload) more time.
        let limit = std::env::var("PROSA_SMOKE_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(90);
        if self.started.elapsed() > Duration::from_secs(limit) {
            self.finish(core, None, "tempo esgotado");
        }
        match self.stage {
            Stage::WaitReady => {
                if let Some(target) = self.early_click.take() {
                    self.click(launch_for(core, &target));
                }
                // The startup update's screen is a screen to see as well.
                let settled = core.phase == Phase::Ready
                    || (core.phase == Phase::Auth && !core.api.signed_in())
                    || matches!(core.gate, Gate::Updating { .. });
                // Settles anyway after a while, so a run that never connects
                // still reports what it saw.
                if settled || self.started.elapsed() > Duration::from_secs(45) {
                    self.stage = Stage::Settle(Instant::now());
                }
            }
            Stage::Settle(at) => {
                if at.elapsed() > Duration::from_millis(2500) {
                    self.stage = Stage::Act(0, Instant::now() - STEP);
                }
            }
            Stage::Act(i, at) => {
                if at.elapsed() < STEP {
                    return;
                }
                if let Some(step) = self.actions.get(i).cloned() {
                    if self.holds(core, &step) {
                        return;
                    }
                    let wait = self.act(core, &step);
                    self.done.push(step);
                    self.stage = Stage::Act(i + 1, Instant::now() + wait);
                } else {
                    self.ask_for_shot(ctx);
                    self.stage = Stage::Shoot(Instant::now(), Instant::now());
                }
            }
            Stage::Shoot(at, asked) => {
                // A frame the graphics card dropped takes the request
                // with it: asked again until a picture comes.
                if asked.elapsed() > Duration::from_millis(1500) {
                    crate::logln!("smoke: a imagem da janela não veio; pedindo de novo");
                    self.ask_for_shot(ctx);
                    self.stage = Stage::Shoot(at, Instant::now());
                }
                let shot = self
                    .shot
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take();
                if let Some(image) = shot {
                    let path = self.report.with_extension("png");
                    let [w, h] = image.size;
                    let saved =
                        image::RgbaImage::from_raw(w as u32, h as u32, image.as_raw().to_vec())
                            .is_some_and(|img| img.save(&path).is_ok());
                    self.finish(core, saved.then_some(path), "");
                } else if at.elapsed() > Duration::from_secs(6) {
                    self.finish(core, None, "sem captura de tela");
                } else {
                    ctx.request_repaint();
                }
            }
        }
    }

    /// Asks for a picture of the window, which the next frame drawn takes.
    fn ask_for_shot(&self, ctx: &egui::Context) {
        let slot = self.shot.clone();
        let wake = ctx.clone();
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
            egui::ScreenshotCallback::new(move |image| {
                *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(image);
                wake.request_repaint();
            }),
        ));
    }

    /// Steps that wait for something hold the run, checked on every frame,
    /// until it happens or their time is up. `wait-sent:<seconds>`: every
    /// message with files has gone out (or failed). `burst:<n>:<ms>`: n
    /// messages, one every ms, each saying when it left (`medir:<ms>:<i>`),
    /// for `cargo xtask medir`.
    fn holds(&mut self, core: &mut Core, step: &str) -> bool {
        // until:<ms since 1970>: copies of the app measured together take
        // their steps at the same moments.
        if let Some(at) = step.strip_prefix("until:") {
            return crate::probe::wall_ms() < at.parse().unwrap_or(0.0);
        }
        if let Some(rest) = step.strip_prefix("burst:") {
            let (n, every) = rest.split_once(':').unwrap_or((rest, "1100"));
            let burst = self.burst.get_or_insert_with(|| Burst {
                left: n.parse().unwrap_or(10),
                every: Duration::from_millis(every.parse().unwrap_or(1100)),
                next: Instant::now(),
                sent: 0,
            });
            if burst.left == 0 {
                self.burst = None;
                return false;
            }
            if Instant::now() >= burst.next {
                if let Some(cid) = core.view.channel() {
                    *core.draft(cid) =
                        format!("medir:{:.1}:{}", crate::probe::wall_ms(), burst.sent);
                    core.send_message();
                }
                burst.sent += 1;
                burst.left -= 1;
                burst.next += burst.every;
            }
            return true;
        }
        // wait-emoji:<seconds>: the emoji list is in (or failed), or the
        // time is up.
        if let Some(secs) = step.strip_prefix("wait-emoji:") {
            let since = *self.holding.get_or_insert_with(Instant::now);
            let limit = Duration::from_secs(secs.parse().unwrap_or(60));
            if matches!(core.emoji.now(), crate::emoji::Now::Loading) && since.elapsed() < limit {
                core.emoji.want();
                return true;
            }
            self.holding = None;
            return false;
        }
        // wait-anims:<n>:<seconds>: n sticker animations are ready to show
        // (for a picture with them moving), or the time is up.
        if let Some(rest) = step.strip_prefix("wait-anims:") {
            let (n, secs) = rest.split_once(':').unwrap_or((rest, "20"));
            let since = *self.holding.get_or_insert_with(Instant::now);
            let ready = core.giphy.report()["anims"].as_u64().unwrap_or(0);
            let limit = Duration::from_secs(secs.parse().unwrap_or(20));
            if ready < n.parse().unwrap_or(1) && since.elapsed() < limit {
                return true;
            }
            self.holding = None;
            return false;
        }
        // wait-direto-msg:<seconds>: a message of someone else's with a file
        // sent directly (direct/) is in the open conversation.
        if let Some(secs) = step.strip_prefix("wait-direto-msg:") {
            let none = newest_direct(core).is_none();
            return self.hold_while(secs, 60, none);
        }
        // wait-direto-pct:<pct>:<seconds>: the newest download of a file
        // sent directly is that far (or no longer going).
        if let Some(rest) = step.strip_prefix("wait-direto-pct:") {
            let (pct, secs) = rest.split_once(':').unwrap_or((rest, "120"));
            let pct: f64 = pct.parse().unwrap_or(50.0);
            let report = core.direct.report();
            let far = report["downloads"]
                .as_array()
                .and_then(|l| l.last())
                .is_some_and(|d| {
                    let size = d["size"].as_f64().unwrap_or(0.0);
                    let done = d["done"].as_f64().unwrap_or(0.0);
                    d["state"] != "active" || done * 100.0 >= pct * size
                });
            return self.hold_while(secs, 120, !far);
        }
        // wait-direto:<seconds>: no download of a file sent directly is
        // going any more (whole, failed or paused).
        if let Some(secs) = step.strip_prefix("wait-direto:") {
            let going = core.direct.report()["downloads"]
                .as_array()
                .is_some_and(|l| l.iter().any(|d| d["state"] == "active"));
            return self.hold_while(secs, 600, going);
        }
        // wait-servido:<n>:<seconds>: n sends of my files sent directly
        // went out whole.
        if let Some(rest) = step.strip_prefix("wait-servido:") {
            let (n, secs) = rest.split_once(':').unwrap_or((rest, "600"));
            let whole = core.direct.report()["completed"].as_u64().unwrap_or(0);
            return self.hold_while(secs, 600, whole < n.parse().unwrap_or(1));
        }
        // wait-slides:<seconds>: the presentation in the call went whole:
        // all of someone else's slides are here, or, presenting, every
        // slide of mine went to everyone receiving it.
        if let Some(secs) = step.strip_prefix("wait-slides:") {
            let report = core.voice.slides().report();
            let mine = &report["mine"];
            let whole = if mine.is_null() {
                report["theirs"].as_array().is_some_and(|l| {
                    l.iter().any(|t| {
                        let count = t["count"].as_u64().unwrap_or(0);
                        count > 0 && t["received"].as_u64() == Some(count)
                    })
                })
            } else {
                let count = mine["count"].as_u64().unwrap_or(0);
                mine["sentTo"].as_object().is_some_and(|to| {
                    count > 0 && !to.is_empty() && to.values().all(|n| n.as_u64() == Some(count))
                })
            };
            return self.hold_while(secs, 120, !whole);
        }
        // wait-musica:<seconds>: the song at the head of the queue plays
        // (or no link is being read and the queue is empty: it failed).
        if let Some(secs) = step.strip_prefix("wait-musica:") {
            let view = core.music.view();
            let waiting = if view.items.is_empty() {
                core.music.extracting() > 0
            } else {
                view.elapsed <= 0.0
            };
            return self.hold_while(secs, 120, waiting);
        }
        // wait-colado:<seconds>: every picture pasted is on the next
        // message (or failed); wait-copiado:<seconds>: every "Copiar
        // imagem" is on the clipboard (or failed).
        if let Some(secs) = step.strip_prefix("wait-colado:") {
            return self.hold_while(secs, 30, core.pasting > 0);
        }
        if let Some(secs) = step.strip_prefix("wait-copiado:") {
            return self.hold_while(secs, 30, !core.copying.is_empty());
        }
        // wait-salvo:<seconds>: every file saved with "Baixar" is down (or
        // failed).
        if let Some(secs) = step.strip_prefix("wait-salvo:") {
            let going = core
                .saves
                .values()
                .any(|s| matches!(s, crate::core::Saved::Going(_)));
            return self.hold_while(secs, 60, going);
        }
        // wait-quadro:<seconds>: the board of tasks on screen came, and
        // nothing of mine on it is still on its way.
        if let Some(secs) = step.strip_prefix("wait-quadro:") {
            let settled = board_on_screen(core)
                .and_then(|cid| core.boards.get(&cid))
                .is_some_and(|b| b.loaded && !b.loading && b.local.is_empty());
            return self.hold_while(secs, 30, !settled);
        }
        // wait-tarefa:<title>:<seconds>: a task with that title is on the
        // board on screen (someone else's, say), opened.
        if let Some(rest) = step.strip_prefix("wait-tarefa:") {
            let (title, secs) = rest.rsplit_once(':').unwrap_or((rest, "30"));
            let there = board_on_screen(core)
                .and_then(|cid| core.boards.get(&cid))
                .and_then(|b| crate::ui::tasks::find_task(b, title))
                .is_some();
            return self.hold_while(secs, 30, !there);
        }
        // wait-alvo:<seconds>:<target>: the target is on the screen (an
        // invite's card once its server came, `convite:<server>`).
        if let Some(rest) = step.strip_prefix("wait-alvo:") {
            let (secs, name) = rest.split_once(':').unwrap_or(("30", rest));
            let there = target_rect(name).is_some();
            return self.hold_while(secs, 30, !there);
        }
        let Some(secs) = step.strip_prefix("wait-sent:") else {
            return false;
        };
        let limit = Duration::from_secs(secs.parse().unwrap_or(60));
        let since = *self.holding.get_or_insert_with(Instant::now);
        if !core.sending.is_empty() && since.elapsed() < limit {
            return true;
        }
        self.holding = None;
        false
    }

    /// The call's music as this copy has it: the queue, the volume for
    /// everyone and mine, how loud it plays here, and how long the last
    /// song added here took.
    fn music_report(&self, core: &Core) -> serde_json::Value {
        let mut music = core.music.report();
        let (level, from) = core.voice.music_level();
        music["mine"] = json!(core.music_volume());
        music["window"] = json!(core.music_window);
        music["level"] = json!(level);
        music["from"] = json!(from);
        music
    }

    /// `text` with "{convite}" turned into the invite link kept by
    /// `guardar-convite`.
    fn with_invite(&self, text: &str) -> String {
        match &self.invite {
            Some(link) => text.replace("{convite}", link),
            None => text.to_owned(),
        }
    }

    /// Holds the run while `waiting`, for at most `secs` seconds (`default`
    /// when it does not say).
    fn hold_while(&mut self, secs: &str, default: u64, waiting: bool) -> bool {
        let since = *self.holding.get_or_insert_with(Instant::now);
        let limit = Duration::from_secs(secs.parse().unwrap_or(default));
        if waiting && since.elapsed() < limit {
            return true;
        }
        self.holding = None;
        false
    }

    /// Runs one step; returns how much longer than usual to wait after it.
    fn act(&mut self, core: &mut Core, step: &str) -> Duration {
        let (verb, arg) = step.split_once(':').unwrap_or((step, ""));
        match (verb, arg) {
            ("go", "home") => core.go_to(View::HOME),
            ("go", "first-server") => {
                if let Some(id) = core.servers.first().map(|s| s.id) {
                    core.go_to(View::Server {
                        server: id,
                        channel: None,
                    });
                }
            }
            ("go", "first-dm") => {
                if let Some(id) = core.dms.first().map(|d| d.id) {
                    core.go_to(View::Home { channel: Some(id) });
                }
            }
            // The first text channel of the open server (a call goes on in
            // the background).
            ("go", "text") => {
                let target = core.current_server().and_then(|s| {
                    s.channels
                        .iter()
                        .find(|c| c.has_messages())
                        .map(|c| (s.id, c.id))
                });
                if let Some((server, channel)) = target {
                    core.go_to(View::Server {
                        server,
                        channel: Some(channel),
                    });
                }
            }
            ("go", "voice") => {
                let target = core.current_server().and_then(|s| {
                    s.channels
                        .iter()
                        .find(|c| c.is_voice())
                        .map(|c| (s.id, c.id))
                });
                if let Some((server, channel)) = target {
                    core.go_to(View::Server {
                        server,
                        channel: Some(channel),
                    });
                }
            }
            // musica:<link>: the link pasted in the music window (the call
            // must be on); volume-todos:<percent> and volume-meu:<percent>:
            // its two sliders.
            ("musica", link) => {
                let name = core
                    .me
                    .as_ref()
                    .map(|m| m.name().to_owned())
                    .unwrap_or_default();
                core.music.add_url(link.to_owned(), name);
            }
            ("volume-todos", pct) => {
                core.music
                    .set_volume(pct.parse::<f32>().unwrap_or(100.0) / 100.0);
            }
            ("volume-meu", pct) => {
                core.set_music_volume(pct.parse::<f32>().unwrap_or(100.0) / 100.0, true);
            }
            ("join", _) => {
                let target = core.current_server().and_then(|s| {
                    s.channels
                        .iter()
                        .find(|c| c.is_voice())
                        .map(|c| (s.id, c.id))
                });
                if let Some((sid, cid)) = target {
                    core.open_channel(sid, cid);
                }
                return Duration::from_secs(3);
            }
            ("tab", tab) => {
                core.go_to(View::HOME);
                core.friend_tab = match tab {
                    "all" => FriendTab::All,
                    "pending" => FriendTab::Pending,
                    "blocked" => FriendTab::Blocked,
                    "add" => FriendTab::Add,
                    _ => FriendTab::Online,
                };
            }
            ("open", "settings") => core.open_settings(),
            // aba-config:<key> opens that section of Configurações
            // (core.rs `SettingsTab::key`).
            ("aba-config", key) => {
                if let Some(crate::core::Modal::Settings { tab, .. }) = &mut core.modal
                    && let Some(t) = crate::core::SettingsTab::ALL
                        .iter()
                        .find(|t| t.key() == key)
                {
                    *tab = *t;
                }
            }
            // config-servidor:<key> opens the settings of the server on
            // screen at that section (core.rs `ServerTab::key`).
            ("config-servidor", key) => {
                if let Some(sid) = core.view.server()
                    && let Some(t) = crate::core::ServerTab::ALL.iter().find(|t| t.key() == key)
                {
                    core.open_server_settings_at(sid, *t);
                }
            }
            // silenciar-canal:<name> silences (or not) a channel of the
            // server on screen, as its right-click menu does.
            ("silenciar-canal", name) => {
                let cid = core
                    .current_server()
                    .and_then(|s| s.channels.iter().find(|c| c.label() == name))
                    .map(|c| c.id);
                if let Some(cid) = cid {
                    core.toggle_mute_channel(cid);
                }
            }
            // apelido:<text> saves my nickname in the server on screen
            // (empty: my name again).
            ("apelido", nick) => {
                if let Some(sid) = core.view.server() {
                    if let Some(crate::core::Modal::Nick { nick: field, .. }) = &mut core.modal {
                        *field = nick.to_owned();
                    }
                    core.set_nick(sid, nick.to_owned());
                }
            }
            // menu-canal:<name> opens a channel's right-click menu, under
            // its row.
            ("menu-canal", name) => {
                let cid = core
                    .current_server()
                    .and_then(|s| s.channels.iter().find(|c| c.label() == name))
                    .map(|c| c.id);
                let anchor = target_rect(&format!("canal:{name}"));
                if let (Some(cid), Some(rect)) = (cid, anchor) {
                    core.pop = Some(crate::core::Pop {
                        kind: crate::core::PopKind::ChannelMenu(cid),
                        anchor: egui::Rect::from_min_size(rect.center(), egui::Vec2::ZERO),
                    });
                }
            }
            // menu-trilho opens the server's menu in the rail, by
            // the server on screen.
            ("menu-trilho", _) => {
                let anchor = core
                    .current_server()
                    .and_then(|s| target_rect(&format!("servidor:{}", s.name)));
                if let (Some(sid), Some(rect)) = (core.view.server(), anchor) {
                    core.pop = Some(crate::core::Pop {
                        kind: crate::core::PopKind::RailMenu(sid),
                        anchor: egui::Rect::from_min_size(rect.center(), egui::Vec2::ZERO),
                    });
                }
            }
            ("open", "notificacoes") => {
                if let Some(sid) = core.view.server() {
                    core.open_notify_settings(sid);
                }
            }
            ("open", "apelido") => {
                if let Some(sid) = core.view.server() {
                    core.open_nick(sid);
                }
            }
            // tema:<base>:<accent>, each a hex colour or "-" for the app's
            // own: the theme Configurações > Aparência sets.
            ("tema", rest) => {
                let rgb = |v: &str| crate::theme::parse_hex(v).map(|c| [c.r(), c.g(), c.b()]);
                let (base, accent) = rest.split_once(':').unwrap_or((rest, "-"));
                core.set_theme(rgb(base), rgb(accent));
            }
            ("open", "music") => core.open_music(),
            // musica-ir:artista:<id>, album:<id> or busca:<text>: a page of
            // the music window.
            ("musica-ir", page) => {
                use crate::ui::music::Screen;
                let (kind, value) = page.split_once(':').unwrap_or((page, ""));
                let id = value.parse::<u64>().unwrap_or(0);
                match kind {
                    "artista" => core.music_ui.go(Screen::Artist(id)),
                    "album" => core.music_ui.go(Screen::Album(id)),
                    "playlist" => core.music_ui.go(Screen::Playlist(id)),
                    "busca" => core.music_ui.go(Screen::Search(value.to_owned())),
                    "curtidas" => core.music_ui.go(Screen::Liked),
                    "perfil" => core.music_ui.go(Screen::Profile),
                    "emalta" => core.music_ui.go(Screen::Charts),
                    "buscar" => core.music_ui.go(Screen::Browse),
                    "genero" => core.music_ui.go(Screen::Genre(id)),
                    "letra" => core.music_ui.go(Screen::Lyrics),
                    "artistas" => core.music_ui.go(Screen::Artists),
                    _ => core.music_ui.go(Screen::Home),
                }
            }
            // musica-digitar:<text>: typed in the music window's field (the
            // suggestions open under it); with nothing, the field takes the
            // keyboard empty and the recent searches show.
            ("musica-digitar", text) => {
                core.music_field = text.to_owned();
                core.music_focus = true;
                if text.is_empty() {
                    core.music_ui.show_recent();
                } else {
                    core.music_suggest_open = true;
                    core.music.suggest(text);
                }
            }
            // musica-flow:<mood>: a Flow tile clicked.
            ("musica-flow", mood) => {
                if let Some(m) = crate::music::catalog::MOODS.iter().find(|m| m.key == mood) {
                    let name = core
                        .me
                        .as_ref()
                        .map(|m| m.name().to_owned())
                        .unwrap_or_default();
                    core.music.start_flow(m, name);
                }
            }
            // musica-arrastar: the last song of the queue held, as a drag
            // does, so the picture shows the line where it would go.
            ("musica-arrastar", _) => {
                let last = core.music.view().items.back().map(|i| i.id.clone());
                core.music_ui.hold_in_queue(last);
            }
            // musica-youtube:<browser>: "Conectar YouTube" (auto: the first
            // browser that works).
            ("musica-youtube", b) => {
                let b = (b != "auto").then(|| b.to_owned());
                core.music.connect_youtube(b, false);
            }
            // musica-pular:<seconds>: the time bar clicked there.
            ("musica-pular", secs) => core.music.seek(secs.parse().unwrap_or(0.0)),
            // musica-menu: the menu of the song playing, over the window.
            ("musica-menu", _) => {
                if let Some(now) = core.music.now_playing() {
                    let at = core.ctx.content_rect().center();
                    core.music_ui
                        .show_menu(crate::music::Music::found_of(&now), at);
                }
            }
            // musica-busca:<name>: what a search by that name found plays
            // (as a click on its first song would).
            ("musica-busca", q) => {
                let (music, q) = (core.music.clone(), q.to_owned());
                let name = core
                    .me
                    .as_ref()
                    .map(|m| m.name().to_owned())
                    .unwrap_or_default();
                core.rt.spawn(async move {
                    match crate::music::catalog::search(&q).await {
                        Ok(r) => music.play_many(
                            r.tracks.into_iter().take(5).collect(),
                            crate::music::Place::Now,
                            name,
                        ),
                        Err(e) => crate::logln!("smoke: musica-busca: {e}"),
                    }
                });
            }
            // "Continuar com o Google" on the sign-in card. With
            // BABUTELA_GOOGLE_AUTH_URL, a fake Google answers instead of the
            // browser (google.rs).
            ("google", _) => {
                core.google_sign_in();
                return Duration::from_secs(4);
            }
            ("logout", _) => {
                core.logout(false);
                return Duration::from_secs(1);
            }
            // scroll-modal:<px> scrolls the open dialog (to the end with
            // a large number), for the picture.
            ("scroll-modal", px) => core.modal_scroll = Some(px.parse().unwrap_or(100_000.0)),
            ("open", "server-settings") => {
                if let Some(sid) = core.view.server() {
                    core.open_server_settings(sid);
                }
            }
            ("open", "add-server") => core.open_modal(Modal::AddServer {
                name: String::new(),
                code: String::new(),
            }),
            ("open", "licencas") => core.open_modal(Modal::Licenses),
            ("open", "profile") => {
                let uid = core.me_id();
                core.open_modal(Modal::Profile { uid });
            }
            // perfil:<user name> opens their profile, as a click on them in
            // the members' list does.
            ("perfil", who) => {
                match core
                    .users
                    .values()
                    .find(|u| u.username == who)
                    .map(|u| u.id)
                {
                    Some(uid) => core.open_modal(Modal::Profile { uid }),
                    None => self.misses.push(step.to_owned()),
                }
            }
            ("open", "edit-channel") => {
                if let Some(cid) = core.view.channel() {
                    core.open_edit_channel(cid);
                }
            }
            ("pop", "server-menu") => {
                core.pop = Some(Pop {
                    kind: PopKind::ServerMenu,
                    anchor: egui::Rect::from_min_size(
                        egui::pos2(80.0, 40.0),
                        egui::vec2(240.0, 50.0),
                    ),
                });
            }
            // The composer's emoji picker, opened by its button at the
            // bottom right of the conversation.
            ("pop", "emoji") => {
                let window = core.ctx.content_rect();
                core.open_emoji(
                    PopKind::Emoji,
                    egui::Rect::from_min_size(
                        egui::pos2(window.right() - 24.0 - 34.0, window.bottom() - 22.0 - 34.0),
                        egui::vec2(34.0, 34.0),
                    ),
                );
            }
            // The reaction picker of the newest message in the open
            // channel, opened from the middle of the window.
            ("pop", "react") => {
                let last = core
                    .view
                    .channel()
                    .and_then(|c| core.msgs.get(&c))
                    .and_then(|m| m.list.last())
                    .map(|m| m.id);
                if let Some(mid) = last {
                    let center = core.ctx.content_rect().center();
                    core.open_emoji(
                        PopKind::React(mid),
                        egui::Rect::from_min_size(
                            center - egui::vec2(0.0, 200.0),
                            egui::vec2(28.0, 28.0),
                        ),
                    );
                } else {
                    // Without a message the keys typed next would go to
                    // the composer instead.
                    self.misses.push(step.to_owned());
                }
            }
            // The sticker picker, opened by the composer's button: next to
            // the emoji one, at the bottom right of the conversation.
            ("pop", "sticker") => {
                let window = core.ctx.content_rect();
                core.open_stickers(egui::Rect::from_min_size(
                    egui::pos2(window.right() - 24.0 - 68.0, window.bottom() - 22.0 - 34.0),
                    egui::vec2(34.0, 34.0),
                ));
            }
            // sticker-search:<words> searches in the open picker, at once.
            ("sticker-search", words) => {
                core.sticker_query = words.to_owned();
                core.sticker_typed = None;
                return Duration::from_secs(1);
            }
            // sticker-tab:favoritas or sticker-tab:em-alta.
            ("sticker-tab", tab) => {
                core.sticker_query.clear();
                core.sticker_tab = if tab == "favoritas" {
                    StickerTab::Favorites
                } else {
                    StickerTab::Trending
                };
            }
            // send-sticker:<GIPHY id>, or :first for the picker's first.
            ("send-sticker", id) => {
                if let Some(id) = sticker_for(core, id) {
                    core.send_sticker(&id);
                }
                return Duration::from_secs(2);
            }
            // favorite:<GIPHY id> (or :first) keeps it, or lets it go.
            ("favorite", id) => {
                if let Some(id) = sticker_for(core, id) {
                    core.toggle_favorite(&id);
                }
                return Duration::from_secs(2);
            }
            // sticker-message:<GIPHY id> (or :first) shows a message that
            // is this sticker in the open channel, as if someone had sent
            // it: tests the drawing without the server.
            ("sticker-message", id) => {
                if let (Some(cid), Some(id)) = (core.view.channel(), sticker_for(core, id)) {
                    let msg = crate::model::Message {
                        id: i64::MAX - 100 - self.done.len() as i64,
                        channel_id: cid,
                        author: core.me.clone(),
                        created: chrono::Utc::now().timestamp_millis(),
                        sticker: Some(id),
                        ..Default::default()
                    };
                    core.msgs.entry(cid).or_default().list.push(msg);
                    core.stick_bottom = true;
                }
            }
            ("create-server", name) => {
                core.call(
                    Req::post("/servers").with(json!({ "name": name })),
                    Then::Arrive,
                    ErrTo::Form(FormId::CreateServer),
                );
                return Duration::from_secs(3);
            }
            // Reacts to the newest message in the open channel.
            ("react", emoji) => {
                let last = core
                    .view
                    .channel()
                    .and_then(|c| core.msgs.get(&c))
                    .and_then(|m| m.list.last())
                    .map(|m| m.id);
                if let Some(mid) = last {
                    core.react(mid, emoji);
                }
                return Duration::from_secs(2);
            }
            // responder: "Responder" on the newest message in the open
            // channel, as its toolbar does.
            ("responder", _) => {
                let last = core
                    .view
                    .channel()
                    .and_then(|c| core.msgs.get(&c))
                    .and_then(|m| m.list.last())
                    .cloned();
                match last {
                    Some(m) => {
                        core.reply = Some(m);
                        core.focus_composer = true;
                    }
                    None => self.misses.push(step.to_owned()),
                }
            }
            // type:<text> and send:<text>: "{convite}" in the text is the
            // invite link `guardar-convite` kept.
            ("type", text) => {
                if let Some(cid) = core.view.channel() {
                    *core.draft(cid) = self.with_invite(text);
                }
            }
            ("send", text) => {
                if let Some(cid) = core.view.channel() {
                    *core.draft(cid) = self.with_invite(text);
                    core.send_message();
                }
                return Duration::from_secs(2);
            }
            // guardar-convite: keeps the link the invite's window shows
            // (`open:invite`), code and secret, for `send`.
            ("guardar-convite", _) => match &core.modal {
                Some(Modal::Invite { code }) => self.invite = Some(code.clone()),
                _ => self.misses.push(step.to_owned()),
            },
            // attach:<path>;<path>... puts files of this PC on the next
            // message, like the clip button.
            ("attach", paths) => {
                core.add_files(
                    paths
                        .split(';')
                        .filter(|p| !p.is_empty())
                        .map(PathBuf::from)
                        .collect(),
                );
            }
            // colar:<path>: the picture at <path> as if pasted (Ctrl+V), so
            // a test leaves the clipboard alone.
            ("colar", path) => match std::fs::read(path) {
                Ok(png) => {
                    let name = std::path::Path::new(path)
                        .file_name()
                        .map_or_else(|| "colado.png".into(), |n| n.to_string_lossy().into_owned());
                    core.pasted(name, png);
                }
                Err(_) => self.misses.push(step.to_owned()),
            },
            // gravar:<ms> records a voice message for that long (the
            // microphone of this PC), enviar-gravacao sends it.
            ("gravar", ms) => {
                core.start_memo();
                return Duration::from_millis(ms.parse().unwrap_or(2000));
            }
            ("enviar-gravacao", _) => {
                core.send_memo();
                return Duration::from_secs(3);
            }
            // tempo-proprio:<amount>:<unit> fills the time of one's own in the
            // window of the clock (`click:relogio`): unit 0 minutes, 1
            // hours, 2 days, 3 weeks, 4 months, 5 years (ttl.rs).
            ("tempo-proprio", what) => {
                let (amount, unit) = what.split_once(':').unwrap_or((what, "0"));
                if let Some(crate::core::Modal::Ttl {
                    amount: a,
                    unit: u,
                    error,
                    ..
                }) = &mut core.modal
                {
                    *a = amount.to_owned();
                    *u = unit.parse().unwrap_or(0);
                    *error = false;
                } else {
                    self.misses.push(step.to_owned());
                }
            }
            // remover-anexo:<i>: the X on the i-th file waiting to go.
            ("remover-anexo", i) => core.remove_file(i.parse().unwrap_or(0)),
            // The X on the newest send's bar.
            ("cancel-send", _) => {
                if let Some(id) = core.sending.last().map(|s| s.id) {
                    core.cancel_send(id);
                }
                return Duration::from_secs(2);
            }
            // wait-sent:<seconds> holds the run until every send is over,
            // and burst:<n>:<ms> until its messages went out (see `holds`);
            // nothing left to do once they get here.
            (
                "wait-sent" | "burst" | "until" | "wait-anims" | "wait-emoji" | "wait-direto-msg"
                | "wait-direto-pct" | "wait-direto" | "wait-servido" | "wait-salvo" | "wait-musica"
                | "wait-colado" | "wait-copiado" | "wait-slides" | "wait-quadro" | "wait-tarefa"
                | "wait-alvo",
                _,
            ) => {}
            // direto:on|off: the composer's "Enviar direto", for the files
            // attached next.
            ("direto", on) => core.direct_send = on == "on",
            // baixar:<folder>: downloads the newest file sent directly in
            // the open conversation (someone else's) into that folder, as
            // "Baixar" and its dialog would.
            ("baixar", folder) => match newest_direct(core) {
                Some((m, a)) => {
                    let path = PathBuf::from(folder).join(&a.name);
                    let (mid, cid, from) = (m.id, m.channel_id, m.author_id());
                    if let Err(e) = core.direct.download(&a, mid, cid, from, path) {
                        core.toast(e);
                    }
                }
                None => self.misses.push(step.to_owned()),
            },
            // pausar-direto / continuar-direto: "Pausar" and "Continuar" on
            // the newest download.
            ("pausar-direto" | "continuar-direto", _) => {
                let newest = core.direct.report()["downloads"]
                    .as_array()
                    .and_then(|l| l.last())
                    .and_then(|d| d["id"].as_str().map(str::to_owned));
                match newest {
                    Some(id) if verb == "pausar-direto" => core.direct.pause(&id),
                    Some(id) => core.direct.resume(&id),
                    None => self.misses.push(step.to_owned()),
                }
            }
            // cair: the app goes down at once, as in a crash: no report,
            // and nothing it holds is written or closed on the way out.
            ("cair", _) => {
                crate::logln!("smoke: o app cai aqui, de propósito");
                std::process::exit(3);
            }
            // emoji-search:<words> searches in the open emoji picker.
            ("emoji-search", words) => {
                core.emoji_query = words.to_owned();
                core.emoji_pairs = None;
            }
            // emoji-pares:<emoji> shows the tones of an emoji of two
            // people, one for each, as a right click on it does.
            ("emoji-pares", emoji) => core.emoji_pairs = Some(emoji.to_owned()),
            // emoji-tone:<0 to 5> gives the picker that skin tone.
            ("emoji-tone", t) => core.set_emoji_tone(t.parse().unwrap_or(0)),
            // emoji-tab:<n> goes to the picker's n-th tab (from 0).
            ("emoji-tab", n) => {
                core.emoji_query.clear();
                core.emoji_jump = n.parse().ok();
            }
            // mark:<label> notes when this moment came, for `cargo xtask
            // medir` to cut the run into phases.
            ("mark", label) => {
                self.marks
                    .insert(label.to_owned(), json!(crate::probe::wall_ms()));
                crate::probe::phase(label);
            }
            // place:<x>:<y>:<width>:<height> moves and sizes the window, so
            // copies of the app measured side by side do not cover each
            // other.
            ("place", rest) => {
                let n: Vec<f32> = rest.split(':').filter_map(|v| v.parse().ok()).collect();
                if let [x, y, w, h] = n[..] {
                    core.ctx
                        .send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(x, y)));
                    core.ctx
                        .send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
                }
            }
            // idioma:pt|en: switches the language, as the Settings picker
            // does; the whole interface redraws in it on the next frame.
            ("idioma", code) => {
                let lang = if code == "en" {
                    crate::lang::Lang::En
                } else {
                    crate::lang::Lang::Pt
                };
                core.set_language(lang);
            }
            // maximizar: the window maximized, as it opens outside the
            // tests; maximizar:off, back to its size.
            ("maximizar", off) => {
                core.ctx
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(off != "off"));
                return Duration::from_secs(1);
            }
            // tela-cheia:on|off: the call view's fullscreen button.
            ("tela-cheia", on) => {
                crate::ui::stage::set_fullscreen(&core.ctx, on == "on");
                return Duration::from_secs(2);
            }
            // parar-de-assistir:<user name> and assistir:<user name>: the
            // buttons on their screen share's tile (mine too: whether my
            // tile shows what I share).
            ("parar-de-assistir" | "assistir", who) => {
                match core
                    .users
                    .values()
                    .find(|u| u.username == who)
                    .map(|u| u.id)
                {
                    Some(uid) => core.voice.set_watching(uid, verb == "assistir"),
                    None => self.misses.push(step.to_owned()),
                }
                return Duration::from_secs(2);
            }
            // share:camera, share:screen (the main one), or
            // share:window:<part of its title>.
            ("share", kind) => {
                if kind == "self" {
                    // This very window (the measurements' stamp is drawn
                    // across its top).
                    if let Some(hwnd) = core.shell.hwnd() {
                        core.voice
                            .share(Some(crate::voice::sources::Source::Window(hwnd)));
                    }
                } else if let Some(title) = kind.strip_prefix("window:") {
                    let found = windows_capture::window::Window::enumerate()
                        .unwrap_or_default()
                        .into_iter()
                        .find(|w| w.title().is_ok_and(|t| t.contains(title)));
                    match found {
                        Some(w) => core.voice.share(Some(crate::voice::sources::Source::Window(
                            w.as_raw_hwnd() as isize,
                        ))),
                        None => crate::logln!("smoke: nenhuma janela com \"{title}\""),
                    }
                } else {
                    // Measuring, the main screen goes the way asked, to
                    // compare: share:screen through Graphics Capture and
                    // openh264 on the processor, share:screen-dxgi through
                    // Desktop Duplication instead (voice/dxgi.rs), and
                    // share:screen-zero all on the graphics card
                    // (voice/hw.rs). Otherwise all three are the usual
                    // share, on the card when it can.
                    crate::voice::dxgi::WANTED
                        .store(kind == "screen-dxgi", std::sync::atomic::Ordering::Relaxed);
                    crate::voice::hw::WANTED
                        .store(kind == "screen-zero", std::sync::atomic::Ordering::Relaxed);
                    let video = match kind {
                        "camera" => crate::model::Video::Camera,
                        _ => crate::model::Video::Screen,
                    };
                    core.voice.set_video(Some(video));
                }
                return Duration::from_secs(2);
            }
            // topo: this window above all others, so a whole screen shared
            // shows it whatever else is open (measuring a screen share needs
            // the stamp on the screen).
            ("topo", _) => {
                core.ctx
                    .send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                        egui::WindowLevel::AlwaysOnTop,
                    ));
            }
            // carimbo:on draws the measurements' stamp while a whole screen
            // is shared too (across this window, which then has to span the
            // screen's width).
            ("carimbo", on) => {
                crate::probe::STAMP_SCREEN.store(on == "on", std::sync::atomic::Ordering::Relaxed);
            }
            // zoom:<user name> enlarges their video in the open call view
            // (as a click on it does); "zoom:" alone puts it back.
            ("zoom", who) => {
                if let Some(cid) = core.view.channel() {
                    let uid = core
                        .users
                        .values()
                        .find(|u| !who.is_empty() && u.username == who)
                        .map(|u| u.id);
                    crate::ui::stage::set_zoom(&core.ctx, cid, uid);
                }
                return Duration::from_secs(1);
            }
            ("pop", "share") => {
                core.open_share();
                return Duration::from_secs(3);
            }
            // share-audio:on|off: whether the PC's sound goes with a
            // screen share (the share picker's box).
            ("share-audio", on) => core.set_share_audio(on == "on"),
            // qualidade:<720p30|1080p30|1080p60|source>: the share picker's
            // quality (a share going on starts again in it).
            ("qualidade", key) => {
                core.set_quality(key);
                return Duration::from_secs(2);
            }
            // device:input|output:<part of its name>, or "padrao" for
            // Windows' default, as the settings pick it (open:settings
            // first, which lists them).
            ("device", rest) => {
                let (kind, part) = rest.split_once(':').unwrap_or((rest, "padrao"));
                let list = core.audio_devices.as_ref().map(|d| {
                    if kind == "input" {
                        d.inputs.clone()
                    } else {
                        d.outputs.clone()
                    }
                });
                let device = if part == "padrao" {
                    None
                } else {
                    list.unwrap_or_default()
                        .into_iter()
                        .find(|d| d.name.contains(part))
                };
                if part != "padrao" && device.is_none() {
                    crate::logln!("smoke: nenhum dispositivo com \"{part}\"");
                } else if kind == "input" {
                    core.set_input_device(device);
                } else {
                    core.set_output_device(device);
                }
                return Duration::from_secs(2);
            }
            // ruido:ia|padrao|desligada: the noise suppression, as the
            // settings pick it.
            ("ruido", key) => match crate::voice::Noise::by_key(key) {
                Some(noise) => core.set_noise(noise),
                None => crate::logln!("smoke: supressão de ruído desconhecida: {key}"),
            },
            // silence:<user name>:voice|screen silences them here, as the
            // right-click menu does.
            ("silence", rest) => {
                let (who, what) = rest.split_once(':').unwrap_or((rest, "voice"));
                if let Some(uid) = core
                    .users
                    .values()
                    .find(|u| u.username == who)
                    .map(|u| u.id)
                {
                    let mut audio = core.person_audio(uid);
                    if what == "screen" {
                        audio.screen_muted = true;
                    } else {
                        audio.voice_muted = true;
                    }
                    core.set_person_audio(uid, audio, true);
                }
            }
            // person:<user name> opens their menu in the middle of the
            // window, for the picture.
            ("person", who) => {
                if let Some(uid) = core
                    .users
                    .values()
                    .find(|u| u.username == who)
                    .map(|u| u.id)
                {
                    let center = core.ctx.content_rect().center();
                    core.pop = Some(Pop {
                        kind: PopKind::Person(uid),
                        anchor: egui::Rect::from_min_size(center, egui::Vec2::ZERO),
                    });
                }
            }
            // Closes a window by its title, as if its X were clicked: tests
            // what happens to a share when the window goes away.
            ("close-window", title) => {
                let found = windows_capture::window::Window::enumerate()
                    .unwrap_or_default()
                    .into_iter()
                    .find(|w| w.title().is_ok_and(|t| t.contains(title)));
                if let Some(w) = found {
                    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
                    // SAFETY: posting a message to a window handle; a stale
                    // one just fails.
                    unsafe {
                        PostMessageW(w.as_raw_hwnd() as _, WM_CLOSE, 0, 0);
                    }
                }
                return Duration::from_secs(1);
            }
            // A message with these files of this PC attached (separated by
            // ";"), shown in the open channel as if someone had sent it:
            // tests the players without uploading anything.
            ("media", paths) => {
                if let Some(cid) = core.view.channel() {
                    let attachments = paths
                        .split(';')
                        .filter(|p| !p.is_empty())
                        .map(|p| {
                            let name = std::path::Path::new(p)
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
                            let kind = match ext.as_str() {
                                "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "wmv" => {
                                    crate::model::Kind::Video
                                }
                                "mp3" | "ogg" | "oga" | "opus" | "wav" | "m4a" | "aac" | "flac"
                                | "weba" => crate::model::Kind::Audio,
                                _ => crate::model::Kind::File,
                            };
                            crate::model::Attachment {
                                url: format!("file:///{}", p.replace('\\', "/")),
                                size: std::fs::metadata(p).map_or(0, |m| m.len() as i64),
                                name,
                                kind,
                                direct: None,
                                voice: None,
                            }
                        })
                        .collect();
                    let msg = crate::model::Message {
                        id: i64::MAX - 1,
                        channel_id: cid,
                        author: core.me.clone(),
                        created: chrono::Utc::now().timestamp_millis(),
                        attachments,
                        ..Default::default()
                    };
                    core.msgs.entry(cid).or_default().list.push(msg);
                }
            }
            // video-teste:<path> writes a moving 720p video there (once),
            // for `media:` to play.
            ("video-teste", path) => {
                let path = std::path::PathBuf::from(path);
                if !path.exists() {
                    // On a thread of its own: this one has COM set up for
                    // the window already, in another mode.
                    let made =
                        std::thread::spawn(move || crate::media::mf::write_test_video(&path, 12))
                            .join();
                    if let Ok(Err(e)) = made {
                        crate::logln!("vídeo de teste: {e}");
                    }
                }
            }
            // salvar:<n>:<path>: "Baixar" on the n-th attachment of the
            // newest message, with <path> as the place picked in its
            // dialog; abrir-anexo:<n>: a click on it to open it.
            ("salvar", rest) => {
                let (n, path) = rest.split_once(':').unwrap_or(("0", rest));
                match newest_attachment(core, n) {
                    Some(a) => core.start_save(a, PathBuf::from(path)),
                    None => self.misses.push(step.to_owned()),
                }
                return Duration::from_secs(2);
            }
            ("abrir-anexo", n) => {
                match newest_attachment(core, n) {
                    Some(a) => core.open_attachment(a),
                    None => self.misses.push(step.to_owned()),
                }
                return Duration::from_secs(2);
            }
            // abrir-link:<address>: opens it in the browser as a click on a
            // link in a message does, noting the moment (`link:<n>` in the
            // marks) for a test to time how soon the browser has it.
            ("abrir-link", url) => {
                let n = self.marks.keys().filter(|k| k.starts_with("link:")).count();
                self.marks
                    .insert(format!("link:{n}"), json!(crate::probe::wall_ms()));
                crate::ui::chat::open_external(url.to_owned());
            }
            // copiar-imagem:<n>: "Copiar imagem" on the n-th attachment of
            // the newest message (see wait-copiado).
            ("copiar-imagem", n) => match newest_attachment(core, n) {
                Some(a) => core.copy_image(a),
                None => self.misses.push(step.to_owned()),
            },
            // Plays the n-th attachment of the newest message.
            ("play", n) => {
                if let Some(a) = newest_attachment(core, n) {
                    core.media.play(&a.url, &a.name, a.kind);
                }
                return Duration::from_secs(2);
            }
            // seek:<n>:<seconds> moves the n-th attachment's player.
            ("seek", rest) => {
                let (n, t) = rest.split_once(':').unwrap_or((rest, "0"));
                let url = newest_attachment(core, n).map(|a| a.url);
                if let Some(p) = url.and_then(|u| core.media.get(&u)) {
                    p.seek(t.parse().unwrap_or(0.0));
                }
            }
            // The enlarged view of the n-th attachment of the newest message.
            ("enlarge", n) => {
                if let Some(attachment) = newest_attachment(core, n) {
                    core.open_modal(Modal::Player { attachment });
                }
            }
            // A tab of the picker: share-tab:screens|windows|slides.
            ("share-tab", which) => {
                if let Some(Modal::Share { tab, .. }) = &mut core.modal {
                    *tab = match which {
                        "windows" => ShareTab::Windows,
                        "slides" => ShareTab::Slides,
                        _ => ShareTab::Screens,
                    };
                }
            }
            // apresentar:<path> presents that .pptx or PDF in the call, as
            // the picker does; apresentar:fim stops.
            ("apresentar", "fim") => core.voice.stop_presenting(),
            ("apresentar", path) => {
                core.present(std::path::PathBuf::from(path));
                return Duration::from_secs(2);
            }
            // slide:<n> takes my presentation to slide n (from 1).
            ("slide", n) => {
                if let Ok(n) = n.parse::<usize>() {
                    core.voice.go_to_slide(n.saturating_sub(1));
                }
            }
            // desenhar:on|off is the "Desenhar" button next to
            // "Compartilhar tela": it opens or closes the native bar over
            // the shared screen. Does nothing when nothing is being
            // shared, exactly like the button.
            ("desenhar", on) => {
                let want = on == "on";
                if core.voice.drawing() != want {
                    core.voice.toggle_draw();
                }
            }
            // texto:<x>,<y>,<words> places a text annotation on the
            // active surface (opened with `anotar:<nome>`), at (x, y)
            // from 0 to 1 across and down the picture, with the typed
            // words. The pen must already be on the text tool
            // (`ferramenta:text`); the colour and size come from the pen
            // too (`cor:<n>`, `tamanho:<n>`).
            ("texto", rest) => {
                let mut parts = rest.splitn(3, ',');
                let (x, y, text) = (parts.next(), parts.next(), parts.next());
                let (Some(x), Some(y), Some(text)) = (x, y, text) else {
                    crate::logln!("smoke: texto esperava x,y,palavras: {rest}");
                    self.misses.push(step.to_owned());
                    return Duration::ZERO;
                };
                let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>()) else {
                    crate::logln!("smoke: texto esperava x,y numéricos: {rest}");
                    self.misses.push(step.to_owned());
                    return Duration::ZERO;
                };
                let ink = core.voice.ink();
                let Some(surface) = ink.active() else {
                    crate::logln!("smoke: texto sem anotação ativa");
                    self.misses.push(step.to_owned());
                    return Duration::ZERO;
                };
                let who = core.users.get(&surface.owner).map(|u| u.username.clone());
                let page = who.as_deref().and_then(|w| ink_page(core, w));
                match page.filter(|p| p.surface == surface) {
                    Some(page) if ink.insert_text(page, egui::pos2(x, y), text) => {}
                    _ => {
                        crate::logln!("smoke: texto não entrou: {rest}");
                        self.misses.push(step.to_owned());
                    }
                }
            }
            // anotar:<user name> opens the annotations' toolbar over what
            // they share (their screen, or the slide of theirs on screen),
            // as its "Anotar" button does; anotar:fim closes it.
            ("anotar", "fim") => core.voice.ink().close(),
            ("anotar", who) => match ink_page(core, who) {
                Some(page) => core.voice.ink().open(page.surface),
                None => {
                    crate::logln!("smoke: {who} não compartilha nada que se anote");
                    self.misses.push(step.to_owned());
                }
            },
            // ferramenta:<vanish|pen|marker|arrow|rect|ellipse|eraser> and
            // cor:<0 to 7>: the pen, as the toolbar picks it.
            ("ferramenta", name) => {
                let ink = core.voice.ink();
                let tool = crate::ink::Tool::from_wire(name)
                    .or((name == "eraser").then_some(crate::ink::Tool::Eraser));
                match tool {
                    Some(tool) => ink.set_pen(crate::ink::Pen { tool, ..ink.pen() }),
                    None => crate::logln!("smoke: ferramenta desconhecida: {name}"),
                }
            }
            ("cor", n) => {
                let ink = core.voice.ink();
                ink.set_pen(crate::ink::Pen {
                    color: n.parse().unwrap_or(0),
                    ..ink.pen()
                });
            }
            // traco:<x>,<y>;<x>,<y>;... draws a stroke of the pen there (0
            // to 1 across and down) over what the open toolbar annotates.
            ("traco", path) => {
                let ink = core.voice.ink();
                let points: Vec<egui::Pos2> = path
                    .split(';')
                    .filter_map(|p| p.split_once(','))
                    .filter_map(|(x, y)| Some(egui::pos2(x.parse().ok()?, y.parse().ok()?)))
                    .collect();
                let page = ink.active().and_then(|s| {
                    let who = core.users.get(&s.owner).map(|u| u.username.clone())?;
                    ink_page(core, &who).filter(|p| p.surface == s)
                });
                match (page, points.split_first()) {
                    (Some(page), Some((first, rest))) if ink.begin(page, *first) => {
                        for p in rest {
                            ink.extend(*p);
                        }
                        ink.finish();
                    }
                    _ => {
                        crate::logln!("smoke: o traço não foi desenhado: {path}");
                        self.misses.push(step.to_owned());
                    }
                }
            }
            // limpar:meus|tudo, desfazer and refazer, as on the toolbar.
            ("limpar", which) => {
                let ink = core.voice.ink();
                if let Some(surface) = ink.active() {
                    ink.clear_surface(surface, which == "tudo");
                }
            }
            ("desfazer", _) => core.voice.ink().undo(),
            ("refazer", _) => core.voice.ink().redo(),
            // so-eu:on|off: who may annotate what I share (my screen, or
            // my presentation).
            ("so-eu", on) => {
                let ink = core.voice.ink();
                let mine = [crate::ink::Kind::Screen, crate::ink::Kind::Slides]
                    .into_iter()
                    .filter_map(|k| ink.mine(k));
                for surface in mine {
                    ink.set_everyone(surface, on != "on");
                }
            }
            // arrastar:<where> drags the pointer across it, from a third of
            // the way in to two thirds, as a hand drawing would.
            ("arrastar", at) => match target_rect(at) {
                Some(r) => {
                    let from = r.lerp_inside(egui::vec2(0.3, 0.35));
                    let to = r.lerp_inside(egui::vec2(0.7, 0.6));
                    self.input.push_back(vec![egui::Event::PointerMoved(from)]);
                    self.input.push_back(vec![egui::Event::PointerButton {
                        pos: from,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    }]);
                    for k in 1..=12 {
                        let p = from + (to - from) * (k as f32 / 12.0);
                        self.input.push_back(vec![egui::Event::PointerMoved(p)]);
                    }
                    self.input.push_back(vec![egui::Event::PointerButton {
                        pos: to,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    }]);
                }
                None => {
                    crate::logln!("smoke: nada chamado \"{at}\" na tela");
                    self.misses.push(at.to_owned());
                }
            },
            // arrastar-para:<from>><to> drags what is at one target and
            // lets it go over the top of another (a card before another
            // card: `tarefa:Um>tarefa:Dois`).
            ("arrastar-para", rest) => {
                let ends = rest
                    .split_once('>')
                    .and_then(|(a, b)| Some((target_rect(a)?, target_rect(b)?)));
                match ends {
                    Some((a, b)) => {
                        let from = a.center();
                        let to = b.lerp_inside(egui::vec2(0.5, 0.2));
                        self.input.push_back(vec![egui::Event::PointerMoved(from)]);
                        self.input.push_back(vec![egui::Event::PointerButton {
                            pos: from,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        }]);
                        for k in 1..=20 {
                            let p = from + (to - from) * (k as f32 / 20.0);
                            self.input.push_back(vec![egui::Event::PointerMoved(p)]);
                        }
                        self.input.push_back(vec![egui::Event::PointerButton {
                            pos: to,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        }]);
                    }
                    None => {
                        crate::logln!("smoke: \"{rest}\" não está na tela");
                        self.misses.push(step.to_owned());
                    }
                }
            }
            // A click on one of the app's notifications, handed over the way
            // Windows does it (through the activator's COM class):
            // activate:home, activate:first-server, or activate:<a view as
            // the notifications carry it>.
            ("activate", target) => {
                self.click(launch_for(core, target));
                return Duration::from_secs(2);
            }
            // A notification for the open conversation, straight to the
            // notification center: what Windows keeps of it is reported.
            ("toast", _) => {
                let launch = core.view.to_launch();
                let slot = self.toast_history.clone();
                std::thread::spawn(move || {
                    let found = crate::notify::round_trip("Teste do Babu Tela", &launch);
                    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(match found {
                        Ok(launches) => json!(launches),
                        Err(e) => json!({ "error": e }),
                    });
                });
                return Duration::from_secs(4);
            }
            // central: what the notification center holds of this app (as
            // "central" in the report): each one's title, text and what a
            // click hands back. central:clicar then clicks the newest as
            // Windows would (through the activator); central:limpar empties
            // it (only for a build being tested, never the installed one's).
            ("central", what) => {
                let slot = self.center.clone();
                let clicked = self.clicked.clone();
                let what = what.to_owned();
                std::thread::spawn(move || {
                    let mut report = match crate::notify::center() {
                        Ok((kept, setting)) => json!({
                            "setting": setting,
                            "kept": kept.iter().map(|k| json!({
                                "title": k.title, "text": k.text, "launch": k.launch,
                            })).collect::<Vec<_>>(),
                        }),
                        Err(e) => json!({ "error": e }),
                    };
                    match what.as_str() {
                        "clicar" => {
                            let newest = report["kept"]
                                .as_array()
                                .and_then(|k| k.last())
                                .and_then(|k| k["launch"].as_str().map(str::to_owned));
                            let result = match newest {
                                Some(launch) => crate::notify::click_like_windows(&launch)
                                    .map_or_else(|e| e, |()| "ok".to_owned()),
                                None => "nenhuma notificação".to_owned(),
                            };
                            *clicked.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
                        }
                        "limpar" => {
                            report["cleared"] = json!(
                                crate::notify::clear_center().map_or_else(|e| e, |()| "ok".into())
                            );
                        }
                        _ => {}
                    }
                    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(report);
                });
                return Duration::from_secs(2);
            }
            // note:<label> keeps how the call is now, for a report of a
            // call whose people leave before the end.
            ("note", label) => {
                let people = core.voice.channel_id().map(|c| core.call_users(c).len());
                let music = self.music_report(core);
                self.notes.insert(
                    label.to_owned(),
                    json!({
                        "music": music,
                        "memo": core.memo_report(),
                        "media": core.media.report(),
                        "pendingFiles": pending_files(core),
                        "toasts": core.toasts.iter().map(|t| t.text.clone()).collect::<Vec<_>>(),
                        "focused": core.view.channel().map(|cid| {
                            core.ctx.memory(|m| m.has_focus(crate::ui::chat::composer_id(cid)))
                        }),
                        "voiceStats": core.voice.stats(),
                        "voiceCall": core.voice.report(),
                        "voicePeople": people,
                        "noise": core.voice.noise_report(),
                        "giphy": core.giphy.report(),
                        "slides": core.voice.slides().report(),
                        "ink": core.voice.ink_report(),
                        "direct": core.direct.report(),
                        "unwatched": core.voice.unwatched(),
                        "unreadHot": core.total_hot(),
                        "fullscreen": core.ctx.input(|i| i.viewport().fullscreen),
                        "geometry": core
                            .shell
                            .hwnd()
                            .map_or(serde_json::Value::Null, crate::winsys::geometry),
                        "draft": core.view.channel().and_then(|c| core.drafts.get(&c)),
                        "mentionList": core.view.channel().map(|cid| {
                            crate::ui::chat::mention_report(&core.ctx, cid)
                        }),
                    }),
                );
                // Apart: the one above is near the macro's limit.
                if let Some(note) = self.notes.get_mut(label) {
                    note["view"] = json!(core.view);
                    note["unread"] = json!(
                        core.unread
                            .iter()
                            .map(|(cid, u)| (cid.to_string(), json!({ "n": u.n, "hot": u.hot })))
                            .collect::<serde_json::Map<_, _>>()
                    );
                    note["board"] = board_on_screen(core).map_or(serde_json::Value::Null, |cid| {
                        crate::ui::tasks::report(core, cid)
                    });
                    note["modalKind"] = json!(core.modal.as_ref().map(modal_name));
                    note["calls"] = core.calls.report();
                    note["central"] = self
                        .center
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .clone()
                        .unwrap_or_default();
                    note["messages"] = json!(
                        core.view
                            .channel()
                            .and_then(|c| core.msgs.get(&c))
                            .map(|st| st.list.len())
                    );
                    note["dust"] = core.dust.report();
                }
            }
            // Closes the floating menu or picker that is open.
            ("pop", "close") => core.pop = None,
            // animar: the stickers move even with the window in the back
            // (Windows does not let a test bring it to the front), so
            // their cost is measured moving.
            ("animar", _) => core.keep_moving = true,
            // hover:<where> puts the pointer there, and click:<where>
            // clicks there too, as a person would (rclick: with the right
            // button); <where> is <x>:<y> in points or a target drawn on
            // the last frame (see `target`).
            ("hover" | "click" | "rclick", at) => match point(at) {
                Some(pos) => {
                    self.input.push_back(vec![egui::Event::PointerMoved(pos)]);
                    let button = match verb {
                        "click" => Some(egui::PointerButton::Primary),
                        "rclick" => Some(egui::PointerButton::Secondary),
                        _ => None,
                    };
                    for pressed in button.map_or(&[][..], |_| &[true, false]) {
                        self.input.push_back(vec![egui::Event::PointerButton {
                            pos,
                            button: button.unwrap_or(egui::PointerButton::Primary),
                            pressed: *pressed,
                            modifiers: egui::Modifiers::NONE,
                        }]);
                    }
                }
                None => {
                    crate::logln!("smoke: nada chamado \"{at}\" na tela");
                    self.misses.push(at.to_owned());
                }
            },
            // keys:<text> types into the field that has the focus, and
            // enter presses Enter there.
            ("keys", text) => self
                .input
                .push_back(vec![egui::Event::Text(text.to_owned())]),
            ("enter", _) => {
                for pressed in [true, false] {
                    self.input.push_back(vec![egui::Event::Key {
                        key: egui::Key::Enter,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }]);
                }
                return Duration::from_secs(1);
            }
            // atalho:<keys> presses a key with Ctrl, Shift or Alt held, as
            // the keyboard does (atalho:ctrl+v, atalho:ctrl+shift+v,
            // atalho:shift+Insert): the clipboard's keys go the app's way
            // from here (main.rs `raw_input_hook`).
            ("atalho", keys) => match combo(keys) {
                Some((key, modifiers)) => {
                    for pressed in [true, false] {
                        self.input.push_back(vec![egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers,
                        }]);
                    }
                    return Duration::from_secs(1);
                }
                None => {
                    crate::logln!("smoke: atalho desconhecido: {keys}");
                    self.misses.push(step.to_owned());
                }
            },
            // sem-foco: no field has the keyboard (a click on the messages).
            ("sem-foco", _) => core.ctx.memory_mut(|m| m.stop_text_input()),
            // tecla:<egui's name for it> presses a key (tecla:ArrowRight,
            // tecla:PageDown), as a presenter's remote does.
            ("tecla", name) => match egui::Key::from_name(name) {
                Some(key) => {
                    for pressed in [true, false] {
                        self.input.push_back(vec![egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }]);
                    }
                }
                None => crate::logln!("smoke: tecla desconhecida: {name}"),
            },
            // roda:<points> turns the mouse wheel where the pointer is
            // (positive: away from the person, which zooms a slide in).
            ("roda", points) => {
                if let Ok(points) = points.parse::<f32>() {
                    self.input.push_back(vec![egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, points),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: egui::Modifiers::NONE,
                    }]);
                }
            }
            ("open", "requests") => {
                if let Some(sid) = core.view.server() {
                    core.open_modal(Modal::Requests { sid });
                }
            }
            ("open", "invite") => {
                core.invite();
                return Duration::from_secs(2);
            }
            // private:on|off makes the open server private, or open again.
            ("private", on) => {
                if let Some(sid) = core.view.server() {
                    core.set_private(sid, on == "on");
                }
                return Duration::from_secs(2);
            }
            // server-icon:<path> gives the open server this picture of the
            // PC, as "Trocar imagem" does.
            ("server-icon", path) => {
                if let Some(sid) = core.view.server() {
                    core.upload_server_icon(sid, PathBuf::from(path));
                }
                return Duration::from_secs(4);
            }
            // join-code:<invite> enters with it (or asks to, for a private
            // server), as the "+" of the rail does: a code, or a link
            // whose secret signs the entry.
            ("join-code", code) => {
                let (code, secret) = crate::e2e::members::parse_link(code);
                let code = crate::net::escape(&code);
                core.call(
                    Req::post(format!("/invites/{code}/join")),
                    Then::Join { secret, card: None },
                    ErrTo::Form(FormId::JoinServer),
                );
                // Short: the toast that says how it went lasts 4 s.
                return Duration::from_secs(1);
            }
            // accept-request:<user name> or deny-request:<user name>:
            // someone who asked to join the open server.
            ("accept-request" | "deny-request", who) => {
                let found = core.current_server().and_then(|s| {
                    s.requests
                        .iter()
                        .find(|r| r.user.username == who)
                        .map(|r| (s.id, r.user.id))
                });
                match found {
                    Some((sid, uid)) if verb == "accept-request" => core.accept_request(sid, uid),
                    Some((sid, uid)) => core.deny_request(sid, uid),
                    None => {
                        crate::logln!("smoke: nenhum pedido de \"{who}\"");
                        self.misses.push(step.to_owned());
                    }
                }
                return Duration::from_secs(2);
            }
            // cancel-request:<server name>: gives up my request to join it.
            ("cancel-request", name) => {
                let sid = core
                    .join_requests
                    .iter()
                    .find(|r| r.server.name == name)
                    .map(|r| r.server.id);
                match sid {
                    Some(sid) => core.cancel_request(sid),
                    None => self.misses.push(step.to_owned()),
                }
                return Duration::from_secs(2);
            }
            // go:server:<name> opens that server.
            ("go", rest) if rest.starts_with("server:") => {
                let name = &rest["server:".len()..];
                if let Some(id) = core.servers.iter().find(|s| s.name == name).map(|s| s.id) {
                    core.go_to(View::Server {
                        server: id,
                        channel: None,
                    });
                } else {
                    self.misses.push(step.to_owned());
                }
            }
            ("wait", ms) => return Duration::from_millis(ms.parse().unwrap_or(1000)),
            // The boards of tasks (core/tasks.rs): go:tasks opens the
            // server's first; criar-quadro:<name> makes one.
            ("go", "tasks") => {
                let target = core.current_server().and_then(|s| {
                    s.channels
                        .iter()
                        .find(|c| c.is_tasks())
                        .map(|c| (s.id, c.id))
                });
                match target {
                    Some((server, channel)) => core.go_to(View::Server {
                        server,
                        channel: Some(channel),
                    }),
                    None => self.misses.push(step.to_owned()),
                }
            }
            ("criar-quadro", name) => {
                if let Some(sid) = core.view.server() {
                    core.call(
                        Req::post(format!("/servers/{sid}/channels"))
                            .with(json!({ "type": "tasks", "name": name })),
                        Then::Nothing,
                        ErrTo::Toast,
                    );
                }
                return Duration::from_secs(3);
            }
            (
                "nova-coluna" | "nova-tarefa" | "abrir-tarefa" | "concluir-tarefa" | "atribuir"
                | "prazo" | "rotulo" | "item" | "mover-tarefa" | "excluir-tarefa" | "agrupar"
                | "minhas-tarefas" | "mostrar-concluidas" | "notas",
                arg,
            ) => {
                if !self.board_step(core, verb, arg) {
                    self.misses.push(step.to_owned());
                }
                return Duration::from_secs(2);
            }
            _ => crate::logln!("smoke: passo desconhecido: {step}"),
        }
        Duration::ZERO
    }

    /// A step on the board of tasks on screen (`act`): false when what it
    /// names is not there.
    ///
    /// - nova-coluna:<name>; nova-tarefa:<column>:<title>
    /// - abrir-tarefa:<title> (its window); concluir-tarefa:<title> (its
    ///   circle); excluir-tarefa:<title>
    /// - atribuir:<title>:<user name>; prazo:<title>:<YYYY-MM-DD>;
    ///   rotulo:<title>:<0 to 24>; item:<title>:<text> (to its checklist);
    ///   notas:<title>:<text>; mover-tarefa:<title>:<column>
    /// - agrupar:<coluna|progresso|prioridade|prazo|responsavel>;
    ///   minhas-tarefas:on|off; mostrar-concluidas:<column>
    fn board_step(&mut self, core: &mut Core, verb: &str, arg: &str) -> bool {
        use crate::ui::tasks::{find_bucket, find_task};
        let Some(cid) = board_on_screen(core) else {
            return false;
        };
        let Some(b) = core.boards.get(&cid) else {
            return false;
        };
        let (a, rest) = arg.split_once(':').unwrap_or((arg, ""));
        match verb {
            "nova-coluna" => {
                core.new_bucket(cid, arg);
                return true;
            }
            "nova-tarefa" => {
                let Some(bucket) = find_bucket(b, a) else {
                    return false;
                };
                core.new_task(cid, &bucket, rest);
                return true;
            }
            "agrupar" => {
                let Some(g) = crate::core::tasks::Group::ALL
                    .into_iter()
                    .find(|g| g.key() == arg)
                else {
                    return false;
                };
                if let Some(b) = core.boards.get_mut(&cid) {
                    b.ui.group = g;
                }
                return true;
            }
            "minhas-tarefas" => {
                if let Some(b) = core.boards.get_mut(&cid) {
                    b.ui.mine = arg == "on";
                }
                return true;
            }
            "mostrar-concluidas" => {
                let Some(bucket) = find_bucket(b, arg) else {
                    return false;
                };
                if let Some(b) = core.boards.get_mut(&cid) {
                    b.ui.show_done.insert(bucket);
                }
                return true;
            }
            _ => {}
        }
        let title =
            if verb == "abrir-tarefa" || verb == "concluir-tarefa" || verb == "excluir-tarefa" {
                arg
            } else {
                a
            };
        let Some(iid) = find_task(b, title) else {
            return false;
        };
        let Some(mut body) = b.shown(&iid).cloned() else {
            return false;
        };
        match verb {
            "abrir-tarefa" => core.open_task(cid, &iid),
            "concluir-tarefa" => core.toggle_done(cid, &iid),
            "excluir-tarefa" => core.delete_item(cid, &iid),
            "mover-tarefa" => {
                let Some(bucket) = find_bucket(b, rest) else {
                    return false;
                };
                core.place_item(cid, &iid, &bucket, None);
            }
            _ => {
                match verb {
                    "atribuir" => {
                        let Some(uid) = core
                            .users
                            .values()
                            .find(|u| u.username == rest)
                            .map(|u| u.id)
                        else {
                            return false;
                        };
                        if !body.a.contains(&uid) {
                            body.a.push(uid);
                        }
                    }
                    "prazo" => body.d = rest.to_owned(),
                    "rotulo" => {
                        let Ok(n) = rest.parse::<u8>() else {
                            return false;
                        };
                        if !body.l.contains(&n) {
                            body.l.push(n);
                        }
                    }
                    "item" => body.c.push(crate::e2e::tasks::Check {
                        i: crate::e2e::tasks::check_id(),
                        t: rest.to_owned(),
                        k: false,
                    }),
                    "notas" => body.n = rest.to_owned(),
                    _ => return false,
                }
                core.save_item(cid, &iid, body);
            }
        }
        true
    }

    /// Clicks a notification that carries `launch`, from a thread of its
    /// own as Windows would, and keeps how it went for the report.
    fn click(&self, launch: String) {
        let slot = self.clicked.clone();
        std::thread::spawn(move || {
            let result = crate::notify::click_like_windows(&launch);
            *slot.lock().unwrap_or_else(PoisonError::into_inner) =
                Some(result.map_or_else(|e| e, |()| "ok".to_owned()));
        });
    }

    fn finish(&self, core: &Core, shot: Option<PathBuf>, problem: &str) -> ! {
        let messages = core
            .view
            .channel()
            .and_then(|c| core.msgs.get(&c))
            .map_or(0, |m| m.list.len());
        // The newest message of the open conversation, as it arrived.
        let newest = core
            .view
            .channel()
            .and_then(|c| core.msgs.get(&c))
            .and_then(|m| m.list.last())
            .map(|m| {
                json!({
                    "contentLength": m.content.chars().count(),
                    "attachments": m.attachments.iter().map(|a| json!({
                        "url": a.url, "name": a.name, "size": a.size, "kind": a.kind,
                        "direct": a.direct,
                        "voice": a.voice.as_ref().map(|v| json!({
                            "ms": v.ms, "points": v.wave.len(),
                            "loudest": v.wave.iter().max(),
                        })),
                    })).collect::<Vec<_>>(),
                    "reply": m.reply.as_ref().map(|r| json!({
                        "content": r.content, "voice": r.voice,
                    })),
                    "sticker": m.sticker,
                    "pending": m.pending,
                })
            });
        let report = json!({
            "phase": format!("{:?}", core.phase),
            "user": core.me.as_ref().map(|u| u.username.clone()),
            "userId": core.me.as_ref().map(|u| u.id),
            "servers": core.servers.len(),
            "dms": core.dms.len(),
            "friends": core.friends.len(),
            "view": core.view,
            "messages": messages,
            "newest": newest,
            "sending": core.sending.iter().map(|s| json!({
                "files": s.files, "sent": s.progress.sent(), "total": s.progress.total(),
            })).collect::<Vec<_>>(),
            "pendingFiles": pending_files(core),
            "voice": core.voice.channel_id(),
            "voiceStats": core.voice.stats(),
            "voiceCall": core.voice.report(),
            "notes": self.notes,
            "unreadHot": core.total_hot(),
            "focused": core.focused,
            "window": core.shell.hwnd().map(|h| json!({
                "foreground": crate::winsys::is_foreground(h),
                "visible": crate::winsys::is_visible(h),
            })),
            "sharing": core.voice.video().map(|v| v.wire()),
            "sharingSource": core.voice.source().map(|s| format!("{s:?}")),
            "sharingAudio": core.voice.sharing_audio(),
            "voiceDevices": core.voice.opened_devices(),
            "media": core.media.report(),
            "stickers": core.stickers,
            "giphy": core.giphy.report(),
            "pop": core.pop.map(|p| format!("{:?}", p.kind)),
            "clicked": self.clicked.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            "toastHistory": self.toast_history.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            "videoFrom": core
                .voice
                .channel_id()
                .map(|c| core.call_users(c).iter().filter(|v| core.voice.frame(v.user_id).is_some()).map(|v| v.user_id).collect::<Vec<_>>()),
            "voicePeople": core.voice.channel_id().map(|c| core.call_users(c).len()),
            "toasts": core.toasts.iter().map(|t| t.text.clone()).collect::<Vec<_>>(),
            "errors": core.errors.values().cloned().collect::<Vec<_>>(),
            "modal": core.modal.is_some(),
            "steps": self.done,
            "marks": self.marks,
            "medidas": crate::probe::summary(),
            "memoria": crate::probe::on().then(crate::winsys::memory_parts),
            "screenshot": shot.map(|p| p.display().to_string()),
            "problem": problem,
            "elapsedMs": self.started.elapsed().as_millis() as u64,
        });
        // Apart from the rest: one json! that big hits the macro's limit.
        let mut report = report;
        report["account"] = json!(core.account);
        report["googleWaiting"] = json!(core.google.is_some());
        report["authCard"] = json!((core.phase == Phase::Auth).then_some("google"));
        report["maximized"] = json!(core.shell.hwnd().map(crate::winsys::is_maximized));
        report["fullscreen"] = json!(core.ctx.input(|i| i.viewport().fullscreen));
        report["unwatched"] = json!(core.voice.unwatched());
        report["watchingOwn"] = json!(core.voice.watching_own());
        report["calls"] = core.calls.report();
        report["device"] = json!(core.e2e.device_b64());
        report["draft"] = json!(core.view.channel().and_then(|c| core.drafts.get(&c)));
        report["pasting"] = json!(core.pasting);
        report["copying"] = json!(core.copying);
        report["mentionList"] = core.view.channel().map_or(serde_json::Value::Null, |cid| {
            crate::ui::chat::mention_report(&core.ctx, cid)
        });
        report["zoomed"] = json!(
            core.view
                .channel()
                .and_then(|cid| crate::ui::stage::zoomed(&core.ctx, cid))
        );
        report["geometry"] = core
            .shell
            .hwnd()
            .map_or(serde_json::Value::Null, crate::winsys::geometry);
        report["noise"] = core.voice.noise_report();
        // This app's notifications in Windows' center, at the last `central`.
        report["central"] = self
            .center
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_default();
        // The voice message being recorded or waiting to go (core/memo.rs).
        report["memo"] = core.memo_report();
        report["music"] = self.music_report(core);
        report["slides"] = core.voice.slides().report();
        report["direct"] = core.direct.report();
        report["directSend"] = json!(core.direct_send);
        // Messages' files saved with "Baixar": where, or how far.
        report["saves"] = core
            .saves
            .iter()
            .map(|(url, s)| {
                let state = match s {
                    crate::core::Saved::Going(p) => json!({ "going": p.sent() }),
                    crate::core::Saved::Done(path) => json!({ "done": path }),
                };
                (url.clone(), state)
            })
            .collect::<serde_json::Map<_, _>>()
            .into();
        // The emoji list, and what the picker shows for the search typed.
        let mut emoji = core.emoji.report();
        emoji["recent"] = json!(core.prefs.emoji_recent);
        emoji["tone"] = json!(core.prefs.emoji_tone);
        emoji["pairsOpen"] = json!(core.emoji_pairs);
        if let Some(c) = core.emoji.catalog() {
            let query = core.emoji_query.trim();
            if !query.is_empty() {
                let found: Vec<&str> = c
                    .search(query)
                    .into_iter()
                    .take(12)
                    .map(|i| c.entries[i].name.as_str())
                    .collect();
                emoji["searched"] = json!({ "query": query, "found": found });
            }
        }
        report["emoji"] = emoji;
        report["modalKind"] = json!(core.modal.as_ref().map(modal_name));
        // Which version this is, and where its update stands (update.rs).
        report["version"] = json!(babutela_buildinfo::VERSION);
        report["updateGate"] = json!(match &core.gate {
            Gate::Checking(_) => "checking",
            Gate::Updating { .. } => "updating",
            Gate::Open => "open",
        });
        report["updateReady"] = json!(core.update_ready);
        report["misses"] = json!(self.misses);
        // My requests to join private servers, and the open server as it
        // is now (who asked to join it, its picture, its channels).
        report["joinRequests"] = json!(
            core.join_requests
                .iter()
                .map(|r| r.server.name.clone())
                .collect::<Vec<_>>()
        );
        // The invites the messages showed cards for, as their cards have
        // them (core/invites.rs).
        report["invites"] = core.invites.report();
        report["server"] = json!(core.current_server().map(|s| json!({
            "name": s.name,
            "private": s.private,
            "icon": s.icon,
            "requests": s.requests.iter().map(|r| r.user.username.clone()).collect::<Vec<_>>(),
            "channels": s.channels.iter().map(|c| json!({
                "name": c.label(), "kind": c.kind, "category": c.category,
            })).collect::<Vec<_>>(),
            // Who the server says is in each call, as this app shows it.
            "inVoice": s.voice.iter().map(|(cid, users)| {
                (cid.clone(), json!(users.iter().map(|u| u.user_id).collect::<Vec<_>>()))
            }).collect::<serde_json::Map<_, _>>(),
        })));
        report["serverNames"] = json!(
            core.servers
                .iter()
                .map(|s| s.name.clone())
                .collect::<Vec<_>>()
        );
        // The board of tasks on screen, as this copy shows it.
        report["board"] = board_on_screen(core).map_or(serde_json::Value::Null, |cid| {
            crate::ui::tasks::report(core, cid)
        });
        report["unread"] = json!(
            core.unread
                .iter()
                .map(|(cid, u)| (cid.to_string(), json!({ "n": u.n, "hot": u.hot })))
                .collect::<serde_json::Map<_, _>>()
        );
        let _ = std::fs::write(
            &self.report,
            serde_json::to_vec_pretty(&report).unwrap_or_default(),
        );
        crate::tray::remove();
        std::process::exit(0);
    }
}

/// A sticker id for a step: `first` is the first one the picker shows (or
/// would show), `#n` the n-th (from 0), anything else is taken as it is.
fn sticker_for(core: &Core, id: &str) -> Option<String> {
    let at: usize = match id {
        "first" => 0,
        n if n.starts_with('#') => n[1..].parse().ok()?,
        other => return Some(other.to_owned()),
    };
    let query = core.sticker_query.trim();
    let shown = if !query.is_empty() {
        core.giphy.feed(query).ids
    } else {
        match core.sticker_tab {
            StickerTab::Favorites => core.stickers.clone(),
            StickerTab::Trending => core.giphy.feed("").ids,
        }
    };
    shown.into_iter().nth(at)
}

/// The newest file sent directly (direct/) in the open conversation by
/// someone else, and its message.
fn newest_direct(core: &Core) -> Option<(crate::model::Message, crate::model::Attachment)> {
    let me = core.me_id();
    let list = &core.msgs.get(&core.view.channel()?)?.list;
    list.iter()
        .rev()
        .filter(|m| m.author_id() != me)
        .find_map(|m| {
            m.attachments
                .iter()
                .find(|a| a.kind == crate::model::Kind::Direct)
                .map(|a| (m.clone(), a.clone()))
        })
}

/// The files waiting to go with the next message, and where each is.
fn pending_files(core: &Core) -> serde_json::Value {
    json!(
        core.files
            .iter()
            .map(|f| json!({
                "name": f.name, "uploaded": f.uploaded.is_some(), "path": f.path, "size": f.size,
            }))
            .collect::<Vec<_>>()
    )
}

/// "ctrl+shift+v" as a key and the modifiers held: on Windows, Ctrl is
/// also egui's `command`, as egui-winit says.
fn combo(keys: &str) -> Option<(egui::Key, egui::Modifiers)> {
    let mut modifiers = egui::Modifiers::NONE;
    let mut parts: Vec<&str> = keys.split('+').collect();
    let key = egui::Key::from_name(parts.pop()?)?;
    for part in parts {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" => {
                modifiers.ctrl = true;
                modifiers.command = true;
            }
            "shift" => modifiers.shift = true,
            "alt" => modifiers.alt = true,
            _ => return None,
        }
    }
    Some((key, modifiers))
}

/// The n-th attachment of the newest message in the open channel.
fn newest_attachment(core: &Core, n: &str) -> Option<crate::model::Attachment> {
    core.view
        .channel()
        .and_then(|c| core.msgs.get(&c))
        .and_then(|m| m.list.last())
        .and_then(|m| m.attachments.get(n.parse::<usize>().unwrap_or(0)))
        .cloned()
}

/// The board of tasks on screen, if that is what is.
fn board_on_screen(core: &Core) -> Option<i64> {
    core.current_channel()
        .filter(|(_, c)| c.is_tasks())
        .map(|(_, c)| c.id)
}

/// Which dialog is open, for the report (`new-channel-quick` is the one of
/// a category's "+").
fn modal_name(m: &Modal) -> &'static str {
    match m {
        Modal::AddServer { .. } => "add-server",
        Modal::NewChannel { quick: true, .. } => "new-channel-quick",
        Modal::NewChannel { .. } => "new-channel",
        Modal::EditChannel { .. } => "edit-channel",
        Modal::Invite { .. } => "invite",
        Modal::Ttl { .. } => "ttl",
        Modal::ServerSettings { .. } => "server-settings",
        Modal::Notify { .. } => "notify",
        Modal::Nick { .. } => "nick",
        Modal::Profile { .. } => "profile",
        Modal::Settings { .. } => "settings",
        Modal::Report { .. } => "report",
        Modal::Requests { .. } => "requests",
        Modal::Confirm { .. } => "confirm",
        Modal::Player { .. } => "player",
        Modal::Share { .. } => "share",
        Modal::Licenses => "licenses",
        Modal::ApproveDevice { .. } => "approve-device",
        Modal::NewDevice => "new-device",
        Modal::Security { .. } => "security",
        Modal::Task(_) => "task",
    }
}

/// What a test click on a notification carries: `home`, `first-server`
/// (its first text channel), or anything else as it is.
fn launch_for(core: &Core, target: &str) -> String {
    match target {
        "home" => View::HOME.to_launch(),
        "first-server" => core
            .servers
            .first()
            .map_or(View::None, |s| View::Server {
                server: s.id,
                channel: s.channels.iter().find(|c| c.has_messages()).map(|c| c.id),
            })
            .to_launch(),
        other => other.to_owned(),
    }
}
