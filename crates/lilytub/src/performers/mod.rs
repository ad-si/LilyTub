//! The performers: translators that turn stream events into audio
//! elements for MIDI output (lily/*-performer.cc).

use lilytub_scheme::{Value, number};

pub mod arpeggio_performer;
pub mod beam_performer;
pub mod control_track_performer;
pub mod drum_note_performer;
pub mod dynamic_performer;
pub mod key_performer;
pub mod lyric_performer;
pub mod mark_performer;
pub mod midi_cc_performer;
pub mod note_performer;
pub mod piano_pedal_performer;
pub mod slur_performer;
pub mod staff_performer;
pub mod tempo_performer;
pub mod tempo_word_performer;
pub mod tie_performer;
pub mod time_signature_performer;
pub mod voice_volume_performer;

/// `from_scm<int> (v, fallback)`: only an exact integer that fits counts.
fn int_or(v: Value, fallback: i32) -> i32 {
  if !number::is_exact_integer(v) {
    return fallback;
  }
  number::to_i64(v)
    .and_then(|n| i32::try_from(n).ok())
    .unwrap_or(fallback)
}

pub(crate) fn init() {
  arpeggio_performer::init();
  beam_performer::init();
  control_track_performer::init();
  drum_note_performer::init();
  dynamic_performer::init();
  key_performer::init();
  lyric_performer::init();
  mark_performer::init();
  midi_cc_performer::init();
  note_performer::init();
  piano_pedal_performer::init();
  slur_performer::init();
  staff_performer::init();
  tempo_performer::init();
  tempo_word_performer::init();
  tie_performer::init();
  time_signature_performer::init();
  voice_volume_performer::init();
}
