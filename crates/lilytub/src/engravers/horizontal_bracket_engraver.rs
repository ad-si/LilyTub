//! lily/horizontal-bracket-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START, STOP};
use crate::grob::{Spanner, add_bound_item, pointer_group_interface};
use crate::layout::side_position_interface;
use crate::prob::Prob;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct HorizontalBracketEngraver {
    bracket_stack: RefCell<Vec<Spanner>>,
    text_stack: RefCell<Vec<Spanner>>,
    events: RefCell<Vec<&'static Prob>>,
    pop_count: Cell<usize>,
    push_count: Cell<usize>,
}

impl HorizontalBracketEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(HorizontalBracketEngraver {
            bracket_stack: RefCell::new(Vec::new()),
            text_stack: RefCell::new(Vec::new()),
            events: RefCell::new(Vec::new()),
            pop_count: Cell::new(0),
            push_count: Cell::new(0),
        }))
    }

    fn listen_note_grouping(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        let d = Direction::from_value(ev.get_property(sym!("span-direction")));

        if d == STOP {
            self.pop_count.set(self.pop_count.get() + 1);
            if self.pop_count.get() > self.bracket_stack.borrow().len() {
                ev.warning("do not have that many brackets");
            }
        } else {
            self.push_count.set(self.push_count.get() + 1);
            self.events.borrow_mut().push(ev);
        }

        if self.pop_count.get() != 0 && self.push_count.get() != 0 {
            ev.warning("conflicting note group events");
        }
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        let column = gi.item_arg()?.grob();
        let brackets: Vec<Spanner> = self.bracket_stack.borrow().clone();
        let texts: Vec<Spanner> = self.text_stack.borrow().clone();
        for (&bracket, &text) in brackets.iter().zip(&texts) {
            side_position_interface::add_support(bracket.grob(), column)?;
            pointer_group_interface::add_grob(bracket.grob(), sym!("columns"), column)?;
            add_bound_item(bracket, column)?;
            add_bound_item(text, column)?;
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(HorizontalBracketEngraver, "Horizontal_bracket_engraver";
        "note_grouping" => listen_note_grouping,
    )
}

impl TranslatorImpl for HorizontalBracketEngraver {
    fn class_name(&self) -> &'static str {
        "Horizontal_bracket_engraver"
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
        let table = engraver_acknowledgers!(HorizontalBracketEngraver, "Horizontal_bracket_engraver";
            "note_column" => acknowledge_note_column,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        for k in 0..self.push_count.get() {
            let event = self.events.borrow()[k];
            let sp = make_spanner(tr, "HorizontalBracket", event.value())?;
            let hbt = make_spanner(tr, "HorizontalBracketText", sp.self_scm())?;

            sp.set_object(sym!("bracket-text"), hbt.self_scm());
            side_position_interface::add_support(hbt.grob(), sp.grob())?;

            hbt.set_x_parent(Some(sp.grob()));
            hbt.set_y_parent(Some(sp.grob()));
            hbt.set_object(sym!("bracket"), sp.self_scm());

            // sp is the smallest; it is added to the bigger brackets.
            let brackets: Vec<Spanner> = self.bracket_stack.borrow().clone();
            for bracket in brackets {
                side_position_interface::add_support(bracket.grob(), sp.grob())?;
                side_position_interface::add_support(bracket.grob(), hbt.grob())?;
            }
            self.bracket_stack.borrow_mut().push(sp);
            self.text_stack.borrow_mut().push(hbt);
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        for _ in 0..self.pop_count.get() {
            self.bracket_stack.borrow_mut().pop();
            self.text_stack.borrow_mut().pop();
        }
        self.pop_count.set(0);
        self.push_count.set(0);
        self.events.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Horizontal_bracket_engraver", listeners(), HorizontalBracketEngraver::create);
}
