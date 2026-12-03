//! The sound of a shared screen: Windows only (process loopback). On the
//! phone nothing is shared with the screen yet.

use super::sources::Source;

#[allow(dead_code)]
pub const TEST_ENV: &str = "BABUTELA_TESTE_SOM_DE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Target {
    AllBut(u32),
    Only(u32),
}

impl Target {
    pub fn of(_source: Source) -> Option<Target> {
        None
    }
}

pub struct Loopback;

impl Loopback {
    pub fn failure(&self) -> Option<&str> {
        None
    }
}

pub fn start(
    _target: Target,
    _sound: impl FnMut(&[f32]) + Send + 'static,
) -> Result<Loopback, String> {
    Err("sem som da tela no Android".into())
}
