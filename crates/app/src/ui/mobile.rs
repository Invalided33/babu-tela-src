//! The phone's layout (Android), the way Discord's app does it: one screen
//! at a time instead of the PC's columns side by side.
//!
//! - The list: the servers' rail and, filling the rest, the channels of the
//!   server (or the conversations, at home), with my panel at the bottom.
//! - A conversation: a channel, a call or a direct conversation, the whole
//!   screen, with a back arrow in its header.
//! - The members, or the friends, each a screen of their own too.
//!
//! Choosing a channel or a conversation opens it; Android's back steps back
//! one screen, and from the list sends the app to the background. Nothing
//! is drawn under the status bar, the navigation bar or the keyboard.

use egui::{CentralPanel, Frame, Id, Margin, Panel, Ui};

use super::{Acts, friends, members, sidebar, widgets};
use crate::core::{Core, View};
use crate::icons::Icon;
use crate::theme::*;

/// Whether the interface is the phone's.
pub fn on() -> bool {
    cfg!(target_os = "android")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    List,
    Chat,
    Members,
    Friends,
}

fn id() -> Id {
    Id::unique("celular-tela")
}

pub fn screen(ctx: &egui::Context) -> Screen {
    ctx.data(|d| d.get_temp(id())).unwrap_or_default()
}

pub fn open(ctx: &egui::Context, screen: Screen) {
    ctx.data_mut(|d| d.insert_temp(id(), screen));
}

/// One step back: true when there was a screen to go back to.
pub fn back(ctx: &egui::Context) -> bool {
    let to = match screen(ctx) {
        Screen::List => return false,
        Screen::Members => Screen::Chat,
        Screen::Chat | Screen::Friends => Screen::List,
    };
    open(ctx, to);
    true
}

/// Opens the conversation (or call) just chosen, even when it was the one
/// already chosen (`follow` only sees a choice that changes the view).
pub fn open_chat(ctx: &egui::Context) {
    if on() {
        open(ctx, Screen::Chat);
    }
}

/// The screen less what the system's bars and the keyboard cover: where a
/// dialog or a page over the app goes.
pub fn safe_rect(ctx: &egui::Context) -> egui::Rect {
    let screen = ctx.content_rect();
    #[cfg(target_os = "android")]
    let screen = {
        let ppp = ctx.pixels_per_point();
        let [top, bottom, left, right] = crate::android::safe_insets().map(|px| px / ppp);
        egui::Rect::from_min_max(
            screen.min + egui::vec2(left, top),
            screen.max - egui::vec2(right, bottom),
        )
    };
    screen
}

/// The pages over the app (my settings, a server's) show on the phone first
/// the list of their sections, then the one tapped: whether that one is open.
pub fn page_section(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(Id::unique("celular-pagina-secao")))
        .unwrap_or(false)
}

pub fn set_page_section(ctx: &egui::Context, open: bool) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("celular-pagina-secao"), open));
}

/// Back on such a page: from a section to the list (true), or nothing left
/// to step back through (false: the page closes).
pub fn page_back(ctx: &egui::Context) -> bool {
    let open = page_section(ctx);
    if open {
        set_page_section(ctx, false);
    }
    open
}

/// The top of such a page: the way back and the title. Gives the rect left
/// under it.
pub fn page_head(ui: &mut Ui, rect: egui::Rect, title: &str) -> (egui::Rect, bool) {
    let head = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), 56.0));
    ui.painter()
        .rect_filled(head, egui::CornerRadius::ZERO, BG1());
    ui.painter()
        .hline(head.x_range(), head.bottom(), egui::Stroke::new(1.0, BG0()));
    let mut bar = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(head.shrink2(egui::vec2(8.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    bar.spacing_mut().item_spacing.x = 8.0;
    let back = widgets::icon_button(
        &mut bar,
        Icon::Left,
        40.0,
        widgets::Ib::Bare,
        crate::t!("common.close"),
    )
    .clicked();
    bar.add(egui::Label::new(egui::RichText::new(title).font(bold(17.0)).color(TEXT())).truncate());
    let below = egui::Rect::from_min_max(egui::pos2(rect.left(), head.bottom() + 1.0), rect.max);
    (below, back)
}

fn attach_id() -> Id {
    Id::unique("celular-anexar")
}

/// Whether the sheet asking what to attach is up.
pub fn attach_sheet_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(attach_id()))
        .unwrap_or(false)
}

pub fn set_attach_sheet(ctx: &egui::Context, open: bool) {
    ctx.data_mut(|d| d.insert_temp(attach_id(), open));
}

/// The clip in the composer, on the phone: a sheet up from the bottom asks
/// what goes (photos and videos, a photo taken now, any file) before
/// Android's picker opens.
pub fn attach_sheet(ctx: &egui::Context, acts: &mut Acts) {
    use crate::core::Pick;
    if !attach_sheet_open(ctx) {
        return;
    }
    if screen(ctx) != Screen::Chat {
        set_attach_sheet(ctx, false);
        return;
    }
    let safe = safe_rect(ctx);
    let id = Id::unique("celular-anexar-folha");
    let area = egui::Modal::default_area(id)
        .anchor(
            egui::Align2::LEFT_BOTTOM,
            safe.left_bottom() - ctx.content_rect().left_bottom(),
        )
        .default_width(safe.width());
    let mut chosen: Option<Pick> = None;
    let mut cancel = false;
    let modal = egui::Modal::new(id)
        .area(area)
        .backdrop_color(egui::Color32::from_black_alpha(140))
        .frame(
            Frame::new()
                .fill(BG1())
                .corner_radius(egui::CornerRadius {
                    nw: 18,
                    ne: 18,
                    sw: 0,
                    se: 0,
                })
                .inner_margin(Margin {
                    left: 16,
                    right: 16,
                    top: 10,
                    bottom: 16,
                }),
        )
        .show(ctx, |ui| {
            let width = safe.width() - 32.0;
            ui.set_width(width);
            // The grip at the top, the way a sheet shows it can go down.
            let (grip, _) = ui.allocate_exact_size(egui::vec2(width, 14.0), egui::Sense::hover());
            ui.painter().rect_filled(
                egui::Rect::from_center_size(grip.center(), egui::vec2(40.0, 4.0)),
                egui::CornerRadius::same(2),
                BG3(),
            );
            ui.label(
                egui::RichText::new(crate::t!("attach.title"))
                    .font(bold(17.0))
                    .color(TEXT()),
            );
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            for (icon, label, hint, pick) in [
                (
                    Icon::Image,
                    crate::t!("attach.media"),
                    crate::t!("attach.media_hint"),
                    Pick::Media,
                ),
                (
                    Icon::Camera,
                    crate::t!("attach.camera"),
                    crate::t!("attach.camera_hint"),
                    Pick::Camera,
                ),
                (
                    Icon::File,
                    crate::t!("attach.file"),
                    crate::t!("attach.file_hint"),
                    Pick::Attach,
                ),
            ] {
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(width, 64.0), egui::Sense::click());
                ui.painter().rect_filled(
                    rect,
                    egui::CornerRadius::same(RADIUS_MD),
                    if resp.is_pointer_button_down_on() {
                        BG3()
                    } else {
                        BG2()
                    },
                );
                // The icon in a round badge in the accent.
                let badge = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + 32.0, rect.center().y),
                    egui::vec2(40.0, 40.0),
                );
                ui.painter()
                    .circle_filled(badge.center(), 20.0, ACCENT().gamma_multiply(0.22));
                icon.image(20.0, ACCENT()).paint_at(
                    ui,
                    egui::Rect::from_center_size(badge.center(), egui::vec2(20.0, 20.0)),
                );
                let x = badge.right() + 14.0;
                ui.painter().text(
                    egui::pos2(x, rect.center().y - 9.0),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(15.5),
                    TEXT(),
                );
                ui.painter().text(
                    egui::pos2(x, rect.center().y + 11.0),
                    egui::Align2::LEFT_CENTER,
                    hint,
                    egui::FontId::proportional(12.5),
                    MUTED(),
                );
                if resp.clicked() {
                    chosen = Some(pick);
                }
            }
            ui.add_space(4.0);
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(width, 48.0), egui::Sense::click());
            ui.painter().rect_filled(
                rect,
                egui::CornerRadius::same(RADIUS_MD),
                if resp.is_pointer_button_down_on() {
                    BG3()
                } else {
                    BG2()
                },
            );
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                crate::t!("common.cancel"),
                egui::FontId::proportional(15.5),
                TEXT(),
            );
            cancel = resp.clicked();
        });
    if let Some(pick) = chosen {
        set_attach_sheet(ctx, false);
        acts.later(move |c| c.pick_files(pick));
    } else if cancel || modal.should_close() {
        set_attach_sheet(ctx, false);
    }
}

/// The back arrow at the start of a header, on the phone.
pub fn back_button(ui: &mut Ui) {
    if !on() || screen(ui.ctx()) == Screen::List {
        return;
    }
    if widgets::icon_button(ui, Icon::Left, 34.0, widgets::Ib::Bare, "Voltar").clicked() {
        back(ui.ctx());
    }
}

/// A channel or conversation chosen since the last frame opens on its own
/// screen; the members button opens theirs.
fn follow(ctx: &egui::Context, core: &mut Core) {
    let last_id = Id::unique("celular-ultima-vista");
    let last: Option<View> = ctx.data(|d| d.get_temp(last_id));
    if last != Some(core.view) {
        ctx.data_mut(|d| d.insert_temp(last_id, core.view));
        let chosen = match core.view {
            View::Home { channel } => channel.is_some(),
            View::Server { channel, .. } => channel.is_some(),
            View::None => false,
        };
        // The first view (the one the app opens on) stays behind the list,
        // and so do the members (shown by default on the PC).
        if last.is_none() {
            core.show_members = false;
        }
        if chosen && last.is_some() {
            open(ctx, Screen::Chat);
        }
    }
    if core.show_members {
        core.show_members = false;
        open(ctx, Screen::Members);
    }
}

/// The room the system takes at the edges, as empty bands in the
/// background's colour. Before anything else is laid out.
pub fn safe_area(ui: &mut Ui) {
    #[cfg(target_os = "android")]
    {
        let ppp = ui.ctx().pixels_per_point();
        let [top, bottom, left, right] = crate::android::safe_insets().map(|px| px / ppp);
        let band = |ui: &mut Ui, panel: Panel, size: f32| {
            if size > 0.5 {
                panel
                    .exact_size(size)
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(Frame::new().fill(BG0()))
                    .show(ui, |_| {});
            }
        };
        band(ui, Panel::top("celular-topo"), top);
        band(ui, Panel::bottom("celular-base"), bottom);
        band(ui, Panel::left("celular-esquerda"), left);
        band(ui, Panel::right("celular-direita"), right);
        crate::android::keyboard_follow(ui.ctx());
        // The keyboard slides in over a few frames after a tap: looked at
        // again while something is being typed.
        if ui.ctx().text_edit_focused() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(150));
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = ui;
}

/// The app's screens, on the phone (ui/mod.rs `app` on the PC).
pub fn app(
    ui: &mut Ui,
    core: &mut Core,
    acts: &mut Acts,
    content: impl FnOnce(&mut Ui, &mut Core, &mut Acts),
) {
    let ctx = ui.ctx().clone();
    follow(&ctx, core);
    match screen(&ctx) {
        Screen::List => {
            Panel::left("rail")
                .exact_size(RAIL_W)
                .resizable(false)
                .show_separator_line(false)
                .frame(
                    Frame::new()
                        .fill(BG0())
                        .inner_margin(Margin::symmetric(0, 10)),
                )
                .show(ui, |ui| sidebar::rail(ui, core, acts));
            CentralPanel::default()
                .frame(Frame::new().fill(BG1()))
                .show(ui, |ui| sidebar::sidebar(ui, core, acts));
        }
        Screen::Chat => {
            CentralPanel::default()
                .frame(Frame::new().fill(BG2()))
                .show(ui, |ui| content(ui, core, acts));
        }
        Screen::Members => {
            if core.current_server().is_none() {
                open(&ctx, Screen::Chat);
            }
            // (The header puts the back arrow in itself.)
            super::header(ui, "celular-membros-topo", |ui| {
                ui.label(
                    egui::RichText::new(crate::t!("chat.members_list"))
                        .font(bold(16.0))
                        .color(TEXT()),
                );
            });
            CentralPanel::default()
                .frame(Frame::new().fill(BG1()).inner_margin(Margin::same(8)))
                .show(ui, |ui| members::draw(ui, core, acts));
        }
        Screen::Friends => {
            CentralPanel::default()
                .frame(Frame::new().fill(BG2()))
                .show(ui, |ui| friends::draw(ui, core, acts));
        }
    }
}
