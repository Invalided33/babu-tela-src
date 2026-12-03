//! Capturing and encoding on the graphics card: Windows only (Graphics
//! Capture and Media Foundation). On the phone video goes through the
//! processor (video.rs).

use std::sync::atomic::AtomicBool;

pub static WANTED: AtomicBool = AtomicBool::new(false);

/// Never made here: `start` always fails, so the share goes through the
/// processor.
pub struct Zero;

impl Zero {
    pub fn failed(&self) -> bool {
        false
    }

    pub fn ended(&self) -> bool {
        false
    }
}

pub(super) fn start(
    _source: super::sources::Source,
    _copies: super::plan::Copies,
    _out: tokio::sync::mpsc::UnboundedSender<super::video::EncodedFrame>,
    _control: std::sync::Arc<super::video::LayerControl>,
    _preview: std::sync::Arc<super::video::VideoShared>,
    _me: i64,
) -> Result<Zero, String> {
    Err("sem codificador na placa no Android".into())
}
