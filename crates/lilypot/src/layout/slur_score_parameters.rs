//! The `details` of a slur (lily/slur-score-parameters.cc,
//! lily/include/slur-score-parameters.hh).

use lilypot_scheme::{R, Value, sym};

use crate::general::assq;
use crate::layout::prelude::*;

/// `get_detail`: the number stored under `sym`, 0 if there is none.
pub fn get_detail(alist: Value, sym: Value) -> f64 {
    let entry = assq(sym, alist);
    to_real(entry.and_then(|e| e.as_pair()).map_or(Value::NIL, |p| p.cdr()), 0.0)
}

/// `Slur_score_parameters`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SlurScoreParameters {
    pub region_size: i32,

    pub head_encompass_penalty: f64,
    pub stem_encompass_penalty: f64,
    pub edge_attraction_factor: f64,
    pub same_slope_penalty: f64,
    pub steeper_slope_factor: f64,
    pub non_horizontal_penalty: f64,
    pub max_slope: f64,
    pub max_slope_factor: f64,
    pub extra_object_collision_penalty: f64,
    pub accidental_collision: f64,
    pub free_slur_distance: f64,
    pub free_head_distance: f64,
    pub extra_encompass_collision_distance: f64,
    pub extra_encompass_free_distance: f64,
    pub gap_to_staffline_inside: f64,
    pub gap_to_staffline_outside: f64,
    pub absolute_closeness_measure: f64,
    pub edge_slope_exponent: f64,
    pub close_to_edge_length: f64,
    pub head_slur_distance_max_ratio: f64,
    pub head_slur_distance_factor: f64,
    pub encompass_object_range_overshoot: f64,
    pub slur_tie_extrema_min_distance: f64,
    pub slur_tie_extrema_min_distance_penalty: f64,
}

impl SlurScoreParameters {
    /// `Slur_score_parameters::fill`.
    pub fn fill(&mut self, me: &Grob) -> R<()> {
        let details = me.get_property(sym!("details"))?;

        // Truncation towards zero, as the C++ cast does.
        self.region_size = get_detail(details, sym!("region-size")) as i32;
        self.head_encompass_penalty = get_detail(details, sym!("head-encompass-penalty"));
        self.stem_encompass_penalty = get_detail(details, sym!("stem-encompass-penalty"));
        self.edge_attraction_factor = get_detail(details, sym!("edge-attraction-factor"));
        self.same_slope_penalty = get_detail(details, sym!("same-slope-penalty"));
        self.steeper_slope_factor = get_detail(details, sym!("steeper-slope-factor"));
        self.non_horizontal_penalty = get_detail(details, sym!("non-horizontal-penalty"));
        self.max_slope = get_detail(details, sym!("max-slope"));
        self.max_slope_factor = get_detail(details, sym!("max-slope-factor"));
        self.free_head_distance = get_detail(details, sym!("free-head-distance"));
        self.gap_to_staffline_inside = get_detail(details, sym!("gap-to-staffline-inside"));
        self.gap_to_staffline_outside = get_detail(details, sym!("gap-to-staffline-outside"));
        self.absolute_closeness_measure = get_detail(details, sym!("absolute-closeness-measure"));
        self.extra_object_collision_penalty = get_detail(details, sym!("extra-object-collision-penalty"));
        self.accidental_collision = get_detail(details, sym!("accidental-collision"));
        self.extra_encompass_free_distance = get_detail(details, sym!("extra-encompass-free-distance"));
        self.extra_encompass_collision_distance = get_detail(details, sym!("extra-encompass-collision-distance"));
        self.head_slur_distance_factor = get_detail(details, sym!("head-slur-distance-factor"));
        self.head_slur_distance_max_ratio = get_detail(details, sym!("head-slur-distance-max-ratio"));
        self.free_slur_distance = get_detail(details, sym!("free-slur-distance"));
        self.edge_slope_exponent = get_detail(details, sym!("edge-slope-exponent"));
        self.close_to_edge_length = get_detail(details, sym!("close-to-edge-length"));
        self.encompass_object_range_overshoot = get_detail(details, sym!("encompass-object-range-overshoot"));
        self.slur_tie_extrema_min_distance = get_detail(details, sym!("slur-tie-extrema-min-distance"));
        self.slur_tie_extrema_min_distance_penalty = get_detail(details, sym!("slur-tie-extrema-min-distance-penalty"));
        Ok(())
    }
}
