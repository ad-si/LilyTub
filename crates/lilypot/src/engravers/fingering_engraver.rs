//! lily/fingering-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilypot_scheme::{R, Value, number, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Axis, CENTER, Direction, START, UP};
use crate::grob::Item;
use crate::layout::{self_alignment_interface, side_position_interface};
use crate::prob::Prob;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct FingeringEngraver {
    events: RefCell<Vec<&'static Prob>>,
    fingerings: RefCell<Vec<Item>>,
}

impl FingeringEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(FingeringEngraver { events: RefCell::new(Vec::new()), fingerings: RefCell::new(Vec::new()) }))
    }

    fn listen_fingering(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.events.borrow_mut().push(ev);
        Ok(())
    }

    fn add_support(&self, info: GrobInfo) -> R<()> {
        for fingering in self.fingerings.borrow().iter() {
            side_position_interface::add_support(fingering.grob(), info.grob())?;
        }
        Ok(())
    }

    fn acknowledge_stem(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.add_support(info)
    }

    fn acknowledge_flag(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.add_support(info)
    }

    fn acknowledge_rhythmic_head(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.add_support(info)
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let column = info.item_arg()?;
        // The NoteColumn becomes the parent, and the fingerings are aligned
        // on the main note heads.
        for t in self.fingerings.borrow().iter() {
            t.set_x_parent(Some(column.grob()));
            t.set_property(sym!("X-align-on-main-noteheads"), Value::TRUE)?;
        }
        Ok(())
    }

    fn make_script(&self, tr: &'static Translator, d: Direction, r: &'static Prob, i: usize) -> R<()> {
        let fingering = make_item(tr, "Fingering", r.value())?;

        // These definitions cannot be folded into define-grobs since
        // fingerings for chords need different settings.
        side_position_interface::set_axis(fingering.grob(), Axis::Y)?;
        self_alignment_interface::set_aligned_on_parent(fingering.grob(), Axis::X)?;

        // See script-engraver.cc.
        let mut priority = fingering.get_property(sym!("script-priority"))?;
        if !number::is_number(priority) {
            // TODO upstream: explain magic.
            priority = Value::int(200);
        }
        priority = number::add(priority, Value::int(i as i64))?;

        fingering.set_property(sym!("script-priority"), priority)?;

        if d != CENTER {
            fingering.set_property(sym!("direction"), d.to_value())?;
        } else if !Direction::is_scm(fingering.get_property_data(sym!("direction"))) {
            fingering.set_property(sym!("direction"), UP.to_value())?;
        }

        self.fingerings.borrow_mut().push(fingering);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(FingeringEngraver, "Fingering_engraver";
        "fingering" => listen_fingering,
    )
}

impl TranslatorImpl for FingeringEngraver {
    fn class_name(&self) -> &'static str {
        "Fingering_engraver"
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
        let table = engraver_acknowledgers!(FingeringEngraver, "Fingering_engraver";
            "rhythmic_head" => acknowledge_rhythmic_head,
            "stem" => acknowledge_stem,
            "flag" => acknowledge_flag,
            "note_column" => acknowledge_note_column,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let events: Vec<&'static Prob> = self.events.borrow().clone();
        for (i, &ev) in events.iter().enumerate().rev() {
            let dir = ev.get_property(sym!("direction"));
            self.make_script(tr, Direction::from_value(dir), ev, i)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.fingerings.borrow_mut().clear();
        self.events.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Fingering_engraver", listeners(), FingeringEngraver::create);
}
