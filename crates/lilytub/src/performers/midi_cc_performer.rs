//! Announces "set property" events on the MIDI context properties as
//! control changes (lily/midi-cc-performer.cc).

use std::any::Any;

use lilytub_scheme::{R, Value, sym};

use crate::callback;
use crate::context::Context;
use crate::input::Input;
use crate::listener::Listener;
use crate::midi::audio::AudioControlChange;
use crate::midi::cc_announcer::MidiControlChangeAnnouncer;
use crate::performer::{AudioElementInfo, announce_element};
use crate::prob::{Prob, as_stream_event};
use crate::translator::{
  Translator, TranslatorImpl, add_translator, as_translator,
};

use super::voice_volume_performer;

pub struct MidiControlChangePerformer;

struct ControlChangeAnnouncer {
  performer: &'static Translator,
  event: &'static Prob,
  symbol: &'static str,
}

impl MidiControlChangeAnnouncer for ControlChangeAnnouncer {
  fn origin(&self) -> Option<Input> {
    Some(self.event.origin())
  }

  fn get_property_value(&self, property_name: &str) -> Value {
    if self.symbol == property_name {
      self.event.get_property(sym!("value"))
    } else {
      Value::NIL
    }
  }

  fn do_announce(&self, item: &'static AudioControlChange) {
    announce_element(self.performer, AudioElementInfo::new(item, None));
  }
}

impl MidiControlChangePerformer {
  fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
    Ok(Box::new(MidiControlChangePerformer))
  }

  fn announce_control_change(tr: &'static Translator, sev: Value) -> R<()> {
    let Some(ev) = as_stream_event(sev) else {
      return Ok(());
    };
    let Some(symbol) = ev.get_property(sym!("symbol")).symbol_name() else {
      return Ok(());
    };
    // When `Voice_volume_performer` handles `Voice.midiExpression` per
    // voice, skip emitting a staff-wide CC 11 for voice-scoped changes.
    if symbol == "midiExpression"
      && voice_volume_performer::handled_by_voice_below(
        tr.context(),
        ev.get_property(sym!("value")),
      )
    {
      return Ok(());
    }
    ControlChangeAnnouncer {
      performer: tr,
      event: ev,
      symbol,
    }
    .announce_control_changes();
    Ok(())
  }
}

/// `GET_LISTENER (this, announce_control_change)`.
fn announce_control_change_listener(tr: &'static Translator) -> Value {
  let callback = callback!(
    "Midi_control_change_performer::announce_control_change",
    |target, ev| match as_translator(target) {
      Some(tr) => MidiControlChangePerformer::announce_control_change(tr, ev),
      None => Ok(()),
    }
  );
  Listener::make(callback, tr.value())
}

impl TranslatorImpl for MidiControlChangePerformer {
  fn class_name(&self) -> &'static str {
    "Midi_control_change_performer"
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

  fn connect_to_context(&self, tr: &'static Translator) -> R<()> {
    tr.context()
      .events_below()
      .add_listener(announce_control_change_listener(tr), sym!("SetProperty"));
    Ok(())
  }

  fn disconnect_from_context(&self, tr: &'static Translator) -> R<()> {
    tr.context().events_below().remove_listener(
      announce_control_change_listener(tr),
      sym!("SetProperty"),
    );
    Ok(())
  }
}

pub(crate) fn init() {
  add_translator(
    "Midi_control_change_performer",
    Value::NIL,
    MidiControlChangePerformer::create,
  );
}
