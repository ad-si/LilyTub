//! Options for horizontal spacing, usually read from a SpacingSpanner,
//! sometimes from a GraceSpacing (lily/spacing-options.cc,
//! lily/include/spacing-options.hh).

use lilytub_scheme::{R, sym};

use crate::layout::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct SpacingOptions {
    pub packed: bool,
    pub stretch_uniformly: bool,
    pub float_nonmusical_columns: bool,
    pub float_grace_columns: bool,
    pub global_shortest: Rational,
    pub increment: f64,
    pub shortest_duration_space: f64,
}

impl Default for SpacingOptions {
    fn default() -> SpacingOptions {
        SpacingOptions::new()
    }
}

impl SpacingOptions {
    pub fn new() -> SpacingOptions {
        SpacingOptions {
            packed: false,
            stretch_uniformly: false,
            float_nonmusical_columns: false,
            float_grace_columns: false,
            shortest_duration_space: 2.0,
            increment: 1.2,
            global_shortest: Rational::new(1, 8),
        }
    }

    pub fn init_from_grob(&mut self, me: &Grob) -> R<()> {
        self.increment = me.get_property_real(sym!("spacing-increment"), 1.0)?;

        self.packed = me.get_property_bool(sym!("packed-spacing"))?;
        self.stretch_uniformly = me.get_property_bool(sym!("uniform-stretching"))?;
        self.float_nonmusical_columns = me.get_property_bool(sym!("strict-note-spacing"))?;
        self.float_grace_columns = me.get_property_bool(sym!("strict-grace-spacing"))?;
        self.shortest_duration_space = me.get_property_real(sym!("shortest-duration-space"), 1.0)?;

        let shortest_dur =
            Moment::from_value(me.get_property(sym!("common-shortest-duration"))?, Moment::new(Rational::new(1, 8), Rational::new(1, 16)));

        self.global_shortest = if !shortest_dur.main_part.is_zero() { shortest_dur.main_part } else { shortest_dur.grace_part };
        Ok(())
    }

    /// The space a note of duration `d` gets in arithmetic spacing.
    pub fn get_duration_space(&self, d: Rational) -> f64 {
        let ratio = (d / self.global_shortest).to_f64();

        if ratio < 1.0 {
            // Really short notes are not spaced by the logarithm of their
            // duration, which would stretch the long notes of a piece out
            // of proportion, but linearly.
            (self.shortest_duration_space + ratio - 1.0) * self.increment
        } else {
            // John S. Gourlay, "Spacing a Line of Music", Technical Report
            // OSU-CISRC-10/87-TR35, The Ohio State University, 1987.
            (self.shortest_duration_space + ratio.log2()) * self.increment
        }
    }
}
