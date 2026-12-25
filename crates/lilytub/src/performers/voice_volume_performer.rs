//! Scales note velocities per voice from `Voice.midiExpression`: LilyTub's
//! own performer, not a port, which `ly/lilytub-playback.ly` adds to the
//! Voice context of `\midi` blocks for playback only.
//!
//! By default, `Staff_performer` and `Midi_control_change_performer` live on
//! `Staff`, so all voices on a shared staff share one MIDI channel and a
//! `Voice.midiExpression` change affects the whole staff.  This performer
//! reads `midiExpression` set locally on its `Voice` context (via `\set` or
//! `\with`) and scales each note's [`AudioNote::volume_scale`], while
//! `Midi_control_change_performer` skips emitting staff-wide CC 11 for
//! voice-scoped `midiExpression` changes.
//!
//! `Staff.midiExpression` and `Score.midiExpression` are left untouched so
//! they still emit channel CC 11 as usual.  If the user moved
//! `Staff_performer` into `Voice`, this performer steps aside so per-voice
//! channels and CC 11 work natively.

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, number, sym};

use crate::context::Context;
use crate::midi::audio::{AudioElementRef, AudioItemRef};
use crate::performer::AudioElementInfo;
use crate::translator::{
  Translator, TranslatorImpl, add_own_translator, static_translator_description,
};

use super::staff_performer::StaffPerformer;

pub struct VoiceVolumePerformer {
  /// Last valid `Voice.midiExpression` seen in this voice, kept across
  /// out-of-range assignments and reset to 1.0 when unset.
  scale: Cell<f64>,
}

impl VoiceVolumePerformer {
  fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
    Ok(Box::new(VoiceVolumePerformer {
      scale: Cell::new(1.0),
    }))
  }
}

/// Whether `context` itself owns a translator of type `T`.
fn has_performer<T: 'static>(context: &'static Context) -> bool {
  let Some(group) = context.implementation() else {
    return false;
  };
  group
    .translators_iter()
    .any(|tr| tr.implementation().as_any().is::<T>())
}

/// Whether `context` scales note velocities per voice rather than relying on
/// its own `Staff_performer` channel.
fn scales_voice_volume(context: &'static Context) -> bool {
  has_performer::<VoiceVolumePerformer>(context)
    && !has_performer::<StaffPerformer>(context)
}

/// Whether a descendant context below `context` handles this valid
/// `midiExpression` value per voice instead of via staff-wide CC 11.
pub(crate) fn handled_by_voice_below(
  context: &'static Context,
  value: Value,
) -> bool {
  if !number::to_f64(value).is_some_and(|v| (0.0..=1.0).contains(&v)) {
    return false;
  }
  context.children_iter().any(|child| {
    (scales_voice_volume(child)
      && child.here_defined(sym!("midiExpression")) == Some(value))
      || handled_by_voice_below(child, value)
  })
}

impl TranslatorImpl for VoiceVolumePerformer {
  fn class_name(&self) -> &'static str {
    "Voice_volume_performer"
  }
  fn as_any(&self) -> &dyn Any {
    self
  }
  fn is_layout(&self) -> bool {
    false
  }
  fn is_performer(&self) -> bool {
    true
  }

  fn acknowledge_audio_element(
    &self,
    tr: &'static Translator,
    info: AudioElementInfo,
  ) -> R<()> {
    let AudioElementRef::Item(AudioItemRef::Note(note)) = info.elem else {
      return Ok(());
    };
    let context = tr.context();
    if !scales_voice_volume(context) {
      return Ok(());
    }
    match context.here_defined(sym!("midiExpression")) {
      None => self.scale.set(1.0),
      Some(val) => {
        if let Some(expr) =
          number::to_f64(val).filter(|v| (0.0..=1.0).contains(v))
        {
          self.scale.set(expr);
        }
      }
    }
    let scale = self.scale.get();
    if scale != 1.0 {
      note.volume_scale.set(scale);
    }
    Ok(())
  }
}

pub(crate) fn init() {
  add_own_translator(
    "Voice_volume_performer",
    static_translator_description(
      "",
      "Scale note velocities per voice from @code{Voice.midiExpression}.  \
       LilyTub's own, for playback.",
      Value::NIL,
      "midiExpression",
      "",
    ),
    VoiceVolumePerformer::create,
  );
}
