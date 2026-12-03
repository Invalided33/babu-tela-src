//! `open::that` and `open::that_detached` on Android: the activity
//! (MainActivity.openUri, in the APK's Java side) opens an address in the
//! browser, or a file in the app that takes its type.
//!
//! The activity comes from the app (`set_activity`, at start): ndk-context
//! holds the Application, which has none of MainActivity's methods.

use std::ffi::{OsStr, c_void};
use std::io;
use std::sync::OnceLock;

use jni::objects::{JObject, JValue};
use jni::{Env, JavaVM, jni_sig, jni_str};

/// The VM and the activity (a global reference), as the app reads them now.
pub type Source = fn() -> (*mut c_void, *mut c_void);

static SOURCE: OnceLock<Source> = OnceLock::new();

/// Where the activity is found (android-activity's AndroidApp, in the app).
pub fn set_activity(source: Source) {
    let _ = SOURCE.set(source);
}

/// Runs `f` with the activity, on this thread attached to the VM; an
/// exception it leaves is cleared.
pub fn with_activity<T>(
    f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<T>,
) -> io::Result<T> {
    let source = SOURCE
        .get()
        .ok_or_else(|| io::Error::other("a activity ainda não está pronta"))?;
    let (vm, activity) = source();
    // SAFETY: the VM and the global reference to the activity android-activity
    // holds while the app runs.
    let vm = unsafe { JavaVM::from_raw(vm.cast()) };
    vm.attach_current_thread(|env| -> jni::errors::Result<T> {
        let obj = unsafe { JObject::from_raw(env, activity.cast()) };
        let r = f(env, &obj);
        // The reference is android-activity's, not ours to free.
        std::mem::forget(obj);
        if r.is_err() && env.exception_check() {
            env.exception_clear();
        }
        r
    })
    .map_err(|e| io::Error::other(e.to_string()))
}

pub fn that(path: impl AsRef<OsStr>) -> io::Result<()> {
    let what = path.as_ref().to_string_lossy().into_owned();
    with_activity(|env, activity| {
        let s = env.new_string(&what)?;
        env.call_method(
            activity,
            jni_str!("openUri"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&s)],
        )
        .map(|_| ())
    })
}

pub fn that_detached(path: impl AsRef<OsStr>) -> io::Result<()> {
    that(path)
}
