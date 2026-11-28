//! lily/cue-clef-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::value::Vector;
use lilytub_scheme::{R, Value, apply, equal, number, sym};

use crate::context::{Context, break_allowed};
use crate::context_property::execute_pushpop_property;
use crate::engraver::make_item;
use crate::grob::Item;
use crate::layout::side_position_interface;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct CueClefEngraver {
    clef: Cell<Option<Item>>,
    modifier: Cell<Option<Item>>,

    prev_glyph: Cell<Value>,
    prev_cpos: Cell<Value>,
    prev_transposition: Cell<Value>,
}

/// `from_scm<int>` without a fallback (`scm_to_int`).
fn to_int(v: Value) -> R<i32> {
    if !number::is_exact_integer(v) {
        return lilytub_scheme::error::wrong_type_expecting("", 0, "exact integer", v);
    }
    match number::to_i64(v).and_then(|n| i32::try_from(n).ok()) {
        Some(n) => Ok(n),
        None => lilytub_scheme::error::out_of_range("", 0, v),
    }
}

impl CueClefEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(CueClefEngraver {
            clef: Cell::new(None),
            modifier: Cell::new(None),
            prev_glyph: Cell::new(Value::NIL),
            prev_cpos: Cell::new(Value::NIL),
            prev_transposition: Cell::new(Value::NIL),
        }))
    }

    fn set_glyph(&self, tr: &'static Translator) -> R<()> {
        let glyph_sym = sym!("glyph");
        let basic = sym!("CueClef");
        execute_pushpop_property(tr.context(), basic, glyph_sym, None)?;
        execute_pushpop_property(tr.context(), basic, glyph_sym, Some(tr.get_property(sym!("cueClefGlyph"))))?;

        let basic = sym!("CueEndClef");
        execute_pushpop_property(tr.context(), basic, glyph_sym, None)?;
        execute_pushpop_property(tr.context(), basic, glyph_sym, Some(tr.get_property(sym!("clefGlyph"))))
    }

    fn create_clef_modifier(&self, tr: &'static Translator, transp: Value, style: Value, formatter: Value) -> R<()> {
        if number::is_number(transp) && to_int(transp)? != 0 {
            let g = make_item(tr, "ClefModifier", Value::NIL)?;

            let transp = to_int(transp)?;
            let dir = transp.signum();
            let abs_transp = transp.abs() + 1;

            let txt = Value::string(abs_transp.to_string());

            if formatter.is_procedure() {
                g.set_property(sym!("text"), apply(formatter, &[txt, style])?)?;
            }

            // Both callers have just made the clef.
            let clef = self.clef.get().expect("the clef the modifier belongs to");
            side_position_interface::add_support(g.grob(), clef.grob())?;

            g.set_y_parent(Some(clef.grob()));
            g.set_x_parent(Some(clef.grob()));
            g.set_property(sym!("direction"), Value::int(i64::from(dir)))?;
            self.modifier.set(Some(g));
        }
        Ok(())
    }

    fn create_clef(&self, tr: &'static Translator) -> R<()> {
        if self.clef.get().is_none() {
            let c = make_item(tr, "CueClef", Value::NIL)?;

            self.clef.set(Some(c));
            let cpos = tr.get_property(sym!("cueClefPosition"));
            if number::is_number(cpos) {
                c.set_property(sym!("staff-position"), cpos)?;
            }

            self.create_clef_modifier(
                tr,
                tr.get_property(sym!("cueClefTransposition")),
                tr.get_property(sym!("cueClefTranspositionStyle")),
                tr.get_property(sym!("cueClefTranspositionFormatter")),
            )?;
        }
        Ok(())
    }

    fn create_end_clef(&self, tr: &'static Translator) -> R<()> {
        if self.clef.get().is_none() {
            let c = make_item(tr, "CueEndClef", Value::NIL)?;
            self.clef.set(Some(c));
            let cpos = tr.get_property(sym!("clefPosition"));
            if number::is_number(cpos) {
                c.set_property(sym!("staff-position"), cpos)?;
            }

            self.create_clef_modifier(
                tr,
                tr.get_property(sym!("clefTransposition")),
                tr.get_property(sym!("clefTranspositionStyle")),
                tr.get_property(sym!("clefTranspositionFormatter")),
            )?;
        }
        Ok(())
    }

    fn inspect_clef_properties(&self, tr: &'static Translator) -> R<()> {
        let glyph = tr.get_property(sym!("cueClefGlyph"));
        let clefpos = tr.get_property(sym!("cueClefPosition"));
        let transposition = tr.get_property(sym!("cueClefTransposition"));

        if !equal(glyph, self.prev_glyph.get())
            || !equal(clefpos, self.prev_cpos.get())
            || !equal(transposition, self.prev_transposition.get())
        {
            self.set_glyph(tr)?;
            if glyph.is_string() {
                self.create_clef(tr)?;
                if let Some(clef) = self.clef.get() {
                    clef.set_property(sym!("non-default"), Value::TRUE)?;
                }
            } else {
                self.create_end_clef(tr)?;
            }

            self.prev_cpos.set(clefpos);
            self.prev_glyph.set(glyph);
            self.prev_transposition.set(transposition);
        }
        Ok(())
    }
}

impl TranslatorImpl for CueClefEngraver {
    fn class_name(&self) -> &'static str {
        "Cue_clef_engraver"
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
        // Efficiency: don't create a default clef if it's not going to be
        // visible.  A default clef can only be visible at the start of
        // the line.
        if tr.get_property(sym!("cueClefGlyph")).is_string() && break_allowed(tr.context()) {
            self.create_clef(tr)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if let Some(clef) = self.clef.get() {
            if clef.get_property_bool(sym!("non-default"))? {
                let vis = tr.get_property(sym!("explicitCueClefVisibility"));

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
    add_translator("Cue_clef_engraver", Value::NIL, CueClefEngraver::create);
}
