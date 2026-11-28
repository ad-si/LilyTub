//! lily/phrasing-slur-engraver.cc

use std::any::Any;

use lilypot_scheme::{R, Value};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engravers::slur_proto_engraver::{SlurKind, SlurProtoEngraver};
use crate::geometry::{Direction, START};
use crate::prob::Prob;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, translator_listeners};

/// A `Slur_engraver` for phrasing slurs.
pub struct PhrasingSlurEngraver {
    base: SlurProtoEngraver,
}

impl PhrasingSlurEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(PhrasingSlurEngraver { base: SlurProtoEngraver::new(SlurKind::PHRASING_SLUR) }))
    }

    fn listen_slur(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.base.listen_slur(ev);
        Ok(())
    }

    fn listen_note(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.base.listen_note(ev)
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.base.acknowledge_note_column(info)
    }

    fn acknowledge_extra_object(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.base.acknowledge_extra_object(info);
        Ok(())
    }

    fn acknowledge_script(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.base.acknowledge_script(info);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(PhrasingSlurEngraver, "Phrasing_slur_engraver";
        "phrasing_slur" => listen_slur,
        "note" => listen_note,
    )
}

impl TranslatorImpl for PhrasingSlurEngraver {
    fn class_name(&self) -> &'static str {
        "Phrasing_slur_engraver"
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
        let table = if start_end == START {
            engraver_acknowledgers!(PhrasingSlurEngraver, "Phrasing_slur_engraver";
                "inline_accidental" => acknowledge_extra_object,
                "fingering" => acknowledge_extra_object,
                "note_column" => acknowledge_note_column,
                "slur" => acknowledge_extra_object,
                "script" => acknowledge_script,
                "dots" => acknowledge_extra_object,
                "text_script" => acknowledge_extra_object,
                "tuplet_number" => acknowledge_extra_object,
            )
        } else {
            engraver_acknowledgers!(PhrasingSlurEngraver, "Phrasing_slur_engraver";
                "tie" => acknowledge_extra_object,
            )
        };
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        self.base.process_music(tr)
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.base.stop_translation_timestep(tr)
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        self.base.finalize();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Phrasing_slur_engraver", listeners(), PhrasingSlurEngraver::create);
}
