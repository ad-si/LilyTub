//! lily/separating-line-group-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilypot_scheme::{R, Value, error, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, GrobArray, Item, pointer_group_interface};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};

#[derive(Clone, Default)]
struct Spacings {
    staff_spacing: Option<Item>,
    note_spacings: Vec<Item>,
}

impl Spacings {
    fn is_empty(&self) -> bool {
        self.staff_spacing.is_none() && self.note_spacings.is_empty()
    }

    fn clear(&mut self) {
        self.staff_spacing = None;
        self.note_spacings.clear();
    }
}

pub struct SeparatingLineGroupEngraver {
    current_spacings: RefCell<Spacings>,
    last_spacings: RefCell<Spacings>,
    break_aligned: RefCell<Vec<Item>>,
}

impl SeparatingLineGroupEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(SeparatingLineGroupEngraver {
            current_spacings: RefCell::new(Spacings::default()),
            last_spacings: RefCell::new(Spacings::default()),
            break_aligned: RefCell::new(Vec::new()),
        }))
    }

    fn acknowledge_item(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        let it = info.item_arg()?;

        if it.internal_has_interface(sym!("note-spacing-interface")) {
            self.current_spacings.borrow_mut().note_spacings.push(it);
            return Ok(());
        }

        if Item::is_non_musical(it.grob())?
            && self.current_spacings.borrow().staff_spacing.is_none()
            && to_bool(tr.get_property(sym!("createSpacing")))
        {
            let col = Grob::unsmob(tr.get_property(sym!("currentCommandColumn")));

            let staff_spacing = make_item(tr, "StaffSpacing", Value::NIL)?;
            self.current_spacings.borrow_mut().staff_spacing = Some(staff_spacing);
            tr.context().set_property(sym!("hasStaffSpacing"), Value::TRUE)?;

            // Upstream adds the column without checking that there is one.
            let Some(col) = col else {
                return error::misc("Separating_line_group_engraver::acknowledge_item", "no command column", &[]);
            };
            pointer_group_interface::add_grob(staff_spacing.grob(), sym!("left-items"), col)?;

            let last_staff_spacing = {
                let last = self.last_spacings.borrow();
                if last.note_spacings.is_empty() { last.staff_spacing } else { None }
            };
            if let Some(last_staff_spacing) = last_staff_spacing {
                let ri = last_staff_spacing.get_object(sym!("right-items"))?;
                let ga = match GrobArray::unsmob(ri) {
                    Some(ga) => ga,
                    None => {
                        let ga_scm = GrobArray::make_array();
                        last_staff_spacing.set_object(sym!("right-items"), ga_scm);
                        GrobArray::unsmob(ga_scm).expect("a grob array was made")
                    }
                };

                ga.clear();
                ga.add(col);
            }
        }
        Ok(())
    }

    fn acknowledge_break_aligned(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        self.break_aligned.borrow_mut().push(gi.item_arg()?);
        Ok(())
    }
}

impl TranslatorImpl for SeparatingLineGroupEngraver {
    fn class_name(&self) -> &'static str {
        "Separating_line_group_engraver"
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
        let table = engraver_acknowledgers!(SeparatingLineGroupEngraver, "Separating_line_group_engraver";
            "item" => acknowledge_item,
            "break_aligned" => acknowledge_break_aligned,
        );
        lookup_acknowledger(table, sym)
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        tr.context().unset_property(sym!("hasStaffSpacing"))
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let break_aligned = std::mem::take(&mut *self.break_aligned.borrow_mut());
        let staff_spacing = self.current_spacings.borrow().staff_spacing;
        let last_note_spacings: Vec<Item> = self.last_spacings.borrow().note_spacings.clone();
        for aligned in &break_aligned {
            if let Some(sp) = staff_spacing {
                pointer_group_interface::add_grob(sp.grob(), sym!("left-break-aligned"), aligned.grob())?;
            }

            for note_spacing in &last_note_spacings {
                pointer_group_interface::add_grob(note_spacing.grob(), sym!("right-break-aligned"), aligned.grob())?;
            }
        }

        if !self.current_spacings.borrow().is_empty() {
            *self.last_spacings.borrow_mut() = self.current_spacings.borrow().clone();
        }

        if let Some(sp) = staff_spacing
            && let Some(col) = Grob::unsmob(tr.get_property(sym!("currentMusicalColumn")))
        {
            pointer_group_interface::add_grob(sp.grob(), sym!("right-items"), col)?;
        }

        self.current_spacings.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Separating_line_group_engraver", Value::NIL, SeparatingLineGroupEngraver::create);
}
