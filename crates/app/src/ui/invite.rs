//! The card under a message with an invite's link (core/invites.rs): the
//! server it leads to, and the button to join it, to ask to (a private
//! server), or to go there (already in).

use std::time::Instant;

use egui::{Align2, Color32, CornerRadius, Frame, Margin, Rect, RichText, Sense, Stroke, Ui, vec2};

use super::Acts;
use super::widgets::{self, Button};
use crate::core::invites::{self, Slot};
use crate::core::{Core, View};
use crate::icons::{self, Icon};
use crate::model::Status;
use crate::theme::{self, *};
use crate::{t, tf};

/// The widest a card gets.
const WIDTH: f32 = 432.0;

/// The server's picture.
const ICON: f32 = 48.0;

/// The server of a card, as this PC knows it: as a member sees it, or as
/// the invite says.
struct Shown<'a> {
    sid: i64,
    name: &'a str,
    icon: Option<&'a str>,
    initials: String,
    color: &'a str,
    private: bool,
    members: usize,
    online: usize,
}

/// What the card's button does now.
#[derive(Clone, Copy)]
enum Does {
    Join,
    Ask,
    /// Clicked, the answer on its way.
    Waiting,
    /// Asked to join already (a private server): someone there decides.
    Asked,
    /// In it already.
    Open(i64),
}

/// The card of invite `link`, in a message `mine` or someone else's.
pub fn card(ui: &mut Ui, core: &Core, link: &str, mine: bool, acts: &mut Acts) {
    let code = invites::code_of(link);
    let slot = core.invites.slot(code);
    let info = match slot {
        Some(Slot::Ready(i)) => Some(i),
        _ => None,
    };
    let shown = match (info.and_then(|i| core.server(i.server.id)), info) {
        (Some(s), _) => Some(Shown {
            sid: s.id,
            name: &s.name,
            icon: s.icon.as_deref(),
            initials: s.initials(),
            color: &s.color,
            private: s.private,
            members: s.members.len(),
            online: s
                .members
                .iter()
                .filter(|m| m.status.public() != Status::Offline)
                .count(),
        }),
        (None, Some(i)) => Some(Shown {
            sid: i.server.id,
            name: &i.server.name,
            icon: i.server.icon.as_deref(),
            initials: i.server.initials(),
            color: &i.server.color,
            private: i.private,
            members: i.members,
            online: i.online,
        }),
        _ => None,
    };
    let gone = matches!(slot, Some(Slot::Gone));
    let width = ui.available_width().min(WIDTH);
    ui.add_space(4.0);
    let frame = Frame::new()
        .fill(BG1())
        .stroke(Stroke::new(1.0, BG4()))
        .corner_radius(CornerRadius::same(RADIUS_MD))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width((width - 32.0).max(120.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            let head = if mine {
                t!("chat.invite_sent")
            } else {
                t!("chat.invite_received")
            };
            ui.label(RichText::new(head).font(theme::bold(12.0)).color(MUTED()));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(ICON, ICON), Sense::hover());
                match &shown {
                    Some(s) => widgets::paint_server(
                        ui,
                        core,
                        s.icon,
                        &s.initials,
                        rect,
                        14,
                        theme::color_or(s.color, ACCENT()),
                        ACCENT_INK(),
                    ),
                    None => placeholder(ui, rect, gone),
                }
                ui.vertical(|ui| {
                    ui.set_max_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 3.0;
                    match (&shown, slot) {
                        (Some(s), _) => {
                            widgets::ellipsis(ui, s.name, theme::bold(16.0), TEXT());
                            counts(ui, s.online, s.members);
                            if s.private {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.add(Icon::Shield.image(icons::SMALL, MUTED()));
                                    small(ui, t!("modal.private_server"));
                                });
                            }
                        }
                        (None, Some(Slot::Gone)) => {
                            widgets::ellipsis(
                                ui,
                                t!("chat.invite_gone"),
                                theme::bold(16.0),
                                TEXT(),
                            );
                            small(ui, t!("chat.invite_gone_sub"));
                        }
                        (None, Some(Slot::Failed)) => small(ui, t!("chat.invite_failed")),
                        _ => small(ui, t!("chat.invite_loading")),
                    }
                });
            });
            if let Some(s) = &shown {
                ui.add_space(12.0);
                button(ui, core, code, link, s, acts);
            }
        });
    // Asked of the server when it shows: a long conversation full of
    // invites does not ask for all of them at once.
    if ui.is_rect_visible(frame.response.rect) && core.invites.due(code, Instant::now()) {
        let code = code.to_owned();
        acts.later(move |c| c.want_invite(code));
    }
}

/// The button across the bottom of the card.
fn button(ui: &mut Ui, core: &Core, code: &str, link: &str, s: &Shown, acts: &mut Acts) {
    let does = if core.server(s.sid).is_some() {
        Does::Open(s.sid)
    } else if core.join_requests.iter().any(|r| r.server.id == s.sid) {
        Does::Asked
    } else if core.invites.joining(code) {
        Does::Waiting
    } else if s.private {
        Does::Ask
    } else {
        Does::Join
    };
    let ask = || {
        if s.private {
            t!("chat.invite_ask")
        } else {
            t!("chat.invite_join")
        }
    };
    let button = match does {
        Does::Join | Does::Ask => Button::primary(ask()),
        Does::Waiting => Button::primary(ask()).enabled(false),
        Does::Asked => Button::ghost(t!("chat.invite_asked")).enabled(false),
        Does::Open(_) => Button::ghost(t!("chat.invite_open")),
    };
    let resp = button.wide().show(ui);
    crate::smoke::target(|| format!("convite:{}", s.name), resp.rect);
    // A private server: someone there decides.
    let resp = if s.private && matches!(does, Does::Ask | Does::Asked | Does::Waiting) {
        resp.on_hover_text(t!("modal.sent_requests_sub"))
    } else {
        resp
    };
    if resp.clicked() {
        match does {
            Does::Join | Does::Ask => {
                let link = link.to_owned();
                acts.later(move |c| c.join_invite(&link));
            }
            Does::Open(sid) => acts.later(move |c| {
                c.go_to(View::Server {
                    server: sid,
                    channel: None,
                })
            }),
            Does::Waiting | Does::Asked => {}
        }
    }
}

/// How many are online, and how many are in it.
fn counts(ui: &mut Ui, online: usize, members: usize) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        dot(ui, ONLINE);
        small(ui, &tf!("server.online_n", n = online));
        ui.add_space(6.0);
        dot(ui, FAINT());
        let text = match members {
            1 => t!("server.members_one").to_owned(),
            n => tf!("server.members_n", n = n),
        };
        small(ui, &text);
    });
}

fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

fn small(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::small()).color(MUTED()));
}

/// Where the server's picture goes, while it is not known: a "?" for an
/// invite that is gone.
fn placeholder(ui: &Ui, rect: Rect, gone: bool) {
    ui.painter()
        .rect_filled(rect, CornerRadius::same(14), BG3());
    if gone {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "?",
            theme::bold(20.0),
            MUTED(),
        );
    }
}
