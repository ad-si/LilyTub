//! lily/multi-measure-rest-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, equal, sym};

use crate::context::Context;
use crate::engraver::{announce_end_grob, make_spanner};
use crate::engravers::script_engraver::make_script_from_event;
use crate::geometry::{DOWN, Direction, UP};
use crate::grob::{Grob, Item, Spanner, add_bound_item};
use crate::layout::side_position_interface;
use crate::moment::Moment;
use crate::prob::Prob;
use crate::scm::{to_bool, to_i32};
use crate::translator::{Translator, TranslatorImpl, add_translator, get_event_length_at};
use crate::translator_listeners;

/// The name says it all: make multi measure rests.
pub struct MultiMeasureRestEngraver {
    text_events: RefCell<Vec<&'static Prob>>,
    articulation_events: RefCell<Vec<&'static Prob>>,
    /// The first is a MultiMeasureRestNumber grob; the rest are optional
    /// MultiMeasureRestText and MultiMeasureRestScript grobs.
    text: RefCell<Vec<Spanner>>,
    rest_ev: Cell<Option<&'static Prob>>,
    mmrest: Cell<Option<Spanner>>,
    stop_moment: Cell<Moment>,
    start_measure: Cell<i32>,
    // Upstream: "Ugh, this is a kludge - need this for
    // multi-measure-rest-grace.ly".
    last_command_item: Cell<Option<Item>>,
    first_time: Cell<bool>,
    number_threshold: Cell<i32>,
}

impl MultiMeasureRestEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(MultiMeasureRestEngraver {
            text_events: RefCell::new(Vec::new()),
            articulation_events: RefCell::new(Vec::new()),
            text: RefCell::new(Vec::new()),
            rest_ev: Cell::new(None),
            mmrest: Cell::new(None),
            stop_moment: Cell::new(Moment::ZERO),
            start_measure: Cell::new(0),
            last_command_item: Cell::new(None),
            first_time: Cell::new(true),
            // Upstream leaves it uninitialized; it is set before any use.
            number_threshold: Cell::new(0),
        }))
    }

    fn listen_multi_measure_rest(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // FIXME upstream: should use assign_event_once, which is not possible
        // yet because of the kill-mm-rests hack in the part-combine iterator.
        self.rest_ev.set(Some(ev));
        let now = tr.now_mom();
        self.stop_moment.set(now + get_event_length_at(ev, now));
        self.clear_lapsed_events(now);
        Ok(())
    }

    fn listen_multi_measure_text(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.text_events.borrow_mut().push(ev);
        Ok(())
    }

    fn listen_multi_measure_articulation(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.articulation_events.borrow_mut().push(ev);
        Ok(())
    }

    fn add_bound_item_to_grobs(&self, item: Item) -> R<()> {
        add_bound_item(self.mmrest.get().expect("multi-measure rest"), item.grob())?;
        let text: Vec<Spanner> = self.text.borrow().clone();
        for sp in text {
            add_bound_item(sp, item.grob())?;
        }
        Ok(())
    }

    fn clear_lapsed_events(&self, now: Moment) {
        if now.main_part >= self.stop_moment.get().main_part {
            self.rest_ev.set(None);
            self.text_events.borrow_mut().clear();
            self.articulation_events.borrow_mut().clear();
        }
    }

    fn grobs_initialized(&self) -> bool {
        self.mmrest.get().is_some()
    }

    fn initialize_grobs(&self, tr: &'static Translator) -> R<()> {
        let rest_ev = self.rest_ev.get().expect("multi-measure rest event");
        let mmrest = make_spanner(tr, "MultiMeasureRest", rest_ev.value())?;
        self.mmrest.set(Some(mmrest));
        let number = make_spanner(tr, "MultiMeasureRestNumber", mmrest.self_scm())?;
        self.text.borrow_mut().push(number);

        let articulation_events: Vec<&'static Prob> = self.articulation_events.borrow().clone();
        for (i, e) in articulation_events.into_iter().enumerate() {
            let sp = make_spanner(tr, "MultiMeasureRestScript", e.value())?;
            make_script_from_event(sp.grob(), tr.context(), e.get_property(sym!("articulation-type")), i)?;
            let dir = e.get_property(sym!("direction"));
            if Direction::is_scm(dir) {
                sp.set_property(sym!("direction"), dir)?;
            }
            self.text.borrow_mut().push(sp);
        }

        let text_events: Vec<&'static Prob> = self.text_events.borrow().clone();
        for e in text_events {
            let sp = make_spanner(tr, "MultiMeasureRestText", e.value())?;
            let t = e.get_property(sym!("text"));
            let dir = e.get_property(sym!("direction"));
            sp.set_property(sym!("text"), t)?;
            if Direction::is_scm(dir) {
                sp.set_property(sym!("direction"), dir)?;
            }
            self.text.borrow_mut().push(sp);
        }

        // Stack different scripts.
        let text: Vec<Spanner> = self.text.borrow().clone();
        for d in [DOWN, UP] {
            let dir = d.to_value();
            let mut last: Option<&'static Grob> = None;
            for sp in &text {
                if equal(dir, sp.get_property(sym!("direction"))?) {
                    if let Some(last) = last {
                        side_position_interface::add_support(sp.grob(), last)?;
                    }
                    last = Some(sp.grob());
                }
            }
        }

        for sp in &text {
            side_position_interface::add_support(sp.grob(), mmrest.grob())?;
            sp.set_y_parent(Some(mmrest.grob()));
            sp.set_x_parent(Some(mmrest.grob()));
        }
        Ok(())
    }

    fn reset_grobs(&self) {
        self.text.borrow_mut().clear();
        self.mmrest.set(None);
    }

    fn set_measure_count(&self, n: i32) -> R<()> {
        let n_scm = Value::int(n as i64);
        self.mmrest.get().expect("multi-measure rest").set_property(sym!("measure-count"), n_scm)?;

        // The MultiMeasureRestNumber.
        let g = *self.text.borrow().first().expect("multi-measure rest number");
        if g.get_property(sym!("text"))?.is_nil() {
            if n <= self.number_threshold.get() {
                g.suicide();
            } else {
                g.set_property(sym!("text"), Value::str(&n.to_string()))?;
            }
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(MultiMeasureRestEngraver, "Multi_measure_rest_engraver";
        "multi_measure_rest" => listen_multi_measure_rest,
        "multi_measure_text" => listen_multi_measure_text,
        "multi_measure_articulation" => listen_multi_measure_articulation,
    )
}

impl TranslatorImpl for MultiMeasureRestEngraver {
    fn class_name(&self) -> &'static str {
        "Multi_measure_rest_engraver"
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
        if to_bool(tr.get_property(sym!("measureStartNow"))) || self.first_time.get() {
            self.last_command_item.set(Item::unsmob(tr.get_property(sym!("currentCommandColumn"))));

            // Finalize the current grobs.
            if self.grobs_initialized() {
                let curr_measure = to_i32(tr.get_property(sym!("internalBarNumber")));
                self.set_measure_count(curr_measure - self.start_measure.get())?;
                if let Some(item) = self.last_command_item.get() {
                    self.add_bound_item_to_grobs(item)?;
                }
                announce_end_grob(tr, self.mmrest.get().expect("multi-measure rest").grob(), Value::NIL)?;
                self.reset_grobs();
            }
        }

        // Create new grobs if a rest event is (still) active.
        if !self.grobs_initialized() && self.rest_ev.get().is_some() {
            self.initialize_grobs(tr)?;
            self.text_events.borrow_mut().clear();
            self.articulation_events.borrow_mut().clear();

            if let Some(item) = self.last_command_item.get() {
                self.add_bound_item_to_grobs(item)?;
                self.last_command_item.set(None);
            }

            self.start_measure.set(to_i32(tr.get_property(sym!("internalBarNumber"))));
            let threshold = tr.get_property(sym!("restNumberThreshold"));
            self.number_threshold.set(threshold.as_fixnum().and_then(|n| i32::try_from(n).ok()).unwrap_or(1));
        }

        self.first_time.set(false);
        Ok(())
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.clear_lapsed_events(tr.now_mom());
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Multi_measure_rest_engraver", listeners(), MultiMeasureRestEngraver::create);
}
