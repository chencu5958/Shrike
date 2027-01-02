//! Any other OS: the Tuner has no media session to read.

use super::track::Track;
use crate::module::command::Command;

const MESSAGE: &str = "tuner: only the Windows SMTC is supported on this platform";

pub fn init() {}

pub fn snapshot() -> Result<(Track, Vec<Track>), String> {
    Err(MESSAGE.to_string())
}

pub fn apply(_command: &Command) -> Result<bool, String> {
    Err(MESSAGE.to_string())
}
