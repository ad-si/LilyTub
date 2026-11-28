//! Turns lyric syllables into MIDI lyric events (lily/lyric-performer.cc).

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, apply, sym};

use crate::context::Context;
use crate::midi::audio::{AudioText, AudioTextType};
use crate::performer::announce;
use crate::prob::Prob;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{lily, translator_listeners};

pub struct LyricPerformer {
    event: Cell<Option<&'static Prob>>,
}

impl LyricPerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(LyricPerformer { event: Cell::new(None) }))
    }

    fn listen_lyric(&self, _tr: &'static Translator, event: &'static Prob) -> R<()> {
        if self.event.get().is_none() {
            self.event.set(Some(event));
        }
        Ok(())
    }
}

impl TranslatorImpl for LyricPerformer {
    fn class_name(&self) -> &'static str {
        "Lyric_performer"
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
        let Some(event) = self.event.get() else { return Ok(()) };
        let mut text = event.get_property(sym!("text"));
        // Mimic lyric-text::print by wrapping text in \tied-lyric if a
        // string.  This ensures that the custom markup->string handler of
        // \tied-lyric will convert tildes to Unicode underties.
        if text.is_string() {
            text = apply(lily!("make-tied-lyric-markup"), &[text])?;
        }
        if !text.is_nil() {
            announce(tr, Some(event), AudioText::from_markup(AudioTextType::Lyric, text)?);
        }
        self.event.set(None);
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.event.set(None);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(LyricPerformer, "Lyric_performer";
        "lyric" => listen_lyric,
    )
}

pub(crate) fn init() {
    add_translator("Lyric_performer", listeners(), LyricPerformer::create);
}
