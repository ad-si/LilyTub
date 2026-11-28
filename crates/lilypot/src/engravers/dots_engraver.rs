//! lily/dots-engraver.cc

use std::any::Any;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::duration::Duration;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::Grob;
use crate::layout::rhythmic_head;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct DotsEngraver;

impl DotsEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(DotsEngraver))
    }

    fn acknowledge_rhythmic_head(&self, tr: &'static Translator, gi: GrobInfo) -> R<()> {
        let Some(cause) = gi.event_cause()? else { return Ok(()) };

        let note = gi.grob();
        if Grob::unsmob(note.get_object(sym!("dot"))?).is_some() {
            return Ok(());
        }

        let dur = cause.get_property(sym!("duration"));
        if dur.downcast::<Duration>().is_some_and(|dur| dur.dot_count() != 0) {
            let d = make_item(tr, "Dots", note.self_scm())?;
            rhythmic_head::set_dots(note, d)?;

            d.set_y_parent(Some(note));
        }
        Ok(())
    }
}

impl TranslatorImpl for DotsEngraver {
    fn class_name(&self) -> &'static str {
        "Dots_engraver"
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
        let table = engraver_acknowledgers!(DotsEngraver, "Dots_engraver";
            "rhythmic_head" => acknowledge_rhythmic_head,
        );
        lookup_acknowledger(table, sym)
    }
}

pub(crate) fn init() {
    add_translator("Dots_engraver", Value::NIL, DotsEngraver::create);
}
