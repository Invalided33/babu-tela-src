//! The strokes over my own shared screen: windows Windows leaves out of the
//! capture. The phone shares no screen yet, so there is nothing to draw
//! over.

use std::sync::Arc;

use serde_json::Value;

use super::{Ink, Page};
use crate::voice::sources::Source;

pub struct Overlay;

impl Overlay {
    pub fn start(_ink: Arc<Ink>, _source: Source, _page: Page) -> Option<Overlay> {
        None
    }

    pub fn report(&self) -> Value {
        Value::Null
    }
}
