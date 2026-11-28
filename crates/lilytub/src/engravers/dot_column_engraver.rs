//! lily/dot-column-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, Item};
use crate::layout::dot_column;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct DotColumnEngraver {
    dotcol: Cell<Option<Item>>,
}

impl DotColumnEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(DotColumnEngraver { dotcol: Cell::new(None) }))
    }

    fn acknowledge_rhythmic_head(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        if Grob::unsmob(info.grob().get_object(sym!("dot"))?).is_some() {
            let dotcol = match self.dotcol.get() {
                Some(dotcol) => dotcol,
                None => {
                    let dotcol = make_item(tr, "DotColumn", Value::NIL)?;
                    self.dotcol.set(Some(dotcol));
                    dotcol
                }
            };
            dot_column::add_head(dotcol.grob(), info.grob())?;
        }
        Ok(())
    }
}

impl TranslatorImpl for DotColumnEngraver {
    fn class_name(&self) -> &'static str {
        "Dot_column_engraver"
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
        let table = engraver_acknowledgers!(DotColumnEngraver, "Dot_column_engraver";
            "rhythmic_head" => acknowledge_rhythmic_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.dotcol.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Dot_column_engraver", Value::NIL, DotColumnEngraver::create);
}
