//! lily/percent-repeat-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, error, number, sym};

use crate::context::{Context, check_repeat_count_visibility};
use crate::engraver::make_spanner;
use crate::geometry::{Direction, LEFT, RIGHT};
use crate::grob::{Grob, Spanner};
use crate::layout::side_position_interface;
use crate::moment::Moment;
use crate::prob::{Prob, assign_event_once};
use crate::rational::Rational;
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator, get_event_length};
use crate::translator_listeners;

pub struct PercentRepeatEngraver {
    percent_event: Cell<Option<&'static Prob>>,
    /// Moment (global time) where percent should end.
    stop_mom: Cell<Moment>,
    percent: Cell<Option<Spanner>>,
    percent_counter: Cell<Option<Spanner>>,
    /// If the measure starts with grace notes, the percent event occurs on
    /// the first non-grace note, but we want the spanner's left bound to be
    /// the non-musical column that was current at the time of the first
    /// grace note.
    first_command_column: Cell<Option<&'static Grob>>,
    command_moment: Cell<Moment>,
}

impl PercentRepeatEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(PercentRepeatEngraver {
            percent_event: Cell::new(None),
            stop_mom: Cell::new(Moment::ZERO),
            percent: Cell::new(None),
            percent_counter: Cell::new(None),
            first_command_column: Cell::new(None),
            command_moment: Cell::new(Moment::from_main(Rational::from_int(-1))),
        }))
    }

    fn listen_percent(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.percent_event, ev);
        Ok(())
    }

    /// Upstream uses the column as a bound without checking that there is
    /// one.
    fn set_bound(&self, sp: Spanner, d: Direction) -> R<()> {
        match self.first_command_column.get() {
            Some(col) => sp.set_bound(d, col),
            None => error::misc("Percent_repeat_engraver::process_music", "no command column", &[]),
        }
    }
}

fn listeners() -> Value {
    translator_listeners!(PercentRepeatEngraver, "Percent_repeat_engraver";
        "percent" => listen_percent,
    )
}

impl TranslatorImpl for PercentRepeatEngraver {
    fn class_name(&self) -> &'static str {
        "Percent_repeat_engraver"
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
        // Maintain first_command_column_ as the first non-musical column in
        // the grace group.
        if tr.now_mom().main_part != self.command_moment.get().main_part {
            self.first_command_column.set(Grob::unsmob(tr.get_property(sym!("currentCommandColumn"))));
            self.command_moment.set(tr.now_mom());
        }

        if let Some(percent) = self.percent.get() {
            // Stop running percent if it has reached completion.
            if self.stop_mom.get().main_part == tr.now_mom().main_part {
                self.set_bound(percent, RIGHT)?;
                self.percent.set(None);
                if let Some(counter) = self.percent_counter.get() {
                    self.set_bound(counter, RIGHT)?;
                    self.percent_counter.set(None);
                }
            } else if let Some(percent_event) = self.percent_event.get() {
                percent_event.warning("percent repeat started while another already in progress");
                percent.suicide();
                self.percent.set(None);
                if let Some(counter) = self.percent_counter.get() {
                    counter.suicide();
                    self.percent_counter.set(None);
                }
            }
        }

        // Start a new percent if requested.
        if let Some(percent_event) = self.percent_event.get() {
            self.stop_mom.set(tr.now_mom() + get_event_length(percent_event));
            tr.find_global_context().add_moment_to_process(self.stop_mom.get());

            let percent = make_spanner(tr, "PercentRepeat", percent_event.value())?;
            self.percent.set(Some(percent));
            self.set_bound(percent, LEFT)?;

            let count = percent_event.get_property(sym!("repeat-count"));
            if !count.is_nil()
                && to_bool(tr.get_property(sym!("countPercentRepeats")))
                && check_repeat_count_visibility(tr.context(), count)?
            {
                let counter = make_spanner(tr, "PercentRepeatCounter", percent_event.value())?;
                self.percent_counter.set(Some(counter));

                // `scm_number_to_string`
                let Some(text) = number::to_string_radix(count, 10) else {
                    return error::wrong_type("number->string", 1, count);
                };
                counter.set_property(sym!("text"), Value::str(&text))?;
                self.set_bound(counter, LEFT)?;
                side_position_interface::add_support(counter.grob(), percent.grob())?;
                counter.set_y_parent(Some(percent.grob()));
                counter.set_x_parent(Some(percent.grob()));
            } else {
                self.percent_counter.set(None);
            }
        }
        Ok(())
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        if let Some(percent) = self.percent.get() {
            percent.programming_error("percent end moment should have been processed");
            percent.suicide();
            if let Some(counter) = self.percent_counter.get() {
                counter.suicide();
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.percent_event.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Percent_repeat_engraver", listeners(), PercentRepeatEngraver::create);
}
