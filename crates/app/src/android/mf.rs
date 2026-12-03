//! Videos in messages: on Windows, Media Foundation plays them. On the
//! phone they are not played inside the app yet (MediaCodec is next):
//! `run` answers that it could not open them, and the player says so.

use std::sync::Arc;
use std::sync::mpsc::Receiver;

use super::{Cmd, Shared};
use crate::sounds::Sounds;

pub fn run(
    _source: &str,
    _shared: &Arc<Shared>,
    _cmds: &Receiver<Cmd>,
    _sounds: &Arc<Sounds>,
) -> bool {
    false
}
