//! lily/melody-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item, non_null};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, extract_grob_set};
use crate::layout::melody_spanner;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct MelodyEngraver {
    melody_item: Cell<Option<&'static Grob>>,
    next_melody_item: Cell<Option<&'static Grob>>,
    // This engraver is designed to operate in Voice context, so only one
    // stem is expected.
    stem: Cell<Option<&'static Grob>>,
    break_melody: Cell<bool>,
}

impl MelodyEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(MelodyEngraver {
            melody_item: Cell::new(None),
            next_melody_item: Cell::new(None),
            stem: Cell::new(None),
            break_melody: Cell::new(true),
        }))
    }

    fn acknowledge_slur(&self, _tr: &'static Translator, _info: GrobInfo) -> R<()> {
        self.break_melody.set(true);
        Ok(())
    }

    fn acknowledge_stem(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        let stem = info.grob();
        if tr.get_property(sym!("suspendMelodyDecisions")).is_false() {
            let rests = extract_grob_set(Some(stem), sym!("rests"))?;
            if rests.is_empty() {
                self.stem.set(Some(stem));
                // Whether this stem needs a new melody span is not
                // necessarily known yet.  The next MelodyItem is created
                // now because creating grobs in stop_translation_timestep
                // isn't allowed.
                if self.next_melody_item.get().is_none() {
                    self.next_melody_item.set(Some(make_item(tr, "MelodyItem", stem.self_scm())?.grob()));
                }
            } else {
                self.break_melody.set(true);
            }
        }
        Ok(())
    }
}

impl TranslatorImpl for MelodyEngraver {
    fn class_name(&self) -> &'static str {
        "Melody_engraver"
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
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(MelodyEngraver, "Melody_engraver";
            "stem" => acknowledge_stem,
            "slur" => acknowledge_slur,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if let Some(stem) = self.stem.get() {
            // Without a known reason to start a new melody span, check
            // whether there is a bar line.  acknowledge_bar_line cannot be
            // used for this because the Bar_engraver operates in Staff
            // context, so this engraver can't observe its grobs.
            if !self.break_melody.get() {
                self.break_melody.set(Grob::unsmob(tr.get_property(sym!("currentBarLine"))).is_some());
            }

            if self.break_melody.get() {
                self.break_melody.set(false);
                self.melody_item.set(self.next_melody_item.get());
                self.next_melody_item.set(None);
            }

            let melody_item = non_null(self.melody_item.get(), "Melody_engraver::stop_translation_timestep", "the melody item")?;
            melody_spanner::add_stem(melody_item, stem)?;
            self.stem.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Melody_engraver", Value::NIL, MelodyEngraver::create);
}
