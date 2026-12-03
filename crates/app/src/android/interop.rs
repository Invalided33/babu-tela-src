//! Pictures shared with egui's device on the card: Windows only (Direct3D
//! 12). On the phone every picture comes through memory.

use eframe::egui_wgpu::RenderState;
use egui::load::SizedTexture;

#[allow(dead_code)]
pub const RING: usize = 3;

pub fn install(_render: Option<&RenderState>) {}

/// Never made on Android.
pub enum Frame {}

#[derive(Default)]
pub struct Tile {
    _never: Option<Frame>,
}

impl Tile {
    pub fn put(&mut self, frame: Frame) {
        match frame {}
    }

    pub fn frame(&mut self, _frame_nr: u64) -> Option<SizedTexture> {
        None
    }

    pub fn free(self) {}
}
