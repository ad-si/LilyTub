//! lily/repeat-tie-engraver.cc

use std::any::Any;

use lilytub_scheme::{R, Value};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engravers::laissez_vibrer_engraver::{LaissezVibrerEngraver, SemiTieKind};
use crate::geometry::{Direction, START};
use crate::prob::Prob;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, translator_listeners};

const REPEAT_TIE: SemiTieKind = SemiTieKind { event_class: "repeat-tie-event", tie: "RepeatTie", column: "RepeatTieColumn" };

/// A `Laissez_vibrer_engraver` for other events and grobs.
pub struct RepeatTieEngraver {
    base: LaissezVibrerEngraver,
}

impl RepeatTieEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(RepeatTieEngraver { base: LaissezVibrerEngraver::new(&REPEAT_TIE) }))
    }

    fn listen_laissez_vibrer(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.base.listen_laissez_vibrer(tr, ev)
    }

    fn acknowledge_note_head(&self, tr: &'static Translator, inf: GrobInfo) -> R<()> {
        self.base.acknowledge_note_head(tr, inf)
    }
}

fn listeners() -> Value {
    translator_listeners!(RepeatTieEngraver, "Repeat_tie_engraver";
        "repeat_tie" => listen_laissez_vibrer,
    )
}

impl TranslatorImpl for RepeatTieEngraver {
    fn class_name(&self) -> &'static str {
        "Repeat_tie_engraver"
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
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(RepeatTieEngraver, "Repeat_tie_engraver";
            "note_head" => acknowledge_note_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.base.stop_translation_timestep(tr)
    }
}

pub(crate) fn init() {
    add_translator("Repeat_tie_engraver", listeners(), RepeatTieEngraver::create);
}
