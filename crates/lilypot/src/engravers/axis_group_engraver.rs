//! lily/axis-group-engraver.cc
//!
//! Puts everything created in a context in a spanner with the
//! axis-group-interface.  Used as the last engraver of a context.

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Spanner, pointer_group_interface};
use crate::layout::{axis_group_interface, hara_kiri_group_spanner};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct AxisGroupEngraver {
    active: Cell<bool>,
    staffline: Cell<Option<Spanner>>,
    interesting: Cell<Value>,
    elts: RefCell<Vec<&'static Grob>>,
}

impl AxisGroupEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(AxisGroupEngraver {
            active: Cell::new(false),
            staffline: Cell::new(None),
            interesting: Cell::new(Value::NIL),
            elts: RefCell::new(Vec::new()),
        }))
    }

    /// The current command column.  Upstream passes the null pointer on to
    /// `Spanner::set_bound`, which dereferences it.
    fn command_column(tr: &'static Translator) -> R<&'static Grob> {
        match Grob::unsmob(tr.get_property(sym!("currentCommandColumn"))) {
            Some(column) => Ok(column),
            None => lilypot_scheme::error::misc("Axis_group_engraver", "no currentCommandColumn to bound the vertical group", &[]),
        }
    }

    fn get_spanner(&self, tr: &'static Translator) -> R<Spanner> {
        make_spanner(tr, "VerticalAxisGroup", Value::NIL)
    }

    fn add_element(&self, staffline: Spanner, e: &'static Grob) -> R<()> {
        axis_group_interface::add_element(staffline.grob(), e)
    }

    fn acknowledge_grob(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let Some(staffline) = self.staffline.get() else { return Ok(()) };

        self.elts.borrow_mut().push(info.grob());

        if to_bool(staffline.get_property(sym!("remove-empty"))?) {
            for interface in self.interesting.get().iter() {
                if info.grob().internal_has_interface(interface) {
                    hara_kiri_group_spanner::add_interesting_item(staffline.grob(), info.grob())?;
                    break;
                }
            }
        }
        Ok(())
    }
}

impl TranslatorImpl for AxisGroupEngraver {
    fn class_name(&self) -> &'static str {
        "Axis_group_engraver"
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
    fn must_be_last(&self) -> bool {
        true
    }
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(AxisGroupEngraver, "Axis_group_engraver";
            "grob" => acknowledge_grob,
        );
        lookup_acknowledger(table, sym)
    }

    fn initialize(&self, tr: &'static Translator) -> R<()> {
        self.active.set(!to_bool(tr.get_property(sym!("hasAxisGroup"))));
        if self.active.get() {
            tr.context().set_property(sym!("hasAxisGroup"), Value::TRUE)?;
        }
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.staffline.get().is_none() && self.active.get() {
            let staffline = self.get_spanner(tr)?;
            self.staffline.set(Some(staffline));
            staffline.set_bound(LEFT, AxisGroupEngraver::command_column(tr)?)?;
        }
        self.interesting.set(tr.get_property(sym!("keepAliveInterfaces")));
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        if let Some(staffline) = self.staffline.get() {
            staffline.set_bound(RIGHT, AxisGroupEngraver::command_column(tr)?)?;
            pointer_group_interface::set_ordered(staffline.grob(), sym!("elements"), false)?;
        }
        Ok(())
    }

    // Upstream wonders whether to check that the parent is set: two
    // Axis_group_engravers in one context give a cyclic parent relationship.
    fn process_acknowledged(&self, _tr: &'static Translator) -> R<()> {
        let Some(staffline) = self.staffline.get() else { return Ok(()) };

        let elts: Vec<&'static Grob> = self.elts.borrow().clone();
        for elt in elts {
            if Grob::unsmob(elt.get_object(sym!("axis-group-parent-Y"))?).is_none() {
                if staffline.get_y_parent().is_some_and(|parent| parent == elt) {
                    staffline.warning("Axis_group_engraver: vertical group already has a parent");
                    staffline.warning("are there two Axis_group_engravers?");
                    staffline.warning("removing this vertical group");
                    staffline.suicide();
                    self.staffline.set(None);
                    break;
                }
                self.add_element(staffline, elt)?;
            }
        }
        self.elts.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Axis_group_engraver", Value::NIL, AxisGroupEngraver::create);
}
