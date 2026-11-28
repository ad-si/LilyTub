//! lily/grid-line-span-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::Item;
use crate::layout::grid_line_interface;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct GridLineSpanEngraver {
    spanline: Cell<Option<Item>>,
    lines: RefCell<Vec<Item>>,
}

impl GridLineSpanEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(GridLineSpanEngraver { spanline: Cell::new(None), lines: RefCell::new(Vec::new()) }))
    }

    fn acknowledge_grid_point(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.lines.borrow_mut().push(info.item_arg()?);

        if self.lines.borrow().len() >= 2 && self.spanline.get().is_none() {
            let spanline = make_item(tr, "GridLine", Value::NIL)?;
            self.spanline.set(Some(spanline));
            let first = self.lines.borrow()[0];
            spanline.set_x_parent(Some(first.grob()));
        }
        Ok(())
    }
}

impl TranslatorImpl for GridLineSpanEngraver {
    fn class_name(&self) -> &'static str {
        "Grid_line_span_engraver"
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
        let table = engraver_acknowledgers!(GridLineSpanEngraver, "Grid_line_span_engraver";
            "grid_point" => acknowledge_grid_point,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        if let Some(spanline) = self.spanline.get() {
            for line in self.lines.borrow().iter() {
                grid_line_interface::add_grid_point(spanline.grob(), line.grob())?;
            }
            self.spanline.set(None);
        }
        self.lines.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Grid_line_span_engraver", Value::NIL, GridLineSpanEngraver::create);
}
