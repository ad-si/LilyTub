//! lily/time-signature-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, equal, sym};

use crate::context::Context;
use crate::engraver::make_item;
use crate::grob::Item;
use crate::moment::Moment;
use crate::prob::Prob;
use crate::rational::Rational;
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

/// Generates time signatures.
pub struct TimeSignatureEngraver {
    time_signature: Cell<Option<Item>>,
    last_spec: Cell<Value>,
    event: Cell<Option<&'static Prob>>,
    local_event: Cell<Option<&'static Prob>>,
}

impl TimeSignatureEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(TimeSignatureEngraver {
            time_signature: Cell::new(None),
            last_spec: Cell::new(Value::NIL),
            event: Cell::new(None),
            local_event: Cell::new(None),
        }))
    }

    fn listen_polymetric_time_signature(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // When this engraver operates in Staff (as usual), an event from
        //
        //     \context Voice \polymetric \time ...
        //
        // is not pertinent.  This use is not promoted, but users could
        // discover it and use it to set voice-specific beaming without
        // changing the printed time signature.  Ignoring events that do
        // not correspond to the value of timeSignature in this context
        // should mitigate the problem.
        let event_val = ev.get_property(sym!("time-signature"));
        let context_val = tr.get_property(sym!("timeSignature"));
        if equal(context_val, event_val) {
            self.local_event.set(Some(ev));
        }
        Ok(())
    }

    fn listen_reference_time_signature(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.event.set(Some(ev));
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(TimeSignatureEngraver, "Time_signature_engraver";
        "polymetric_time_signature" => listen_polymetric_time_signature,
        "reference_time_signature" => listen_reference_time_signature,
    )
}

impl TranslatorImpl for TimeSignatureEngraver {
    fn class_name(&self) -> &'static str {
        "Time_signature_engraver"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_engraver(&self) -> bool {
        true
    }
    fn is_midi(&self) -> bool {
        false
    }
    fn listener_list(&self) -> Value {
        listeners()
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.time_signature.get().is_some() {
            return Ok(());
        }

        let spec = tr.get_property(sym!("timeSignature"));
        if self.last_spec.get() != spec && (spec.is_pair() || spec == Value::FALSE) {
            let ev = self.local_event.get().or(self.event.get());
            let time_signature = make_item(tr, "TimeSignature", ev.map_or(Value::NIL, Prob::value))?;
            self.time_signature.set(Some(time_signature));
            // The value is checked before setting, to respect overrides.
            if time_signature.get_property(sym!("time-signature"))?.is_nil() {
                time_signature.set_property(sym!("time-signature"), spec)?;
            }

            if self.last_spec.get().is_nil() {
                time_signature.set_property(sym!("break-visibility"), tr.get_property(sym!("initialTimeSignatureVisibility")))?;
            }

            self.last_spec.set(spec);
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if let Some(time_signature) = self.time_signature.get()
            && (self.event.get().is_some() || self.local_event.get().is_some())
        {
            // Not `measure_position (context ())`: its result is always
            // normalised to be >= 0.
            let mp = tr.get_property(sym!("measurePosition")).downcast::<Moment>();
            if let Some(mp) = mp
                && mp.main_part > Rational::ZERO
                && !to_bool(tr.get_property(sym!("partialBusy")))
            {
                time_signature.warning("mid-measure time signature without \\partial");
            }
        }

        self.time_signature.set(None);
        self.event.set(None);
        self.local_event.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Time_signature_engraver", listeners(), TimeSignatureEngraver::create);
}
