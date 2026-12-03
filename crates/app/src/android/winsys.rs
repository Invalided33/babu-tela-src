//! What winsys.rs does on Windows, on the phone. Most of it has no meaning
//! there (one running copy, the window to the front, start with Windows):
//! Android itself keeps one copy of the app and owns the window.

use std::io;
use std::path::Path;

pub use crate::filename::safe_file_name;

// ---------------------------------------------------------------- secrets

/// The login and small secrets. On Windows DPAPI ties them to the user; on
/// the phone they live in the app's private folder, which only this app
/// can read (Android's sandbox), so they are kept as they are.
pub fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
    Ok(data.to_vec())
}

pub fn unprotect(data: &[u8]) -> io::Result<Vec<u8>> {
    if data.is_empty() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(data.to_vec())
}

pub fn set_login_item(_enabled: bool, _minimized: bool) -> Result<(), String> {
    Ok(())
}

/// COM: nothing to start on Android.
pub struct Com;

impl Com {
    pub fn multithreaded() -> Result<Com, String> {
        Ok(Com)
    }
}

/// Windows' 1 ms timers; Android's are fine already.
pub struct FineTimers;

impl FineTimers {
    pub fn hold() -> FineTimers {
        FineTimers
    }
}

/// A yes/no question before the window exists: none on the phone, so the
/// safe answer.
pub fn ask(text: &str) -> bool {
    crate::logln!("pergunta sem janela: {text}");
    false
}

pub fn wait_for_exit(_pid: u32, _max: std::time::Duration) {}

pub fn alert(text: &str) {
    crate::logln!("aviso: {text}");
}

// ---------------------------------------------------------------- one copy

/// Android starts the activity once (singleTask): always the first.
pub struct Instance;

pub enum Start {
    First(Instance),
    #[allow(dead_code)]
    Second,
}

pub fn single_instance(_id: &str) -> Start {
    Start::First(Instance)
}

pub fn installer_running() -> bool {
    false
}

impl Instance {
    pub fn listen(self, _show: impl Fn() + Send + 'static, _quit: impl Fn() + Send + 'static) {}
}

// ---------------------------------------------------------------- the window

/// Whether the app is on screen: it is while Android lets it draw
/// (android/mod.rs follows the activity's state).
pub fn is_foreground(_hwnd: isize) -> bool {
    crate::android::in_front()
}

pub fn is_visible(_hwnd: isize) -> bool {
    crate::android::in_front()
}

#[allow(dead_code)]
pub fn is_maximized(_hwnd: isize) -> bool {
    true
}

#[allow(dead_code)]
pub fn geometry(_hwnd: isize) -> serde_json::Value {
    serde_json::Value::Null
}

pub fn bring_to_front(_hwnd: isize) {}

pub fn refresh_rate(_hwnd: Option<isize>) -> Option<u32> {
    None
}

#[allow(dead_code)]
pub fn memory_parts() -> serde_json::Value {
    serde_json::Value::Null
}

// ---------------------------------------------------------------- files

/// Where saved files go: the app's own folder in the shared storage
/// (Android/data/<app>/files/Download), which needs no permission and the
/// Files app shows.
pub fn downloads_dir() -> Option<std::path::PathBuf> {
    crate::android::downloads_dir()
}

/// The Mark of the Web is Windows'.
pub fn mark_from_internet(_path: &Path) {}

// ---------------------------------------------------------------- opening

/// Hands a link to the browser, or a file to the app for its type (on
/// Windows, ShellExecute): MainActivity.openUri, through the `open` crate
/// the phone's build puts in place of the real one.
pub fn shell_open(target: impl AsRef<std::ffi::OsStr>) -> io::Result<()> {
    open::that(target)
}
