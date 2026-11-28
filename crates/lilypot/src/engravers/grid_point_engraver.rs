//! lily/grid-point-engraver.cc

use std::any::Any;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::make_item;
use crate::rational::Rational;
use crate::scm::{is_rational, to_rational};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct GridPointEngraver;

impl GridPointEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(GridPointEngraver))
    }
}

impl TranslatorImpl for GridPointEngraver {
    fn class_name(&self) -> &'static str {
        "Grid_point_engraver"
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

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let grid_interval = tr.get_property(sym!("gridInterval"));
        let grid_interval = if is_rational(grid_interval) { to_rational(grid_interval) } else { Rational::INFINITY };
        if grid_interval.is_finite() {
            let now = tr.now_mom();

            if now.main_part.mod_rat(grid_interval).is_zero() {
                make_item(tr, "GridPoint", Value::NIL)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Grid_point_engraver", Value::NIL, GridPointEngraver::create);
}
