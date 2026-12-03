//! Updates: on Windows the app downloads and runs the signed installer. On
//! the phone a new APK is installed the way Android installs apps, so the
//! app never updates itself here (yet): nothing is ever pending.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::net::Progress;
use crate::shell::Shell;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pending {
    pub version: String,
}

pub const MAX_TRIES: u32 = 2;

pub const CHECK_EVERY: Duration = Duration::from_secs(4 * 3600);

#[allow(dead_code)]
pub enum Outcome {
    Ready { version: String, tries: u32 },
    None,
    Busy,
}

pub fn dir(shell: &Shell) -> PathBuf {
    shell.path("updates")
}

pub fn pending(_dir: &Path) -> Option<Pending> {
    None
}

pub fn cleanup(_dir: &Path) {}

pub fn automatic() -> bool {
    false
}

pub fn hold_back(_p: &Pending, _server: &str) -> Option<&'static str> {
    None
}

pub fn apply(_dir: &Path, _p: Pending, _window: bool) -> bool {
    false
}

pub async fn fetch(
    _shell: &Shell,
    _http: &reqwest::Client,
    _base: &str,
    _progress: &Progress,
    _found: impl FnOnce(&str),
    _record: &crate::e2e::E2e,
) -> Result<Outcome, String> {
    Ok(Outcome::None)
}
