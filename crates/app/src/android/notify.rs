//! Notifications on the phone: Android's own (android/mod.rs posts them
//! through the activity's Java side). A tap opens the app on the
//! conversation it is about.

use std::sync::{Mutex, OnceLock};

use crate::shell::Shell;

type OnClick = Box<dyn Fn(String) + Send + Sync>;

static ON_CLICK: OnceLock<Mutex<Option<OnClick>>> = OnceLock::new();

pub fn launched_by_toast() -> bool {
    false
}

/// What a tap on a notification hands back reaches `on_click`.
pub fn start(_shell: &Shell, on_click: impl Fn(String) + Send + Sync + 'static) {
    let slot = ON_CLICK.get_or_init(|| Mutex::new(None));
    *slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(on_click));
    // A tap that started the app.
    if let Some(launch) = crate::android::take_launch() {
        clicked(launch);
    }
}

/// A notification was tapped (android/mod.rs, from the activity's intent).
pub fn clicked(launch: String) {
    if let Some(slot) = ON_CLICK.get()
        && let Some(f) = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
    {
        f(launch);
    }
}

pub fn show(
    title: &str,
    body: &str,
    launch: &str,
    _on_click: impl Fn(String) + Send + 'static,
) -> Result<(), String> {
    let title: String = title.chars().take(80).collect();
    let body: String = body.chars().take(240).collect();
    crate::android::notify(&title, &body, launch)
}

#[allow(dead_code)]
pub fn click_like_windows(_launch: &str) -> Result<(), String> {
    Err("só no Windows".into())
}

#[allow(dead_code)]
pub fn round_trip(_title: &str, _launch: &str) -> Result<Vec<String>, String> {
    Err("só no Windows".into())
}
