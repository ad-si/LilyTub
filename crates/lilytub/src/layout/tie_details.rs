//! The `details` of a tie (lily/tie-details.cc, lily/include/tie-details.hh).

use lilytub_scheme::{R, Value, number, sym};

use crate::general::assoc;
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer;

/// `Tie_details`.
#[derive(Clone, Copy, Debug)]
pub struct TieDetails {
    pub height_limit: f64,
    pub ratio: f64,
    pub staff_space: f64,
    pub x_gap: f64,
    pub stem_gap: f64,
    pub between_length_limit: f64,
    pub wrong_direction_offset_penalty: f64,
    pub same_dir_as_stem_penalty: f64,
    pub min_length_penalty_factor: f64,
    pub min_length: f64,
    pub skyline_padding: f64,
    pub tip_staff_line_clearance: f64,
    pub center_staff_line_clearance: f64,
    pub staff_line_collision_penalty: f64,
    pub dot_collision_clearance: f64,
    pub dot_collision_penalty: f64,
    pub tie_column_monotonicity_penalty: f64,
    pub tie_tie_collision_penalty: f64,
    pub tie_tie_collision_distance: f64,
    pub horizontal_distance_penalty_factor: f64,
    pub vertical_distance_penalty_factor: f64,
    pub intra_space_threshold: f64,
    pub outer_tie_length_symmetry_penalty_factor: f64,
    pub outer_tie_vertical_distance_symmetry_penalty_factor: f64,
    pub outer_tie_vertical_gap: f64,
    pub staff_symbol_referencer: Option<&'static Grob>,

    pub single_tie_region_size: i32,
    pub multi_tie_region_size: i32,
    pub neutral_direction: Direction,
}

impl Default for TieDetails {
    fn default() -> TieDetails {
        TieDetails::new()
    }
}

/// `ly_assoc_get (key, details, SCM_EOL)`.
fn detail(details: Value, key: Value) -> R<Value> {
    assert_type(details.is_pair() || details.is_nil(), "ly_assoc_get", 2, details, "list")?;
    Ok(assoc(key, details).and_then(|h| h.as_pair()).map_or(Value::NIL, |p| p.cdr()))
}

/// `get_real_detail`.
fn real_detail(details: Value, key: Value, default: f64) -> R<f64> {
    Ok(to_real(detail(details, key)?, default))
}

/// `get_int_detail`: only an exact integer that fits an `int` counts.
fn int_detail(details: Value, key: Value, default: i32) -> R<i32> {
    let v = detail(details, key)?;
    if number::is_exact_integer(v)
        && let Some(n) = number::to_i64(v).and_then(|n| i32::try_from(n).ok())
    {
        return Ok(n);
    }
    Ok(default)
}

impl TieDetails {
    /// `Tie_details::Tie_details`.  Upstream leaves everything but the
    /// three values set here uninitialized.
    pub fn new() -> TieDetails {
        TieDetails {
            height_limit: 1.0,
            ratio: 0.333,
            staff_space: 1.0,
            x_gap: 0.0,
            stem_gap: 0.0,
            between_length_limit: 0.0,
            wrong_direction_offset_penalty: 0.0,
            same_dir_as_stem_penalty: 0.0,
            min_length_penalty_factor: 0.0,
            min_length: 0.0,
            skyline_padding: 0.0,
            tip_staff_line_clearance: 0.0,
            center_staff_line_clearance: 0.0,
            staff_line_collision_penalty: 0.0,
            dot_collision_clearance: 0.0,
            dot_collision_penalty: 0.0,
            tie_column_monotonicity_penalty: 0.0,
            tie_tie_collision_penalty: 0.0,
            tie_tie_collision_distance: 0.0,
            horizontal_distance_penalty_factor: 0.0,
            vertical_distance_penalty_factor: 0.0,
            intra_space_threshold: 0.0,
            outer_tie_length_symmetry_penalty_factor: 0.0,
            outer_tie_vertical_distance_symmetry_penalty_factor: 0.0,
            outer_tie_vertical_gap: 0.0,
            staff_symbol_referencer: None,
            single_tie_region_size: 0,
            multi_tie_region_size: 0,
            neutral_direction: CENTER,
        }
    }

    /// `Tie_details::from_grob`.
    pub fn from_grob(&mut self, me: &'static Grob) -> R<()> {
        self.staff_symbol_referencer = Some(me);
        self.staff_space = staff_symbol_referencer::staff_space(me)?;

        self.neutral_direction = me.get_property_direction(sym!("neutral-direction"), CENTER)?;
        if self.neutral_direction == CENTER {
            self.neutral_direction = DOWN;
        }

        let details = me.get_property(sym!("details"))?;

        self.height_limit = real_detail(details, sym!("height-limit"), 0.75)?;
        self.ratio = real_detail(details, sym!("ratio"), 0.333)?;
        self.between_length_limit = real_detail(details, sym!("between-length-limit"), 1.0)?;

        self.wrong_direction_offset_penalty = real_detail(details, sym!("wrong-direction-offset-penalty"), 10.0)?;

        self.min_length = real_detail(details, sym!("min-length"), 1.0)?;
        self.min_length_penalty_factor = real_detail(details, sym!("min-length-penalty-factor"), 1.0)?;

        // in half-space
        self.center_staff_line_clearance = real_detail(details, sym!("center-staff-line-clearance"), 0.4)?;
        self.tip_staff_line_clearance = real_detail(details, sym!("tip-staff-line-clearance"), 0.4)?;
        self.staff_line_collision_penalty = real_detail(details, sym!("staff-line-collision-penalty"), 5.0)?;
        self.dot_collision_clearance = real_detail(details, sym!("dot-collision-clearance"), 0.25)?;
        self.dot_collision_penalty = real_detail(details, sym!("dot-collision-penalty"), 0.25)?;
        self.x_gap = real_detail(details, sym!("note-head-gap"), 0.2)?;
        self.stem_gap = real_detail(details, sym!("stem-gap"), 0.3)?;
        self.tie_column_monotonicity_penalty = real_detail(details, sym!("tie-column-monotonicity-penalty"), 100.0)?;
        self.tie_tie_collision_penalty = real_detail(details, sym!("tie-tie-collision-penalty"), 30.0)?;
        self.tie_tie_collision_distance = real_detail(details, sym!("tie-tie-collision-distance"), 0.25)?;
        self.horizontal_distance_penalty_factor = real_detail(details, sym!("horizontal-distance-penalty-factor"), 5.0)?;
        self.same_dir_as_stem_penalty = real_detail(details, sym!("same-dir-as-stem-penalty"), 20.0)?;
        self.vertical_distance_penalty_factor = real_detail(details, sym!("vertical-distance-penalty-factor"), 5.0)?;
        self.intra_space_threshold = real_detail(details, sym!("intra-space-threshold"), 1.0)?;
        self.outer_tie_length_symmetry_penalty_factor = real_detail(details, sym!("outer-tie-length-symmetry-penalty-factor"), 3.0)?;
        self.outer_tie_vertical_distance_symmetry_penalty_factor =
            real_detail(details, sym!("outer-tie-vertical-distance-symmetry-penalty-factor"), 3.0)?;

        self.outer_tie_vertical_gap = real_detail(details, sym!("outer-tie-vertical-gap"), 0.15)?;

        self.single_tie_region_size = int_detail(details, sym!("single-tie-region-size"), 3)?;
        self.skyline_padding = real_detail(details, sym!("skyline-padding"), 0.05)?;
        self.multi_tie_region_size = int_detail(details, sym!("multi-tie-region-size"), 1)?;
        Ok(())
    }
}
