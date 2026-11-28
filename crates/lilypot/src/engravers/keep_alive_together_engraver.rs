//! lily/keep-alive-together-engraver.cc

use std::any::Any;
use std::cell::RefCell;
use std::cmp::Ordering;

use lilypot_scheme::{R, Value, number, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, GrobArray};
use crate::scm::is_integer;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct KeepAliveTogetherEngraver {
    group_spanners: RefCell<Vec<&'static Grob>>,
}

impl KeepAliveTogetherEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(KeepAliveTogetherEngraver { group_spanners: RefCell::new(Vec::new()) }))
    }

    fn acknowledge_hara_kiri_group_spanner(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        self.group_spanners.borrow_mut().push(i.grob());
        Ok(())
    }
}

impl TranslatorImpl for KeepAliveTogetherEngraver {
    fn class_name(&self) -> &'static str {
        "Keep_alive_together_engraver"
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
        let table = engraver_acknowledgers!(KeepAliveTogetherEngraver, "Keep_alive_together_engraver";
            "hara_kiri_group_spanner" => acknowledge_hara_kiri_group_spanner,
        );
        lookup_acknowledger(table, sym)
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        let group_spanners: Vec<&'static Grob> = self.group_spanners.borrow().clone();
        for (i, &this) in group_spanners.iter().enumerate() {
            let this_layer = this.get_property(sym!("remove-layer"))?;
            if this_layer.is_false() {
                continue;
            }

            let live = GrobArray::new();
            let dead = GrobArray::new();

            for (j, &that) in group_spanners.iter().enumerate() {
                if i == j {
                    continue;
                }

                if this_layer.is_symbol() {
                    if this_layer == sym!("any") {
                        // The layer is kept alive by any other layer.
                        live.add(that);
                    } else if this_layer == sym!("above") {
                        // The layer is kept alive by the layer preceding it.
                        if i == j + 1 {
                            live.add(that);
                        }
                    } else if this_layer == sym!("below") {
                        // The layer is kept alive by the layer following it.
                        if i + 1 == j {
                            live.add(that);
                        }
                    } else {
                        this.warning(&format!("unknown remove-layer value `{}'", this_layer.symbol_name().unwrap_or("")));
                    }
                    continue;
                }

                let that_layer = that.get_property(sym!("remove-layer"))?;

                if that_layer.is_false() {
                    continue;
                }
                if !is_integer(this_layer) {
                    // Unset layers are kept alive by all but ignored layers.
                    live.add(that);
                    continue;
                }
                // An explicit layer is only affected by explicit layers.
                if !is_integer(that_layer) {
                    continue;
                }
                match number::compare("=", that_layer, this_layer)? {
                    Some(Ordering::Equal) => live.add(that),
                    Some(Ordering::Less) => dead.add(that),
                    _ => {}
                }
            }
            if !live.empty() {
                this.set_object(sym!("keep-alive-with"), live.self_scm());
            }
            if !dead.empty() {
                this.set_object(sym!("make-dead-when"), dead.self_scm());
            }
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Keep_alive_together_engraver", Value::NIL, KeepAliveTogetherEngraver::create);
}
