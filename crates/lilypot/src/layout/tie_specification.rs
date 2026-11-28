//! What is known about a tie before it is formatted
//! (lily/tie-specification.cc, lily/include/tie-specification.hh).

use lilypot_scheme::{R, number, sym};

use crate::layout::prelude::*;
use crate::layout::{semi_tie, tie};
use crate::scm::is_rational;

/// `Tie_specification`.
#[derive(Clone, Copy, Debug)]
pub struct TieSpecification {
    pub position: i32,
    pub note_head_drul: Drul<Option<&'static Grob>>,
    pub column_ranks: Drul<i32>,
    pub tie_grob: Option<&'static Grob>,

    pub has_manual_position: bool,
    pub has_manual_dir: bool,
    pub has_manual_delta_y: bool,
    /// Upstream never initializes or reads this member.
    pub has_accidental: bool,

    pub manual_position: f64,
    pub manual_dir: Direction,
}

impl Default for TieSpecification {
    fn default() -> TieSpecification {
        TieSpecification::new()
    }
}

impl TieSpecification {
    /// `Tie_specification::Tie_specification`.
    pub fn new() -> TieSpecification {
        TieSpecification {
            tie_grob: None,
            has_manual_position: false,
            has_manual_dir: false,
            has_manual_delta_y: false,
            has_accidental: false,
            position: 0,
            manual_position: 0.0,
            manual_dir: CENTER,
            note_head_drul: Drul::new(None, None),
            column_ranks: Drul::new(0, 0),
        }
    }

    /// `Tie_specification::from_grob`, for a tie or a semi-tie.
    pub fn from_grob(&mut self, tie: &'static Grob) -> R<()> {
        self.tie_grob = Some(tie);
        if number::is_number(tie.get_property_data(sym!("direction"))) {
            self.manual_dir = Direction::from_value(tie.get_property(sym!("direction"))?);
            self.has_manual_dir = true;
        }

        if let Some(spanner) = tie.as_spanner() {
            self.position = tie::get_position(spanner)?;
        } else if let Some(item) = tie.as_item() {
            self.position = semi_tie::get_position(item)?;
        } else {
            warn::programming_error("grob is neither a tie nor a semi-tie", "");
            self.position = 0;
        }

        let pos_scm = tie.get_property(sym!("staff-position"))?;
        if number::is_number(pos_scm) {
            self.has_manual_delta_y = !is_rational(pos_scm);
            self.manual_position = to_real(tie.get_property(sym!("staff-position"))?, 0.0);
            self.has_manual_position = true;
        }
        Ok(())
    }

    /// `Tie_specification::column_span`.
    pub fn column_span(&self) -> i32 {
        self.column_ranks[RIGHT] - self.column_ranks[LEFT]
    }
}
