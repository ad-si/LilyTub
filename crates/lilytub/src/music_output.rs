//! The result of interpreting a score for one output definition: a
//! `Performance` (MIDI) or a `Paper_score` (layout)
//! (lily/music-output.cc).

use lilytub_scheme::{Object, R, Value, prim};

use crate::midi::performance::Performance;

/// The common base class of the two kinds of output.
pub trait MusicOutput: Object {
    /// The upstream class name, e.g. `Performance`.
    fn class_name(&self) -> &'static str;
    /// Finishes the output after the music has been translated.
    fn process(&self) -> R<()> {
        Ok(())
    }
}

/// `unsmob<Music_output>`.
pub fn as_music_output(v: Value) -> Option<&'static dyn MusicOutput> {
    if let Some(p) = v.downcast::<Performance>() {
        return Some(p);
    }
    v.downcast::<crate::paper_score::PaperScore>().map(|p| p as &dyn MusicOutput)
}

/// Processes `v` if it is a music output.
pub fn process(v: Value) -> R<()> {
    match as_music_output(v) {
        Some(out) => out.process(),
        None => Ok(()),
    }
}

pub(crate) fn init() {
    prim!("ly:music-output?", 1, 0, false, |a| Ok(Value::bool(as_music_output(a[0]).is_some())));
}
