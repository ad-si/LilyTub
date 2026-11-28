//! lily/rhythmic-column-engraver.cc
//!
//! This engraver glues together stems, rests and note heads into a
//! NoteColumn grob.
//!
//! It also generates spacing objects.  Originally, upstream tried to have
//! the spacing functionality at different levels:
//!
//! - by simply using the sequence of Separation-item as spacing-sequences
//!   (at staff level).  Unfortunately, this breaks if there are different
//!   kinds of tuplets in different voices (8th and 8ths triplets combined
//!   made the program believe there were 1/12 th notes.).
//!
//! Doing it in a separate engraver using timing info is generally
//! complicated (start/end time management), and breaks if a voice changes
//! staff.
//!
//! Now it is done from here again.  This has the problem that voices can
//! appear and disappear at will, leaving lots of loose ends (the note
//! spacing engraver doesn't know where to connect the last note of the
//! voice on the right with), but nobody complains about those, and the
//! default spacing does its work.

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::Grob;
use crate::layout::{axis_group_interface, note_column};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct RhythmicColumnEngraver {
    rheads: RefCell<Vec<&'static Grob>>,
    stem: Cell<Option<&'static Grob>>,
    flag: Cell<Option<&'static Grob>>,
    note_column: Cell<Option<&'static Grob>>,
}

impl RhythmicColumnEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(RhythmicColumnEngraver {
            rheads: RefCell::new(Vec::new()),
            stem: Cell::new(None),
            flag: Cell::new(None),
            note_column: Cell::new(None),
        }))
    }

    fn acknowledge_stem(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        self.stem.set(Some(i.grob()));
        Ok(())
    }

    fn acknowledge_flag(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        self.flag.set(Some(i.grob()));
        Ok(())
    }

    fn acknowledge_rhythmic_head(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        self.rheads.borrow_mut().push(i.grob());
        Ok(())
    }
}

impl TranslatorImpl for RhythmicColumnEngraver {
    fn class_name(&self) -> &'static str {
        "Rhythmic_column_engraver"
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
        let table = engraver_acknowledgers!(RhythmicColumnEngraver, "Rhythmic_column_engraver";
            "stem" => acknowledge_stem,
            "flag" => acknowledge_flag,
            "rhythmic_head" => acknowledge_rhythmic_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        if !self.rheads.borrow().is_empty() {
            let rheads: Vec<&'static Grob> = self.rheads.borrow().clone();
            let note_column = match self.note_column.get() {
                Some(note_column) => note_column,
                None => {
                    let note_column = make_item(tr, "NoteColumn", rheads[0].self_scm())?.grob();
                    self.note_column.set(Some(note_column));
                    note_column
                }
            };

            for rhead in &rheads {
                if rhead.get_x_parent().is_none() {
                    note_column::add_head(note_column, rhead)?;
                }
            }

            self.rheads.borrow_mut().clear();
        }

        if let Some(note_column) = self.note_column.get() {
            if let Some(stem) = self.stem.get()
                && stem.get_x_parent().is_none()
            {
                note_column::set_stem(note_column, stem)?;
                self.stem.set(None);
            }

            if let Some(flag) = self.flag.get() {
                axis_group_interface::add_element(note_column, flag)?;
                self.flag.set(None);
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.note_column.set(None);
        self.stem.set(None);
        self.flag.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Rhythmic_column_engraver", Value::NIL, RhythmicColumnEngraver::create);
}
