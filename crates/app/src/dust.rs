//! The dust a message that disappears turns into when its time comes, as
//! in Telegram (its "Thanos snap": ui/Components/ThanosEffect.java and
//! res/raw/thanos_vertex.glsl in Telegram for Android). The message is
//! taken off the screen as it shows, cut into grains of a pixel or two, and
//! each grain flies off on its own: a sweep from left to right sets them
//! going, each in a direction of its own, drifting up and fading out, in
//! about two seconds. Telegram moves its grains on the GPU; here they move
//! on the CPU and are drawn as one mesh, at most `GRAINS` of them.
//!
//! The message itself goes from memory as its dust starts (core.rs
//! `message_gone`); its picture lives only as the dust's texture, which
//! goes with it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use egui::{
    Color32, ColorImage, Mesh, Pos2, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2,
};
use serde_json::{Value, json};

/// Grains at most, of every message turning to dust at once (Telegram
/// takes 30 000 to 120 000, on the GPU).
const GRAINS: usize = 30_000;

/// Messages turning to dust at most at once: past that, they just go.
const AT_ONCE: usize = 12;

/// How long a message waits for its picture before it just goes.
const WAIT: Duration = Duration::from_millis(700);

/// A cloud not drawn for this long (another conversation on screen) goes.
const UNSEEN: Duration = Duration::from_millis(400);

// Telegram's numbers (thanos_vertex.glsl, ThanosEffect.java), with points
// for its dp. Its clock runs `PACE` times faster than the wall's, and the
// times below are on it.
const PACE: f32 = 1.15;
/// The sweep that sets the grains going crosses the message in this long,
/// starting a little before it shows; each grain picks up speed for `RAMP`.
const SWEEP: f32 = 0.6;
const LEAD: f32 = 0.1;
const RAMP: f32 = 0.2;
/// Each grain's speed (points per second, in a direction of its own), and
/// how fast it goes up and, for `SPREAD`, sideways (per second squared).
const SPEED: (f32, f32) = (26.0, 52.0);
const RISE: f32 = 65.0;
const SIDEWAYS: f32 = 19.0;
const SPREAD: f32 = 0.35;
/// How long a grain lasts once going (it runs out `BURN` times faster),
/// and the end of it, in which it fades.
const LIFE: (f32, f32) = (0.7 / 1.15, 1.5 / 1.15);
const BURN: f32 = 1.2;
const FADE: f32 = 0.55;
/// The longest a cloud lasts.
const END: f32 = 1.5 + 0.9;
/// The room the message took in the list closes once the sweep is over.
const CLOSE_AT: f32 = 0.8;
const CLOSE_FOR: f32 = 0.35;

/// Where a screenshot lands, once taken.
type Shot = Arc<Mutex<Option<Arc<ColorImage>>>>;

/// The room a message turned to dust still takes in its list, closing.
pub struct Room {
    pub id: i64,
    /// Its day, as the list's lines say it: the room goes before a later
    /// day's line, and after its own (which stays with the next message).
    pub day: String,
    pub height: f32,
}

#[derive(Default)]
pub struct Dust {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    items: Vec<Item>,
    /// The screenshot asked for, shared by the messages seen in the same
    /// frame: the frame it takes, and where it lands.
    shot: Option<(u64, Shot)>,
    rng: Option<Rng>,
    /// For the tests: clouds made, and messages that went without one.
    clouds: u64,
    skipped: u64,
}

struct Item {
    cid: i64,
    id: i64,
    since: Instant,
    state: State,
}

enum State {
    /// Drawn as it is until its picture comes: where it was on the last
    /// frames, and the picture asked for (the frame it takes).
    Waiting {
        seen: Vec<Seen>,
        wants: Option<(u64, Shot)>,
    },
    /// Not on screen: it just goes.
    Unseen,
    Flying(Cloud),
}

/// Where a message waiting for its picture was drawn on a frame.
#[derive(Clone)]
struct Seen {
    frame: u64,
    /// On screen, cut to what shows of the list.
    rect: Rect,
    /// The room it takes in the list.
    room: f32,
    day: String,
}

struct Cloud {
    texture: TextureHandle,
    /// The top left of the picture on screen (points).
    origin: Pos2,
    grains: Vec<Grain>,
    alive: usize,
    room: f32,
    day: String,
    /// Its clock (Telegram's), and when it was last moved on and drawn.
    t: f32,
    last: Instant,
    painted: Instant,
}

struct Grain {
    /// From `origin`, in points.
    pos: Vec2,
    vel: Vec2,
    life: f32,
    /// Where it is across the message, for the sweep (0 left, 1 right).
    u: f32,
    /// Its texels in the picture, and its size on screen.
    uv: Rect,
    size: Vec2,
}

impl Dust {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Message `id` of conversation `cid` turns to dust: it stays as it is
    /// until its picture is taken. False when too many are already (it
    /// just goes).
    pub fn start(&self, cid: i64, id: i64) -> bool {
        let mut inner = self.lock();
        if inner.items.iter().any(|i| i.id == id) {
            return true;
        }
        if inner.items.len() >= AT_ONCE {
            inner.skipped += 1;
            return false;
        }
        inner.items.push(Item {
            cid,
            id,
            since: Instant::now(),
            state: State::Waiting {
                seen: Vec::new(),
                wants: None,
            },
        });
        true
    }

    /// Whether message `id` is turning to dust, or about to.
    pub fn has(&self, id: i64) -> bool {
        self.lock().items.iter().any(|i| i.id == id)
    }

    /// Whether message `id` waits for its picture: drawn as it is, still
    /// (no hover, no tools).
    pub fn waiting(&self, id: i64) -> bool {
        self.lock()
            .items
            .iter()
            .any(|i| i.id == id && matches!(i.state, State::Waiting { .. }))
    }

    /// Message `id`, waiting for its picture, was drawn at `rect` on screen
    /// (None: out of sight), taking `room` in the list, on `day`. The next
    /// frame is taken, once for every message seen in this one.
    pub fn seen(&self, ctx: &egui::Context, id: i64, rect: Option<Rect>, room: f32, day: &str) {
        let frame = ctx.cumulative_frame_nr();
        let mut inner = self.lock();
        let Inner { items, shot, .. } = &mut *inner;
        let Some(item) = items.iter_mut().find(|i| i.id == id) else {
            return;
        };
        let Some(rect) = rect else {
            item.state = State::Unseen;
            return;
        };
        let State::Waiting { seen, wants } = &mut item.state else {
            return;
        };
        seen.retain(|s| s.frame + 8 > frame);
        seen.push(Seen {
            frame,
            rect,
            room,
            day: day.to_owned(),
        });
        if wants.is_none() {
            let s = match shot {
                Some((f, s)) if *f == frame + 1 => s.clone(),
                _ => {
                    let s = Shot::default();
                    let (slot, wake) = (s.clone(), ctx.clone());
                    // What a frame shows is taken as the next one is drawn.
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                        egui::ScreenshotCallback::new(move |image| {
                            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(image);
                            wake.request_repaint();
                        }),
                    ));
                    *shot = Some((frame + 1, s.clone()));
                    s
                }
            };
            *wants = Some((frame + 1, s));
        }
        ctx.request_repaint();
    }

    /// Before each frame: the messages whose picture came turn to dust, and
    /// they and those that waited too long (they go without it) are to be
    /// taken away now; clouds over or out of sight go. `bg` is what the
    /// list is drawn on.
    pub fn tick(&self, ctx: &egui::Context, bg: Color32) -> Vec<(i64, i64)> {
        let mut inner = self.lock();
        if inner.items.is_empty() {
            return Vec::new();
        }
        let now = Instant::now();
        let Inner {
            items,
            shot,
            rng,
            clouds,
            skipped,
        } = &mut *inner;
        let rng = rng.get_or_insert_with(Rng::seeded);
        // The grains left to those starting now, shared out.
        let flying: usize = items
            .iter()
            .map(|i| match &i.state {
                State::Flying(c) => c.alive,
                _ => 0,
            })
            .sum();
        let starting = items
            .iter()
            .filter(|i| matches!(&i.state, State::Waiting { wants: Some((_, s)), .. } if taken(s).is_some()))
            .count();
        let budget = GRAINS.saturating_sub(flying).max(GRAINS / 4) / starting.max(1);
        let mut gone = Vec::new();
        let mut keep = Vec::with_capacity(items.len());
        for mut item in items.drain(..) {
            let next = match item.state {
                State::Waiting { seen, wants } => {
                    let image = wants.as_ref().and_then(|(_, s)| taken(s));
                    match image {
                        Some(image) => {
                            gone.push((item.cid, item.id));
                            let frame = wants.as_ref().map_or(0, |w| w.0);
                            let at = seen.iter().find(|s| s.frame == frame).or(seen.last());
                            let cloud =
                                at.and_then(|at| Cloud::new(ctx, &image, at, bg, budget, rng));
                            match cloud {
                                Some(c) => {
                                    *clouds += 1;
                                    Some(State::Flying(c))
                                }
                                None => {
                                    *skipped += 1;
                                    None
                                }
                            }
                        }
                        None if now.duration_since(item.since) > WAIT => {
                            gone.push((item.cid, item.id));
                            *skipped += 1;
                            None
                        }
                        None => Some(State::Waiting { seen, wants }),
                    }
                }
                State::Unseen => {
                    gone.push((item.cid, item.id));
                    *skipped += 1;
                    None
                }
                State::Flying(c) => (!c.over() && now.duration_since(c.painted) < UNSEEN)
                    .then_some(State::Flying(c)),
            };
            if let Some(state) = next {
                item.state = state;
                keep.push(item);
            }
        }
        *items = keep;
        // The window's picture goes once nobody waits on it.
        if !items
            .iter()
            .any(|i| matches!(i.state, State::Waiting { .. }))
        {
            *shot = None;
        }
        if !items.is_empty() {
            ctx.request_repaint();
        }
        gone
    }

    /// Gives up on message `id` if it still waits for its picture (the
    /// frames stopped, say): whether it did, and it is to go now.
    pub fn give_up(&self, id: i64) -> bool {
        let mut inner = self.lock();
        let before = inner.items.len();
        inner
            .items
            .retain(|i| !(i.id == id && matches!(i.state, State::Waiting { .. } | State::Unseen)));
        let gave_up = inner.items.len() != before;
        if gave_up {
            inner.skipped += 1;
        }
        gave_up
    }

    /// The room each message of `cid` turned to dust still takes in its
    /// list, oldest first.
    pub fn rooms(&self, cid: i64) -> Vec<Room> {
        let inner = self.lock();
        let mut rooms: Vec<Room> = inner
            .items
            .iter()
            .filter(|i| i.cid == cid)
            .filter_map(|i| match &i.state {
                State::Flying(c) => Some(Room {
                    id: i.id,
                    day: c.day.clone(),
                    height: c.room(),
                }),
                _ => None,
            })
            .collect();
        rooms.sort_by_key(|r| r.id);
        rooms
    }

    /// Moves the clouds of `cid` on and draws them over its list.
    pub fn paint(&self, ui: &egui::Ui, cid: i64) {
        let mut inner = self.lock();
        let now = Instant::now();
        let mut moving = false;
        for item in inner.items.iter_mut().filter(|i| i.cid == cid) {
            let State::Flying(c) = &mut item.state else {
                continue;
            };
            // A frame late (the window dragged) does not throw them far.
            let dt = now.duration_since(c.last).as_secs_f32().min(0.05) * PACE;
            c.last = now;
            c.painted = now;
            c.step(dt);
            let mesh = c.mesh();
            if !mesh.is_empty() {
                ui.painter().add(egui::Shape::mesh(mesh));
            }
            moving = true;
        }
        if moving {
            ui.ctx().request_repaint();
        }
    }

    /// For the tests.
    pub fn report(&self) -> Value {
        let inner = self.lock();
        let mut waiting = 0;
        let mut flying = Vec::new();
        for i in &inner.items {
            match &i.state {
                State::Waiting { .. } => waiting += 1,
                State::Unseen => {}
                State::Flying(c) => flying.push(json!({
                    "id": i.id, "grains": c.grains.len(), "alive": c.alive,
                    "t": c.t, "room": c.room(),
                })),
            }
        }
        json!({
            "waiting": waiting, "flying": flying,
            "clouds": inner.clouds, "skipped": inner.skipped,
        })
    }
}

/// The picture a screenshot took, once it came.
fn taken(shot: &Shot) -> Option<Arc<ColorImage>> {
    shot.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

impl Cloud {
    /// The dust of what `image` (the window) shows at `at`, drawn on `bg`,
    /// in at most `budget` grains. None when nothing there is not `bg`.
    fn new(
        ctx: &egui::Context,
        image: &ColorImage,
        at: &Seen,
        bg: Color32,
        budget: usize,
        rng: &mut Rng,
    ) -> Option<Cloud> {
        let ppp = ctx.pixels_per_point();
        let [iw, ih] = image.size;
        let px = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
        let (x0, x1) = (
            px((at.rect.min.x * ppp).floor(), iw),
            px((at.rect.max.x * ppp).ceil(), iw),
        );
        let (y0, y1) = (
            px((at.rect.min.y * ppp).floor(), ih),
            px((at.rect.max.y * ppp).ceil(), ih),
        );
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        // Over nothing, and only what is not the background: the bounds of
        // the message as it shows.
        let w = x1 - x0;
        let mut cut = vec![Color32::TRANSPARENT; w * (y1 - y0)];
        let (mut bx0, mut by0, mut bx1, mut by1) = (usize::MAX, usize::MAX, 0, 0);
        for y in y0..y1 {
            for x in x0..x1 {
                let c = unblend(image.pixels[y * iw + x], bg);
                if c.a() > 0 {
                    cut[(y - y0) * w + x - x0] = c;
                    bx0 = bx0.min(x - x0);
                    bx1 = bx1.max(x - x0 + 1);
                    by0 = by0.min(y - y0);
                    by1 = by1.max(y - y0 + 1);
                }
            }
        }
        if bx1 <= bx0 || by1 <= by0 {
            return None;
        }
        let (cw, ch) = (bx1 - bx0, by1 - by0);
        let pixels: Vec<Color32> = (by0..by1)
            .flat_map(|y| cut[y * w + bx0..y * w + bx1].iter().copied())
            .collect();
        drop(cut);
        // Grains of a pixel, or bigger when that would be too many.
        let filled = |x: usize, y: usize, gw: usize, gh: usize| {
            (y..y + gh).any(|y| {
                pixels[y * cw + x..y * cw + x + gw]
                    .iter()
                    .any(|p| p.a() > 0)
            })
        };
        let count = |cell: usize| {
            let mut n = 0;
            for y in (0..ch).step_by(cell) {
                for x in (0..cw).step_by(cell) {
                    n += usize::from(filled(x, y, cell.min(cw - x), cell.min(ch - y)));
                }
            }
            n
        };
        let shown = pixels.iter().filter(|p| p.a() > 0).count();
        let mut cell = ((shown as f32 / budget.max(1) as f32).sqrt().ceil() as usize).max(1);
        while cell < 16 && count(cell) > budget {
            cell += 1;
        }
        let texel = 1.0 / ppp;
        let mut grains = Vec::new();
        for y in (0..ch).step_by(cell) {
            for x in (0..cw).step_by(cell) {
                let (gw, gh) = (cell.min(cw - x), cell.min(ch - y));
                if !filled(x, y, gw, gh) {
                    continue;
                }
                let dir = rng.roll() * std::f32::consts::TAU;
                let speed = SPEED.0 + rng.roll() * (SPEED.1 - SPEED.0);
                let frac = |v: usize, of: usize| v as f32 / of as f32;
                grains.push(Grain {
                    pos: vec2(x as f32, y as f32) * texel,
                    vel: vec2(dir.cos(), dir.sin()) * speed,
                    life: LIFE.0 + rng.roll() * (LIFE.1 - LIFE.0),
                    u: (x as f32 + gw as f32 / 2.0) / cw as f32,
                    uv: Rect::from_min_max(
                        pos2(frac(x, cw), frac(y, ch)),
                        pos2(frac(x + gw, cw), frac(y + gh, ch)),
                    ),
                    size: vec2(gw as f32, gh as f32) * texel,
                });
            }
        }
        let texture = ctx.load_texture(
            "poeira",
            ColorImage::new([cw, ch], pixels),
            TextureOptions::NEAREST,
        );
        let now = Instant::now();
        Some(Cloud {
            texture,
            origin: pos2((x0 + bx0) as f32 * texel, (y0 + by0) as f32 * texel),
            alive: grains.len(),
            grains,
            room: at.room,
            day: at.day.clone(),
            t: 0.0,
            last: now,
            painted: now,
        })
    }

    /// `dt` on, as Telegram's vertex shader moves its grains each frame.
    fn step(&mut self, dt: f32) {
        self.t += dt;
        let spread = 1.0 - (self.t / SPREAD).clamp(0.0, 1.0);
        let mut alive = 0;
        for g in &mut self.grains {
            if g.life <= 0.0 {
                continue;
            }
            alive += 1;
            // The sweep reaches it, and it picks up speed.
            let going = ((LEAD + self.t - g.u * SWEEP) / RAMP).clamp(0.0, 1.0);
            if going <= 0.0 {
                continue;
            }
            let k = dt * going;
            g.pos += g.vel * k;
            g.vel += vec2(SIDEWAYS * g.vel.x.signum() * spread, -RISE) * k;
            g.life = (g.life - BURN * k).max(0.0);
        }
        self.alive = alive;
    }

    fn mesh(&self) -> Mesh {
        let mut mesh = Mesh::with_texture(self.texture.id());
        mesh.reserve_vertices(self.alive * 4);
        mesh.reserve_triangles(self.alive * 2);
        for g in &self.grains {
            let a = g.life.min(FADE) / FADE;
            if a <= 0.0 {
                continue;
            }
            mesh.add_rect_with_uv(
                Rect::from_min_size(self.origin + g.pos, g.size),
                g.uv,
                Color32::from_white_alpha((a * 255.0).round() as u8),
            );
        }
        mesh
    }

    /// The room it takes in the list now.
    fn room(&self) -> f32 {
        let k = ((self.t - CLOSE_AT) / CLOSE_FOR).clamp(0.0, 1.0);
        self.room * (1.0 - k * k * (3.0 - 2.0 * k))
    }

    fn over(&self) -> bool {
        self.t >= END || (self.t >= CLOSE_AT + CLOSE_FOR && self.alive == 0)
    }
}

/// Pixel `c`, as it shows over `bg`, made a colour of its own over nothing
/// (premultiplied): over `bg` it is the very same pixel, so the dust starts
/// as the message was. The alpha is twice the least that can give it, up to
/// opaque, so a grain flying over something else still looks like itself;
/// the background itself comes out clear.
fn unblend(c: Color32, bg: Color32) -> Color32 {
    let need = |x: u8, b: u8| {
        let (x, b) = (f32::from(x) / 255.0, f32::from(b) / 255.0);
        if x > b {
            (x - b) / (1.0 - b).max(1e-3)
        } else {
            (b - x) / b.max(1e-3)
        }
    };
    let a = need(c.r(), bg.r())
        .max(need(c.g(), bg.g()))
        .max(need(c.b(), bg.b()));
    let a = (a * 2.0).min(1.0);
    if a < 1.0 / 255.0 {
        return Color32::TRANSPARENT;
    }
    let ch = |x: u8, b: u8| {
        let v = f32::from(x) / 255.0 - (1.0 - a) * f32::from(b) / 255.0;
        (v.clamp(0.0, a) * 255.0).round() as u8
    };
    Color32::from_rgba_premultiplied(
        ch(c.r(), bg.r()),
        ch(c.g(), bg.g()),
        ch(c.b(), bg.b()),
        (a * 255.0).round() as u8,
    )
}

/// The grains' dice (xorshift: nothing to keep secret here).
struct Rng(u64);

impl Rng {
    fn seeded() -> Rng {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        Rng(t | 1)
    }

    /// In [0, 1).
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32 / (1u64 << 24) as f32
    }
}
