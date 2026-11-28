//! lily/instrument-name-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner, non_null};
use crate::engraver_acknowledgers;
use crate::font::text_interface;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::missing::page_layout_problem_is_spaceable;
use crate::grob::{Grob, Spanner, pointer_group_interface};
use crate::layout::axis_group_interface;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct InstrumentNameEngraver {
    text_spanner: Cell<Option<Spanner>>,
    long_text: Cell<Value>,
    short_text: Cell<Value>,

    axis_groups: RefCell<Vec<&'static Grob>>,
    backup_axis_groups: RefCell<Vec<&'static Grob>>,
}

impl InstrumentNameEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(InstrumentNameEngraver {
            text_spanner: Cell::new(None),
            long_text: Cell::new(Value::NIL),
            short_text: Cell::new(Value::NIL),
            axis_groups: RefCell::new(Vec::new()),
            backup_axis_groups: RefCell::new(Vec::new()),
        }))
    }

    fn consider_start_spanner(&self, tr: &'static Translator) -> R<()> {
        let mut long_text = tr.get_property(sym!("instrumentName"));
        let mut short_text = tr.get_property(sym!("shortInstrumentName"));

        if !(text_interface::is_markup(long_text)? || text_interface::is_markup(short_text)?) {
            long_text = tr.get_property(sym!("vocalName"));
            short_text = tr.get_property(sym!("shortVocalName"));
        }

        if (text_interface::is_markup(long_text)? || text_interface::is_markup(short_text)?)
            && (self.text_spanner.get().is_none() || self.short_text.get() != short_text || self.long_text.get() != long_text)
        {
            if self.text_spanner.get().is_some() {
                self.stop_spanner(tr)?;
            }

            self.short_text.set(short_text);
            self.long_text.set(long_text);

            self.start_spanner(tr)?;
        }
        Ok(())
    }

    fn start_spanner(&self, tr: &'static Translator) -> R<()> {
        let text_spanner = make_spanner(tr, "InstrumentName", Value::NIL)?;
        self.text_spanner.set(Some(text_spanner));

        let col = Grob::unsmob(tr.get_property(sym!("currentCommandColumn")));
        text_spanner.set_bound(LEFT, non_null(col, "Instrument_name_engraver::start_spanner", "currentCommandColumn")?)?;
        text_spanner.set_property(sym!("text"), self.short_text.get())?;
        text_spanner.set_property(sym!("long-text"), self.long_text.get())?;

        // UGH upstream: this should be handled in the Score_engraver.
        match Grob::unsmob(tr.get_property(sym!("rootSystem"))) {
            Some(system) => axis_group_interface::add_element(system, text_spanner.grob())?,
            None => text_spanner.programming_error("cannot find root system"),
        }
        Ok(())
    }

    fn acknowledge_hara_kiri_group_spanner(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        if page_layout_problem_is_spaceable(info.grob())? {
            self.axis_groups.borrow_mut().push(info.grob());
        } else {
            // By default, non-spaceable staves are not included in the
            // support of an instrument name.  They are the fallback if
            // there are no others.
            self.backup_axis_groups.borrow_mut().push(info.grob());
        }
        Ok(())
    }

    fn stop_spanner(&self, tr: &'static Translator) -> R<()> {
        const FUNCTION: &str = "Instrument_name_engraver::stop_spanner";
        if self.axis_groups.borrow().is_empty() {
            let backup = self.backup_axis_groups.borrow().clone();
            *self.axis_groups.borrow_mut() = backup;
        }

        let text_spanner = non_null(self.text_spanner.get(), FUNCTION, "the instrument name")?;
        for &group in self.axis_groups.borrow().iter() {
            pointer_group_interface::add_grob(text_spanner.grob(), sym!("elements"), group)?;
        }

        let col = Grob::unsmob(tr.get_property(sym!("currentCommandColumn")));
        text_spanner.set_bound(RIGHT, non_null(col, FUNCTION, "currentCommandColumn")?)?;

        pointer_group_interface::set_ordered(text_spanner.grob(), sym!("elements"), false)?;

        self.text_spanner.set(None);
        Ok(())
    }
}

impl TranslatorImpl for InstrumentNameEngraver {
    fn class_name(&self) -> &'static str {
        "Instrument_name_engraver"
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
        let table = engraver_acknowledgers!(InstrumentNameEngraver, "Instrument_name_engraver";
            "hara_kiri_group_spanner" => acknowledge_hara_kiri_group_spanner,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        self.consider_start_spanner(tr)
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        if self.text_spanner.get().is_some() {
            self.stop_spanner(tr)?;
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Instrument_name_engraver", Value::NIL, InstrumentNameEngraver::create);
}
