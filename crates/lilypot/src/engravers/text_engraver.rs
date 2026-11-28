//! lily/text-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilypot_scheme::{R, Value, number, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{CENTER, Direction, START};
use crate::grob::{Grob, extract_grob_set};
use crate::layout::directional_element_interface::set_grob_direction;
use crate::prob::Prob;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

/// Typesets directions that are plain text.
pub struct TextEngraver {
    evs: RefCell<Vec<&'static Prob>>,
    scripts: RefCell<Vec<&'static Grob>>,
}

impl TextEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(TextEngraver { evs: RefCell::new(Vec::new()), scripts: RefCell::new(Vec::new()) }))
    }

    fn listen_text_script(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.evs.borrow_mut().push(ev);
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        // The note column (or the rest, if there are no heads) becomes
        // the parent of the script.
        let column = info.item_arg()?.grob();
        let heads = extract_grob_set(Some(column), sym!("note-heads"))?;
        let x_parent = if !heads.is_empty() { Some(column) } else { Grob::unsmob(column.get_object(sym!("rest"))?) };

        for el in self.scripts.borrow().iter() {
            if el.get_x_parent().is_none()
                && let Some(x_parent) = x_parent
            {
                el.set_x_parent(Some(x_parent));
            }
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(TextEngraver, "Text_engraver";
        "text_script" => listen_text_script,
    )
}

impl TranslatorImpl for TextEngraver {
    fn class_name(&self) -> &'static str {
        "Text_engraver"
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
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(TextEngraver, "Text_engraver";
            "note_column" => acknowledge_note_column,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let evs: Vec<&'static Prob> = self.evs.borrow().clone();
        for (i, ev) in evs.into_iter().enumerate() {
            let script = make_item(tr, "TextScript", ev.value())?;
            self.scripts.borrow_mut().push(script.grob());

            // See script-engraver.cc.
            let mut priority = script.get_property(sym!("script-priority"))?;
            if !number::is_number(priority) {
                // TODO upstream: explain magic.
                priority = Value::int(200);
            }
            priority = number::add(priority, Value::int(i as i64))?;
            script.set_property(sym!("script-priority"), priority)?;

            let dir = Direction::from_value(ev.get_property(sym!("direction")));
            if dir != CENTER {
                set_grob_direction(script.grob(), dir)?;
            }

            let mark = ev.get_property(sym!("text"));
            script.set_property(sym!("text"), mark)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.evs.borrow_mut().clear();
        self.scripts.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Text_engraver", listeners(), TextEngraver::create);
}
