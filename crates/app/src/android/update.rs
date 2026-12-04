//! Updates on the phone. The APK goes to a GitHub release of the project
//! (the tag `android`, `cargo xtask android --publicar`): the APK and an
//! apk.json beside it, `{"version": "0.14.5", "build": 3, "file":
//! "Babu-Tela.apk", "sha256": "..."}`. The app looks at it when it starts
//! (behind the same screen the PC shows while it updates) and every few
//! hours, downloads a newer build, checks its SHA-256 and hands it to
//! Android's installer (MainActivity.installApk).
//!
//! What guards it is Android's own rule: an update must be signed with the
//! key the installed app was, which only the PC that publishes has
//! (~/.babutela/android.keystore). The first update asks the person once
//! (and, the first time, to let Babu Tela install apps); from then on
//! Android lets the app update itself without asking (Android 12 and later).
//!
//! The repository is the one the APK was built from (BABUTELA_APK_REPO,
//! which `cargo xtask android` sets from the git remote `origin`); an APK
//! built without it never updates itself.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::net::Progress;
use crate::shell::Shell;

/// "owner/repo" on GitHub.
const REPO: Option<&str> = option_env!("BABUTELA_APK_REPO");

/// The tag whose files are the newest APK.
const TAG: &str = "android";

/// What was downloaded and waits to be installed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub version: String,
    pub build: u64,
    pub sha256: String,
    /// Starts that offered to install it.
    pub tries: u32,
}

#[derive(Deserialize)]
struct Latest {
    version: String,
    build: u64,
    file: String,
    sha256: String,
}

/// A start offers the same update at most this many times: an update the
/// person keeps turning down never keeps the app from opening.
pub const MAX_TRIES: u32 = 2;

pub const CHECK_EVERY: Duration = Duration::from_secs(4 * 3600);

pub enum Outcome {
    Ready { version: String, tries: u32 },
    None,
    Busy,
}

const RECORD: &str = "atualizacao.json";
const APK: &str = "atualizacao.apk";

pub fn dir(shell: &Shell) -> PathBuf {
    shell.path("updates")
}

/// This install's build: the APK's versionCode is the version's number
/// times 1000, plus the build (crates/android/apk/app/build.gradle.kts).
fn installed_build() -> u64 {
    crate::android::app_version_code().map_or(0, |c| c % 1000)
}

fn installed_code() -> u64 {
    crate::android::app_version_code().unwrap_or(0)
}

/// versionCode of a version and build, the way the Gradle file makes it.
fn code(version: &str, build: u64) -> u64 {
    let mut parts = version.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    let (a, b, c) = (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    );
    (a * 10000 + b * 100 + c) * 1000 + build
}

pub fn pending(dir: &Path) -> Option<Pending> {
    let p: Pending = serde_json::from_slice(&std::fs::read(dir.join(RECORD)).ok()?).ok()?;
    // Installed already (the update went in): nothing waits.
    (code(&p.version, p.build) > installed_code() && dir.join(APK).exists()).then_some(p)
}

fn save(dir: &Path, p: &Pending) -> std::io::Result<()> {
    std::fs::write(dir.join(RECORD), serde_json::to_vec(p).unwrap_or_default())
}

/// What an update that went in left behind.
pub fn cleanup(dir: &Path) {
    if pending(dir).is_none() {
        let _ = std::fs::remove_file(dir.join(RECORD));
        let _ = std::fs::remove_file(dir.join(APK));
    }
}

/// The phone looks before opening, like the PC's installed copy, when the
/// APK knows where to look.
pub fn automatic() -> bool {
    REPO.is_some()
}

pub fn hold_back(_p: &Pending, _server: &str) -> Option<&'static str> {
    None
}

/// Hands the APK to Android's installer, checked again first. Whether it
/// went: Android takes it from there (and closes the app to replace it).
pub fn apply(dir: &Path, mut p: Pending, _window: bool) -> bool {
    let apk = dir.join(APK);
    match sha256_file(&apk) {
        Ok(sha) if sha.eq_ignore_ascii_case(&p.sha256) => {}
        _ => {
            let _ = std::fs::remove_file(&apk);
            let _ = std::fs::remove_file(dir.join(RECORD));
            return false;
        }
    }
    p.tries += 1;
    let _ = save(dir, &p);
    crate::logln!("atualização: instalando a {} ({})", p.version, p.build);
    crate::android::install_apk(&apk)
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hex::encode(hash.finalize()))
}

pub async fn fetch(
    shell: &Shell,
    http: &reqwest::Client,
    _base: &str,
    progress: &Progress,
    found: impl FnOnce(&str),
    _record: &crate::e2e::E2e,
) -> Result<Outcome, String> {
    use std::sync::atomic::Ordering;
    let Some(repo) = REPO else {
        return Ok(Outcome::None);
    };
    let Ok(_busy) = shell.update_op.try_lock() else {
        return Ok(Outcome::Busy);
    };
    let dir = dir(shell);
    let feed = format!("https://github.com/{repo}/releases/download/{TAG}/");
    let res = http
        .get(format!("{feed}apk.json"))
        .header("cache-control", "no-cache")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(Outcome::None);
    }
    if !res.status().is_success() {
        return Err(format!("resposta {}", res.status().as_u16()));
    }
    let info: Latest = match res.json().await {
        Ok(info @ Latest { .. })
            if !info.file.is_empty()
                && !info.file.contains('/')
                && info.sha256.len() == 64
                && info.sha256.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            info
        }
        _ => return Err("apk.json inválido".into()),
    };
    if code(&info.version, info.build) <= installed_code() {
        return Ok(Outcome::None);
    }
    if let Some(p) = pending(&dir)
        && p.version == info.version
        && p.build == info.build
        && p.sha256.eq_ignore_ascii_case(&info.sha256)
        && sha256_file(&dir.join(APK)).is_ok_and(|s| s.eq_ignore_ascii_case(&p.sha256))
    {
        return Ok(Outcome::Ready {
            version: p.version,
            tries: p.tries,
        });
    }
    found(&info.version);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let part = dir.join(format!("{APK}.part"));
    let mut bin = http
        .get(format!("{feed}{}", info.file))
        .timeout(Duration::from_secs(900))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if bin.status() != reqwest::StatusCode::OK {
        return Err(format!("download falhou ({})", bin.status().as_u16()));
    }
    progress.sent.store(0, Ordering::Relaxed);
    progress
        .total
        .store(bin.content_length().unwrap_or(0), Ordering::Relaxed);
    let mut file = tokio::fs::File::create(&part)
        .await
        .map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut ok = true;
    loop {
        match bin.chunk().await {
            Ok(Some(chunk)) => {
                hash.update(&chunk);
                progress
                    .sent
                    .fetch_add(chunk.len() as u64, Ordering::Relaxed);
                if file.write_all(&chunk).await.is_err() {
                    ok = false;
                    break;
                }
            }
            Ok(None) => break,
            Err(_) => {
                ok = false;
                break;
            }
        }
    }
    ok &= file.flush().await.is_ok();
    drop(file);
    let sha = hex::encode(hash.finalize());
    if !ok || !sha.eq_ignore_ascii_case(&info.sha256) {
        let _ = tokio::fs::remove_file(&part).await;
        return Err("o APK baixado não confere".into());
    }
    let apk = dir.join(APK);
    let _ = std::fs::remove_file(&apk);
    std::fs::rename(&part, &apk).map_err(|e| e.to_string())?;
    let p = Pending {
        version: info.version,
        build: info.build,
        sha256: sha,
        tries: 0,
    };
    save(&dir, &p).map_err(|e| e.to_string())?;
    crate::logln!(
        "atualização: {} ({}) baixada; esta é a {}",
        p.version,
        p.build,
        installed_build()
    );
    Ok(Outcome::Ready {
        version: p.version,
        tries: 0,
    })
}
