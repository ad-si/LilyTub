//! lily/template-engraver-for-beams.cc
//! (lily/include/template-engraver-for-beams.hh)
//!
//! What Beam_engraver and Auto_beam_engraver share: the beaming pattern
//! of the beam being built, and that of the beam that is finished.

use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, error, sym};

use crate::context::measure_position_of;
use crate::duration::Duration;
use crate::grob::{Item, Spanner};
use crate::layout::beaming_pattern::{BeamingOptions, BeamingPattern};
use crate::layout::tuplet_description::TupletDescription;
use crate::layout::{beam, stem};
use crate::moment::Moment;
use crate::translator::Translator;

/// The members of `Template_engraver_for_beams`.
pub struct TemplateEngraverForBeams {
    pub finished_beam: Cell<Option<Spanner>>,

    pub beam_pattern: RefCell<Option<BeamingPattern>>,
    pub finished_beam_pattern: RefCell<Option<BeamingPattern>>,

    pub last_added_moment: Cell<Moment>,

    pub beaming_options: Cell<BeamingOptions>,
    pub finished_beaming_options: Cell<BeamingOptions>,
}

impl TemplateEngraverForBeams {
    pub fn new() -> TemplateEngraverForBeams {
        TemplateEngraverForBeams {
            finished_beam: Cell::new(None),
            beam_pattern: RefCell::new(None),
            finished_beam_pattern: RefCell::new(None),
            last_added_moment: Cell::new(Moment::ZERO),
            beaming_options: Cell::new(BeamingOptions::default()),
            finished_beaming_options: Cell::new(BeamingOptions::default()),
        }
    }

    /// `Template_engraver_for_beams::begin_beam`.
    pub fn begin_beam(&self, tr: &'static Translator) -> R<()> {
        let mut beam_start_position = Moment::from_value(tr.get_property(sym!("measurePosition")), Moment::ZERO);

        self.beaming_options.set(BeamingOptions::from_context(tr.context())?);
        if !beam_start_position.grace_part.is_zero() {
            beam_start_position.main_part = beam_start_position.grace_part;
        }
        let measure_offset = measure_position_of(tr.context(), beam_start_position, self.beaming_options.get().period).main_part;
        self.beam_pattern.replace(Some(BeamingPattern::new(measure_offset)));
        Ok(())
    }

    /// `Template_engraver_for_beams::typeset_beam`.
    pub fn typeset_beam(&self) -> R<()> {
        if let Some(finished_beam) = self.finished_beam.get() {
            let Some(mut pattern) = self.finished_beam_pattern.take() else {
                return error::misc(
                    "Template_engraver_for_beams::typeset_beam",
                    "GNU LilyPond dereferences a null pointer for the beaming pattern of a finished beam",
                    &[],
                );
            };
            pattern.beamify(&self.finished_beaming_options.get())?;

            beam::set_beaming(finished_beam.grob(), &pattern)?;
            self.finished_beam.set(None);
        }
        Ok(())
    }

    /// `Template_engraver_for_beams::add_stem`.
    pub fn add_stem(&self, tr: &'static Translator, stem: Item, dur: Duration) -> R<()> {
        let last_added_moment = self.last_added_moment.get();
        let moment = if !last_added_moment.grace_part.is_zero() { last_added_moment.grace_part } else { last_added_moment.main_part };
        let invisible = stem::is_invisible(stem.grob())?;
        let tuplet = TupletDescription::unsmob(tr.context().get_property(sym!("currentTupletDescription")));
        match self.beam_pattern.borrow_mut().as_mut() {
            Some(pattern) => {
                pattern.add_stem(moment, invisible, dur, tuplet);
                Ok(())
            }
            None => error::misc(
                "Template_engraver_for_beams::add_stem",
                "GNU LilyPond dereferences a null pointer for the beaming pattern of a beam",
                &[],
            ),
        }
    }
}

impl Default for TemplateEngraverForBeams {
    fn default() -> TemplateEngraverForBeams {
        TemplateEngraverForBeams::new()
    }
}
