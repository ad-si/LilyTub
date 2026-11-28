//! lily/double-percent-repeat-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, apply, sym};

use crate::context::{Context, check_repeat_count_visibility, measure_length};
use crate::engraver::make_item;
use crate::layout::side_position_interface;
use crate::moment::Moment;
use crate::prob::{Prob, assign_event_once};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct DoublePercentRepeatEngraver {
    percent_event: Cell<Option<&'static Prob>>,
    /// The moment (global time) where the percent started.
    start_mom: Cell<Moment>,
    should_print_double_percent: Cell<bool>,
}

impl DoublePercentRepeatEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(DoublePercentRepeatEngraver {
            percent_event: Cell::new(None),
            start_mom: Cell::new(Moment::ZERO),
            should_print_double_percent: Cell::new(false),
        }))
    }

    fn listen_double_percent(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        if assign_event_once(&self.percent_event, ev) {
            self.start_mom.set(tr.now_mom() + measure_length(tr.context()));
            tr.find_global_context().add_moment_to_process(self.start_mom.get());
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(DoublePercentRepeatEngraver, "Double_percent_repeat_engraver";
        "double_percent" => listen_double_percent,
    )
}

impl TranslatorImpl for DoublePercentRepeatEngraver {
    fn class_name(&self) -> &'static str {
        "Double_percent_repeat_engraver"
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

    fn pre_process_music(&self, tr: &'static Translator) -> R<()> {
        self.should_print_double_percent
            .set(self.percent_event.get().is_some() && tr.now_mom().main_part == self.start_mom.get().main_part);
        // Prevent breaks over the percent sign.
        if self.should_print_double_percent.get() {
            tr.find_score_context()?.set_property(sym!("forbidBreak"), Value::TRUE)?;
        }
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.should_print_double_percent.get() {
            // Printing implies that there is an event.
            let percent_event = self.percent_event.get().expect("a double percent event");
            let double_percent = make_item(tr, "DoublePercentRepeat", percent_event.value())?;

            let count = percent_event.get_property(sym!("repeat-count"));
            if !count.is_nil()
                && to_bool(tr.get_property(sym!("countPercentRepeats")))
                && check_repeat_count_visibility(tr.context(), count)?
            {
                let double_percent_counter = make_item(tr, "DoublePercentRepeatCounter", percent_event.value())?;

                let text = apply(lilytub_scheme::module::core_ref("number->string"), &[count, Value::int(10)])?;
                double_percent_counter.set_property(sym!("text"), text)?;

                side_position_interface::add_support(double_percent_counter.grob(), double_percent.grob())?;
                double_percent_counter.set_y_parent(Some(double_percent.grob()));
                double_percent_counter.set_x_parent(Some(double_percent.grob()));
            }
            self.percent_event.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Double_percent_repeat_engraver", listeners(), DoublePercentRepeatEngraver::create);
}
