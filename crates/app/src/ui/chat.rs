//! A conversation: the header, the messages, who is typing and the composer.

use chrono::{Datelike, Local, TimeZone};
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Key, KeyboardShortcut, Layout,
    Margin, Modifiers, Panel, Rect, Response, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2, pos2,
    vec2,
};

use super::Acts;
use super::widgets::{self, Button, Ib};
use crate::core::{Action, Core, Editing, Modal, Pick, Pop, PopKind, Saved};
use crate::giphy::{self, Frames, Lookup};
use crate::icons::{self, Icon};
use crate::images::{Fit, Images};
use crate::markdown::{self, Click};
use crate::model::*;
use crate::theme::{self, *};
use crate::{t, tf};

fn local(ms: i64) -> Option<chrono::DateTime<Local>> {
    Local.timestamp_millis_opt(ms).single()
}

/// The month's name in the current language (`month.1`…`month.12`).
fn month_name(month: u32) -> &'static str {
    crate::lang::lookup(&format!("month.{month}")).unwrap_or("")
}

/// "Hoje às 14:05"/"Today at 14:05", or the date and time in the order the
/// language writes them ("16/10/2026 14:05").
pub fn fmt_time(ms: i64) -> String {
    let Some(d) = local(ms) else {
        return String::new();
    };
    if d.date_naive() == Local::now().date_naive() {
        tf!("chat.today_at", time = d.format("%H:%M"))
    } else {
        let fmt = match crate::lang::current() {
            crate::lang::Lang::En => "%m/%d/%Y %H:%M",
            crate::lang::Lang::Pt => "%d/%m/%Y %H:%M",
        };
        d.format(fmt).to_string()
    }
}

/// "17 de outubro de 2026"/"October 17, 2026", for the line between days.
fn fmt_day(ms: i64) -> String {
    let Some(d) = local(ms) else {
        return String::new();
    };
    tf!(
        "chat.day",
        day = d.day(),
        month = month_name(d.month()),
        year = d.year()
    )
}

fn hm(ms: i64) -> String {
    local(ms)
        .map(|d| d.format("%H:%M").to_string())
        .unwrap_or_default()
}

/// What the clock in a conversation's header says of its messages' time.
pub fn ttl_text(ttl: i64) -> String {
    match ttl {
        0 => t!("chat.ttl_off").to_owned(),
        ttl => tf!("chat.ttl_on", time = crate::ttl::text(ttl)),
    }
}

/// What became of a message's encryption, when it is anything but opened
/// and signed (e2e/): still opening, without a key here, refused (changed,
/// moved or not signed by its author), from before the encryption, when
/// nobody vouches for who wrote it, or past its time (only a report still
/// shows one).
fn seal_line(ui: &mut Ui, m: &Message) {
    if m.pending {
        return;
    }
    let (text, color) = match &m.seal {
        Seal::Open => return,
        Seal::Locked => (t!("chat.seal_opening").to_owned(), MUTED()),
        Seal::Missing => (t!("chat.seal_missing").to_owned(), MUTED()),
        Seal::Refused(why) => (tf!("chat.seal_refused", why = why), DANGER),
        Seal::Plain => (t!("chat.seal_plain").to_owned(), FAINT()),
        Seal::Gone => (t!("chat.seal_gone").to_owned(), MUTED()),
    };
    ui.label(egui::RichText::new(text).size(11.0).color(color));
}

/// Opens a picture, a video or a sound to see or hear it: a message's file
/// (encrypted on the server) comes down decrypted and opens in its program
/// (only what it says it is: Core::open_attachment); anything else opens in
/// the browser.
pub fn open_attachment(acts: &mut Acts, api: &crate::net::Api, a: &Attachment) {
    if crate::e2e::key_for(&a.url).is_some() {
        let a = a.clone();
        acts.later(move |c| c.open_attachment(a));
    } else {
        open_external(api.absolute(&a.url));
    }
}

/// "Baixar": a message's file is saved where the person chooses, and
/// nothing runs (Core::save_attachment); one from before the encryption
/// goes to the browser, which downloads it its own way.
pub fn save_attachment(acts: &mut Acts, api: &crate::net::Api, a: &Attachment) {
    if crate::e2e::key_for(&a.url).is_some() {
        let a = a.clone();
        acts.later(move |c| c.save_attachment(a));
    } else {
        open_external(api.absolute(&a.url));
    }
}

/// The download button of a message's file, `side` points: "Baixar",
/// how far it is while it comes down, and once saved, its folder.
pub(super) fn download_button(
    ui: &mut Ui,
    core: &Core,
    a: &Attachment,
    side: f32,
    acts: &mut Acts,
) {
    match core.saves.get(&a.url) {
        Some(Saved::Going(p)) => {
            let tip = tf!(
                "chat.saving_short",
                pct = (p.fraction() * 100.0).floor() as u32
            );
            widgets::icon_button(ui, Icon::Save, side, Ib::On, &tip);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
        Some(Saved::Done(_)) => {
            let tip = t!("direct.show_in_folder");
            if widgets::icon_button(ui, Icon::Folder, side, Ib::Bare, tip).clicked() {
                let url = a.url.clone();
                acts.later(move |c| c.open_saved(&url, true));
            }
        }
        None => {
            let tip = t!("direct.download");
            if widgets::icon_button(ui, Icon::Save, side, Ib::Bare, tip).clicked() {
                save_attachment(acts, &core.api, a);
            }
        }
    }
}

/// "Copiar imagem" over a picture, `side` points: lit while it goes to the
/// clipboard.
fn copy_button(ui: &mut Ui, core: &Core, a: &Attachment, side: f32, acts: &mut Acts) {
    let style = if core.copying.contains(&a.url) {
        Ib::On
    } else {
        Ib::Bare
    };
    let resp = widgets::icon_button(ui, Icon::Copy, side, style, t!("chat.copy_image"));
    crate::smoke::target(|| format!("copiar-imagem:{}", a.name), resp.rect);
    if resp.clicked() {
        let a = a.clone();
        acts.later(move |c| c.copy_image(a));
    }
}

/// The menu of a picture in a conversation (a right click on it): copy it,
/// save it, open it. `index`: which of message `mid`'s files it is.
pub(super) fn image_menu(ui: &mut Ui, core: &Core, mid: i64, index: usize, acts: &mut Acts) {
    let found = core
        .find_msg(mid)
        .and_then(|m| m.attachments.get(index))
        .filter(|a| a.kind == Kind::Image)
        .cloned();
    let Some(a) = found else {
        // The message went (deleted, another conversation opened).
        acts.later(|c| c.pop = None);
        return;
    };
    let close = |acts: &mut Acts| acts.later(|c| c.pop = None);
    if super::modals::menu_item(ui, t!("chat.copy_image"), false) {
        let a = a.clone();
        acts.later(move |c| c.copy_image(a));
        close(acts);
    }
    if super::modals::menu_item(ui, t!("direct.download"), false) {
        save_attachment(acts, &core.api, &a);
        close(acts);
    }
    if super::modals::menu_item(ui, t!("chat.open"), false) {
        open_attachment(acts, &core.api, &a);
        close(acts);
    }
}

/// Opens a web address or a file from the server in the browser, from a
/// thread of its own (the window goes on meanwhile).
pub fn open_external(url: String) {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        std::thread::spawn(move || {
            if let Err(e) = crate::winsys::shell_open(&url) {
                crate::logln!("link: o navegador não abriu: {e}");
            }
        });
    }
}

pub fn draw(ui: &mut Ui, core: &mut Core, acts: &mut Acts) {
    let (cid, dm, name, topic) = match (core.current_dm(), core.current_channel()) {
        (Some(d), _) => (d.id, Some(d.user.clone()), d.user.name().to_owned(), None),
        (None, Some((_, c))) => (
            c.id,
            None,
            c.label().to_owned(),
            c.topic.clone().filter(|t| !t.is_empty()),
        ),
        _ => return,
    };
    let show_members = core.show_members;
    // How long the messages last here: either person of a direct
    // conversation sets it, whoever manages channels in a server's.
    let ttl = core.ttl_of(cid);
    let may_ttl = core
        .current_channel()
        .is_none_or(|(s, _)| s.can(P_MANAGE_CHANNELS));
    let show_ttl = ttl > 0 || may_ttl;
    super::header(ui, "chat-head", |ui| {
        match &dm {
            Some(u) => {
                widgets::avatar(ui, core, u, 26.0, true, BG2());
                ui.label(
                    egui::RichText::new(&name)
                        .font(theme::bold(15.0))
                        .color(TEXT()),
                );
            }
            None => {
                ui.add(Icon::Hash.tinted(MUTED()));
                ui.label(
                    egui::RichText::new(&name)
                        .font(theme::bold(15.0))
                        .color(TEXT()),
                );
            }
        }
        // The buttons on the right: the members (a server's channel) or the
        // call (a direct conversation), and the clock.
        let right = 44.0 + if show_ttl { 40.0 } else { 0.0 };
        match &topic {
            Some(t) => {
                let x = ui.cursor().left();
                let r = ui.max_rect();
                ui.painter().vline(
                    x,
                    (r.center().y - 9.0)..=(r.center().y + 9.0),
                    Stroke::new(1.0, BG4()),
                );
                ui.add_space(10.0);
                ui.allocate_ui(vec2((ui.available_width() - right).max(10.0), 20.0), |ui| {
                    widgets::ellipsis(ui, t, theme::small(), MUTED());
                });
            }
            None => {
                ui.add_space((ui.available_width() - right).max(0.0));
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if dm.is_none() {
                let style = if show_members { Ib::Normal } else { Ib::Bare };
                if widgets::icon_button(ui, Icon::Users, 34.0, style, t!("chat.members_list"))
                    .clicked()
                {
                    acts.later(|c| c.show_members = !c.show_members);
                }
            }
            if show_ttl {
                let style = if ttl > 0 { Ib::On } else { Ib::Bare };
                let mut tip = ttl_text(ttl).to_owned();
                if may_ttl {
                    tip.push_str(t!("chat.ttl_change"));
                }
                let clock = widgets::icon_button(ui, Icon::Clock, 34.0, style, &tip);
                crate::smoke::target(|| "relogio".into(), clock.rect);
                if clock.clicked() && may_ttl {
                    acts.later(move |c| c.open_ttl(cid));
                }
            }
            // A call with the other person, unless one of us blocked the
            // other (ui/call.rs).
            if let Some(d) = core.current_dm()
                && !core.blocks.contains(&d.user.id)
            {
                super::call::header_button(ui, core, d, acts);
            }
        });
    });
    // The conversation's call, over its messages (ui/call.rs).
    super::call::area(ui, core, acts);

    // What may be done here.
    let blocked = dm.as_ref().is_some_and(|u| core.blocks.contains(&u.id));
    let (may_send, may_attach) = match core.current_channel() {
        Some((_, c)) => (c.can(P_SEND), c.can(P_ATTACH)),
        None => (!blocked, true),
    };
    let place = match &dm {
        Some(u) => tf!("chat.dm_placeholder", name = u.name()),
        None => tf!("chat.channel_placeholder", channel = name),
    };
    Panel::bottom("composer")
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().inner_margin(Margin {
            left: 16,
            right: 16,
            top: 0,
            bottom: 16,
        }))
        .show(ui, |ui| {
            if may_send {
                composer(ui, core, cid, &place, may_attach, acts);
            } else {
                locked(ui, blocked);
            }
        });
    // What the end-to-end encryption needs the person to know (security.rs).
    let needs_keys = core.e2e.state() == crate::e2e::State::NeedsDevice;
    let changed = dm
        .as_ref()
        .filter(|u| core.e2e.pin_view(u.id) == crate::e2e::PinView::Changed)
        .map(|u| (u.id, u.name().to_owned()));
    if needs_keys || changed.is_some() {
        Panel::bottom("e2e-aviso")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().inner_margin(Margin {
                left: 16,
                right: 16,
                top: 0,
                bottom: 8,
            }))
            .show(ui, |ui| e2e_banner(ui, needs_keys, changed, acts));
    }
    // The public record of keys does not add up (e2e/record.rs).
    if let Some(alert) = core.e2e.alert() {
        Panel::bottom("e2e-alerta")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().inner_margin(Margin {
                left: 16,
                right: 16,
                top: 0,
                bottom: 8,
            }))
            .show(ui, |ui| record_alert(ui, core, &alert, acts));
    }
    Panel::bottom("typing")
        .exact_size(20.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().inner_margin(Margin::symmetric(16, 2)))
        .show(ui, |ui| typing(ui, core, cid));
    egui::CentralPanel::default()
        .frame(Frame::new())
        .show(ui, |ui| {
            let mut editing = core.editing.take();
            messages(ui, core, cid, &name, dm.is_some(), &mut editing, acts);
            core.editing = editing;
        });
}

/// Something in the public record of keys that does not add up: the server
/// showing two people different records, hiding entries, publishing in my
/// name or handing out a key that is not in it.
fn record_alert(ui: &mut Ui, core: &Core, alert: &crate::e2e::Alert, acts: &mut Acts) {
    use crate::e2e::Alert;
    let name = |uid: i64| core.user(uid).name().to_owned();
    let (text, who) = match alert {
        Alert::Fork(uid) if *uid == core.me_id() => (t!("chat.rec_fork_me").to_owned(), None),
        Alert::Fork(uid) => (tf!("chat.rec_fork", name = name(*uid)), Some(*uid)),
        Alert::Hidden(uid) => (tf!("chat.rec_hidden", name = name(*uid)), Some(*uid)),
        Alert::Foreign => (t!("chat.rec_foreign").to_owned(), None),
        Alert::Rewritten => (t!("chat.rec_rewritten").to_owned(), None),
        Alert::Owner(sid) => (
            tf!(
                "chat.rec_owner",
                server = core
                    .server(*sid)
                    .map_or(t!("chat.a_server"), |s| s.name.as_str())
            ),
            None,
        ),
        Alert::Unlisted(uid) => (tf!("chat.rec_unlisted", name = name(*uid)), Some(*uid)),
    };
    Frame::new()
        .fill(BG3())
        .stroke(Stroke::new(1.0, DANGER))
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(format!("⚠ {text}")).color(DANGER));
                if let Some(uid) = who
                    && widgets::link(ui, t!("chat.security_code")).clicked()
                {
                    acts.later(move |c| super::security::open(c, uid));
                }
                if widgets::link(ui, t!("chat.got_it")).clicked() {
                    acts.later(|c| c.e2e.dismiss_alert());
                }
            });
        });
}

/// This PC has no keys yet, or someone's identity changed: a strip above
/// the composer, with the way to the dialog that sorts it out.
fn e2e_banner(ui: &mut Ui, needs_keys: bool, changed: Option<(i64, String)>, acts: &mut Acts) {
    Frame::new()
        .fill(BG3())
        .stroke(Stroke::new(1.0, WARN))
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                if needs_keys {
                    ui.label(egui::RichText::new(t!("chat.e2e_needs_keys")).color(WARN));
                    if widgets::link(ui, t!("chat.e2e_see_code")).clicked() {
                        acts.later(|c| c.open_modal(Modal::NewDevice));
                    }
                } else if let Some((uid, name)) = changed {
                    ui.label(egui::RichText::new(tf!("chat.e2e_changed", name = name)).color(WARN));
                    if widgets::link(ui, t!("chat.e2e_check")).clicked() {
                        acts.later(move |c| super::security::open(c, uid));
                    }
                }
            });
        });
}

fn locked(ui: &mut Ui, blocked: bool) {
    Frame::new()
        .fill(BG3())
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(if blocked {
                        t!("chat.blocked_you")
                    } else {
                        t!("chat.no_send_perm")
                    })
                    .color(MUTED()),
                );
            });
        });
}

fn typing(ui: &mut Ui, core: &Core, cid: i64) {
    let now = std::time::Instant::now();
    let who: Vec<String> = core
        .typing
        .get(&cid)
        .map(|m| {
            m.iter()
                .filter(|(_, until)| **until > now)
                .map(|(uid, _)| core.user(*uid).name().to_owned())
                .collect()
        })
        .unwrap_or_default();
    let text = match who.len() {
        0 => return,
        1 => tf!("chat.typing_one", name = who[0]),
        2 | 3 => tf!("chat.typing_some", names = who.join(", ")),
        _ => t!("chat.typing_many").to_owned(),
    };
    ui.label(egui::RichText::new(text).size(12.0).color(MUTED()));
}

// ---------------------------------------------------------------- the composer

pub fn composer_id(cid: i64) -> Id {
    Id::unique(("composer", cid))
}

fn composer(
    ui: &mut Ui,
    core: &mut Core,
    cid: i64,
    place: &str,
    may_attach: bool,
    acts: &mut Acts,
) {
    let focus = std::mem::take(&mut core.focus_composer);
    let reply = core.reply.as_ref().map(|r| {
        r.author
            .as_ref()
            .map_or(t!("chat.unknown").to_owned(), |a| a.name().to_owned())
    });
    let files: Vec<(String, usize)> = core
        .files
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.clone(), i))
        .collect();
    let sends: Vec<Upload> = core
        .sending
        .iter()
        .filter(|s| s.cid == cid)
        .map(|s| Upload {
            id: s.id,
            files: s.files,
            fraction: s.progress.fraction(),
            sent: s.progress.sent(),
            total: s.progress.total(),
            direct: s.direct,
        })
        .collect();
    let direct = core.direct_send;
    if !sends.is_empty() {
        // The bar moves on its own while the bytes go.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(200));
    }
    let mut send = false;
    let pasting = core.pasting;
    let id = composer_id(cid);
    // The "@" list, as it was on the last frame: while it shows, the
    // arrows, Enter, Tab and Esc are its own, taken before the box sees
    // them (Enter would send the message).
    let mut picker: Picker = ui.data(|d| d.get_temp(picker_id(cid))).unwrap_or_default();
    let keys = if picker.open && ui.memory(|m| m.has_focus(id)) {
        take_picker_keys(ui)
    } else {
        PickerKeys::default()
    };
    // A click on the list must not take the focus from the box first: the
    // list would close before the click lands.
    let list_layer = egui::LayerId::new(egui::Order::Foreground, mention_list_id(cid));
    let on_list = picker.open
        && ui
            .ctx()
            .pointer_interact_pos()
            .and_then(|p| ui.ctx().layer_id_at(p))
            == Some(list_layer);
    let surrender = ui.ctx().options(|o| o.input_options.surrender_focus_on);
    if on_list {
        ui.ctx().options_mut(|o| {
            o.input_options.surrender_focus_on = egui::SurrenderFocusOn::Never;
        });
    }
    // What the list shows this frame: where the "@" is, up to the cursor,
    // and who it may mean.
    let mut mention: Option<(usize, usize, Vec<User>)> = None;
    let composer_box = Frame::new()
        .fill(BG3())
        .corner_radius(CornerRadius::same(RADIUS))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(name) = &reply {
                Frame::new()
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(Icon::Reply.image(icons::SMALL, MUTED()));
                            ui.label(
                                egui::RichText::new(t!("chat.replying_to"))
                                    .size(12.0)
                                    .color(MUTED()),
                            );
                            ui.label(
                                egui::RichText::new(name)
                                    .font(theme::bold(12.0))
                                    .color(TEXT()),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if widgets::icon_button_sized(
                                    ui,
                                    Icon::X,
                                    20.0,
                                    14.0,
                                    Ib::Bare,
                                    t!("chat.cancel_reply"),
                                )
                                .clicked()
                                {
                                    acts.later(|c| c.reply = None);
                                }
                            });
                        });
                    });
                let y = ui.cursor().top();
                ui.painter()
                    .hline(ui.max_rect().x_range(), y, Stroke::new(1.0, BG2()));
            }
            for up in &sends {
                upload_row(ui, up, acts);
            }
            if pasting > 0 {
                Frame::new()
                    .inner_margin(Margin {
                        left: 12,
                        right: 12,
                        top: 8,
                        bottom: 0,
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(Icon::Clip.image(icons::SMALL, MUTED()));
                            ui.label(
                                egui::RichText::new(t!("chat.pasting"))
                                    .size(12.0)
                                    .color(MUTED()),
                            );
                        });
                    });
            }
            if !files.is_empty() {
                Frame::new()
                    .inner_margin(Margin {
                        left: 12,
                        right: 12,
                        top: 8,
                        bottom: 0,
                    })
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for (name, i) in &files {
                                chip(ui, name, *i, acts);
                            }
                        });
                    });
                // Where messages disappear, files go through the server,
                // encrypted, and go with the message: one sent directly
                // would be saved on the other PC.
                if core.ttl_of(cid) == 0 {
                    direct_toggle(ui, direct, acts);
                }
            }
            // A voice message of this conversation takes the line's place
            // (the text written stays for later).
            if let Some(memo) = core.memo.as_ref().filter(|m| m.cid == cid) {
                super::memo::bar(ui, core, memo, acts);
                return;
            }
            let stickers = core.giphy.enabled();
            let draft = core.drafts.entry(cid).or_default();
            let row = input_line(ui, draft, id, cid, place, may_attach, stickers, picker.open);
            let resp = &row.text;
            if focus {
                resp.request_focus();
            }
            // An "@" just before the cursor: who it may mean, as typed so
            // far (and not closed with Esc).
            let text = core.drafts.get(&cid).cloned().unwrap_or_default();
            let cursor = TextEdit::load_state(ui.ctx(), id)
                .and_then(|s| s.cursor.char_range())
                .map_or(text.chars().count(), |r| r.primary.index.0);
            let word = (resp.has_focus() || on_list)
                .then(|| mention_at(&text, cursor))
                .flatten();
            if keys.dismiss {
                picker.dismissed.clone_from(&word);
            }
            if picker.for_word != word {
                picker.selected = 0;
                picker.for_word.clone_from(&word);
            }
            if let Some((at, query)) = word.filter(|w| picker.dismissed.as_ref() != Some(w)) {
                let people = mention_people(core);
                let found: Vec<User> = mention_matches(&people, &query, core.me_id())
                    .into_iter()
                    .cloned()
                    .collect();
                if !found.is_empty() {
                    let n = found.len();
                    picker.selected = (picker.selected + keys.down + n - keys.up % n) % n;
                    mention = Some((at, cursor, found));
                }
            }
            if resp.changed() {
                acts.later(move |c| c.typed(cid));
            }
            // Ctrl+V of a picture or of files is decided before the frame
            // (`paste`): here only text arrives.
            if resp.has_focus() {
                send = ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
            }
            if row.attach.as_ref().is_some_and(Response::clicked) {
                acts.later(|c| c.pick_files(Pick::Attach));
            }
            if let Some(button) = row.sticker.as_ref().filter(|b| b.clicked()) {
                let anchor = button.rect;
                acts.later(move |c| c.open_stickers(anchor));
            }
            if row.emoji.clicked() {
                let anchor = row.emoji.rect;
                acts.later(move |c| c.open_emoji(PopKind::Emoji, anchor));
            }
            if let Some(mic) = &row.voice {
                // The noise suppression's network gets ready while the
                // pointer is on the button, so the message starts with it.
                if mic.hovered() && core.voice.noise() == crate::voice::Noise::Ia {
                    crate::voice::denoise::preload();
                }
                if mic.clicked() {
                    acts.later(Core::start_memo);
                }
            }
        });
    ui.ctx()
        .options_mut(|o| o.input_options.surrender_focus_on = surrender);
    // The list over the composer, and who was picked in it: by Enter or
    // Tab (then it is not drawn this frame), or by a click.
    let mut open = false;
    if let Some((at, cursor, found)) = mention {
        let mut chosen = keys.accept.then_some(picker.selected);
        if chosen.is_none() {
            let rect = composer_box.response.rect;
            let (clicked, hovered) =
                mention_list(ui.ctx(), core, cid, rect, &found, picker.selected);
            if let Some(i) = hovered {
                picker.selected = i;
            }
            chosen = clicked;
            open = clicked.is_none();
        }
        if let Some(u) = chosen.and_then(|i| found.get(i)) {
            insert_mention(ui.ctx(), core, cid, at, cursor, &u.username);
            picker.dismissed = None;
            picker.selected = 0;
        }
    }
    picker.open = open;
    ui.data_mut(|d| d.insert_temp(picker_id(cid), picker));
    if send {
        acts.later(Core::send_message);
    }
}

/// The composer's id while one is on screen to take what is pasted: a
/// conversation open (a text channel or a direct one) where I may write,
/// with no dialog over it.
fn composer_on_screen(core: &Core) -> Option<Id> {
    if core.phase != crate::core::Phase::Ready || core.modal.is_some() {
        return None;
    }
    let cid = core.view.channel()?;
    let may_send = match (core.current_dm(), core.current_channel()) {
        (Some(d), _) => !core.blocks.contains(&d.user.id),
        (None, Some((_, c))) => c.has_messages() && c.can(P_SEND),
        _ => false,
    };
    may_send.then(|| composer_id(cid))
}

/// What a Ctrl+V brings, decided before the frame (main.rs
/// `raw_input_hook`, clip.rs `Keys`): the event to put in its place.
///
/// In the composer, or with nothing focused while a conversation is open
/// (the composer takes the focus then, as in Discord), files copied in
/// Explorer attach to the next message; else a picture does, unless there
/// is text too that is more than a link (Excel and OneNote put a picture
/// beside the text they copy, Firefox the picture's address beside it).
/// Text goes into the field that has the focus, as always. `plain`
/// (Ctrl+Shift+V) takes the text alone; `again` (the keys held down)
/// attaches nothing again.
pub fn paste(
    ctx: &egui::Context,
    core: &mut Core,
    plain: bool,
    again: bool,
) -> Option<egui::Event> {
    let text = crate::clip::text();
    let focused = ctx.memory(|m| m.focused());
    let Some(id) = composer_on_screen(core).filter(|id| focused.is_none_or(|f| f == *id)) else {
        return text.map(egui::Event::Paste);
    };
    if focused.is_none() {
        ctx.memory_mut(|m| m.request_focus(id));
    }
    if plain || again {
        return text.map(egui::Event::Paste);
    }
    let files = crate::clip::files();
    let image = files.is_empty()
        && crate::clip::has_image()
        && text.as_deref().is_none_or(crate::clip::just_a_link);
    if files.is_empty() && !image {
        return text.map(egui::Event::Paste);
    }
    if !core.may_attach_here() {
        if text.is_none() {
            core.toast(t!("chat.no_attach_here"));
        }
        return text.map(egui::Event::Paste);
    }
    if image {
        core.paste_image();
    } else {
        core.add_files(files);
    }
    None
}

// ---------------------------------------------------------------- @mentions

/// At most this many people in the "@" list.
const MENTION_ROWS: usize = 8;
const MENTION_ROW_H: f32 = 40.0;

/// The "@" list between frames: who is picked in it (the arrows move it),
/// for which "@…" that was, the "@…" it was closed for with Esc (it stays
/// closed until that changes), and whether it showed on the last frame.
#[derive(Clone, Default)]
struct Picker {
    selected: usize,
    for_word: Option<(usize, String)>,
    dismissed: Option<(usize, String)>,
    open: bool,
}

fn picker_id(cid: i64) -> Id {
    Id::unique(("mention-picker", cid))
}

/// The "@" list of conversation `cid` as the last frame left it, for the
/// tests' report: whether it shows, who is picked, and whether the
/// composer has the focus.
pub fn mention_report(ctx: &egui::Context, cid: i64) -> serde_json::Value {
    let picker: Picker = ctx.data(|d| d.get_temp(picker_id(cid))).unwrap_or_default();
    serde_json::json!({
        "open": picker.open,
        "selected": picker.selected,
        "word": picker.for_word.map(|(_, w)| w),
        "focused": ctx.memory(|m| m.has_focus(composer_id(cid))),
    })
}

fn mention_list_id(cid: i64) -> Id {
    Id::unique(("mention-list", cid))
}

/// The keys the "@" list takes while it shows.
#[derive(Default)]
struct PickerKeys {
    down: usize,
    up: usize,
    /// Enter or Tab.
    accept: bool,
    dismiss: bool,
}

/// Takes the list's keys out of this frame's input (only those pressed
/// without Shift or the like: Shift+Enter still breaks the line).
fn take_picker_keys(ui: &Ui) -> PickerKeys {
    fn take(i: &mut egui::InputState, key: Key) -> usize {
        let mut n = 0;
        i.events.retain(|e| {
            let hit = matches!(
                e,
                egui::Event::Key { key: k, pressed: true, modifiers, .. }
                    if *k == key && modifiers.is_none()
            );
            n += usize::from(hit);
            !hit
        });
        n
    }
    ui.input_mut(|i| PickerKeys {
        down: take(i, Key::ArrowDown),
        up: take(i, Key::ArrowUp),
        accept: take(i, Key::Enter) + take(i, Key::Tab) > 0,
        dismiss: take(i, Key::Escape) > 0,
    })
}

/// The "@" typed just before `cursor` (at the start or after a space), and
/// what follows it up to the cursor, if that is what a name can have
/// (letters, digits, _ and .): where the "@" is, in characters, and that
/// text.
fn mention_at(text: &str, cursor: usize) -> Option<(usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let cursor = cursor.min(chars.len());
    let mut i = cursor;
    while i > 0 {
        let c = chars[i - 1];
        if c == '@' {
            let at = i - 1;
            if at > 0 && !chars[at - 1].is_whitespace() {
                return None;
            }
            return Some((at, chars[i..cursor].iter().collect()));
        }
        if !(c.is_alphanumeric() || c == '_' || c == '.') || cursor - i >= 32 {
            return None;
        }
        i -= 1;
    }
    None
}

/// Who "@" followed by `query` may mean among `people` (never me): those
/// whose user name or a word of whose name starts with it, then those in
/// whose names it is (case and accents aside); online first, then by name.
fn mention_matches<'a>(people: &'a [User], query: &str, me: i64) -> Vec<&'a User> {
    let q = crate::emoji::fold(query);
    let mut found: Vec<(u8, bool, String, &User)> = people
        .iter()
        // Shorter user names are not read as mentions (markdown.rs).
        .filter(|u| u.id != me && u.username.len() >= 3)
        .filter_map(|u| {
            let name = crate::emoji::fold(u.name());
            let starts = q.is_empty()
                || u.username.starts_with(&q)
                || name
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| w.starts_with(&q));
            let rank = if starts {
                0
            } else if u.username.contains(&q) || name.contains(&q) {
                1
            } else {
                return None;
            };
            let away = u.status.public() == Status::Offline;
            Some((rank, away, name, u))
        })
        .collect();
    found.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    found
        .into_iter()
        .take(MENTION_ROWS)
        .map(|(_, _, _, u)| u)
        .collect()
}

/// Who can be mentioned in the conversation on screen: the server's
/// members, or the other person of a direct one.
fn mention_people(core: &Core) -> Vec<User> {
    if let Some((s, _)) = core.current_channel() {
        return s.members.clone();
    }
    core.current_dm()
        .map(|d| vec![d.user.clone()])
        .unwrap_or_default()
}

/// Puts "@user " where the "@…" being typed is (from character `at` to
/// `cursor`), the cursor after it. The text keeps the user name, which is
/// what every copy of the app (the older ones too) looks for.
fn insert_mention(
    ctx: &egui::Context,
    core: &mut Core,
    cid: i64,
    at: usize,
    cursor: usize,
    username: &str,
) {
    let id = composer_id(cid);
    let draft = core.drafts.entry(cid).or_default();
    let byte = |n: usize| draft.char_indices().nth(n).map_or(draft.len(), |(b, _)| b);
    let (start, end) = (byte(at), byte(cursor.max(at)));
    let put = format!("@{username} ");
    draft.replace_range(start..end, &put);
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    let caret = egui::text::CCursor::new(egui::text::CharIndex(at + put.chars().count()));
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(caret)));
    state.store(ctx, id);
    core.focus_composer = true;
}

/// The people an "@" may mean, over the composer (`above`) and as wide as
/// it, `selected` lit. Gives whoever was clicked, and whoever the pointer
/// moved onto (which picks them, as the arrows do).
fn mention_list(
    ctx: &egui::Context,
    core: &Core,
    cid: i64,
    above: Rect,
    found: &[User],
    selected: usize,
) -> (Option<usize>, Option<usize>) {
    const HEAD: f32 = 28.0;
    let height = HEAD + found.len() as f32 * MENTION_ROW_H + 8.0;
    let (mut clicked, mut hovered) = (None, None);
    egui::Area::new(mention_list_id(cid))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(above.left(), above.top() - height - 8.0))
        .show(ctx, |ui| {
            Frame::new()
                .fill(BG1())
                .stroke(Stroke::new(1.0, BG4()))
                .corner_radius(CornerRadius::same(RADIUS))
                .inner_margin(Margin::same(4))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 6],
                    blur: 20,
                    spread: 0,
                    color: Color32::from_black_alpha(0x90),
                })
                .show(ui, |ui| {
                    ui.set_width(above.width() - 8.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let (head, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), HEAD), Sense::hover());
                    ui.painter().text(
                        pos2(head.left() + 8.0, head.center().y),
                        Align2::LEFT_CENTER,
                        "MEMBROS",
                        theme::bold(11.0),
                        FAINT(),
                    );
                    let moving = ui.input(|i| i.pointer.is_moving());
                    for (i, u) in found.iter().enumerate() {
                        let (rect, resp) = ui.allocate_exact_size(
                            vec2(ui.available_width(), MENTION_ROW_H),
                            Sense::click(),
                        );
                        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                        crate::smoke::target(|| format!("mencao:{}", u.username), rect);
                        let lit = i == selected;
                        if lit {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::same(RADIUS_SM), BG3());
                        }
                        let av = Rect::from_min_size(
                            pos2(rect.left() + 8.0, rect.center().y - 13.0),
                            Vec2::splat(26.0),
                        );
                        widgets::paint_avatar(
                            ui,
                            core,
                            u,
                            av,
                            true,
                            if lit { BG3() } else { BG1() },
                        );
                        let name = ui.painter().layout_no_wrap(
                            u.name().to_owned(),
                            theme::bold(14.0),
                            TEXT(),
                        );
                        let at = pos2(av.right() + 10.0, rect.center().y - name.size().y / 2.0);
                        let after = at.x + name.size().x + 8.0;
                        ui.painter().galley(at, name, TEXT());
                        ui.painter().text(
                            pos2(after, rect.center().y),
                            Align2::LEFT_CENTER,
                            format!("@{}", u.username),
                            theme::small(),
                            MUTED(),
                        );
                        if resp.hovered() && moving {
                            hovered = Some(i);
                        }
                        if resp.clicked() {
                            clicked = Some(i);
                        }
                    }
                });
        });
    (clicked, hovered)
}

/// The composer's line: what was laid out, for its callers (and the test
/// that checks the line up).
struct Line {
    attach: Option<Response>,
    text: Response,
    sticker: Option<Response>,
    emoji: Response,
    voice: Option<Response>,
}

/// The attach button, the message being written, the sticker button (when
/// GIPHY is on), the emoji button and the microphone (a voice message,
/// where files may go), as the stylesheet had them (`align-items:
/// flex-end`): the buttons at the bottom of the line, by the last line of
/// text. The text goes first, at its place, so its height is known before
/// the buttons go next to it; a plain row would put the buttons by the
/// scroll area's own minimum height (64 px), not the text's. `picking`:
/// the "@" list shows, and Tab and Esc are its own (the box keeps the
/// focus).
#[allow(clippy::too_many_arguments)]
fn input_line(
    ui: &mut Ui,
    draft: &mut String,
    id: Id,
    cid: i64,
    place: &str,
    may_attach: bool,
    stickers: bool,
    picking: bool,
) -> Line {
    const BUTTON: f32 = 34.0;
    const GAP: f32 = 4.0;
    const MAX_HEIGHT: f32 = 200.0;
    Frame::new()
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            let full = ui.available_rect_before_wrap();
            let left = if may_attach { BUTTON + GAP } else { 0.0 };
            // The sticker, emoji and microphone buttons sit side by side.
            let beside = 1 + usize::from(stickers) + usize::from(may_attach);
            let right = BUTTON * beside as f32;
            let width = (full.width() - left - GAP - right).max(40.0);
            let edit = TextEdit::multiline(draft)
                .id(id)
                .hint_text(egui::RichText::new(place).color(FAINT()))
                .desired_rows(1)
                .desired_width(width)
                .char_limit(crate::net::MAX_MESSAGE)
                .font(theme::body())
                .frame(Frame::new().inner_margin(Margin::symmetric(4, 8)))
                .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
            let filter = edit.get_event_filter();
            let edit = edit.event_filter(egui::EventFilter {
                tab: filter.tab || picking,
                escape: filter.escape || picking,
                ..filter
            });
            let slot = Rect::from_min_size(
                pos2(full.left() + left, full.top()),
                vec2(width, MAX_HEIGHT),
            );
            let mut column = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(slot)
                    .layout(Layout::top_down(Align::Min)),
            );
            let text = ScrollArea::vertical()
                .id_salt(("composer-scroll", cid))
                .max_height(MAX_HEIGHT)
                .max_width(width)
                .show(&mut column, |ui| ui.add(edit))
                .inner;
            let height = column.min_rect().height().max(BUTTON);
            let bottom = full.top() + height;
            let button = |ui: &mut Ui, x: f32, icon: Icon, tip: &str| {
                let rect = Rect::from_min_size(pos2(x, bottom - BUTTON), Vec2::splat(BUTTON));
                let mut at = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                widgets::icon_button(&mut at, icon, BUTTON, Ib::Bare, tip)
            };
            let attach =
                may_attach.then(|| button(ui, full.left(), Icon::Clip, t!("chat.attach_file")));
            let mut x = full.left() + left + width + GAP;
            let sticker = stickers.then(|| {
                let b = button(ui, x, Icon::Sticker, t!("chat.giphy_stickers"));
                x += BUTTON;
                b
            });
            let emoji = button(ui, x, Icon::Smile, t!("chat.emoji"));
            let voice = may_attach.then(|| {
                let b = button(ui, x + BUTTON, Icon::Mic, t!("memo.record"));
                crate::smoke::target(|| "gravar-voz".to_owned(), b.rect);
                b
            });
            ui.advance_cursor_after_rect(Rect::from_min_max(full.min, pos2(full.right(), bottom)));
            Line {
                attach,
                text,
                sticker,
                emoji,
                voice,
            }
        })
        .inner
}

/// A long message shows its start until it is opened: laying out a hundred
/// thousand characters on every frame would make the whole chat crawl.
const PREVIEW_CHARS: usize = 3000;
const PREVIEW_LINES: usize = 40;

/// The part of a message shown while it is closed, and whether there is
/// more. Cut at a line break or a space near the end when there is one.
fn preview(content: &str) -> (&str, bool) {
    let mut lines = 0;
    for (n, (i, c)) in content.char_indices().enumerate() {
        if c == '\n' {
            lines += 1;
            if lines >= PREVIEW_LINES {
                return (&content[..i], true);
            }
        }
        if n >= PREVIEW_CHARS {
            let head = &content[..i];
            let near = |j: &usize| *j > i * 3 / 4;
            let cut = head
                .rfind('\n')
                .filter(near)
                .or_else(|| head.rfind(' ').filter(near))
                .unwrap_or(i);
            return (&content[..cut], true);
        }
    }
    (content, false)
}

/// 100000 as "100.000".
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(d);
    }
    out
}

/// A message whose files are still going up, as the composer shows it.
struct Upload {
    id: u64,
    files: usize,
    fraction: f32,
    sent: u64,
    total: u64,
    /// Sent directly: being prepared (hashed), not uploaded.
    direct: bool,
}

/// "Enviar direto", under the files waiting to go: a switch that lights up
/// when on. They then go straight from this PC to whoever downloads them,
/// never to the server (direct/).
fn direct_toggle(ui: &mut Ui, on: bool, acts: &mut Acts) {
    let label = t!("chat.send_direct");
    Frame::new()
        .inner_margin(Margin {
            left: 12,
            right: 12,
            top: 6,
            bottom: 0,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let ink = if on { ACCENT() } else { MUTED() };
                let galley = ui
                    .painter()
                    .layout_no_wrap(label.to_owned(), theme::bold(12.0), ink);
                let size = vec2(8.0 + icons::SMALL + 6.0 + galley.size().x + 10.0, 24.0);
                let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                crate::smoke::target(|| "enviar-direto".to_owned(), rect);
                if ui.is_rect_visible(rect) {
                    let radius = CornerRadius::same(RADIUS_SM);
                    let (fill, edge) = if on {
                        (ACCENT_SOFT(), ACCENT())
                    } else {
                        (BG1(), BG4())
                    };
                    let p = ui.painter();
                    p.rect_filled(rect, radius, fill);
                    p.rect_stroke(
                        rect,
                        radius,
                        Stroke::new(1.0, edge),
                        egui::StrokeKind::Inside,
                    );
                    if resp.hovered() {
                        p.rect_filled(rect, radius, Color32::from_white_alpha(10));
                    }
                    if resp.has_focus() {
                        p.rect_stroke(
                            rect.expand(2.0),
                            radius,
                            Stroke::new(1.5, ACCENT()),
                            egui::StrokeKind::Outside,
                        );
                    }
                    let icon = Rect::from_min_size(
                        pos2(rect.left() + 8.0, rect.center().y - icons::SMALL / 2.0),
                        Vec2::splat(icons::SMALL),
                    );
                    Icon::Direct.image(icons::SMALL, ink).paint_at(ui, icon);
                    let text = pos2(icon.right() + 6.0, rect.center().y - galley.size().y / 2.0);
                    ui.painter().galley(text, galley, ink);
                }
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label)
                });
                let hint = if on {
                    t!("chat.send_direct_on")
                } else {
                    t!("chat.send_direct_off")
                };
                widgets::ellipsis(ui, hint, theme::tiny(), MUTED());
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    acts.later(|c| c.direct_send = !c.direct_send);
                }
            });
        });
}

/// How far a send's files are, and the X that stops it (the message comes
/// back to the composer).
fn upload_row(ui: &mut Ui, up: &Upload, acts: &mut Acts) {
    Frame::new()
        .inner_margin(Margin {
            left: 12,
            right: 8,
            top: 8,
            bottom: 2,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let icon = if up.direct { Icon::Direct } else { Icon::Clip };
                ui.add(icon.image(icons::SMALL, MUTED()));
                let what = match (up.direct, up.files) {
                    (false, 1) => t!("chat.sending_one").to_owned(),
                    (false, n) => tf!("chat.sending_many", n = n),
                    (true, 1) => t!("chat.preparing_one").to_owned(),
                    (true, n) => tf!("chat.preparing_many", n = n),
                };
                ui.label(egui::RichText::new(what).size(12.0).color(TEXT()));
                ui.label(
                    egui::RichText::new(tf!(
                        "chat.upload_progress",
                        sent = widgets::fmt_size(up.sent as i64),
                        total = widgets::fmt_size(up.total as i64),
                        pct = (up.fraction * 100.0).floor() as u32
                    ))
                    .size(12.0)
                    .color(MUTED()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let cancel = widgets::icon_button_sized(
                        ui,
                        Icon::X,
                        18.0,
                        12.0,
                        Ib::Bare,
                        t!("chat.cancel_send"),
                    );
                    if cancel.clicked() {
                        let id = up.id;
                        acts.later(move |c| c.cancel_send(id));
                    }
                });
            });
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(2), BG1());
            let mut done = rect;
            done.set_width(rect.width() * up.fraction);
            painter.rect_filled(done, CornerRadius::same(2), ACCENT());
        });
}

fn chip(ui: &mut Ui, name: &str, i: usize, acts: &mut Acts) {
    Frame::new()
        .fill(BG1())
        .corner_radius(CornerRadius::same(RADIUS_SM))
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add(Icon::File.image(icons::SMALL, MUTED()));
                ui.allocate_ui(vec2(160.0, 16.0), |ui| {
                    widgets::ellipsis(ui, name, theme::tiny(), TEXT());
                });
                let label = tf!("chat.remove_file", name = name);
                if widgets::icon_button_sized(ui, Icon::X, 18.0, 12.0, Ib::Bare, &label).clicked() {
                    acts.later(move |c| c.remove_file(i));
                }
            });
        });
}

/// Puts an emoji where the cursor is in the composer (the emoji picker).
pub fn insert_emoji(ctx: &egui::Context, core: &mut Core, emoji: &str) {
    let Some(cid) = core.view.channel() else {
        return;
    };
    let id = composer_id(cid);
    let draft = core.drafts.entry(cid).or_default();
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    let at = state
        .cursor
        .char_range()
        .map_or(draft.chars().count(), |r| {
            r.primary.index.0.min(draft.chars().count())
        });
    let byte = draft.char_indices().nth(at).map_or(draft.len(), |(b, _)| b);
    draft.insert_str(byte, emoji);
    let cursor = egui::text::CCursor::new(egui::text::CharIndex(at + emoji.chars().count()));
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
    state.store(ctx, id);
    core.focus_composer = true;
}

// ---------------------------------------------------------------- the messages

#[allow(clippy::too_many_arguments)]
fn messages(
    ui: &mut Ui,
    core: &Core,
    cid: i64,
    name: &str,
    dm: bool,
    editing: &mut Option<Editing>,
    acts: &mut Acts,
) {
    let empty = crate::core::MsgList::default();
    let st = core.msgs.get(&cid).unwrap_or(&empty);
    let first_id = st.list.first().map(|m| m.id);
    let key = Id::unique(("msgs", cid));
    // When older messages are put on top, the view stays on what it showed.
    let remembered: Option<(Option<i64>, f32, f32)> = ui.data(|d| d.get_temp(key));
    let mut area = ScrollArea::vertical()
        .id_salt(key)
        .auto_shrink([false, false])
        .stick_to_bottom(true);
    let restore: Option<f32> = ui.data(|d| d.get_temp(key.with("restore")));
    if let Some(offset) = restore {
        area = area.vertical_scroll_offset(offset);
        ui.data_mut(|d| d.remove::<f32>(key.with("restore")));
    }
    let stick = core.stick_bottom;
    let (s, perms) = match core.current_channel() {
        Some((s, c)) => (Some(s), c.perms),
        None => (None, 0),
    };
    let output = area.show(ui, |ui| {
        ui.add_space(12.0);
        if st.more {
            ui.vertical_centered(|ui| {
                if widgets::link(ui, t!("chat.load_older")).clicked() {
                    acts.later(Core::load_older);
                }
            });
            ui.add_space(8.0);
        } else if !st.loading {
            Frame::new()
                .inner_margin(Margin {
                    left: 16,
                    right: 16,
                    top: 24,
                    bottom: 12,
                })
                .show(ui, |ui| {
                    let title = if dm {
                        name.to_owned()
                    } else {
                        format!("#{name}")
                    };
                    ui.label(egui::RichText::new(title).font(theme::h1()).color(TEXT()));
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(if dm {
                            t!("chat.dm_start")
                        } else {
                            t!("chat.channel_start")
                        })
                        .color(MUTED()),
                    );
                });
        }
        let mut prev: Option<&Message> = None;
        let mut last_day = String::new();
        // Where messages turned to dust were, closing (dust.rs): before a
        // later day's line, after their own day's.
        let rooms = core.dust.rooms(cid);
        let mut rooms = rooms.iter().peekable();
        let mut list = st.list.iter().peekable();
        while let Some(m) = list.next() {
            let day = fmt_day(m.created);
            while let Some(r) = rooms.next_if(|r| r.id < m.id && r.day != day) {
                ui.add_space(r.height);
            }
            let above_line = ui.cursor().top();
            let new_day = day != last_day;
            if new_day {
                day_line(ui, &day);
                last_day = day;
                prev = None;
            }
            while let Some(r) = rooms.next_if(|r| r.id < m.id) {
                ui.add_space(r.height);
            }
            // Its time came: drawn as it is, once more, for its picture.
            let still = core.dust.waiting(m.id);
            let top = ui.cursor().top();
            let rect = message(ui, core, m, prev, s, perms, dm, editing, acts, still);
            if still {
                // The only one of its day takes the day's line with it.
                let alone = new_day && list.peek().is_none_or(|n| fmt_day(n.created) != last_day);
                let from = if alone { above_line } else { top };
                let shown = rect
                    .map(|r| if alone { r.with_min_y(above_line) } else { r })
                    .map(|r| r.intersect(ui.clip_rect()))
                    .filter(|r| r.is_positive());
                let room = ui.cursor().top() - from;
                core.dust.seen(ui.ctx(), m.id, shown, room, &last_day);
            }
            prev = Some(m);
        }
        for r in rooms {
            ui.add_space(r.height);
        }
        ui.add_space(8.0);
        core.dust.paint(ui, cid);
        if stick {
            ui.scroll_to_cursor(Some(Align::BOTTOM));
        }
    });
    if stick {
        acts.later(|c| c.stick_bottom = false);
    }
    let height = output.content_size.y;
    let offset = output.state.clamped_offset().y;
    if let Some((old_first, old_height, old_offset)) = remembered
        && old_first.is_some()
        && old_first != first_id
        && first_id.is_some()
        && height > old_height
        && !stick
    {
        // Older messages arrived above: keep what was on screen in place.
        let fixed = old_offset + (height - old_height);
        ui.data_mut(|d| d.insert_temp(key.with("restore"), fixed));
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(key, (first_id, height, offset)));
}

fn day_line(ui: &mut Ui, day: &str) {
    ui.add_space(14.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    let galley = ui
        .painter()
        .layout_no_wrap(day.to_owned(), theme::bold(12.0), FAINT());
    let mid = rect.center();
    let half = galley.size().x / 2.0 + 10.0;
    let line = Stroke::new(1.0, BG4());
    ui.painter()
        .hline((rect.left() + 16.0)..=(mid.x - half), mid.y, line);
    ui.painter()
        .hline((mid.x + half)..=(rect.right() - 16.0), mid.y, line);
    ui.painter()
        .galley(mid - galley.size() / 2.0, galley, FAINT());
    ui.add_space(6.0);
}

/// One message of the list, and where it shows (none for a blocked
/// author's). `still`: as it is, without what the pointer brings up (its
/// picture is about to be taken, dust.rs).
#[allow(clippy::too_many_arguments)]
fn message(
    ui: &mut Ui,
    core: &Core,
    m: &Message,
    prev: Option<&Message>,
    s: Option<&Server>,
    perms: i64,
    dm: bool,
    editing: &mut Option<Editing>,
    acts: &mut Acts,
    still: bool,
) -> Option<Rect> {
    let me = core.me_id();
    let author_id = m.author_id();
    if core.blocks.contains(&author_id) && !core.revealed.contains(&m.id) {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add_space(56.0);
            let r = widgets::link(ui, t!("chat.blocked_message"));
            if r.clicked() {
                let id = m.id;
                acts.later(move |c| {
                    c.revealed.insert(id);
                });
            }
        });
        return None;
    }
    let grouped = prev.is_some_and(|p| m.groups_with(p));
    let mine = author_id == me && me != 0;
    let can_delete = mine || (!dm && perms & P_MANAGE_MESSAGES != 0);
    let author = m
        .author
        .as_ref()
        .map(|a| core.users.get(&a.id).cloned().unwrap_or_else(|| a.clone()))
        .unwrap_or_else(|| User::unknown(0));
    let color = s
        .and_then(|s| s.member(author_id).and_then(|mm| s.role_color(mm)))
        .and_then(theme::parse_hex)
        .unwrap_or(TEXT());
    let highlight = core.mentions_me(&m.content);
    if !grouped {
        ui.add_space(12.0);
    }
    let top = ui.cursor().top();
    let full_x = ui.max_rect().x_range();
    // Background first, sized once the content is known.
    let bg_index = ui.painter().add(egui::Shape::Noop);
    let inner = ui.horizontal_top(|ui| {
        if m.pending {
            // Mine, not on the server yet.
            ui.multiply_opacity(0.55);
        }
        ui.spacing_mut().item_spacing.x = 0.0;
        // The gutter: the avatar, or the time on hover for a grouped line.
        let (gutter, _) = ui.allocate_exact_size(
            vec2(56.0, if grouped { 20.0 } else { 40.0 }),
            Sense::hover(),
        );
        if !grouped {
            let av = Rect::from_min_size(
                pos2(gutter.center().x - 19.0, gutter.top() + 2.0),
                Vec2::splat(38.0),
            );
            widgets::paint_avatar(ui, core, &author, av, false, BG2());
            if ui
                .interact(av, Id::unique(("av", m.id)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                acts.later(move |c| c.open_modal(Modal::Profile { uid: author_id }));
            }
        }
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - 16.0).max(40.0));
            ui.spacing_mut().item_spacing.y = 2.0;
            if let Some(r) = &m.reply {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add(Icon::Reply.image(icons::SMALL, MUTED()));
                    let who = r.author.as_ref().map_or(t!("chat.unknown"), |a| {
                        core.current_server().map_or(a.name(), |s| s.name_of(a))
                    });
                    ui.label(
                        egui::RichText::new(who)
                            .font(theme::bold(12.0))
                            .color(TEXT()),
                    );
                    // In a conversation whose messages disappear the quote
                    // says nothing itself: the message answered does, while
                    // it is here.
                    let bare = r.content.is_empty() && r.sticker.is_none() && r.voice.is_none();
                    let original = core
                        .msgs
                        .get(&m.channel_id)
                        .and_then(|st| st.list.iter().find(|o| bare && r.id != 0 && o.id == r.id));
                    let (content, sticker, voice) = match original {
                        Some(o) => (
                            o.content.clone(),
                            o.sticker.clone(),
                            o.voice().map(|v| v.ms),
                        ),
                        None => (r.content.clone(), r.sticker.clone(), r.voice),
                    };
                    let timed = m.body.as_ref().is_some_and(|b| b.x.is_some());
                    let quote = match (content.is_empty(), &sticker, voice) {
                        (false, ..) => content,
                        (true, Some(_), _) => t!("chat.a_sticker").to_owned(),
                        (true, None, Some(ms)) => tf!(
                            "memo.quote",
                            time = crate::media::clock(f64::from(ms) / 1000.0)
                        ),
                        (true, None, None) if original.is_none() && bare && timed => {
                            t!("chat.quote_timed").to_owned()
                        }
                        (true, None, None) => t!("chat.an_attachment").to_owned(),
                    };
                    widgets::ellipsis(ui, &quote, theme::tiny(), MUTED());
                });
            }
            if !grouped {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let name = ui
                        .add(
                            egui::Label::new(
                                egui::RichText::new(
                                    core.current_server()
                                        .map_or(author.name(), |s| s.name_of(&author)),
                                )
                                .font(theme::bold(14.0))
                                .color(color),
                            )
                            .sense(Sense::click())
                            .selectable(false),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if name.hovered() {
                        ui.painter().hline(
                            name.rect.x_range(),
                            name.rect.bottom() - 1.0,
                            Stroke::new(1.0, color),
                        );
                    }
                    if name.clicked() {
                        acts.later(move |c| c.open_modal(Modal::Profile { uid: author_id }));
                    }
                    ui.label(
                        egui::RichText::new(fmt_time(m.created))
                            .size(11.0)
                            .color(FAINT()),
                    );
                });
            }
            seal_line(ui, m);
            match editing {
                Some(e) if e.id == m.id => edit_box(ui, e, acts),
                _ => {
                    if !m.content.is_empty() || m.edited.is_some() {
                        let mid = m.id;
                        let open = core.expanded.contains(&mid);
                        let (start, long) = preview(&m.content);
                        let shown = if open { m.content.as_str() } else { start };
                        let pieces = markdown::parse(shown, &|n| core.known_name(n));
                        let revealed = |i: usize| core.spoilers.contains(&(mid, i));
                        let named = |user: &str| core.user_named(user).map(|u| u.name().to_owned());
                        match markdown::show(ui, &pieces, &revealed, &named, m.edited.is_some()) {
                            Some(Click::Link(url)) => open_external(url),
                            Some(Click::Spoiler(i)) => acts.later(move |c| {
                                c.spoilers.insert((mid, i));
                            }),
                            // A mention opens that person's profile.
                            Some(Click::Mention(user)) => {
                                if let Some(uid) = core.user_named(&user).map(|u| u.id) {
                                    acts.later(move |c| c.open_modal(Modal::Profile { uid }));
                                }
                            }
                            None => {}
                        }
                        if long {
                            let label = if open {
                                t!("chat.show_less").to_owned()
                            } else {
                                tf!(
                                    "chat.show_full",
                                    count = thousands(m.content.chars().count())
                                )
                            };
                            if widgets::link(ui, &label).clicked() {
                                acts.later(move |c| {
                                    if !c.expanded.remove(&mid) {
                                        c.expanded.insert(mid);
                                    }
                                });
                            }
                        }
                    }
                }
            }
            // An invite in the text: a card with its server (ui/invite.rs).
            if !editing.as_ref().is_some_and(|e| e.id == m.id) {
                for link in crate::core::invites::links(&m.content) {
                    super::invite::card(ui, core, link, mine, acts);
                }
            }
            if let Some(gid) = &m.sticker {
                sticker(ui, core, m.id, gid, acts);
            }
            for (index, a) in m.attachments.iter().enumerate() {
                if a.kind == Kind::Direct {
                    super::direct::card(ui, core, m, a, acts);
                } else if super::player::playable(a) {
                    ui.add_space(4.0);
                    if a.kind == Kind::Video {
                        let max = vec2(ui.available_width().min(super::player::INLINE_W), 320.0);
                        super::player::video(ui, core, a, acts, max, false);
                    } else if let Some(v) = &a.voice {
                        super::memo::bubble(ui, core, a, v, acts);
                    } else {
                        super::player::audio(ui, core, a, acts);
                    }
                } else {
                    attachment(ui, core, m.id, index, a, acts);
                }
            }
            if !m.reactions.is_empty() {
                reactions(ui, core, m, acts);
            }
        });
    });
    let rect = Rect::from_x_y_ranges(full_x, top..=inner.response.rect.bottom() + 2.0);
    // The toolbar sticks out above the message; hovering it keeps it open.
    let bar = tools_rect(rect, tool_count(m, mine, can_delete, dm));
    let hovered = !still && (ui.rect_contains_pointer(rect) || ui.rect_contains_pointer(bar));
    let bg = if highlight {
        Some(ACCENT_SOFT())
    } else if hovered {
        Some(Color32::from_black_alpha(0x1f))
    } else {
        None
    };
    if let Some(bg) = bg {
        ui.painter().set(
            bg_index,
            egui::Shape::rect_filled(rect, CornerRadius::ZERO, bg),
        );
    }
    if highlight {
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
            CornerRadius::ZERO,
            ACCENT(),
        );
    }
    if grouped && hovered {
        ui.painter().text(
            pos2(rect.left() + 28.0, rect.top() + 10.0),
            Align2::CENTER_CENTER,
            hm(m.created),
            egui::FontId::proportional(10.0),
            FAINT(),
        );
    }
    let editing_this = editing.as_ref().is_some_and(|e| e.id == m.id);
    // Nothing to reply to, react to or edit until the server has it.
    if hovered && !editing_this && !m.pending {
        tools(ui, rect, m, mine, can_delete, dm, acts);
    }
    Some(rect)
}

/// The edit box that replaces a message being edited.
fn edit_box(ui: &mut Ui, e: &mut Editing, acts: &mut Acts) {
    let resp = ui.add(
        TextEdit::multiline(&mut e.text)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .char_limit(crate::net::MAX_MESSAGE)
            .background_color(BG0())
            .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)),
    );
    if std::mem::take(&mut e.focus) {
        resp.request_focus();
    }
    if resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift) {
        acts.later(Core::finish_edit);
    }
    ui.label(
        egui::RichText::new(t!("chat.edit_hint"))
            .size(11.0)
            .color(FAINT()),
    );
}

/// The little toolbar at the top right of a hovered message (`.tools`).
fn tools(
    ui: &mut Ui,
    rect: Rect,
    m: &Message,
    mine: bool,
    can_delete: bool,
    dm: bool,
    acts: &mut Acts,
) {
    let mut items: Vec<(Icon, &str, u8)> = vec![
        (Icon::Smile, t!("chat.react"), 0),
        (Icon::Reply, t!("chat.reply"), 1),
    ];
    if editable(m, mine) {
        items.push((Icon::Edit, t!("chat.edit"), 2));
    }
    if !mine && !dm {
        items.push((Icon::Flag, t!("chat.report"), 3));
    }
    if can_delete {
        items.push((Icon::Trash, t!("chat.delete"), 4));
    }
    let bar = tools_rect(rect, items.len());
    // Painted after the message and before the next one, so it covers the
    // bottom of the message above, as the old toolbar did.
    let painter = ui.painter().clone();
    painter.rect_filled(bar, CornerRadius::same(RADIUS_MD), BG1());
    painter.rect_stroke(
        bar,
        CornerRadius::same(RADIUS_MD),
        Stroke::new(1.0, BG4()),
        egui::StrokeKind::Inside,
    );
    let mut x = bar.left() + 2.0;
    for (icon, tip, what) in items {
        let r = Rect::from_min_size(pos2(x, bar.top() + 2.0), vec2(30.0, 28.0));
        x += 30.0;
        let resp = ui
            .interact(r, Id::unique(("tool", m.id, what)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tip);
        let fg = match (resp.hovered(), what) {
            (true, 4) => DANGER,
            (true, _) => TEXT(),
            _ => MUTED(),
        };
        if resp.hovered() {
            painter.rect_filled(r, CornerRadius::same(RADIUS_SM), BG3());
        }
        let ir = Rect::from_center_size(r.center(), Vec2::splat(icons::SIZE));
        icon.image(icons::SIZE, fg).paint_at(ui, ir);
        if resp.clicked() {
            let mid = m.id;
            match what {
                0 => {
                    let anchor = r;
                    acts.later(move |c| c.open_emoji(PopKind::React(mid), anchor));
                }
                1 => {
                    let msg = m.clone();
                    acts.later(move |c| {
                        c.reply = Some(msg);
                        c.focus_composer = true;
                    });
                }
                2 => acts.later(move |c| c.start_edit(mid)),
                3 => acts.later(move |c| {
                    c.open_modal(Modal::Report {
                        mid,
                        reason: 0,
                        detail: String::new(),
                    })
                }),
                _ => acts.later(move |c| {
                    c.confirm(
                        t!("chat.delete_title"),
                        t!("chat.delete_body"),
                        t!("chat.delete"),
                        Action::DeleteMessage(mid),
                    )
                }),
            }
        }
    }
}

/// Where the toolbar of a message with `n` buttons goes.
fn tools_rect(message: Rect, n: usize) -> Rect {
    let w = n as f32 * 30.0 + 4.0;
    Rect::from_min_size(
        pos2(message.right() - 16.0 - w, message.top() - 14.0),
        vec2(w, 32.0),
    )
}

fn tool_count(m: &Message, mine: bool, can_delete: bool, dm: bool) -> usize {
    2 + usize::from(editable(m, mine)) + usize::from(!mine && !dm) + usize::from(can_delete)
}

/// Mine, and not a sticker (the server does not edit those) or a voice
/// message (which has no text to edit, as in Discord).
fn editable(m: &Message, mine: bool) -> bool {
    mine && m.sticker.is_none() && m.voice().is_none()
}

/// How long a sticker in the conversation moves once it shows up; then it
/// rests on its first frame until the pointer is over it. Moving, each of
/// its frames draws the whole window again: 2 % of a core, measured, for
/// as long as it is on screen.
const STICKER_PLAYS: f64 = 8.0;

/// A sticker sent as a message: GIPHY's animation, its longer side up to
/// 160 points, moving for a while (and under the pointer) while the window
/// is in front. Hovering it shows a star that keeps it among the
/// favourites (or lets it go).
fn sticker(ui: &mut Ui, core: &Core, mid: i64, gid: &str, acts: &mut Acts) {
    const SIDE: f32 = 160.0;
    ui.add_space(2.0);
    let st = match core.giphy.sticker(gid) {
        Lookup::Ready(st) => st,
        found @ (Lookup::Loading | Lookup::Failed) => {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(SIDE), Sense::hover());
            ui.painter()
                .rect_filled(rect, CornerRadius::same(RADIUS_MD), BG1());
            if matches!(found, Lookup::Failed) {
                // GIPHY did not answer; it is asked again in a minute.
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    t!("chat.giphy_silent"),
                    theme::tiny(),
                    FAINT(),
                );
            }
            return;
        }
        Lookup::Missing | Lookup::Off => {
            gone_sticker(ui);
            return;
        }
    };
    let size = giphy::fit(st.large.size, SIDE);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    // The whole conversation is laid out on every frame: a sticker out of
    // sight is neither downloaded nor kept (so it lets its frames go).
    if !ui.is_rect_visible(rect) {
        return;
    }
    let hovered = ui.rect_contains_pointer(rect);
    match core.giphy.anim(&st.large, size.max_elem()) {
        Frames::Ready(anim) => {
            // Since when it shows, ready to move.
            let now = ui.input(|i| i.time);
            let key = Id::unique(("sticker-shown", mid));
            let since = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(key, || now));
            let moving = core.stickers_move() && (hovered || now - since < STICKER_PLAYS);
            giphy::paint(ui, &anim, rect, moving);
            core.giphy.seen_in_chat(gid);
        }
        Frames::Loading => {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(RADIUS_MD), BG1());
        }
        Frames::Failed => {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(RADIUS_MD), BG1());
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                t!("chat.sticker_unavailable"),
                theme::tiny(),
                FAINT(),
            );
        }
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, st.label()));
    // The title and who made it (GIPHY asks that creators be named).
    resp.on_hover_text(st.about());
    if hovered {
        let kept = core.stickers.iter().any(|s| s == gid);
        let star = Rect::from_min_size(
            pos2(rect.right() - 28.0, rect.top() + 4.0),
            Vec2::splat(24.0),
        );
        if star_button(ui, star, Id::unique(("sticker-star", mid)), kept).clicked() {
            let gid = gid.to_owned();
            acts.later(move |c| c.toggle_favorite(&gid));
        }
    }
}

/// A sticker GIPHY no longer has (or a server without GIPHY).
fn gone_sticker(ui: &mut Ui) {
    Frame::new()
        .fill(BG1())
        .stroke(Stroke::new(1.0, BG4()))
        .corner_radius(CornerRadius::same(RADIUS_MD))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(Icon::Sticker.tinted(FAINT()));
                ui.label(egui::RichText::new(t!("chat.sticker_unavailable")).color(MUTED()));
            });
        });
}

/// The round star over a sticker: filled when it is a favourite.
pub fn star_button(ui: &mut Ui, rect: Rect, id: Id, kept: bool) -> Response {
    let tip = if kept {
        t!("chat.unfavorite")
    } else {
        t!("chat.favorite_sticker")
    };
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip);
    let bg = if resp.hovered() { BG3() } else { BG0() };
    ui.painter()
        .circle_filled(rect.center(), rect.width() / 2.0, bg.gamma_multiply(0.9));
    let (icon, color) = if kept {
        (Icon::StarOn, WARN)
    } else {
        (Icon::Star, TEXT())
    };
    let ir = Rect::from_center_size(rect.center(), Vec2::splat(icons::SMALL));
    icon.image(icons::SMALL, color).paint_at(ui, ir);
    resp
}

fn reactions(ui: &mut Ui, core: &Core, m: &Message, acts: &mut Acts) {
    let me = core.me_id();
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for r in &m.reactions {
            let mine = r.users.contains(&me);
            let text = format!("{} {}", r.emoji, r.users.len());
            let galley = ui.painter().layout_no_wrap(text, theme::small(), TEXT());
            let size = galley.size() + vec2(16.0, 4.0);
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            let names: Vec<String> = r
                .users
                .iter()
                .map(|id| core.user(*id).name().to_owned())
                .collect();
            let resp = resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(names.join(", "));
            let radius = CornerRadius::same(10);
            ui.painter()
                .rect_filled(rect, radius, if mine { ACCENT_SOFT() } else { BG3() });
            if mine {
                ui.painter().rect_stroke(
                    rect,
                    radius,
                    Stroke::new(1.0, ACCENT()),
                    egui::StrokeKind::Inside,
                );
            }
            ui.painter()
                .galley(rect.center() - galley.size() / 2.0, galley, TEXT());
            if resp.clicked() {
                let (mid, emoji) = (m.id, r.emoji.clone());
                acts.later(move |c| c.react(mid, &emoji));
            }
        }
    });
}

/// A picture inline (a click opens it to look at, "Copiar imagem" and
/// "Baixar" over its corner, and the same in its right-click menu),
/// anything else as a card that saves it where the person chooses. A
/// message's file is encrypted on the server (e2e/file.rs): it comes down
/// here, decrypted. Nothing a click brings down runs by itself.
fn attachment(ui: &mut Ui, core: &Core, mid: i64, index: usize, a: &Attachment, acts: &mut Acts) {
    ui.add_space(4.0);
    let sealed = crate::e2e::key_for(&a.url).is_some();
    if a.kind == Kind::Image {
        let max = vec2(ui.available_width().min(420.0), 320.0);
        let resp = match core.images.get(&a.url, Fit::Within(840)) {
            Some(t) => {
                let natural = Images::size_of(&t);
                let scale = (max.x / natural.x).min(max.y / natural.y).min(1.0);
                let size = natural * scale;
                ui.add(
                    egui::Image::from_texture(egui::load::SizedTexture::from_handle(&t))
                        .fit_to_exact_size(size)
                        .corner_radius(CornerRadius::same(RADIUS_MD))
                        .sense(Sense::click()),
                )
            }
            None => {
                let (rect, resp) =
                    ui.allocate_exact_size(vec2(260.0_f32.min(max.x), 160.0), Sense::click());
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(RADIUS_MD), BG0());
                resp
            }
        };
        let picture = resp.rect;
        crate::smoke::target(|| format!("imagem:{}", a.name), picture);
        let resp = resp
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(&a.name);
        if resp.clicked() {
            open_attachment(acts, &core.api, a);
        }
        if resp.secondary_clicked() {
            let at = resp.interact_pointer_pos().unwrap_or(picture.center());
            acts.later(move |c| {
                c.pop = Some(Pop {
                    kind: PopKind::Image { mid, index },
                    anchor: Rect::from_min_size(at, Vec2::ZERO),
                });
            });
        }
        // Its buttons, at the top right while the pointer is on it: "Copiar
        // imagem" and "Baixar" (that one also while it comes down or once
        // saved, to say so).
        let hovered = ui.rect_contains_pointer(picture);
        if hovered || core.saves.contains_key(&a.url) {
            const SIDE: f32 = 30.0;
            let corner = Rect::from_min_size(
                pos2(picture.right() - 6.0 - SIDE, picture.top() + 6.0),
                Vec2::splat(SIDE),
            );
            ui.painter()
                .circle_filled(corner.center(), SIDE / 2.0, BG0().gamma_multiply(0.9));
            let mut over = ui.new_child(egui::UiBuilder::new().max_rect(corner));
            download_button(&mut over, core, a, SIDE, acts);
            if hovered {
                let left = corner.translate(vec2(-(SIDE + 6.0), 0.0));
                ui.painter()
                    .circle_filled(left.center(), SIDE / 2.0, BG0().gamma_multiply(0.9));
                let mut over = ui.new_child(egui::UiBuilder::new().max_rect(left));
                copy_button(&mut over, core, a, SIDE, acts);
            }
        }
        return;
    }
    let icon = match a.kind {
        Kind::Video => Icon::Video,
        Kind::Audio => Icon::Play,
        _ => Icon::File,
    };
    let saved = core.saves.get(&a.url);
    let card = Frame::new()
        .fill(BG1())
        .stroke(Stroke::new(1.0, BG4()))
        .corner_radius(CornerRadius::same(RADIUS_MD))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            let row = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.add(icon.tinted(ACCENT()));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(egui::RichText::new(&a.name).color(ACCENT()));
                    let line = match saved {
                        Some(Saved::Going(p)) => tf!(
                            "chat.saving",
                            done = widgets::fmt_size(p.sent() as i64),
                            total = widgets::fmt_size(p.total() as i64),
                            pct = (p.fraction() * 100.0).floor() as u32
                        ),
                        _ => widgets::fmt_size(a.size),
                    };
                    ui.label(egui::RichText::new(line).size(12.0).color(MUTED()));
                });
                if saved.is_none() && sealed {
                    ui.add(Icon::Save.image(icons::SIZE, MUTED()));
                }
            });
            let width = row.response.rect.width();
            match saved {
                Some(Saved::Going(p)) => {
                    ui.add_space(6.0);
                    let (rect, _) = ui.allocate_exact_size(vec2(width, 4.0), Sense::hover());
                    ui.painter().rect_filled(rect, CornerRadius::same(2), BG3());
                    let mut done = rect;
                    done.set_width(rect.width() * p.fraction());
                    ui.painter()
                        .rect_filled(done, CornerRadius::same(2), ACCENT());
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(200));
                }
                Some(Saved::Done(path)) => {
                    let place = path
                        .parent()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.add(Icon::Folder.image(icons::SMALL, ONLINE));
                        ui.label(
                            egui::RichText::new(tf!("direct.downloaded", place = place))
                                .size(12.0)
                                .color(ONLINE),
                        );
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        // The message's row lays its parts out without gaps.
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if Button::primary(t!("chat.open")).small().show(ui).clicked() {
                            let url = a.url.clone();
                            acts.later(move |c| c.open_saved(&url, false));
                        }
                        if Button::ghost(t!("direct.show_in_folder"))
                            .small()
                            .show(ui)
                            .clicked()
                        {
                            let url = a.url.clone();
                            acts.later(move |c| c.open_saved(&url, true));
                        }
                    });
                }
                None => {}
            }
        });
    // The card as a whole takes the click only while it waits to be saved:
    // after that, its buttons do.
    if saved.is_none() {
        let resp = card
            .response
            .interact(Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(if sealed {
                t!("direct.download")
            } else {
                t!("chat.open_in_browser")
            });
        if resp.clicked() {
            save_attachment(acts, &core.api, a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lays the composer's line out for real, without a window, 600 px
    /// wide, with `draft` written in it. The fonts take a pass to load.
    fn laid_out(draft: &str) -> (Rect, Line) {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
            ..Default::default()
        };
        let mut out = None;
        for _ in 0..3 {
            let mut done = ctx.run_ui(input(), |ui| {
                let mut text = draft.to_owned();
                let frame = Frame::new().show(ui, |ui| {
                    ui.set_width(600.0);
                    input_line(
                        ui,
                        &mut text,
                        composer_id(1),
                        1,
                        "Conversar",
                        true,
                        true,
                        false,
                    )
                });
                out = Some((frame.response.rect, frame.inner));
            });
            // No renderer takes the font atlas here.
            done.textures_delta.clear();
        }
        out.expect("laid out")
    }

    #[test]
    fn the_composer_line_up() {
        // One line: the buttons sit on the same line as the text, and the
        // line is no taller than the text box (the stylesheet: 36 px).
        let (area, line) = laid_out("");
        let attach = line.attach.expect("attach").rect;
        let sticker = line.sticker.expect("figurinhas").rect;
        let mic = line.voice.expect("microfone").rect;
        let (text, emoji) = (line.text.rect, line.emoji.rect);
        println!(
            "área {area:?}\nanexo {attach:?}\ntexto {text:?}\nfigurinhas {sticker:?}\nemoji {emoji:?}\nmicrofone {mic:?}"
        );
        assert!((text.height() - 36.0).abs() <= 1.0, "texto {text:?}");
        assert!(area.height() <= 36.0 + 12.0 + 1.0, "área {area:?}");
        let buttons = [
            ("anexo", attach),
            ("figurinhas", sticker),
            ("emoji", emoji),
            ("microfone", mic),
        ];
        for (name, button) in buttons {
            assert!(
                (button.center().y - text.center().y).abs() <= 1.0,
                "{name} {button:?} fora da linha do texto {text:?}"
            );
        }
        // In order, none over another, all inside the line.
        assert!(attach.right() <= text.left() && text.right() <= sticker.left());
        assert!(sticker.right() <= emoji.left(), "{sticker:?} {emoji:?}");
        assert!(emoji.right() <= mic.left(), "{emoji:?} {mic:?}");
        assert!(mic.right() <= area.right() + 0.5, "{mic:?} {area:?}");
        // Several lines: the box grows, and the buttons stay by the last
        // one (the stylesheet's `align-items: flex-end`).
        let (_, line) = laid_out("um\ndois\ntrês\nquatro");
        let attach = line.attach.expect("attach").rect;
        let sticker = line.sticker.expect("figurinhas").rect;
        let mic = line.voice.expect("microfone").rect;
        let (text, emoji) = (line.text.rect, line.emoji.rect);
        assert!(text.height() > 70.0, "texto {text:?}");
        let buttons = [
            ("anexo", attach),
            ("figurinhas", sticker),
            ("emoji", emoji),
            ("microfone", mic),
        ];
        for (name, button) in buttons {
            assert!(
                (button.bottom() - text.bottom()).abs() <= 2.0,
                "{name} {button:?} longe da última linha {text:?}"
            );
        }
    }

    #[test]
    fn long_messages_open_on_request() {
        assert_eq!(preview("curta"), ("curta", false));
        let words = "palavra ".repeat(1000);
        let (start, long) = preview(&words);
        assert!(long);
        // Cut between words, not inside one.
        assert!(start.ends_with("palavra"), "{}", &start[start.len() - 20..]);
        assert!(start.chars().count() <= PREVIEW_CHARS);
        let lines = "linha\n".repeat(100);
        let (start, long) = preview(&lines);
        assert!(long);
        assert_eq!(start.lines().count(), PREVIEW_LINES);
        // A message of emoji is cut on a character, never inside one.
        let faces = "😀".repeat(5000);
        let (start, _) = preview(&faces);
        assert_eq!(start.chars().count(), PREVIEW_CHARS);
        assert_eq!(thousands(100_000), "100.000");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_234_567), "1.234.567");
    }

    #[test]
    fn days_read_in_each_language() {
        // 2026-10-17 12:00 UTC, which is the 17th in Brazil too.
        let ms = 1_792_238_400_000;
        crate::lang::set(crate::lang::Lang::Pt);
        assert!(
            fmt_day(ms).ends_with("de outubro de 2026"),
            "{}",
            fmt_day(ms)
        );
        crate::lang::set(crate::lang::Lang::En);
        let en = fmt_day(ms);
        assert!(en.starts_with("October ") && en.ends_with(", 2026"), "{en}");
        crate::lang::set(crate::lang::Lang::Pt);
        assert!(fmt_time(ms).contains(':'));
        assert_eq!(fmt_day(i64::MAX), "");
    }
}
