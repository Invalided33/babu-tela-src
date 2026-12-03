//! The tray icon is Windows'. On the phone the app's own icon is in the
//! launcher and the unread count goes with the notifications.

use std::sync::LazyLock;

use crate::core::TrayAction;

pub const APP_ICON: &[u8] = include_bytes!("../../../../build/appicon.png");

/// The app icon as RGBA, decoded once.
#[allow(dead_code)]
pub static APP_RGBA: LazyLock<Option<(Vec<u8>, usize, usize)>> = LazyLock::new(|| {
    let img = image::load_from_memory(APP_ICON).ok()?.into_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    Some((img.into_raw(), w, h))
});

pub fn start(_on: impl Fn(TrayAction) + Send + Sync + 'static) -> Result<(), String> {
    Ok(())
}

pub fn set_badge(_n: u32) {}

pub fn remove() {}

/// No tray to hide in: closing goes back to Android, which keeps the app.
pub fn present() -> bool {
    false
}
