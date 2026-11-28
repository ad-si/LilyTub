//! lily/clef-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::value::Vector;
use lilypot_scheme::{R, Value, apply, equal, number, sym};

use crate::context::{Context, break_allowed};
use crate::context_property::execute_pushpop_property;
use crate::engraver::make_item;
use crate::grob::Item;
use crate::layout::side_position_interface;
use crate::lily;
use crate::scm::{to_bool, to_i32};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct ClefEngraver {
    clef: Cell<Option<Item>>,
    modifier: Cell<Option<Item>>,

    // #f differs from '(), which triggers a clef at the start.
    prev_glyph: Cell<Value>,
    prev_cpos: Cell<Value>,
    prev_transposition: Cell<i32>,
}

fn apply_on_children(context: &'static Context, fun: Value) -> R<()> {
    apply(fun, &[context.value()])?;
    for child in context.children_contexts().iter() {
        // Upstream dereferences the child without checking.
        let Some(child) = crate::context::as_context(child) else {
            return lilypot_scheme::error::misc("Clef_engraver", "child of a context is not a context", &[]);
        };
        apply_on_children(child, fun)?;
    }
    Ok(())
}

impl ClefEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(ClefEngraver {
            clef: Cell::new(None),
            modifier: Cell::new(None),
            prev_glyph: Cell::new(Value::FALSE),
            prev_cpos: Cell::new(Value::FALSE),
            prev_transposition: Cell::new(0),
        }))
    }

    fn set_glyph(&self, tr: &'static Translator) -> R<()> {
        let glyph_sym = sym!("glyph");
        let basic = sym!("Clef");

        execute_pushpop_property(tr.context(), basic, glyph_sym, None)?;
        execute_pushpop_property(tr.context(), basic, glyph_sym, Some(tr.get_property(sym!("clefGlyph"))))
    }

    fn create_clef(&self, tr: &'static Translator) -> R<()> {
        if self.clef.get().is_none() {
            let c = make_item(tr, "Clef", Value::NIL)?;

            self.clef.set(Some(c));
            let cpos = tr.get_property(sym!("clefPosition"));

            if number::is_number(cpos) {
                c.set_property(sym!("staff-position"), cpos)?;
            }

            let transp = to_i32(tr.get_property(sym!("clefTransposition")));
            if transp != 0 {
                let g = make_item(tr, "ClefModifier", Value::NIL)?;

                let dir = transp.signum();
                let abs_transp = transp.abs() + 1;

                let txt = Value::string(abs_transp.to_string());

                let style = tr.get_property(sym!("clefTranspositionStyle"));

                let formatter = tr.get_property(sym!("clefTranspositionFormatter"));
                if formatter.is_procedure() {
                    g.set_property(sym!("text"), apply(formatter, &[txt, style])?)?;
                }

                side_position_interface::add_support(g.grob(), c.grob())?;

                g.set_y_parent(Some(c.grob()));
                g.set_x_parent(Some(c.grob()));
                g.set_property(sym!("direction"), Value::int(i64::from(dir)))?;
                self.modifier.set(Some(g));
            }
        }
        Ok(())
    }

    fn inspect_clef_properties(&self, tr: &'static Translator) -> R<()> {
        let glyph = tr.get_property(sym!("clefGlyph"));
        let clefpos = tr.get_property(sym!("clefPosition"));
        let transposition = to_i32(tr.get_property(sym!("clefTransposition")));
        let force_clef = tr.get_property(sym!("forceClef"));

        if clefpos.is_nil()
            || !equal(glyph, self.prev_glyph.get())
            || !equal(clefpos, self.prev_cpos.get())
            || transposition != self.prev_transposition.get()
            || to_bool(force_clef)
        {
            apply_on_children(tr.context(), lily!("invalidate-alterations"))?;

            self.set_glyph(tr)?;
            if self.prev_cpos.get() != Value::FALSE || to_bool(tr.get_property(sym!("firstClef"))) {
                self.create_clef(tr)?;
            }

            if let Some(clef) = self.clef.get() {
                clef.set_property(sym!("non-default"), Value::TRUE)?;
            }

            self.prev_cpos.set(clefpos);
            self.prev_glyph.set(glyph);
            self.prev_transposition.set(transposition);
        }

        if to_bool(force_clef) {
            // The property was just read, so some context defines it.
            let (w, _) = tr.context().where_defined(sym!("forceClef")).expect("forceClef is defined");
            w.set_property(sym!("forceClef"), Value::NIL)?;
        }
        Ok(())
    }
}

impl TranslatorImpl for ClefEngraver {
    fn class_name(&self) -> &'static str {
        "Clef_engraver"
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
        self.inspect_clef_properties(tr)?;
        // Efficiency: only create a clef at points where it might be
        // visible, namely where a break has not been forbidden (yet).
        if tr.get_property(sym!("clefGlyph")).is_string() && break_allowed(tr.context()) {
            self.create_clef(tr)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if let Some(clef) = self.clef.get() {
            if clef.get_property_bool(sym!("non-default"))? {
                let vis = tr.get_property(sym!("explicitClefVisibility"));

                if vis.get::<Vector>().is_some() {
                    clef.set_property(sym!("break-visibility"), vis)?;
                }
            }

            self.clef.set(None);
            self.modifier.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Clef_engraver", Value::NIL, ClefEngraver::create);
}
