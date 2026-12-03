//! The friends page (home with no conversation open): the five tabs.

use egui::{
    Align, CornerRadius, CursorIcon, Frame, Key, Layout, Margin, Rect, ScrollArea, Sense, Stroke,
    Ui, vec2,
};

use super::Acts;
use super::widgets::{self, Button};
use crate::core::{Core, ErrTo, FormId, FriendTab, Then};
use crate::icons::Icon;
use crate::model::*;
use crate::net::Req;
use crate::theme::{self, *};
use crate::{t, tf};

fn tab(ui: &mut Ui, label: &str, on: bool, add: bool) -> bool {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::bold(14.0), TEXT());
    let size = galley.size() + vec2(20.0, 8.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let radius = CornerRadius::same(RADIUS_SM);
    let fg = if add {
        widgets::paint_gradient(ui, rect, radius, 1.0);
        ACCENT_INK()
    } else if on {
        ui.painter().rect_filled(rect, radius, BG4());
        TEXT()
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, radius, BG3());
        TEXT()
    } else {
        MUTED()
    };
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, fg);
    resp.clicked()
}

pub fn draw(ui: &mut Ui, core: &mut Core, acts: &mut Acts) {
    let pending = core
        .friends
        .iter()
        .filter(|f| f.state != FriendState::Accepted)
        .count();
    let current = core.friend_tab;
    if super::mobile::on() {
        return mobile(ui, core, current, pending, acts);
    }
    super::header(ui, "friends-head", |ui| {
        ui.add(Icon::Users.tinted(MUTED()));
        ui.label(
            egui::RichText::new(t!("friends.title"))
                .font(theme::bold(15.0))
                .color(TEXT()),
        );
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.x = 6.0;
        let pending_label = if pending > 0 {
            tf!("friends.tab_pending_n", n = pending)
        } else {
            t!("friends.tab_pending").to_owned()
        };
        let tabs = [
            (FriendTab::Online, t!("friends.tab_online").to_owned()),
            (FriendTab::All, t!("friends.tab_all").to_owned()),
            (FriendTab::Pending, pending_label),
            (FriendTab::Blocked, t!("friends.tab_blocked").to_owned()),
        ];
        for (t, label) in tabs {
            if tab(ui, &label, current == t, false) {
                acts.later(move |c| c.friend_tab = t);
            }
        }
        if tab(ui, t!("friends.tab_add"), current == FriendTab::Add, true) {
            acts.later(|c| c.friend_tab = FriendTab::Add);
        }
    });
    egui::CentralPanel::default()
        .frame(Frame::new().inner_margin(Margin::symmetric(20, 16)))
        .show(ui, |ui| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match current {
                    FriendTab::Add => add(ui, core, acts),
                    FriendTab::Blocked => blocked(ui, core, acts),
                    _ => list(ui, core, current, acts),
                });
        });
}

// ---------------------------------------------------------------- the phone

/// The page on the phone, the way Discord's app has it: the title with
/// "adicionar amigo" at its right, the tabs on a strip under it that slides
/// sideways, and rows to tap (a friend's opens the conversation) with round
/// buttons instead of words.
fn mobile(ui: &mut Ui, core: &mut Core, current: FriendTab, pending: usize, acts: &mut Acts) {
    super::header(ui, "friends-head", |ui| {
        ui.label(
            egui::RichText::new(t!("friends.title"))
                .font(theme::bold(16.0))
                .color(TEXT()),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let on = current == FriendTab::Add;
            let style = if on {
                widgets::Ib::On
            } else {
                widgets::Ib::Bare
            };
            if widgets::icon_button(ui, Icon::UserPlus, 40.0, style, t!("friends.tab_add"))
                .clicked()
            {
                acts.later(|c| c.friend_tab = FriendTab::Add);
            }
        });
    });
    egui::Panel::top(egui::Id::unique("friends-tabs"))
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().inner_margin(Margin::symmetric(12, 10)))
        .show(ui, |ui| {
            ScrollArea::horizontal()
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let pending_label = if pending > 0 {
                            tf!("friends.tab_pending_n", n = pending)
                        } else {
                            t!("friends.tab_pending").to_owned()
                        };
                        let tabs = [
                            (FriendTab::Online, t!("friends.tab_online").to_owned()),
                            (FriendTab::All, t!("friends.tab_all").to_owned()),
                            (FriendTab::Pending, pending_label),
                            (FriendTab::Blocked, t!("friends.tab_blocked").to_owned()),
                        ];
                        for (t, label) in tabs {
                            if pill(ui, &label, current == t) {
                                acts.later(move |c| c.friend_tab = t);
                            }
                        }
                    });
                });
        });
    egui::CentralPanel::default()
        .frame(Frame::new().inner_margin(Margin::symmetric(12, 4)))
        .show(ui, |ui| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match current {
                    FriendTab::Add => add(ui, core, acts),
                    FriendTab::Blocked => blocked(ui, core, acts),
                    _ => mobile_list(ui, core, current, acts),
                });
        });
}

/// A tab on the phone's strip: a rounded pill, big enough for a thumb.
fn pill(ui: &mut Ui, label: &str, on: bool) -> bool {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::bold(14.0), TEXT());
    let size = galley.size() + vec2(28.0, 18.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let radius = CornerRadius::same((size.y / 2.0) as u8);
    let fg = if on {
        widgets::paint_gradient(ui, rect, radius, 1.0);
        ACCENT_INK()
    } else {
        ui.painter().rect_filled(rect, radius, BG3());
        MUTED()
    };
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, fg);
    resp.clicked()
}

fn mobile_list(ui: &mut Ui, core: &Core, tab: FriendTab, acts: &mut Acts) {
    let all: Vec<&Friend> = core
        .friends
        .iter()
        .filter(|f| match tab {
            FriendTab::Pending => f.state != FriendState::Accepted,
            FriendTab::Online => {
                f.state == FriendState::Accepted && f.user.status.public() != Status::Offline
            }
            _ => f.state == FriendState::Accepted,
        })
        .collect();
    let label = match tab {
        FriendTab::Online => t!("friends.tab_online"),
        FriendTab::Pending => t!("friends.list_pending"),
        _ => t!("friends.list_all"),
    };
    ui.add_space(4.0);
    widgets::caption(ui, &format!("{label} — {}", all.len()));
    ui.add_space(4.0);
    if all.is_empty() {
        ui.add_space(8.0);
        ui.label(egui::RichText::new(t!("friends.nobody_yet")).color(MUTED()));
        return;
    }
    for f in all {
        let uid = f.user.id;
        let state = f.state;
        let sub = match state {
            FriendState::Incoming => t!("friends.wants_to_be"),
            FriendState::Outgoing => t!("friends.request_sent"),
            FriendState::Accepted => f.user.status.public().label(),
        };
        // The row first, so the buttons drawn on it after take their own taps.
        let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
        if row.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(RADIUS_MD), BG3());
        }
        if row.clicked() && state == FriendState::Accepted {
            super::mobile::open_chat(ui.ctx());
            acts.later(move |c| c.open_dm(uid));
        }
        let mut inside = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(6.0, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        let ui = &mut inside;
        ui.spacing_mut().item_spacing.x = 12.0;
        widgets::avatar(ui, core, &f.user, 42.0, true, BG2());
        let buttons = match state {
            FriendState::Accepted => 2.0 * 40.0 + 8.0,
            FriendState::Incoming => 2.0 * 40.0 + 8.0,
            FriendState::Outgoing => 40.0,
        };
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - buttons - 12.0).max(40.0));
            ui.spacing_mut().item_spacing.y = 1.0;
            widgets::ellipsis(ui, f.user.name(), theme::bold(15.0), TEXT());
            widgets::ellipsis(ui, sub, theme::small(), MUTED());
        });
        let unfriend = move |acts: &mut Acts| {
            acts.later(move |c| {
                c.call(
                    Req::delete(format!("/friends/{uid}")),
                    Then::Nothing,
                    ErrTo::Toast,
                )
            })
        };
        let round = |ui: &mut Ui, icon: Icon, style: widgets::Ib, tip: &str| {
            widgets::icon_button(ui, icon, 40.0, style, tip).clicked()
        };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            match state {
                FriendState::Accepted => {
                    if round(ui, Icon::X, widgets::Ib::Normal, t!("settings.remove")) {
                        unfriend(acts);
                    }
                    if round(ui, Icon::Chat, widgets::Ib::Normal, t!("friends.message")) {
                        super::mobile::open_chat(ui.ctx());
                        acts.later(move |c| c.open_dm(uid));
                    }
                }
                FriendState::Incoming => {
                    if round(ui, Icon::X, widgets::Ib::Normal, t!("friends.decline")) {
                        unfriend(acts);
                    }
                    if round(ui, Icon::UserPlus, widgets::Ib::On, t!("friends.accept")) {
                        acts.later(move |c| {
                            c.call(
                                Req::put(format!("/friends/{uid}")),
                                Then::Nothing,
                                ErrTo::Toast,
                            )
                        });
                    }
                }
                FriendState::Outgoing => {
                    if round(ui, Icon::X, widgets::Ib::Normal, t!("common.cancel")) {
                        unfriend(acts);
                    }
                }
            }
        });
    }
}

/// One row of the page (`.frow`): returns the rect to put buttons in.
fn frow(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let top = ui.cursor().top();
    ui.painter()
        .hline(ui.max_rect().x_range(), top, Stroke::new(1.0, BG3()));
    let bg = ui.painter().add(egui::Shape::Noop);
    let r = Frame::new()
        .inner_margin(Margin::symmetric(8, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                add(ui);
            });
        })
        .response;
    if ui.rect_contains_pointer(r.rect) {
        ui.painter().set(
            bg,
            egui::Shape::rect_filled(r.rect, CornerRadius::same(RADIUS_MD), BG3()),
        );
    }
}

fn who(ui: &mut Ui, name: &str, sub: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(
            egui::RichText::new(name)
                .font(theme::bold(14.0))
                .color(TEXT()),
        );
        ui.label(egui::RichText::new(sub).size(13.0).color(MUTED()));
    });
}

fn list(ui: &mut Ui, core: &Core, tab: FriendTab, acts: &mut Acts) {
    let all: Vec<&Friend> = core
        .friends
        .iter()
        .filter(|f| match tab {
            FriendTab::Pending => f.state != FriendState::Accepted,
            FriendTab::Online => {
                f.state == FriendState::Accepted && f.user.status.public() != Status::Offline
            }
            _ => f.state == FriendState::Accepted,
        })
        .collect();
    let label = match tab {
        FriendTab::Online => t!("friends.tab_online"),
        FriendTab::Pending => t!("friends.list_pending"),
        _ => t!("friends.list_all"),
    };
    widgets::caption(ui, &format!("{label} — {}", all.len()));
    ui.add_space(6.0);
    if all.is_empty() {
        ui.label(egui::RichText::new(t!("friends.nobody_yet")).color(MUTED()));
        return;
    }
    for f in all {
        let uid = f.user.id;
        let sub = match f.state {
            FriendState::Incoming => t!("friends.wants_to_be"),
            FriendState::Outgoing => t!("friends.request_sent"),
            FriendState::Accepted => f.user.status.public().label(),
        };
        frow(ui, |ui| {
            widgets::avatar(ui, core, &f.user, 36.0, true, BG2());
            who(
                ui,
                f.user.name(),
                &format!("{} · {sub}", widgets::handle(&f.user)),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let unfriend = |acts: &mut Acts| {
                    acts.later(move |c| {
                        c.call(
                            Req::delete(format!("/friends/{uid}")),
                            Then::Nothing,
                            ErrTo::Toast,
                        )
                    })
                };
                match f.state {
                    FriendState::Accepted => {
                        if Button::ghost(t!("settings.remove"))
                            .small()
                            .show(ui)
                            .clicked()
                        {
                            unfriend(acts);
                        }
                        if Button::ghost(t!("friends.message"))
                            .small()
                            .show(ui)
                            .clicked()
                        {
                            acts.later(move |c| c.open_dm(uid));
                        }
                    }
                    FriendState::Incoming => {
                        if Button::ghost(t!("friends.decline"))
                            .small()
                            .show(ui)
                            .clicked()
                        {
                            unfriend(acts);
                        }
                        if Button::primary(t!("friends.accept"))
                            .small()
                            .show(ui)
                            .clicked()
                        {
                            acts.later(move |c| {
                                c.call(
                                    Req::put(format!("/friends/{uid}")),
                                    Then::Nothing,
                                    ErrTo::Toast,
                                )
                            });
                        }
                    }
                    FriendState::Outgoing => {
                        if Button::ghost(t!("common.cancel"))
                            .small()
                            .show(ui)
                            .clicked()
                        {
                            unfriend(acts);
                        }
                    }
                }
            });
        });
    }
}

fn blocked(ui: &mut Ui, core: &Core, acts: &mut Acts) {
    let mut ids: Vec<i64> = core.blocks.iter().copied().collect();
    ids.sort_unstable();
    widgets::caption(
        ui,
        &format!("{} — {}", t!("friends.tab_blocked"), ids.len()),
    );
    ui.add_space(6.0);
    if ids.is_empty() {
        ui.label(egui::RichText::new(t!("friends.no_blocks")).color(MUTED()));
        return;
    }
    for id in ids {
        let u = core.user(id);
        frow(ui, |ui| {
            widgets::avatar(ui, core, &u, 36.0, false, BG2());
            who(ui, u.name(), &widgets::handle(&u));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Button::ghost(t!("friends.unblock"))
                    .small()
                    .show(ui)
                    .clicked()
                {
                    acts.later(move |c| {
                        c.call(
                            Req::delete(format!("/blocks/{id}")),
                            Then::Nothing,
                            ErrTo::Toast,
                        )
                    });
                }
            });
        });
    }
}

fn add(ui: &mut Ui, core: &mut Core, acts: &mut Acts) {
    widgets::caption(ui, t!("friends.tab_add"));
    ui.add_space(4.0);
    ui.label(egui::RichText::new(t!("friends.add_hint")).color(MUTED()));
    ui.add_space(8.0);
    let busy = core.busy.contains(&FormId::AddFriend);
    let error = core.errors.get(&FormId::AddFriend).cloned();
    let mut send = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let width = (ui.available_width() - 140.0).max(120.0);
        let resp = ui
            .allocate_ui(vec2(width, 38.0), |ui| {
                widgets::input(
                    ui,
                    &mut core.add_friend,
                    40,
                    false,
                    t!("friends.username_placeholder"),
                )
            })
            .inner;
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            send = true;
        }
        if Button::primary(t!("friends.send_request"))
            .enabled(!busy)
            .show(ui)
            .clicked()
        {
            send = true;
        }
    });
    widgets::error_line(ui, error.as_ref());
    if send && !busy {
        acts.later(Core::add_friend);
    }
    let _ = Rect::NOTHING;
}
