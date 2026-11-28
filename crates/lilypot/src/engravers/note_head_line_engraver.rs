//! lily/note-head-line-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, sym};

use crate::context::{Context, find_context_above};
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Spanner};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};

/// Creates line-spanner grobs for lines that connect note heads.
///
/// TODO upstream: have the line commit suicide if the notes are connected
/// with either slur or beam.
pub struct NoteHeadLineEngraver {
    line: Cell<Option<Spanner>>,
    last_staff: Cell<Option<&'static Context>>,
    follow: Cell<bool>,
    head: Cell<Option<&'static Grob>>,
    last_head: Cell<Option<&'static Grob>>,
}

impl NoteHeadLineEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(NoteHeadLineEngraver {
            line: Cell::new(None),
            last_staff: Cell::new(None),
            follow: Cell::new(false),
            head: Cell::new(None),
            last_head: Cell::new(None),
        }))
    }

    fn acknowledge_rhythmic_head(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.head.set(Some(info.grob()));
        let staff = find_context_above(Some(tr.context()), sym!("Staff"), "")?;
        let same_staff = match (staff, self.last_staff.get()) {
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if staff.is_some() && !same_staff && to_bool(tr.get_property(sym!("followVoice"))) && self.last_head.get().is_some() {
            self.follow.set(true);
        }
        self.last_staff.set(staff);
        Ok(())
    }
}

impl TranslatorImpl for NoteHeadLineEngraver {
    fn class_name(&self) -> &'static str {
        "Note_head_line_engraver"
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
        let table = engraver_acknowledgers!(NoteHeadLineEngraver, "Note_head_line_engraver";
            "rhythmic_head" => acknowledge_rhythmic_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        if self.line.get().is_none()
            && self.follow.get()
            && let Some(last_head) = self.last_head.get()
            && let Some(head) = self.head.get()
        {
            // TODO upstream: Don't follow if there's a beam.  We can't do
            // beam-stuff here, since beam doesn't exist yet.  Should probably
            // store follow_ in line_, and suicide at some later point.
            let line = make_spanner(tr, "VoiceFollower", head.self_scm())?;
            self.line.set(Some(line));
            line.set_bound(LEFT, last_head)?;
            line.set_bound(RIGHT, head)?;

            self.follow.set(false);
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.line.set(None);
        if let Some(head) = self.head.get() {
            self.last_head.set(Some(head));
        }
        self.head.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Note_head_line_engraver", Value::NIL, NoteHeadLineEngraver::create);
}
