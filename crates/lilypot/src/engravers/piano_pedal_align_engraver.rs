//! lily/piano-pedal-align-engraver.cc
//!
//! TODO upstream: detach from pedal specifics; also use this engraver for
//! dynamics.

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, error, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, announce_end_grob, lookup_acknowledger, make_spanner};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Item, Spanner};
use crate::layout::{axis_group_interface, side_position_interface};
use crate::prob::Prob;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::warn;

#[derive(Default)]
struct PedalAlignInfo {
    line_spanner: Cell<Option<Spanner>>,
    carrying_item: Cell<Option<&'static Grob>>,
    carrying_spanner: Cell<Option<Spanner>>,
    finished_carrying_spanner: Cell<Option<Spanner>>,
}

impl PedalAlignInfo {
    fn clear(&self) {
        self.line_spanner.set(None);
        self.carrying_spanner.set(None);
        self.carrying_item.set(None);
        self.finished_carrying_spanner.set(None);
    }

    fn is_finished(&self) -> bool {
        let carrying = self.carrying_spanner.get();
        let finished = self.finished_carrying_spanner.get();
        let mut do_continue = self.carrying_item.get().is_some();
        do_continue |= carrying.is_some() && finished.is_none();
        do_continue |= match (carrying, finished) {
            (Some(c), Some(f)) => !std::ptr::eq(c.grob(), f.grob()),
            (Some(_), None) => true,
            (None, _) => false,
        };
        !do_continue
    }
}

/// The pedal types in the order of upstream's `Pedal_type`
/// (lily/include/piano-pedal.hh).
pub(crate) const SOSTENUTO: usize = 0;
pub(crate) const SUSTAIN: usize = 1;
pub(crate) const UNA_CORDA: usize = 2;
pub(crate) const NUM_PEDAL_TYPES: usize = 3;

pub struct PianoPedalAlignEngraver {
    pedal_info: [PedalAlignInfo; NUM_PEDAL_TYPES],
    supports: RefCell<Vec<Item>>,
}

impl PianoPedalAlignEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(PianoPedalAlignEngraver { pedal_info: Default::default(), supports: RefCell::new(Vec::new()) }))
    }

    fn get_grob_pedal_type(&self, cause: Option<&'static Prob>) -> R<usize> {
        // Upstream uses the cause without checking that there is one.
        let Some(cause) = cause else {
            return error::misc("Piano_pedal_align_engraver::get_grob_pedal_type", "piano pedal grob without an event cause", &[]);
        };
        if cause.in_event_class(sym!("sostenuto-event")) {
            return Ok(SOSTENUTO);
        }
        if cause.in_event_class(sym!("sustain-event")) {
            return Ok(SUSTAIN);
        }
        if cause.in_event_class(sym!("una-corda-event")) {
            return Ok(UNA_CORDA);
        }

        warn::programming_error("Unknown piano pedal type.  Defaulting to sustain", "");
        Ok(SUSTAIN)
    }

    fn make_line_spanner(&self, tr: &'static Translator, t: usize, cause: Value) -> R<Spanner> {
        if let Some(sp) = self.pedal_info[t].line_spanner.get() {
            return Ok(sp);
        }
        // The types come from get_grob_pedal_type, so upstream's "No pedal
        // type fonud!" cannot happen.
        let name = match t {
            SOSTENUTO => "SostenutoPedalLineSpanner",
            SUSTAIN => "SustainPedalLineSpanner",
            _ => "UnaCordaPedalLineSpanner",
        };
        let sp = make_spanner(tr, name, cause)?;
        self.pedal_info[t].line_spanner.set(Some(sp));
        Ok(sp)
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        self.supports.borrow_mut().push(gi.item_arg()?);
        Ok(())
    }

    fn acknowledge_piano_pedal_bracket(&self, tr: &'static Translator, gi: GrobInfo) -> R<()> {
        let bracket = gi.spanner_arg()?;
        let t = self.get_grob_pedal_type(gi.event_cause()?)?;
        let sp = self.make_line_spanner(tr, t, bracket.self_scm())?;

        axis_group_interface::add_element(sp.grob(), bracket.grob())?;
        self.pedal_info[t].carrying_spanner.set(Some(bracket));
        Ok(())
    }

    fn acknowledge_end_piano_pedal_bracket(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        let bracket = gi.spanner_arg()?;
        let t = self.get_grob_pedal_type(gi.event_cause()?)?;
        self.pedal_info[t].finished_carrying_spanner.set(Some(bracket));
        Ok(())
    }

    fn acknowledge_piano_pedal_script(&self, tr: &'static Translator, gi: GrobInfo) -> R<()> {
        let t = self.get_grob_pedal_type(gi.event_cause()?)?;

        let sp = self.make_line_spanner(tr, t, gi.grob().self_scm())?;
        axis_group_interface::add_element(sp.grob(), gi.grob())?;
        self.pedal_info[t].carrying_item.set(Some(gi.grob()));
        Ok(())
    }
}

impl TranslatorImpl for PianoPedalAlignEngraver {
    fn class_name(&self) -> &'static str {
        "Piano_pedal_align_engraver"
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
        let table = if start_end == START {
            engraver_acknowledgers!(PianoPedalAlignEngraver, "Piano_pedal_align_engraver";
                "note_column" => acknowledge_note_column,
                "piano_pedal_bracket" => acknowledge_piano_pedal_bracket,
                "piano_pedal_script" => acknowledge_piano_pedal_script,
            )
        } else {
            engraver_acknowledgers!(PianoPedalAlignEngraver, "Piano_pedal_align_engraver";
                "piano_pedal_bracket" => acknowledge_end_piano_pedal_bracket,
            )
        };
        lookup_acknowledger(table, sym)
    }

    fn start_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.supports.borrow_mut().clear();
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        for pi in &self.pedal_info {
            if let Some(line_spanner) = pi.line_spanner.get() {
                if let Some(carrying_item) = pi.carrying_item.get() {
                    if line_spanner.get_bound(LEFT)?.is_none() {
                        line_spanner.set_bound(LEFT, carrying_item)?;
                    }

                    line_spanner.set_bound(RIGHT, carrying_item)?;
                } else if pi.carrying_spanner.get().is_some() || pi.finished_carrying_spanner.get().is_some() {
                    if line_spanner.get_bound(LEFT)?.is_none() {
                        // Upstream uses the carrying spanner without checking
                        // that there is one.
                        let Some(carrying_spanner) = pi.carrying_spanner.get() else {
                            return error::misc("Piano_pedal_align_engraver::stop_translation_timestep", "no carrying spanner", &[]);
                        };
                        if let Some(bound) = carrying_spanner.get_bound(LEFT)? {
                            line_spanner.set_bound(LEFT, bound.grob())?;
                        }
                    }

                    if let Some(finished) = pi.finished_carrying_spanner.get() {
                        // Upstream uses the bound without checking that
                        // there is one.
                        let Some(bound) = finished.get_bound(RIGHT)? else {
                            return error::misc(
                                "Piano_pedal_align_engraver::stop_translation_timestep",
                                "finished pedal bracket without right bound",
                                &[],
                            );
                        };
                        line_spanner.set_bound(RIGHT, bound.grob())?;
                    }
                }

                let supports: Vec<Item> = self.supports.borrow().clone();
                for support in supports {
                    side_position_interface::add_support(line_spanner.grob(), support.grob())?;
                }

                if pi.is_finished() {
                    announce_end_grob(tr, line_spanner.grob(), Value::NIL)?;
                    pi.clear();
                }
            }

            pi.carrying_item.set(None);
        }
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        for pi in &self.pedal_info {
            if let Some(line_spanner) = pi.line_spanner.get() {
                let cc = tr.get_property(sym!("currentCommandColumn"));
                // Upstream uses the column without checking that there is
                // one.
                let Some(c) = Item::unsmob(cc) else {
                    return error::misc("Piano_pedal_align_engraver::finalize", "no command column", &[]);
                };
                line_spanner.set_bound(RIGHT, c.grob())?;

                pi.clear();
            }
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Piano_pedal_align_engraver", Value::NIL, PianoPedalAlignEngraver::create);
}
