//! lily/tuplet-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilytub_scheme::{R, Value, error, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START, STOP};
use crate::grob::{Item, add_bound_item};
use crate::layout::tuplet_bracket;
use crate::layout::tuplet_description::TupletDescription;
use crate::prob::Prob;
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

type Tuplets = RefCell<Vec<&'static TupletDescription>>;

pub struct TupletEngraver {
    tuplets: Tuplets,
    new_tuplets: Tuplets,
    stopped_tuplets: Tuplets,
}

fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

impl TupletEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(TupletEngraver {
            tuplets: RefCell::new(Vec::new()),
            new_tuplets: RefCell::new(Vec::new()),
            stopped_tuplets: RefCell::new(Vec::new()),
        }))
    }

    fn listen_tuplet_span(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        let dir = Direction::from_value(ev.get_property(sym!("span-direction")));
        if dir == START {
            let new_tuplet = TupletDescription::new(ev, tr.now_mom())?;
            // Do not add a tuplet that exists already.
            if self.new_tuplets.borrow().contains(&new_tuplet) {
                return Ok(());
            }

            self.new_tuplets.borrow_mut().push(new_tuplet);
        } else if dir == STOP {
            let stopped = self.tuplets.borrow_mut().pop();
            match stopped {
                Some(tuplet) => self.stopped_tuplets.borrow_mut().push(tuplet),
                None => {
                    if !to_bool(tr.get_property(sym!("skipTypesetting"))) {
                        ev.origin().debug_output("No tuplet to end");
                    }
                }
            }
        } else {
            ev.programming_error("direction tuplet-span-event_ invalid.");
        }
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        // `Grob_info_t<Item>`: other grobs are not acknowledged.
        let Some(i) = inf.item() else { return Ok(()) };
        let tuplets = self.tuplets.borrow().clone();
        for tuplet in tuplets {
            if let Some(bracket) = tuplet.bracket.get() {
                tuplet_bracket::add_column(bracket, i)?;
                let Some(number) = tuplet.number.get() else {
                    return null_dereference("Tuplet_engraver::acknowledge_note_column", "the number of a tuplet");
                };
                add_bound_item(number, i.grob())?;
            }
        }
        Ok(())
    }

    fn acknowledge_script(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        // TODO upstream: MultiMeasureRestScript is a Spanner.  Putting one
        // inside a tuplet is contrived, but is ignoring it really the most
        // appropriate solution?
        if let Some(item) = inf.grob().as_item() {
            // TODO upstream: this is not the only place where
            // dynamic-interface is excluded from script-interface processing.
            if !item.internal_has_interface(sym!("dynamic-interface")) {
                self.add_script_to_all_tuplets(item)?;
            }
        }
        Ok(())
    }

    fn acknowledge_finger(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        match inf.item() {
            Some(item) => self.add_script_to_all_tuplets(item),
            None => Ok(()),
        }
    }

    fn acknowledge_string_number(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        match inf.item() {
            Some(item) => self.add_script_to_all_tuplets(item),
            None => Ok(()),
        }
    }

    fn add_script_to_all_tuplets(&self, script: Item) -> R<()> {
        let tuplets = self.tuplets.borrow().clone();
        for tuplet in tuplets {
            if let Some(bracket) = tuplet.bracket.get() {
                tuplet_bracket::add_script(bracket.grob(), script)?;
            }
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(TupletEngraver, "Tuplet_engraver";
        "tuplet_span" => listen_tuplet_span,
    )
}

impl TranslatorImpl for TupletEngraver {
    fn class_name(&self) -> &'static str {
        "Tuplet_engraver"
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
        let table = engraver_acknowledgers!(TupletEngraver, "Tuplet_engraver";
            "note_column" => acknowledge_note_column,
            "script" => acknowledge_script,
            "finger" => acknowledge_finger,
            "string_number" => acknowledge_string_number,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        const SUBR: &str = "Tuplet_engraver::process_music";
        // This may happen if the end of a tuplet is part of a quoted voice.
        let now = tr.now_mom();
        loop {
            let mut tuplets = self.tuplets.borrow_mut();
            match tuplets.last() {
                Some(last) if last.stop_moment == now => {
                    self.stopped_tuplets.borrow_mut().push(last);
                    tuplets.pop();
                }
                _ => break,
            }
        }

        let stopped_tuplets = self.stopped_tuplets.borrow().clone();
        for tuplet in stopped_tuplets {
            if let Some(bracket) = tuplet.bracket.get() {
                let Some(number) = tuplet.number.get() else { return null_dereference(SUBR, "the number of a tuplet") };
                if let Some(left) = bracket.get_bound(LEFT)? {
                    if tuplet.full_length.get() {
                        let col = Item::unsmob(if tuplet.full_length_note.get() {
                            tr.get_property(sym!("currentMusicalColumn"))
                        } else {
                            tr.get_property(sym!("currentCommandColumn"))
                        });
                        let Some(col) = col else { return null_dereference(SUBR, "the current column") };

                        bracket.set_bound(RIGHT, col.grob())?;
                        number.set_bound(RIGHT, col.grob())?;
                    } else if bracket.get_bound(RIGHT)?.is_none() {
                        // This tuplet only spans one note, e.g.
                        // \tuplet 3/2 { s8 c'8 s8 }.
                        bracket.set_bound(RIGHT, left.grob())?;
                        number.set_bound(RIGHT, left.grob())?;
                    }
                } else {
                    // This tuplet spans no notes at all, e.g.
                    // \tuplet 3/2 { s8 s8 s8 }.  Remove it.
                    bracket.suicide();
                    number.suicide();
                }
            }
        }

        {
            let mut tuplets = self.tuplets.borrow_mut();
            for tuplet in self.new_tuplets.borrow_mut().drain(..) {
                if let Some(last) = tuplets.last() {
                    tuplet.parent.set(Some(last));
                }
                tuplets.push(tuplet);
            }
        }

        let tuplets = self.tuplets.borrow().clone();
        tr.context().set_property(sym!("currentTupletDescription"), tuplets.last().map_or(Value::NIL, |last| last.self_scm()))?;

        for i in (0..tuplets.len()).rev() {
            if tuplets[i].bracket.get().is_some() {
                continue;
            }

            tuplets[i].full_length.set(to_bool(tr.get_property(sym!("tupletFullLength"))));
            tuplets[i].full_length_note.set(to_bool(tr.get_property(sym!("tupletFullLengthNote"))));

            let bracket = make_spanner(tr, "TupletBracket", tuplets[i].event.value())?;
            tuplets[i].bracket.set(Some(bracket));
            let number = make_spanner(tr, "TupletNumber", tuplets[i].event.value())?;
            tuplets[i].number.set(Some(number));

            number.set_object(sym!("bracket"), bracket.self_scm());
            bracket.set_object(sym!("tuplet-number"), number.self_scm());
            number.set_x_parent(Some(bracket.grob()));
            number.set_y_parent(Some(bracket.grob()));

            if i + 1 < tuplets.len()
                && let Some(inner) = tuplets[i + 1].bracket.get()
            {
                tuplet_bracket::add_tuplet_bracket(bracket.grob(), inner.grob())?;
            }

            if i > 0
                && let Some(outer) = tuplets[i - 1].bracket.get()
            {
                tuplet_bracket::add_tuplet_bracket(outer.grob(), bracket.grob())?;
            }
        }
        Ok(())
    }

    fn start_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.stopped_tuplets.borrow_mut().clear();
        // May seem superfluous, but necessary for skipTypesetting.
        self.new_tuplets.borrow_mut().clear();
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        const SUBR: &str = "Tuplet_engraver::finalize";
        // If tupletFullLengthNote is used, fix up the bounds to avoid grobs
        // extending to the musical column of the last time step, which is
        // after the end of the piece.
        let col = Item::unsmob(tr.get_property(sym!("currentCommandColumn")));
        let stopped_tuplets = self.stopped_tuplets.borrow().clone();
        for desc in stopped_tuplets {
            if desc.full_length_note.get() {
                for g in [desc.bracket.get(), desc.number.get()] {
                    let Some(g) = g else { return null_dereference(SUBR, "the bracket or the number of a tuplet") };
                    let Some(col) = col else { return null_dereference(SUBR, "the current command column") };
                    g.set_bound(RIGHT, col.grob())?;
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Tuplet_engraver", listeners(), TupletEngraver::create);
}
