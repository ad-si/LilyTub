//! lily/note-name-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilypot_scheme::{R, Value, apply, sym};

use crate::context::Context;
use crate::engraver::make_item;
use crate::font::text_interface;
use crate::prob::Prob;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{lily, translator_listeners, warn};

pub struct NoteNameEngraver {
    events: RefCell<Vec<&'static Prob>>,
}

impl NoteNameEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(NoteNameEngraver { events: RefCell::new(Vec::new()) }))
    }

    fn listen_note(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.events.borrow_mut().push(ev);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(NoteNameEngraver, "Note_name_engraver";
        "note" => listen_note,
    )
}

impl TranslatorImpl for NoteNameEngraver {
    fn class_name(&self) -> &'static str {
        "Note_name_engraver"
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
    fn listener_list(&self) -> Value {
        listeners()
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let mut markup_list = Value::NIL;
        let events: Vec<&'static Prob> = self.events.borrow().clone();

        for (i, ev) in events.iter().enumerate() {
            let pitch = ev.get_property(sym!("pitch"));
            let proc = tr.get_property(sym!("noteNameFunction"));
            let sep = tr.get_property(sym!("noteNameSeparator"));

            if i != 0 {
                markup_list = Value::cons(if text_interface::is_markup(sep)? { sep } else { Value::str(" ") }, markup_list);
            }

            if proc.is_procedure() {
                let pitch_name = apply(proc, &[pitch, tr.context().value()])?;
                markup_list = Value::cons(pitch_name, markup_list);
            } else {
                warn::programming_error("No translation function defined as noteNameFunction.", "");
            }
        }
        if !markup_list.is_nil() {
            let n = make_item(tr, "NoteName", events[0].value())?;
            let reversed: Vec<Value> = markup_list.iter().collect::<Vec<_>>().into_iter().rev().collect();
            let text = apply(lily!("make-concat-markup"), &[Value::list(&reversed)])?;
            n.set_property(sym!("text"), text)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.events.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Note_name_engraver", listeners(), NoteNameEngraver::create);
}
