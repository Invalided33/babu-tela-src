//! What a call can show, on Android: the camera. Sharing the phone's screen
//! (MediaProjection) is not in yet, so the picker offers nothing else.

use crate::model::Video;

/// See the Windows version: tests only offer windows with this in the title.
#[allow(dead_code)]
pub const TEST_FILTER_ENV: &str = "BABUTELA_TESTE_COMPARTILHAR";

pub const THUMB_W: u32 = 320;
pub const THUMB_H: u32 = 180;

/// The same shape as on Windows, so the call code is one: `Monitor` and
/// `Window` never come up here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Source {
    Camera,
    Monitor(isize),
    Window(isize),
}

impl Source {
    pub fn kind(self) -> Video {
        match self {
            Source::Camera => Video::Camera,
            Source::Monitor(_) | Source::Window(_) => Video::Screen,
        }
    }

    pub fn main_screen() -> Option<Source> {
        None
    }

    pub fn exists(self) -> bool {
        matches!(self, Source::Camera)
    }
}

/// One thing the picker offers.
pub struct Choice {
    pub source: Source,
    pub title: String,
    pub detail: String,
    pub thumb: Option<egui::ColorImage>,
}

/// No screens or windows to offer on the phone yet.
pub fn list(_own: Option<isize>, _found: impl FnMut(Choice)) {}
