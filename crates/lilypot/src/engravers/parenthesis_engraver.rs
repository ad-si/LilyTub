//! lily/parenthesis-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_sticky};
use crate::engraver_acknowledgers;
use crate::general::assq;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, pointer_group_interface};
use crate::scm::{to_bool, to_real};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct ParenthesisEngraver {
    /// When we see parenthesis-id set, we make a single Parentheses grob
    /// for all grobs having the same value.  This alist maps IDs (symbols)
    /// to Parentheses grobs.  It is reset after each time step.
    id_alist: Cell<Value>,
}

impl ParenthesisEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(ParenthesisEngraver { id_alist: Cell::new(Value::NIL) }))
    }

    fn acknowledge_grob(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let g = info.grob();

        if to_bool(g.get_property(sym!("parenthesized"))?)
            // AccidentalCautionary has its own implementation of
            // parentheses.  It changes the stencil, which is important for
            // accidental placement, but won't work with parenthesis friends.
            // TODO upstream: find a nice way to merge the two.
            && !g.internal_has_interface(sym!("accidental-interface"))
            // Similar for TabNoteHead
            && !g.internal_has_interface(sym!("tab-note-head-interface"))
        {
            let id = g.get_property(sym!("parenthesis-id"))?;
            let mut must_add_to_alist = false;
            let mut paren: Option<&'static Grob> = None;
            if id.is_symbol() {
                // `scm_assq_ref`
                let maybe_paren = assq(id, self.id_alist.get()).and_then(|h| h.as_pair()).map_or(Value::FALSE, |h| h.cdr());
                if maybe_paren.is_true() {
                    paren = Grob::unsmob(maybe_paren);
                } else {
                    must_add_to_alist = true;
                }
            }
            let paren = match paren {
                Some(paren) => paren,
                None => make_sticky(info.origin_engraver(), "Parentheses", g, g.self_scm())?,
            };
            if must_add_to_alist {
                // The id is known not to be a key of the alist.
                self.id_alist.set(Value::cons(Value::cons(id, paren.self_scm()), self.id_alist.get()));
            }
            pointer_group_interface::add_grob(paren, sym!("elements"), g)?;

            let size = to_real(paren.get_property(sym!("font-size"))?, 0.0) + to_real(g.get_property(sym!("font-size"))?, 0.0);
            paren.set_property(sym!("font-size"), Value::real(size))?;
            // TODO upstream: enlarge victim to allow for parentheses space?
        }
        Ok(())
    }
}

impl TranslatorImpl for ParenthesisEngraver {
    fn class_name(&self) -> &'static str {
        "Parenthesis_engraver"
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
        let table = engraver_acknowledgers!(ParenthesisEngraver, "Parenthesis_engraver";
            "grob" => acknowledge_grob,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.id_alist.set(Value::NIL);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Parenthesis_engraver", Value::NIL, ParenthesisEngraver::create);
}
