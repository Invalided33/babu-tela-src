//! Desktop Duplication: Windows only.

use std::sync::atomic::AtomicBool;

pub static WANTED: AtomicBool = AtomicBool::new(false);

pub struct Duplication;
