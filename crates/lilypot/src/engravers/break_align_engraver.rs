//! lily/break-align-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::value::equal;
use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::Item;
use crate::layout::{axis_group_interface, break_align_interface};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct BreakAlignEngraver {
    align: Cell<Option<Item>>,
    /// The groups made in this time step by break-align symbol; the newest
    /// comes first.
    column_alist: RefCell<Vec<(Value, Item)>>,
    left_edge: Cell<Option<Item>>,
}

impl BreakAlignEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(BreakAlignEngraver { align: Cell::new(None), column_alist: RefCell::new(Vec::new()), left_edge: Cell::new(None) }))
    }

    fn acknowledge_break_alignable(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        let item = info.item_arg()?;

        if item.get_x_parent().is_some() {
            return Ok(());
        }

        // Handling musical items is more involved because they might need
        // to be aligned with notation (note heads, etc.).  That is
        // currently left to other engravers.
        if !Item::is_non_musical(item.grob())? {
            return Ok(());
        }

        let align = self.create_alignment(tr)?;
        item.set_x_parent(Some(align.grob()));
        Ok(())
    }

    // Clef, BarLine, etc. are break-aligned grobs.
    fn acknowledge_break_aligned(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        let item = info.item_arg()?;

        if item.get_x_parent().is_some() {
            return Ok(());
        }

        if !Item::is_non_musical(item.grob())? {
            return Ok(());
        }

        let align_name = item.get_property(sym!("break-align-symbol"))?;
        if !align_name.is_symbol() {
            return Ok(());
        }

        let align = self.create_alignment(tr)?;

        // Create a single LeftEdge that appears to come from the same
        // engraver as the first staff-resident, break-aligned grob that we
        // see.  This is questionable and may contribute to problems
        // discussed in issue #5385.  Practically, this is probably fine for
        // single-staff scores.
        //
        // Break-aligned grobs can originate outside of a Staff context, but
        // we don't want to create a LeftEdge then (issue #6134).  The
        // createSpacing property tells us whether the grob originated
        // within a Staff or similar context.
        if self.left_edge.get().is_none() {
            let eng = info.origin_engraver();
            if to_bool(eng.get_property(sym!("createSpacing"))) {
                let left_edge = make_item(eng, "LeftEdge", Value::NIL)?;
                self.left_edge.set(Some(left_edge));
                self.add_to_group(tr, align, left_edge.get_property(sym!("break-align-symbol"))?, left_edge)?;
            }
        }

        self.add_to_group(tr, align, align_name, item)
    }

    fn create_alignment(&self, tr: &'static Translator) -> R<Item> {
        match self.align.get() {
            Some(align) => Ok(align),
            None => {
                let align = make_item(tr, "BreakAlignment", Value::NIL)?;
                self.align.set(Some(align));
                Ok(align)
            }
        }
    }

    fn add_to_group(&self, tr: &'static Translator, align: Item, align_name: Value, item: Item) -> R<()> {
        let found = self.column_alist.borrow().iter().find(|(name, _)| equal(*name, align_name)).map(|(_, group)| *group);
        let group = match found {
            Some(group) => group,
            None => {
                let group = make_item(tr, "BreakAlignGroup", item.grob().self_scm())?;

                group.set_property(sym!("break-align-symbol"), align_name)?;
                group.set_y_parent(Some(align.grob()));

                self.column_alist.borrow_mut().insert(0, (align_name, group));

                break_align_interface::add_element(align, group)?;
                group
            }
        };
        axis_group_interface::add_element(group.grob(), item.grob())
    }
}

impl TranslatorImpl for BreakAlignEngraver {
    fn class_name(&self) -> &'static str {
        "Break_align_engraver"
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
        let table = engraver_acknowledgers!(BreakAlignEngraver, "Break_align_engraver";
            "break_aligned" => acknowledge_break_aligned,
            "break_alignable" => acknowledge_break_alignable,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.column_alist.borrow_mut().clear();

        self.align.set(None);
        self.left_edge.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Break_align_engraver", Value::NIL, BreakAlignEngraver::create);
}
