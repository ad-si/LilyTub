//! Turns key changes into MIDI key signatures (lily/key-performer.cc).

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, apply, number, sym};

use crate::context::Context;
use crate::general::assoc;
use crate::midi::audio::AudioKey;
use crate::performer::announce;
use crate::pitch::Pitch;
use crate::prob::{Prob, transpose_key_alist};
use crate::rational::Rational;
use crate::scm::{to_i32, to_rational};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{lily, translator_listeners};

pub struct KeyPerformer {
    key_ev: Cell<Option<&'static Prob>>,
}

impl KeyPerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(KeyPerformer { key_ev: Cell::new(None) }))
    }

    fn listen_key_change(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        if self.key_ev.get().is_none() {
            self.key_ev.set(Some(ev));
        }
        Ok(())
    }
}

impl TranslatorImpl for KeyPerformer {
    fn class_name(&self) -> &'static str {
        "Key_performer"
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
        let Some(key_ev) = self.key_ev.get() else { return Ok(()) };
        let mut pitchlist = key_ev.get_property(sym!("pitch-alist"));

        let tp = tr.get_property(sym!("instrumentTransposition"));
        if let Some(tp) = tp.downcast::<Pitch>() {
            pitchlist = transpose_key_alist(pitchlist, *tp)?;
        }

        let acc = apply(lily!("alterations-in-key"), &[pitchlist])?;

        let first = pitchlist.car()?;
        let key_do = Pitch::new(0, to_i32(first.car()?), to_rational(first.cdr()?));

        let c_pitchlist = transpose_key_alist(pitchlist, key_do.negated())?;

        // MIDI keys are too limited for lilypond scales.  We check for
        // minor scale and assume major otherwise.
        let flat_alteration = Rational::new(-1, 2);
        let minor = assoc(Value::int(2), c_pitchlist)
            .and_then(Value::as_pair)
            .is_some_and(|third| number::is_number(third.cdr()) && to_rational(third.cdr()) == flat_alteration);

        announce(tr, Some(key_ev), AudioKey::new(to_i32(acc), !minor));
        self.key_ev.set(None);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(KeyPerformer, "Key_performer";
        "key_change" => listen_key_change,
    )
}

pub(crate) fn init() {
    add_translator("Key_performer", listeners(), KeyPerformer::create);
}
