//! lily/figured-bass-position-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner, non_null};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Spanner};
use crate::layout::{axis_group_interface, side_position_interface};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct FiguredBassPositionEngraver {
    bass_figure_alignment: Cell<Option<Spanner>>,
    positioner: Cell<Option<Spanner>>,
    support: RefCell<Vec<&'static Grob>>,
    span_support: RefCell<Vec<&'static Grob>>,
}

impl FiguredBassPositionEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(FiguredBassPositionEngraver {
            bass_figure_alignment: Cell::new(None),
            positioner: Cell::new(None),
            support: RefCell::new(Vec::new()),
            span_support: RefCell::new(Vec::new()),
        }))
    }

    fn start_spanner(&self, tr: &'static Translator) -> R<()> {
        const FUNCTION: &str = "Figured_bass_position_engraver::start_spanner";
        // Upstream asserts this.
        if self.positioner.get().is_some() {
            return lilypot_scheme::error::misc(FUNCTION, "assertion `!positioner_' failed", &[]);
        }

        let alignment = non_null(self.bass_figure_alignment.get(), FUNCTION, "the bass figure alignment")?;
        let positioner = make_spanner(tr, "BassFigureAlignmentPositioning", alignment.self_scm())?;
        self.positioner.set(Some(positioner));
        positioner
            .set_bound(LEFT, non_null(alignment.get_bound(LEFT)?, FUNCTION, "the left bound of the bass figure alignment")?.grob())?;
        axis_group_interface::add_element(positioner.grob(), alignment.grob())
    }

    fn stop_spanner(&self) -> R<()> {
        const FUNCTION: &str = "Figured_bass_position_engraver::stop_spanner";
        if let Some(positioner) = self.positioner.get()
            && positioner.get_bound(RIGHT)?.is_none()
        {
            let alignment = non_null(self.bass_figure_alignment.get(), FUNCTION, "the bass figure alignment")?;
            positioner.set_bound(
                RIGHT,
                non_null(alignment.get_bound(RIGHT)?, FUNCTION, "the right bound of the bass figure alignment")?.grob(),
            )?;
        }

        self.positioner.set(None);
        self.bass_figure_alignment.set(None);
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.support.borrow_mut().push(info.item_arg()?.grob());
        Ok(())
    }

    fn acknowledge_stem(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.support.borrow_mut().push(info.grob());
        Ok(())
    }

    fn acknowledge_end_slur(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let mut span_support = self.span_support.borrow_mut();
        if let Some(i) = span_support.iter().position(|&g| g == info.grob()) {
            span_support.remove(i);
        }
        Ok(())
    }

    fn acknowledge_slur(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.span_support.borrow_mut().push(info.grob());
        Ok(())
    }

    fn acknowledge_end_tie(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.support.borrow_mut().push(info.grob());
        Ok(())
    }

    fn acknowledge_end_bass_figure_alignment(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        info.spanner_arg()?;
        self.stop_spanner()
    }

    fn acknowledge_bass_figure_alignment(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.bass_figure_alignment.set(Some(info.spanner_arg()?));
        self.start_spanner(tr)
    }
}

impl TranslatorImpl for FiguredBassPositionEngraver {
    fn class_name(&self) -> &'static str {
        "Figured_bass_position_engraver"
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
        let table = if start_end == START {
            engraver_acknowledgers!(FiguredBassPositionEngraver, "Figured_bass_position_engraver";
                "note_column" => acknowledge_note_column,
                "slur" => acknowledge_slur,
                "stem" => acknowledge_stem,
                "bass_figure_alignment" => acknowledge_bass_figure_alignment,
            )
        } else {
            engraver_acknowledgers!(FiguredBassPositionEngraver, "Figured_bass_position_engraver";
                "slur" => acknowledge_end_slur,
                "tie" => acknowledge_end_tie,
                "bass_figure_alignment" => acknowledge_end_bass_figure_alignment,
            )
        };
        lookup_acknowledger(table, sym)
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        self.stop_spanner()
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        if let Some(positioner) = self.positioner.get() {
            for &g in self.span_support.borrow().iter() {
                side_position_interface::add_support(positioner.grob(), g)?;
            }
            for &g in self.support.borrow().iter() {
                side_position_interface::add_support(positioner.grob(), g)?;
            }
        }

        self.support.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Figured_bass_position_engraver", Value::NIL, FiguredBassPositionEngraver::create);
}
