//! Creates a MIDI time signature whenever timeSignature changes or a
//! `\time` command is issued (lily/time-signature-performer.cc).

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, apply, equal, number, sym};

use crate::context::Context;
use crate::midi::audio::AudioTimeSignature;
use crate::performer::{AudioElementInfo, announce_element};
use crate::prob::Prob;
use crate::rational::Rational;
use crate::scm::{is_integer, is_rational, to_rational};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{lily, translator_listeners, warn};

pub struct TimeSignaturePerformer {
    audio: Cell<Option<&'static AudioTimeSignature>>,
    last_time_fraction: Cell<Value>,
    event: Cell<Option<&'static Prob>>,
}

/// The greatest common divisor of the beats of a beat structure.
fn calc_common_beat(beat_structure: Value) -> R {
    let mut common_beat = Value::int(0);

    for beat in beat_structure.iter() {
        if is_integer(beat) {
            // This handles the usual cases, e.g. \time 6/8 with structure
            // (3 3).
            common_beat = number::gcd(common_beat, beat)?;
        } else {
            // When any beat has a fractional part, just use the beat base
            // as the metronome period.  Example: Time signature 2½/4,
            // yielding beatBase 1/4 and beatStructure (1 1 1/2).
            //
            // The closest approximation of the fraction that can be
            // encoded in MIDI is 5/8, but we distinguish it from 2½/4 by
            // setting the metronome period to a quarter note rather than
            // an eighth note.
            return Ok(Value::int(1));
        }
    }

    Ok(common_beat)
}

impl TimeSignaturePerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(TimeSignaturePerformer { audio: Cell::new(None), last_time_fraction: Cell::new(Value::FALSE), event: Cell::new(None) }))
    }

    fn listen_reference_time_signature(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.event.set(Some(ev));
        Ok(())
    }
}

impl TranslatorImpl for TimeSignaturePerformer {
    fn class_name(&self) -> &'static str {
        "Time_signature_performer"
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
    fn listener_list(&self) -> Value {
        listeners()
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.audio.get().is_some() {
            return Ok(());
        }

        let fr = apply(lily!("time-signature->fraction"), &[tr.get_property(sym!("timeSignature"))])?;

        // If there is a \time event, we emit the time signature even if it
        // is the same as previously.  Midi may need it in some cases.
        let event = self.event.get();
        if fr.is_pair() && (event.is_some() || !equal(fr, self.last_time_fraction.get())) {
            self.last_time_fraction.set(fr);
            let beat_base_property = tr.get_property(sym!("beatBase"));
            let beat_base = if is_rational(beat_base_property) { to_rational(beat_base_property) } else { Rational::new(1, 4) };
            let mut beat_base_clocks = Rational::from_int(96) * beat_base;
            let common_beat = calc_common_beat(tr.get_property(sym!("beatStructure")))?;
            if is_rational(common_beat) && !number::is_zero(common_beat) {
                beat_base_clocks *= to_rational(common_beat);
            }
            if beat_base_clocks.denominator() != 1 || beat_base_clocks.numerator() < 1 || beat_base_clocks.numerator() > 255 {
                let msg = "bad beatBase/beatStructure for MIDI time signature";
                match event {
                    Some(event) => event.warning(msg),
                    None => warn::warning(msg, ""),
                }

                // Use a quarter note, 24 MIDI clocks.
                beat_base_clocks = Rational::from_int(24);
            }

            let audio = AudioTimeSignature::new(to_rational(fr.car()?), to_rational(fr.cdr()?), beat_base_clocks.numerator() as i32);
            self.audio.set(Some(audio));
            announce_element(tr, AudioElementInfo::new(audio, event));
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.audio.set(None);
        self.event.set(None);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(TimeSignaturePerformer, "Time_signature_performer";
        "reference_time_signature" => listen_reference_time_signature,
    )
}

pub(crate) fn init() {
    add_translator("Time_signature_performer", listeners(), TimeSignaturePerformer::create);
}
