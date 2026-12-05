//! The music modal: what is playing now, what comes next, and a field that
//! takes a YouTube or SoundCloud link, or a song's name to look up (the
//! results come with their covers, from Deezer's catalog). Everyone in the
//! call sees the same queue; whoever added each song is the DJ for it.

use egui::{CornerRadius, Frame, Key, Margin, ScrollArea, Sense, Stroke, TextEdit, Ui};

use super::Acts;
use super::widgets::{self, Button};
use crate::core::Core;
use crate::icons::Icon;
use crate::music::{Item, Search, State, View, catalog, extractor};
use crate::theme::{self, *};
use crate::{t, tf};

/// The modal body.
pub fn modal(ui: &mut Ui, core: &mut Core, link: &mut String, focus: bool, acts: &mut Acts) {
    widgets::h3(ui, t!("music.title"));
    widgets::sub(ui, t!("music.subtitle"));

    // "Entre numa chamada" check (even outside a call the modal is useful
    // for showing the help text, but we gray out the input).
    let in_call = core.voice.channel_id().is_some();

    let view = core.music.view();
    let extracting = core.music.extracting();
    // Keep the elapsed clock ticking: without this egui would only redraw
    // when the mouse moved, and the time on screen would freeze.
    if !view.items.is_empty() && view.state == State::Playing {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(200));
    }
    now_playing(ui, &view, acts, core);
    if in_call {
        volumes(ui, core, &view, acts);
    }
    coming_up(ui, &view, acts, core);
    ui.add_space(10.0);
    link_row(ui, core, link, focus, in_call, extracting, acts);
}

/// The music's two volumes: for everyone in the call (the DJ sends it that
/// loud), and only for me (this PC plays it that loud).
fn volumes(ui: &mut Ui, core: &Core, view: &View, acts: &mut Acts) {
    ui.add_space(8.0);
    let width = ui.available_width();
    if let Some((v, _)) =
        super::modals::slider(ui, width, t!("music.volume_all"), view.volume, 1.0, false)
    {
        acts.later(move |c| c.music.set_volume(v));
    }
    if let Some((v, done)) = super::modals::slider(
        ui,
        width,
        t!("music.volume_me"),
        core.music_volume(),
        2.0,
        false,
    ) {
        acts.later(move |c| c.set_music_volume(v, done));
    }
    widgets::sub(ui, t!("music.volume_help"));
}

fn now_playing(ui: &mut Ui, view: &View, acts: &mut Acts, core: &Core) {
    let Some(item) = view.items.front() else {
        ui.add_space(10.0);
        widgets::sub(ui, t!("music.nothing_playing"));
        return;
    };
    ui.add_space(8.0);
    Frame::new()
        .fill(BG1())
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0, BG0()))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    // Room for the two buttons at the right: a long title
                    // ends in "…" instead of running under them.
                    ui.set_width(ui.available_width() - 80.0);
                    ui.label(
                        egui::RichText::new(t!("music.now_playing"))
                            .font(theme::small())
                            .color(ACCENT()),
                    );
                    widgets::ellipsis(ui, &item.title, theme::bold(15.0), TEXT());
                    let subtitle = subtitle_for(item);
                    if !subtitle.is_empty() {
                        ui.label(
                            egui::RichText::new(subtitle)
                                .font(theme::tiny())
                                .color(MUTED()),
                        );
                    }
                    let elapsed = format_time(view.elapsed as u32);
                    let total = item
                        .duration
                        .map(format_time)
                        .unwrap_or_else(|| t!("music.live").to_owned());
                    ui.label(
                        egui::RichText::new(format!("{elapsed} / {total}"))
                            .font(theme::tiny())
                            .color(MUTED()),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let id = item.id.clone();
                    if widgets::icon_button(
                        ui,
                        Icon::Right,
                        34.0,
                        widgets::Ib::Bare,
                        t!("music.skip"),
                    )
                    .clicked()
                    {
                        acts.later(move |c| c.music.skip(&id));
                    }
                    let (icon, label): (Icon, &str) = match view.state {
                        State::Playing => (Icon::Pause, t!("music.pause")),
                        State::Paused => (Icon::Play, t!("music.play")),
                    };
                    if widgets::icon_button(ui, icon, 34.0, widgets::Ib::Bare, label).clicked() {
                        let paused = view.state == State::Playing;
                        acts.later(move |c| {
                            if paused {
                                c.music.pause();
                            } else {
                                c.music.resume();
                            }
                        });
                    }
                });
            });
            // Progress bar.
            if let Some(dur) = item.duration {
                let frac = (view.elapsed / dur as f32).clamp(0.0, 1.0);
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), 4.0), Sense::hover());
                ui.painter().rect_filled(rect, CornerRadius::same(2), BG0());
                let fill = egui::Rect::from_min_size(
                    rect.min,
                    egui::vec2(rect.width() * frac, rect.height()),
                );
                ui.painter()
                    .rect_filled(fill, CornerRadius::same(2), ACCENT());
            }
        });
    let _ = core;
}

fn coming_up(ui: &mut Ui, view: &View, acts: &mut Acts, _core: &Core) {
    if view.items.len() <= 1 {
        return;
    }
    ui.add_space(10.0);
    ui.label(
        egui::RichText::new(tf!("music.queue_count", n = view.items.len() - 1))
            .font(theme::bold(13.0))
            .color(TEXT()),
    );
    ui.add_space(4.0);
    ScrollArea::vertical()
        .max_height(220.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for item in view.items.iter().skip(1) {
                queue_row(ui, item, acts);
            }
        });
}

fn queue_row(ui: &mut Ui, item: &Item, acts: &mut Acts) {
    Frame::new()
        .fill(BG1())
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.set_width(ui.available_width() - 44.0);
                    widgets::ellipsis(ui, &item.title, theme::body(), TEXT());
                    let sub = subtitle_for(item);
                    if !sub.is_empty() {
                        widgets::ellipsis(ui, &sub, theme::tiny(), MUTED());
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let id = item.id.clone();
                    if widgets::icon_button(
                        ui,
                        Icon::Trash,
                        28.0,
                        widgets::Ib::Bare,
                        t!("music.remove_from_queue"),
                    )
                    .clicked()
                    {
                        acts.later(move |c| c.music.skip(&id));
                    }
                });
            });
        });
    ui.add_space(4.0);
}

fn link_row(
    ui: &mut Ui,
    core: &Core,
    link: &mut String,
    focus: bool,
    in_call: bool,
    extracting: usize,
    acts: &mut Acts,
) {
    ui.horizontal(|ui| {
        let hint = if in_call {
            t!("music.link_or_search_hint")
        } else {
            t!("music.join_to_play")
        };
        let edit = TextEdit::singleline(link)
            .hint_text(hint)
            .desired_width(ui.available_width() - 130.0)
            .margin(Margin::symmetric(10, 8))
            .background_color(BG1())
            .font(theme::body());
        let resp = ui.add_enabled(in_call, edit);
        if focus {
            resp.request_focus();
        }
        // Another link can go in while one is being read: they enter the
        // queue in the order pasted.
        let submit = in_call
            && !link.trim().is_empty()
            && (ui.input(|i| i.key_pressed(Key::Enter))
                || resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
        // A link goes in the queue; anything else is a song to look up.
        let is_link = extractor::classify(link.trim()).is_some();
        let label = if is_link || link.trim().is_empty() {
            t!("music.add")
        } else {
            t!("music.search")
        };
        if Button::primary(label)
            .enabled(in_call && !link.trim().is_empty())
            .show(ui)
            .clicked()
            || submit
        {
            if is_link {
                let name = my_name(core);
                let url = std::mem::take(link).trim().to_owned();
                acts.later(move |c| c.music.add_url(url, name));
            } else {
                let query = link.trim().to_owned();
                acts.later(move |c| c.music.search(query));
            }
        }
    });
    if in_call {
        results(ui, core, &core.music.search_view(), acts);
    }
    ui.add_space(2.0);
    match extracting {
        0 => {}
        1 => widgets::sub(ui, t!("music.searching")),
        n => widgets::sub(ui, &tf!("music.searching_many", n = n)),
    }
    widgets::sub(ui, t!("music.link_help"));
    ui.horizontal(|ui| {
        if Button::ghost(t!("common.close")).show(ui).clicked() {
            acts.later(Core::close_modal);
        }
    });
}

fn my_name(core: &Core) -> String {
    core.me
        .as_ref()
        .map(|m| m.name().to_owned())
        .unwrap_or_default()
}

/// What the search by name found: one row per song, with its cover, and a
/// button that puts it in the queue.
fn results(ui: &mut Ui, core: &Core, search: &Search, acts: &mut Acts) {
    if search.busy {
        ui.add_space(4.0);
        widgets::sub(ui, &tf!("music.search_busy", q = search.query));
        return;
    }
    if let Some(e) = &search.error {
        ui.add_space(4.0);
        widgets::sub(ui, e);
    }
    if search.found.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(tf!("music.search_results", q = search.query))
                .font(theme::bold(13.0))
                .color(TEXT()),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if Button::ghost(t!("music.search_clear")).small().show(ui).clicked() {
                acts.later(|c| c.music.search(String::new()));
            }
        });
    });
    ui.add_space(4.0);
    ScrollArea::vertical()
        .id_salt("music-search")
        .max_height(240.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for found in &search.found {
                found_row(ui, core, found, acts);
            }
        });
}

/// Side of a cover in the results, in points.
const COVER: f32 = 40.0;

fn found_row(ui: &mut Ui, core: &Core, found: &catalog::Found, acts: &mut Acts) {
    Frame::new()
        .fill(BG1())
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(COVER, COVER), Sense::hover());
                match cover_texture(ui, found) {
                    Some(tex) => {
                        egui::Image::new((tex.id(), rect.size()))
                            .corner_radius(CornerRadius::same(4))
                            .paint_at(ui, rect);
                    }
                    None => {
                        ui.painter().rect_filled(rect, CornerRadius::same(4), BG0());
                    }
                }
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.set_width(ui.available_width() - 44.0);
                    widgets::ellipsis(ui, &found.title, theme::body(), TEXT());
                    let mut sub = found.artist.clone();
                    if !found.album.is_empty() && found.album != found.title {
                        sub.push_str(" · ");
                        sub.push_str(&found.album);
                    }
                    if found.duration > 0 {
                        sub.push_str(" · ");
                        sub.push_str(&format_time(found.duration));
                    }
                    widgets::ellipsis(ui, &sub, theme::tiny(), MUTED());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::icon_button(ui, Icon::Plus, 28.0, widgets::Ib::Bare, t!("music.add_to_queue"))
                        .clicked()
                    {
                        let name = my_name(core);
                        let song = found.clone();
                        acts.later(move |c| c.music.add_found(song, name));
                    }
                });
            });
        });
    ui.add_space(4.0);
}

/// The cover as a texture, made once and kept in egui's memory by its URL.
fn cover_texture(ui: &Ui, found: &catalog::Found) -> Option<egui::TextureHandle> {
    let (url, img) = (found.cover_url.as_ref()?, found.cover.as_ref()?);
    let id = egui::Id::unique(("music-cover", url));
    if let Some(tex) = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let tex = ui
        .ctx()
        .load_texture(format!("music-cover-{url}"), (**img).clone(), egui::TextureOptions::LINEAR);
    ui.ctx().data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

fn subtitle_for(item: &Item) -> String {
    let service = &item.service;
    match (item.uploader.as_deref(), !item.by_name.is_empty()) {
        (Some(up), true) => format!(
            "{service} · {up} · {}",
            tf!("music.added_by", name = item.by_name)
        ),
        (Some(up), false) => format!("{service} · {up}"),
        (None, true) => format!("{service} · {}", tf!("music.added_by", name = item.by_name)),
        (None, false) => service.clone(),
    }
}

fn format_time(secs: u32) -> String {
    let m = secs / 60;
    let s = secs % 60;
    format!("{m}:{s:02}")
}
