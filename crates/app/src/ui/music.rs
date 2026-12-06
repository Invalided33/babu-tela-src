//! Music, in a call (everyone hears it) or out of one (this PC alone), in
//! two places:
//!
//! - the **mini player** in the side panel, above the call panel: the
//!   cover, the song, previous, pause and next; a click on it opens…
//! - the **music window**, over the app, made like the music apps (YouTube
//!   Music, Deezer, Spotify): at the left the way around (Início, Buscar,
//!   the songs liked, the artists followed, what played lately and the
//!   playlists made here); in the middle, under the back/forward buttons
//!   and the field (a song, an artist or a link, with artists, songs and
//!   albums suggested as one types, and the recent searches while nothing
//!   is typed), the page open: "Para você" (with the Flow of each mood and
//!   the new releases of the artists followed), the styles of music, the
//!   chart, what a search found (songs, artists, albums, playlists), a
//!   style, an artist, an album, a playlist, the words of the song playing
//!   (lit line by line); at the right what plays now with its time bar,
//!   previous/next, shuffle, repeat, the like, the words, the radio, the
//!   volume and what comes next (dragged to reorder, clicked to play now).
//!   Every song has its menu (⋯ or
//!   a right click): play now, play next, add to the queue, like, add to a
//!   playlist, go to the artist or the album, start a radio. A click out
//!   of the window, or Escape, puts it away; the music goes on.

use std::sync::Arc;

use egui::{
    Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Galley, Id, Key, Layout, Margin,
    Modifiers, Order, Pos2, Rect, ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder, Vec2, pos2,
    vec2,
};

use super::Acts;
use super::widgets::{self, Button, Ib};
use crate::core::Core;
use crate::icons::Icon;
use crate::music::catalog::{self, Found};
use crate::music::{Item, Loaded, Music, Page, Place, Repeat, State, Suggest, View, extractor};
use crate::theme::{self, *};
use crate::{t, tf};

/// Width of the window's left column (the way around), and its width
/// with icons only (a narrow window).
const NAV_W: f32 = 216.0;
const NAV_W_SLIM: f32 = 64.0;
/// Width of the window's right side (what plays now and the queue).
const SIDE_W: f32 = 312.0;
const SIDE_W_SLIM: f32 = 272.0;

/// A page of the music window.
#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    /// "Para você": suggestions from the profile.
    Home,
    /// Deezer's charts ("Em alta").
    Charts,
    /// The profile: artists picked, the YouTube account.
    Profile,
    /// The songs liked on YouTube.
    YouTubeLiked,
    Search(String),
    Artist(u64),
    Album(u64),
    Playlist(u64),
    /// The songs liked here.
    Liked,
    /// What played lately.
    History,
    /// A playlist made here.
    Mine(u64),
    /// "Buscar" with nothing typed: the recent searches and the styles.
    Browse,
    /// A style of music.
    Genre(u64),
    /// The words of the song playing.
    Lyrics,
    /// The artists followed.
    Artists,
}

/// Which of a search's results show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    All,
    Songs,
    Artists,
    Albums,
    Playlists,
}

/// A song's menu, open.
#[derive(Clone)]
struct Menu {
    song: Found,
    at: Pos2,
    /// The song is the `usize`th of playlist `u64` made here.
    mine: Option<(u64, usize)>,
    /// Showing the playlists to put it in.
    adding: bool,
}

/// The music window's own state: where it is, and where it was (for the
/// back and forward buttons).
pub struct MusicUi {
    stack: Vec<Screen>,
    at: usize,
    tab: Tab,
    menu: Option<Menu>,
    /// A playlist being named: `None` a new one, `Some(id)` renamed; and
    /// the name so far.
    naming: Option<(Option<u64>, String)>,
    focus_name: bool,
    /// The playlist whose "Excluir" was clicked once (a second click
    /// deletes it).
    deleting: Option<u64>,
    to_top: bool,
    /// The profile's field to find artists.
    profile_field: String,
    /// The browser chosen for YouTube (`None`: the first that works).
    browser: Option<String>,
    /// The line of the words last brought to the middle (the page follows
    /// the song only when the line changes, so a scroll by hand stays).
    lyrics_line: Option<(String, usize)>,
    /// The id of the song of the queue being dragged.
    dragging: Option<String>,
    /// The recent searches show under the field (it got the keyboard with
    /// nothing typed).
    recent_open: bool,
}

impl Default for MusicUi {
    fn default() -> Self {
        MusicUi {
            stack: vec![Screen::Home],
            at: 0,
            tab: Tab::All,
            menu: None,
            naming: None,
            focus_name: false,
            deleting: None,
            to_top: false,
            profile_field: String::new(),
            browser: None,
            lyrics_line: None,
            dragging: None,
            recent_open: false,
        }
    }
}

impl MusicUi {
    pub fn current(&self) -> &Screen {
        &self.stack[self.at]
    }

    /// Opens a page (what was ahead of this one is forgotten, as in a
    /// browser).
    pub fn go(&mut self, screen: Screen) {
        self.menu = None;
        self.deleting = None;
        if *self.current() == screen {
            return;
        }
        self.stack.truncate(self.at + 1);
        self.stack.push(screen);
        if self.stack.len() > 60 {
            self.stack.remove(0);
        }
        self.at = self.stack.len() - 1;
        self.tab = Tab::All;
        self.to_top = true;
        self.lyrics_line = None;
    }

    fn back(&mut self) {
        if self.at > 0 {
            self.at -= 1;
            self.moved();
        }
    }

    fn forward(&mut self) {
        if self.at + 1 < self.stack.len() {
            self.at += 1;
            self.moved();
        }
    }

    fn moved(&mut self) {
        self.menu = None;
        self.deleting = None;
        self.tab = Tab::All;
        self.to_top = true;
    }

    /// Opens a song's menu at `at` (for the tests' pictures).
    pub fn show_menu(&mut self, song: Found, at: Pos2) {
        self.menu = Some(Menu {
            song,
            at,
            mine: None,
            adding: false,
        });
    }

    /// The recent searches under the field (for the tests' pictures).
    pub fn show_recent(&mut self) {
        self.recent_open = true;
    }

    /// A song of the queue held as in a drag (for the tests' pictures).
    pub fn hold_in_queue(&mut self, id: Option<String>) {
        self.dragging = id;
    }

    /// A playlist went: the pages that showed it show the start instead.
    fn forget_mine(&mut self, id: u64) {
        for s in &mut self.stack {
            if *s == Screen::Mine(id) {
                *s = Screen::Home;
            }
        }
    }

    /// Escape: closes the innermost thing open. False when nothing was.
    fn escape(&mut self) -> bool {
        if self.menu.take().is_some() {
            return true;
        }
        if self.naming.take().is_some() {
            return true;
        }
        self.deleting.take().is_some()
    }
}

/// What every row needs to know about now.
struct Here {
    /// The key (`Found::key`) of the song playing.
    playing: Option<String>,
    paused: bool,
    in_call: bool,
    /// My name, for the queue's "added by".
    name: String,
}

/// The music window over the app, drawn this frame while it is open.
pub fn overlay(ctx: &egui::Context, core: &mut Core, acts: &mut Acts) {
    let rect = place(ctx, core);
    // A click anywhere out of it puts it away (the music goes on).
    let pressed_out = ctx.input(|i| {
        i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|p| !rect.contains(p))
    });
    if pressed_out {
        acts.later(Core::close_music);
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        if core.music_suggest_open || core.music_ui.recent_open {
            core.music_suggest_open = false;
            core.music_ui.recent_open = false;
        } else if !core.music_ui.escape() {
            acts.later(Core::close_music);
        }
    }
    let shown = ctx.animate_bool_with_time(Id::unique("music-window-shown"), true, 0.12);
    egui::Area::new(Id::unique("music-window"))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            ui.set_opacity(shown);
            Frame::new()
                .fill(BG2())
                .corner_radius(CornerRadius::same(14))
                .stroke(Stroke::new(1.0, BG0()))
                .shadow(egui::Shadow {
                    offset: [0, 10],
                    blur: 32,
                    spread: 0,
                    color: Color32::from_black_alpha(140),
                })
                .show(ui, |ui| {
                    ui.set_min_size(rect.size());
                    ui.set_max_size(rect.size());
                    body(ui, core, rect, acts);
                });
        });
    song_menu(ctx, core, rect, acts);
}

/// Where the window goes: over the conversation, beside the side panel,
/// as big as fits up to a comfortable size.
fn place(ctx: &egui::Context, core: &Core) -> Rect {
    let content = ctx.content_rect();
    let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
    let mut area = content;
    if !fullscreen {
        area.min.y += TITLEBAR_H;
        if core.phase == crate::core::Phase::Ready && content.width() > 1500.0 {
            area.min.x += RAIL_W + SIDEBAR_W;
        }
    }
    let area = area.shrink(16.0);
    let size = vec2(area.width().min(1320.0), area.height().min(900.0));
    Rect::from_center_size(area.center(), size)
}

fn body(ui: &mut Ui, core: &mut Core, rect: Rect, acts: &mut Acts) {
    let view = core.music.view();
    // Keep the clock ticking: without this egui would only redraw when the
    // mouse moved, and the time on screen would freeze.
    if !view.items.is_empty() && view.state == State::Playing {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
    let here = Here {
        playing: view.items.front().map(|i| Music::found_of(i).key()),
        paused: view.state == State::Paused,
        in_call: core.voice.channel_id().is_some(),
        name: my_name(core),
    };
    let slim = rect.width() < 1080.0;
    let nav_w = if slim { NAV_W_SLIM } else { NAV_W };
    let side_w = if rect.width() < 940.0 {
        SIDE_W_SLIM
    } else {
        SIDE_W
    };
    let nav_r = Rect::from_min_max(rect.min, pos2(rect.left() + nav_w, rect.bottom()));
    let side_r = Rect::from_min_max(pos2(rect.right() - side_w, rect.top()), rect.max);
    let main_r = Rect::from_min_max(
        pos2(nav_r.right(), rect.top()),
        pos2(side_r.left(), rect.bottom()),
    );
    ui.painter().rect_filled(
        nav_r,
        CornerRadius {
            nw: 14,
            sw: 14,
            ne: 0,
            se: 0,
        },
        BG1(),
    );
    ui.painter().rect_filled(
        side_r,
        CornerRadius {
            nw: 0,
            sw: 0,
            ne: 14,
            se: 14,
        },
        BG1(),
    );
    ui.scope_builder(
        UiBuilder::new().max_rect(nav_r.shrink2(vec2(10.0, 16.0))),
        |ui| {
            nav(ui, core, &here, slim, acts);
        },
    );
    // The widths inside the scroll areas are taken before them, with the
    // scroll bar's room always kept: taken inside, the bar coming and going
    // changed them, the square cover with them, so the bar came and went
    // again, and the side shook up and down.
    ui.scope_builder(UiBuilder::new().max_rect(side_r.shrink(16.0)), |ui| {
        let width = ui.available_width() - SCROLL_ROOM;
        ScrollArea::vertical()
            .id_salt("music-side")
            .auto_shrink([false, false])
            .show(ui, |ui| side(ui, core, &view, &here, width, acts));
    });
    ui.scope_builder(
        UiBuilder::new().max_rect(Rect::from_min_max(
            main_r.min + vec2(22.0, 16.0),
            main_r.max - vec2(6.0, 0.0),
        )),
        |ui| {
            top_bar(ui, core, acts);
            ui.add_space(8.0);
            let mut area = ScrollArea::vertical()
                .id_salt("music-main")
                .auto_shrink([false, false]);
            if std::mem::take(&mut core.music_ui.to_top) {
                area = area.vertical_scroll_offset(0.0);
            }
            let screen = core.music_ui.current().clone();
            let width = ui.available_width() - SCROLL_ROOM;
            area.show(ui, |ui| {
                ui.set_width(width);
                show_screen(ui, core, &screen, &here, acts);
                ui.add_space(24.0);
            });
        },
    );
}

// ---------------------------------------------------------------- the left column

fn nav(ui: &mut Ui, core: &mut Core, here: &Here, slim: bool, acts: &mut Acts) {
    let title = if here.in_call {
        t!("music.title")
    } else {
        t!("music.short_title")
    };
    ui.horizontal(|ui| {
        ui.add_space(if slim { 11.0 } else { 6.0 });
        let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
        Icon::Music.image(22.0, ACCENT()).paint_at(ui, r);
        if !slim {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(title)
                    .font(theme::bold(17.0))
                    .color(TEXT()),
            );
        }
    });
    ui.add_space(14.0);
    let cur = core.music_ui.current().clone();
    if nav_item(
        ui,
        Icon::Home,
        t!("music.home"),
        cur == Screen::Home,
        None,
        slim,
    ) {
        acts.later(|c| c.music_ui.go(Screen::Home));
    }
    if nav_item(
        ui,
        Icon::Search,
        t!("music.search_nav"),
        matches!(cur, Screen::Search(_) | Screen::Browse | Screen::Genre(_)),
        None,
        slim,
    ) {
        acts.later(|c| {
            c.music_ui.go(Screen::Browse);
            c.music_focus = true;
        });
    }
    if nav_item(
        ui,
        Icon::Star,
        t!("music.charts"),
        cur == Screen::Charts,
        None,
        slim,
    ) {
        acts.later(|c| c.music_ui.go(Screen::Charts));
    }
    if nav_item(
        ui,
        Icon::User,
        t!("music.profile"),
        cur == Screen::Profile,
        None,
        slim,
    ) {
        acts.later(|c| c.music_ui.go(Screen::Profile));
    }
    ui.add_space(16.0);
    ui.horizontal(|ui| {
        if !slim {
            ui.add_space(6.0);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            Icon::Library.image(18.0, MUTED()).paint_at(ui, r);
            ui.label(
                egui::RichText::new(t!("music.library"))
                    .font(theme::bold(13.0))
                    .color(MUTED()),
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let side = if slim { ui.available_width() } else { 26.0 };
            if widgets::icon_button(ui, Icon::Plus, side, Ib::Bare, t!("music.new_playlist"))
                .clicked()
            {
                acts.later(new_playlist);
            }
        });
    });
    ui.add_space(6.0);
    let (liked, followed, lists) = core.music.with_library(|l| {
        (
            l.liked.len(),
            l.profile.artists.len(),
            l.playlists
                .iter()
                .map(|p| (p.id, p.name.clone(), p.tracks.len()))
                .collect::<Vec<_>>(),
        )
    });
    if nav_item(
        ui,
        Icon::HeartOn,
        t!("music.liked_songs"),
        cur == Screen::Liked,
        Some(liked),
        slim,
    ) {
        acts.later(|c| c.music_ui.go(Screen::Liked));
    }
    if nav_item(
        ui,
        Icon::Users,
        t!("music.followed"),
        cur == Screen::Artists,
        Some(followed),
        slim,
    ) {
        acts.later(|c| c.music_ui.go(Screen::Artists));
    }
    if nav_item(
        ui,
        Icon::Clock,
        t!("music.recent"),
        cur == Screen::History,
        None,
        slim,
    ) {
        acts.later(|c| c.music_ui.go(Screen::History));
    }
    ScrollArea::vertical()
        .id_salt("music-nav-lists")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (id, name, n) in lists {
                if nav_item(
                    ui,
                    Icon::ListMusic,
                    &name,
                    cur == Screen::Mine(id),
                    Some(n),
                    slim,
                ) {
                    acts.later(move |c| c.music_ui.go(Screen::Mine(id)));
                }
            }
        });
}

/// "Nova playlist": made at once ("Playlist 3"), opened, its name ready
/// to be typed over.
fn new_playlist(c: &mut Core) {
    let id = c.music.edit_library(|l| l.new_playlist(""));
    c.music_ui.go(Screen::Mine(id));
    let name = c
        .music
        .with_library(|l| l.playlist(id).map(|p| p.name.clone()))
        .unwrap_or_default();
    c.music_ui.naming = Some((Some(id), name));
    c.music_ui.focus_name = true;
}

/// A line of the left column. Returns whether it was clicked.
fn nav_item(
    ui: &mut Ui,
    icon: Icon,
    text: &str,
    selected: bool,
    count: Option<usize>,
    slim: bool,
) -> bool {
    let w = ui.available_width();
    let (rect, resp) =
        ui.allocate_exact_size(vec2(w, if slim { 42.0 } else { 36.0 }), Sense::click());
    crate::smoke::target(|| format!("music-nav:{text}"), rect);
    let mut resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if slim {
        resp = resp.on_hover_text(text);
    }
    if selected || resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(8),
            if selected { BG3() } else { BG2() },
        );
    }
    let color = if selected || resp.hovered() {
        TEXT()
    } else {
        MUTED()
    };
    let icon_color = if selected { ACCENT() } else { color };
    let icon_x = if slim {
        rect.center().x
    } else {
        rect.left() + 18.0
    };
    icon.image(18.0, icon_color).paint_at(
        ui,
        Rect::from_center_size(pos2(icon_x, rect.center().y), Vec2::splat(18.0)),
    );
    if slim {
        return resp.clicked();
    }
    let count_w = if count.is_some() { 30.0 } else { 0.0 };
    let g = one_line(ui, text, theme::body(), w - 44.0 - count_w);
    ui.painter().galley(
        pos2(rect.left() + 36.0, rect.center().y - g.size().y / 2.0),
        g,
        color,
    );
    if let Some(n) = count {
        ui.painter().text(
            pos2(rect.right() - 8.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            n.to_string(),
            theme::tiny(),
            FAINT(),
        );
    }
    resp.clicked()
}

/// The field where a playlist gets its name (a new one, or renamed).
fn name_field(ui: &mut Ui, core: &mut Core, acts: &mut Acts) {
    let focus = std::mem::take(&mut core.music_ui.focus_name);
    let Some((target, name)) = core.music_ui.naming.as_mut() else {
        return;
    };
    let target = *target;
    let resp = ui.add(
        TextEdit::singleline(name)
            .hint_text(t!("music.playlist_name"))
            .desired_width(ui.available_width())
            .margin(Margin::symmetric(10, 8))
            .background_color(BG2())
            .font(theme::body()),
    );
    if focus {
        resp.request_focus();
    }
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if enter {
        let name = name.clone();
        acts.later(move |c| {
            match target {
                None => {
                    let id = c.music.edit_library(|l| l.new_playlist(&name));
                    c.music_ui.go(Screen::Mine(id));
                }
                Some(id) => c.music.edit_library(|l| l.rename_playlist(id, &name)),
            }
            c.music_ui.naming = None;
        });
    } else if resp.lost_focus() {
        acts.later(|c| c.music_ui.naming = None);
    }
}

// ---------------------------------------------------------------- the top bar

/// Back, forward, the field (a song's name, an artist or a link, with the
/// artists it suggests) and the button that puts the window away.
fn top_bar(ui: &mut Ui, core: &mut Core, acts: &mut Acts) {
    let focus = std::mem::take(&mut core.music_focus);
    let name = my_name(core);
    let suggest = core.music.suggest_view();
    let id = Id::unique("music-field");
    let can_back = core.music_ui.at > 0;
    let can_forward = core.music_ui.at + 1 < core.music_ui.stack.len();
    let field_rect = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let back = ui
                .add_enabled_ui(can_back, |ui| {
                    widgets::icon_button(ui, Icon::Left, 34.0, Ib::Bare, t!("music.back"))
                })
                .inner;
            if back.clicked() {
                acts.later(|c| c.music_ui.back());
            }
            let forward = ui
                .add_enabled_ui(can_forward, |ui| {
                    widgets::icon_button(ui, Icon::Right, 34.0, Ib::Bare, t!("music.forward"))
                })
                .inner;
            if forward.clicked() {
                acts.later(|c| c.music_ui.forward());
            }
            ui.add_space(8.0);
            let typed_before = core.music_field.trim().to_owned();
            let top = completion(&suggest, &typed_before);
            // Tab takes the suggested artist (the field keeps the keyboard).
            let tab = top.is_some()
                && ui.memory(|m| m.has_focus(id))
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab));
            if tab && let Some(full) = &top {
                core.music_field = full.clone();
                set_caret_end(ui.ctx(), id, full.chars().count());
            }
            let field = &mut core.music_field;
            let out = TextEdit::singleline(field)
                .id(id)
                .hint_text(t!("music.link_or_search_hint"))
                .desired_width((ui.available_width() - 150.0).min(560.0))
                .margin(Margin::symmetric(14, 10))
                .background_color(BG1())
                .font(theme::body())
                .lock_focus(true)
                .show(ui);
            let resp = out.response.clone();
            if focus {
                resp.request_focus();
            }
            // The rest of the artist's name, faint, after what was typed.
            if resp.has_focus()
                && let Some(full) = completion(&suggest, field.trim())
                && field.trim() == field.as_str()
            {
                let rest: String = full.chars().skip(field.chars().count()).collect();
                let at = out.galley_pos + vec2(out.galley.size().x, 0.0);
                ui.painter().text(
                    at,
                    egui::Align2::LEFT_TOP,
                    format!("{rest}   ⇥"),
                    theme::body(),
                    FAINT(),
                );
            }
            if resp.changed() {
                core.music_suggest_open = !field.trim().is_empty();
                let text = field.clone();
                acts.later(move |c| c.music.suggest(&text));
            }
            let typed = field.trim().to_owned();
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            // A link goes in the queue; anything else is looked up.
            let is_link = extractor::classify(&typed).is_some();
            ui.add_space(4.0);
            let label = if is_link {
                t!("music.add")
            } else {
                t!("music.search")
            };
            let clicked = Button::primary(label)
                .enabled(!typed.is_empty())
                .show(ui)
                .clicked();
            if (clicked || enter) && !typed.is_empty() {
                core.music_suggest_open = false;
                if is_link {
                    field.clear();
                    acts.later(move |c| c.music.add_url(typed, name.clone()));
                } else {
                    acts.later(move |c| search_for(c, typed));
                }
            }
            // Only a click shows them: the field also takes the keyboard by
            // itself as the window opens, and they would cover the page.
            if resp.clicked() && field.trim().is_empty() {
                core.music_ui.recent_open = true;
            }
            if !field.trim().is_empty() {
                core.music_ui.recent_open = false;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, Icon::Down, 32.0, Ib::Bare, t!("music.minimize"))
                    .clicked()
                {
                    acts.later(Core::close_music);
                }
            });
            resp.rect
        })
        .inner;
    let typed = core.music_field.trim().to_owned();
    let picked = if core.music_suggest_open
        && suggest.query == typed
        && !(suggest.artists.is_empty() && suggest.tracks.is_empty() && suggest.albums.is_empty())
    {
        suggestions(ui, core, &suggest, field_rect)
    } else if core.music_ui.recent_open && typed.is_empty() {
        let recent: Vec<String> = core
            .music
            .with_library(|l| l.searches.iter().cloned().collect());
        if recent.is_empty() {
            None
        } else {
            recent_searches(ui, &recent, field_rect)
        }
    } else {
        None
    };
    match picked {
        Some(Pick::Artist(artist)) => {
            core.music_field = artist.name.clone();
            core.music_suggest_open = false;
            let screen = if artist.id > 0 {
                Screen::Artist(artist.id)
            } else {
                Screen::Search(artist.name)
            };
            acts.later(move |c| c.music_ui.go(screen));
        }
        Some(Pick::Song(song)) => {
            core.music_suggest_open = false;
            let n = my_name(core);
            acts.later(move |c| c.music.play_many(vec![song], Place::Now, n));
        }
        Some(Pick::Album(id)) => {
            core.music_suggest_open = false;
            acts.later(move |c| c.music_ui.go(Screen::Album(id)));
        }
        Some(Pick::Search(q)) => {
            core.music_field = q.clone();
            core.music_ui.recent_open = false;
            acts.later(move |c| search_for(c, q));
        }
        Some(Pick::Forget(q)) => acts.later(move |c| c.music.edit_library(|l| l.forget_search(&q))),
        Some(Pick::Close) => {
            core.music_suggest_open = false;
            core.music_ui.recent_open = false;
        }
        None => {}
    }
    match core.music.extracting() {
        0 => {}
        1 => note(ui, t!("music.searching"), ACCENT()),
        n => note(ui, &tf!("music.searching_many", n = n), ACCENT()),
    }
}

/// The best-known artist whose name begins with what was typed, written
/// the artist's way: what Tab puts in the field.
fn completion(suggest: &Suggest, typed: &str) -> Option<String> {
    if typed.is_empty() || suggest.query != typed {
        return None;
    }
    let typed_low = typed.to_lowercase();
    suggest
        .artists
        .iter()
        .map(|a| &a.name)
        .find(|n| {
            let low = n.to_lowercase();
            low.starts_with(&typed_low) && low != typed_low
        })
        .map(|n| {
            // The letters typed stay as typed; the rest is the artist's.
            let rest: String = n.chars().skip(typed.chars().count()).collect();
            format!("{typed}{rest}")
        })
}

fn set_caret_end(ctx: &egui::Context, id: Id, chars: usize) {
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    let caret = egui::text::CCursor::new(egui::text::CharIndex(chars));
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(caret)));
    state.store(ctx, id);
}

/// A search: kept in the recent ones, and its page opened.
fn search_for(c: &mut Core, query: String) {
    c.music.edit_library(|l| l.searched(&query));
    c.music_ui.recent_open = false;
    c.music_ui.go(Screen::Search(query));
}

/// What was picked in the list under the field.
enum Pick {
    Artist(catalog::Artist),
    Song(Found),
    Album(u64),
    /// A recent search, made again.
    Search(String),
    /// A recent search's ✕.
    Forget(String),
    /// A press out of the list.
    Close,
}

/// The list under the field, over the page, framed as the menus are.
fn drop_list(
    ui: &Ui,
    id: &str,
    field: Rect,
    add: impl FnOnce(&mut Ui) -> Option<Pick>,
) -> Option<Pick> {
    let area = egui::Area::new(Id::unique(id))
        .order(Order::Tooltip)
        .fixed_pos(field.left_bottom() + vec2(0.0, 6.0))
        .show(ui.ctx(), |ui| {
            Frame::new()
                .fill(BG1())
                .corner_radius(CornerRadius::same(10))
                .stroke(Stroke::new(1.0, BG0()))
                .inner_margin(Margin::same(6))
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(110),
                })
                .show(ui, |ui| {
                    ui.set_width(field.width() - 12.0);
                    add(ui)
                })
                .inner
        });
    let r = area.response.rect;
    let out = ui.ctx().input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .press_origin()
                .is_some_and(|p| !r.contains(p) && !field.contains(p))
    });
    area.inner.or(out.then_some(Pick::Close))
}

fn drop_heading(ui: &mut Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(egui::RichText::new(text).font(theme::tiny()).color(MUTED()));
    ui.add_space(2.0);
}

/// A line of the list under the field: a picture, a name and a line under
/// it. Returns its response.
fn drop_row(
    ui: &mut Ui,
    core: &Core,
    cover: Option<&str>,
    round: bool,
    title: &str,
    sub: &str,
) -> egui::Response {
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    crate::smoke::target(|| format!("music-suggest:{title}"), row);
    if resp.hovered() {
        ui.painter().rect_filled(row, CornerRadius::same(8), BG3());
    }
    let pic = Rect::from_min_size(row.min + vec2(6.0, 5.0), Vec2::splat(32.0));
    paint_cover(ui, core, cover, pic, if round { 16 } else { 4 });
    let w = row.right() - pic.right() - 20.0;
    if sub.is_empty() {
        let g = one_line(ui, title, theme::body(), w);
        ui.painter().galley(
            pos2(pic.right() + 10.0, row.center().y - g.size().y / 2.0),
            g,
            TEXT(),
        );
    } else {
        let g = one_line(ui, title, theme::body(), w);
        ui.painter()
            .galley(pos2(pic.right() + 10.0, row.top() + 4.0), g, TEXT());
        let g = one_line(ui, sub, theme::tiny(), w);
        ui.painter()
            .galley(pos2(pic.right() + 10.0, row.top() + 23.0), g, MUTED());
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// The artists, songs and albums for what is typed. Returns the one
/// clicked.
fn suggestions(ui: &Ui, core: &Core, suggest: &Suggest, field: Rect) -> Option<Pick> {
    drop_list(ui, "music-suggest", field, |ui| {
        let mut picked = None;
        if !suggest.artists.is_empty() {
            drop_heading(ui, t!("music.artists"));
            for a in &suggest.artists {
                if drop_row(ui, core, a.picture_url.as_deref(), true, &a.name, "").clicked() {
                    picked = Some(Pick::Artist(a.clone()));
                }
            }
        }
        if !suggest.tracks.is_empty() {
            drop_heading(ui, t!("music.tab_songs"));
            for s in &suggest.tracks {
                if drop_row(ui, core, s.cover_url.as_deref(), false, &s.title, &s.artist)
                    .on_hover_text(t!("music.play_now"))
                    .clicked()
                {
                    picked = Some(Pick::Song(s.clone()));
                }
            }
        }
        if !suggest.albums.is_empty() {
            drop_heading(ui, t!("music.tab_albums"));
            for a in &suggest.albums {
                if drop_row(ui, core, a.cover_url.as_deref(), false, &a.title, &a.artist).clicked()
                {
                    picked = Some(Pick::Album(a.id));
                }
            }
        }
        picked
    })
}

/// The recent searches, under the field while nothing is typed.
fn recent_searches(ui: &Ui, recent: &[String], field: Rect) -> Option<Pick> {
    drop_list(ui, "music-recent", field, |ui| {
        let mut picked = None;
        drop_heading(ui, t!("music.recent_searches"));
        for (i, q) in recent.iter().enumerate() {
            let (row, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
            crate::smoke::target(|| format!("music-recent:{q}"), row);
            if resp.hovered() {
                ui.painter().rect_filled(row, CornerRadius::same(8), BG3());
            }
            Icon::Clock.image(16.0, MUTED()).paint_at(
                ui,
                Rect::from_center_size(pos2(row.left() + 16.0, row.center().y), Vec2::splat(16.0)),
            );
            let g = one_line(ui, q, theme::body(), row.width() - 80.0);
            ui.painter().galley(
                pos2(row.left() + 34.0, row.center().y - g.size().y / 2.0),
                g,
                TEXT(),
            );
            let x =
                Rect::from_center_size(pos2(row.right() - 16.0, row.center().y), Vec2::splat(26.0));
            if icon_at(
                ui,
                Id::unique(("music-recent-x", i)),
                x,
                Icon::X,
                MUTED(),
                t!("music.forget_search"),
            ) {
                picked = Some(Pick::Forget(q.clone()));
            } else if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                picked = Some(Pick::Search(q.clone()));
            }
        }
        picked
    })
}

fn note(ui: &mut Ui, text: &str, color: Color32) {
    ui.label(egui::RichText::new(text).font(theme::small()).color(color));
}

// ---------------------------------------------------------------- the pages

fn show_screen(ui: &mut Ui, core: &mut Core, screen: &Screen, here: &Here, acts: &mut Acts) {
    let page = match screen {
        Screen::Charts => Some(Page::Home),
        Screen::Search(q) => Some(Page::Search(q.clone())),
        Screen::Artist(id) => Some(Page::Artist(*id)),
        Screen::Album(id) => Some(Page::Album(*id)),
        Screen::Playlist(id) => Some(Page::Playlist(*id)),
        Screen::Genre(id) => Some(Page::Genre(*id)),
        Screen::Home
        | Screen::Profile
        | Screen::YouTubeLiked
        | Screen::Liked
        | Screen::History
        | Screen::Mine(_)
        | Screen::Browse
        | Screen::Lyrics
        | Screen::Artists => None,
    };
    if let Some(page) = page {
        let state = core.music.page(&page);
        let Some(data) = state.data else {
            ui.add_space(20.0);
            if let Some(e) = &state.error {
                widgets::sub(ui, e);
                ui.add_space(6.0);
                if Button::ghost(t!("music.retry")).small().show(ui).clicked() {
                    acts.later(move |c| c.music.reload(&page));
                }
            } else if state.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    widgets::sub(ui, t!("music.loading"));
                });
            }
            return;
        };
        match data {
            Loaded::Home(h) => charts(ui, core, &h, here, acts),
            Loaded::ForYou(_) => {}
            Loaded::Search(r) => {
                let q = match screen {
                    Screen::Search(q) => q.as_str(),
                    _ => "",
                };
                results(ui, core, q, &r, here, acts);
            }
            Loaded::Artist(a) => artist(ui, core, &a, here, acts),
            Loaded::Album(a) => album(ui, core, &a, here, acts),
            Loaded::Playlist(p) => playlist(ui, core, &p, here, acts),
            Loaded::Genre(g) => genre(ui, core, &g, here, acts),
            Loaded::Genres(_) | Loaded::Releases(_) | Loaded::Lyrics(_) => {}
        }
        return;
    }
    match screen {
        Screen::Browse => browse(ui, core, acts),
        Screen::Lyrics => lyrics(ui, core, acts),
        Screen::Artists => followed(ui, core, here, acts),
        Screen::Home => home(ui, core, here, acts),
        Screen::Profile => profile(ui, core, acts),
        Screen::YouTubeLiked => youtube_liked(ui, core, here, acts),
        Screen::Liked => liked(ui, core, here, acts),
        Screen::History => history(ui, core, here, acts),
        Screen::Mine(id) => mine(ui, core, *id, here, acts),
        _ => {}
    }
}

/// A page of the catalog drawn by `show` once here; until then a spinner,
/// or why it did not come with a "try again".
fn loaded(
    ui: &mut Ui,
    core: &Core,
    page: &Page,
    acts: &mut Acts,
    show: impl FnOnce(&mut Ui, Loaded, &mut Acts),
) {
    let state = core.music.page(page);
    match (state.data, state.error) {
        (Some(data), _) => show(ui, data, acts),
        (None, Some(e)) => {
            widgets::sub(ui, &e);
            ui.add_space(6.0);
            if Button::ghost(t!("music.retry")).small().show(ui).clicked() {
                let page = page.clone();
                acts.later(move |c| c.music.reload(&page));
            }
        }
        (None, None) => {
            ui.horizontal(|ui| {
                ui.spinner();
                widgets::sub(ui, t!("music.loading"));
            });
        }
    }
}

fn page_title(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::bold(28.0))
            .color(TEXT()),
    );
    ui.add_space(6.0);
}

/// "Buscar" with nothing typed yet: the recent searches and every style
/// of music, as the music apps show it.
fn browse(ui: &mut Ui, core: &Core, acts: &mut Acts) {
    page_title(ui, t!("music.search_nav"));
    let recent: Vec<String> = core
        .music
        .with_library(|l| l.searches.iter().cloned().collect());
    if !recent.is_empty() {
        ui.horizontal(|ui| {
            section(ui, t!("music.recent_searches"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Button::ghost(t!("music.clear_searches"))
                    .small()
                    .show(ui)
                    .clicked()
                {
                    acts.later(|c| c.music.edit_library(|l| l.searches.clear()));
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for q in recent {
                if chip(ui, &q, false) {
                    acts.later(move |c| {
                        c.music_field = q.clone();
                        search_for(c, q);
                    });
                }
            }
        });
    }
    section(ui, t!("music.browse_all"));
    loaded(ui, core, &Page::Genres, acts, |ui, data, acts| {
        if let Loaded::Genres(g) = data {
            genre_tiles(ui, core, &g, acts);
        }
    });
}

/// The colors of the styles' and moods' tiles, one after another.
const TILE_COLORS: [Color32; 10] = [
    Color32::from_rgb(220, 20, 140),
    Color32::from_rgb(30, 50, 100),
    Color32::from_rgb(132, 0, 231),
    Color32::from_rgb(230, 30, 50),
    Color32::from_rgb(20, 138, 8),
    Color32::from_rgb(225, 51, 0),
    Color32::from_rgb(39, 133, 106),
    Color32::from_rgb(80, 155, 245),
    Color32::from_rgb(186, 93, 7),
    Color32::from_rgb(71, 125, 149),
];

/// A colored tile with a name (and, at its corner, a picture tilted as
/// in the music apps). Returns whether it was clicked.
fn tile(
    ui: &mut Ui,
    core: &Core,
    name: &str,
    cover: Option<&str>,
    color: Color32,
    size: Vec2,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    crate::smoke::target(|| format!("music-tile:{name}"), rect);
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let color = if resp.hovered() {
        color.lerp_to_gamma(Color32::WHITE, 0.12)
    } else {
        color
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(10), color);
    if let Some(url) = cover {
        let side = (size.y * 0.62).min(size.x * 0.45);
        let pic = Rect::from_min_size(
            pos2(rect.right() - side * 0.8, rect.bottom() - side * 0.85),
            Vec2::splat(side),
        );
        let clip = ui.painter().with_clip_rect(rect);
        if let Some(img) = core.music.cover(url) {
            let tex = cover_texture(ui, url, &img);
            let mut mesh = egui::Mesh::with_texture(tex.id());
            mesh.add_rect_with_uv(
                pic,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            mesh.rotate(egui::emath::Rot2::from_angle(0.42), pic.center());
            clip.add(mesh);
        }
    }
    let g = ui.painter().layout(
        name.to_owned(),
        theme::bold(17.0),
        Color32::WHITE,
        size.x * 0.62,
    );
    ui.painter()
        .galley(rect.min + vec2(14.0, 12.0), g, Color32::WHITE);
    resp.clicked()
}

fn genre_tiles(ui: &mut Ui, core: &Core, genres: &[catalog::Genre], acts: &mut Acts) {
    let width = ui.available_width();
    let per_row = (((width + GAP) / (180.0 + GAP)).floor() as usize).max(2);
    let w = (width - GAP * (per_row - 1) as f32) / per_row as f32;
    for (r, row) in genres.chunks(per_row).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (j, g) in row.iter().enumerate() {
                let color = TILE_COLORS[(r * per_row + j) % TILE_COLORS.len()];
                if tile(
                    ui,
                    core,
                    &g.name,
                    g.picture_url.as_deref(),
                    color,
                    vec2(w, 110.0),
                ) {
                    let id = g.id;
                    acts.later(move |c| c.music_ui.go(Screen::Genre(id)));
                }
            }
        });
        ui.add_space(GAP);
    }
}

/// A style of music: its most played songs, artists, albums and playlists.
fn genre(ui: &mut Ui, core: &Core, g: &catalog::GenrePage, here: &Here, acts: &mut Acts) {
    header(
        ui,
        |ui, r| paint_cover(ui, core, g.genre.picture_url.as_deref(), r, 10),
        t!("music.genre"),
        &g.genre.name,
        None,
        &tf!("music.n_songs", n = g.tracks.len()),
        acts,
    );
    play_row(ui, &g.tracks, here, acts, |_, _| {});
    if !g.tracks.is_empty() {
        section(ui, t!("music.top_songs"));
        track_list(
            ui,
            core,
            &g.tracks[..g.tracks.len().min(10)],
            Rows::Cover,
            here,
            acts,
        );
    }
    if !g.artists.is_empty() {
        section(ui, t!("music.top_artists"));
        artist_cards(ui, core, &g.artists, 1, here, acts);
    }
    if !g.albums.is_empty() {
        section(ui, t!("music.top_albums"));
        album_cards(ui, core, &g.albums, 1, acts);
    }
    if !g.playlists.is_empty() {
        section(ui, t!("music.tab_playlists"));
        playlist_cards(ui, core, &g.playlists, 2, acts);
    }
}

/// The Flow: one tile per mood; a click plays that mood's songs.
fn flow(ui: &mut Ui, core: &Core, here: &Here, acts: &mut Acts) {
    section(ui, t!("music.flow"));
    note(ui, t!("music.flow_hint"), MUTED());
    ui.add_space(8.0);
    let width = ui.available_width();
    let per_row =
        (((width + 10.0) / (140.0 + 10.0)).floor() as usize).clamp(2, catalog::MOODS.len());
    let w = (width - 10.0 * (per_row - 1) as f32) / per_row as f32;
    for (r, row) in catalog::MOODS.chunks(per_row).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for (j, mood) in row.iter().enumerate() {
                let name = mood_name(mood.key);
                let color = TILE_COLORS[(r * per_row + j + 3) % TILE_COLORS.len()];
                if tile(ui, core, name, None, color, vec2(w, 64.0)) {
                    let by = here.name.clone();
                    acts.later(move |c| {
                        c.music.start_flow(mood, by);
                        c.toast(tf!("music.flow_started", mood = name));
                    });
                }
            }
        });
        ui.add_space(10.0);
    }
}

fn mood_name(key: &str) -> &'static str {
    match key {
        "animado" => t!("music.mood_animado"),
        "festa" => t!("music.mood_festa"),
        "calmo" => t!("music.mood_calmo"),
        "acustico" => t!("music.mood_acustico"),
        "foco" => t!("music.mood_foco"),
        "triste" => t!("music.mood_triste"),
        _ => t!("music.mood_viagem"),
    }
}

/// The artists followed, as cards.
fn followed(ui: &mut Ui, core: &Core, here: &Here, acts: &mut Acts) {
    let artists = core.music.with_library(|l| l.profile.artists.clone());
    header(
        ui,
        |ui, r| paint_badge(ui, r, Icon::Users),
        t!("music.library"),
        t!("music.followed"),
        None,
        &tf!("music.n_artists", n = artists.len()),
        acts,
    );
    if artists.is_empty() {
        widgets::sub(ui, t!("music.followed_empty"));
        return;
    }
    let cards: Vec<catalog::Artist> = artists
        .iter()
        .map(|a| catalog::Artist {
            id: a.id,
            name: a.name.clone(),
            picture_url: a.picture_url.clone(),
            fans: 0,
        })
        .collect();
    artist_cards(ui, core, &cards, 50, here, acts);
    section(ui, t!("music.new_releases"));
    releases(ui, core, acts, 3);
}

/// The new albums of the artists followed, as cards.
fn releases(ui: &mut Ui, core: &Core, acts: &mut Acts, rows: usize) {
    let page = core.music.releases_page();
    loaded(ui, core, &page, acts, |ui, data, acts| {
        if let Loaded::Releases(a) = data {
            if a.is_empty() {
                widgets::sub(ui, t!("music.no_releases"));
            } else {
                album_cards(ui, core, &a, rows, acts);
            }
        }
    });
}

/// The words of the song playing: with the time of each line, the line
/// sung now lit and kept in the middle, and a click on a line goes there.
fn lyrics(ui: &mut Ui, core: &mut Core, acts: &mut Acts) {
    let view = core.music.view();
    let Some(item) = view.items.front() else {
        page_title(ui, t!("music.lyrics"));
        widgets::sub(ui, t!("music.nothing_playing"));
        return;
    };
    let song = Music::found_of(item);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
        paint_cover(ui, core, item.cover.as_deref(), r, 6);
        ui.add_space(10.0);
        ui.vertical(|ui| {
            ui.add_space(6.0);
            widgets::ellipsis(ui, &song.title, theme::bold(20.0), TEXT());
            widgets::ellipsis(ui, &song.artist, theme::small(), MUTED());
        });
    });
    ui.add_space(18.0);
    let page = Page::lyrics_of(&song);
    let state = core.music.page(&page);
    let Some(Loaded::Lyrics(found)) = state.data else {
        if let Some(e) = state.error {
            widgets::sub(ui, &e);
            if Button::ghost(t!("music.retry")).small().show(ui).clicked() {
                acts.later(move |c| c.music.reload(&page));
            }
        } else {
            ui.horizontal(|ui| {
                ui.spinner();
                widgets::sub(ui, t!("music.loading"));
            });
        }
        return;
    };
    let Some(words) = found.as_ref() else {
        widgets::sub(ui, t!("music.no_lyrics"));
        return;
    };
    let width = ui.available_width().min(760.0);
    if words.synced.is_empty() {
        note(ui, t!("music.lyrics_unsynced"), FAINT());
        ui.add_space(8.0);
        let g = ui
            .painter()
            .layout(words.plain.clone(), theme::bold(20.0), TEXT(), width);
        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
        ui.painter().galley(r.min, g, TEXT());
    } else {
        // A little ahead: the line shows as it begins to be sung.
        let at = view.elapsed + 0.3;
        let now = words.synced.iter().rposition(|(t, _)| *t <= at);
        let key = song.key();
        for (i, (t, line)) in words.synced.iter().enumerate() {
            let text = if line.is_empty() {
                "♪"
            } else {
                line.as_str()
            };
            let color = match now {
                Some(n) if n == i => TEXT(),
                Some(n) if i < n => MUTED(),
                _ => FAINT(),
            };
            let g = ui.painter().layout(
                text.to_owned(),
                theme::bold(24.0),
                Color32::PLACEHOLDER,
                width,
            );
            let (r, resp) = ui.allocate_exact_size(vec2(width, g.size().y + 14.0), Sense::click());
            crate::smoke::target(|| format!("music-lyric:{i}"), r);
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let color = if resp.hovered() && now != Some(i) {
                TEXT()
            } else {
                color
            };
            ui.painter().galley(r.min + vec2(0.0, 7.0), g, color);
            if resp.clicked() {
                let at = f64::from(*t);
                acts.later(move |c| c.music.seek(at));
            }
            if now == Some(i) && core.music_ui.lyrics_line.as_ref() != Some(&(key.clone(), i)) {
                ui.scroll_to_rect(r, Some(Align::Center));
                core.music_ui.lyrics_line = Some((key.clone(), i));
            }
        }
    }
    ui.add_space(16.0);
    note(ui, t!("music.lyrics_source"), FAINT());
}

fn charts(ui: &mut Ui, core: &Core, h: &catalog::Home, here: &Here, acts: &mut Acts) {
    ui.label(
        egui::RichText::new(t!("music.charts"))
            .font(theme::bold(28.0))
            .color(TEXT()),
    );
    ui.add_space(6.0);
    if !h.tracks.is_empty() {
        section(ui, t!("music.top_songs"));
        track_list(ui, core, &h.tracks, Rows::Cover, here, acts);
    }
    if !h.albums.is_empty() {
        section(ui, t!("music.top_albums"));
        album_cards(ui, core, &h.albums, 1, acts);
    }
    if !h.artists.is_empty() {
        section(ui, t!("music.top_artists"));
        artist_cards(ui, core, &h.artists, 1, here, acts);
    }
    if !h.playlists.is_empty() {
        section(ui, t!("music.top_playlists"));
        playlist_cards(ui, core, &h.playlists, 1, acts);
    }
}

/// "Para você": what played lately, YouTube's mixes for the account, songs
/// and artists like the profile's, and the songs liked on YouTube. With no
/// profile yet, the way to make one.
fn home(ui: &mut Ui, core: &Core, here: &Here, acts: &mut Acts) {
    core.music.refresh_youtube_if_old();
    ui.label(
        egui::RichText::new(t!("music.for_you"))
            .font(theme::bold(28.0))
            .color(TEXT()),
    );
    ui.add_space(6.0);
    let (has_taste, artists, youtube, recent) = core.music.with_library(|l| {
        (
            !l.seeds(1).is_empty() || l.profile.youtube.is_some(),
            l.profile.artists.clone(),
            l.profile.youtube.clone(),
            l.history.iter().take(16).cloned().collect::<Vec<_>>(),
        )
    });
    if !has_taste {
        onboarding(ui, acts);
        flow(ui, core, here, acts);
        return;
    }
    if !recent.is_empty() {
        section(ui, t!("music.recent"));
        song_cards(ui, core, &recent, 1, here, acts);
    }
    flow(ui, core, here, acts);
    match &youtube {
        Some(y) if !y.mixes.is_empty() => {
            section(ui, t!("music.your_mixes"));
            mix_cards(ui, core, &y.mixes, here, acts);
        }
        _ if core.music.youtube_busy() => {
            section(ui, t!("music.your_mixes"));
            ui.horizontal(|ui| {
                ui.spinner();
                widgets::sub(ui, t!("music.youtube_reading"));
            });
        }
        _ => {}
    }
    let page = core.music.for_you_page();
    let state = core.music.page(&page);
    match (&state.data, &state.error) {
        (Some(Loaded::ForYou(f)), _) => {
            if !f.tracks.is_empty() {
                section(ui, t!("music.songs_for_you"));
                track_list(
                    ui,
                    core,
                    &f.tracks[..f.tracks.len().min(15)],
                    Rows::Cover,
                    here,
                    acts,
                );
            }
            if !f.artists.is_empty() {
                section(ui, t!("music.artists_for_you"));
                artist_cards(ui, core, &f.artists, 1, here, acts);
            }
        }
        (_, Some(e)) => {
            section(ui, t!("music.songs_for_you"));
            widgets::sub(ui, e);
            if Button::ghost(t!("music.retry")).small().show(ui).clicked() {
                acts.later(move |c| c.music.reload(&page));
            }
        }
        _ => {
            section(ui, t!("music.songs_for_you"));
            ui.horizontal(|ui| {
                ui.spinner();
                widgets::sub(ui, t!("music.loading"));
            });
        }
    }
    let mine: Vec<catalog::Artist> = artists
        .iter()
        .filter(|a| a.id > 0)
        .map(|a| catalog::Artist {
            id: a.id,
            name: a.name.clone(),
            picture_url: a.picture_url.clone(),
            fans: 0,
        })
        .collect();
    if !mine.is_empty() {
        ui.horizontal(|ui| {
            section(ui, t!("music.new_releases"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Button::ghost(t!("music.see_all"))
                    .small()
                    .show(ui)
                    .clicked()
                {
                    acts.later(|c| c.music_ui.go(Screen::Artists));
                }
            });
        });
        releases(ui, core, acts, 1);
        section(ui, t!("music.your_artists"));
        artist_cards(ui, core, &mine, 1, here, acts);
    }
    if let Some(y) = &youtube
        && !y.liked.is_empty()
    {
        ui.horizontal(|ui| {
            section(ui, t!("music.youtube_liked"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Button::ghost(t!("music.see_all"))
                    .small()
                    .show(ui)
                    .clicked()
                {
                    acts.later(|c| c.music_ui.go(Screen::YouTubeLiked));
                }
            });
        });
        song_cards(ui, core, &y.liked, 1, here, acts);
    }
}

/// With no profile yet: what it is for, and the way to it.
fn onboarding(ui: &mut Ui, acts: &mut Acts) {
    ui.add_space(10.0);
    Frame::new()
        .fill(BG3())
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(22))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(96.0), Sense::hover());
                paint_badge(ui, r, Icon::User);
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(t!("music.onboarding_title"))
                            .font(theme::bold(20.0))
                            .color(TEXT()),
                    );
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(t!("music.onboarding_text")).color(MUTED()));
                    ui.add_space(10.0);
                    if Button::primary(t!("music.onboarding_go"))
                        .show(ui)
                        .clicked()
                    {
                        acts.later(|c| c.music_ui.go(Screen::Profile));
                    }
                });
            });
        });
}

/// YouTube's mixes for the account, as cards: a click plays the mix.
fn mix_cards(
    ui: &mut Ui,
    core: &Core,
    mixes: &[crate::music::library::Mix],
    here: &Here,
    acts: &mut Acts,
) {
    grid(ui, mixes, 1, |ui, _, mix, side| {
        let title = tf!("music.mix_of", name = mix.seed.artist);
        let sub = tf!("music.n_songs", n = mix.tracks.len() + 1);
        let (clicked, _) = card(
            ui,
            core,
            mix.seed.cover_url.as_deref(),
            false,
            &title,
            &sub,
            side,
            true,
        );
        if clicked {
            let mut list = vec![mix.seed.clone()];
            list.extend(mix.tracks.iter().cloned());
            play_list(acts, list, here);
        }
    });
}

/// The profile: the YouTube account (connect, update, disconnect) and the
/// artists the suggestions start from (picked here, or found in what was
/// liked on YouTube), with a field and suggestions to add more.
fn profile(ui: &mut Ui, core: &mut Core, acts: &mut Acts) {
    let (artists, youtube) = core
        .music
        .with_library(|l| (l.profile.artists.clone(), l.profile.youtube.clone()));
    let mut sub = tf!("music.n_artists", n = artists.len());
    if youtube.is_some() {
        sub.push_str(" · ");
        sub.push_str(t!("music.youtube_on"));
    }
    header(
        ui,
        |ui, r| paint_badge(ui, r, Icon::User),
        t!("music.profile"),
        t!("music.your_profile"),
        None,
        &sub,
        acts,
    );
    // The YouTube account.
    section(ui, "YouTube");
    let busy = core.music.youtube_busy();
    match &youtube {
        Some(y) => {
            widgets::sub(
                ui,
                &tf!(
                    "music.youtube_linked",
                    b = crate::music::youtube::pretty(&y.browser),
                    n = y.liked.len(),
                    m = y.mixes.len(),
                    when = ago(y.updated)
                ),
            );
            ui.add_space(8.0);
            let browser = y.browser.clone();
            ui.horizontal(|ui| {
                if Button::ghost(t!("music.youtube_update"))
                    .enabled(!busy)
                    .show(ui)
                    .clicked()
                {
                    acts.later(move |c| c.music.connect_youtube(Some(browser), false));
                }
                if Button::ghost(t!("music.youtube_liked")).show(ui).clicked() {
                    acts.later(|c| c.music_ui.go(Screen::YouTubeLiked));
                }
                if Button::ghost(t!("music.youtube_disconnect"))
                    .enabled(!busy)
                    .show(ui)
                    .clicked()
                {
                    acts.later(|c| c.music.disconnect_youtube());
                }
            });
        }
        None => {
            widgets::sub(ui, t!("music.youtube_explain"));
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                let chosen = core.music_ui.browser.clone();
                if chip(ui, t!("music.browser_auto"), chosen.is_none()) {
                    acts.later(|c| c.music_ui.browser = None);
                }
                for b in crate::music::youtube::BROWSERS {
                    if chip(
                        ui,
                        crate::music::youtube::pretty(b),
                        chosen.as_deref() == Some(*b),
                    ) {
                        acts.later(move |c| c.music_ui.browser = Some((*b).to_owned()));
                    }
                }
            });
            ui.add_space(8.0);
            let chosen = core.music_ui.browser.clone();
            if Button::primary(t!("music.youtube_connect"))
                .enabled(!busy)
                .show(ui)
                .clicked()
            {
                acts.later(move |c| c.music.connect_youtube(chosen, false));
            }
            ui.add_space(4.0);
            note(ui, t!("music.youtube_browsers_note"), MUTED());
        }
    }
    if busy {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spinner();
            widgets::sub(ui, t!("music.youtube_reading"));
        });
    }
    if let Some(e) = core.music.youtube_error() {
        ui.add_space(6.0);
        note(ui, &tf!("music.youtube_failed", e = e), DANGER);
    }
    // The artists.
    section(ui, t!("music.your_artists"));
    if artists.is_empty() {
        widgets::sub(ui, t!("music.no_artists"));
    } else {
        grid(ui, &artists, 20, |ui, _, a, side| {
            let at = ui.cursor().min;
            let sub = if a.from_youtube {
                t!("music.from_youtube")
            } else {
                t!("music.picked")
            };
            let (clicked, _) = card(
                ui,
                core,
                a.picture_url.as_deref(),
                true,
                &a.name,
                sub,
                side,
                false,
            );
            let x = Rect::from_center_size(at + vec2(side - 16.0, 16.0), Vec2::splat(28.0));
            ui.painter().circle_filled(x.center(), 14.0, BG1());
            if icon_at(
                ui,
                Id::unique(("music-profile-x", a.id, a.name.as_str())),
                x,
                Icon::X,
                TEXT(),
                t!("music.profile_remove"),
            ) {
                let (id, name) = (a.id, a.name.clone());
                acts.later(move |c| c.music.remove_from_profile(id, &name));
            } else if clicked && a.id > 0 {
                let id = a.id;
                acts.later(move |c| c.music_ui.go(Screen::Artist(id)));
            }
        });
    }
    // Adding artists: a field, and suggestions.
    section(ui, t!("music.add_artists"));
    let resp = ui.add(
        TextEdit::singleline(&mut core.music_ui.profile_field)
            .hint_text(t!("music.find_artist"))
            .desired_width(ui.available_width().min(420.0))
            .margin(Margin::symmetric(14, 10))
            .background_color(BG1())
            .font(theme::body()),
    );
    if resp.changed() {
        let text = core.music_ui.profile_field.clone();
        acts.later(move |c| c.music.suggest(&text));
    }
    ui.add_space(10.0);
    let typed = core.music_ui.profile_field.trim().to_owned();
    let suggest = core.music.suggest_view();
    let have = |a: &catalog::Artist| {
        artists
            .iter()
            .any(|p| (a.id > 0 && p.id == a.id) || p.name.eq_ignore_ascii_case(&a.name))
    };
    let found: Vec<catalog::Artist> = if !typed.is_empty() && suggest.query == typed {
        suggest.artists.clone()
    } else {
        // Like the profile's (once it has some), or the most played now.
        let page = core.music.for_you_page();
        let mut list = match core.music.page(&page).data {
            Some(Loaded::ForYou(f)) if !f.artists.is_empty() => f.artists.clone(),
            _ => Vec::new(),
        };
        if list.is_empty()
            && let Some(Loaded::Home(h)) = core.music.page(&Page::Home).data
        {
            list = h.artists.clone();
        }
        list
    };
    let found: Vec<catalog::Artist> = found.into_iter().filter(|a| !have(a)).collect();
    if typed.is_empty() && !found.is_empty() {
        note(ui, t!("music.suggested_artists"), MUTED());
        ui.add_space(6.0);
    }
    grid(ui, &found, 3, |ui, _, a, side| {
        let at = ui.cursor().min;
        let (clicked, _) = card(
            ui,
            core,
            a.picture_url.as_deref(),
            true,
            &a.name,
            t!("music.add_to_profile"),
            side,
            false,
        );
        let plus = Rect::from_center_size(at + vec2(side - 18.0, side - 18.0), Vec2::splat(34.0));
        widgets::paint_gradient(ui, plus, CornerRadius::same(17), 1.0);
        Icon::Plus
            .image(18.0, ACCENT_INK())
            .paint_at(ui, Rect::from_center_size(plus.center(), Vec2::splat(18.0)));
        if clicked {
            let a = a.clone();
            acts.later(move |c| c.music.add_to_profile(&a));
        }
    });
}

/// The songs liked on YouTube.
fn youtube_liked(ui: &mut Ui, core: &Core, here: &Here, acts: &mut Acts) {
    let songs: Vec<Found> = core.music.with_library(|l| {
        l.profile
            .youtube
            .as_ref()
            .map(|y| y.liked.clone())
            .unwrap_or_default()
    });
    header(
        ui,
        |ui, r| paint_badge(ui, r, Icon::HeartOn),
        "YouTube",
        t!("music.youtube_liked"),
        None,
        &tf!("music.n_songs", n = songs.len()),
        acts,
    );
    play_row(ui, &songs, here, acts, |_, _| {});
    if songs.is_empty() {
        widgets::sub(ui, t!("music.youtube_none"));
    }
    track_list(ui, core, &songs, Rows::Cover, here, acts);
}

/// "há 3 horas": how long ago a moment (seconds since 1970) was.
fn ago(secs: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let d = now.saturating_sub(secs);
    match d {
        0..=119 => t!("music.just_now").to_owned(),
        120..=7199 => tf!("music.minutes_ago", n = d / 60),
        7200..=172_799 => tf!("music.hours_ago", n = d / 3600),
        _ => tf!("music.days_ago", n = d / 86_400),
    }
}

fn results(ui: &mut Ui, core: &Core, q: &str, r: &catalog::Results, here: &Here, acts: &mut Acts) {
    ui.label(
        egui::RichText::new(tf!("music.search_results", q = q))
            .font(theme::bold(22.0))
            .color(TEXT()),
    );
    ui.add_space(8.0);
    let tab = core.music_ui.tab;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for (t, label) in [
            (Tab::All, t!("music.tab_all")),
            (Tab::Songs, t!("music.tab_songs")),
            (Tab::Artists, t!("music.tab_artists")),
            (Tab::Albums, t!("music.tab_albums")),
            (Tab::Playlists, t!("music.tab_playlists")),
        ] {
            if chip(ui, label, tab == t) {
                acts.later(move |c| c.music_ui.tab = t);
            }
        }
    });
    ui.add_space(6.0);
    if r.tracks.is_empty() && r.artists.is_empty() && r.albums.is_empty() && r.playlists.is_empty()
    {
        ui.add_space(10.0);
        widgets::sub(ui, &tf!("music.nothing_found", q = q));
        return;
    }
    match tab {
        Tab::All => {
            if let Some(best) = r.artists.first() {
                section(ui, t!("music.best_match"));
                artist_cards(ui, core, std::slice::from_ref(best), 1, here, acts);
            }
            if !r.tracks.is_empty() {
                section(ui, t!("music.tab_songs"));
                track_list(
                    ui,
                    core,
                    &r.tracks[..r.tracks.len().min(6)],
                    Rows::Cover,
                    here,
                    acts,
                );
            }
            if r.artists.len() > 1 {
                section(ui, t!("music.tab_artists"));
                artist_cards(ui, core, &r.artists[1..], 1, here, acts);
            }
            if !r.albums.is_empty() {
                section(ui, t!("music.tab_albums"));
                album_cards(ui, core, &r.albums, 1, acts);
            }
            if !r.playlists.is_empty() {
                section(ui, t!("music.tab_playlists"));
                playlist_cards(ui, core, &r.playlists, 1, acts);
            }
        }
        Tab::Songs => {
            ui.add_space(8.0);
            track_list(ui, core, &r.tracks, Rows::Cover, here, acts);
        }
        Tab::Artists => {
            ui.add_space(8.0);
            artist_cards(ui, core, &r.artists, 20, here, acts);
        }
        Tab::Albums => {
            ui.add_space(8.0);
            album_cards(ui, core, &r.albums, 20, acts);
        }
        Tab::Playlists => {
            ui.add_space(8.0);
            playlist_cards(ui, core, &r.playlists, 20, acts);
        }
    }
}

fn artist(ui: &mut Ui, core: &Core, a: &catalog::ArtistPage, here: &Here, acts: &mut Acts) {
    let fans = if a.artist.fans > 0 {
        tf!("music.fans", n = big_number(a.artist.fans))
    } else {
        String::new()
    };
    header(
        ui,
        |ui, r| {
            paint_cover(
                ui,
                core,
                a.artist.picture_url.as_deref(),
                r,
                (r.width() / 2.0) as u8,
            )
        },
        t!("music.artist"),
        &a.artist.name,
        None,
        &fans,
        acts,
    );
    let (id, name) = (a.artist.id, a.artist.name.clone());
    let in_profile = core.music.with_library(|l| l.profile.has(id));
    let who = a.artist.clone();
    play_row(ui, &a.top, here, acts, |ui, acts| {
        if Button::ghost(t!("music.start_radio")).show(ui).clicked() {
            let by = here.name.clone();
            let name = name.clone();
            acts.later(move |c| c.music.start_radio(None, id, name, by));
        }
        let clicked = if in_profile {
            Button::ghost(t!("music.following"))
                .show(ui)
                .on_hover_text(t!("music.unfollow"))
                .clicked()
        } else {
            Button::primary(t!("music.follow")).show(ui).clicked()
        };
        if clicked {
            acts.later(move |c| {
                if in_profile {
                    c.music.remove_from_profile(who.id, &who.name);
                } else {
                    c.music.add_to_profile(&who);
                }
            });
        }
    });
    if !a.top.is_empty() {
        section(ui, t!("music.popular"));
        track_list(ui, core, &a.top, Rows::Cover, here, acts);
    }
    if !a.albums.is_empty() {
        section(ui, t!("music.discography"));
        album_cards(ui, core, &a.albums, 3, acts);
    }
    if !a.related.is_empty() {
        section(ui, t!("music.related"));
        artist_cards(ui, core, &a.related, 1, here, acts);
    }
}

fn album(ui: &mut Ui, core: &Core, a: &catalog::AlbumPage, here: &Here, acts: &mut Acts) {
    let kind = match a.album.kind.as_str() {
        "single" => t!("music.single"),
        "ep" => "EP",
        "compile" => t!("music.compilation"),
        _ => t!("music.album"),
    };
    let total: u32 = a.tracks.iter().map(|t| t.duration).sum();
    let mut sub = Vec::new();
    if !a.album.year.is_empty() {
        sub.push(a.album.year.clone());
    }
    sub.push(tf!("music.n_songs", n = a.tracks.len()));
    if total > 0 {
        sub.push(long_time(total));
    }
    let artist = (a.album.artist_id > 0)
        .then_some((a.album.artist.as_str(), Screen::Artist(a.album.artist_id)));
    header(
        ui,
        |ui, r| paint_cover(ui, core, a.album.cover_url.as_deref(), r, 10),
        kind,
        &a.album.title,
        artist,
        &sub.join(" · "),
        acts,
    );
    let (title, tracks) = (a.album.title.clone(), a.tracks.clone());
    play_row(ui, &a.tracks, here, acts, |ui, acts| {
        save_as_playlist(ui, title, tracks, acts)
    });
    track_list(ui, core, &a.tracks, Rows::Numbered, here, acts);
}

fn playlist(ui: &mut Ui, core: &Core, p: &catalog::PlaylistPage, here: &Here, acts: &mut Acts) {
    let mut sub = Vec::new();
    if !p.playlist.by.is_empty() {
        sub.push(p.playlist.by.clone());
    }
    sub.push(tf!(
        "music.n_songs",
        n = p.playlist.tracks.max(p.tracks.len() as u32)
    ));
    header(
        ui,
        |ui, r| paint_cover(ui, core, p.playlist.picture_url.as_deref(), r, 10),
        t!("music.playlist"),
        &p.playlist.title,
        None,
        &sub.join(" · "),
        acts,
    );
    if !p.description.trim().is_empty() {
        ui.label(
            egui::RichText::new(p.description.trim())
                .font(theme::small())
                .color(MUTED()),
        );
        ui.add_space(8.0);
    }
    let (title, tracks) = (p.playlist.title.clone(), p.tracks.clone());
    play_row(ui, &p.tracks, here, acts, |ui, acts| {
        save_as_playlist(ui, title, tracks, acts)
    });
    track_list(ui, core, &p.tracks, Rows::Cover, here, acts);
}

/// "Salvar como playlist": an album or a Deezer playlist becomes a
/// playlist here.
fn save_as_playlist(ui: &mut Ui, title: String, tracks: Vec<Found>, acts: &mut Acts) {
    if Button::ghost(t!("music.save_as_playlist"))
        .show(ui)
        .clicked()
    {
        acts.later(move |c| {
            let id = c.music.edit_library(|l| {
                let id = l.new_playlist(&title);
                l.add_to_playlist(id, &tracks);
                id
            });
            c.toast(tf!("music.saved_playlist", name = title));
            c.music_ui.go(Screen::Mine(id));
        });
    }
}

fn liked(ui: &mut Ui, core: &Core, here: &Here, acts: &mut Acts) {
    let songs: Vec<Found> = core.music.with_library(|l| l.liked.clone());
    header(
        ui,
        |ui, r| paint_badge(ui, r, Icon::HeartOn),
        t!("music.playlist"),
        t!("music.liked_songs"),
        None,
        &tf!("music.n_songs", n = songs.len()),
        acts,
    );
    play_row(ui, &songs, here, acts, |_, _| {});
    if songs.is_empty() {
        widgets::sub(ui, t!("music.liked_empty"));
    }
    track_list(ui, core, &songs, Rows::Cover, here, acts);
}

fn history(ui: &mut Ui, core: &Core, here: &Here, acts: &mut Acts) {
    let songs: Vec<Found> = core
        .music
        .with_library(|l| l.history.iter().cloned().collect());
    header(
        ui,
        |ui, r| paint_badge(ui, r, Icon::Clock),
        t!("music.history"),
        t!("music.recent"),
        None,
        &tf!("music.n_songs", n = songs.len()),
        acts,
    );
    play_row(ui, &songs, here, acts, |ui, acts| {
        if Button::ghost(t!("music.clear_history")).show(ui).clicked() {
            acts.later(|c| c.music.edit_library(|l| l.history.clear()));
        }
    });
    if songs.is_empty() {
        widgets::sub(ui, t!("music.history_empty"));
    }
    track_list(ui, core, &songs, Rows::Cover, here, acts);
}

fn mine(ui: &mut Ui, core: &mut Core, id: u64, here: &Here, acts: &mut Acts) {
    let Some(p) = core.music.with_library(|l| l.playlist(id).cloned()) else {
        acts.later(|c| c.music_ui.go(Screen::Home));
        return;
    };
    let renaming = matches!(core.music_ui.naming, Some((Some(r), _)) if r == id);
    let cover = p.tracks.first().and_then(|t| t.cover_url.clone());
    let side = if ui.available_width() < 560.0 {
        128.0
    } else {
        168.0
    };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
        match &cover {
            Some(url) => paint_cover(ui, core, Some(url), r, 10),
            None => paint_badge(ui, r, Icon::ListMusic),
        }
        ui.add_space(18.0);
        ui.vertical(|ui| {
            ui.add_space((side - 96.0).max(0.0));
            ui.label(
                egui::RichText::new(t!("music.my_playlist"))
                    .font(theme::small())
                    .color(MUTED()),
            );
            if renaming {
                ui.set_max_width(420.0);
                name_field(ui, core, acts);
            } else {
                widgets::ellipsis(ui, &p.name, theme::bold(title_size(ui, &p.name)), TEXT());
            }
            widgets::ellipsis(
                ui,
                &tf!("music.n_songs", n = p.tracks.len()),
                theme::small(),
                MUTED(),
            );
        });
    });
    ui.add_space(14.0);
    let deleting = core.music_ui.deleting == Some(id);
    let name = p.name.clone();
    play_row(ui, &p.tracks, here, acts, |ui, acts| {
        if widgets::icon_button(ui, Icon::Edit, 40.0, Ib::Bare, t!("music.rename")).clicked() {
            acts.later(move |c| {
                c.music_ui.naming = Some((Some(id), name));
                c.music_ui.focus_name = true;
            });
        }
        let label = if deleting {
            t!("music.delete_confirm")
        } else {
            t!("music.delete_playlist")
        };
        if widgets::icon_button(
            ui,
            Icon::Trash,
            40.0,
            if deleting { Ib::Off } else { Ib::Bare },
            label,
        )
        .clicked()
        {
            acts.later(move |c| {
                if c.music_ui.deleting == Some(id) {
                    c.music.edit_library(|l| l.delete_playlist(id));
                    c.music_ui.deleting = None;
                    c.music_ui.forget_mine(id);
                } else {
                    c.music_ui.deleting = Some(id);
                }
            });
        }
        if deleting {
            note(ui, t!("music.delete_confirm"), DANGER);
        }
    });
    if p.tracks.is_empty() {
        widgets::sub(ui, t!("music.playlist_empty"));
    }
    track_list(ui, core, &p.tracks, Rows::Mine(id), here, acts);
}

/// The top of an artist's, an album's or a playlist's page: the picture,
/// what it is, its name, (a link to its artist) and a line about it.
fn header(
    ui: &mut Ui,
    art: impl FnOnce(&Ui, Rect),
    kind: &str,
    title: &str,
    link: Option<(&str, Screen)>,
    sub: &str,
    acts: &mut Acts,
) {
    let side = if ui.available_width() < 560.0 {
        128.0
    } else {
        168.0
    };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
        art(ui, r);
        ui.add_space(18.0);
        ui.vertical(|ui| {
            ui.add_space((side - 100.0).max(0.0));
            ui.label(
                egui::RichText::new(kind)
                    .font(theme::small())
                    .color(MUTED()),
            );
            widgets::ellipsis(ui, title, theme::bold(title_size(ui, title)), TEXT());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if let Some((name, screen)) = link {
                    let at = ui.cursor().min;
                    let w = one_line(ui, name, theme::bold(14.0), 300.0).size().x;
                    if text_link(
                        ui,
                        Id::unique(("music-head-link", name)),
                        at,
                        name,
                        theme::bold(14.0),
                        TEXT(),
                        300.0,
                    ) {
                        acts.later(move |c| c.music_ui.go(screen));
                    }
                    ui.add_space(w);
                    if !sub.is_empty() {
                        ui.label(
                            egui::RichText::new(" · ")
                                .font(theme::small())
                                .color(MUTED()),
                        );
                    }
                }
                if !sub.is_empty() {
                    widgets::ellipsis(ui, sub, theme::small(), MUTED());
                }
            });
        });
    });
    ui.add_space(14.0);
}

/// The size of a page's name: big, smaller when it would not fit.
fn title_size(ui: &Ui, title: &str) -> f32 {
    let room = ui.available_width();
    for size in [32.0, 26.0, 22.0] {
        let w = ui
            .painter()
            .layout_no_wrap(title.to_owned(), theme::bold(size), TEXT())
            .size()
            .x;
        if w <= room {
            return size;
        }
    }
    20.0
}

/// A gradient square with an icon: the picture of the liked songs, the
/// history, a playlist with nothing in it yet.
fn paint_badge(ui: &Ui, r: Rect, icon: Icon) {
    widgets::paint_gradient(ui, r, CornerRadius::same(10), 1.0);
    let side = r.width() * 0.36;
    icon.image(side, ACCENT_INK())
        .paint_at(ui, Rect::from_center_size(r.center(), Vec2::splat(side)));
}

/// The big play, shuffle and "add to the queue" under a page's top, and
/// what else the page puts there.
fn play_row(
    ui: &mut Ui,
    songs: &[Found],
    here: &Here,
    acts: &mut Acts,
    extra: impl FnOnce(&mut Ui, &mut Acts),
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let any = !songs.is_empty();
        ui.add_enabled_ui(any, |ui| {
            if widgets::icon_button(ui, Icon::Play, 50.0, Ib::On, t!("music.play_all")).clicked() {
                play_list(acts, songs.to_vec(), here);
            }
            if widgets::icon_button(ui, Icon::Shuffle, 40.0, Ib::Bare, t!("music.shuffle_play"))
                .clicked()
            {
                let mut list = songs.to_vec();
                shuffle(&mut list);
                play_list(acts, list, here);
            }
            if widgets::icon_button(ui, Icon::Plus, 40.0, Ib::Bare, t!("music.add_all_to_queue"))
                .clicked()
            {
                let (list, name) = (songs.to_vec(), here.name.clone());
                acts.later(move |c| {
                    let n = list.len();
                    c.music.play_many(list, Place::End, name);
                    c.toast(tf!("music.queued_n", n = n));
                });
            }
        });
        extra(ui, acts);
    });
    ui.add_space(12.0);
}

/// Plays a list from its start, in place of what was coming (out of a
/// call; in one, it plays now and what others put in stays after it).
fn play_list(acts: &mut Acts, mut list: Vec<Found>, here: &Here) {
    list.truncate(60);
    if list.is_empty() {
        return;
    }
    let (name, in_call) = (here.name.clone(), here.in_call);
    acts.later(move |c| {
        if !in_call {
            c.music.clear_next();
        }
        c.music.play_many(list, Place::Now, name);
    });
}

/// Mixes a list (a small generator seeded by the clock: nothing secret).
fn shuffle(list: &mut [Found]) {
    let mut x = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9)
        | 1;
    for i in (1..list.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        list.swap(i, (x % (i as u64 + 1)) as usize);
    }
}

fn section(ui: &mut Ui, text: &str) {
    ui.add_space(14.0);
    ui.label(
        egui::RichText::new(text)
            .font(theme::bold(20.0))
            .color(TEXT()),
    );
    ui.add_space(8.0);
}

/// A tab of the search's results. Returns whether it was clicked.
fn chip(ui: &mut Ui, text: &str, on: bool) -> bool {
    let g = one_line(ui, text, theme::body(), 300.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 28.0, 32.0), Sense::click());
    crate::smoke::target(|| format!("music-tab:{text}"), rect);
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let (bg, fg) = match (on, resp.hovered()) {
        (true, _) => (TEXT(), BG1()),
        (false, true) => (BG4(), TEXT()),
        (false, false) => (BG3(), TEXT()),
    };
    ui.painter().rect_filled(rect, CornerRadius::same(16), bg);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, fg);
    resp.clicked()
}

// ---------------------------------------------------------------- cards

/// The smallest and largest side of a card's picture, in points: the
/// cards grow to fill the row.
const CARD_MIN: f32 = 140.0;
const CARD_MAX: f32 = 190.0;
const GAP: f32 = 16.0;

/// Things as cards, as many to a row as fit, up to `rows` rows.
fn grid<T>(ui: &mut Ui, items: &[T], rows: usize, mut each: impl FnMut(&mut Ui, usize, &T, f32)) {
    let width = ui.available_width();
    let per_row = (((width + GAP) / (CARD_MIN + GAP)).floor() as usize).max(1);
    let side = ((width - GAP * (per_row - 1) as f32) / per_row as f32).min(CARD_MAX);
    for (r, row) in items.chunks(per_row).take(rows).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (j, item) in row.iter().enumerate() {
                each(ui, r * per_row + j, item, side);
            }
        });
        ui.add_space(GAP * 0.75);
    }
}

/// A card: its picture (round for an artist), its name and a line under
/// it. With `play`, a play button shows over the picture while the
/// pointer is on it. Returns the click, and whether it was on that button.
#[allow(clippy::too_many_arguments)]
fn card(
    ui: &mut Ui,
    core: &Core,
    cover: Option<&str>,
    round: bool,
    title: &str,
    sub: &str,
    side: f32,
    play: bool,
) -> (bool, bool) {
    let text_h = 44.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(side, side + text_h), Sense::click());
    crate::smoke::target(|| format!("music-card:{title}"), rect);
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let art = Rect::from_min_size(rect.min, Vec2::splat(side));
    let radius = if round {
        (side / 2.0).min(255.0) as u8
    } else {
        10
    };
    paint_cover(ui, core, cover, art, radius);
    let disc = Rect::from_center_size(art.right_bottom() - vec2(30.0, 30.0), Vec2::splat(44.0));
    if resp.hovered() {
        ui.painter().rect_filled(
            art,
            CornerRadius::same(radius),
            Color32::from_black_alpha(60),
        );
        if play {
            widgets::paint_gradient(ui, disc, CornerRadius::same(22), 1.0);
            Icon::Play.image(20.0, ACCENT_INK()).paint_at(
                ui,
                Rect::from_center_size(disc.center() + vec2(1.0, 0.0), Vec2::splat(20.0)),
            );
        }
    }
    let mut text = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(
                pos2(rect.min.x, art.max.y + 6.0),
                vec2(side, text_h - 6.0),
            ))
            .layout(Layout::top_down(if round {
                Align::Center
            } else {
                Align::Min
            })),
    );
    text.spacing_mut().item_spacing.y = 1.0;
    widgets::ellipsis(&mut text, title, theme::bold(14.0), TEXT());
    if !sub.is_empty() {
        widgets::ellipsis(&mut text, sub, theme::small(), MUTED());
    }
    let on_disc = play
        && resp
            .interact_pointer_pos()
            .is_some_and(|p| disc.contains(p));
    (resp.clicked(), on_disc)
}

fn song_cards(
    ui: &mut Ui,
    core: &Core,
    songs: &[Found],
    rows: usize,
    here: &Here,
    acts: &mut Acts,
) {
    grid(ui, songs, rows, |ui, i, song, side| {
        let (clicked, _) = card(
            ui,
            core,
            song.cover_url.as_deref(),
            false,
            &song.title,
            &song.artist,
            side,
            true,
        );
        if clicked {
            play_list(acts, songs[i..].to_vec(), here);
        }
    });
}

fn album_cards(ui: &mut Ui, core: &Core, albums: &[catalog::Album], rows: usize, acts: &mut Acts) {
    grid(ui, albums, rows, |ui, _, a, side| {
        let sub = match (a.year.is_empty(), a.artist.is_empty()) {
            (false, false) => format!("{} · {}", a.year, a.artist),
            (true, false) => a.artist.clone(),
            (false, true) => a.year.clone(),
            (true, true) => String::new(),
        };
        let (clicked, _) = card(
            ui,
            core,
            a.cover_url.as_deref(),
            false,
            &a.title,
            &sub,
            side,
            false,
        );
        if clicked {
            let id = a.id;
            acts.later(move |c| c.music_ui.go(Screen::Album(id)));
        }
    });
}

fn artist_cards(
    ui: &mut Ui,
    core: &Core,
    artists: &[catalog::Artist],
    rows: usize,
    here: &Here,
    acts: &mut Acts,
) {
    grid(ui, artists, rows, |ui, _, a, side| {
        let (clicked, on_play) = card(
            ui,
            core,
            a.picture_url.as_deref(),
            true,
            &a.name,
            t!("music.artist"),
            side,
            true,
        );
        if clicked && on_play {
            // The play over an artist starts their radio.
            let (id, name, by) = (a.id, a.name.clone(), here.name.clone());
            acts.later(move |c| c.music.start_radio(None, id, name, by));
        } else if clicked {
            let id = a.id;
            acts.later(move |c| c.music_ui.go(Screen::Artist(id)));
        }
    });
}

fn playlist_cards(
    ui: &mut Ui,
    core: &Core,
    lists: &[catalog::Playlist],
    rows: usize,
    acts: &mut Acts,
) {
    grid(ui, lists, rows, |ui, _, p, side| {
        let sub = if p.by.is_empty() {
            tf!("music.n_songs", n = p.tracks)
        } else {
            p.by.clone()
        };
        let (clicked, _) = card(
            ui,
            core,
            p.picture_url.as_deref(),
            false,
            &p.title,
            &sub,
            side,
            false,
        );
        if clicked {
            let id = p.id;
            acts.later(move |c| c.music_ui.go(Screen::Playlist(id)));
        }
    });
}

// ---------------------------------------------------------------- song rows

/// How a list of songs shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rows {
    /// With each song's cover (and album).
    Cover,
    /// An album's: numbered, no covers.
    Numbered,
    /// A playlist made here (its menu can move and take songs out).
    Mine(u64),
}

fn track_list(ui: &mut Ui, core: &Core, songs: &[Found], rows: Rows, here: &Here, acts: &mut Acts) {
    let wide = ui.available_width() > 620.0;
    for i in 0..songs.len() {
        track_row(ui, core, songs, i, rows, wide, here, acts);
    }
}

#[allow(clippy::too_many_arguments)]
fn track_row(
    ui: &mut Ui,
    core: &Core,
    songs: &[Found],
    i: usize,
    rows: Rows,
    wide: bool,
    here: &Here,
    acts: &mut Acts,
) {
    let song = &songs[i];
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 54.0), Sense::click());
    crate::smoke::target(|| format!("music-song:{}", song.title), rect);
    let key = song.key();
    let id = Id::unique(("music-row", i, key.as_str()));
    let over = ui.rect_contains_pointer(rect);
    let is_now = here.playing.as_deref() == Some(key.as_str());
    let menu_open = core
        .music_ui
        .menu
        .as_ref()
        .is_some_and(|m| m.song.key() == key);
    if over || menu_open {
        ui.painter().rect_filled(rect, CornerRadius::same(8), BG3());
    }
    let cy = rect.center().y;
    let mut x = rect.left() + 8.0;
    // The number, or a play while the pointer is on the row.
    let idx = Rect::from_center_size(pos2(x + 14.0, cy), Vec2::splat(16.0));
    if over {
        let icon = if is_now && !here.paused {
            Icon::Pause
        } else {
            Icon::Play
        };
        icon.image(16.0, TEXT()).paint_at(ui, idx);
    } else if is_now {
        Icon::Volume.image(16.0, ACCENT()).paint_at(ui, idx);
    } else {
        ui.painter().text(
            idx.center(),
            egui::Align2::CENTER_CENTER,
            (i + 1).to_string(),
            theme::small(),
            MUTED(),
        );
    }
    x += 38.0;
    if rows != Rows::Numbered {
        let art = Rect::from_min_size(pos2(x, cy - 20.0), Vec2::splat(40.0));
        paint_cover(ui, core, song.cover_url.as_deref(), art, 4);
        x += 52.0;
    }
    let right_w = 34.0 + 34.0 + 60.0;
    let album_w = if wide && rows != Rows::Numbered && !song.album.is_empty() {
        ((rect.right() - right_w - x) * 0.36).min(260.0)
    } else {
        0.0
    };
    let text_w = (rect.right() - right_w - album_w - x - 12.0).max(40.0);
    let title_color = if is_now { ACCENT() } else { TEXT() };
    let g = one_line(ui, &song.title, theme::bold(14.0), text_w);
    ui.painter().galley(pos2(x, cy - 18.0), g, title_color);
    if !song.artist.is_empty()
        && text_link(
            ui,
            id.with("artist"),
            pos2(x, cy + 2.0),
            &song.artist,
            theme::small(),
            MUTED(),
            text_w,
        )
    {
        let screen = if song.artist_id > 0 {
            Screen::Artist(song.artist_id)
        } else {
            Screen::Search(song.artist.clone())
        };
        acts.later(move |c| c.music_ui.go(screen));
    }
    if album_w > 0.0 {
        let at = pos2(rect.right() - right_w - album_w, cy - 8.0);
        if song.album_id > 0 {
            if text_link(
                ui,
                id.with("album"),
                at,
                &song.album,
                theme::small(),
                MUTED(),
                album_w - 12.0,
            ) {
                let album = song.album_id;
                acts.later(move |c| c.music_ui.go(Screen::Album(album)));
            }
        } else {
            let g = one_line(ui, &song.album, theme::small(), album_w - 12.0);
            ui.painter().galley(at, g, MUTED());
        }
    }
    let liked = core.music.is_liked(song);
    let heart = Rect::from_center_size(pos2(rect.right() - 112.0, cy), Vec2::splat(30.0));
    if (liked || over)
        && icon_at(
            ui,
            id.with("heart"),
            heart,
            if liked { Icon::HeartOn } else { Icon::Heart },
            if liked { ACCENT() } else { MUTED() },
            if liked {
                t!("music.unlike")
            } else {
                t!("music.like")
            },
        )
    {
        let s = song.clone();
        acts.later(move |c| c.music.toggle_like(&s));
    }
    if song.duration > 0 {
        ui.painter().text(
            pos2(rect.right() - 52.0, cy),
            egui::Align2::RIGHT_CENTER,
            format_time(song.duration),
            theme::small(),
            MUTED(),
        );
    }
    let more = Rect::from_center_size(pos2(rect.right() - 22.0, cy), Vec2::splat(30.0));
    let mine = match rows {
        Rows::Mine(pid) => Some((pid, i)),
        _ => None,
    };
    if (over || menu_open)
        && icon_at(
            ui,
            id.with("more"),
            more,
            Icon::More,
            MUTED(),
            t!("music.more"),
        )
    {
        open_menu(
            acts,
            song.clone(),
            more.left_bottom() - vec2(190.0, 0.0),
            mine,
        );
    }
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.secondary_clicked()
        && let Some(p) = resp.interact_pointer_pos()
    {
        open_menu(acts, song.clone(), p, mine);
    } else if resp.clicked() {
        if is_now {
            let paused = here.paused;
            acts.later(move |c| {
                if paused {
                    c.music.resume();
                } else {
                    c.music.pause();
                }
            });
        } else {
            play_list(acts, songs[i..].to_vec(), here);
        }
    }
}

fn open_menu(acts: &mut Acts, song: Found, at: Pos2, mine: Option<(u64, usize)>) {
    acts.later(move |c| {
        c.music_ui.menu = Some(Menu {
            song,
            at,
            mine,
            adding: false,
        });
    });
}

/// An icon that can be clicked, drawn in `rect` (inside a row).
fn icon_at(ui: &Ui, id: Id, rect: Rect, icon: Icon, color: Color32, tip: &str) -> bool {
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip);
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), BG4());
    }
    let c = if resp.hovered() && color == MUTED() {
        TEXT()
    } else {
        color
    };
    icon.image(18.0, c)
        .paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(18.0)));
    resp.clicked()
}

/// A name that can be clicked (an artist, an album), underlined while the
/// pointer is on it.
fn text_link(
    ui: &Ui,
    id: Id,
    at: Pos2,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> bool {
    let g = one_line(ui, text, font, max_w);
    let r = Rect::from_min_size(at, g.size());
    let resp = ui
        .interact(r, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let c = if resp.hovered() { TEXT() } else { color };
    ui.painter().galley(at, g, c);
    if resp.hovered() {
        ui.painter()
            .hline(r.x_range(), r.bottom() - 1.0, Stroke::new(1.0, TEXT()));
    }
    resp.clicked()
}

/// `text` on one line, cut with "…" past `max_w`; painted in the color
/// given when it is drawn.
fn one_line(ui: &Ui, text: &str, font: FontId, max_w: f32) -> Arc<Galley> {
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.to_owned(), font, Color32::PLACEHOLDER);
    job.wrap = egui::text::TextWrapping {
        max_width: max_w.max(10.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.painter().layout_job(job)
}

// ---------------------------------------------------------------- the song menu

/// A song's menu (its ⋯, or a right click on it), over the window.
fn song_menu(ctx: &egui::Context, core: &mut Core, window: Rect, acts: &mut Acts) {
    let Some(menu) = core.music_ui.menu.clone() else {
        return;
    };
    let name = my_name(core);
    let liked = core.music.is_liked(&menu.song);
    let lists: Vec<(u64, String)> = core
        .music
        .with_library(|l| l.playlists.iter().map(|p| (p.id, p.name.clone())).collect());
    let rows = if menu.adding { lists.len() + 3 } else { 12 };
    let h = rows as f32 * 34.0 + 60.0;
    let at = pos2(
        menu.at.x.clamp(window.left() + 8.0, window.right() - 236.0),
        menu.at.y.min(window.bottom() - h).max(window.top() + 8.0),
    );
    let close = |acts: &mut Acts| acts.later(|c| c.music_ui.menu = None);
    let song = menu.song.clone();
    let area = egui::Area::new(Id::unique("music-song-menu"))
        .order(Order::Tooltip)
        .fixed_pos(at)
        .show(ctx, |ui| {
            Frame::new()
                .fill(BG1())
                .corner_radius(CornerRadius::same(10))
                .stroke(Stroke::new(1.0, BG0()))
                .inner_margin(Margin::same(6))
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(130),
                })
                .show(ui, |ui| {
                    ui.set_width(210.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    widgets::ellipsis(ui, &song.title, theme::bold(13.0), TEXT());
                    widgets::ellipsis(ui, &song.artist, theme::tiny(), MUTED());
                    ui.add_space(6.0);
                    if menu.adding {
                        if super::modals::menu_item(ui, t!("music.menu_back"), false) {
                            acts.later(|c| {
                                if let Some(m) = &mut c.music_ui.menu {
                                    m.adding = false;
                                }
                            });
                        }
                        if super::modals::menu_item(ui, t!("music.new_playlist"), false) {
                            let s = song.clone();
                            acts.later(move |c| {
                                new_playlist(c);
                                if let Screen::Mine(id) = *c.music_ui.current() {
                                    c.music.edit_library(|l| {
                                        l.add_to_playlist(id, std::slice::from_ref(&s))
                                    });
                                }
                            });
                            close(acts);
                        }
                        for (id, list) in &lists {
                            if super::modals::menu_item(ui, list, false) {
                                let (s, id, list) = (song.clone(), *id, list.clone());
                                acts.later(move |c| {
                                    let n = c.music.edit_library(|l| l.add_to_playlist(id, &[s]));
                                    c.toast(if n > 0 {
                                        tf!("music.added_to", name = list)
                                    } else {
                                        tf!("music.already_in", name = list)
                                    });
                                });
                                close(acts);
                            }
                        }
                        return;
                    }
                    for (label, place) in [
                        (t!("music.play_now"), Place::Now),
                        (t!("music.play_next"), Place::Next),
                        (t!("music.add_to_queue"), Place::End),
                    ] {
                        if super::modals::menu_item(ui, label, false) {
                            let (s, n) = (song.clone(), name.clone());
                            acts.later(move |c| {
                                c.music.play_many(vec![s], place, n);
                                if place != Place::Now {
                                    c.toast(t!("music.queued"));
                                }
                            });
                            close(acts);
                        }
                    }
                    menu_line(ui);
                    if super::modals::menu_item(
                        ui,
                        if liked {
                            t!("music.unlike")
                        } else {
                            t!("music.like")
                        },
                        false,
                    ) {
                        let s = song.clone();
                        acts.later(move |c| c.music.toggle_like(&s));
                        close(acts);
                    }
                    if super::modals::menu_item(ui, t!("music.add_to_playlist"), false) {
                        acts.later(|c| {
                            if let Some(m) = &mut c.music_ui.menu {
                                m.adding = true;
                            }
                        });
                    }
                    menu_line(ui);
                    if song.artist_id > 0
                        && super::modals::menu_item(ui, t!("music.go_artist"), false)
                    {
                        let id = song.artist_id;
                        acts.later(move |c| c.music_ui.go(Screen::Artist(id)));
                    }
                    if song.album_id > 0
                        && super::modals::menu_item(ui, t!("music.go_album"), false)
                    {
                        let id = song.album_id;
                        acts.later(move |c| c.music_ui.go(Screen::Album(id)));
                    }
                    if super::modals::menu_item(ui, t!("music.start_radio"), false) {
                        let (s, n) = (song.clone(), name.clone());
                        acts.later(move |c| {
                            let (id, artist) = (s.artist_id, s.artist.clone());
                            c.music.start_radio(Some(s), id, artist, n);
                        });
                        close(acts);
                    }
                    if let Some((pid, index)) = menu.mine {
                        menu_line(ui);
                        if index > 0 && super::modals::menu_item(ui, t!("music.move_up"), false) {
                            acts.later(move |c| {
                                c.music
                                    .edit_library(|l| l.move_in_playlist(pid, index, true))
                            });
                            close(acts);
                        }
                        if super::modals::menu_item(ui, t!("music.move_down"), false) {
                            acts.later(move |c| {
                                c.music
                                    .edit_library(|l| l.move_in_playlist(pid, index, false))
                            });
                            close(acts);
                        }
                        if super::modals::menu_item(ui, t!("music.remove_from_playlist"), true) {
                            acts.later(move |c| {
                                c.music.edit_library(|l| l.remove_from_playlist(pid, index))
                            });
                            close(acts);
                        }
                    }
                });
        });
    // A press out of it closes it.
    let r = area.response.rect;
    if ctx.input(|i| {
        i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|p| !r.contains(p))
    }) {
        close(acts);
    }
}

fn menu_line(ui: &mut Ui) {
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::ZERO, BG0());
    ui.add_space(4.0);
}

// ---------------------------------------------------------------- the right side

/// The room a scroll bar takes (theme.rs: 8 px, not floating, and its
/// margin), kept whether it shows or not.
const SCROLL_ROOM: f32 = 14.0;

/// What plays now, big, with its time bar and buttons; the like and the
/// radio; the volume(s); and what comes next.
fn side(ui: &mut Ui, core: &Core, view: &View, here: &Here, width: f32, acts: &mut Acts) {
    ui.set_width(width);
    ui.label(
        egui::RichText::new(t!("music.now_playing"))
            .font(theme::small())
            .color(ACCENT()),
    );
    if !here.in_call {
        widgets::sub(ui, t!("music.solo"));
    }
    ui.add_space(8.0);
    let width = width - 4.0;
    let art = ui.allocate_exact_size(Vec2::splat(width), Sense::hover()).0;
    let now = view.items.front();
    match now {
        Some(item) => paint_cover(ui, core, item.cover.as_deref(), art, 12),
        None => {
            ui.painter().rect_filled(art, CornerRadius::same(12), BG2());
            Icon::Music
                .image(48.0, FAINT())
                .paint_at(ui, Rect::from_center_size(art.center(), Vec2::splat(48.0)));
        }
    }
    ui.add_space(10.0);
    match now {
        Some(item) => {
            let song = Music::found_of(item);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(width - 44.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    widgets::ellipsis(ui, &item.title, theme::bold(17.0), TEXT());
                    let sub = subtitle_for(item, here.in_call);
                    if song.artist_id > 0 {
                        let at = ui.cursor().min;
                        if text_link(
                            ui,
                            Id::unique("music-now-artist"),
                            at,
                            &sub,
                            theme::small(),
                            MUTED(),
                            width - 44.0,
                        ) {
                            let id = song.artist_id;
                            acts.later(move |c| c.music_ui.go(Screen::Artist(id)));
                        }
                        ui.add_space(16.0);
                    } else if !sub.is_empty() {
                        widgets::ellipsis(ui, &sub, theme::small(), MUTED());
                    }
                });
                let liked = core.music.is_liked(&song);
                let (icon, tip) = if liked {
                    (Icon::HeartOn, t!("music.unlike"))
                } else {
                    (Icon::Heart, t!("music.like"))
                };
                if widgets::icon_button(ui, icon, 34.0, Ib::Bare, tip).clicked() {
                    acts.later(move |c| c.music.toggle_like(&song));
                }
            });
            ui.add_space(8.0);
            seek_bar(ui, view, item, width, acts);
        }
        None => widgets::sub(ui, t!("music.nothing_playing")),
    }
    ui.add_space(4.0);
    controls(ui, core, view, width, acts);
    ui.add_space(10.0);
    if now.is_some() {
        let on = *core.music_ui.current() == Screen::Lyrics;
        let label = if on {
            t!("music.lyrics_close")
        } else {
            t!("music.lyrics")
        };
        ui.horizontal(|ui| {
            if chip(ui, label, on) {
                acts.later(move |c| {
                    if on {
                        c.music_ui.back();
                    } else {
                        c.music_ui.go(Screen::Lyrics);
                    }
                });
            }
        });
        ui.add_space(6.0);
    }
    radio_row(ui, core, width, acts);
    volumes(ui, core, view, here.in_call, width, acts);
    coming_up(ui, core, view, acts);
}

/// Shuffle, previous, play/pause, next, repeat.
fn controls(ui: &mut Ui, core: &Core, view: &View, width: f32, acts: &mut Acts) {
    let any = !view.items.is_empty();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let total = 36.0 + 40.0 + 54.0 + 40.0 + 36.0 + 4.0 * 8.0;
        ui.add_space(((width - total) / 2.0).max(0.0));
        let on = core.music.shuffle();
        if widgets::icon_button(
            ui,
            Icon::Shuffle,
            36.0,
            if on { Ib::On } else { Ib::Bare },
            if on {
                t!("music.shuffle_on")
            } else {
                t!("music.shuffle_off")
            },
        )
        .clicked()
        {
            acts.later(move |c| c.music.set_shuffle(!on));
        }
        ui.add_enabled_ui(any, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if widgets::icon_button(ui, Icon::Prev, 40.0, Ib::Bare, t!("music.previous")).clicked()
            {
                acts.later(|c| c.music.previous());
            }
            play_pause(ui, view, 54.0, Ib::On, acts);
            if widgets::icon_button(ui, Icon::Next, 40.0, Ib::Bare, t!("music.skip")).clicked() {
                acts.later(|c| c.music.next());
            }
        });
        let (icon, style, tip) = match core.music.repeat() {
            Repeat::Off => (Icon::Repeat, Ib::Bare, t!("music.repeat_off")),
            Repeat::All => (Icon::Repeat, Ib::On, t!("music.repeat_all")),
            Repeat::One => (Icon::RepeatOne, Ib::On, t!("music.repeat_one")),
        };
        if widgets::icon_button(ui, icon, 36.0, style, tip).clicked() {
            acts.later(|c| c.music.cycle_repeat());
        }
    });
}

/// The time bar: where the song is; a click or a drag moves it there.
fn seek_bar(ui: &mut Ui, view: &View, item: &Item, width: f32, acts: &mut Acts) {
    let dur = item.duration.unwrap_or(0) as f32;
    let sense = if dur > 0.0 {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 16.0), sense);
    crate::smoke::target(|| "music-seek".to_owned(), rect);
    let track = Rect::from_center_size(rect.center(), vec2(width, 4.0));
    let pointer = resp
        .interact_pointer_pos()
        .or_else(|| ui.ctx().input(|i| i.pointer.latest_pos()))
        .map(|p| ((p.x - track.left()) / track.width()).clamp(0.0, 1.0));
    let mut frac = if dur > 0.0 {
        (view.elapsed / dur).clamp(0.0, 1.0)
    } else {
        0.0
    };
    if resp.dragged()
        && let Some(f) = pointer
    {
        frac = f;
    }
    let lit = resp.hovered() || resp.dragged();
    ui.painter()
        .rect_filled(track, CornerRadius::same(2), BG3());
    let fill = Rect::from_min_size(track.min, vec2(track.width() * frac, track.height()));
    ui.painter().rect_filled(
        fill,
        CornerRadius::same(2),
        if lit { ACCENT() } else { TEXT() },
    );
    if lit && dur > 0.0 {
        ui.painter()
            .circle_filled(pos2(fill.right(), track.center().y), 6.0, Color32::WHITE);
    }
    if dur > 0.0
        && (resp.drag_stopped() || resp.clicked())
        && let Some(f) = pointer
    {
        let at = (f * dur) as f64;
        acts.later(move |c| c.music.seek(at));
    }
    let elapsed = if dur > 0.0 {
        format_time((frac * dur) as u32)
    } else {
        format_time(view.elapsed as u32)
    };
    let total = item
        .duration
        .map(format_time)
        .unwrap_or_else(|| t!("music.live").to_owned());
    let (row, _) = ui.allocate_exact_size(vec2(width, 16.0), Sense::hover());
    ui.painter().text(
        row.left_center(),
        egui::Align2::LEFT_CENTER,
        elapsed,
        theme::tiny(),
        MUTED(),
    );
    ui.painter().text(
        row.right_center(),
        egui::Align2::RIGHT_CENTER,
        total,
        theme::tiny(),
        MUTED(),
    );
}

/// The radio's switch: songs like the last one when the queue runs out.
fn radio_row(ui: &mut Ui, core: &Core, width: f32, acts: &mut Acts) {
    let on = core.music.autoplay();
    let (row, resp) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
    let resp = resp
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(if on {
            t!("music.radio_on")
        } else {
            t!("music.radio_off")
        });
    Icon::Radio
        .image(18.0, if on { ACCENT() } else { MUTED() })
        .paint_at(
            ui,
            Rect::from_center_size(pos2(row.left() + 9.0, row.center().y), Vec2::splat(18.0)),
        );
    ui.painter().text(
        pos2(row.left() + 28.0, row.center().y - 8.0),
        egui::Align2::LEFT_CENTER,
        t!("music.radio"),
        theme::bold(14.0),
        TEXT(),
    );
    ui.painter().text(
        pos2(row.left() + 28.0, row.center().y + 9.0),
        egui::Align2::LEFT_CENTER,
        t!("music.radio_hint"),
        theme::tiny(),
        MUTED(),
    );
    let knob_box =
        Rect::from_center_size(pos2(row.right() - 22.0, row.center().y), vec2(44.0, 26.0));
    let fill = if on {
        ACCENT()
    } else if resp.hovered() {
        BG4().lerp_to_gamma(Color32::WHITE, 0.1)
    } else {
        BG4()
    };
    ui.painter()
        .rect_filled(knob_box, CornerRadius::same(13), fill);
    let knob = if on {
        knob_box.right() - 13.0
    } else {
        knob_box.left() + 13.0
    };
    ui.painter()
        .circle_filled(pos2(knob, knob_box.center().y), 9.5, Color32::WHITE);
    if resp.clicked() {
        acts.later(move |c| c.music.set_autoplay(!on));
    }
}

fn play_pause(ui: &mut Ui, view: &View, side: f32, style: Ib, acts: &mut Acts) {
    let (icon, label): (Icon, &str) = match view.state {
        State::Playing => (Icon::Pause, t!("music.pause")),
        State::Paused => (Icon::Play, t!("music.play")),
    };
    if widgets::icon_button(ui, icon, side, style, label).clicked() {
        let paused = view.state == State::Playing;
        acts.later(move |c| {
            if paused {
                c.music.pause();
            } else {
                c.music.resume();
            }
        });
    }
}

/// In a call, the music's two volumes: for everyone (the DJ sends it that
/// loud) and only for me (this PC plays it that loud). Out of one, only
/// this PC's.
fn volumes(ui: &mut Ui, core: &Core, view: &View, in_call: bool, width: f32, acts: &mut Acts) {
    ui.add_space(6.0);
    if in_call
        && let Some((v, _)) =
            super::modals::slider(ui, width, t!("music.volume_all"), view.volume, 1.0, false)
    {
        acts.later(move |c| c.music.set_volume(v));
    }
    let label = if in_call {
        t!("music.volume_me")
    } else {
        t!("music.volume")
    };
    if let Some((v, done)) =
        super::modals::slider(ui, width, label, core.music_volume(), 2.0, false)
    {
        acts.later(move |c| c.set_music_volume(v, done));
    }
    if in_call {
        widgets::sub(ui, t!("music.volume_help"));
    }
}

fn coming_up(ui: &mut Ui, core: &Core, view: &View, acts: &mut Acts) {
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(tf!(
                "music.queue_count",
                n = view.items.len().saturating_sub(1)
            ))
            .font(theme::bold(14.0))
            .color(TEXT()),
        );
        if view.items.len() > 2 {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Button::ghost(t!("music.clear_queue"))
                    .small()
                    .show(ui)
                    .clicked()
                {
                    acts.later(|c| c.music.clear_next());
                }
            });
        }
    });
    ui.add_space(4.0);
    if view.items.len() <= 1 {
        widgets::sub(ui, t!("music.queue_empty"));
        return;
    }
    // A row is dragged to move it; a click plays it now.
    let dragging = core.music_ui.dragging.clone();
    let mut rows: Vec<(String, Rect)> = Vec::new();
    let mut released = false;
    for item in view.items.iter().skip(1) {
        let held = dragging.as_deref() == Some(item.id.as_str());
        let resp = queue_row(ui, core, item, held, acts);
        if resp.drag_started() {
            let id = item.id.clone();
            acts.later(move |c| c.music_ui.dragging = Some(id));
        }
        if held && resp.drag_stopped() {
            released = true;
        }
        if resp.clicked() {
            let id = item.id.clone();
            acts.later(move |c| c.music.jump_to(&id));
        }
        rows.push((item.id.clone(), resp.rect));
    }
    let Some(id) = dragging else { return };
    if !rows.iter().any(|(r, _)| *r == id) {
        acts.later(|c| c.music_ui.dragging = None);
        return;
    }
    let y = ui
        .ctx()
        .input(|i| i.pointer.latest_pos())
        .map_or(0.0, |p| p.y);
    let others: Vec<Rect> = rows
        .iter()
        .filter(|(r, _)| *r != id)
        .map(|(_, r)| *r)
        .collect();
    let to = others.iter().filter(|r| r.center().y < y).count();
    let line_y = others.get(to).map_or_else(
        || rows.last().map_or(0.0, |(_, r)| r.bottom() + 2.0),
        |r| r.top() - 2.0,
    );
    let x = rows[0].1.x_range();
    ui.painter().hline(x, line_y, Stroke::new(2.0, ACCENT()));
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    if released || ui.ctx().input(|i| i.pointer.any_released()) {
        acts.later(move |c| {
            c.music.move_in_queue_to(&id, to);
            c.music_ui.dragging = None;
        });
    }
}

/// Side of the small covers (queue, side panel).
const THUMB: f32 = 40.0;

/// A song of what comes next: its cover and names, and its ✕. Returns the
/// row's response (it is dragged and clicked).
fn queue_row(ui: &mut Ui, core: &Core, item: &Item, held: bool, acts: &mut Acts) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        vec2(ui.available_width(), THUMB + 8.0),
        Sense::click_and_drag(),
    );
    crate::smoke::target(|| format!("music-queue:{}", item.title), rect);
    let resp = resp
        .on_hover_cursor(CursorIcon::Grab)
        .on_hover_text(t!("music.queue_row_hint"));
    if held || resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(8),
            if held { BG4() } else { BG3() },
        );
    }
    let art = Rect::from_min_size(rect.min + vec2(2.0, 4.0), Vec2::splat(THUMB));
    paint_cover(ui, core, item.cover.as_deref(), art, 6);
    let w = rect.right() - art.right() - 48.0;
    let g = one_line(ui, &item.title, theme::body(), w);
    ui.painter()
        .galley(pos2(art.right() + 8.0, rect.top() + 6.0), g, TEXT());
    let sub = item
        .uploader
        .clone()
        .unwrap_or_else(|| item.service.clone());
    let g = one_line(ui, &sub, theme::tiny(), w);
    ui.painter()
        .galley(pos2(art.right() + 8.0, rect.top() + 27.0), g, MUTED());
    let x = Rect::from_center_size(
        pos2(rect.right() - 18.0, rect.center().y),
        Vec2::splat(28.0),
    );
    if (resp.hovered() || ui.rect_contains_pointer(x))
        && icon_at(
            ui,
            Id::unique(("music-queue-x", item.id.as_str())),
            x,
            Icon::X,
            MUTED(),
            t!("music.remove_from_queue"),
        )
    {
        let id = item.id.clone();
        acts.later(move |c| c.music.skip(&id));
    }
    ui.add_space(2.0);
    resp
}

// ---------------------------------------------------------------- the mini player

/// The mini player in the side panel: the song with its cover, previous,
/// pause and next (the cover and the names open the music window). With
/// nothing playing, the way into the music window.
pub fn mini_player(ui: &mut Ui, core: &mut Core, acts: &mut Acts) {
    let view = core.music.view();
    let Some(item) = view.items.front() else {
        let resp = ui
            .horizontal(|ui| {
                let resp = ui
                    .vertical(|ui| {
                        ui.set_width(ui.available_width() - 40.0);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        widgets::ellipsis(ui, t!("music.short_title"), theme::bold(13.0), TEXT());
                        widgets::ellipsis(
                            ui,
                            t!("music.nothing_playing_short"),
                            theme::tiny(),
                            MUTED(),
                        );
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let button = ui
                    .with_layout(Layout::right_to_left(Align::Center), |ui| {
                        widgets::icon_button(
                            ui,
                            Icon::Search,
                            30.0,
                            Ib::Bare,
                            t!("music.open_window"),
                        )
                    })
                    .inner;
                resp.clicked() || button.clicked()
            })
            .inner;
        if resp {
            acts.later(Core::open_music);
        }
        return;
    };
    if view.state == State::Playing {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(500));
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (rect, cover) = ui.allocate_exact_size(Vec2::splat(THUMB), Sense::click());
        paint_cover(ui, core, item.cover.as_deref(), rect, 6);
        let texts = ui
            .vertical(|ui| {
                ui.set_width((ui.available_width() - 3.0 * 28.0 - 4.0).max(30.0));
                ui.spacing_mut().item_spacing.y = 0.0;
                widgets::ellipsis(ui, &item.title, theme::bold(13.0), TEXT());
                let sub = item
                    .uploader
                    .clone()
                    .unwrap_or_else(|| item.service.clone());
                widgets::ellipsis(ui, &sub, theme::tiny(), MUTED());
            })
            .response
            .interact(Sense::click());
        let tip = t!("music.open_window");
        let open_cover = cover
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tip)
            .clicked();
        let open_texts = texts
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tip)
            .clicked();
        if open_cover || open_texts {
            acts.later(Core::open_music);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if widgets::icon_button(ui, Icon::Next, 28.0, Ib::Bare, t!("music.skip")).clicked() {
                acts.later(|c| c.music.next());
            }
            play_pause(ui, &view, 28.0, Ib::Bare, acts);
            if widgets::icon_button(ui, Icon::Prev, 28.0, Ib::Bare, t!("music.previous")).clicked()
            {
                acts.later(|c| c.music.previous());
            }
        });
    });
    ui.add_space(6.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(2), BG0());
    if let Some(dur) = item.duration.filter(|d| *d > 0) {
        let frac = (view.elapsed / dur as f32).clamp(0.0, 1.0);
        let fill = Rect::from_min_size(rect.min, vec2(rect.width() * frac, rect.height()));
        ui.painter()
            .rect_filled(fill, CornerRadius::same(2), ACCENT());
    }
}

// ---------------------------------------------------------------- helpers

fn my_name(core: &Core) -> String {
    core.me
        .as_ref()
        .map(|m| m.name().to_owned())
        .unwrap_or_default()
}

/// A cover in `rect`: the picture once it is here (fetched the first time it
/// is asked for), a plain square until then.
fn paint_cover(ui: &Ui, core: &Core, url: Option<&str>, rect: Rect, radius: u8) {
    let tex = url.and_then(|url| {
        let img = core.music.cover(url)?;
        Some(cover_texture(ui, url, &img))
    });
    match tex {
        Some(tex) => {
            egui::Image::new((tex.id(), rect.size()))
                .uv(square_uv(
                    tex.size(),
                    url.is_some_and(|u| u.contains("i.ytimg.com")),
                ))
                .corner_radius(CornerRadius::same(radius))
                .paint_at(ui, rect);
        }
        None => {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(radius), BG3());
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(radius),
                Stroke::new(1.0, BG0()),
                egui::StrokeKind::Inside,
            );
        }
    }
}

/// The middle square of a picture (a YouTube one: of its 16:9 part, the
/// 4:3 picture having bars above and below).
fn square_uv(size: [usize; 2], youtube: bool) -> Rect {
    let (w, h) = (size[0].max(1) as f32, size[1].max(1) as f32);
    let content_h = if youtube && (w / h - 4.0 / 3.0).abs() < 0.05 {
        w * 9.0 / 16.0
    } else {
        h
    };
    let side = w.min(content_h);
    let (u, v) = ((w - side) / 2.0 / w, (h - side) / 2.0 / h);
    Rect::from_min_max(pos2(u, v), pos2(1.0 - u, 1.0 - v))
}

/// The cover as a texture, made once and kept in egui's memory by its URL.
fn cover_texture(ui: &Ui, url: &str, img: &egui::ColorImage) -> egui::TextureHandle {
    let id = Id::unique(("music-cover", url));
    if let Some(tex) = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return tex;
    }
    let tex = ui.ctx().load_texture(
        format!("music-cover-{url}"),
        img.clone(),
        egui::TextureOptions::LINEAR,
    );
    ui.ctx().data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

fn subtitle_for(item: &Item, in_call: bool) -> String {
    let service = &item.service;
    let by =
        (in_call && !item.by_name.is_empty()).then(|| tf!("music.added_by", name = item.by_name));
    match (item.uploader.as_deref(), by) {
        (Some(up), Some(by)) => format!("{up} · {by}"),
        (Some(up), None) => up.to_owned(),
        (None, Some(by)) => format!("{service} · {by}"),
        (None, None) => service.clone(),
    }
}

fn format_time(secs: u32) -> String {
    let m = secs / 60;
    let s = secs % 60;
    format!("{m}:{s:02}")
}

/// An album's length: "48 min", "1 h 12 min".
fn long_time(secs: u32) -> String {
    let min = (secs + 30) / 60;
    if min >= 60 {
        format!("{} h {} min", min / 60, min % 60)
    } else {
        format!("{min} min")
    }
}

/// 1234567 → "1,2 mi"; 45200 → "45 mil".
fn big_number(n: u64) -> String {
    match n {
        0..=9_999 => n.to_string(),
        10_000..=999_999 => format!("{} mil", n / 1000),
        _ => format!("{:.1} mi", n as f64 / 1e6).replace('.', ","),
    }
}
