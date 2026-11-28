//! lily/forbid-break-engraver.cc

use std::any::Any;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::non_null;
use crate::grob::Grob;
use crate::moment::Moment;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct ForbidLineBreakEngraver;

impl ForbidLineBreakEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(ForbidLineBreakEngraver))
    }
}

impl TranslatorImpl for ForbidLineBreakEngraver {
    fn class_name(&self) -> &'static str {
        "Forbid_line_break_engraver"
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

    fn pre_process_music(&self, tr: &'static Translator) -> R<()> {
        const FUNCTION: &str = "Forbid_line_break_engraver::pre_process_music";
        // Checks for running note heads.  Upstream: "This should probably
        // be done elsewhere."
        let mut busy = tr.get_property(sym!("busyGrobs"));
        let now = tr.now_mom();
        while let Some(p) = busy.as_pair() {
            let end = non_null(p.car().car()?.downcast::<Moment>(), FUNCTION, "the end moment of a busy grob")?;
            if end.main_part != now.main_part {
                break;
            }
            busy = p.cdr();
        }

        while let Some(p) = busy.as_pair() {
            let g = non_null(Grob::unsmob(p.car().cdr()?), FUNCTION, "a busy grob")?;
            if g.internal_has_interface(sym!("rhythmic-grob-interface")) {
                tr.find_score_context()?.set_property(sym!("forbidBreak"), Value::TRUE)?;
            }
            busy = p.cdr();
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Forbid_line_break_engraver", Value::NIL, ForbidLineBreakEngraver::create);
}
