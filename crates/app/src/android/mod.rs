//! The app on Android: the entry point Android calls (`android_main`, in
//! main.rs), the folders, the log, and what only the activity's Java side
//! can do (MainActivity in the APK: notifications, the clipboard, the
//! intent that opened the app), reached through JNI.
//!
//! The interface is the same egui as on Windows, drawn by wgpu through
//! Vulkan: no WebView anywhere.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use android_activity::AndroidApp;
use jni::objects::{JObject, JString, JValue};
use jni::{Env, JavaVM, jni_sig, jni_str};

static APP: OnceLock<AndroidApp> = OnceLock::new();
static FRONT: AtomicBool = AtomicBool::new(true);
/// The interface, to wake it from Java's threads.
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// First thing in `android_main`: the folders the Windows code finds in its
/// environment (%APPDATA%, %LOCALAPPDATA%, %TEMP%) become the app's private
/// ones, and what it prints goes to logcat.
pub fn init(app: &AndroidApp) {
    to_logcat();
    let data = app
        .internal_data_path()
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp/babutela"));
    let cache = data.join("cache");
    let _ = std::fs::create_dir_all(&cache);
    // SAFETY: set before any other thread of the app starts.
    unsafe {
        std::env::set_var("APPDATA", &data);
        std::env::set_var("LOCALAPPDATA", &data);
        std::env::set_var("USERPROFILE", &data);
        std::env::set_var("HOME", &data);
        std::env::set_var("TMPDIR", &cache);
    }
    let _ = APP.set(app.clone());
    // The shims for the `open` and `rfd` crates call the activity's Java side.
    open::set_activity(|| match APP.get() {
        Some(app) => (app.vm_as_ptr(), app.activity_as_ptr()),
        None => (std::ptr::null_mut(), std::ptr::null_mut()),
    });
}

#[allow(dead_code)]
pub fn app() -> Option<&'static AndroidApp> {
    APP.get()
}

/// Whether the app is on screen (main.rs follows the window's focus).
pub fn in_front() -> bool {
    FRONT.load(Ordering::Relaxed)
}

/// Whether Android gave the app a surface to draw on: it has none in the
/// background.
pub fn has_window() -> bool {
    APP.get().is_some_and(|app| app.native_window().is_some())
}

pub fn set_front(front: bool) {
    FRONT.store(front, Ordering::Relaxed);
}

// ---------------------------------------------------------------- logcat

/// stdout and stderr (where `logln!` writes) go to logcat, a line at a
/// time, under the tag "babutela": Android throws them away otherwise.
fn to_logcat() {
    use std::io::{BufRead, BufReader};
    use std::os::fd::FromRawFd;

    unsafe extern "C" {
        fn pipe(fds: *mut i32) -> i32;
        fn dup2(old: i32, new: i32) -> i32;
    }
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(
            prio: i32,
            tag: *const std::ffi::c_char,
            text: *const std::ffi::c_char,
        ) -> i32;
    }
    let mut fds = [0i32; 2];
    // SAFETY: plain POSIX calls on descriptors this process owns.
    unsafe {
        if pipe(fds.as_mut_ptr()) != 0 {
            return;
        }
        dup2(fds[1], 1);
        dup2(fds[1], 2);
    }
    // SAFETY: the read end was just made, and only this thread uses it.
    let read = unsafe { std::fs::File::from_raw_fd(fds[0]) };
    let _ = std::thread::Builder::new()
        .name("logcat".into())
        .spawn(move || {
            let tag = c"babutela";
            for line in BufReader::new(read).lines() {
                let Ok(line) = line else { break };
                let Ok(text) = std::ffi::CString::new(line) else {
                    continue;
                };
                // 4 = ANDROID_LOG_INFO.
                // SAFETY: two NUL-terminated strings that outlive the call.
                unsafe { __android_log_write(4, tag.as_ptr(), text.as_ptr()) };
            }
        });
}

// ---------------------------------------------------------------- the activity

/// Runs `f` with the activity, on this thread attached to the VM. A Java
/// exception is cleared and comes back as None.
fn with_activity<T>(f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<T>) -> Option<T> {
    let app = APP.get()?;
    // SAFETY: the VM and the activity android-activity holds for as long as
    // the process runs.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let result = vm.attach_current_thread(|env| -> jni::errors::Result<Option<T>> {
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
        let r = f(env, &activity);
        std::mem::forget(activity);
        match r {
            Ok(v) => Ok(Some(v)),
            Err(e) => {
                if env.exception_check() {
                    env.exception_describe();
                    env.exception_clear();
                }
                crate::logln!("android: {e}");
                Ok(None)
            }
        }
    });
    result.ok().flatten()
}

/// A String the activity hands back from a method without arguments.
fn string_from(name: &'static jni::strings::JNIStr) -> Option<String> {
    with_activity(|env, activity| {
        let v = env.call_method(activity, name, jni_sig!("()Ljava/lang/String;"), &[])?;
        let obj = v.l()?;
        if obj.is_null() {
            return Ok(String::new());
        }
        let s = env.cast_local::<JString>(obj)?;
        s.try_to_string(env)
    })
    .filter(|s| !s.is_empty())
}

/// The text on the clipboard.
pub fn clipboard_text() -> Option<String> {
    string_from(jni_str!("clipboardText"))
}

/// Puts text on the clipboard (egui's copy).
pub fn set_clipboard_text(text: &str) {
    with_activity(|env, activity| {
        let s = env.new_string(text)?;
        env.call_method(
            activity,
            jni_str!("setClipboardText"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&s)],
        )?;
        Ok(())
    });
}

/// What the notification that opened the app was about, once.
pub fn take_launch() -> Option<String> {
    string_from(jni_str!("takeLaunch"))
}

/// Where Firebase reaches this phone (its token), once it has one; None in
/// an APK made without Firebase's settings (MainActivity.pushToken).
pub fn push_token() -> Option<String> {
    string_from(jni_str!("pushToken"))
}

/// This install's versionCode (update.rs).
pub fn app_version_code() -> Option<u64> {
    with_activity(|env, activity| {
        let v = env.call_method(activity, jni_str!("appVersionCode"), jni_sig!("()J"), &[])?;
        v.j()
    })
    .and_then(|c| u64::try_from(c).ok())
}

/// Hands a downloaded APK to Android's installer (MainActivity.installApk):
/// whether it took it.
pub fn install_apk(path: &Path) -> bool {
    with_activity(|env, activity| {
        let p = env.new_string(path.to_string_lossy())?;
        let v = env.call_method(
            activity,
            jni_str!("installApk"),
            jni_sig!("(Ljava/lang/String;)Z"),
            &[JValue::Object(&p)],
        )?;
        v.z()
    })
    .unwrap_or(false)
}

/// The app's Download folder in the shared storage.
pub fn downloads_dir() -> Option<PathBuf> {
    string_from(jni_str!("downloadsDir")).map(PathBuf::from)
}

/// Shows a notification; a tap brings `launch` back (notify.rs).
pub fn notify(title: &str, body: &str, launch: &str) -> Result<(), String> {
    with_activity(|env, activity| {
        let (t, b, l) = (
            env.new_string(title)?,
            env.new_string(body)?,
            env.new_string(launch)?,
        );
        env.call_method(
            activity,
            jni_str!("showNotification"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
            &[JValue::Object(&t), JValue::Object(&b), JValue::Object(&l)],
        )?;
        Ok(())
    })
    .ok_or_else(|| "a notificação não saiu".to_owned())
}

/// Called by MainActivity when a notification is tapped while the app runs.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_babutela_app_MainActivity_notificationTapped<'local>(
    mut unowned: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    launch: JString<'local>,
) {
    unowned
        .with_env(|env| -> jni::errors::Result<()> {
            let launch = launch.try_to_string(env)?;
            crate::notify::clicked(launch);
            Ok(())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

// ---------------------------------------------------------------- the keyboard

/// How the on-screen keyboard behaves: plain text, no word suggestions
/// (a word being composed would stay out of the field until it ends), and
/// Enter as a key, which sends a message the way it does on the PC.
pub fn setup_keyboard(ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
    use android_activity::input::{ImeOptions, InputType, TextInputAction};
    let Some(app) = APP.get() else { return };
    app.set_ime_editor_info(
        InputType::TYPE_CLASS_TEXT
            | InputType::TYPE_TEXT_FLAG_NO_SUGGESTIONS
            | InputType::TYPE_TEXT_FLAG_MULTI_LINE,
        TextInputAction::None,
        // IMG_ is how android-activity spells IME_FLAG_NO_EXTRACT_UI.
        ImeOptions::IME_FLAG_NO_FULLSCREEN | ImeOptions::IMG_FLAG_NO_EXTRACT_UI,
    );
}

/// A tap on a text field brings the keyboard up, each time: winit only asks
/// for it when a field gains the focus, so one closed with back (the field
/// still focused) would never come back otherwise. Every frame.
pub fn keyboard_follow(ctx: &egui::Context) {
    let tapped = ctx.input(|i| i.pointer.any_released());
    if tapped && ctx.text_edit_focused() {
        if let Some(app) = APP.get() {
            // false: an explicit request, which the system does not drop.
            app.show_soft_input(false);
        }
    }
}

/// What the on-screen keyboard typed since the last frame, as egui's
/// events. GameActivity keeps it in its own text field, which winit never
/// reads: it is taken from there and the field emptied, so each frame only
/// sees the new characters. A new line is the Enter key.
pub fn typed(events: &mut Vec<egui::Event>) {
    use android_activity::input::{TextInputState, TextSpan};
    let Some(app) = APP.get() else { return };
    let state = app.text_input_state();
    if state.text.is_empty() {
        return;
    }
    app.set_text_input_state(TextInputState {
        text: String::new(),
        selection: TextSpan { start: 0, end: 0 },
        compose_region: None,
    });
    for (i, part) in state.text.split('\n').enumerate() {
        if i > 0 {
            for pressed in [true, false] {
                events.push(egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
        if !part.is_empty() {
            events.push(egui::Event::Text(part.to_owned()));
        }
    }
}

// ---------------------------------------------------------------- certificates

/// The certificate authorities Android trusts, from its own store (the
/// Conscrypt module's, updated with the system, or the older folder),
/// read once.
pub fn system_roots() -> Vec<reqwest::Certificate> {
    static ROOTS: OnceLock<Vec<reqwest::Certificate>> = OnceLock::new();
    ROOTS
        .get_or_init(|| {
            let mut roots = Vec::new();
            for dir in [
                "/apex/com.android.conscrypt/cacerts",
                "/system/etc/security/cacerts",
            ] {
                let Ok(entries) = std::fs::read_dir(dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    if let Ok(pem) = std::fs::read(entry.path())
                        && let Ok(cert) = reqwest::Certificate::from_pem(&pem)
                    {
                        roots.push(cert);
                    }
                }
                if !roots.is_empty() {
                    break;
                }
            }
            crate::logln!("certificados do sistema: {}", roots.len());
            roots
        })
        .clone()
}

// ---------------------------------------------------------------- the phone's screen

static BACK: AtomicBool = AtomicBool::new(false);

/// Android's back (the gesture or the button), once per press.
pub fn take_back() -> bool {
    BACK.swap(false, Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_babutela_app_MainActivity_backPressed<'local>(
    _env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
) {
    BACK.store(true, Ordering::Relaxed);
    // A frame to read it.
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// Sends the app to the background (back at its first screen).
pub fn to_back() {
    with_activity(|env, activity| {
        env.call_method(activity, jni_str!("toBack"), jni_sig!("()V"), &[])?;
        Ok(())
    });
}

/// What the status bar, the navigation bar and the keyboard cover, in
/// pixels: top, bottom, left, right.
pub fn safe_insets() -> [f32; 4] {
    with_activity(|env, activity| {
        let v = env.call_method(activity, jni_str!("safeInsets"), jni_sig!("()[I"), &[])?;
        let arr = env.cast_local::<jni::objects::JIntArray>(v.l()?)?;
        let mut out = [0i32; 4];
        arr.get_region(env, 0, &mut out)?;
        Ok(out.map(|v| v as f32))
    })
    .unwrap_or_default()
}
