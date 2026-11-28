//! lily/note-spacing-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, GrobArray, pointer_group_interface};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct NoteSpacingEngraver {
    /// The last spacing item by parent context (upstream's map; a context
    /// never changes its parent, so there is at most one entry).
    last_spacings: RefCell<Vec<(Option<&'static Context>, &'static Grob)>>,
    last_spacing: Cell<Option<&'static Grob>>,
    spacing: Cell<Option<&'static Grob>>,
}

fn same_context(a: Option<&'static Context>, b: Option<&'static Context>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => std::ptr::eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

impl NoteSpacingEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(NoteSpacingEngraver {
            last_spacings: RefCell::new(Vec::new()),
            last_spacing: Cell::new(None),
            spacing: Cell::new(None),
        }))
    }

    fn last_spacing_of(&self, parent: Option<&'static Context>) -> Option<&'static Grob> {
        self.last_spacings.borrow().iter().find(|(c, _)| same_context(*c, parent)).map(|(_, g)| *g)
    }

    fn add_spacing_item(&self, tr: &'static Translator, g: &'static Grob) -> R<()> {
        let spacing = match self.spacing.get() {
            Some(spacing) => spacing,
            None => {
                let spacing = make_item(tr, "NoteSpacing", g.self_scm())?.grob();
                self.spacing.set(Some(spacing));
                spacing
            }
        };

        pointer_group_interface::add_grob(spacing, sym!("left-items"), g)?;

        if let Some(last_spacing) = self.last_spacing.get() {
            pointer_group_interface::add_grob(last_spacing, sym!("right-items"), g)?;
        }
        Ok(())
    }

    fn acknowledge_note_column(&self, tr: &'static Translator, gi: GrobInfo) -> R<()> {
        self.add_spacing_item(tr, gi.item_arg()?.grob())
    }

    fn acknowledge_rhythmic_grob(&self, tr: &'static Translator, gi: GrobInfo) -> R<()> {
        self.add_spacing_item(tr, gi.grob())
    }
}

impl TranslatorImpl for NoteSpacingEngraver {
    fn class_name(&self) -> &'static str {
        "Note_spacing_engraver"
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
        let table = engraver_acknowledgers!(NoteSpacingEngraver, "Note_spacing_engraver";
            "note_column" => acknowledge_note_column,
            "rhythmic_grob" => acknowledge_rhythmic_grob,
        );
        lookup_acknowledger(table, sym)
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        let parent = tr.context().get_parent();
        if let Some(last_spacing) = self.last_spacing_of(parent)
            && GrobArray::unsmob(last_spacing.get_object(sym!("right-items"))?).is_none()
        {
            // Upstream adds the column without checking that there is one.
            pointer_group_interface::add_grob_scm(last_spacing, sym!("right-items"), tr.get_property(sym!("currentCommandColumn")))?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let parent = tr.context().get_parent();
        if let Some(last_spacing) = self.last_spacing_of(parent)
            && to_bool(tr.get_property(sym!("hasStaffSpacing")))
        {
            // Upstream adds the column without checking that there is one.
            pointer_group_interface::add_grob_scm(last_spacing, sym!("right-items"), tr.get_property(sym!("currentCommandColumn")))?;
        }

        if let Some(spacing) = self.spacing.get() {
            let mut last_spacings = self.last_spacings.borrow_mut();
            match last_spacings.iter_mut().find(|(c, _)| same_context(*c, parent)) {
                Some(entry) => entry.1 = spacing,
                None => last_spacings.push((parent, spacing)),
            }
            self.last_spacing.set(Some(spacing));
            self.spacing.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Note_spacing_engraver", Value::NIL, NoteSpacingEngraver::create);
}
