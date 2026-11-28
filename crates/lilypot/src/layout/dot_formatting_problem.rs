//! Port of lily/dot-formatting-problem.cc
//! (lily/include/dot-formatting-problem.hh): what the dots of a dot column
//! have to stay clear of.

use crate::layout::prelude::*;

/// `Dot_formatting_problem`.
pub struct DotFormattingProblem {
    head_skyline: Skyline,
}

impl DotFormattingProblem {
    /// `Dot_formatting_problem::Dot_formatting_problem`: the boxes have
    /// staff positions as their Y extent.
    pub fn new(boxes: &[Box], base_x: Interval) -> DotFormattingProblem {
        let mut head_skyline = Skyline::from_boxes(boxes, Axis::Y, RIGHT);
        head_skyline.set_minimum_height(base_x.at(RIGHT));
        DotFormattingProblem { head_skyline }
    }

    /// `head_skyline ()`: the right edge of heads, stems and flags per
    /// staff position.
    pub fn head_skyline(&self) -> &Skyline {
        &self.head_skyline
    }
}
