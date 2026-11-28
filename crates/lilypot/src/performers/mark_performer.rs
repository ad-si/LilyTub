//! Emits MIDI markers for rehearsal marks, segno and coda marks, and
//! section labels (lily/mark-performer.cc).

use std::any::Any;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::mark_engraver::{get_current_performance_mark_text, get_current_rehearsal_mark_text};
use crate::midi::audio::{AudioText, AudioTextType};
use crate::performer::announce;
use crate::prob::as_stream_event;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct MarkPerformer;

impl MarkPerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(MarkPerformer))
    }

    fn process_mark(&self, tr: &'static Translator, get_text: fn(&'static Context) -> R, property_sym: Value) -> R<()> {
        let text = get_text(tr.context())?;
        if !text.is_nil() {
            // The getter looks this event up too; it is not a big deal.
            let ev = as_stream_event(tr.context().get_property(property_sym));
            announce(tr, ev, AudioText::from_markup(AudioTextType::Marker, text)?);
        }
        Ok(())
    }
}

impl TranslatorImpl for MarkPerformer {
    fn class_name(&self) -> &'static str {
        "Mark_performer"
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

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        self.process_mark(tr, get_current_rehearsal_mark_text, sym!("currentRehearsalMarkEvent"))?;
        self.process_mark(tr, get_current_performance_mark_text, sym!("currentPerformanceMarkEvent"))
    }
}

pub(crate) fn init() {
    add_translator("Mark_performer", Value::NIL, MarkPerformer::create);
}
