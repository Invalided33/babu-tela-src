//! `rfd::FileDialog` on Android.
//!
//! Picking: the activity starts Android's document picker
//! (MainActivity.pickFiles); it copies what the person chose into the
//! app's cache, where the app can read it as a plain file, and hands the
//! paths back through `filesPicked`. The thread that asked waits for them.
//!
//! Saving: no dialog. The file goes to the app's Download folder
//! (Android/data/<app>/files/Download, which the Files app shows), under the
//! name offered, numbered when that name is taken.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, PoisonError};

use jni::objects::{JObject, JObjectArray, JString, JValue};
use jni::{Env, jni_sig, jni_str};

/// Who waits for the picker's answer (one picker at a time).
static WAITING: Mutex<Option<Sender<Vec<PathBuf>>>> = Mutex::new(None);

#[derive(Default, Clone)]
pub struct FileDialog {
    name: Option<String>,
    extensions: Vec<String>,
}

impl FileDialog {
    pub fn new() -> FileDialog {
        FileDialog::default()
    }

    pub fn set_title(self, _title: impl Into<String>) -> FileDialog {
        self
    }

    pub fn set_directory(self, _dir: impl AsRef<Path>) -> FileDialog {
        self
    }

    pub fn set_file_name(mut self, name: impl Into<String>) -> FileDialog {
        self.name = Some(name.into());
        self
    }

    pub fn add_filter(
        mut self,
        _name: impl Into<String>,
        extensions: &[impl ToString],
    ) -> FileDialog {
        self.extensions
            .extend(extensions.iter().map(|e| e.to_string().to_lowercase()));
        self
    }

    pub fn pick_file(self) -> Option<PathBuf> {
        self.pick(false).into_iter().next()
    }

    pub fn pick_files(self) -> Option<Vec<PathBuf>> {
        let files = self.pick(true);
        (!files.is_empty()).then_some(files)
    }

    pub fn save_file(self) -> Option<PathBuf> {
        let dir = downloads()?;
        let _ = std::fs::create_dir_all(&dir);
        let name = self.name.unwrap_or_else(|| "arquivo".into());
        let (stem, ext) = match name.rfind('.') {
            Some(i) if i > 0 => (name[..i].to_owned(), name[i..].to_owned()),
            _ => (name.clone(), String::new()),
        };
        let mut path = dir.join(&name);
        let mut n = 2;
        while path.exists() {
            path = dir.join(format!("{stem} ({n}){ext}"));
            n += 1;
        }
        Some(path)
    }

    fn pick(&self, many: bool) -> Vec<PathBuf> {
        let mimes = mime_types(&self.extensions);
        let (tx, rx) = channel();
        *WAITING.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
        let asked = with_activity(|env, activity| {
            let m = env.new_string(mimes.join(","))?;
            env.call_method(
                activity,
                jni_str!("pickFiles"),
                jni_sig!("(Ljava/lang/String;Z)V"),
                &[JValue::Object(&m), JValue::Bool(many)],
            )?;
            Ok(())
        });
        if asked.is_none() {
            return Vec::new();
        }
        rx.recv().unwrap_or_default()
    }
}

/// The camera (not rfd's: Android's only): the photo taken, or None when the
/// person backed out or refused the camera.
pub fn take_photo() -> Option<PathBuf> {
    let (tx, rx) = channel();
    *WAITING.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
    with_activity(|env, activity| {
        env.call_method(activity, jni_str!("takePhoto"), jni_sig!("()V"), &[])?;
        Ok(())
    })?;
    rx.recv().ok()?.into_iter().next()
}

/// What Android's picker filters by: the types of the extensions asked for
/// (anything, when none were).
fn mime_types(extensions: &[String]) -> Vec<&str> {
    let mut out: Vec<&str> = extensions
        .iter()
        .filter_map(|e| {
            Some(match e.as_str() {
                // A type itself ("image/*"): as it is.
                t if t.contains('/') => t,
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "gif" => "image/gif",
                "webp" => "image/webp",
                "pdf" => "application/pdf",
                "pptx" => {
                    "application/vnd.openxmlformats-officedocument.presentationml.presentation"
                }
                "ppsx" => "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
                _ => return None,
            })
        })
        .collect();
    out.dedup();
    if out.is_empty() {
        out.push("*/*");
    }
    out
}

fn downloads() -> Option<PathBuf> {
    with_activity(|env, activity| {
        let v = env.call_method(
            activity,
            jni_str!("downloadsDir"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?;
        let s = env.cast_local::<JString>(v.l()?)?;
        s.try_to_string(env)
    })
    .filter(|s| !s.is_empty())
    .map(PathBuf::from)
}

/// The activity (MainActivity), the one the app registered with the `open`
/// shim: ndk-context holds the Application, which has none of its methods.
fn with_activity<T>(f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<T>) -> Option<T> {
    open::with_activity(f).ok()
}

/// Called by MainActivity with what was picked (nothing, when the person
/// backed out): wakes the thread waiting in `pick`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_babutela_app_MainActivity_filesPicked<'local>(
    mut unowned: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    paths: JObjectArray<'local>,
) {
    let files = unowned
        .with_env(|env| -> jni::errors::Result<Vec<PathBuf>> {
            let mut out = Vec::new();
            for i in 0..paths.len(env)? {
                let item = paths.get_element(env, i)?;
                let s = env.cast_local::<JString>(item)?;
                out.push(PathBuf::from(s.try_to_string(env)?));
            }
            Ok(out)
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
    if let Some(tx) = WAITING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
    {
        let _ = tx.send(files);
    }
}
