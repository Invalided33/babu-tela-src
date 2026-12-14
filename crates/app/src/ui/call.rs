//! The calls of direct conversations (core/calls.rs): the button in the
//! conversation's header, the call over its messages while anyone is in it,
//! and the card of a call ringing here.

use egui::{
    Align, Align2, Area, CentralPanel, Color32, CornerRadius, Frame, Id, Layout, Margin, Order,
    Panel, Stroke, Ui, vec2,
};

use std::collections::HashMap;

use super::Acts;
use super::sidebar::STAGE_BUTTONS;
use super::stage::{self, Call};
use super::widgets::{self, Button, Ib};
use crate::core::{Core, View};
use crate::icons::{self, Icon};
use crate::model::Dm;
use crate::sounds::Cue;
use crate::theme::{self, *};
use crate::{t, tf};

/// How tall the call over a conversation starts, and the least it gets
/// (its lower edge drags).
const AREA_H: f32 = 300.0;
const AREA_MIN: f32 = 190.0;

/// What the messages keep under it, at least.
const MESSAGES_MIN: f32 = 220.0;

/// The card of a call ringing here.
const CARD_W: f32 = 300.0;

/// A choice on a call that rings, or that I am out of.
#[derive(Clone, Copy)]
enum Pick {
    Decline,
    Answer,
}

/// The button by "mensagens temporárias" in a direct conversation's
/// header: calls the other person (or answers them: lit while they are in
/// the call), or hangs up the call I am in there.
pub fn header_button(ui: &mut Ui, core: &Core, dm: &Dm, acts: &mut Acts) {
    let cid = dm.id;
    let joined = core.voice.channel_id() == Some(cid);
    let (icon, style, tip, target) = if joined {
        (Icon::Hang, Ib::Hang, t!("call.hang_up"), "desligar")
    } else if dm.other_in_call() {
        (Icon::Phone, Ib::On, t!("call.join"), "ligar")
    } else {
        (Icon::Phone, Ib::Bare, t!("call.start"), "ligar")
    };
    let resp = widgets::icon_button(ui, icon, 34.0, style, tip);
    crate::smoke::target(|| target.into(), resp.rect);
    if resp.clicked() {
        if joined {
            acts.later(|c| c.voice.leave(false, Cue::Leave));
        } else {
            acts.later(move |c| c.call_dm(cid));
        }
    }
}

/// The call of the conversation on screen, between its header and its
/// messages, while anyone is in it: everyone's tile (or the presentation),
/// who is called or calls, and the call's buttons.
pub fn area(ui: &mut Ui, core: &mut Core, acts: &mut Acts) {
    let Some(dm) = core.current_dm() else {
        return;
    };
    let call = Call::of_dm(dm);
    let other_in = dm.other_in_call();
    let joined = core.voice.channel_id() == Some(call.cid);
    if call.users.is_empty() && !joined {
        return;
    }
    let rings = core.calls.rings(call.cid);
    let max = (ui.available_height() - MESSAGES_MIN).max(AREA_MIN);
    Panel::top("dm-call")
        .resizable(true)
        .default_size(AREA_H.min(max))
        .size_range(AREA_MIN..=max)
        .show_separator_line(false)
        .frame(Frame::new().fill(BG0()).inner_margin(Margin::same(12)))
        .show(ui, |ui| {
            Panel::bottom("dm-call-bar")
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().inner_margin(Margin {
                    top: 10,
                    ..Margin::ZERO
                }))
                .show(ui, |ui| bar(ui, core, &call, joined, rings, acts));
            let status = if joined && !other_in {
                Some(tf!("call.calling", name = call.name))
            } else if !joined && rings {
                Some(tf!("call.ringing_here", name = call.name))
            } else if !joined {
                Some(tf!("call.waiting_here", name = call.name))
            } else {
                None
            };
            let (slides, _) = stage::presentation(ui, core, &call, joined);
            let wanted = CentralPanel::default()
                .frame(Frame::new())
                .show(ui, |ui| {
                    if let Some(text) = &status {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(text)
                                    .font(theme::bold(14.0))
                                    .color(TEXT()),
                            );
                        });
                        ui.add_space(8.0);
                    }
                    if call.users.is_empty() {
                        return HashMap::new();
                    }
                    stage::body(ui, core, &call, joined, slides.as_ref(), acts)
                })
                .inner;
            stage::follow(ui, core, &call, joined, slides.is_some(), wanted);
        });
}

/// Under the call: my buttons in it (the camera, the screen, drawing,
/// hanging up, fullscreen), or the way in.
fn bar(ui: &mut Ui, core: &Core, call: &Call, joined: bool, rings: bool, acts: &mut Acts) {
    let cid = call.cid;
    if joined {
        ui.vertical_centered(|ui| {
            let n = STAGE_BUTTONS.len() as f32 + 1.0;
            ui.allocate_ui_with_layout(
                vec2(n * 48.0 + (n - 1.0) * 10.0, 48.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    super::sidebar::voice_buttons(ui, core, acts, 48.0, STAGE_BUTTONS);
                    let full = widgets::icon_button_sized(
                        ui,
                        Icon::Expand,
                        48.0,
                        icons::LARGE,
                        Ib::Normal,
                        t!("stage.fullscreen"),
                    );
                    if full.clicked() {
                        stage::set_fullscreen(ui.ctx(), true);
                    }
                },
            );
        });
        return;
    }
    let mut buttons = Vec::new();
    if rings {
        buttons.push((Button::danger(t!("call.decline")), Pick::Decline));
        buttons.push((Button::primary(t!("call.answer")), Pick::Answer));
    } else {
        buttons.push((Button::primary(t!("call.join")), Pick::Answer));
    }
    match widgets::centered_buttons(ui, buttons) {
        Some(Pick::Decline) => acts.later(move |c| c.decline_call(cid)),
        Some(Pick::Answer) => acts.later(move |c| c.call_dm(cid)),
        None => {}
    }
}

/// The card of a call ringing here, at the top of the window wherever the
/// app is: who calls, "Recusar" and "Atender". Not over the conversation
/// itself, whose call has the same buttons.
pub fn incoming(ctx: &egui::Context, core: &Core, acts: &mut Acts) {
    let Some(cid) = core.calls.ringing() else {
        return;
    };
    let Some(dm) = core.dms.iter().find(|d| d.id == cid) else {
        return;
    };
    if core.view == (View::Home { channel: Some(cid) }) && !stage::is_fullscreen(ctx) {
        return;
    }
    Area::new(Id::unique("chamada-recebida"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_TOP, vec2(0.0, 52.0))
        .show(ctx, |ui| {
            Frame::new()
                .fill(BG1())
                .stroke(Stroke::new(1.0, BG4()))
                .corner_radius(CornerRadius::same(RADIUS_MD))
                .inner_margin(Margin::same(14))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 10],
                    blur: 30,
                    spread: 0,
                    color: Color32::from_black_alpha(0xa0),
                })
                .show(ui, |ui| {
                    ui.set_width(CARD_W);
                    let who = ui
                        .horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            widgets::avatar(ui, core, &dm.user, 44.0, false, BG1());
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                widgets::ellipsis(ui, dm.user.name(), theme::bold(15.0), TEXT());
                                ui.label(
                                    egui::RichText::new(t!("call.incoming"))
                                        .font(theme::small())
                                        .color(MUTED()),
                                );
                            });
                        })
                        .response;
                    crate::smoke::target(|| format!("chamada-de:{}", dm.user.name()), who.rect);
                    ui.add_space(12.0);
                    let buttons = vec![
                        (Button::danger(t!("call.decline")), Pick::Decline),
                        (Button::primary(t!("call.answer")), Pick::Answer),
                    ];
                    match widgets::centered_buttons(ui, buttons) {
                        Some(Pick::Decline) => acts.later(move |c| c.decline_call(cid)),
                        Some(Pick::Answer) => acts.later(move |c| c.answer_call(cid)),
                        None => {}
                    }
                });
        });
}
